# Plan: the UndeadSID VST3 instrument

> Status: milestones 1 to 4 in progress; the editor works in REAPER 7.86 on Linux x64, and the macOS build loads, shows its editor and plays in Ableton Live 12.4.25b3 on macOS 26.4.1 arm64 (user, 2026-12-14; the editor's half size there is fixed and confirmed). Windows has not been tried. State is saved with the project (format version 1). The plugin plays the chip through
> `sid-instrument` with 28 host parameters. The as-a-user archive pass of milestone 1 is
> postponed (user, 2026-12-12). The `sid-instrument` unit tests passed on 2026-12-12, before `Instrument::envelope` was added; the tests in this repository were first run on 2026-12-13: `sid-draw` 8, `sid-params` 5 and `sid-vst3` 3 (the state format) pass, after one wrong hand-written expectation in `sid-draw` (a line's pixels) was corrected to what Bresenham draws. `sid-editor` has no tests. Track progress in the checkboxes
> under "Milestones".

Proposed v0.1. Free and open source, Rust, Apache 2.0.

A musician should be able to download one archive, copy one plugin bundle, rescan, and play a SID instrument offline. A contributor should be able to build it with Cargo and the platform toolchain.

## Design constraints

- Keep the chip model and instrument free of external crates. Isolate VST3 integration in a separate crate.
- Target one direct external dependency for the wrapper. Review its transitive dependencies, licenses and build requirements before adopting it.
- Require no separate runtime downloads, installer, account, internet connection for synthesis, sample packs or background services.
- Keep paid signing credentials optional. Test the actual downloaded package before advertising platform support.

## Licensing

The `vst3` and SDK rows were confirmed against the published sources on 2026-12-12; the
record is in [dependencies.md](dependencies.md). The `baseview` and `softbuffer` rows are
still from web search results only.

| Piece                 | License                      | Note                                                   |
| --------------------- | ---------------------------- | ------------------------------------------------------ |
| VST 3 SDK (Steinberg) | MIT since 3.8 (October 2025) | Earlier versions were GPLv3 or Steinberg-proprietary   |
| `vst3` (vst3-rs)      | MIT OR Apache-2.0            | Bindings ship in the crate from 0.3.0                  |
| `baseview`            | MIT OR Apache-2.0            |                                                        |
| `softbuffer`          | MIT OR Apache-2.0            |                                                        |

All four are compatible with this project's Apache-2.0 license.

- Always use `vst3` 0.3.0 or later. From that version the build needs neither the Steinberg SDK nor libclang.
- Never use `vst3-sys` (RustAudio). It is a different crate and is GPLv3.
- Always confirm that the bindings in the pinned `vst3` version were generated from SDK 3.8 or later. `vst3` 0.3.0 was generated from 3.8.0.
- Never put "VST" in the product or company name. Using the name or logo is optional under MIT, but any use must follow Steinberg's usage guidelines. "VST3" as a format description is fine.
- Always ship a third-party notices file with the copyright notices of the SDK bindings and every linked crate. MIT requires it.
- The transitive dependencies of `baseview` and `softbuffer` were listed on 2026-12-12: no GPL, LGPL or MPL crate on any target. See [dependencies.md](dependencies.md) for the counts and the notices still to write.

## Architecture

| Crate                  | Repository        | Responsibility                                                     | External dependency target                                                                                          |
| ---------------------- | ----------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------- |
| Existing `sid-core`    | `undead-sid`      | Chip, resampling and C64 output path                               | Zero                                                                                                                |
| New `sid-instrument`   | `undead-sid`      | Notes, voice allocation, patches and register scheduling           | Zero                                                                                                                |
| New `sid-vst3`         | this repository   | Host events, audio buffers, automation and project state           | [vst3-rs](https://github.com/coupler-rs/vst3-rs) only                                                               |
| New `sid-draw`         | this repository   | Draw into a caller-owned pixel buffer using embedded bitmap glyphs | Zero                                                                                                                |
| New `sid-params`       | this repository   | Parameters, factory patches, tune patches, program bytes, `Player` | Zero                                                                                                                |
| New `sid-editor`       | this repository   | Child window, input, scaling and framebuffer presentation          | [baseview](https://github.com/RustAudio/baseview) and [softbuffer](https://github.com/rust-windowing/softbuffer) |

**Repository split (decided 2026-12-12).** The plugin lives here, apart from `undead-sid`,
so that the chip repository keeps a lock file with no external crates, an offline workspace
build, and a clean-room claim that is quick to check. The plugin also has its own release
life: per-platform builds, signing, archives. `sid-instrument` is proposed for `undead-sid`
because it has no dependencies and overlaps `crates/sid-player/src/patch.rs` there. The
user confirmed that placement on 2026-12-12 and the crate now exists. The alternative considered
was a `plugin/` directory inside `undead-sid` with its own workspace; rejected because the
dependency story is harder to explain and releases would share one tag space.

**Depending on `undead-sid`.** Until `sid-instrument` and `SidRunner::reserve_events` are in
a pushed `undead-sid` commit, `crates/sid-vst3/Cargo.toml` uses a plain path dependency on
the sibling checkout. Replace it with the pinned revision before the first commit that
others build, and before any published build. From then on: always pin it by git revision
in `Cargo.toml`. For local work
on both, override with a path to the sibling checkout (`../undead-sid`) through a
`[patch]` section that is never committed.

State on 2026-12-14: everything this repository uses is in the pushed `undead-sid` commit
`f565fc3`, so the pin is possible. The path stays for now (user, 2026-12-14: "keep the
path for a while"); the other crates here use the same path. Since that evening this
repository needs `Program::gate_ticks` and `cut`, committed in `62d3634`: pin to that or later.

**Dependency budget.** Aim for three direct external crates across the full plugin and one with the editor disabled. The user approved a fourth on 2026-12-12: `raw-window-handle`, needed to hand the host's window to `baseview`, which does not re-export it. A fifth followed the same day for the same reason: `keyboard-types` 0.8.3, to name key codes. Count transitive crates and native libraries separately for each platform. Check whether host handle conversion needs a direct `raw-window-handle` dependency. Document any additional dependency and its purpose.

**Build options.** Make the custom editor the default through a Cargo feature named `gui`. Keep a build without the editor for testing and hosts that provide generic controls. Both variants use the same plugin ID, parameter IDs and patch format. Install only one at a time.

```sh
cargo build --release -p sid-vst3
cargo build --release -p sid-vst3 --no-default-features
```

These are planned build commands. Packaging the native library into a VST3 bundle is a separate release step.

## Editor design

Use the UNDEAD SID concept as a single panel: 3:2 as first planned, 480x422 since the keyboard strip was added. Draw crisp, stepped edges and bitmap labels in the dark color scale of `undead-sid/docs/style.css` (first planned as cream on charcoal with lavender borders). Pair each voice color with a persistent number so the panel remains readable without color cues.

| Region | Controls and behavior |
| --- | --- |
| Header | The undead-sid logo (`docs/logo.svg` in `undead-sid`, redrawn on a 30x30 pixel grid; user, 2026-12-12, replacing the planned pixel skull), UNDEAD SID wordmark in the dark color scale of `undead-sid/docs/style.css` (user, 2026-12-12, replacing cream on charcoal), 6581 or 8580 selector, the chip count (X1 to X4), master level, and the PAL timing label in the subtitle |
| Monitor | Mixed output waveform (the mean of left and right) on a dotted grid and three envelope activity bars labeled V1, V2 and V3, each the highest level of that voice row among the chips |
| Voice rows | Orange V1, green V2 and blue V3 (the scale's `--v1` to `--v3`; first planned as mint, peach and lavender). Each row selects triangle, saw, pulse or noise and sets tuning, pulse width, attack, decay, sustain and release. Dim width unless pulse is selected. |
| Shared filter | Cutoff, resonance and low-pass, band-pass and high-pass switches for the shared SID filter |
| Footer | Previous and next factory patch, patch name, edited indicator, the WIDE bar (chip spread) and the TIGHT and LEGATO switches. Show the current parameter value while editing. |

**Proposed voice behavior.** One chip provides three voices and one filter. Start with matching settings for chords. Each row edits a specific physical voice, so successive notes can sound different after editing. Allocate the lowest free voice first and steal the oldest held note when all are busy. Show which row received each note. Store all three rows in each patch.

**On-screen keyboard (user, 2026-12-12).** A strip of keys, C1 to C8, under the filter row, making the panel 480x422. Click or slide to play one note at a time; keys light in the color of the voice playing them, for host notes too. Key presses travel as a bit mask in the monitor link and are played at block starts, so they need the same-process link the monitor needs.

**Standalone player (user, 2026-12-12).** `crates/sid-standalone` builds `undead-sid`: the same editor in a window of its own, with a synth thread that reads the editor's values and keyboards as the plugin's processor does. It adds no dependency: audio is piped as raw float samples (two channels since 2026-12-14) to `pw-cat`, `pacat` or `aplay`, whichever exists. So it is Linux-only, has no MIDI input, does not save its settings, is paced by the program's clock instead of the sound card's (drift can click after a long time), and its delay is set by the player program. It started and ran for 3 s on Linux x64; nobody has played it yet. A real audio and MIDI backend (for example `cpal` and `midir`) would be new dependencies and would bring Windows and macOS: undecided, needs the user. It is not in any packaging script.

**Planned, not built: sound from the standalone on macOS (user, 2026-12-14).** The standalone has sound on Linux only because it pipes its samples to `pw-cat`, `pacat` or `aplay`. On macOS it will call CoreAudio's AudioQueue directly from Rust:

- No crate: AudioToolbox is a system framework, linked with `#[link(name = "AudioToolbox", kind = "framework")]`. About 150 lines of `unsafe` behind `cfg(target_os = "macos")`, in `crates/sid-standalone`. The Linux build is not touched.
- Five functions and one callback (inferred from the API, to be checked when written): `AudioQueueNewOutput`, `AudioQueueAllocateBuffer`, `AudioQueueEnqueueBuffer`, `AudioQueueStart`, `AudioQueueDispose`. Float 32, two channels, the synth thread's rate.
- The callback runs on a system audio thread. It only copies samples out of a lock-free ring that the synth thread fills, as `Monitor`'s preview ring does. Never allocate or lock in it.
- Rejected: a Swift script on the end of the pipe, as `../melker` records with (`src/ai/macos-audio-record.swift`). It needs the Xcode tools at run time and starts slowly, and whoever runs the standalone compiled it with `cargo` anyway. It is not in the release archives.
- Rejected for now: an audio crate such as `cpal`, a dependency decision.
- Test: it cannot be compiled or heard on Linux. Add a step to `.github/workflows/macos.yml` that builds `sid-standalone` for both targets, as the compile check (today the workflow builds `sid-vst3` only, through `scripts/package-macos.sh`). Then the user runs `cargo run --release -p sid-standalone` on a Mac and listens. Expect a round or two of fixes after the first run.
- Windows stays without sound from the standalone. `--export` needs no audio and should work on both; nobody has tried it there.

**Ring modulation, hard sync and a pitch sweep (user, 2026-12-15): new in v2026.12.1.** Two switches per voice and two bars. The rule and the instrument half are `undead-sid`'s (`agent_docs/architecture-instrument.md` there): a voice with RING or SYNC on is a carrier, and the voice before it on the chip (1 from 3, 2 from 1, 3 from 2) is its source, which follows the carrier's note with its own TUNE, is never gated and takes no notes. SWEEP moves the carrier's pitch alone, once per note. A register program ignores all of it.

- Parameters: `V_RING` and `V_SYNC` (IDs 108, 109, 208, ...), `PITCH_SWEEP` 37 (-24 to 24 semitones, 0 off), `PITCH_SWEEP_TIME` 38 (16 steps, 20 ms to 3 s). All off by default, so projects saved before load with them off. The IDs are frozen since v2026.12.1.
- `chips.rs` asks `Instrument::takes_notes`: a source holds no note, so "holds none" alone made every chip look free for ever.
- The processor and `Player` bring the instrument up to the settings before a note, not only before sound. A patch change and a note on the same sample could otherwise give the note to a voice the patch makes a source, and lose it.
- Panel: RING and SYNC beside FILTER; SWEEP (filled from its middle) and TIME as bars under MOD, where the row had room. RING is dim off triangle, a source's controls are dim except TUNE, the bars are dim with no carrier.
- The panel refuses the switch that would make all three voices sources ("ONE VOICE HAS TO PLAY"). Automation can still do it, and is silent.
- Factory patches SYNC LEAD, RING BELL and METAL DROP, at the end of the list. Each chains voice 1 to 3 and 3 to 2, so one voice plays and every key sounds alike: one note per chip, X4 for four.
- Every patch sets 44 parameters, the new ones too, so stepping on from a ring patch turns ring off.
- Left out: a looping sweep, a source that stays audible, and the source rule for register programs (it would change how saved projects play; the user decides).

**Tight timing (user, 2026-12-15): new in v2026.12.1.** A user reported that a clip of 16ths "shuffles". Cause and cure are `undead-sid`'s (`agent_docs/architecture-instrument.md` there, `Instrument::set_tight`): the envelope's rate counter is not reset by the gate, so most notes on a voice that still sounds started 33 ms late and a few on time. With the switch on the note's writes wait for the counter: 12 ms at most, about 1 ms for releases up to 12, and no latency to report.

- Parameter `TIGHT` (ID 25, "Tight Timing"), a switch beside LEGATO in the footer. How notes are played, so a patch leaves it alone.
- On for a new instance. Always off for a saved state that does not have it (`state::decode`), so a project from before plays as it did. The one parameter whose absence does not mean its default.
- Off in exported projects and in `--replay`. The notes are timed where the tune raised the gate, and the tune was late by the same wrap: with the switch on `clean_room.sid`'s replay ran 30 ms ahead of the tune (onset envelopes, best match at -30 ms, 0.63, against 0.59 at 0 ms with it off). `kite_circuit.sid` showed no difference.
- Tried in REAPER on Linux with the build of 2026-12-15 10:29 and a project of 16ths, four bars with the switch off and four with it on (user: "works"). The sound of SYNC LEAD, RING BELL and METAL DROP has not been commented on.

**Web page player (user, 2026-12-13).** The panel on the project page is the real one. `crates/sid-web` compiles the editor and the instrument to one wasm module (147 kB, no imports, no `wasm-bindgen`) that the page instantiates twice: on the main thread for the panel (`ui_*`), on the audio thread for the instrument (`synth_*`). The two share no memory, because that needs cross-origin isolation headers GitHub Pages cannot send, so `docs/player.js` copies parameter values and held keys one way and samples and envelope levels the other. To make this possible the editor's input logic moved from `window.rs` to `ui.rs` (no window, no clock), the window became the default feature `window` of `sid-editor`, and the parameter and patch tables moved from `sid-vst3` to the new `sid-params`. No new external crate: the wasm links `keyboard-types` and `bitflags` only. Checked headless on 2026-12-13: the module draws and plays under Deno (1 s of audio in 72 ms), the page shows the live panel in headless Chrome, and the worklet renders the same peak level in an offline audio context. The user played the page in a browser and confirmed the refactored plugin in REAPER on Linux x64 the same day (browser not recorded); Firefox and Safari are untried unless that was one of them. No MIDI input, nothing is saved, one pointer at a time (no chords by touch). Page text (user, 2026-12-14): the intro runs the editor block's full width and names the tune feature; the caption under the panel and the note under its bar are short; the running prose was rewritten in plain short sentences (the user found the earlier text read as machine-written); the status table has a web browser row (tried in headless Chrome on Linux only). Write page text that way: short sentences, no "X, not Y" framing, no colon-led explanations.

**Full repaint per frame: left as is (user, 2026-12-13).** Every redraw copies the cached backdrop, draws the dynamic layer and fills and copies the whole window. Measured on 2026-12-13 with the web build under Deno, which also converts to RGBA: 1.1 ms a frame at 480x422, 1.3 ms at 960x844, 4.5 ms at 1920x1688. At 30 frames a second that is about 4% of a core at 2x and 13% at 4x, only while the picture changes, and never on the audio thread. The native plugin was not measured (inferred to be no slower), and the copy to the screen is not in these numbers. Dirty rectangles are not worth their stale-pixel risk at this cost. If 4x ever matters, first skip the background fill when the panel covers the window and fold the Linux alpha pass into the row copy.

**Computer keyboard (user, 2026-12-12).** With the editor focused (a click on the panel takes focus), the two-row tracker layout plays notes: Z S X D C V G B H N J M and on to slash from C3, Q 2 W 3 E R 5 T 6 Y 7 U I 9 O 0 P an octave higher; minus and equals move it an octave. Several keys sound together. Keys with Ctrl, Alt or the meta key, and every other key, go back to the host. Notes travel the same way as the on-screen keyboard's. Not yet tried in a host. Key codes come from `keyboard-types`, a direct dependency since 2026-12-12 (user-approved).

**Factory patches (2026-12-12).** 24 patches (nine at first) in `crates/sid-params/src/patches.rs`, written for this project and not yet judged by ear. A patch sets the 26 voice and filter parameters and leaves chip model and output level alone. The footer's previous and next buttons load one as ordinary parameter edits through the host, so nothing new is saved: no patch number, no state format change. The name shown is derived: the patch last chosen, or whichever patch the values equal, with a mark when they differ. After reopening a project with edited values the name falls back to the first patch with the mark. Not done: a VST3 program list for the host's own preset menu, and patches in the build without the editor. Since 2026-12-13 the edits of one patch change are wrapped in `IComponentHandler2::startGroupEdit` and `finishGroupEdit`, so a host that honors groups undoes it as one step; a host without the interface gets the edits ungrouped. Whether REAPER honors it is not checked.

**Modulation row in the editor (2026-12-12).** The panel has a MOD row under the filter with knobs for vibrato rate, depth and delay, pulse sweep rate and depth, arpeggio, arpeggio speed and pitch-bend range, and a FILTER switch in each voice row. That made it 480x422. The pitch wheel itself (ID 21) has no control on the panel. Not yet opened in a host.

**Modulation, pitch bend and per-voice filter routing (2026-12-12).** Added in `sid-instrument` and exposed as 12 new parameters, 40 in all: pitch-bend range and the pitch wheel (IDs 20, 21), vibrato rate, depth and delay, pulse-width sweep rate and depth, arpeggio and arpeggio speed (30 to 36), and "To Filter" per voice (offset 7). Modulation is shared by the three voices, restarts with each note and steps 50 times a second. The wheel reaches the plugin through `IMidiMapping` as an ordinary parameter and is never restored from a saved state. Factory patches now set 36 parameters, modulation included, and fourteen that use it were added at the end, 23 patches in all (SWEEP LEAD, ARP MINOR, ARP MAJOR, SOLO SAW, PWM PAD, FAT BASS, OCTAVE BASS, FIFTH DRONE, SLOW ARP MINOR, SLOW ARP MAJOR, WOBBLE FLUTE, SIREN, CHORD PLUCK, MOVING COLORS). None has been judged by ear. Builds; the new unit tests compile but have not been run, and nothing was tested in a host. Not done: the editor panel has no controls for the new parameters, so they are reachable only through the host's generic controls and automation. Not done: waveform sequences per tick (drums), deferred with the step-table idea below.

**Scope for later.** Defer a full preset browser, tune import, additional plugin formats and multi-chip layering. Keep the first preset selector limited to bundled patches, including Night Drive.

**The back of the panel (idea and go-ahead: user, 2026-12-15): new in v2026.12.2.** Clicking the logo turns the panel over and shows the chip at work; clicking again turns it back. Notes, the keys and the patch arrows work on both sides. Its use is to show what the front cannot: the registers as they are written, above all with PROGRAM on, where the knobs are dimmed and nothing shows the tune's steps.

- Drawing: `crates/sid-editor/src/panel/back.rs`. Everything on it comes from the 25 registers and three envelope levels of one chip (`Monitor::chip`), except the output scope, which is all chips together. The waveforms and the filter curve are simple drawings, not the chip's output.
- Way there: `Instrument::registers` (`undead-sid` `aec5f51`), `Chips::registers`, `Player::registers`, `Monitor::push_chips`; on the page `synth_chips` in the worklet's message and `ui_chips`.
- While PLAY plays a tune the back shows the tune's chip (user, 2026-12-15): `PreviewJob::registers`, looked at every 512 samples as the editor renders ahead, kept with their place in the tune and shown when that place is heard (`Ui::hear_preview`; the page reports what its audio thread still holds with `ui_preview_held`). Notes played on top are not on it, and CHIP is dimmed. The levels are `TuneStream::envelopes` (`undead-sid` `f2f0229`). A job without them (`PreviewJob::envelopes` gives None) leaves the bars empty and counts an open gate as full level.
- CHIP 1 to 4 on the back choose the view. They are not the front's X1 to X4, which choose the count.
- The turn takes 420 ms by the clock (`Ui::tick_at`), whatever the screen's rate, and costs 6 ms a frame at 1920x1688 (measured on the user's Linux machine, 2026-12-15).
- With the pointer on the logo the footer says what a click does.
- The picture on the main page and the reference page is the back while PLAY plays Clean Room (user, 2026-12-15), from `scripts/build-shots.sh`.

Rules:

- Never let the view change the sound: the audio thread stores the values whether or not anyone looks. Reading the registers leaves the sound bit for bit the same (three patches, 2026-12-15).
- Never use a 3D library or a CSS transform for the turn: it is drawn in our own pixel buffer, so all three programs look the same.
- Never trace or copy a die photo. The layout is our own drawing.
- Never save the side shown. A window opens on the front.
- Always end a drag before the turn starts. Controls take no clicks until it is over.

Limits: only the last write of a render block is seen, so a gate that goes off and on within one block does not show; while a retriggered note is held back, its envelope registers can differ from the knobs for up to 12 ms; after a change of chip model all registers read 0 until the next block.

Left: the turn and the back in REAPER on Linux (user). v2026.12.2 was tried in Ableton Live on macOS before it was published (user, with no detail on what was tried). Open: whether the back should name the instrument of a tune that is playing.

## Lab page

`docs/lab.html` (user, 2026-12-16): a tune on a timeline, for looking into it; the panel stays the front page's. Built so far, step 1:

- The tune's code is run once and its register writes kept with their cycles. Everything on the page is a view of that list, and one list always gives one sound.
- The notes are `Extractor::finish_song`'s, as in the MIDI export, so for the same song and length the page names the same MIDI notes. A note without one says so. A noise note keeps its number and is marked: it is not a pitch one hears.
- Playing from the middle restores the chip's state, saved every tenth of a second (`sid-lab`'s `state.rs`), and plays up to the place unheard. Ahead of the saved states the chip starts from the registers alone and the page says that it is approximate.
- The worklet has two chips and swaps them, so jumps, loops and a change of chip model have no gap. Checked 2026-12-16 on both demo tunes: sample for sample what `undead-sid`'s own player gives, before and after a jump and through a change of chip.
- Eight instruments have colors (the most used), the rest share one.
- EXPORT packs the tune with the panel's own wasm in a worker, so both pages make the same archive, for the song and length chosen on the page.
- The tune is kept in the tab's session storage under the front page's key and in its form, so a reload and a move between the two pages keep it. Never change that form in one of `docs/player.js` and `docs/lab.js` alone.
- Muting (2026-12-16): the chip can only leave out a voice (`SidRunner::set_muted`), so an instrument is muted by leaving out its voice from the start of each of its notes to the start of that voice's next note. Its release goes with it; what it does to the filter and the volume stays. The page makes the list of changes, the worklet swaps to the other chip with it, and `play.rs` applies it to the sample.
- The instrument list (2026-12-16) shows where in the recording each instrument plays, on the overview's scale in 150 steps, and lights the ones with a note held at the position. A path for each is made once per tune (`findUses`); while playing only classes and one CSS variable change.
- Original / Extracted (2026-12-16): the page holds two recordings, `takes` in `docs/lab.js`, in the same form. The second is `sid_player::recon::replay`, the analyzer's notes played back as register writes, so jumps, mutes, lanes and waveforms work on both, and the worklet changes over by its swap. The replay writes at the start of PAL frames; `sid-lab`'s `replay.rs` moves it by how far into a frame the tune's notes start. The match figures are `recon::compare`: registers, not sound, and not what a DAW plays (one plugin a track there). Only tried on tunes that call their player 50 times a second.
- The waveforms run the chip again from the last saved state, 3 ms of work, at most 30 times a second and only while they are in view: since 2026-12-18 they are a panel that opens over the page from the small waveform in the top bar (user), closed at first, with the voices' mute buttons. A worker of the page's own does it since 2026-12-17 (`askScope`), one request at a time: on the page's thread it caused stalls. The whole sound's small waveform beside the time (2026-12-17) is read from the audio graph by an `AnalyserNode`, only while it plays and is in view: running the chip for it was too slow (user). The filter's curve is `FilterParams::response`, for a quiet signal, drawn on the page's thread only when what it shows has changed.
- Browse HVSC (2026-12-16, `docs/hvsc.js`): folders and a search over the High Voltage SID Collection, only with a parameter in the address (`docs/lab.js`, not spelled out there or here on purpose, user) until the HVSC team has been asked (user). The visitor's browser reads the list (`Songlengths.md5`, 5 MB, kept 30 days in the cache storage because the server forbids caching) and each picked tune from `https://hvsc.de/download/C64Music`, which allows any origin. Never host, bundle or proxy a tune or the list, and never use one as a demo or in a picture.
- Never tie what the timeline draws to the screen's columns or to the first call in view: bars and steps start at a multiple counted from the recording's start (`writeBars`, the lanes' `step`), and the view moves by whole pixels. Otherwise it flickers while it follows (user, 2026-12-17).
- The register rows never wrap: a wrapped value moves everything below it.
- The icons are symbols at the top of `docs/lab.html`, drawn for this page, and `icon()` in `docs/lab.js` uses them by name. A button with an icon alone always has an `aria-label` and a `title`.
- Held registers, speed and pitch (2026-12-18, user): changes to what the chip gets, kept apart from the recording. A hold replaces bits of a register (a click on a switch holds it the other way, a second the way it was, a third lets go; a click on a row's words gives a slider, a drag in the filter's curve, which has a card at the top of the right column with every filter setting and the volume (the register card has the three voices) and a button that gives the whole filter back to the tune, holds cutoff and resonance and, where the tune has no output on or no voice through the filter, the low-pass output and all three voices, a drag on a point of a voice's envelope drawing holds those digits), the pitch multiplies the voices' frequencies, the speed sets how many of the tune's cycles pass in one of the chip's. The worklet applies them to each write and at once to the chips that play (`edit` and `speed` messages); the page applies the same to the register card and the waveforms. `edited()` is the same function in `docs/lab.js` and `docs/lab-worklet.js`: always change both. The timeline, the notes and the export stay the tune's own. A saved state is the tune's own too, so after a jump the changed registers are written over it and an envelope can be off until its next note. No change in `sid-lab`. Checked in Chrome only: speed 50, 100 and 200 % against the clock, a loop at 200 %, volume held at 0 is silence.
- PAL and NTSC (2026-12-18, user): the recording, the saved states, the waveforms and the chips that play run on the clock of the machine the file's header names (`lab_clock`; the page's `CLOCK` is set from the recording's `about`). The PAL / NTSC switch runs the tune on the other machine by giving the recorder and the analyzer a copy of the file with the header's video flag changed (`forMachine` in `docs/lab.js`), since `sid_player`'s extractor takes its machine from the header alone. The tune that is kept and exported is the file as opened. A version 1 header has no flag, so the switch is off for it.
- CPU time (2026-12-18, user): a lane in the timeline, from `Tune::busy_cycles` after each call, the tenth word of a recorded call (`trace::FRAME_WORDS`). Drawn as the share of the time until the next call, on a scale that fits the busiest call (2, 5, 10, 20, 50 or 100 %). For a PSID tune it is the play call; for an RSID tune every cycle the CPU was not waiting for an interrupt, so a tune that plays from a main loop reads 100 %. No cycles are stolen in this machine, and the lane's legend says so. Empty for Extracted, which runs no code of the tune.
- Spectrum analyzer (2026-12-18, user; first built as a scrolling spectrogram, changed the same day): in the waveform panel, the whole sound's spectrum as it is now, 52 bars of a sixth of an octave from 40 Hz to 16 kHz with a mark where each was highest, from an `AnalyserNode` of its own (4096 points) beside the one for the top waveform. It is what the browser hears, so only while it plays and only of the mix; a voice's own spectrum would need its sound rendered apart. A bar is stacked in the voices' colors by each voice's share of it: where its pitch and overtones lie (1/k for an overtone, 1/k² and odd ones only for a triangle), times its envelope, spread over a bar and a half to each side; noise is a little everywhere. Read from the registers at the position, not measured from the sound, and the filter is not in it. A triangle marks each voice's pitch; bars no voice is near are grey.
- Transpose per instrument (2026-12-18, user): a small select in each row of the instrument list, 24 semitones either way. Done as muting an instrument is: the voice it plays on has its frequency multiplied from the start of each of its notes to the start of that voice's next one (`shifts` in `docs/lab.js`, `shiftTo` in the worklet, the `by` argument of `edited`). The timeline follows (user, the same day): note boxes, their names, the pitch lines and the range of keys shown are where the notes are played (`heardRoot`). The Note card, the instrument's details and the export stay the tune's own; "Undo all" clears it.
- Group transpose (2026-12-18, user): a box drawn in the timeline (the Select button, or Ctrl-drag) selects the instruments of the notes it touches; Ctrl-click on a name adds or removes one. A bar above the instrument list then moves them all by a semitone or an octave, each from its own value, within 24 either way. The selection is of instruments, not of single notes: a transposition belongs to an instrument. Escape or the bar's cross clears it.
- Never change a `sid-lab` export without `docs/lab-worker.js` and `docs/lab-worklet.js` in the same change.

Linked from the front page's menu (user, 2026-12-16). Next, in order: an instrument editor that saves `.sidpatch`, played from a MIDI keyboard where the browser has Web MIDI; guided experiments.

## Milestones

### 1. Prove the installation path

- [ ] Inspect the wrapper's full dependency tree with Cargo and record the cost and license of each dependency, transitive ones included. Pin the reviewed versions. Settle the open points under "Licensing".
  - Done: `vst3` and its one transitive crate reviewed and pinned (`=0.3.0`), SDK version confirmed, notices file written. See [dependencies.md](dependencies.md).
  - Done: `Cargo.lock` created by the first build; it matches the record. Commit it.
  - Left: review the editor tree (`scripts/dep-review.sh --editor`).
- [ ] Build a minimal VST3 instrument with a stable plugin ID and one audible test note.
  - Written and compiling on Linux x64: `crates/sid-vst3`. The note is a triangle test tone, not the chip, so this milestone does not depend on `undead-sid`. Its unit tests have not been run.
  - Host test 2026-12-12: REAPER 7.86 on Linux x64 (Manjaro) found the bundle in `~/.vst3/` after a rescan and played the tone from the virtual MIDI keyboard. The module was copied by hand, not installed from a downloaded archive, so it does not meet the pass criterion yet. `scripts/package-linux.sh` has since produced an archive whose module is byte-identical to the one tested.
  - The class IDs in `processor.rs` and `controller.rs` become permanent with the first published build.
- [ ] Package it for each target below. Download each archive through a browser on a clean test system and verify that a DAW discovers it.
  - Scripts: `scripts/package-linux.sh`, `package-macos.sh`, `package-windows.ps1`. The Linux bundling step has been run here, the macOS and Windows ones on GitHub runners. `.github/workflows/macos.yml` (2026-12-14) runs `package-macos.sh` on a GitHub macOS runner, started by hand, with `undead-sid` checked out beside this repository; its first run (2026-12-14, runner image `macos-26-arm64`, rustc 1.100.1, this repository at `0ec502f`, `undead-sid` at `2530c31`) built both architectures with the editor, signed the bundle ad hoc and uploaded an 853 kB archive. Nobody has loaded that archive in a host, so macOS stays experimental. `.github/workflows/windows.yml` does the same with `package-windows.ps1` on a Windows runner; its first run (2026-12-14, image `windows-2025-vs2026`, rustc 1.100.1 for `x86_64-pc-windows-msvc`, this repository at `a35847d`, `undead-sid` at `2530c31`) built with the editor and uploaded a 420 kB archive, with no warnings in the log. Nobody has loaded it in a host, so Windows stays experimental too. The archive is not code-signed. The user guide shipped in each archive is `docs/INSTALL.md`.
  - Releases (user, 2026-12-14): `.github/workflows/release.yml` runs on a pushed tag `vYYYY.M.N` that equals the version in `Cargo.toml` (year, month and the count of releases that month, from 2026.12.1 on; user, 2026-12-15. v0.1.0 came before). It builds the three archives (Linux on `ubuntu-22.04` for an older glibc) from one recorded `undead-sid` revision and attaches them with their `.sha256` files to a draft pre-release; the user publishes the draft. Since 2026-12-15 `scripts/release.sh` (user-run) does what comes before the tag: it refuses unless both repositories are clean and pushed, checks the committed wasm and runs the tests, then sets the version, the notes and the pages, commits, tags and pushes. The user then tries the draft's archives in a DAW, since there is no macOS or Windows build before it, and `scripts/release.sh --publish` adds where to the notes and publishes. A version without a published release is replaced under the same number. First used for v2026.12.2. It uses the `gh` login of the repository's owner, not the active one. Before the archives are built, `.github/workflows/tests.yml` runs the tests and Steinberg's VST 3 validator (`scripts/validate.sh`, SDK 3.8.1, MIT) on Linux, macOS and Windows; without all three there is no draft. First run 2026-12-15, started by hand: 64 tests and 47 validator checks passed on each, in 1.5 to 3 minutes. The validator's log shows no check that opens the editor window. `pluginval` was rejected: it is GPL-3.0. The Linux build needs no extra packages on the runner, since the window libraries are loaded at run time.
  - **v0.1.0 is published** (user, 2026-12-14, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v0.1.0>, built in 1 min 32 s from this repository at `2a33bb7` and `undead-sid` at `62d3634`. Archives: Linux 793 kB, macOS universal 1,049 kB, Windows 530 kB, each with a `.sha256`. From this release on the plugin ID, the parameter IDs, state version 1 and program formats 1 to 3 are fixed: the invariants about published builds now apply. Nobody has installed one of these downloaded archives as a user would yet, so every platform stays experimental by the convention in `CLAUDE.md`. The next release needs a new version in `Cargo.toml` first, since the tag has to equal it.
  - The build workflows upload the archive unwrapped (`archive: false`), so a download is one zip, not a zip in a zip: confirmed by the user on 2026-12-14.
- [ ] Test macOS approval before investing in the full instrument. Record the OS, host version, prompts and rescan steps. First result 2026-12-14: approval failed in Ableton Live 12 Beta on macOS 26.4.1, see "macOS release decision".

**Pass when** a tester can play the note from the downloaded bundle using documented steps without developer tools. Mark any target that fails as experimental.

### 2. Build the playable instrument

- [ ] Map note pitch to SID frequency and note on/off to gate changes. Handle repeated notes, voice stealing and all-notes-off.
  - Written in `sid-instrument` (`undead-sid`). Pitch is a table, not `powf`. A repeated note retriggers its voice; allocation is lowest free voice, then the longest-held note. A scripted render (`render_chord` example) shows the chord, the steal and the release on both chips. Velocity is ignored.
  - All-notes-off exists in the instrument and runs on deactivation. MIDI CC 123 from the host is not mapped yet.
- [ ] Expose 6581/8580 selection, waveform, pulse width, ADSR, filter mode, cutoff, resonance and output level.
  - Done as 28 parameters (40 since the modulation work) in `crates/sid-params/src/params.rs`, per voice row as in "Editor design", plus tuning. IDs are provisional until milestone 3. With no filter mode on, the voices bypass the filter; with any on, all three go through it. Output level is a gain after the chip, because the volume register moves the 6581's mixer DC.
- [ ] Convert host sample offsets to chip cycles without accumulating rounding drift. Render through SidRunner and the C64 output path.
  - Done by construction: the processor renders up to each event's sample offset and the instrument writes at the cycle the runner has reached, which the runner derives from the sample count in integers.
- [ ] Preallocate the register queue and scratch buffers. Define bounded overflow handling that prevents stuck notes. Keep allocation, locks and file access out of audio processing.
  - Done by design: the instrument diffs wanted registers against written ones, so one render enqueues at most `MAX_WRITES_PER_RENDER` writes whatever the event density, and the queue is reserved for twice that. Nothing can overflow. Scratch is a stack array. Not yet checked with an allocation detector.
- The five unit tests in `sid-instrument` passed on 2026-12-12 (Linux x64): pitch table, silence before and after a note on both chips, chord and steal order, block-size independence across five block sizes with patch, model, level and reset changes. The queue-bound test only exercises the worst case; it does not measure allocation.

**Pass when** a three-note chord plays, a fourth note steals a voice predictably, and all voices release. Compare identical event sequences across buffer sizes and check for audio-thread allocation under dense automation.

### 3. Make DAW projects reliable

- [ ] Assign stable parameter IDs, labels, units and defaults. Apply automation at the requested sample offsets.
  - The table is `crates/sid-params/src/params.rs`: 28 parameters then, 40 now, whole-number plain values, envelope rates shown as datasheet times. The IDs are final in intent and freeze with the first published build. Automation points apply as steps at their offsets (see "Open questions").
- [ ] Save a versioned patch in the DAW project. Handle truncated or unsupported state safely.
  - Written: `crates/sid-vst3/src/state.rs` documents the format (magic, version 1, plain values keyed by parameter ID). A truncated, foreign or newer state is rejected whole and the instance keeps its settings. Unknown IDs are skipped and missing ones default, so adding a parameter needs no new version.
  - `getState` and `setState` never touch the audio engine: they go through atomics that `process` reads, because hosts call them while audio runs.
  - Unit tests for the table and the format pass (workspace run of 2026-12-14). In a host: exported REAPER projects, whose tracks hold format 2 programs, opened in REAPER (user, 2026-12-14); whether they were played was not said.
- [ ] Test project reopening, offline bounce, transport resets and multiple instances.
- [ ] The VST3 validator passes on Linux, macOS and Windows (2026-12-15; it processes at 22.05 to 384 kHz and with changing block sizes). Left: test at 44.1, 48 and 96 kHz with small, large and changing buffer sizes.

**Pass when** the saved sound and automation survive reopening and each instance retains its own settings.

### 4. Implement the optional pixel editor

- [ ] Start from the [baseview parented-window example](https://github.com/RustAudio/baseview/blob/a6fd6fffdad08ccdfa7a196adfafcaebc6f0c994/examples/open_parented/src/main.rs). Attach a child view to the DAW, draw one knob with softbuffer and verify dragging, closing and reopening before building the full panel.
  - Done 2026-12-12: the one-knob window worked in REAPER 7.86 on Linux x64 (user test). The full panel followed.
  - Gestures are queued by the window and handed to the host on its main thread: on Linux by a timer on the host's `IRunLoop`, on Windows and macOS directly from the window's wake-up call (the macOS path ran in Live on 2026-12-14, where the user reported the plugin works without itemising gestures; the Windows path is untested). If a Linux host gives no `IRunLoop`, gestures are only delivered when the editor closes.
  - The window opens at 480x422 device pixels and is resizable (2026-12-12): the host may give it any size from a half (a third until 2026-12-13, which cropped the panel) to 4x and the panel is scaled to fit and centered, so the host never scrolls it (user, 2026-12-12). Nothing picks a larger starting size on a high-DPI display, and the size is not saved with the project.
- [ ] Implement clipped lines, rectangles, circles, arcs, bitmap text and icons in `sid-draw`. Test reference images at multiple scales. Use the same coordinate transforms for painting and hit testing.
  - Written: `crates/sid-draw` (no dependencies). Everything is drawn in whole logical pixels through `Scale`, which also provides the inverse for hit testing. The 5x7 font was drawn for this project.
  - Its tests pass (8, workspace run of 2026-12-14).
- [ ] Implement vertical drag, Shift for fine adjustment, double-click reset and keyboard focus. Send begin, perform and end gestures to the host. End gestures on focus loss and reflect host automation without feedback loops.
  - Written in `crates/sid-editor/src/ui.rs` (first in `window.rs`) for every parameter on the panel: knobs drag, radio buttons (waveform, chip model) and toggles (filter modes) are one-click gestures, values snap to parameter steps. The full panel has not been opened in a host yet.
  - Keyboard: the editor takes focus on a click and plays notes from the computer keys (see "Computer keyboard"). There is no keyboard control of the knobs.
- The full panel (`crates/sid-editor/src/panel.rs`) has every region of "Editor design" plus the keyboard strip. `cargo run -p sid-editor --example render_panel -- out.png 150` renders it without a window.
- [ ] Transfer waveform and envelope data through bounded preallocated buffers. Drop stale display frames if the UI falls behind. Keep all drawing and window calls off the audio thread.
  - Works in REAPER 7.86 on Linux x64 (user test, 2026-12-12), together with the resizable window, the scale-to-fit panel and the on-screen keyboard: `sid_editor::monitor::Monitor` is one preallocated ring of atomics. The audio thread stores rendered samples (thinned to about 48 kHz) and the three envelope levels; the window reads the newest 2048 at 30 FPS, starts the scope at an upward crossing and redraws only when the picture differs. Stale samples are overwritten, never queued.
  - The controller learns where the monitor is from one host message sent when the host connects processor and controller (`crates/sid-vst3/src/link.rs`). It carries an address and is accepted only within the same process. A host that never connects the two, or separates them, gets an empty monitor.
  - Envelope levels come from a new read-only accessor, `Sid::envelope(voice)` in `sid-core`, passed on by `Instrument::envelope`.
  - Knob grabbing (2026-12-12, after knobs sometimes failed to follow in REAPER but not in the standalone): losing keyboard focus no longer ends a drag while the mouse button is down (cause inferred, not reproduced); a knob is grabbed by its label too; a knob with few steps turns at 8 pixels a step instead of spreading its range over 200. This narrows the plan's "end gestures on focus loss" to focus lost with no button held.
- [ ] Cache the static panel. Redraw controls on change and cap animated displays at 30 FPS. Stop display updates when closed.
  - Written: the static layer is drawn once per window size and copied each frame; a 30 FPS window timer redraws only when a digest of the values and the active control changes; the timer dies with the window. All controls are redrawn on any change, not only the changed one.
- [ ] Test fractional scaling, moving between displays, repeated editor attachment, simultaneous instances and DAW keyboard shortcuts. Check linked system libraries and compare release size with the editor disabled.

**Pass when** a recorded knob gesture plays back correctly, the editor stays aligned at 100%, 150% and 200% scaling, and identical MIDI and automation produce identical audio with the editor open, closed or compiled out.

### 5. Ship and verify

| Target | Archive | Copy the entire UndeadSID.vst3 bundle to |
| --- | --- | --- |
| Windows x64 | UndeadSID-Windows-x64.zip | `C:\Program Files\Common Files\VST3\` (may require administrator approval) |
| macOS Intel and Apple Silicon | UndeadSID-macOS-universal.zip | `~/Library/Audio/Plug-Ins/VST3/` |
| Linux x64 | UndeadSID-Linux-x64.tar.gz | `~/.vst3/` |

- [ ] Automate native builds, tests and packaging. Include the license, third-party notices, checksums and a short installation guide.
- [ ] Test at least one VST3 host on each supported target. Confirm generic controls are accessible. Record the versions tested.
- [ ] Verify that the default archive works without a separate graphics runtime or font install. Verify first install, replacement during an upgrade and removal. Reopen an existing project after upgrading.
- [ ] Publish source and versioned archives together once the checks pass.

### macOS release decision

Start with a locally verifiable ad-hoc signature on the final universal build. A browser download can still trigger Gatekeeper. Document the supported Privacy & Security approval flow and how to rescan a failed plugin. Avoid requiring Terminal commands or disabling system protections.

First test (user, 2026-12-14): the archive from the GitHub runner, downloaded with Chrome and copied to `/Library/Audio/Plug-Ins/VST3/` on macOS 26.4.1 (Apple Silicon), was refused by Ableton Live 12 Beta with "Not opened. Apple could not verify...". The "Open Anyway" button appeared in Privacy & Security and did nothing when clicked. The bundle was intact: universal, ad-hoc signature valid, every file carrying the quarantine mark from the download, `spctl` verdict "rejected". So the ordinary approval failed in the one host tried. After `xattr -dr com.apple.quarantine` on the bundle the plugin loads, shows its editor and plays in Live 12.4.25b3 (user, same day). Live had cached the failed scan and skipped the plugin on a plain rescan (its `PluginScanner.txt` shows no check of the file); a rescan with Option held scans everything again. Not yet known: whether approval works in other hosts.

Found in that test: the editor was half the size of Live's window, anchored at the lower left, and followed a resize at half size. Cause (read from `baseview`'s macOS code; the symptom matches it exactly): a VST3 host on macOS counts in points and the view passed its sizes on as device pixels, so on a Retina display the window was half of what the host asked for. `sid_editor::open::host_size` now gives points on macOS. Confirmed by the user with a new macOS build in Live the same day: the editor fills its window.

If ordinary approval consistently fails, label the build experimental and prioritize Developer ID signing and notarization for a public Mac release. Keep manual ZIP installation either way. A signed installer is optional.

## Open questions

- Whether the plugin's patch reuses, replaces or ignores the per-note register programs in
  `undead-sid`'s `crates/sid-player/src/patch.rs` and `extract.rs`. Decided for now
  (user, 2026-12-12): separate. `sid_instrument::Patch` has knob-style modulation
  (vibrato, pulse-width sweep, arpeggio). Revisit if an optional per-tick step table is
  added for drums and waveform sequences.
- Automation points are applied as steps at their sample offsets, not interpolated between
  points. Every parameter is a register step, so interpolation would only add steps
  between points. Decide in milestone 3 whether that is enough.
- Only the pitch wheel is mapped through `IMidiMapping`, so CC 123 all-notes-off and the
  sustain pedal do nothing. Decide whether milestone 3 covers it.
- A VST3 program list (the host's own preset menu) is not started. Factory patches exist only in the editor.
- Switching the chip model restarts the envelopes of held notes, because only the active
  chip is clocked. Decide whether that is acceptable.
- Renamed from `undead-sid-vst3` to `undead-sid-synth` (user, 2026-12-14; on GitHub and in `origin` the same day): it holds a standalone, the web page and the export besides the VST3 plugin. The `sid-vst3` crate, the plugin ID and the bundle name are unchanged. The repository is `https://github.com/wistrand/undead-sid-synth` and `docs/` is served as GitHub Pages at `https://undead-sid.org/` (user, 2026-12-15; before that at `https://wistrand.github.io/undead-sid-synth/`, which redirects). `docs/CNAME` sets the domain: never delete it. The page of `undead-sid` is at `https://chip.undead-sid.org/`. DNS is at Namecheap, and its MX and SPF records carry the domain's email forwarding.
- The vendor string (`UndeadSID`), the factory URL and the macOS bundle identifier
  (`io.github.wistrand.undeadsid`) were chosen without the user. Confirm them before the
  first published build; hosts group and cache plugins by them.
- `baseview` has no stable release line (inferred from the commit-pinned example link
  above). Decide in milestone 4 whether to pin a commit or a published version.
- High-DPI: who decides the editor's scale. `baseview` reads `Xft.dpi` on X11, VST3 hosts
  may announce a scale through `IPlugViewContentScaleSupport`, and `getSize` is asked
  before the window exists. Not designed yet.
- The editor's window code holds no state borrowed while it calls the host or takes focus, because Windows and macOS deliver such calls back at once. That and the direct gesture path are reasoned: Windows has not run this code; macOS ran it once in Live (user, 2026-12-14, "works") with no check aimed at these paths. It compiles on macOS and Windows (GitHub runners, 2026-12-14), `view.rs` with its `Steinberg::Linux` types included.
- `THIRD-PARTY-NOTICES.md` covers the editor's crates on all three platforms since 2026-12-14 (how it was made: [dependencies.md](dependencies.md), "Notices for the editor"). Redo it from `Cargo.lock` before a release if any version changed. What still blocks distributing an archive: the path dependency, and no test on Windows or macOS.
- NTSC. The chip repository supports PAL only, so the footer shows a fixed PAL label.
- **Tune-extracted patches (user, 2026-12-13): built, in use on Linux.** Drop a `.sid` file on the panel and its instruments become patches, each as knob values and as a register program, with a switch between the two. How it works, what is saved and the rules are in [architecture-tune-patches.md](architecture-tune-patches.md). Works in REAPER 7.86 on Linux x64 (user, 2026-12-13): the drop, the programs, save and reopen, the switch.
  - Decisions (user, 2026-12-13): the knob conversion is good enough as the editable form; the register program is wanted as well, as the faithful form; one program for all three voices; envelope and filter knobs stay live under a program.
  - It needs `undead-sid` at `8f8b76f` or later (pushed 2026-12-13): `Program` in `sid-instrument`, and in `sid-player`'s extractor the RSID host, the stepwise `Extractor` and a fixed order for instruments with equal note counts. This repository built against that commit on 2026-12-13 with the same audio from the page's wasm as before. Still a path dependency, and staying one for now (user, 2026-12-13: keep the path for a while, both repositories are changing together). Pin the revision before a published build (see "Depending on `undead-sid`").
  - Open: the host's undo does not restore a program; a subsong is picked with the panel's stepper but not remembered across a reload; the patch list is not saved with the project; no key lights; a drop in a host on Windows and a real drag onto the standalone window are untested (drags work in a host on Linux and macOS and onto the page: user, 2026-12-14). Said to users since 2026-12-13 (user: it has to ship before the feature does, and best on the panel at the drop): a two-line notice on the panel, a section in `docs/INSTALL.md`, `README.md` and the web page. Still to do at the first release: repeat it in the release notes.
  - Found on the way: notes of patches whose attack is faster than their release speak about 30 ms late. Closed 2026-12-15 by "Tight timing" above, without a hard restart.
  - Open before a release: `sid-standalone` links `specmetric` and keeps the extractor's own synth (`crates/sid-standalone/src/tune.rs`) only for the `--wav` comparison. Keep it as a check tool or put it behind a feature.
  - Review of 2026-12-13 fixed: the patch list was lost when the window closed (now in `sid_editor::Kept`); the patch load at the end of reading was not handed to the host on Windows and macOS (the frame timer now calls the wake-up); reading took over 3 s in the plugin (two slices per frame now); a pulse sweep step could overflow on a very long note; the PROGRAM highlight stuck when the pointer left.
  - Since 2026-12-14 it needs `undead-sid` at `f565fc3` or later: `PitchProgram::Table` and `Program::speed` in `sid-instrument`, `Song` and the MIDI writer in `sid-player`. The stored program is format 2 since then (304 bytes, with speed and pitch table); format 1 still loads.
  - Since the evening of 2026-12-14 the stored program is format 3: the same 304 bytes with `gate_ticks` and `cut`, which `undead-sid` added so that a tune's drums and note ends come out as the tune had them. Formats 1 and 2 still load. Exports of several tunes made with it from the panel in REAPER play right in REAPER and Live (user, 2026-12-14: "works fine").
  - Since 2026-12-16 a program whose waveform steps repeat (`wave_loop`) or whose pulse width goes round past its end (`PulseProgram::Wrap`) or whose vibrato grows (`PitchProgram::Swell`) is stored as format 4, in the same 304 bytes; all others stay format 3, so an older build still reads them. Final since 2026-12-17 (user), before any release wrote it: formats 1 to 4 are fixed, and anything new takes format 5.
  - Tests: 64 passed on 2026-12-15 12:15 (`sid-draw` 8, `sid-editor` 1, `sid-params` 49, `sid-vst3` 6). 61 passed on 2026-12-15 11:15 (2026.12.1) and 10:53 (`sid-draw` 8, `sid-params` 47, `sid-vst3` 6), 60 at 10:29, 59 at 09:46. 57 on 2026-12-14 21:19 and 20:51 (workspace: `sid-draw` 8, `sid-params` 43, `sid-vst3` 6), the two new ones the packer's. 55 at 20:35 and 19:41. 43 at 12:24; 35 after program format 2 that morning.
- **v2026.12.3 is published** (user, 2026-12-17, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.3>, tested and built in 4 min 14 s from this repository at `8542556` and `undead-sid` at `c8f6da7`. New: what `.github/release-notes/v2026.12.3.md` lists; it is the first release that writes program format 4. Archives: Linux 959 kB, macOS universal 1,357 kB, Windows 710 kB; downloaded and their checksums match. Tested in REAPER on Linux and Ableton Live on macOS by its notes; a newly exported Live set, with the rights notice in it, opened fine in Live (user, 2026-12-17). Windows has still not been run in a host.
- **v2026.12.2 is published** (user, 2026-12-15, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.2>, the first one made with `scripts/release.sh`, tested and built in 3 min 47 s from this repository at `be0ad78` and `undead-sid` at `5af7a9a`. New: the back of the panel, and a damaged `.sid` file no longer ends the editor. Archives: Linux 842 kB, macOS universal 1,141 kB, Windows 586 kB; downloaded and their checksums match. Tested in Ableton Live on macOS by its notes; REAPER is not named there, and Windows has still not been run in a host.
- **v2026.12.1 is published** (user, 2026-12-15, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.1>, built in 1 min 28 s from this repository at `719f645` and `undead-sid` at `0e6f2e9`. Everything marked "new in v2026.12.1" here, and the name and title of a tune's instrument saved with PROGRAM off. From this release on parameter IDs 25, 37, 38 and the voices' offsets 8 and 9 are frozen too. Archives: Linux 827 kB, macOS universal 1,113 kB, Windows 567 kB; downloaded and their checksums match. Works in REAPER on Linux (the build installed here, 2026-12-15 11:14) and in Ableton Live on macOS (user: "tested on mac", with no detail on what was tried, so a packed Live set opened there is not confirmed). Windows has still not been run in a host. The published notes name macOS as tested; the file in `.github/release-notes/` was corrected after the tag.
- **Reference page (user, 2026-12-15): built.** `docs/reference.html` explains every control with a marked picture of the panel, drawn examples and one table per part, and the main page is shorter for it. A test checks its tables and the counts. The pictures come from `scripts/build-shots.sh`. Seen in headless Chrome, desktop and phone width.
- **New in v2026.12.1 (2026-12-14): the page's demo.** `clean_room.sid` in four forms as a chart after the editor, with the export's notes played by the plugin's instruments (`--replay`) as the new part. `docs/demo/` is the one exception to the rule against bundling tune-derived files. In [plan-song-export.md](plan-song-export.md).
- **New in v2026.12.1 (2026-12-14): exports of 1, 3 or 5 minutes, a packed Live set, no stall at the end of an export.** In [plan-song-export.md](plan-song-export.md). The build of 2026-12-14 20:56 with these works in REAPER on Linux (user: "works", with no detail on what was tried).
- **New in v2026.12.1 (2026-12-14): a subsong stepper, a PLAY button and a label in the saved state.** The stepper reads another subsong of a dropped file; PLAY plays the tune itself so the user hears which one it is; the label (`NAME` section) lets a reloaded project say whose sound it holds. They work in REAPER on Linux (user). Detail in [plan-song-export.md](plan-song-export.md), "Export from the panel", and [architecture-tune-patches.md](architecture-tune-patches.md).
- **Export from the panel and as a Live set (2026-12-14).** An EXPORT button on the panel writes a dropped tune's archive to `UndeadSID` in the user's documents; the archive can hold an Ableton Live set beside the REAPER project. Both are in [plan-song-export.md](plan-song-export.md).
  - Record of the first spike (2026-12-13): extraction and playback already existed in `sid-player`; `PatchSynth::frame` allocates and starts notes on a 20 ms grid, so the plugin plays programs through `sid-instrument` instead. The first distance figures (knobs 16 to 30 dB off for arpeggios, noise and swept basses) compared raw chip output against the instrument's output stage, without aligning the starts and over the silent tail; the figures in the architecture doc replace them. Extraction of a one-minute tune takes about 1.2 s native and 1.6 s in wasm. The page's wasm grew from 148 kB to about 300 kB. baseview sets `WM_NAME` and not `_NET_WM_NAME`, so the standalone window shows no title on GNOME Wayland (inferred from `xprop`).
- **Legato (2026-12-14): a parameter and a switch in the panel's footer.** ID 22, a toggle, off by default: a note played while exactly one other is held moves that voice to the new pitch with no new attack (`sid_instrument::Instrument::note_on_tied`, through `sid_params::player::note_on`). Made for the tied notes of an exported tune; the reasons are in [plan-song-export.md](plan-song-export.md), "Tied notes". 41 parameters now. Not tried in a host. Tests: workspace run of 2026-12-14 12:34 against `undead-sid` `f565fc3`, 43 passed. `docs/screenshot.png` predates the switch and has to be retaken from the running program.
- **More voices (user, 2026-12-14): one to four chips per instance, in stereo.** A SID has three voices, so more voices means more chips, as machines with several SIDs had: `sid_params::chips::Chips` holds four `sid_instrument::Instrument`s with the same patch and clocks the first N. Parameters `Chips` (ID 23, 1 to 4, default 1) and `Chip Spread` (ID 24, 0 to 100 %, default 0); neither is set by a patch. 43 parameters now. Decided by the user: at most four chips, and panning. Decided here: (1) notes fill chip 1 first, so three notes or fewer sound as on one chip whatever the count (measured through the wasm: the idle chips add 1.8e-7); when every voice is taken the note held longest gives way. (2) Panning is one spread control, not a pan per chip: places at full spread are left and right for two chips, middle, left, right for three, and a third left, a third right, left, right for four; a centered chip has gain 1 on both sides, so spread 0 is the old mono sound on both channels. A place moves over 10 ms, sample by sample. (3) The chips' outputs are added unscaled: three notes are as loud as before, and twelve notes peak near 1.9 at the default level (measured), so the user turns LEVEL down for big chords. Open (user): whether to scale by the count instead. (4) Each chip has its own filter, so six notes through two filters are not six through one. (5) On the panel: X1 to X4 under the chip model buttons, and a WIDE bar in the footer, dragged like a knob and gray at one chip. The PAL label moved from the footer to the header's subtitle to make room, and a footer message is cut at 28 characters. (6) The plugin writes left and right to its stereo bus (it wrote the same signal to both), the page's worklet does the same, and the standalone pipes two channels. The monitor shows the mean of the two, the envelope bars the highest level per voice row, and the keys light for all twelve voices. A host that gives one output channel gets the mean of both sides (found in review; it got the left side only). Unit tests in `chips.rs` (six) pass: workspace run of 2026-12-14 14:57, 49 passed. Starting up allocates four chips: 92 ms against 27 ms for one, measured in the wasm. Not tried in a host. `docs/screenshot.png` predates all of it.
- **Song export (2026-12-14): steps 1 to 4 built.** A tune as a MIDI file plus its instruments, to open in a DAW and play with this plugin: a dropped `.sidpatch` bank loads, `undead-sid --export` and the page's export button write the archive, on request with a REAPER project that has every track set up and with the tune's sampled sound as a file. The REAPER projects open in REAPER (user, 2026-12-14); the written DAW workflow (step 5) is not done, and program change and multitimbral playback are open. Its own plan: [plan-song-export.md](plan-song-export.md). It makes one existing open item matter more: the program list.

## References

- [undead-sid source](https://github.com/wistrand/undead-sid)
- [Steinberg bundle layout](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BFormat.html) and [plugin locations](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BLocations.html)
- [Apple guidance on notarizing plugins](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and [Gatekeeper approval](https://developer.apple.com/news/?id=saqachfa)

