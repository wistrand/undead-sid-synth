# Plan: the UndeadSID VST3 instrument

> Status: milestones 1 to 4 in progress; the editor works in REAPER 7.86 on Linux x64, and the macOS build loads, shows its editor and plays in Ableton Live 12.4.25b3 on macOS 26.4.1 arm64 (user, 2026-12-14; the editor's half size there is fixed and confirmed). Windows has not been tried. State is saved with the project (format version 1). The plugin plays the chip through
> `sid-instrument` with 28 host parameters. The as-a-user archive pass of milestone 1 is
> postponed (user, 2026-12-12). The `sid-instrument` unit tests passed on 2026-12-12, before `Instrument::envelope` was added; the tests in this repository were first run on 2026-12-13: `sid-draw` 8, `sid-params` 5 and `sid-vst3` 3 (the state format) pass, after one wrong hand-written expectation in `sid-draw` (a line's pixels) was corrected to what Bresenham draws. `sid-editor` has no tests. Track progress in the checkboxes
> under "Milestones".

Proposed v0.1. Free and open source, Rust, Apache 2.0.

A musician should be able to download one archive, copy one plugin bundle, rescan, and play a SID instrument offline. A contributor should be able to build it with Cargo and the platform toolchain.

What is built is described in the `architecture-*` docs: [architecture-plugin.md](architecture-plugin.md),
[architecture-editor.md](architecture-editor.md), [architecture-tune-patches.md](architecture-tune-patches.md),
[architecture-lab.md](architecture-lab.md) and its parts. Licensing rules are in [dependencies.md](dependencies.md),
the macOS release decision in [gotchas.md](gotchas.md). This file keeps the milestones' checklists and
what is still open.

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
  - Done as 28 parameters (40 since the modulation work) in `crates/sid-params/src/params.rs`, per voice row as in [architecture-editor.md](architecture-editor.md), plus tuning. IDs are provisional until milestone 3. With no filter mode on, the voices bypass the filter; with any on, all three go through it. Output level is a gain after the chip, because the volume register moves the 6581's mixer DC.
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
- The full panel (`crates/sid-editor/src/panel.rs`) has every region of [architecture-editor.md](architecture-editor.md) plus the keyboard strip. `cargo run -p sid-editor --example render_panel -- out.png 150` renders it without a window.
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

## Planned, not built

**sound from the standalone on macOS (user, 2026-12-14).** The standalone has sound on Linux only because it pipes its samples to `pw-cat`, `pacat` or `aplay`. On macOS it will call CoreAudio's AudioQueue directly from Rust:

- No crate: AudioToolbox is a system framework, linked with `#[link(name = "AudioToolbox", kind = "framework")]`. About 150 lines of `unsafe` behind `cfg(target_os = "macos")`, in `crates/sid-standalone`. The Linux build is not touched.
- Five functions and one callback (inferred from the API, to be checked when written): `AudioQueueNewOutput`, `AudioQueueAllocateBuffer`, `AudioQueueEnqueueBuffer`, `AudioQueueStart`, `AudioQueueDispose`. Float 32, two channels, the synth thread's rate.
- The callback runs on a system audio thread. It only copies samples out of a lock-free ring that the synth thread fills, as `Monitor`'s preview ring does. Never allocate or lock in it.
- Rejected: a Swift script on the end of the pipe, as `../melker` records with (`src/ai/macos-audio-record.swift`). It needs the Xcode tools at run time and starts slowly, and whoever runs the standalone compiled it with `cargo` anyway. It is not in the release archives.
- Rejected for now: an audio crate such as `cpal`, a dependency decision.
- Test: it cannot be compiled or heard on Linux. Add a step to `.github/workflows/macos.yml` that builds `sid-standalone` for both targets, as the compile check (today the workflow builds `sid-vst3` only, through `scripts/package-macos.sh`). Then the user runs `cargo run --release -p sid-standalone` on a Mac and listens. Expect a round or two of fixes after the first run.
- Windows stays without sound from the standalone. `--export` needs no audio and should work on both; nobody has tried it there.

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

## References

- [undead-sid source](https://github.com/wistrand/undead-sid)
- [Steinberg bundle layout](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BFormat.html) and [plugin locations](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BLocations.html)
- [Apple guidance on notarizing plugins](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and [Gatekeeper approval](https://developer.apple.com/news/?id=saqachfa)
