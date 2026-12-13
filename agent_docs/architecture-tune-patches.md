# Tune patches and register programs

How a dropped `.sid` file becomes playable patches, how a patch's register program reaches
the chip, and what is saved. Built 2026-12-13; works in REAPER 7.86 on Linux x64 (user).
The history, measurements in full and open items are in [plan.md](plan.md), "Open
questions", "Tune-extracted patches".

## What the user gets

Drop a `.sid` file on the panel. The footer counts the percent read, then the tune's
instruments (at most nine, most used first) follow the factory patches in the selector and
the first is loaded. The tune's title stays in the filter row. Each tune patch is two
things at once:

- knob values: the nearest the 40 parameters come to the instrument, editable as any patch;
- a register program: what the tune's player did to the voice frame by frame.

The PROGRAM switch beside the title chooses between them. On, notes play the program and
the controls it overrides are drawn dim. Off, the same patch plays as its knobs alone and
the program stays in hand.

## Where the code is

| Step                           | Code                                                                                 |
|--------------------------------|--------------------------------------------------------------------------------------|
| Run the tune, find instruments | `sid_player::extract::Extractor` (`undead-sid`), stepwise                            |
| Extraction for this project    | `sid_params::tune`: `Extraction`, `title`, `NOT_IN_A_PATCH`                          |
| Instrument to knob values      | `sid_params::tune::to_knobs`, which also lists what the knobs cannot say             |
| Instrument to program          | `sid_params::tune::to_program`                                                       |
| Program type and playback      | `sid_instrument::Program` in `Patch::program` (`undead-sid`)                         |
| Program bytes, the slot        | `sid_params::program`: `encode`, `decode`, `Slot`                                    |
| Reading in slices              | `sid_editor::TuneJob`, `EditorParams::load_tune`, `Ui::tick`                         |
| Drop, switch, dimming          | `sid_editor`: `Ui::drop_files`, `Ui::drop_tune`, `ProgramChoice`, `Kept`, `panel.rs` |
| Saved state                    | `crates/sid-vst3/src/state.rs`, section `PROG`                                       |
| Plugin handoff                 | `link.rs`, `view.rs` (`Gesture::Program`), `processor.rs` (`Engine::program`)        |
| Web page                       | `ui_file`, `ui_drop`, `ui_program`, `synth_program` in `sid-web`                     |
| Standalone                     | `--drop FILE`, `--sid FILE`, `--knobs`, `--wav` in `sid-standalone`                  |

## Reading a tune

`EditorParams::load_tune` takes the file's bytes and returns a `TuneJob`. `Ui::tick` calls
`TuneJob::step` once per frame (the window adds a second slice, since its frames are 33 ms
apart) until it returns 1, then `finish`. A slice plays 30 tune frames: 10 to 15 ms
native, at most 27 ms measured in wasm. A minute of tune is 100 slices. The first 60 s of
the first subsong are read. A file over 1 MiB or without the `PSID` or `RSID` magic is
refused with a footer message.

The result is a `Tune`: the title from the file header and one `PatchInfo` per instrument
with `values` (from `to_knobs`) and `program` (40 bytes from `to_program`). The editor
does not look into the bytes.

## What a program is

`sid_instrument::Program` is fixed-size plain data: up to eight waveform steps (control
bits and a tick count each), a pulse program (knob, fixed, one-way sweep, swing) and a
pitch program (steady, arpeggio of up to eight notes, falling drum pitch, vibrato). It is
a pure function of the modulation ticks since the note began, 50 a second, so it keeps no
state and needs no allocation.

With a program in the patch, every voice takes its waveform, its pulse width (unless the
pulse program is `Knob`) and its pitch movement from the program. The waveform buttons,
the width knobs and the modulation row are not read. Envelope, tuning, filter, pitch bend,
chip model and level stay knobs and stay live. The pitch part stops where it stands when
the note is released; waveform and pulse run on through the release. Gate and test bits in
a waveform step are ignored.

## How the program reaches the instrument

The program is not a parameter, so the host does not carry it.

```
Ui::select_patch or the PROGRAM switch
  -> Kept (ProgramChoice: held bytes, on or off)      # what the editor shows
  -> Gesture::Program(bytes or none)                  # queued with the patch's edits
     plugin:     view.rs drain -> program::Slot -> process -> Engine::program -> Patch::program
     standalone: synth thread reads Shared::try_program each block
     web page:   ui_program -> worklet message -> synth_program -> Player::set_program
```

- `program::Slot` is a sequence-counted set of atomics. Writers (the editor's drain and
  `setState`, both off the audio thread) take a mutex. `process` reads without waiting; a
  read that meets a write is retried on the next block.
- The slot's address goes from processor to controller in the same host message as the
  monitor's (`link.rs`), and only within one process. A host that runs the two halves in
  separate processes plays tune patches as knobs.
- The engine's `Settings` are rebuilt from the parameters, which know no program;
  `Engine::render` puts `Engine::program` back into the patch whenever it is dirty.
- The view calls `IComponentHandler2::setDirty` when a program is set or cleared.

## What is kept and what is saved

| Thing                                | Lives in                           | Survives                            |
|--------------------------------------|------------------------------------|-------------------------------------|
| Knob values                          | the parameters                     | the project                         |
| The program in use                   | `Slot`, state section `PROG`       | the project                         |
| A program switched off               | `Kept` (controller)                | closing the window, not a reload    |
| The tune's patch list and title      | `Kept` (controller)                | closing the window, not a reload    |

The `PROG` section is a tag, a length and the 40 bytes of `sid_params::program` format 1,
after the parameter entries. A state without the section has no program and clears the one
in use. A section that is cut short, or of a format this build does not know, is taken as
absent and the parameters still load. The byte layout is in the header of
`crates/sid-params/src/program.rs`.

## Rules

- Never bundle or commit anything extracted from a tune: patch lists, program bytes,
  renders, projects that hold a `PROG` section from one. The two tunes in
  `undead-sid/docs/tunes` are original and are the ones to test with.
- Never change the meaning of program format 1 once a build has been published. A new
  layout takes a new format number.
- Never call `Slot::set`, `Slot::get`, `Ui::tick`, `Ui::drop_files`, `Ui::drop_tune` or
  anything in `sid_params::tune` on an audio thread. `Slot::read` is the audio thread's.
- Never treat `settings.patch.program` in the processor as the truth: `Engine::program` is.
- Always tell the user that a saved project holds data derived from the tune they dropped,
  in the place they meet it. It is said in three: on the panel under the tune's title
  (`TUNE_NOTICE` in `panel.rs`, shown while the instance holds a tune's patches or a
  program), in `docs/INSTALL.md` ("Tunes you drop on the panel", shipped in every
  archive), and in `README.md` and on the web page. Never remove one without the user.
  The wording states the fact and does not give legal advice; keep it that way.

## Known gaps

- The host's undo of a patch change restores the parameters, not the program.
- Only the first subsong is read, and there is no way to pick another.
- The patch list is not saved: after a reload the sound is there, the list is not.
- Notes of a patch whose attack is faster than its release speak about 30 ms late: the
  chip's envelope counter has to wrap, and the instrument does no hard restart.
- No lights on the keys for which voice plays.
- Untested: Windows, macOS, a real drag onto the standalone window or the web page.

## Checking it

`undead-sid --sid FILE --patch N --hold 48,55 --wav OUT.wav` renders a held fifth three
ways (the extractor's own synth as reference, the instrument with the program, the knobs
alone) and prints `specmetric`'s band distance of the last two from the first. Both go
through the C64 output stage, each is taken from its own first sound, and the comparison
stops where the reference has died away. `UNDEAD_SID_HOLD_FRAMES` sets the note length.

Measured 2026-12-13 on the 18 instruments of the two original tunes, 6581: programs 1.7 to
5.9 dB from the reference, where two exact renders are about 3 dB apart; knobs alone 1.8
to 6.9 dB for notes of 8 frames and up to 26.5 dB for notes of 50. One instrument (three
frames of noise) is too short for the measure.

The unit tests cover the program bytes, the slot and the state section. The panel and the
page's audio path were checked by driving `docs/undead_sid.wasm` under Deno.
