//! The [`Backend`] on Windows: maolan-asio, which talks to the drivers'
//! COM objects directly (no Steinberg SDK).
//!
//! It runs on the host's thread, a single-threaded COM apartment, whose
//! messages it dispatches between commands ([`Backend::idle`]): a driver
//! may post to a window of its own made on the thread that opened it.
//! A stream borrows its driver for as long as it runs, so the open driver
//! is boxed and its box given back only after the stream is dropped.

use super::maolan::stream::event;
use super::maolan::{CallbackContext, Driver, DriverInfo, Stream, StreamConfig};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::{Backend, Listed, News, OnBuffer, Opened, Planar};
use crate::{Error, ErrorKind};

pub(crate) struct Maolan {
    com: Option<super::maolan::com::ComGuard>,
    open: Option<Open>,
}

/// The open driver: boxed, and lent to its stream while one runs.
struct Open {
    driver: *mut Driver,
    opened: Opened,
    stream: Option<Stream<'static>>,
}

impl Maolan {
    /// On the thread that will make every call: COM, single-threaded.
    pub(crate) fn new() -> Maolan {
        let com = match super::maolan::com::initialize() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!(
                    "simply-audio-capture: no COM for ASIO ({e:?}); no ASIO driver can be opened"
                );
                None
            }
        };
        Maolan { com, open: None }
    }

    fn info(&self, name: &str) -> Result<DriverInfo, Error> {
        super::maolan::drivers()
            .unwrap_or_default()
            .into_iter()
            .find(|d| d.name == name)
            .ok_or_else(|| {
                Error::new(ErrorKind::NotFound, format!("no ASIO driver {name:?} is installed"))
            })
    }

    /// Driver `name`, opened and initialised, and what it says.
    fn load(&self, name: &str) -> Result<(Driver, Opened), Error> {
        let Some(com) = &self.com else {
            return Err(Error::new(
                ErrorKind::Device,
                "ASIO needs COM, which this thread could not have",
            ));
        };
        let info = self.info(name)?;
        let driver = Driver::open(&info, com).map_err(|e| refused(name, e))?;
        let read = |what: &str, e: super::maolan::AsioError| {
            Error::new(ErrorKind::Device, format!("ASIO driver {name:?}: reading its {what}: {e}"))
        };
        let (inputs, _) = driver.channels().map_err(|e| read("channels", e))?;
        let rate = driver.sample_rate().map_err(|e| read("rate", e))?;
        let frames = driver.buffer_sizes().map_err(|e| read("buffer size", e))?.preferred;
        if inputs <= 0 {
            return Err(Error::new(
                ErrorKind::Device,
                format!("ASIO driver {name:?} has no inputs"),
            ));
        }
        let opened = Opened {
            inputs: inputs.clamp(0, u16::MAX as i32) as u16,
            rate: rate.round().max(0.0) as u32,
            frames: frames.max(1) as u32,
        };
        Ok((driver, opened))
    }
}

/// Why a driver wouldn't open, said so a person can act on it.
fn refused(name: &str, e: super::maolan::driver::OpenError) -> Error {
    match e {
        super::maolan::driver::OpenError::Com(e) => {
            Error::new(ErrorKind::Device, format!("ASIO driver {name:?} can't be loaded: {e}"))
        }
        super::maolan::driver::OpenError::Init(_) => Error::new(
            ErrorKind::Device,
            format!(
                "ASIO driver {name:?} can't be opened: another app may be using it (a driver for one app at a time), \
                 or its interface is unplugged"
            ),
        ),
    }
}

impl Backend for Maolan {
    fn drivers(&mut self) -> Vec<Listed> {
        super::maolan::drivers()
            .unwrap_or_default()
            .into_iter()
            .map(|d| Listed { id: format!("{{{}}}", d.clsid), name: d.name })
            .collect()
    }

    fn probe(&mut self, name: &str) -> Result<Opened, Error> {
        // Dropping the driver lets it go.
        self.load(name).map(|(_, opened)| opened)
    }

    fn open(&mut self, name: &str) -> Result<Opened, Error> {
        self.close();
        let (driver, opened) = self.load(name)?;
        let driver = Box::into_raw(Box::new(driver));
        self.open = Some(Open { driver, opened, stream: None });
        Ok(opened)
    }

    fn start(&mut self, mut on: OnBuffer) -> Result<(), Error> {
        let Some(open) = self.open.as_mut() else {
            return Err(Error::new(ErrorKind::Device, "no ASIO driver is open"));
        };
        let opened = open.opened;
        let config = StreamConfig {
            // Its own rate: a driver is never retuned.
            sample_rate: f64::from(opened.rate),
            buffer_size: opened.frames as usize,
            num_inputs: usize::from(opened.inputs),
            num_outputs: 0,
        };
        // SAFETY: the box lives until `close`, which drops the stream
        // first; nothing else touches the driver while the stream holds it.
        let driver: &'static mut Driver = unsafe { &mut *open.driver };
        let ns_per_frame = 1e9 / f64::from(opened.rate.max(1));
        let mut stream = driver
            .stream(&config, move |ctx: CallbackContext<'_>| {
                // Called as the buffer's last frame arrives: its first was
                // captured a buffer earlier.
                let back = (ctx.frames() as f64 * ns_per_frame) as u64;
                on(&Ctx(&ctx), crate::wasapi::host_ns().saturating_sub(back));
            })
            .map_err(|e| Error::new(ErrorKind::Device, format!("ASIO stream: {e}")))?;
        stream.start().map_err(|e| Error::new(ErrorKind::Device, format!("ASIO start: {e}")))?;
        open.stream = Some(stream);
        Ok(())
    }

    fn close(&mut self) {
        if let Some(mut open) = self.open.take() {
            // Stops it and gives the driver its buffers back.
            drop(open.stream.take());
            // SAFETY: made by `Box::into_raw` in `open`, no longer lent.
            drop(unsafe { Box::from_raw(open.driver) });
        }
    }

    fn news(&mut self) -> News {
        let bits =
            self.open.as_ref().and_then(|o| o.stream.as_ref()).map_or(0, |s| s.take_events());
        let remake = event::RESET_REQUESTED
            | event::BUFFER_SIZE_CHANGED
            | event::RESYNC_REQUESTED
            | event::SAMPLE_RATE_CHANGED;
        News { remake: bits & remake != 0 }
    }

    fn idle(&mut self) {
        let mut msg = MSG::default();
        // SAFETY: `msg` is written by each call; only this thread's
        // messages are taken, and each is dispatched once.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Maolan {
    fn drop(&mut self) {
        self.close();
    }
}

struct Ctx<'a, 'b>(&'a CallbackContext<'b>);

impl Planar for Ctx<'_, '_> {
    fn channels(&self) -> usize {
        self.0.num_inputs()
    }
    fn frames(&self) -> usize {
        self.0.frames()
    }
    fn channel(&self, index: usize) -> &[f32] {
        self.0.input(index)
    }
}
