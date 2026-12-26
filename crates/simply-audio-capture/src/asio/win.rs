//! The [`Backend`] on Windows: maolan-asio, which talks to the drivers'
//! COM objects directly (no Steinberg SDK).
//!
//! It runs on the host's thread, a single-threaded COM apartment, whose
//! messages it dispatches between commands ([`Backend::idle`]): a driver
//! may post to a window of its own made on the thread that opened it.
//! Each driver is given a hidden message-only window of that thread at
//! `init`, for drivers that want one. A stream owns its driver.

use super::maolan::stream::event;
use super::maolan::{CallbackContext, Driver, DriverInfo, Stream, StreamConfig};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

use super::{Backend, Listed, News, OnBuffer, Opened, Planar};
use crate::{Error, ErrorKind};

pub(crate) struct Maolan {
    // Dropped in this order: the open driver, its window, then COM.
    open: Option<Open>,
    window: Option<Window>,
    com: Option<super::maolan::com::ComGuard>,
}

/// The open driver, or (once started) the stream that owns it.
enum Open {
    Idle(Driver, Opened),
    Streaming(Stream),
}

/// A hidden message-only window of this thread, given to drivers at
/// `init`: some drivers fail to initialise, or to show their panel,
/// without one.
struct Window(HWND);

impl Window {
    fn new() -> Option<Window> {
        // SAFETY: a predefined class, no creation data; the window is
        // destroyed on this thread in `drop`.
        let made = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("simply-audio-capture ASIO"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        };
        match made {
            Ok(hwnd) => Some(Window(hwnd)),
            Err(e) => {
                eprintln!(
                    "simply-audio-capture: no window for ASIO drivers ({e}); giving them none"
                );
                None
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made on this thread by `Window::new`, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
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
        let window = com.as_ref().and_then(|_| Window::new());
        Maolan { open: None, window, com }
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
        let window = self.window.as_ref().map_or(std::ptr::null_mut(), |w| w.0.0);
        let driver = Driver::open(&info, com, window).map_err(|e| refused(name, e))?;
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
        self.open = Some(Open::Idle(driver, opened));
        Ok(opened)
    }

    fn start(&mut self, mut on: OnBuffer) -> Result<(), Error> {
        let (driver, opened) = match self.open.take() {
            Some(Open::Idle(driver, opened)) => (driver, opened),
            Some(streaming) => {
                self.open = Some(streaming);
                return Err(Error::new(ErrorKind::Device, "the ASIO driver is already streaming"));
            }
            None => return Err(Error::new(ErrorKind::Device, "no ASIO driver is open")),
        };
        let config = StreamConfig {
            // Its own rate: a driver is never retuned.
            sample_rate: f64::from(opened.rate),
            buffer_size: opened.frames as usize,
            num_inputs: usize::from(opened.inputs),
            num_outputs: 0,
        };
        let ns_per_frame = 1e9 / f64::from(opened.rate.max(1));
        let mut stream = driver
            .stream(&config, move |ctx: CallbackContext<'_>| {
                // On failure the driver is let go: the host closes it anyway.
                // Called as the buffer's last frame arrives: its first was
                // captured a buffer earlier.
                let back = (ctx.frames() as f64 * ns_per_frame) as u64;
                on(&Ctx(&ctx), crate::wasapi::host_ns().saturating_sub(back));
            })
            .map_err(|e| Error::new(ErrorKind::Device, format!("ASIO stream: {e}")))?;
        stream.start().map_err(|e| Error::new(ErrorKind::Device, format!("ASIO start: {e}")))?;
        self.open = Some(Open::Streaming(stream));
        Ok(())
    }

    fn close(&mut self) {
        // A stream stops, gives the driver its buffers back, then lets
        // the driver go.
        self.open = None;
    }

    fn news(&mut self) -> News {
        let bits = match &self.open {
            Some(Open::Streaming(stream)) => stream.take_events(),
            _ => 0,
        };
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
