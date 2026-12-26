# simply-audio-capture

Capture any audio device by name, inputs and outputs alike, through one call.

The rule ([`resolve`]):

* a device with **input channels** is captured as an input, through cpal;
* an **output-only** device (speakers, headphones, a display, a Multi-Output Device) is captured by tapping what the Mac plays on it: a CoreAudio process tap of every process **but this one** (a program never records its own playback), mixed to stereo and **not muted** unless [`start_with_mute`] asks for it, inside a private aggregate device this process reads like an input (macOS 14.2+);
* `""` is the current default output, tapped, and **followed**: when the Mac's default output changes mid-tap the tap moves to the new device (a clean restart, the same sink) and the stream carries on.

Either way the device runs at its own rate (nothing on the machine is retuned) and the frames are resampled to the rate asked for, if it differs, before they reach the sink.

```rust,no_run
let devices = simply_audio_capture::list_devices();
let source = simply_audio_capture::resolve(&devices, "")?; // the default output
let capture = simply_audio_capture::start(&source, 48_000, 2, |frames: &[f32], _ns: u64| {
    // interleaved stereo at 48 kHz; runs on the audio thread
})?;
std::thread::sleep(std::time::Duration::from_secs(2));
drop(capture); // stops; the tap and its aggregate device are destroyed
# Ok::<(), simply_audio_capture::Error>(())
```

## Tapping applications

[`start_app`] taps **applications** rather than a device, so an app's audio reaches this process without Loopback or BlackHole (macOS 14.2+):

* [`Apps::Only`]: these apps (by bundle id, executable name or pid; one or several), mixed to stereo, wherever they play;
* [`Apps::AllExcept`]: every process except these (leave yourself out, [`App::This`], so your own output doesn't feed back).

[`App::PlayingInto`] names processes by the output device they play into (a device UID prefix), and is re-read the moment one moves: a program with its own virtual devices leaves out what already reaches it through them, so the tap doesn't carry it twice.

The capture **follows** the apps. While none of them runs it reports [`AppStatus::Waiting`]; it attaches when one starts, and makes a new tap when one restarts. A tapped app that exits, a clock device that disappears, or a tap that stops calling back is reported in [`AppCapture::status`] and [`AppCapture::error`], never as silence.

[`start_app_channels`] takes the same [`AppTap`] but keeps the apps apart: each process gets a tap of its own, from when it starts playing until it exits or has been quiet for [`CHANNEL_HOLD`]. An [`AppSinks`] hears each channel start (and hands back its sink) and stop; [`AppChannels::status`] lists them.

```rust,no_run
use simply_audio_capture::{App, AppTap, Mute};
let tap = AppTap::only([App::parse("com.algoriddim.djay-iphone-free")]).with_mute(Mute::Unmuted);
let capture = simply_audio_capture::start_app(&tap, 48_000, 2, |frames: &[f32], _ns: u64| {
    // the same sink as start's: interleaved stereo at 48 kHz, host-clock ns
})?;
println!("{}", capture.status()); // "waiting for com.algoriddim.djay-iphone-free", or "tapping djay Pro (pid 412) at 48000 Hz"
# Ok::<(), simply_audio_capture::Error>(())
```

## Platform

The taps run on **macOS 14.2+** (CoreAudio process taps) and **Windows 11** (WASAPI loopback). Elsewhere the code compiles and devices are captured like any other cpal project, but `Tap` is never resolved and app taps fail at once. `cargo check --workspace --all-targets --target x86_64-pc-windows-msvc` is the check from a Mac.

On Windows the tap of the default output (`""`) is process loopback in exclude mode over this process's tree: it hears every other process and never this one, and delivers silence while nothing plays. A tap of an output by name is endpoint loopback, kept delivering by a silent stream of its own while nothing plays, and it hears this process too; an app tap is process loopback of the app's process tree, wherever it plays. Windows has no tap mute and no "everything except": a muted app or device tap and `Apps::AllExcept` are refused with `ErrorKind::Unsupported`. Apps playing through ASIO or exclusive mode can't be tapped.

On Windows an installed **ASIO driver** is an input like any other, by the name it registered: `list_devices` lists it, `start` reads its first channels through the driver itself, at the driver's own rate and buffer size (never retuned, resampled to the rate asked for). One driver is read at a time, all its inputs streaming, and every capture of it shares that stream. A driver another app holds is refused, saying so. `asio_drivers` reads each driver's channels, rate and buffer size, `is_asio` tells a driver's name, `watch_asio` says when a driver reports a new rate or buffer size (its stream is made again by itself), and `Capture::frames` is the driver's buffer size. The drivers are reached through their COM objects with [maolan-asio](https://github.com/maolan/asio) 0.0.1, vendored in `src/asio/maolan/` (BSD 2-Clause; its `LICENSE` there must be reproduced in the documentation of a binary built with it): no Steinberg SDK is built in. ASIO is a trademark of Steinberg Media Technologies GmbH, registered in Europe and other countries.

`tests/windows_tones.rs` checks it on a real audio engine: child processes play 997 Hz and 1499 Hz, and a spectrum says which tones each capture heard. On Windows: `cargo test -p simply-audio-capture --test windows_tones -- --ignored --test-threads=1`. The *Windows taps* GitHub workflow (run by hand) runs it on a hosted runner, with the Scream virtual sound card installed as its audio endpoint.

## Consumers

Used by `audiowatch-record` (which the `audiowatch` recorder uses) and tussen (pinned by rev). Both capture devices; tussen also taps applications (every app except tussen and its virtual devices).

## Depending on it

```toml
[dependencies]
simply-audio-capture = { git = "https://github.com/simply-audio/music-rs.git" }
```

## Licence

MIT — see [LICENSE](../../LICENSE).
