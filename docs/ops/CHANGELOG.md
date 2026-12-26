# Changelog

What got added, per landing — dated with a clock and the jj change id. The entry
format is stated once in AGENTS.md §2.

## Unreleased

## 1.5.0 — 2026-12-26

#### ASIO drivers are inputs on Windows · 2026-12-26 15:54 · splqkkzm

- **An installed ASIO driver is an input like any other, by its name.**
  `list_devices` lists it, `start(Source::Input(name))` reads its first
  channels through the driver itself, at the driver's own rate and buffer
  size (never retuned, so another app on a multi-client driver hears no
  change), resampled to the rate asked for. Two captures of one driver
  share its one stream. A driver another app holds is refused, saying so.
- **New:** `asio_drivers()` (each driver's channels, rate, buffer size and
  class id), `is_asio(name)`, `watch_asio(changed)` (a driver's new rate or
  buffer size; its stream is remade by itself) and `Capture::frames()`.
- The drivers are reached through their COM objects, with no Steinberg SDK
  built in: maolan-asio 0.0.1 (BSD 2-Clause) is vendored into the crate,
  its licence beside it in `src/asio/maolan/LICENSE`, which a binary built
  with it must reproduce in its documentation. Fixed there: a driver now
  keeps a callback table that outlives the stream, is given a window at
  `init`, is asked for its interface by its own class id first, and only
  drivers of the process's own bitness are listed.
- ASIO is a trademark of Steinberg Media Technologies GmbH, registered in
  Europe and other countries.

#### `resolve` gives the default output as a followed tap · 2026-12-26 15:54 · xxoulxmm

- **`resolve(devices, "")` is `Source::Tap("")`**, the default output
  followed as it changes, on every platform; it used to name the default
  it found. On Windows a tap of an output by its name is endpoint loopback,
  which hears this program too, so a caller tapping the default through
  `resolve` heard itself. It no longer fails when no default output is
  listed; `start` says so instead.

#### Built with Rust 1.97.1 · 2026-12-23 12:53 · vnmyymns

Nothing changes for you; the toolchain moves so agent-core can use current jj-lib.

#### Builds on Rust 1.95 · 2026-12-21 07:06 · nkrmvqwq

The workspace now pins Rust 1.95.0 (`rust-toolchain.toml`) and declares `rust-version = "1.95"`, the same compiler as the other simply.audio repos. Nothing changes for you at runtime; building needs Rust 1.95, which rustup fetches on its own.

## 1.4.1 — 2026-11-29

#### On Windows, a tap of the default output leaves you out · 2026-11-29 13:41 · wupmypsz

- **Tapping the default output on Windows no longer records the program
  doing the tapping.** `Source::Tap("")` hears every other process playing
  and never this one, or a child process it started, so a program that taps
  the speakers and plays back through them doesn't hear its own playback
  coming round again. It still moves with the default output when that
  changes, and still delivers silence while nothing plays.
- **A tap of an output by name is unchanged on Windows and says so:** it
  hears everything playing on that output, this program included, even
  when the name is the default output's. Tap `""` to leave yourself out.

## 1.4.0 — 2026-11-28

#### A tap of your speakers leaves you out, and can silence what it taps · 2026-11-28 19:50 · ztnosqvr

- **Tapping an output never records the program doing the tapping.** A tap
  of a named output, or of the default output as it follows it, hears every
  process playing there except the one that made the tap. A program that
  taps the speakers and plays back through them no longer hears its own
  playback coming round again.
- **A device tap can mute what it taps**, as an app tap can:
  `start_with_mute(source, Mute::Muted, …)` captures everything playing on
  the device and silences it there, so you hear it once, through the
  program. The program's own playback is not tapped, so it is not muted.
  `start` is unchanged: not muted. An input can't be muted, and says so.

#### Output and app taps on Windows · 2026-11-28 19:48 · xtwmotmu

- **Tapping an output works on Windows**, through the same calls as on the
  Mac: `list_devices` lists the outputs, `start(Source::Tap(name))` taps
  one, and `Source::Tap("")` taps the default output and moves with it
  when it changes. A tap keeps delivering, as silence, while nothing
  plays, so silence never reads as a stalled tap.
- **Tapping apps works on Windows**: `start_app` taps the apps named
  (by executable, `Spotify` or `Spotify.exe`, or by pid), each with its
  child processes, wherever they play, several apps summed into one
  stream; `start_app_channels` gives each app its own channel.
  `list_apps` lists every process with audio.
- **What Windows can't do is refused with a message**, not faked: a muted
  tap, of an app or a device (muting an app on Windows silences what is
  tapped of it too), and "every app except these". A tap of an output
  on Windows hears this program's own playback too. Apps playing through ASIO or exclusive
  mode can't be tapped on Windows at all.
- A two-tone test checks it on a real Windows audio engine (`tests/windows_tones.rs`,
  `wmplusxs`), and a hand-run GitHub workflow runs it on x64 and ARM64
  runners given a virtual sound card (`xxwmvvmo`). Nothing changes on
  the Mac.

## 1.3.0 — 2026-11-26

#### Taps take the I/O buffer size asked for, and stop resampling a device against itself · 2026-11-26 05:06 · puyswytv

- **`set_tap_buffer_frames(Some(n))` sets the I/O buffer size of every
  tap**, device and app taps alike, for the whole process. A program that
  asks each device it opens for a buffer size can now ask the taps too:
  each tap's private aggregate device used to get macOS's default of 512
  frames whatever was asked. A tap made later asks as it is made; a tap
  already running changes size in place, without being made again.
  `None` gives each tap the size it was made with.
- **A tap of the device that clocks it is no longer drift compensated.**
  A device tap, and an app tap scoped to the device it is clocked by, run
  on that device's own clock, so CoreAudio had nothing to correct and
  ran a resampler on them anyway. A tap of apps wherever they play keeps
  drift compensation, since its audio may come off another clock.

## 1.2.2 — 2026-11-26

#### App taps ask CoreAudio about the one app that changed · 2026-11-26 00:26 · wsmsspoq

- **An app tap no longer re-reads every audio process when one of them
  changes.** Browsers and chat apps start and stop audio sessions all the
  time, and each one used to make the tap ask CoreAudio about every
  process again, which kept `coreaudiod` busy. Now an app starting,
  stopping or moving costs one question about that app; an app becoming or
  stopping being an audio client costs the list and the new app, nothing
  about the others; a device coming or going costs no process question at
  all.
- A burst of changes (a browser opening several sessions at once) costs one
  look: the tap waits a quarter of a second after the first before it
  looks. An app that starts playing is picked up that much later.
- Where CoreAudio refuses a listener on one app, only that app is read
  again every 5 s, not the whole list.

## 1.2.1 — 2026-11-25

#### App taps wait to be told, and `list_devices` stops listing their own aggregate · 2026-11-25 23:56 · pnwxskyq

- **An app tap no longer asks CoreAudio about every audio process twice a
  second.** It reads the process list again only when CoreAudio says
  something changed: an app became or stopped being an audio client, started
  or stopped playing, or moved to other devices, or a device came or went.
  An app that starts playing is picked up the moment CoreAudio says so,
  rather than at the next half-second look. The half-second tick stays for
  the health check (a stalled tap, a vanished clock device), and reads no
  process list. Where CoreAudio refuses a listener, that follower reads the
  list again every 5 s instead.
- Fixed: a tap following a process's playing state listened to
  `kAudioProcessPropertyIsRunningOutput`, which CoreAudio never announces
  (measured on macOS 26.6); the half-second poll hid it. It now listens to
  `kAudioProcessPropertyIsRunning` and the process's devices, which are.
- **`list_devices` leaves out the private aggregate device a tap makes**
  (`simply-audio-capture tap`, a new UID each time a tap is made again), so
  a consumer no longer sees a device change every time a tap is remade. It
  is known by its UID prefix, not its name. Nothing else about the list
  changes.

## 1.2.0 — 2026-11-12

#### The repo lives at `simply-audio/music-rs`; `audiowatch` on simply-api 0.2.0 · 2026-11-12 21:55 · lnuxzxzt, vsttvmtk

- Git dependencies and links point at https://github.com/simply-audio; pin
  `tag = "v1.2.0"` there. Each crate ships a README of its own.
- `audiowatch` builds on `simply-api` `v0.2.0`. Nothing changes for you.

#### `simply-audio-device` tests skip a device-less Linux machine (`AUDIO-DEVICE`) · 2026-11-12 21:11 · tlzzxrus

- The default-device tests now skip, rather than fail, on a Linux machine with no sound card, where ALSA still names a "default" device that opens nothing. Nothing changes for you; this is what keeps headless CI green. It brings across the one thing flux's copy of the crate had that this one lacked, so flux can drop its copy.

#### An app tap says when it reconnected · 2026-11-11 08:06 · wltvulrr

- **Added: `AppCapture::remade()`** and the `Remade` it returns: when a running
  app tap went bad while its apps were still wanted (it stopped calling back
  while one played, as after the Mac sleeps, or its clock device disappeared)
  and was made again, how many times so far, and why the last time. The status
  goes from tapping to tapping meanwhile, so this is what lets a UI say the tap
  reconnected. Additive: `AppStatus` is unchanged.

#### Audio capture, device selection and audiowatch live here · 2026-11-09 16:39 · rzsplyly

- **Added: `simply-audio-device` and `simply-audio-capture`**, the audio half
  of the floor beside MIDI, Link and OSC: devices by name, their inputs, what an
  output or an application plays (CoreAudio process taps, macOS 14.2+),
  resampled to the rate asked for. Same API as audiowatch's `main` at
  `dcca30ef`; tussen can take them from this repository by git rev.
- **Added: `audiowatch`**, the tool (macOS): names the process that put audio
  on an output, and records any device's channels to WAV over MCP or a command
  line; with `audiowatch-record` and `audiowatch-clock` beneath it.
  `cargo build -p audiowatch --release`.
- Off macOS everything still builds: the taps are absent, `audiowatch` keeps
  only its recorder, and `./install` leaves it out.

## 1.1.0 — 2026-10-26

#### `simply-link` can move the beat, not only the tempo (`LINK-PHASE`) · 2026-10-26 06:55 · rlkrvzmz

- **Added: three verbs after Ableton's `SessionState`**, on `Link` and on the
  pure `session::Engine`, with `propose_tempo`'s threading and its `at` (host
  µs):
  - `request_beat_at(beat, at, quantum)` (Ableton's `requestBeatAtTime`, the
    polite one). Alone in a session, it moves the session so `beat` falls at
    `at`. With peers it moves nothing they see and sends nothing: it renumbers
    our own beats by whole quanta, so `beat` lands at the first moment from
    `at` on when the session's phase is `beat`'s.
  - `force_beat_at(beat, at, quantum)` (`forceBeatAtTime`, the rude one). It
    shifts the session's line by less than half a quantum so `beat`'s phase
    lands at `at` for **every** peer, and broadcasts it like a tempo change:
    the same tempo, re-anchored. Our own beat at `at` is `beat` exactly.
  - `propose_timeline(bpm, beat, at, quantum)`: tempo and force in one commit
    and one broadcast, so no peer ever holds the new tempo without the new
    phase. The bridge will mostly call this one.
- **A forced line is anchored to be adopted.** Its beat origin is at least one
  beat past the old line's (Ableton's `updateSessionTimelineFromClient` rule,
  `Timeline::committed_after`), so every peer, an Ableton one included, takes
  it even when the beat moves back. The line itself is unchanged by the
  re-anchoring, to within a µs.
- **Beat numbers are now each peer's own; the phase is shared.** The
  engine keeps a local beat offset (our beats minus the session's, 0 until one
  of the verbs sets it; reset on found, join, merge and leave).
  `SessionState` is unchanged, field for field and answer for answer: it
  still counts the session's beats. The offset-aware answers are on a new
  `LocalBeats { state, beat_offset }` (`beat_at`, `host_at_beat`,
  `next_boundary` in our beats; `phase_at` from the session, so the offset
  never moves the phase), from `Link::local()` / `Engine::local()`, with
  `Link::beat_offset()` / `Engine::beat_offset()` beside them. New helpers:
  `timeline::{next_phase_match, closest_phase_match}`,
  `Timeline::{shifted, committed_after}`.
- **Forcing is anti-social; the crate docs say so.** It moves every other
  app's beat: a DJ sees their phase jump mid-mix. tussen should force only when
  a hub bridges its local Link session to the mesh timeline as that timeline's
  follower, never by default.
- **Additive only, so 1.1.0.** Nothing existing changed shape or meaning:
  tussen's and flux's hand-built `SessionState { .. }` literals still compile,
  and `tests/api_compat.rs` builds one with exactly 1.0.1's fields to keep it
  that way.
- Tests: 10 new unit tests: force alone, force with a peer (either peer
  forcing, behind and past the old anchor, quanta 4, 3 and 1), request with a
  peer, force across a tempo change, `propose_timeline` as one broadcast, a
  wire round-trip, quantum 0, an Ableton-peer model adopting a forced beat, and
  two for the timeline helpers. "Nothing before joining" now covers the three
  verbs. Plus one two-peer loopback test on a private group with a TTL of 0:
  force, request, then `propose_timeline`. And `tests/api_compat.rs`: a
  1.0.1-shaped `SessionState` literal, and `LocalBeats` beside it.

## 1.0.1 — 2026-10-21

#### `simply-link` peers no longer start a multicast storm when two tempo changes cross (`LINK-STORM`) · 2026-10-21 18:01 · ponkkpuy

- **Fixed: two members proposing different tempos at the same moment swapped
  timelines forever.** Each one adopted the other's change and re-announced it
  at once, so the pair traded timelines at network round-trip speed. On
  2026-10-21 three tussen hubs on one LAN were sending ~10 000 Link `alive`
  multicasts a second each at ~110 % CPU. That drowned the network stack: the
  tussen hub's RTP audio lost ~45 % of its packets ("short pieces of audio
  then silence" in `replay`), and this crate's own loopback measurement test
  failed. The loop dates from the crates' move-in from flux (`kzkwnxsv`).
- **A member's timeline is adopted only when it is newer than ours**
  (`Timeline::newer_than`: the later beat origin wins, as in Ableton's
  `updateTimeline`, with a tie going to the later time origin and then the
  slower tempo). It is a total order, so every peer settles on the same line
  whatever order the announcements arrive in. A change proposed for a moment
  before the session's current line now gives way everywhere, the proposer
  included, instead of leaving it on a timeline of its own.
- **Adopted changes are passed on at most once per `REANNOUNCE_MIN` (50 ms)**,
  Ableton's broadcast minimum. A change that arrives in between goes out with
  the next tick. It's a safety net: however the rules fail, a peer's
  announcements stay countable. Our own proposals still go out at once.
- In the regression test, two crossing proposals took 20 002 multicasts in one
  simulated second and never agreed before the fix. After it, they agree on
  arrival (100 µs) with 9 multicasts.

## 1.0.0 — 2026-10-19

#### The Link-to-MIDI-clock binary is `simply-link` · 2026-10-19 23:29 · tmokkqxz

- **Renamed: `link-midi` → `simply-link`**, matching `simply-osc`. Same
  commands (`ports`, `session`, `listen`, `run`); `./install simply-link`
  installs it. The crate is still `simply-link-midi`. Reinstall and delete
  any old `link-midi` from your path.

#### `./install` puts the binaries on your machine (`MUSIC-INSTALL`) · 2026-10-19 23:22 · ymwqyukp

- **Added: `./install` at the repo root.** It builds every binary in the
  workspace in release (today `link-midi` and `simply-osc`) and copies them
  into `~/.local/bin` on macOS and Linux. `./install link-midi` installs just
  the named ones; `--prefix DIR` (or `PREFIX=DIR`) installs into `DIR/bin`;
  `--list` prints what the workspace builds; `--uninstall` removes them again.
- The list comes from `cargo metadata`, so a new binary is installed without
  editing the script. If the destination is not on your `PATH` it prints the
  `export PATH=…` line to add, and never touches your shell's startup files.
- It is a POSIX `sh` script (checked under macOS bash 3.2, zsh and dash;
  shellcheck clean). Build-and-copy rather than `cargo install`: it reuses the
  workspace's `target/` and `Cargo.lock` instead of a cold build per crate.

#### `simply-link` meets Ableton's peers properly: pongs name their session, the older session wins (`LINK-JOIN`) · 2026-10-19 19:50 · rpqxqswk

- **Fixed: no Ableton peer could join a session through ours.** A pong now
  carries the responder's session (`sess`). Ableton's Link drops any pong
  that does not name the session it is measuring, so djay, Live or a
  TouchDesigner Link CHOP switched on after one of our founders stayed in a
  session of its own. `measure::pong`, `measure::sample` and `burst` now take
  the session, and a pong for another session is not a sample.
- **Changed: two sessions meeting merge by Link's own rule.** Every joined
  peer measures each foreign session it has not decided on, and the older
  session wins (ghost time ahead by more than 0.5 s, or within that margin
  the id that sorts first). The old rule — a lone founder yielding to a
  smaller id — could leave the two sides each waiting for the other.
- **Changed: a founder's ghost clock starts at 0** when it founds, as an
  Ableton peer's does, so ghost time reads as the session's age.
- Tests: a model of an Ableton peer (`src/reference.rs`) in a room with the
  engine — a DJ switching Link on after a founder, a founder started after a
  DJ, and both measuring each other at once, in both id orders; the first
  fails on the old code. Socket tests: a founder measured the way an Ableton
  peer measures it, and a late founding peer following three tempo changes.

#### `link-midi` exits quietly when its reader hangs up · 2026-10-16 05:02 · xswwsutm

- `link-midi listen | head` (and `session`, `ports`, `run --dry-run`) panicked
  with "failed printing to stdout: Broken pipe" once the reader closed. Every
  stdout line now goes through an `out!` macro that exits 0 on `BrokenPipe`,
  and exits 1 with a message on any other write error. `simply-osc` writes
  nothing to stdout, so it was never affected.
- Test `tests/broken_pipe.rs`: spawns `link-midi listen`, closes its stdout
  straight away, and expects status 0 with no panic. It fails on the old
  binary.

#### `link-midi` across machines: an interface already in the group counts as joined (`LINK-MIDI-NET`) · 2026-10-16 04:40 · zrlqzqlx

- **Audited for cross-machine following; it already worked.** Discovery joins
  224.76.78.75:20808 on every up, non-point-to-point IPv4 interface (Wi-Fi,
  Ethernet, bridges, loopback), on a socket bound to `0.0.0.0` with address
  and port reuse. Every announcement leaves each interface with
  `IP_MULTICAST_IF` set, TTL 1, and loop on, and carries that interface's own
  address as its `mep4` (never 127.0.0.1 off-machine). Unicast answers name the
  address the peer reaches us at. The responder binds `0.0.0.0`. Interfaces are
  re-read every 5 s.
- **One fix in `simply-link`'s `join`:** `EADDRINUSE` from `IP_ADD_MEMBERSHIP`
  now counts as joined. Membership belongs to the interface, not to the address.
  When Wi-Fi rejoins with a new address, the old membership is still there, so
  the rescan's join failed and that interface was retried every 5 s and never
  announced on again. An alias address had the same problem. Unit-tested on
  loopback; the Wi-Fi case itself needs a real address change to watch.
- **`simply-link` example `founder`**: founds a session on one interface
  address (TTL 0) and steps its tempo. This is the stand-in "other machine".
  Witnessed: `link-midi session` and `run --dry-run` followed it at
  100 → 110 → 125 BPM over en0's address (192.168.55.119), with no loopback
  path offered.
- `link-midi` README: "Proving it across machines", the two-laptop procedure.

135 tests passed / 0 failed / 1 ignored; clippy 0 warnings; fmt clean.

#### `simply-midi` decodes program change, and re-exports the port matcher (`MIDI-PC`) · 2026-10-10 21:25 · ytrumrsl

- **`MidiMessage::ProgramChange { channel, program }`** — 0xC0, the one
  channel-voice message the decoder skipped. It names a sound, not a knob
  position, so `source()` is `None`, exactly like the note messages. Additive:
  no existing variant or test changed meaning. The tussen hub's MIDI engine
  publishes a `program` signal and until now only its fake-MIDI path could
  produce one.
- **`simply_midi::name_matches`** — the port matcher re-exported from
  `simply-midi-clock` (already a dependency, and the reason it is one), so a
  consumer filtering port names by the same rule as `input::open_inputs` does
  not grow its own copy.

134 tests passed / 0 failed / 1 ignored; clippy 0 warnings; fmt clean.

#### The protocol-floor crates move in from flux (`MIDIMOVE`) · 2026-10-10 19:50 · kzkwnxsv

- **Five crates join the workspace**, moved from flux so any project can take
  them without flux: `simply-osc` (OSC 1.0 — wire format, pattern matching,
  UDP receiver, and the `simply-osc` CLI sender), `simply-link` (Ableton Link
  — our own implementation of the protocol), `simply-midi-clock` (MIDI beat
  clock messages, pacing, output-port selection), `simply-link-midi` (the
  `link-midi` bridge binary), and `simply-midi` (MIDI 1.0 channel-voice
  decoding and midir device input, freshly split out of flux-midi — every
  entry point takes the midir client name, because the name a port is
  registered under belongs to the host application).
- Fresh 0.1.0 releases in this home; flux keeps the history and now takes
  them by path (git once published). Workspace gains `midir`, `socket2`,
  `if-addrs`, `ctrlc` — each justified in the manifest comment and needed by
  exactly one crate.
- `rustfmt.toml` added (the house style both consumer repos already format
  to) and one fmt sweep, so `cargo fmt --check` passes workspace-wide.
- The top-level README's crate table covers all six crates and names the
  two binaries (`link-midi`, `simply-osc`) with a run line each; the two
  binary crates carry their own READMEs with the details.

133 tests passed / 0 failed / 1 ignored; clippy 0 warnings; fmt clean.

#### Multi-channel CC support and per-note expression doc update (`I-53`, `I-91`) · 2026-09-06 18:10 · xrlntslz

- **Multi-channel CC lanes (`I-53`)**: `CompositeFugue.ccs` is now keyed by `CcTarget`, which deserializes both plain controller numbers (`"74"`) and channel-qualified pairs (`"channel:controller"` like `"1:74"`). Serialization formats channel 0 as `"{controller}"` preserving byte-identical backwards compatibility. `CompositeFugue::compile()` passes `target.channel` to `FugueEvent::Cc` instead of hardcoding `channel: 0`.
- **Per-note expression doc update (`I-91`)**: Updated `lib.rs`, `types.rs` (`PerNotePitchBend`, `PerNotePressure`), and `composite.rs` comments to reflect that both Flux and Nexus render per-note expressions.

38 tests (was 35); `cargo clippy --workspace --all-targets` 0 warnings; 12-fixture wire-compat gate green unchanged.

#### `output_format` closes, and note-offs sort first (`FUGUENEXUS-2`) · 2026-09-04 19:08 · prrqtusm

The two shared-crate changes nexus needs to follow FUGUE-API.md §6's ruling.
Deliberately the smallest pair that unblocks it, because consumers take this
crate by git URL and nothing here is visible to them until it is pushed.

- **`output_format` is an enum** — `OutputFormat::{File, WavBase64}`,
  `#[serde(rename_all = "snake_case")]`, defaulting to `File` (§6.6). Both
  spellings that worked parse unchanged and round-trip to the same bytes;
  **anything else is now a deserialize error naming both**. It was a bare
  `Option<String>` that only ever tested for `"file"`, so `"wav"`, `"File"` or
  a typo fell silently through to base64 and returned tens of megabytes of
  inline audio. This is the one place the compatibility rule is knowingly
  broken: such JSON parsed, but it never meant what its author typed (§3.5).
  The field stays `Option` so a host can tell an explicit `file` from silence;
  `RenderAudioRequest::output_format()` resolves the absent case once, so no
  consumer spells the default again.
- **`compile()` sorts by `(beat_offset, is_note_on)`** (flux's `I-54`). Ties
  used to fall to stable-sort insertion order — `raw_events`, notes, ccs,
  params — so a same-pitch retrigger at a note boundary compiled *on then off*
  and a host emitting the compiled order as MIDI killed the note it had just
  started: one audible note where the fugue says two. Flux never saw it because
  `NoteEdge::order()` re-sorts whatever it receives; nexus did.
  `FugueEvent::is_note_on()` holds the rule, on the event rather than in one
  host's renderer, because both hosts sort on it. Everything that is neither
  edge — a CC, a param, an expression point — keeps its place ahead of the note
  it sets up.

**This changes what already-valid JSON sounds like** on any host that renders
the compiled order directly, and it changes where a request with no
`output_format` sends its audio. Both were ruled, not assumed.

35 tests (was 29); `cargo clippy --workspace --all-targets` 0 warnings; the
12-fixture wire-compat gate green and **unchanged** — the sort is not a parse.

#### Two corrections to the superset (`FUGUECRATE`) · 2026-09-03 22:29 · tvmrstly

Both were found while building the superset, filed rather than fixed, and
released by Chris on 2026-09-03. The 12-fixture wire-compat gate is green
**unchanged** across both — the proof that nothing already accepted moved.

- **The crate re-parses its own serialized output.** It did not before. The
  `#[serde(untagged)]` helpers for `NoteItem`, `CcPointItem` and
  `ParamPointItem` typed their array arm `serde_json::Value`, which matches a
  JSON *object* too — so the object form that `Serialize` emits was swallowed
  by the array arm and then failed inside it. `from_str(to_string(f))` failed
  for any fugue with notes, CCs or params, and the object form that those
  types' doc comments and nexus's `AI_SAMPLER_MCP.md:43` advertise had never
  worked. The arms are now `Vec<serde_json::Value>`, disjoint by shape.
  **Additive**: JSON that used to error now parses; nothing that parsed
  changed meaning, and `malformed_points_are_still_rejected` pins that the
  array form did not get looser.
- **A per-note lane's `interpolation` is the default for points that name no
  curve of their own** — Droplets' semantics for `CompactPitchBend`, which is
  where the shape came from. Distinguishing *absent* from an explicit `"none"`
  needs a curve that can be absent, so per-note lanes get their own point type,
  `PerNotePoint` (`{beat, value, curve: Option<InterpolationMode>}`), instead of
  reusing `ParamPointItem`. Resolution is two levels and no more: the point's
  curve wins, else the lane's. **`ccs` and `params` are untouched** — a
  fugue-level curve default is a third level and stays rejected (FUGUE-API.md
  §2.3).

Along the way the `[beat, value, curve?]` array form — which was written out
three times and would have become four — moved into one `parse_point_array`
helper, parameterised by how each kind reads its value. Error messages are
byte-identical.

29 tests (was 24); `cargo clippy --workspace --all-targets` 0 warnings. Both
`known_defect_*` tests are gone, replaced by the positive properties they stood
in for: `a_fugue_survives_its_own_serialization` over all 12 fixtures,
`the_documented_object_form_parses_and_agrees_with_the_array_form`,
`every_superset_field_round_trips` (now over *every* field, with clippy
enforcing that a new field breaks it until round-tripped), and
`an_inherited_curve_survives_a_round_trip_as_an_absence`.

#### `simply-fugue`, widened into the shared superset (`FUGUECRATE`) · 2026-09-03 22:11 · zskpmwqu

The fugue wire format both Nexus and Flux will speak. Additive only: every new
field is `#[serde(default)]` and skipped when unused, every new spelling is a
`#[serde(alias)]`, and nothing that existed changed spelling, default, or
meaning.

- **Modes**: `LoopMode::Times(n)` (`{"times": 4}`) and `QuantizeMode::Bars(n)`
  (`{"bars": 4}`). `"forever"` now parses as `Loop`, `"immediate"` as `None`.
  `StartMode`, `CancelMode` and `InterpolationMode` are untouched — including
  `InterpolationMode`'s `None` (stepped) default.
- **Per-note expression**: `FugueEvent::PerNotePitchBend` (semitones) and
  `PerNotePressure`, both with a defaulted `interpolation`; and
  `CompositeFugue.pitch_bends` / `.pressures`, lists of `PerNoteLane`
  (`{note, channel, points, interpolation}`, `note` accepting `"C3"`).
  `compile()` emits one sparse event per point and extends `duration_beats` to
  cover them. **Nothing renders them yet on either host** — they are carried so
  a fugue crosses hosts, and the tool description must not promise they sound.
- **`CompositeFugue.tag`** and **`.cancel`** (`CancelTarget`: `"none"` ·
  `{"tag": "melody"}` · `"all"`) — the what-to-cancel axis, which is not the
  when-to-stop axis `CancelMode` already covers.
- **`FugueEvent::Cc.controller` also accepts `cc`**, Droplets' spelling.
- **`RenderAudioRequest` / `RenderAudioResponse` moved in** from
  `nexus-tools/src/types.rs`, so parity on the return leg is type identity
  rather than two structs kept in step by hand. The response gains `warnings`,
  `rms` and `peak_amplitude` (linear) — all skipped when unused, so nexus's
  serialized response is unchanged — and derives `Default`. `output_format`
  stays `Option<String>`.

**The gate is a fixture test, not a reading of the diff.** `tests/wire_compat.rs`
holds all 12 fugue JSONs that existed in nexus at the moment of the move — from
the crate's own tests, `instructions.md`, `AI_SAMPLER_MCP.md`, and the six
fugues nexus builds in Rust — each with what the **old** crate parsed it to,
recorded before a single superset change. 24 tests; `cargo clippy
--workspace --all-targets` 0 warnings.

**Found and not fixed**: the crate does not re-parse its own serialized output.
See @docs/ops/ISSUES.md.

#### Extracted from nexus into this repo (`FUGUECRATE`) · 2026-09-03 22:03 · mqksrwnl

`crates/simply-fugue` moved out of `~/projects/simply/nexus`, where it had been
vendored since 2026-09-01 and never pushed. Two repos now need the same fugue
JSON, so it lives in one neither owns. Moved verbatim — the only source change
was dropping `repository.workspace`, which this root does not define.
