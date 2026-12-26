//! ASIO drivers' inputs (Windows): an audio interface's ASIO driver read
//! like any other input, by its name.
//!
//! An ASIO driver is opened by one thread of this process (the host's,
//! below), which owns it: every call to it, listing included, goes there.
//! One driver is open at a time (ASIO's callbacks carry no context, so a
//! process runs one stream), with **all** its inputs streaming; each
//! [`Capture`] of it takes its first channels from that one stream, so two
//! inputs of one interface (deck A on 1–2, deck B on 3–4) share it. The
//! driver runs at its own rate and buffer size, never retuned (another app
//! on a multi-client driver hears no change); each capture is resampled
//! to the rate it asked for.
//!
//! The driver's news (a reset it asks for, a new rate or buffer size) makes
//! the stream again, the same captures on it, and is told to whoever
//! watches ([`Host::watch`]). A driver another app holds (a driver for one
//! app at a time) can't be opened: the capture is refused, saying so.
//!
//! What talks to drivers is a [`Backend`]: on Windows `win.rs`, over the
//! vendored maolan-asio (`maolan/`); a fake in tests. Swapping the library
//! underneath touches only the backend.

#[cfg(any(windows, test))]
pub(crate) mod maolan;
#[cfg(windows)]
pub(crate) mod win;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{Error, ErrorKind, Feed, Sink};

/// An installed ASIO driver, as [`crate::asio_drivers`] lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AsioDriver {
    /// Its name, as it registered itself: what a capture names.
    pub name: String,
    /// Its COM class id, `{…}`: the same across renames.
    pub id: String,
    /// Its input channels (0: not known, see `error`).
    pub inputs: u16,
    /// The rate it runs at (Hz), as last read. `None`: not known.
    pub rate: Option<u32>,
    /// The buffer size it runs at (frames), its preferred one.
    pub frames: Option<u32>,
    /// Why it could not be read (another app holds it, …).
    pub error: Option<String>,
}

/// One driver as a backend lists it: name and class id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) id: String,
}

/// What an opened driver says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opened {
    pub(crate) inputs: u16,
    pub(crate) rate: u32,
    pub(crate) frames: u32,
}

/// One buffer of a driver's inputs, a slice per channel.
pub(crate) trait Planar {
    fn channels(&self) -> usize;
    fn frames(&self) -> usize;
    fn channel(&self, index: usize) -> &[f32];
}

/// What the driver told since last asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct News {
    /// It wants the stream made again (a reset, a new buffer size or
    /// rate, a resync).
    pub(crate) remake: bool,
}

/// The stream's callback: a buffer of every input, and the host time its
/// first frame was captured (ns, 0: not known). Runs on the driver's
/// thread.
pub(crate) type OnBuffer = Box<dyn FnMut(&dyn Planar, u64) + Send>;

/// Talks to ASIO drivers, on the host's thread only. At most one driver
/// is open at a time.
pub(crate) trait Backend {
    /// The installed drivers (cheap: the registry).
    fn drivers(&mut self) -> Vec<Listed>;
    /// Open driver `name` long enough to read it, then let go of it.
    fn probe(&mut self, name: &str) -> Result<Opened, Error>;
    /// Open driver `name`, closing any other first.
    fn open(&mut self, name: &str) -> Result<Opened, Error>;
    /// Stream every input of the open driver, at its rate and buffer size,
    /// into `on`.
    fn start(&mut self, on: OnBuffer) -> Result<(), Error>;
    /// Stop and let go of the open driver (none: nothing). Once it
    /// returns the callback is never called again.
    fn close(&mut self);
    /// The open driver's news since last asked.
    fn news(&mut self) -> News;
    /// Called between commands, often: what the thread owes the OS (a
    /// single-threaded apartment's messages).
    fn idle(&mut self) {}
}

/// How often the host looks at the driver's news and health.
const LOOK: Duration = Duration::from_millis(50);
/// A stream that hasn't called back for this long is reported stalled.
const STALL: Duration = Duration::from_secs(2);
/// A driver that couldn't be read is read again no sooner than this.
const RETRY: Duration = Duration::from_secs(10);
/// A stream that couldn't be made again is retried this often.
const REMAKE_RETRY: Duration = Duration::from_secs(1);

type Watcher = Arc<dyn Fn() + Send + Sync>;

enum Cmd {
    Names(mpsc::Sender<Vec<String>>),
    List(mpsc::Sender<Vec<AsioDriver>>),
    Open(Want, mpsc::Sender<Result<Started, Error>>),
    Close(u64, mpsc::Sender<()>),
    Watch(u64, Watcher),
    Unwatch(u64),
}

/// A capture asked of the host.
struct Want {
    name: String,
    rate: u32,
    channels: usize,
    sink: Sink,
    error: Arc<Mutex<Option<String>>>,
}

/// What an opened capture runs at.
#[derive(Clone, Copy, Debug)]
struct Started {
    id: u64,
    device_rate: u32,
    frames: u32,
}

/// One capture on the open stream.
struct Sub {
    id: u64,
    channels: usize,
    to_hz: u32,
    feed: Feed,
    /// Interleaved frames of one buffer, sized when the stream is made.
    scratch: Vec<f32>,
    error: Arc<Mutex<Option<String>>>,
}

/// The thread that owns the drivers, and how to reach it. Cloning shares
/// the thread.
#[derive(Clone)]
pub(crate) struct Host {
    tx: mpsc::Sender<Cmd>,
    ids: Arc<AtomicU64>,
}

impl Host {
    /// A host thread over the backend `make` makes, on that thread.
    pub(crate) fn spawn<B, M>(make: M) -> Host
    where
        B: Backend + 'static,
        M: FnOnce() -> B + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("asio".into()).spawn(move || {
            let mut state = State::new(make());
            state.run(rx);
        });
        if let Err(e) = spawned {
            // Every call then fails at once: the sender's other end is gone.
            eprintln!("simply-audio-capture: no ASIO thread: {e}");
        }
        Host { tx, ids: Arc::new(AtomicU64::new(1)) }
    }

    fn ask<T>(&self, cmd: impl FnOnce(mpsc::Sender<T>) -> Cmd) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(cmd(tx)).ok()?;
        rx.recv().ok()
    }

    /// The installed drivers' names (no driver is opened).
    pub(crate) fn names(&self) -> Vec<String> {
        self.ask(Cmd::Names).unwrap_or_default()
    }

    /// Every installed driver, read (each opened once, then kept: see
    /// [`State::list`]).
    pub(crate) fn list(&self) -> Vec<AsioDriver> {
        self.ask(Cmd::List).unwrap_or_default()
    }

    /// Capture the first `channels` inputs of driver `name` at `rate`
    /// into `sink`. `error` is where trouble while it runs is said (and
    /// cleared once over).
    pub(crate) fn start(
        &self,
        name: &str,
        rate: u32,
        channels: usize,
        sink: Sink,
        error: Arc<Mutex<Option<String>>>,
    ) -> Result<Capture, Error> {
        let want = Want { name: name.to_owned(), rate, channels: channels.max(1), sink, error };
        let started = self
            .ask(|tx| Cmd::Open(want, tx))
            .unwrap_or_else(|| Err(Error::new(ErrorKind::Device, "the ASIO thread is gone")))?;
        Ok(Capture {
            host: self.clone(),
            id: started.id,
            device_rate: started.device_rate,
            frames: started.frames,
        })
    }

    /// Call `changed` when a driver says something changed (its rate,
    /// its buffer size, a reset), until the handle drops.
    pub(crate) fn watch(&self, changed: Watcher) -> Watch {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Watch(id, changed));
        Watch { tx: self.tx.clone(), id }
    }
}

/// A capture of an ASIO driver's inputs. Dropping it stops it: once the
/// drop returns its sink is never called again.
pub(crate) struct Capture {
    host: Host,
    id: u64,
    device_rate: u32,
    frames: u32,
}

impl Capture {
    /// The driver's rate when the capture started (Hz).
    pub(crate) fn device_rate(&self) -> u32 {
        self.device_rate
    }

    /// The driver's buffer size when the capture started (frames).
    pub(crate) fn frames(&self) -> u32 {
        self.frames
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let id = self.id;
        let _ = self.host.ask(|tx| Cmd::Close(id, tx));
    }
}

/// Driver news, until dropped.
pub struct Watch {
    tx: mpsc::Sender<Cmd>,
    id: u64,
}

impl Watch {
    /// A watch of nothing: no driver news here (off Windows).
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn none() -> Watch {
        let (tx, _) = mpsc::channel();
        Watch { tx, id: 0 }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Unwatch(self.id));
    }
}

/// A driver as last read, and when.
struct Read {
    driver: AsioDriver,
    at: Instant,
}

/// The open driver and its stream.
struct Stream {
    name: String,
    opened: Opened,
    /// Buffers delivered, counted by the callback.
    buffers: Arc<AtomicU64>,
    /// The count when last looked at, and since when it hasn't moved.
    seen: (u64, Instant),
    /// It couldn't be made again: retried from this instant.
    broken: Option<Instant>,
}

/// The host thread's state.
struct State<B: Backend> {
    backend: B,
    read: HashMap<String, Read>,
    subs: Arc<Mutex<Vec<Sub>>>,
    stream: Option<Stream>,
    watchers: Vec<(u64, Watcher)>,
    next: u64,
}

impl<B: Backend> State<B> {
    fn new(backend: B) -> State<B> {
        State {
            backend,
            read: HashMap::new(),
            subs: Arc::new(Mutex::new(Vec::new())),
            stream: None,
            watchers: Vec::new(),
            next: 1,
        }
    }

    fn run(&mut self, rx: mpsc::Receiver<Cmd>) {
        loop {
            match rx.recv_timeout(LOOK) {
                Ok(cmd) => self.handle(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.backend.idle();
            self.look();
        }
        self.backend.close();
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Names(tx) => {
                let _ = tx.send(self.backend.drivers().into_iter().map(|d| d.name).collect());
            }
            Cmd::List(tx) => {
                let _ = tx.send(self.list(Instant::now()));
            }
            Cmd::Open(want, tx) => {
                let _ = tx.send(self.open(want));
            }
            Cmd::Close(id, tx) => {
                self.close(id);
                let _ = tx.send(());
            }
            Cmd::Watch(id, w) => self.watchers.push((id, w)),
            Cmd::Unwatch(id) => self.watchers.retain(|(i, _)| *i != id),
        }
    }

    /// Every installed driver. The open one as it runs; another read once
    /// (opened and let go) and kept, read again only while it could not
    /// be (no sooner than [`RETRY`]).
    fn list(&mut self, now: Instant) -> Vec<AsioDriver> {
        let listed = self.backend.drivers();
        self.read.retain(|name, _| listed.iter().any(|l| &l.name == name));
        let mut out = Vec::with_capacity(listed.len());
        for l in listed {
            if let Some(s) = self.stream.as_ref().filter(|s| s.name == l.name) {
                out.push(driver(&l, Ok(s.opened)));
                continue;
            }
            let fresh = self.read.get(&l.name).is_some_and(|r| {
                r.driver.id == l.id
                    && (r.driver.error.is_none() || now.duration_since(r.at) < RETRY)
            });
            if !fresh {
                let read = driver(&l, self.backend.probe(&l.name));
                self.read.insert(l.name.clone(), Read { driver: read, at: now });
            }
            out.push(self.read[&l.name].driver.clone());
        }
        out
    }

    fn open(&mut self, want: Want) -> Result<Started, Error> {
        let open = self.stream.as_ref().map(|s| s.name.clone());
        let busy = !self.subs().is_empty();
        match open {
            Some(name) if name == want.name => {}
            Some(name) if busy => {
                return Err(Error::new(
                    ErrorKind::Device,
                    format!(
                        "ASIO driver {:?} can't be read while {name:?} is: one ASIO driver at a time",
                        want.name
                    ),
                ));
            }
            _ => self.make(&want.name, Vec::new())?,
        }
        let opened = self.stream.as_ref().map(|s| s.opened).expect("made above");
        let id = self.next;
        self.next += 1;
        let sub = Sub {
            id,
            channels: want.channels,
            to_hz: want.rate,
            feed: Feed::new(want.sink, want.channels, opened.rate, want.rate),
            scratch: vec![0.0; opened.frames as usize * want.channels],
            error: want.error,
        };
        self.subs().push(sub);
        Ok(Started { id, device_rate: opened.rate, frames: opened.frames })
    }

    fn subs(&self) -> std::sync::MutexGuard<'_, Vec<Sub>> {
        self.subs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn close(&mut self, id: u64) {
        let last = {
            let mut subs = self.subs();
            subs.retain(|s| s.id != id);
            subs.is_empty()
        };
        if last && self.stream.is_some() {
            self.backend.close();
            self.stream = None;
        }
    }

    /// Open driver `name` and stream it into the captures, `subs` (a
    /// stream made again: those it had, their feeds made for its rate
    /// now, their buffers for its size).
    fn make(&mut self, name: &str, subs: Vec<Sub>) -> Result<(), Error> {
        self.backend.close();
        self.stream = None;
        let made = self.backend.open(name).and_then(|opened| {
            let buffers = Arc::new(AtomicU64::new(0));
            let on = on_buffer(Arc::clone(&self.subs), Arc::clone(&buffers));
            self.backend.start(on).map(|()| (opened, buffers))
        });
        let (opened, buffers) = match made {
            Ok(m) => m,
            Err(e) => {
                self.backend.close();
                *self.subs() = subs;
                return Err(e);
            }
        };
        let moved = self.read.get(name).is_none_or(|r| {
            r.driver.rate != Some(opened.rate) || r.driver.frames != Some(opened.frames)
        });
        if let Some(l) = self.backend.drivers().into_iter().find(|l| l.name == name) {
            self.read.insert(
                name.to_owned(),
                Read { driver: driver(&l, Ok(opened)), at: Instant::now() },
            );
        }
        let remade: Vec<Sub> = subs
            .into_iter()
            .map(|s| {
                let feed = Feed::new(s.feed.into_sink(), s.channels, opened.rate, s.to_hz);
                let scratch = vec![0.0; opened.frames as usize * s.channels];
                Sub { feed, scratch, ..s }
            })
            .collect();
        *self.subs() = remade;
        self.stream = Some(Stream {
            name: name.to_owned(),
            opened,
            buffers,
            seen: (0, Instant::now()),
            broken: None,
        });
        if moved {
            self.tell();
        }
        Ok(())
    }

    /// The driver's news and the stream's health: a stream the driver
    /// wants made again is; one that stopped calling back is said to have.
    fn look(&mut self) {
        let Some(stream) = self.stream.as_mut() else { return };
        let now = Instant::now();
        let news = self.backend.news();
        let retry = stream.broken.is_some_and(|at| now >= at);
        if news.remake || retry {
            let name = stream.name.clone();
            let subs = std::mem::take(&mut *self.subs());
            match self.make(&name, subs) {
                Ok(()) => {
                    self.say(None);
                    self.tell();
                }
                Err(e) => {
                    self.say(Some(format!("ASIO driver {name:?} stopped: {e}")));
                    // `make` closed it; keep its name to try again.
                    let opened = self.read.get(&name).map_or(
                        Opened { inputs: 0, rate: 0, frames: 0 },
                        |r| Opened {
                            inputs: r.driver.inputs,
                            rate: r.driver.rate.unwrap_or(0),
                            frames: r.driver.frames.unwrap_or(0),
                        },
                    );
                    self.stream = Some(Stream {
                        name,
                        opened,
                        buffers: Arc::new(AtomicU64::new(0)),
                        seen: (0, now),
                        broken: Some(now + REMAKE_RETRY),
                    });
                }
            }
            return;
        }
        if stream.broken.is_some() {
            return;
        }
        let count = stream.buffers.load(Ordering::Relaxed);
        if count != stream.seen.0 {
            let was_stalled = now.duration_since(stream.seen.1) >= STALL;
            stream.seen = (count, now);
            if was_stalled {
                self.say(None);
            }
        } else if now.duration_since(stream.seen.1) >= STALL {
            let name = stream.name.clone();
            self.say(Some(format!("ASIO driver {name:?} has stopped delivering audio")));
        }
    }

    /// Say `what` (None: clear) to every capture.
    fn say(&self, what: Option<String>) {
        for s in self.subs().iter() {
            let mut slot = s.error.lock().unwrap_or_else(|e| e.into_inner());
            *slot = what.clone();
        }
    }

    fn tell(&self) {
        for (_, w) in &self.watchers {
            w();
        }
    }
}

/// `l` as listed, read or not.
fn driver(l: &Listed, read: Result<Opened, Error>) -> AsioDriver {
    match read {
        Ok(o) => AsioDriver {
            name: l.name.clone(),
            id: l.id.clone(),
            inputs: o.inputs,
            rate: (o.rate > 0).then_some(o.rate),
            frames: (o.frames > 0).then_some(o.frames),
            error: None,
        },
        Err(e) => AsioDriver {
            name: l.name.clone(),
            id: l.id.clone(),
            error: Some(e.to_string()),
            ..AsioDriver::default()
        },
    }
}

/// The stream's callback: each capture's first channels, interleaved
/// into its buffer and fed on. Allocates nothing, never waits: while a
/// capture is being added or removed (the list is locked) the buffer is
/// skipped. A driver with one input gives it to every channel asked;
/// channels it lacks are silent.
fn on_buffer(subs: Arc<Mutex<Vec<Sub>>>, buffers: Arc<AtomicU64>) -> OnBuffer {
    Box::new(move |block: &dyn Planar, ns: u64| {
        buffers.fetch_add(1, Ordering::Relaxed);
        let Ok(mut subs) = subs.try_lock() else { return };
        let (frames, have) = (block.frames(), block.channels());
        for sub in subs.iter_mut() {
            let ch = sub.channels;
            let Some(out) = sub.scratch.get_mut(..frames * ch) else { continue };
            for c in 0..ch {
                let from = if have == 1 { Some(0) } else { (c < have).then_some(c) };
                match from.map(|i| block.channel(i)) {
                    Some(src) => {
                        for (f, s) in src.iter().take(frames).enumerate() {
                            out[f * ch + c] = *s;
                        }
                    }
                    None => {
                        for f in 0..frames {
                            out[f * ch + c] = 0.0;
                        }
                    }
                }
            }
            sub.feed.push(out, ns);
        }
    })
}

#[cfg(test)]
pub(crate) mod fake {
    //! Drivers that exist only in memory: listed, opened, refused and
    //! streamed by a test.

    use super::*;

    /// One fake driver.
    #[derive(Clone, Debug)]
    pub(crate) struct FakeDriver {
        pub(crate) name: String,
        pub(crate) opened: Opened,
        /// Opening it fails, saying this (another app holds it).
        pub(crate) refuses: Option<String>,
    }

    impl FakeDriver {
        pub(crate) fn new(name: &str, inputs: u16, rate: u32, frames: u32) -> FakeDriver {
            FakeDriver { name: name.into(), opened: Opened { inputs, rate, frames }, refuses: None }
        }
    }

    /// What the test sees and steers, shared with the backend.
    #[derive(Default)]
    pub(crate) struct Room {
        pub(crate) drivers: Vec<FakeDriver>,
        pub(crate) open: Option<String>,
        pub(crate) on: Option<OnBuffer>,
        pub(crate) news: News,
        pub(crate) probes: Vec<String>,
        pub(crate) opens: Vec<String>,
        pub(crate) closes: usize,
    }

    pub(crate) type Shared = Arc<Mutex<Room>>;

    pub(crate) struct Fake(pub(crate) Shared);

    fn room(s: &Shared) -> std::sync::MutexGuard<'_, Room> {
        s.lock().unwrap_or_else(|e| e.into_inner())
    }

    impl Fake {
        fn find(&self, name: &str) -> Result<Opened, Error> {
            let r = room(&self.0);
            let d = r.drivers.iter().find(|d| d.name == name).ok_or_else(|| {
                Error::new(ErrorKind::NotFound, format!("no ASIO driver {name:?}"))
            })?;
            match &d.refuses {
                Some(why) => Err(Error::new(ErrorKind::Device, why.clone())),
                None => Ok(d.opened),
            }
        }
    }

    impl Backend for Fake {
        fn drivers(&mut self) -> Vec<Listed> {
            room(&self.0)
                .drivers
                .iter()
                .map(|d| Listed { name: d.name.clone(), id: format!("{{{}}}", d.name) })
                .collect()
        }
        fn probe(&mut self, name: &str) -> Result<Opened, Error> {
            room(&self.0).probes.push(name.into());
            self.find(name)
        }
        fn open(&mut self, name: &str) -> Result<Opened, Error> {
            room(&self.0).opens.push(name.into());
            let o = self.find(name)?;
            room(&self.0).open = Some(name.into());
            Ok(o)
        }
        fn start(&mut self, on: OnBuffer) -> Result<(), Error> {
            room(&self.0).on = Some(on);
            Ok(())
        }
        fn close(&mut self) {
            let mut r = room(&self.0);
            if r.open.take().is_some() {
                r.closes += 1;
            }
            r.on = None;
        }
        fn news(&mut self) -> News {
            std::mem::take(&mut room(&self.0).news)
        }
    }

    struct Block<'a>(&'a [Vec<f32>]);

    impl Planar for Block<'_> {
        fn channels(&self) -> usize {
            self.0.len()
        }
        fn frames(&self) -> usize {
            self.0.first().map_or(0, |c| c.len())
        }
        fn channel(&self, index: usize) -> &[f32] {
            &self.0[index]
        }
    }

    /// The open driver delivers `channels` (one slice each), captured at
    /// `ns`, as its thread would. False: no stream to deliver to.
    pub(crate) fn deliver(s: &Shared, channels: &[Vec<f32>], ns: u64) -> bool {
        let mut on = room(s).on.take();
        let Some(f) = on.as_mut() else { return false };
        f(&Block(channels), ns);
        let mut r = room(s);
        if r.on.is_none() && r.open.is_some() {
            r.on = on;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeDriver, Room, Shared, deliver};
    use super::*;

    fn host(drivers: Vec<FakeDriver>) -> (Host, Shared) {
        let shared: Shared = Arc::new(Mutex::new(Room { drivers, ..Room::default() }));
        let s = Arc::clone(&shared);
        (Host::spawn(move || fake::Fake(s)), shared)
    }

    type Got = Arc<Mutex<Vec<(Vec<f32>, u64)>>>;

    fn sink() -> (Sink, Got) {
        let got: Got = Arc::default();
        let g = Arc::clone(&got);
        (Box::new(move |f: &[f32], ns: u64| g.lock().unwrap().push((f.to_vec(), ns))), got)
    }

    fn room(s: &Shared) -> std::sync::MutexGuard<'_, Room> {
        s.lock().unwrap()
    }

    /// Wait (briefly) for the host thread to have done `what`.
    fn soon(mut what: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn drivers_are_listed_with_what_they_say_and_read_once() {
        let mut held = FakeDriver::new("Single ASIO", 0, 0, 0);
        held.refuses = Some("held by another app".into());
        let (host, shared) =
            host(vec![FakeDriver::new("Focusrite USB ASIO", 18, 48_000, 256), held]);
        assert_eq!(host.names(), ["Focusrite USB ASIO", "Single ASIO"]);
        assert!(room(&shared).probes.is_empty(), "names open no driver");
        let listed = host.list();
        assert_eq!(
            listed[0],
            AsioDriver {
                name: "Focusrite USB ASIO".into(),
                id: "{Focusrite USB ASIO}".into(),
                inputs: 18,
                rate: Some(48_000),
                frames: Some(256),
                error: None
            }
        );
        assert_eq!(listed[1].error.as_deref(), Some("held by another app"));
        assert_eq!(listed[1].inputs, 0);
        host.list();
        assert_eq!(
            room(&shared).probes,
            ["Focusrite USB ASIO", "Single ASIO"],
            "a driver read is kept; one that couldn't be is tried again only after a while"
        );
    }

    #[test]
    fn a_capture_gets_its_first_channels_interleaved_at_the_driver_s_rate() {
        let (host, shared) = host(vec![FakeDriver::new("Focusrite USB ASIO", 4, 48_000, 2)]);
        let (s, got) = sink();
        let err = Arc::new(Mutex::new(None));
        let cap = host.start("Focusrite USB ASIO", 48_000, 2, s, err).unwrap();
        assert_eq!((cap.device_rate(), cap.frames()), (48_000, 2));
        let block = vec![vec![0.1, 0.2], vec![0.3, 0.4], vec![9.0, 9.0], vec![9.0, 9.0]];
        assert!(deliver(&shared, &block, 1_000));
        assert_eq!(*got.lock().unwrap(), [(vec![0.1, 0.3, 0.2, 0.4], 1_000)]);
        drop(cap);
        assert_eq!(room(&shared).closes, 1, "the last capture closes the driver");
        assert!(!deliver(&shared, &block, 2_000), "and nothing is delivered after the drop");
    }

    #[test]
    fn two_captures_share_one_stream_of_the_driver() {
        let (host, shared) = host(vec![FakeDriver::new("XR18", 18, 48_000, 2)]);
        let ((a, got_a), (b, got_b)) = (sink(), sink());
        let ca = host.start("XR18", 48_000, 1, a, Arc::default()).unwrap();
        let cb = host.start("XR18", 48_000, 2, b, Arc::default()).unwrap();
        assert_eq!(room(&shared).opens, ["XR18"], "opened once");
        let block: Vec<Vec<f32>> = (0..18).map(|c| vec![c as f32; 2]).collect();
        deliver(&shared, &block, 5);
        assert_eq!(got_a.lock().unwrap()[0].0, [0.0, 0.0]);
        assert_eq!(got_b.lock().unwrap()[0].0, [0.0, 1.0, 0.0, 1.0]);
        drop(ca);
        assert_eq!(room(&shared).closes, 0, "the other still reads it");
        drop(cb);
        assert_eq!(room(&shared).closes, 1);
    }

    #[test]
    fn a_mono_driver_fills_every_channel_and_missing_ones_are_silent() {
        let (host, shared) = host(vec![
            FakeDriver::new("Mic ASIO", 1, 48_000, 2),
            FakeDriver::new("Duo ASIO", 2, 48_000, 1),
        ]);
        let (s, got) = sink();
        let cap = host.start("Mic ASIO", 48_000, 2, s, Arc::default()).unwrap();
        deliver(&shared, &[vec![0.5, 0.25]], 1);
        assert_eq!(got.lock().unwrap()[0].0, [0.5, 0.5, 0.25, 0.25]);
        drop(cap);
        let (s, got) = sink();
        let _cap = host.start("Duo ASIO", 48_000, 3, s, Arc::default()).unwrap();
        deliver(&shared, &[vec![0.1], vec![0.2]], 1);
        assert_eq!(got.lock().unwrap()[0].0, [0.1, 0.2, 0.0]);
    }

    #[test]
    fn another_rate_is_resampled_and_the_driver_is_never_retuned() {
        let (host, shared) = host(vec![FakeDriver::new("Interface ASIO", 2, 44_100, 441)]);
        let (s, got) = sink();
        let cap = host.start("Interface ASIO", 48_000, 2, s, Arc::default()).unwrap();
        assert_eq!(cap.device_rate(), 44_100, "the driver's rate, as it runs");
        let block = vec![vec![0.25; 441], vec![-0.5; 441]];
        deliver(&shared, &block, 1_000_000_000);
        let got = got.lock().unwrap();
        let frames: usize = got.iter().map(|(f, _)| f.len() / 2).sum();
        assert_eq!(frames, ((441.0 - 16.0) * 48_000.0 / 44_100.0f64).ceil() as usize);
    }

    #[test]
    fn a_driver_another_app_holds_is_refused_saying_so() {
        let mut held = FakeDriver::new("Single ASIO", 2, 48_000, 256);
        held.refuses =
            Some("ASIO driver \"Single ASIO\" can't be opened: another app may be using it".into());
        let (host, shared) = host(vec![held]);
        let (s, _) = sink();
        let e = host.start("Single ASIO", 48_000, 2, s, Arc::default()).err().unwrap();
        assert_eq!(e.kind(), ErrorKind::Device);
        assert!(e.to_string().contains("another app"), "{e}");
        assert!(room(&shared).open.is_none());
    }

    #[test]
    fn one_driver_at_a_time() {
        let (host, _shared) = host(vec![
            FakeDriver::new("A ASIO", 2, 48_000, 2),
            FakeDriver::new("B ASIO", 2, 48_000, 2),
        ]);
        let (a, _) = sink();
        let ca = host.start("A ASIO", 48_000, 2, a, Arc::default()).unwrap();
        let (b, _) = sink();
        let e = host.start("B ASIO", 48_000, 2, b, Arc::default()).err().unwrap();
        assert!(e.to_string().contains("one ASIO driver at a time"), "{e}");
        drop(ca);
        let (b, _) = sink();
        assert!(
            host.start("B ASIO", 48_000, 2, b, Arc::default()).is_ok(),
            "free again once A is let go"
        );
    }

    #[test]
    fn the_driver_s_news_remakes_the_stream_at_its_new_rate_and_is_told() {
        let (host, shared) = host(vec![FakeDriver::new("Interface ASIO", 2, 48_000, 2)]);
        let told = Arc::new(AtomicU64::new(0));
        let t = Arc::clone(&told);
        let _watch = host.watch(Arc::new(move || {
            t.fetch_add(1, Ordering::Relaxed);
        }));
        let (s, got) = sink();
        let _cap = host.start("Interface ASIO", 48_000, 2, s, Arc::default()).unwrap();
        let first = told.load(Ordering::Relaxed);
        {
            let mut r = room(&shared);
            r.drivers[0].opened = Opened { inputs: 2, rate: 96_000, frames: 64 };
            r.news = News { remake: true };
        }
        assert!(soon(|| room(&shared).opens.len() == 2), "opened again");
        assert!(soon(|| told.load(Ordering::Relaxed) > first), "watchers told");
        assert_eq!(host.list()[0].rate, Some(96_000), "the list says the new rate");
        // The same capture, fed now from the new stream (resampled 96 → 48 kHz).
        assert!(soon(|| deliver(&shared, &[vec![0.0; 64], vec![0.0; 64]], 7)));
        assert!(!got.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stream_that_stops_calling_back_says_so_until_it_resumes() {
        let (host, shared) = host(vec![FakeDriver::new("Interface ASIO", 2, 48_000, 2)]);
        let (s, _) = sink();
        let err = Arc::new(Mutex::new(None));
        let _cap = host.start("Interface ASIO", 48_000, 2, s, Arc::clone(&err)).unwrap();
        assert!(soon(|| err.lock().unwrap().is_some()) || err.lock().unwrap().is_some());
        let said = err.lock().unwrap().clone().unwrap();
        assert!(said.contains("stopped delivering audio"), "{said}");
        deliver(&shared, &[vec![0.0; 2], vec![0.0; 2]], 1);
        assert!(soon(|| err.lock().unwrap().is_none()), "cleared once it delivers again");
    }

    #[test]
    fn a_stream_that_can_t_be_made_again_says_why_and_is_retried() {
        let (host, shared) = host(vec![FakeDriver::new("Interface ASIO", 2, 48_000, 2)]);
        let (s, _) = sink();
        let err = Arc::new(Mutex::new(None));
        let _cap = host.start("Interface ASIO", 48_000, 2, s, Arc::clone(&err)).unwrap();
        {
            let mut r = room(&shared);
            r.drivers[0].refuses = Some("unplugged".into());
            r.news = News { remake: true };
        }
        assert!(soon(|| err.lock().unwrap().as_deref().is_some_and(|e| e.contains("unplugged"))));
        room(&shared).drivers[0].refuses = None;
        assert!(soon(|| room(&shared).open.is_some()), "made again once it can be");
        assert!(soon(|| err.lock().unwrap().is_none()));
    }
}
