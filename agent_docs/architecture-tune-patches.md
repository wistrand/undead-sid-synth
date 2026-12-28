# Tune patches and register programs

How a dropped `.sid` file becomes playable patches, how a patch's register program reaches
the chip, and what is saved. Built 2026-12-13; works in REAPER 7.86 on Linux x64 (user).
The history, measurements in full and open items are under "History" at the end.

## What the user gets

Drop a `.sid` file on the panel (on the web page also: Import SID under it, for devices
that cannot drag a file in). The footer counts the percent read, then the tune's
instruments (at most nine, most used first) follow the factory patches in the selector and
the first is loaded. The tune's title stays in the filter row. Each tune patch is two
things at once:

- knob values: the nearest the parameters come to the instrument, editable as any patch;
- a register program: what the tune's player did to the voice frame by frame.

The PROGRAM switch beside the title chooses between them. On, notes play the program and
the controls it overrides are drawn gray, labels included (`DISABLED`, `DISABLED_INK` in
`panel.rs`). Off, the same patch plays as its knobs alone and the program stays in hand.

A dropped tune or bank arrives with the switch off (the user's decision, 2026-12-14):
knobs are what every control works on. The switch is then sticky: `Ui::program_wanted`
holds how it was last left, and stepping to another patch that has a program keeps it.
A window opened on a project whose program is playing starts with it on.

## Where the code is

| Step                           | Code                                                                                                    |
|--------------------------------|---------------------------------------------------------------------------------------------------------|
| Run the tune, find instruments | `sid_player::extract::Extractor` (`undead-sid`), stepwise                                               |
| Extraction for this project    | `sid_params::tune`: `Extraction`, `Instruments`, `title`, `NOT_IN_A_PATCH`                              |
| A bank's patches               | `sid_params::tune::bank`, `BankReading` in `editing.rs`                                                 |
| The tune's call rate           | `tune::program_speed` (programs), `tune::at_frame_rate` (knobs)                                         |
| Instrument to knob values      | `sid_params::tune::to_knobs`, which also lists what the knobs cannot say                                |
| Instrument to program          | `sid_params::tune::to_program`                                                                          |
| Program type and playback      | `sid_instrument::Program` in `Patch::program` (`undead-sid`)                                            |
| Program bytes, the slot        | `sid_params::program`: `encode`, `decode`, `Slot`                                                       |
| Reading in slices              | `sid_editor::TuneJob`, `EditorParams::load_tune`, `Ui::tick`                                            |
| Export from the panel          | `sid_editor::ExportJob`, `TuneFile`, `EditorParams::export_tune`, `Ui::export_more`, `write_export`     |
| Subsong stepper                | `Ui::step_song`, `Panel::draw_song`, `Tune::songs` and `song`, `sid_params::tune::songs`, `ui_song`     |
| Playing the tune (PLAY)        | `sid_editor::PreviewJob`, `Ui::feed_preview`, `Monitor::preview_*`, `editing::play_tune`, `ui_preview`  |
| Drop, switch, dimming, removal | `sid_editor`: `Ui::drop_files`, `Ui::drop_tune`, `Ui::forget_tune`, `ProgramChoice`, `Kept`, `panel.rs` |
| Saved state                    | `crates/sid-vst3/src/state.rs`, section `PROG`                                                          |
| Plugin handoff                 | `link.rs`, `view.rs` (`Gesture::Program`), `processor.rs` (`Engine::program`)                           |
| Web page                       | `ui_file`, `ui_drop`, `ui_forget`, `ui_program`, `synth_program`, `program_message_length` in `sid-web` |
| Standalone                     | `--drop FILE`, `--sid FILE`, `--knobs`, `--wav`, `--export` in `sid-standalone`                         |

## Reading a tune or a bank

An NTSC tune (its header says NTSC alone) is run by the extractor on an NTSC machine, so its
song counts cycles of the NTSC clock and its patches hold register values for it. The plugin
has no PAL/NTSC switch: its chip is always on the PAL clock, and `tune::on_pal` converts the
song once, in `Extraction::finish` and in `Export::finish`. Cycle counts become PAL ones;
fixed pitches, slide steps and swell growth are multiplied by 1.038; cents and step counts
need nothing. A step of such a tune is then 16,469 PAL cycles, which the program plays at
speed 306 (59.77 steps a second where the tune has 59.83) and the knobs get by re-timing, as
for any tune on a timer of its own. Format 4 holds that; nothing new is saved. PLAY and the
export's reference and samples run the tune on its own machine and clock.
Not measured: the envelopes of a PAL chip against an NTSC tune's steps (3.8 % slower).

`EditorParams::load_tune` takes the file's bytes and returns a `TuneJob`. `Ui::tick` calls
`TuneJob::step` once per frame (the window adds a second slice, since its frames are 33 ms
apart) until it returns 1, then `finish`. A slice plays 30 tune frames: 10 to 15 ms
native, at most 27 ms measured in wasm. A minute of tune is 100 slices. The first 60 s of
the file's start song are read, or of the one the panel's stepper is moved to. A file over 1 MiB or without the `PSID` or `RSID` magic is
refused with a footer message.

A file that is not a tune is tried as a `.sidpatch` bank (`sid_params::tune::bank`): text
with one `patch ...` line per instrument, the format of `sid-player`'s `patch.rs`. Its
patches (at most 64) become patches here the same way, at once, with the file's name where
the title would be. A bank's text rounds some values, so a patch from a bank can differ
from the same patch read from the tune by one step in a program byte.

A file that is neither is tried as Sidplayer music, a `.mus` file (`editing::load_tune`, 2026-12-23): it has no signature, so it comes last, known by its layout. It gives one song, names no chip and is NTSC. `ui.rs` keeps the dropped file for EXPORT and PLAY by its name ending in `.mus`. A `.str` file of the same name beside it joins it as six voices on two chips (`Ui::drop_files`, `EditorParams::join_tune`), assumed and said so on the message line. Its header is `sid_params::tune::header`; [architecture-lab.md](architecture-lab.md) has the rest.

A tune that calls its player several times a frame has programs that step that often.
The rate comes with the patches (`tune::Instruments`): measured from a tune, read from the
comment line of a bank. A program plays at that rate (`Program::speed`); the knobs step
once a frame, so for them a patch is re-timed first (`tune::at_frame_rate`), whether the
rate is a whole number of calls a frame or a timer's own. See "Tunes
that call their player several times a frame" in
[plan-song-export.md](plan-song-export.md).

The result is a `Tune`: the title from the file header and one `PatchInfo` per instrument
with `values` (from `to_knobs`) and `program` (304 bytes from `to_program`). The editor
does not look into the bytes.

## What a program is

`sid_instrument::Program` is fixed-size plain data: up to eight waveform steps (control
bits and a tick count each), a pulse program (knob, fixed, one-way sweep, swing), a pitch
program and a speed. The pitch program is steady, an arpeggio of up to eight notes, a
falling drum pitch, a vibrato, a vibrato that grows, or a table of up to 64 steps (an
offset from the note or a fixed register value each) that then holds, loops or slides. It is a
pure function of the ticks since the note began, so it keeps no state and needs no allocation.

A tick is 1/50 s at speed 256 (`PROGRAM_SPEED_ONE`). A tune that called its player twice
a frame gets 512, and while the patch has that program every tick of the instrument is
that much shorter. The extractor writes every pitch movement as a table since 2026-12-14,
except a vibrato that grows (`PitchProgram::Swell`, since 2026-12-16), so a tune patch's
pitch program is steady, a table or that; the other kinds are still played and stored. As
knobs a vibrato that grows is a steady one, as wide as the tune's is after half a second.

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
  `setState`, both off the audio thread) take a mutex. `process` compares one counter
  (`Slot::written`) a block and reads the program only when it changed, without waiting;
  a read that meets a write is retried on the next block.
- The slot's address goes from processor to controller in the same host message as the
  monitor's (`link.rs`), and only within one process. A host that runs the two halves in
  separate processes plays tune patches as knobs.
- The engine's `Settings` are rebuilt from the parameters, which know no program;
  `Engine::render` puts `Engine::program` back into the patch whenever it is dirty.
- The view calls `IComponentHandler2::setDirty` when a program is set or cleared.

## What is kept and what is saved

| Thing                                 | Lives in                     | Survives                               |
|---------------------------------------|------------------------------|----------------------------------------|
| Knob values                           | the parameters               | the project                            |
| The program in use                    | `Slot`, state section `PROG` | the project                            |
| A program switched off                | `Kept` (controller)          | closing the window, not a reload       |
| The tune's patch list and title       | `Kept` (controller)          | closing the window, not a reload       |
| The dropped `.sid` file (path, bytes) | `Kept` (controller)          | closing the window, not a reload       |
| On the page: the dropped tune's file  | the tab's session storage    | a reload of the tab, until Remove tune |

The `PROG` section is a tag, a length and the 304 bytes of `sid_params::program` format 3 (4 if its waveform steps repeat, its pulse width wraps or its vibrato grows; the 504 bytes of format 5 if it has envelope steps, a cutoff table or pitch steps in register units, and its 1864 bytes if it has more chords than one),
after the parameter entries. Format 2 (the same 304 bytes without gate ticks and cut,
written on 2026-12-14 until the evening) still loads: the gate follows the note and the
patch's release runs. A section of 40 bytes in format 1, as builds before 2026-12-14 wrote
it, still loads: speed one, no table. A state without the section has no
program and clears the one in use. After it comes a `NAME` section when the sound has a
label, since 2026-12-15 also without a program (before, a tune's patch saved as knob
settings lost its name, title and notice, and so did the first patch of a dropped tune): the instrument's name and the tune's title on two lines, printable ASCII, 64 bytes
at most (`program::label`). Nothing that plays reads it. The editor shows it, in the
footer and under TUNE, when a project is opened whose patch list is gone, so the user
sees that the instance holds a tune's sound and which (user, 2026-12-14). The editor sets
it when a tune's patch is chosen (`Kept::set_label`, carried to the processor's `Slot`
with the program); the export writes it into each track's state. v0.1.0 skips the
section. A section that is cut short, or of a format this build
does not know, is taken as absent and the parameters still load. The byte layout is in
the header of `crates/sid-params/src/program.rs`.

The tune itself is not saved, on purpose (user's choice; reasons reviewed 2026-12-15):

- The instance needs the loaded instrument to sound the same after a reload. It needs the
  tune only for PLAY, EXPORT and choosing another instrument.
- A `.sid` file is the whole work. One instrument is settings and a short table, with no
  melody or arrangement. The difference is one of degree: a program is still derived from
  the tune, so the notice stays.
- People share projects without knowing what is inside. An export carries far more of the
  tune, but the user asks for that file.

An idea, not planned: a fingerprint of the file and the subsong number in a new section, so
that a tune dropped again is recognized. Never save its path, which can hold a user's name.

## Rules

- Never save a dropped tune's bytes or path in the state.
- Never bundle or commit anything extracted from a tune: patch lists, program bytes,
  renders, projects that hold a `PROG` section from one. The two tunes in
  `undead-sid/docs/tunes` are original and are the ones to test with.
- Never change the meaning of a program format once a build has been published. A new
  layout takes a new format number. Formats 1 to 4 are fixed (4 by the user, 2026-12-17,
  before its first release).
- Never call `Slot::set`, `Slot::get`, `Ui::tick`, `Ui::drop_files`, `Ui::drop_tune`, `Ui::forget_tune` or
  anything in `sid_params::tune` or `sid_params::export` on an audio thread. `Slot::read` is the audio thread's.
- Never treat `settings.patch.program` in the processor as the truth: `Engine::program` is.
- Always tell the user that a saved project holds data derived from the tune they dropped,
  in the place they meet it. It is said in three: on the panel under the tune's title
  (`TUNE_NOTICE` in `panel.rs`, shown while `Ui::holds_tune_data`: a tune's patches in the
  list, a program or a saved label; a tune that gave no instruments does not show it, user,
  2026-12-17), in `docs/INSTALL.md` ("Tunes you drop on the panel", shipped in every
  archive), and in `README.md` and on the web page. Never remove one without the user.
  The wording states the fact and does not give legal advice; keep it that way.

## Playing the tune itself

The PLAY button, in the place of the TUNE label, plays the dropped tune's own code on the
chip (`sid_params::preview::TunePlayer`), so the user hears which tune and subsong the
patches are from. It is not the patches playing. A tune written for two or three chips
plays with all of them, each of the model chosen (2026-12-21, user); see
[architecture-editor.md](architecture-editor.md).

- The editor renders it, never the audio thread: `TunePlayer` allocates. `Ui::tick`
  keeps a quarter of a second ahead in a ring in the `Monitor` (one writer, one reader,
  atomics), and the audio side adds what it finds to its output (`Monitor::preview_mix`
  in the processor and the standalone). A late tick is a gap in the sound.
- On the page the panel and the synth are two wasm instances, so the page carries the
  samples: each frame `player.js` takes as many as the audio clock has moved on
  (`ui_preview`) and posts them to the worklet, which mixes them.
- It plays only while the window is open and the user pressed PLAY: closing the window,
  a new drop and removing the tune stop it. This is the one sound that does not come
  from events and parameters; with the editor closed or compiled out the rule "identical
  events give identical audio" holds as before. It is in a bounce if it plays during one.
- A step of the subsong stepper restarts a playing tune on that subsong at once. The
  instruments are read a third of a second after the last press (`SONG_WAIT_TICKS`), so
  quick presses go through the subsongs without each being read (user, 2026-12-14).
- The chip and the level are the panel's (user, 2026-12-16; before, the chip was the one
  the file's header names and the level 0.7). A drop sets the
  panel's chip to the one the header names, if it names one (user, 2026-12-16); a step to
  another subsong does not, and PLAY never does. If the user has changed it since, the
  footer says so when PLAY starts.
- A chip change while a tune plays is heard after what is rendered ahead, a quarter of a
  second. `TunePlayer` plays the last second of register writes silently on the new chip,
  so its envelopes are where the tune has them, and fades over in 8 ms. That costs about
  a tenth of a second, once. The level is applied as the audio side takes the samples.
- A tune without instruments, one that only plays samples, is taken too: PLAY and the
  stepper work, the list keeps only the factory patches. A patch bank without any is not.

## Known gaps

- Program format 5 (2026-12-22, not in a published build yet, so not fixed yet): the
  304 bytes of format 4, then 200 more for up to 16 envelope steps (ticks since the
  note-on, the envelope registers from then), up to 64 cutoff values, one a tick, with a
  loop, and a third kind of pitch table step, register steps from the note. The layout is
  in `sid_params::program`. It exists because `undead-sid` extracts these now
  (`Song::programs`, version 1 patches beside `Song::patches`) and `sid-instrument`'s
  `Program` plays them: a drum whose envelope is written again a few calls into the
  note, a bass whose cutoff falls with every note, a vibrato that is the same number of
  register steps at every pitch.
  - Written only for a program that has one of the three, as format 4 is: any other
    program is saved in the 304 bytes it always had. `program::written` gives the count.
    A build before format 5 plays a format 5 sound without its program.
  - No chords (user, 2026-12-23): an instrument that arpeggiates several chords
    (`undead-sid`'s pitch kind `chords`) gives a program with the first alone, and
    `program_of` says the others are lost. The format held 13 more for an hour (1864
    bytes) and a note's velocity named the chord; both were taken out before a build had
    them. Velocity is what a DAW user changes without thinking, and with nothing to name
    a chord the tables were a layout fixed for no use. Never read velocity as the chord.
    If a carrier is chosen later, chords are a new format number, written only for a
    program that has them. `Chips::note_on_chord` and `sid_instrument`'s
    `Program::chords` stay as the way in; nothing fills them.
  - `program::BYTES` is 504, the size of the editor's `ProgramBytes`, the slot and the
    page's program message. The `PROG` section is 304 or 504 bytes long, and `state.rs`
    reads 2048 bytes of sections. Byte 307 is zero and not read.
  - `tune::program_of(patch, more, frame_cycles)` is `to_program` plus the version 1
    patch's parts. `Instruments::programs` holds those patches, from a tune or a version
    1 bank, and the export passes `Song::programs`. The knobs are still made from the
    version 0 patch alone.
  - Not played, and listed in the export's `not_in_the_program`: an instrument that only
    routes its voice to the filter (`Filter::Routed`: the tune moved the filter with the
    song, which is in `Song::filter` and not in the MIDI file yet), the modulator, where
    a pulse swing starts, tables longer than the program's, and every chord but the first of an
    instrument with several (the export does not make such an instrument).
  - Checked on both demo tunes (60 s): 3 of Kite Circuit's 9 instruments and 4 of Clean
    Room's 9 take format 5, all round trip, and a version 0 bank gives the programs it
    gave before. Not checked by ear yet.
  - The lab's keyboard and instrument editor play the same program: `sid-lab`'s
    `keys.rs` makes it with `program_of` from the version 1 patch.
- A bank in version 1 of the format (2026-12-22; `undead-sid`'s `docs/sidpatch.md`, JSON,
  read by `sid_player::bank::Bank::parse`) is loaded: `bank_v1` in `sid_params::tune`.
  Its knobs come from the nearest version 0 patch (`as_version0`), its program from the
  patch itself (`program_of`), so it plays as the tune it was exported from does. An
  NTSC bank's register values are scaled to the PAL clock (`scale_registers`), as
  `on_pal` does for a song. A patch that names another rate or clock than its bank is
  played at the bank's. The export's `song.sidpatch` and the lab's Save bank write version 1 since the same day
  (`tune::bank_of`, `Bank::to_json`; `bank` in `docs/lab-edit.js`), and nothing here
  writes version 0 any more (user, 2026-12-22: the project is too young to stage the
  change around version 0). A version 0 bank is still read. v2026.12.5 and older builds
  do not read a version 1 bank: an export made by this build needs this build's plugin.
  `mapping.json` has each track's patch as the bank has it, an object, where it had the
  patch line.
- A tune written for two or three chips gives the instruments of all its chips as
  patches (the extractor follows every chip and keeps one bank, `undead-sid` 2026-12-21).
  The plugin itself plays one instrument on one chip, as for any tune. The header's chip
  and chip count come from `sid_player::psid::Psid` (`model`, `sids`); every plugin of
  an export is set to the first chip's model, whatever the header names for the others.
- The host's undo of a patch change restores the parameters, not the program.
- A dropped file opens at the subsong its header names as the start (`sid_editor::START_SONG`,
  user, 2026-12-28): a game's file is often many subsongs, most of them one sound effect
  each, and at the first the panel played one sound and stopped (a file of 23 whose music
  is the 16th). A header that names none or one past the end gives the first
  (`tune::start_song`). The standalone's `--sid` and `--export` do the same without
  `--subsong`; the lab always did.
- A stepped-to subsong is not remembered: a reloaded page and a reloaded project start
  where the file was first opened.
- The subsong stepper and the panel's EXPORT button are there only for a `.sid` file
  dropped in this session (the button only if it came from a disk): the file is not saved, so a reloaded project has no button until the tune is
  dropped again.
- A program's first step lasts between one and two ticks, since the instrument's tick is
  not restarted at the note-on. Since `undead-sid` `0e6f2e9` (2026-12-15) all parts of a
  program share that count. Before, the waveform ran one tick behind the pitch and a
  drum's noise and tone swapped pitches. Saved projects with a program sound different
  for it, mostly on drums.
- With one instance per instrument nothing ends a note when the tune gave its voice to
  another instrument, and ring modulation and sync have no partner voice. `Program::cut`
  covers the note ends the tune wrote an envelope cut for. Where the tune wrote none and
  another instrument simply took the voice (the snare of `clean_room.sid`, ended by the
  bass two frames after its gate), the note rings out its full release in a host.
- A patch holds one filter cutoff. A tune that moves the cutoff through each hit (the
  same snare: a step lower every frame) is played with the cutoff still.
- The patch list is not saved: after a reload the sound is there with its name and the
  tune's title, the list is not.
- Only the page can take a tune's patches out again (Remove tune, `Ui::forget_tune`: back
  to the factory list, the first factory patch if a tune patch was loaded, no program).
  The plugin and the standalone have no control for it; another drop replaces the list.
- With TIGHT off, a note on a voice that still sounds mostly starts about 33 ms late: the
  chip's envelope counter has to wrap. With it on, 12 ms at most ([architecture-plugin.md](architecture-plugin.md),
  "Tight timing"). A tune that calls its player several times a frame can then lose a
  program's first steps to the wait.
- No lights on the keys for which voice plays.
- Notes a tune tied are legato only with the LEGATO switch on, which covers ties within
  one instance only
  ([plan-song-export.md](plan-song-export.md), "Tied notes").
- As knobs, a pitch table that is neither an arpeggio nor a vibrato is a steady note;
  `to_knobs` says so in its `lost` list.
- A project loaded while the editor is open leaves the PROGRAM switch's remembered
  position (`Ui::program_wanted`) as it was.
- Loading a format 1 section is covered by a unit test, not yet by opening an older
  project in a host.
- A real drag of a tune works in a host on Linux and on macOS and onto the web page (user,
  2026-12-14). Untested: a drop in a host on Windows, and a real drag onto the standalone
  window.

## Checking it

`undead-sid --sid FILE --patch N --hold 48,55 --wav OUT.wav` renders a held fifth three
ways (the extractor's own synth as reference, the instrument with the program, the knobs
alone) and prints `specmetric`'s band distance of the last two from the first. Both go
through the C64 output stage, each is taken from its own first sound, and the comparison
stops where the reference has died away. `UNDEAD_SID_HOLD_FRAMES` sets the note length.
The reference steps once a frame, so the comparison does not hold for a tune that calls
its player more often; the tool prints a line when it meets one.

Measured 2026-12-13 on the 18 instruments of the two original tunes, 6581: programs 1.7 to
5.9 dB from the reference, where two exact renders are about 3 dB apart; knobs alone 1.8
to 6.9 dB for notes of 8 frames and up to 26.5 dB for notes of 50. One instrument (three
frames of noise) is too short for the measure. The figures are from before the extractor
wrote pitch tables and have not been measured again.

The unit tests cover the program bytes in all four formats, the slot, the state section, the
call rate and which knobs a table sets. The panel and the
page's audio path were checked by driving `docs/undead_sid.wasm` under Deno.

## History

Moved from the plan when the parts were built.

**Tune-extracted patches (user, 2026-12-13): built, in use on Linux.** Drop a `.sid` file on the panel and its instruments become patches, each as knob values and as a register program, with a switch between the two. How it works, what is saved and the rules are in [architecture-tune-patches.md](architecture-tune-patches.md). Works in REAPER 7.86 on Linux x64 (user, 2026-12-13): the drop, the programs, save and reopen, the switch.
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

**New in v2026.12.1 (2026-12-14): a subsong stepper, a PLAY button and a label in the saved state.** The stepper reads another subsong of a dropped file; PLAY plays the tune itself so the user hears which one it is; the label (`NAME` section) lets a reloaded project say whose sound it holds. They work in REAPER on Linux (user). Detail in [plan-song-export.md](plan-song-export.md), "Export from the panel", and [architecture-tune-patches.md](architecture-tune-patches.md).
