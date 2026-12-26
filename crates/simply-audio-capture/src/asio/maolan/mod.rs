//! maolan-asio, vendored: an ASIO host in pure Rust, talking to the
//! drivers' COM objects directly (no Steinberg SDK, no C/C++ build step).
//!
//! # Origin
//!
//! maolan-asio 0.0.1 from crates.io (<https://github.com/maolan/asio>,
//! commit `29a506f6b34f5eaf7b70313266b238e69dd65363`), BSD 2-Clause:
//! its licence, which must travel with this source and be reproduced in
//! the documentation of any binary built from it, is `LICENSE` beside
//! this file. The crate's `src/*.rs` became this module's files; its
//! examples, CI and Cargo files were left out. What changed from upstream
//! is listed under *Changes from upstream* below; `win.rs` is this
//! crate's only user of it.
//!
//! # Changes from upstream
//!
//! - Paths: `crate::` became `crate::asio::maolan::`; crate-level lint
//!   attributes became this module's; dead code and unused re-exports
//!   are allowed (it is kept whole, not trimmed to what `win.rs` calls);
//!   formatted with this workspace's rustfmt; the quick start below is
//!   text, not a doc test.
//! - `stream`: the state the driver's thread and the host's share is
//!   reached only by `&` (upstream made a `&mut` of it from the global
//!   pointer while `Stream` held it): the rate and the news are atomics,
//!   what only the buffer switch touches is in an `UnsafeCell`, and the
//!   stream holds the state by raw pointer, not a `Box`.
//! - `stream`: the callback table given to `createBuffers` is a static
//!   (upstream gave a pointer to a local, which a driver keeps and calls
//!   through after it is gone). The fake now keeps the pointer too.
//! - `stream`: a stream owns its driver (`Driver::stream` takes it by
//!   value; upstream borrowed it, so a stream and its driver could not
//!   be held side by side). `Stream::driver` lends it.
//! - `stream`: a buffer switch for a half other than 0 or 1 is ignored;
//!   a null `ASIOTime` is a switch without time; the negotiated size
//!   reported is the one the buffers were made at (upstream kept the
//!   first try's after a retry at the preferred size).
//! - `driver` and `stream`: buffer granularity as the ABI means it, -1
//!   powers of two and 0 one size only (upstream had them the other way
//!   round); `BufferSizes::is_continuous` became `is_fixed`.
//! - `driver`: `Driver::open` and `Driver::init` take the host's window
//!   handle for `init` (upstream always gave null).
//! - `com`, `driver`: IASIO is asked for by the driver's CLSID first, the
//!   ABI-wide IID only if that fails (`driver::query_iasio`; upstream
//!   asked the IID first).
//! - `registry`: only the registry view of this process's bitness is
//!   read (`registry::views`; upstream read both, listing 32-bit drivers
//!   a 64-bit process can't load).
//! - `fake`: records the IIDs asked, answers a CLSID of its own, keeps
//!   the callback table by pointer, defaults to granularity -1.
//!
//! # Upstream's overview
//!
//! `maolan-asio` enumerates installed ASIO drivers, opens duplex streams
//! against them, and runs the buffer-switch callback loop — without the
//! Steinberg ASIO SDK in the dependency tree and without a C/C++ build
//! step. It is the Windows audio backend building block for the
//! [Maolan](https://maolan.rs) DAW, but is usable standalone.
//!
//! # Protocol overview
//!
//! ASIO drivers are in-process COM servers registered under
//! `HKLM\SOFTWARE\ASIO`. A host session looks like this:
//!
//! 1. **Discover** drivers with [`drivers`] ([`registry`]).
//! 2. **Initialize** COM on the thread (`com::initialize`) and open the
//!    driver with `Driver::open` ([`driver`]). Opening instantiates the
//!    COM object, queries it for the `IASIO` interface, and calls
//!    `init()`.
//! 3. **Negotiate** channel inventory, sample rate, and buffer size via
//!    the query methods on [`Driver`].
//! 4. **Open a stream** with `Driver::stream` ([`stream`]): allocates
//!    driver buffers, installs the callback table, and probes
//!    `outputReady()` support.
//! 5. **Start** the stream; the driver then invokes the callback on its
//!    buffer-switch thread for every half-buffer. Converted `f32`
//!    channel buffers are presented in [`CallbackContext`]; events such
//!    as reset requests accumulate in [`Stream::take_events`].
//! 6. **Drop** the stream: the engine stops and the buffers are
//!    released automatically.
//!
//! # Threading and real-time rules
//!
//! Everything happens on the thread that owns the COM apartment: the
//! [`Driver`] and [`Stream`] are neither `Send` nor `Sync`. The user
//! callback runs on the driver's buffer-switch thread and must not
//! allocate, block, or take locks for a significant time.
//!
//! Because the ABI's `ASIOCallbacks` table has no user-data pointer, only
//! one stream can be active per process (the same limitation as other
//! ASIO hosts); a second [`Driver::stream`] call returns
//! [`StreamError::Busy`].
//!
//! # Quick start
//!
//! ```text
//! # #[cfg(windows)]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use maolan_asio::{Driver, StreamConfig, drivers};
//!
//! let info = drivers()?.into_iter().next().expect("no ASIO drivers");
//! let guard = maolan_asio::com::initialize()
//!     .map_err(|e| std::io::Error::from_raw_os_error(e.0))?;
//! let mut driver = Driver::open(&info, &guard)?;
//! let config = StreamConfig::for_device(&driver, 48_000.0, 512)?;
//! let mut stream = driver.stream(&config, |mut ctx| {
//!     for ch in 0..ctx.num_outputs() {
//!         for sample in ctx.output(ch) {
//!             *sample = 0.0;
//!         }
//!     }
//! })?;
//! stream.start()?;
//! // ... run ...
//! stream.stop()?;
//! # Ok(())
//! # }
//! # #[cfg(not(windows))]
//! # fn main() {
//! #     println!("ASIO is only available on Windows");
//! # }
//! ```
//!
//! # Platform support
//!
//! Driver discovery and COM instantiation are Windows-only. The state
//! machine itself is platform-independent (it talks to a raw driver
//! vtable), so the crate compiles everywhere and its test suite runs on
//! any platform.
//!
//! # Testing policy
//!
//! No test in this repository requires audio hardware or a real ASIO
//! driver: tests install an in-memory fake driver behind the raw vtable.
//! See `TESTING.md` for details.
//!
//! # Provenance
//!
//! Interface definitions were derived from the publicly documented ASIO
//! ABI for the purpose of interoperability. This crate contains no
//! Steinberg SDK code. ASIO is a trademark of Steinberg Media
//! Technologies GmbH.

#![deny(unsafe_op_in_unsafe_fn)]
#![allow(dead_code, unused_imports)]

pub mod abi;
#[cfg(windows)]
pub mod com;
mod convert;
pub mod driver;
pub mod error;
pub mod registry;
pub mod stream;

#[cfg(test)]
pub(crate) mod fake;

pub use driver::{BufferSizes, ChannelInfo, Driver, SampleType};
pub use error::{AsioError, StreamError};
pub use registry::{DriverInfo, drivers};
pub use stream::{CallbackContext, Stream, StreamConfig, StreamTime};
