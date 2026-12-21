# Architecture: the plugin and its instrument

The crates, how this repository depends on `undead-sid`, the dependency budget, the build
options, and what the instrument does beyond notes: modulation, ring and sync, tight timing,
legato, more chips, factory patches. The panel is in [architecture-editor.md](architecture-editor.md),
a tune's patches in [architecture-tune-patches.md](architecture-tune-patches.md).

## Design constraints

- Keep the chip model and instrument free of external crates. Isolate VST3 integration in a separate crate.
- Target one direct external dependency for the wrapper. Review its transitive dependencies, licenses and build requirements before adopting it.
- Require no separate runtime downloads, installer, account, internet connection for synthesis, sample packs or background services.
- Keep paid signing credentials optional. Test the actual downloaded package before advertising platform support.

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

## Instrument features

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

**Factory patches (2026-12-12).** 24 patches (nine at first) in `crates/sid-params/src/patches.rs`, written for this project and not yet judged by ear. A patch sets the 26 voice and filter parameters and leaves chip model and output level alone. The footer's previous and next buttons load one as ordinary parameter edits through the host, so nothing new is saved: no patch number, no state format change. The name shown is derived: the patch last chosen, or whichever patch the values equal, with a mark when they differ. After reopening a project with edited values the name falls back to the first patch with the mark. Not done: a VST3 program list for the host's own preset menu, and patches in the build without the editor. Since 2026-12-13 the edits of one patch change are wrapped in `IComponentHandler2::startGroupEdit` and `finishGroupEdit`, so a host that honors groups undoes it as one step; a host without the interface gets the edits ungrouped. Whether REAPER honors it is not checked.

**Modulation, pitch bend and per-voice filter routing (2026-12-12).** Added in `sid-instrument` and exposed as 12 new parameters, 40 in all: pitch-bend range and the pitch wheel (IDs 20, 21), vibrato rate, depth and delay, pulse-width sweep rate and depth, arpeggio and arpeggio speed (30 to 36), and "To Filter" per voice (offset 7). Modulation is shared by the three voices, restarts with each note and steps 50 times a second. The wheel reaches the plugin through `IMidiMapping` as an ordinary parameter and is never restored from a saved state. Factory patches now set 36 parameters, modulation included, and fourteen that use it were added at the end, 23 patches in all (SWEEP LEAD, ARP MINOR, ARP MAJOR, SOLO SAW, PWM PAD, FAT BASS, OCTAVE BASS, FIFTH DRONE, SLOW ARP MINOR, SLOW ARP MAJOR, WOBBLE FLUTE, SIREN, CHORD PLUCK, MOVING COLORS). None has been judged by ear. Builds; the new unit tests compile but have not been run, and nothing was tested in a host. Not done: the editor panel has no controls for the new parameters, so they are reachable only through the host's generic controls and automation. Not done: waveform sequences per tick (drums), deferred with the step-table idea below.

**Legato (2026-12-14): a parameter and a switch in the panel's footer.** ID 22, a toggle, off by default: a note played while exactly one other is held moves that voice to the new pitch with no new attack (`sid_instrument::Instrument::note_on_tied`, through `sid_params::player::note_on`). Made for the tied notes of an exported tune; the reasons are in [plan-song-export.md](plan-song-export.md), "Tied notes". 41 parameters now. Not tried in a host. Tests: workspace run of 2026-12-14 12:34 against `undead-sid` `f565fc3`, 43 passed. `docs/screenshot.png` predates the switch and has to be retaken from the running program.

**More voices (user, 2026-12-14): one to four chips per instance, in stereo.** A SID has three voices, so more voices means more chips, as machines with several SIDs had: `sid_params::chips::Chips` holds four `sid_instrument::Instrument`s with the same patch and clocks the first N. Parameters `Chips` (ID 23, 1 to 4, default 1) and `Chip Spread` (ID 24, 0 to 100 %, default 0); neither is set by a patch. 43 parameters now. Decided by the user: at most four chips, and panning. Decided here: (1) notes fill chip 1 first, so three notes or fewer sound as on one chip whatever the count (measured through the wasm: the idle chips add 1.8e-7); when every voice is taken the note held longest gives way. (2) Panning is one spread control, not a pan per chip: places at full spread are left and right for two chips, middle, left, right for three, and a third left, a third right, left, right for four; a centered chip has gain 1 on both sides, so spread 0 is the old mono sound on both channels. A place moves over 10 ms, sample by sample. (3) The chips' outputs are added unscaled: three notes are as loud as before, and twelve notes peak near 1.9 at the default level (measured), so the user turns LEVEL down for big chords. Open (user): whether to scale by the count instead. (4) Each chip has its own filter, so six notes through two filters are not six through one. (5) On the panel: X1 to X4 under the chip model buttons, and a WIDE bar in the footer, dragged like a knob and gray at one chip. The PAL label moved from the footer to the header's subtitle to make room, and a footer message is cut at 28 characters. (6) The plugin writes left and right to its stereo bus (it wrote the same signal to both), the page's worklet does the same, and the standalone pipes two channels. The monitor shows the mean of the two, the envelope bars the highest level per voice row, and the keys light for all twelve voices. A host that gives one output channel gets the mean of both sides (found in review; it got the left side only). Unit tests in `chips.rs` (six) pass: workspace run of 2026-12-14 14:57, 49 passed. Starting up allocates four chips: 92 ms against 27 ms for one, measured in the wasm. Not tried in a host. `docs/screenshot.png` predates all of it.

## Releases

**v2026.12.5 is published** (user, 2026-12-21, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.5>, from this repository at `6583544` and `undead-sid` at `9a91f7d`. New: what `.github/release-notes/v2026.12.5.md` says, most of it tunes for two or three SID chips. Tried by the user before publishing: the draft's macOS archive in Ableton Live on macOS, with a three-chip tune's exported Live set. The Linux plugin tried in REAPER the same day was a local build of the same code, not the draft's archive (inferred: no download of it was seen). Windows is untried.

**v2026.12.4 is published** (user, 2026-12-20, a pre-release): what `.github/release-notes/v2026.12.4.md` says.

**v2026.12.3 is published** (user, 2026-12-17, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.3>, tested and built in 4 min 14 s from this repository at `8542556` and `undead-sid` at `c8f6da7`. New: what `.github/release-notes/v2026.12.3.md` lists; it is the first release that writes program format 4. Archives: Linux 959 kB, macOS universal 1,357 kB, Windows 710 kB; downloaded and their checksums match. Tested in REAPER on Linux and Ableton Live on macOS by its notes; a newly exported Live set, with the rights notice in it, opened fine in Live (user, 2026-12-17). Windows has still not been run in a host.

**v2026.12.2 is published** (user, 2026-12-15, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.2>, the first one made with `scripts/release.sh`, tested and built in 3 min 47 s from this repository at `be0ad78` and `undead-sid` at `5af7a9a`. New: the back of the panel, and a damaged `.sid` file no longer ends the editor. Archives: Linux 842 kB, macOS universal 1,141 kB, Windows 586 kB; downloaded and their checksums match. Tested in Ableton Live on macOS by its notes; REAPER is not named there, and Windows has still not been run in a host.

**v2026.12.1 is published** (user, 2026-12-15, a pre-release): <https://github.com/wistrand/undead-sid-synth/releases/tag/v2026.12.1>, built in 1 min 28 s from this repository at `719f645` and `undead-sid` at `0e6f2e9`. Everything marked "new in v2026.12.1" here, and the name and title of a tune's instrument saved with PROGRAM off. From this release on parameter IDs 25, 37, 38 and the voices' offsets 8 and 9 are frozen too. Archives: Linux 827 kB, macOS universal 1,113 kB, Windows 567 kB; downloaded and their checksums match. Works in REAPER on Linux (the build installed here, 2026-12-15 11:14) and in Ableton Live on macOS (user: "tested on mac", with no detail on what was tried, so a packed Live set opened there is not confirmed). Windows has still not been run in a host. The published notes name macOS as tested; the file in `.github/release-notes/` was corrected after the tag.
