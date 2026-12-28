# Plan: song export in the plugin repository

The plugin side of [undead-sid's song export plan](../../undead-sid/agent_docs/plan-song-export.md):
a tune as an editable MIDI file plus its instruments, packaged so it can be opened in a DAW
and played with UndeadSID. Status (2026-12-14): steps 1 to 4 built, the rest planned.

Read against `undead-sid` at `f565fc3` (committed and pushed 2026-12-14 12:33): its steps 1 and 2 are built, so nothing here waits on it any more. Since that evening the code needs its later work too (`Program::gate_ticks` and `cut`, in `62d3634`).

`undead-sid` owns the song representation, the note inference and the MIDI layout. This
file owns what that plan assigns here: the package, the export action, loading a bank,
program change, channel routing and the host side of multitimbral playback. Never restate
the MIDI layout or the `Song` fields here; link to them.

## Rules that shape the work

- Never read the source of, or run, another SID-to-MIDI or instrument-extraction tool. The
  clean-room rule of `undead-sid` applies here too, and prior art is consulted as public
  documentation and file formats only.
- Never commit or bundle an export, or a fixture cut from one, made from a third-party
  tune: MIDI, bank, mapping, reference audio, presets. Tests and examples use the two
  original tunes in `undead-sid/docs/tunes`.
- Never add an external crate for the package without the user. The plan below needs none
  (see "The package").
- Never describe an export as lossless, in the interface or the docs.
- Always put the tune notice of [architecture-tune-patches.md](architecture-tune-patches.md)
  in the package itself and at the export action: the package is data derived from the
  tune, and it is made to be passed around.
- Never write a file from the audio thread, and never from the plugin's processor at all.
- Never change a parameter ID, the plugin ID or the meaning of state version 1 or of a
  program format for this. New saved data is a new tagged section (`state.rs`); a new
  program layout is a new format number (format 2 since 2026-12-14, for pitch tables;
  format 3 since that evening, for gate ticks and the cut; format 4 since 2026-12-16, for
  waveform loops, pulse wraps and growing vibratos).

## Where this repository stands (checked against the source, 2026-12-14)

| Fact                                                                                                                       | Where                                                      |
|----------------------------------------------------------------------------------------------------------------------------|------------------------------------------------------------|
| One instance plays one patch on one chip. Notes of every MIDI channel play it.                                             | `processor.rs`, `Engine::apply_event`                      |
| There is no program change and no program list.                                                                            | `controller.rs`; open item in [plan.md](plan.md)           |
| A dropped `.sid` gives at most nine instruments from the first 60 s of its start song.                                     | `sid_params::tune`                                         |
| Each instrument is knob values plus a `Program` (304 bytes stored), which holds 8 waveform steps and 64 pitch steps.       | `sid_params::tune::to_program`                             |
| The project saves the patch in use (parameters and the `PROG` section), not the patch list.                                | `state.rs`, `sid_editor::Kept`                             |
| The editor takes dropped files in the plugin, the standalone and the web page.                                             | `Ui::drop_files`, `Ui::drop_tune`                          |
| Files are written only by the standalone (`--wav`, `--export`) and by the page's download. The plugin writes none.         | `crates/sid-standalone`, `docs/player.js`                  |
| No file dialog exists, and none can be added without a dependency or platform code.                                        | inferred from the dependency record                        |
| A dropped `.sidpatch` bank gives up to 64 patches, read with `sid_player::patch::Patch::parse_line` (step 1).              | `sid_params::tune::bank`                                   |

## What `undead-sid` provides (read 2026-12-14, in its `f565fc3`)

| Piece                                                                                                                                                                             | Where                                                   |
|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|---------------------------------------------------------|
| `Song { clock_hz, frame_cycles, duration_cycles, patches, notes }`; a note has start and end cycle, voice, `root: Option<u8>`, `tuning_cents`, `patch: Option<usize>`, `tied`     | `sid_player::song`                                      |
| `Extractor::finish_song` after the same `new` and `step` the plugin already drives in slices; `extract_song` in one call                                                          | `sid_player::extract`                                   |
| A song holds every instrument found, whatever `max_patches` was; `finish` returns the first of the same list                                                                      | `finish_song`                                           |
| `to_midi(&song, Layout::ByPatch or ByVoice) -> MidiFile { bytes, tracks, left_out }`: format 1, a tick a millisecond, channel is the patch index modulo 16                        | `sid_player::midi`                                      |
| Notes with no patch go to one extra track named `unclassified`; notes with no pitch are left out and counted                                                                      | `sid_player::midi`                                      |
| The MIDI file carries no tuning offset, pitch bend, controller or program change; a tied note overlaps the one before it by 10 ticks                                              | `sid_player::midi`                                      |
| Every pitch movement of an instrument is a table: `tab:` in a bank line, `PitchProg::Table` in a `Patch`                                                                          | `sid_player::patch`                                     |
| The bank text is assembled in the `export_song` example, not in the library: a `#` header line, then `Patch::to_line` and a `# N notes` comment per patch                         | `examples/export_song.rs`                               |
| No title, author or subsong in `Song`: the package takes them from the file header                                                                                                |                                                         |

Measured here 2026-12-14 at 11:30 with `--export`, 60 s each: `kite_circuit.sid` gives 675
notes and 51 instruments (52 from 12:10, after another change there), `clean_room.sid` 863 notes and 12. `undead-sid`'s extractor
changed several times that day (before its commit `f565fc3`), so the figures in the dated check
notes below (601 notes, 35 instruments) are of the build of their moment; the
byte-for-byte checks compared builds of the same moment.

Consequences for this plan:

- The instrument count varies widely: 51 for `kite_circuit.sid`, which the user calls a
  valid but extreme case (2026-12-14), and 12 for `clean_room.sid`. One instance per
  track is workable at a dozen and tedious at 51, where many patches differ only in a
  sweep start or an envelope nibble. Design for the ordinary case, and keep the extreme
  one working and honest about its size. Only these two tunes may be measured here, so
  what is ordinary is the user's knowledge, not a measurement.
- The export does not use the plugin's nine-patch limit, so "patch N" in the panel after
  dropping the tune and "line N" of an exported bank agree only for the first nine.
- The plugin has no per-note tuning, so `tuning_cents` is lost in playback. It goes into
  `mapping.json` as a per-track summary so a detuned tune is at least reported.
- The bank writer is written here too (the example's is not callable): the same patch
  lines, a header comment that names the title in place of a path.

Review of 2026-12-14, fixed: a bank line this build cannot read no longer refuses the
whole bank; it keeps its place as a plain patch named with a `?`, so track N still plays
line N (the bank format grew the `tab:` pitch spec the same day, which an older build
cannot read). Archive names that Windows refuses are refused. A failed write of the
archive leaves no partial file.

### Tunes that call their player several times a frame (2026-12-14)

`Song::frame_cycles` says how long one step of a patch's programs lasts; a bank from such
a tune carries a comment line saying so (`tune::bank_rate_comment`, the same words as
`undead-sid`'s `export_song`). `tune::Instruments` carries patches and rate together.

- Program mode: `to_program` keeps the tune's steps and sets `Program::speed` from the
  rate (`tune::program_speed`, `PAL_FRAME_CYCLES * 256 / frame_cycles`), so the instrument
  ticks as often as the tune's player did. Nothing is skipped, and a tune on a timer of
  its own is covered.
- Knob mode: the knobs' modulation steps once a frame whatever the tune did, so
  `tune::at_frame_rate` re-times the patch before `to_knobs`. Rates per step are
  multiplied; waveform steps and pitch tables are sampled at each frame's start. A
  whole number of calls a frame (2 to 16) is exact about where a loop returns. Any
  other rate more than two percent off the frame (a tune on a timer of its own, which
  the extractor reads once a call since 2026-12-14) is sampled the same way, with a
  loop given the nearest whole number of frames: good enough for the knobs.
- The export writes the bank as the tune had it, with the comment, and records
  `frame_cycles` and `player_calls_per_frame` in `mapping.json`.
- Checked through the wasm with hand-written banks: at two calls a frame the program has
  speed 512 and its pitch track matches the same table written at frame rate; the knob
  values equal those of the frame-rate patch. Not checked on a real tune: neither
  original tune is one.
- Open, for `undead-sid`: the rate travels in a comment, which a tool that rewrites the
  bank can drop without knowing. A directive line needs `Patch::parse_line` changed.

### Pitch tables (2026-12-14)

The extractor writes every pitch movement as a table (`tab:`). `sid_instrument::Program`
got `PitchProgram::Table` (64 steps) and `speed` the same day, and this repository program
format 2 to store them (`sid_params::program`, 304 bytes; format 1 still loads).

The page got a demo that evening (user: the editor stays first on the page, no major text
change, the four forms played on `clean_room.sid`): `docs/demo/` holds the tune, its first
minute as the chip plays it, the same minute as the export's notes played by the plugin's
instruments, and the export. `scripts/build-demo.sh` makes all four. The third is new
code: `Extras::replay` (bit 16, `--replay`, `replay.wav`) plays every track of the MIDI
file through a `Player` set as its track's plugin is in the projects and sums them, as a
DAW's master would. It runs in `Export::finish` in one go and is slow, 20 s for the
twelve tracks of that minute, so the panel and the page's export do not offer it. The
two recordings are not level-matched: peak 1.00 and RMS 0.26 for the tune, 0.92 and 0.23
for the replay. Nobody has listened to them yet.

On the page the four are a chart, not a list (user, the same evening): a box each for the
tune, the tune audio, the export and the export played by the plugin, and three arrows
that say what leads from one to the next (`.flow` in `docs/style.css`; one column on a
narrow screen). The user's wording rules for it: never "UndeadSID plays it", which could
mean the chip model or the plugin; never "a Commodore 64 plays it" or "a DAW plays it",
since neither recording comes from one. The section follows the editor, whose heading is
now "Try it". The bar under the panel has an "Import Clean Room" button beside Import SID,
and the chart's tune box a "Put it on the panel" button; both fetch `demo/clean_room.sid`
and hand it to the panel as a drop. Checked as a headless Chrome picture at 1100 and 500
pixels wide; no button or player has been pressed in a browser.

Later that evening the extractor in `undead-sid` began keeping the last step a short
note's pitch falls to after its gate, where it is the instrument's own (reported on the
snare of `clean_room.sid`). No interface changed; drum pitch tables are one step longer
and a few tunes' instrument counts moved, so archives exported before it hold the old
tables. Nothing here pins a count or a table of a real tune; the 57 tests pass against it
(run by the `undead-sid` session). It is `undead-sid` commit `66057a5`; the plugin builds against `62d3634` too, with the older tables.

That evening `Program` got `gate_ticks` (the program clears the gate itself after so many
ticks, for a drum gated for one frame inside a longer note) and `cut` (the envelope
registers written some ticks after the note-off, which ends a sound the tune ended). Asked
for by the `undead-sid` session, which filled both in `tune::to_program`. Format 3 stores
them in bytes of format 2 that were zero (19, 37, 46..48), so the length is unchanged and
every holder of program bytes (state section, slot, page message, REAPER and Live exports)
works as it is. A build that knows only format 2 plays a format 3 patch without its
program, as the format rule says. A cut waits 254 ticks at most. Unit tests cover the
round trip and that format 2 still reads. Exports made with it from the panel in REAPER
play right (user, 2026-12-14: "works fine"). Archives exported earlier that day hold
format 2 programs and sound as before: export again to get the gate and the cut.

- Program mode plays tables in full. No instrument of the two original tunes loses
  anything in its program (`mapping.json`, `not_in_the_program` empty for all 51 and 12).
- Knob mode keeps what a knob can do: an arpeggio table sets ARP and its speed (a chord
  that is not one of the six becomes major, as before), a table that swings around the
  note sets the vibrato knobs, and anything else (a drum's fall, a slide, a fixed-pitch
  click) leaves the note at pitch and says so in `not_in_the_knobs`: 18 of 51
  instruments of `kite_circuit.sid`, 5 of 12 of `clean_room.sid`.

### Tied notes (2026-12-14)

`SongNote::tied` marks a note the tune played without a new gate; in the MIDI file it
overlaps the note before it by 10 ticks. A tied note can have a patch of its own (that
patch's pitch program starts there; envelope, waveform and pulse run on), and is then on
another track.

- `sid-instrument` has `Instrument::note_on_tied(note, from)` since 2026-12-14: the voice
  holding `from` moves to `note` with no new gate. The caller names the note.
- Here that is the Legato parameter (ID 22, a toggle, off by default; decided in this
  session, 2026-12-14): with it on, a note played while exactly one other note is held
  is tied to that note (`sid_params::player::note_on`, used by the processor, the
  standalone and the page alike). Always on was ruled out: two keys pressed a moment
  apart would stop being a chord.
- A patch does not set it (`NOT_IN_A_PATCH`): it says how notes are played, as the bend
  range does.
- The export says per track whether Legato is safe (`mapping.json`: `tied_notes`,
  `legato`): the track has tied notes and no two of its notes sound together otherwise.
  The REAPER project turns it on for exactly those tracks. `kite_circuit.sid`: 2 of 52
  tracks, holding all 74 tied notes; `clean_room.sid`: none.
- On the panel it is the LEGATO switch at the right end of the footer, under the keys
  (user asked for it, 2026-12-14; the place was chosen here: it says how the keys are
  played, and the modulation row was full). The clock label moved left of it and a
  footer message is cut at 31 characters instead of 34 (28 since the WIDE bar joined it
  that afternoon, when the clock label moved on to the header); a tune's title is in full in the
  filter row. Checked by rendering the panel through the wasm, on and off.
- Open: a tie across two tracks still gets a new attack; no rule inside one instance
  can cover it. A track with ties and chords gets no legato.
- One unit test (`legato_ties_a_note_to_the_one_note_held`), passed in the workspace run
  of 2026-12-14 12:24 (43 passed). Not tried in a host.

## What the user does with an export

The first target is remixing, because it works with the plugin as it is: one instance per
MIDI track.

1. Export a tune: a package with `song.mid`, the bank and a description.
2. Import `song.mid` in the DAW. It has one track per patch, in bank order.
3. Put one UndeadSID on each track, drop the bank on it and choose the patch with the
   track's number. Save the project: each instance stores its own patch.

Three instances are three chips: the tune's shared filter and its ring modulation and
sync between voices are not reproduced. Faithful playback on one chip is step 6 and is
not decided (see "Open questions").

## The package

One ZIP archive, written without compression so that it needs no library: a stored ZIP is
local headers, the bytes, a central directory and a CRC-32, all small enough to write by
hand (as `undead-sid` writes the MIDI file by hand). The files in it are small.

| File                        | Content                                                                                                          | Made by                                        |
|-----------------------------|------------------------------------------------------------------------------------------------------------------|------------------------------------------------|
| `song.mid`                  | the notes, layout as the `undead-sid` plan defines, and whose tune it is from as the copyright event             | `sid-player`, the copyright event here         |
| `song.sidpatch`             | the bank: one patch per line, line N for track N, and a comment with the call rate if it is not once a frame     | this repository, lines by `Patch::to_line`     |
| `mapping.json`              | what is in the package and how the parts belong together (below)                                                 | this repository                                |
| `README.txt`                | how to use it, what is lost, and the tune notice                                                                 | this repository                                |
| `song.rpp`                  | optional: a REAPER project, a track per instrument with its notes and the plugin                                 | this repository                                |
| `samples.wav`               | optional: the tune's sampled sound alone, if it plays any through the volume register                            | this repository                                |
| `reference.wav`             | optional: the tune itself, rendered by `sid-player`, for comparison by ear; all chips of a tune for more than one | this repository                                |

`mapping.json` is written, never parsed here, so it needs no JSON library either. As built
(`"format": 1`, written by `export.rs`; numbers a user sees count from 1):

- `format`, `made_by` (the plugin's version) and the notice;
- `source`: title, author and release text from the file header, kind, subsongs, subsong,
  the file's size and the chip (no hash: none is implemented here);
- `clock_hz`, `frame_cycles`, `player_calls_per_frame`, `seconds`;
- `midi` and `bank`: file name, layout, ticks a second, velocity, patch count; `project`
  if there is one;
- `notes`, `notes_left_out` (no pitch MIDI can name), `notes_without_patch`;
- per track: track, channel, name, bank patch, note count, the voices its notes used,
  lowest and highest key, `tuning_cents`, the patch line, and what the plugin drops as a
  program and as knobs (`not_in_the_program`, `not_in_the_knobs`: the `lost` lists of
  `to_program` and `to_knobs`).

Not written: a version of the song representation, and passages the export cannot
represent. `Song` has neither to give (inferred from its fields).

Reference audio makes the package megabytes instead of kilobytes and is the part most
plainly a copy of the tune's sound. Off unless asked for.

**Tunes for two or three chips (2026-12-21, user).** The song has every chip's notes
(`SongNote::chip`) and one bank. `midi::to_midi` gives such a song a track for each chip
and instrument that chip plays, named `sid 2: lead-3`, so track N is not instrument N:
`export.rs` takes each track's instrument and chip from `MidiFile::patches` and
`MidiFile::chips` (`track_sound`, the loop in `package`, `legato_track`), never from
the track's index or name. Each track still has a plugin of its own. `mapping.json` has
`"chip"` per track and `"chips"` in `source`; the README's steps name instruments by
the track's name. Not done: the other chips' sampled sound in `samples.wav` (it is the
first chip's), and a chip model per chip. Checked: A Walk in the Countryside (3 chips,
60 s) gives 795 notes on 28 tracks where the first chip alone had 193, with a REAPER
project, a Live set and `replay.wav`; an export of `clean_room.sid` is byte for byte as
before except for the two new fields in `mapping.json`. Opened in REAPER on Linux and played by the user, 2026-12-21: works (REAPER's version not noted). The Live set of the same tune, made by the `2026.12.5` draft's page, opened and played in Ableton Live on macOS with the draft's macOS archive, the same day: works (Live's version not noted).

## Steps

Steps 3 to 5 use `Song` and the MIDI writer of `undead-sid`, which are in its commit
`f565fc3` (2026-12-14).

- [x] 1. Load a bank. A `.sidpatch` file dropped on the panel gives its patches to the
  selector, as a dropped tune does: knob values and a program each, the same switch, the
  same notice. `EditorParams::load_tune` chooses by content, not by file name.
  - Built 2026-12-14: `sid_params::tune::bank` and `BankReading` in `editing.rs`. At most
    64 patches are taken, a patch with an empty waveform program is skipped, names are
    cut to 14 characters, and the file's name stands where a tune's title would.
  - Checked through the page's wasm: a bank written from `kite_circuit.sid` gives the
    same knob values as dropping the tune for all nine patches and the same program for
    six; the other three differ in one byte (a vibrato depth of 41 against 40 in 1/256
    semitone, a drum fall of 205 against 209), because the bank's text rounds what the
    extractor holds as floats. Hostile banks (huge numbers, `nan`, a 500-character name,
    a 200-note arpeggio, 200 lines, binary, comments only) load or are refused without a
    trap, and what loads plays. Not tried: a real drop in a host.
  - Later the same day: an unreadable line keeps its place (review, above), the rate
    comment is read, and a dropped tune or bank arrives as knobs. Rechecked after pitch
    tables and program format 2 (11:30): the exported bank of `kite_circuit.sid` loads
    all 51 patches and the hostile banks still load or are refused without a trap. The
    comparison of knob values and program bytes with the dropped tune was not repeated.
- [x] 2. Stored ZIP writer in `sid-params`: bytes out, no I/O, no dependency.
  - Built 2026-12-14: `sid_params::zip::stored` and `crc32`. Entries are dated 1980-01-01
    so the same files give the same bytes. Names must be plain ASCII relative paths
    without `.` or `..` parts or backslashes; anything else, a duplicate, more than
    65,535 files or 4 GiB is an error.
  - Checked 2026-12-14 on Linux with the archive from `cargo run -p sid-params --example
    zip_check`: `unzip -t`, Python's `zipfile`, `7z t` and `bsdtar` all read it without
    complaint, an empty file and a 70 kB one included. Not tried: Windows Explorer and
    macOS Archive Utility, which are what users will open it with.
  - Four unit tests (checksum, round trip through a reader, empty archive, refused
    names) pass with the workspace's (2026-12-14).
- [x] 3. Export from the standalone: `undead-sid --export OUT.zip --sid FILE [--subsong N]
  [--seconds S] [--reference] [--replay]`. Headless, so it is the form tests and the user's scripts
  use. `--subsong` counts from 1, as the lab and the panel do (from 0 until 2026-12-20).
  - Built 2026-12-14: `sid_params::export` (`Export::{new, step, finish}`, `export`,
    `Package`) makes the files and the archive as bytes, in slices, so step 4 calls the
    same code. The standalone only reads the tune and writes the archive, and never
    overwrites a file.
  - Decided here: 60 s unless `--seconds` says otherwise (1 to 1800); archive order
    README.txt, song.mid, song.sidpatch, mapping.json, reference.wav; `mapping.json` has
    `"format": 1`, counts tracks, channels, subsongs and bank patches from 1 and voices
    from 1; the reference is 44.1 kHz mono 16-bit on the chip the file's header names,
    scaled down as a whole if it would clip; header text is ASCII, anything else `?`.
  - Checked 2026-12-14 with `kite_circuit.sid`, 60 s with reference: 2.9 s to make,
    5.3 MB (9 kB without the reference); `unzip -t` passes; `mapping.json` parses and its
    35 tracks' note counts add up to the 601 notes; `song.mid` is byte for byte what
    `undead-sid`'s `export_song` writes, and the bank's patch lines are the same;
    `reference.wav` is 60.0 s. A second run onto the same path, a bad length, a subsong
    the file lacks and a missing `--sid` are refused and write nothing.
  - Rerun 2026-12-14 at 11:30, after the extractor's changes and program format 2: 675
    notes and 51 instruments for `kite_circuit.sid`, 863 and 12 for `clean_room.sid`,
    60.0 s each; `mapping.json` parses and no track loses anything as a program. The
    byte comparison with `export_song` was not repeated.
  - Not tried: importing `song.mid` by hand in REAPER (the user's check, with step 5;
    the REAPER project of step 4b, which names the same file, opens there). Three
    unit tests (JSON escaping, WAV scaling, refused input) pass with the workspace's
    (35 passed, 2026-12-14 11:33).
- [x] 4. Export from the web page: a button that appears once a tune is dropped, wasm
  exports that return the package bytes, a download. The file never leaves the browser.
  - Built 2026-12-14: `export_file`, `export_begin`, `export_step`, `export_finish`,
    `export_data`, `export_clear` and `export_message` in `sid-web`, over the same
    `sid_params::export` as the standalone; the button, a "with the tune's sound" box, a
    status line and the notice in `docs/index.html` and `docs/player.js`. The page keeps
    the dropped tune's bytes and exports subsong 1, 60 s. A dropped bank or other file
    takes the button away. The download is named after the dropped file.
  - Checked 2026-12-14 under Deno: the archive is byte for byte the standalone's, with
    and without the reference; 101 slices of at most 21 ms without it, 401 with it
    (4.6 s in all); a non-tune, a missing subsong, a truncated tune and an empty file
    are refused with a reason. In headless Chrome, with a synthetic drop and the
    download intercepted: the button appears, shows progress, is disabled meanwhile and
    hands over a 25,536-byte ZIP (5.3 MB with the sound).
  - A real drag onto the page and the export with its download work (user, 2026-12-14;
    which browser was not said). Not tried: Firefox and Safari by name. The wasm grew from
    348 kB to 448 kB.
  - Later still: the status has a line of its own in the bar (it was cut short beside
    three boxes), and a Remove tune button takes the tune off the panel (`Ui::forget_tune`,
    `ui_forget`) and out of the tab's storage. Checked in headless Chrome: after the
    button the export controls are hidden and the storage is empty, and stay so after a
    reload. The status line is there from the start, so an export does not move the
    page; the bar shows only while a tune is held; Fullscreen is an icon in the block's
    top right corner (user asked for all three).
  - Import SID (user, 2026-12-14: a phone cannot drag a file in): a button in the bar
    opens the system's file chooser and hands the file over as a drop does. The bar is
    therefore always there; export still appears only while a tune is held. The input
    has no type filter (inferred: a filter greys out `.sid` where the system does not
    know the extension). Checked in headless Chrome by setting the input's file: the
    tune is read, export appears, the tune is stored. Not tried on a phone.
  - The note under the bar is one sentence since 2026-12-14 (user: the long one was not
    needed): made in the browser, nothing uploaded, derived from the tune. The notice
    part stays (see the rules in [architecture-tune-patches.md](architecture-tune-patches.md)).
  - Later the same day: the export controls moved into a bar attached under the panel,
    in the panel's colors, with the notice in it; the page keeps a dropped tune in the
    tab's session storage and gives it to the panel again after a reload (a non-tune
    drop clears it; unreadable storage is ignored). Checked in headless Chrome through
    a reloaded iframe.
  - After program format 2 (11:30): the page takes the length of a program message from
    the wasm (`program_message_length`) instead of knowing it; the wasm is 521 kB.
    Checked under Deno (tables, speed, hostile banks); the headless Chrome checks were
    not repeated.
- [x] 4b. A REAPER project in the package, on request (user, 2026-12-14): `song.rpp` with
  one track per instrument, its notes in one MIDI item, and an UndeadSID that already
  holds the instrument: knob values, the program with PROGRAM on, the chip the tune asks
  for. It needs neither `song.mid` nor the bank. `--reaper` in the standalone, a box on
  the page (bit 1 of `export_begin`'s third argument).
  - Built 2026-12-14: `sid_params::reaper` (`project`, `plugin_state`, `base64`), called
    from `export.rs`. The notes are read back from the MIDI bytes the export has just
    written, so project and `song.mid` cannot disagree. Tempo 60 and 1000 ticks a
    quarter, as in the MIDI file: a tick is a millisecond.
  - How REAPER stores a VST3 state is not documented. The block is copied from a
    project the user saved with REAPER 7.86 on Linux x64 (2026-12-13): a 44-byte header
    (REAPER's number for the plugin, a magic, 0 inputs, 2 outputs with a channel mask
    each, the length of what follows, 1, `FF FF 00 00`), then the state's length, 1, the
    state, eight zero bytes, and a last line of six zero bytes; base64, the header on a
    line of its own and 96 bytes a line after it. The meaning of the fields is inferred.
  - `plugin_state` writes what `sid-vst3`'s `getState` writes without that crate; a test
    in `state.rs` holds the two together.
  - Checked 2026-12-14 with `clean_room.sid`: 12 tracks whose note-ons add up to the
    863 notes, every item 60.011 s, every bracket closed, each state 640 bytes with 40
    parameters, a format 2 program and chip 8580; a unit test reproduces the saved
    project's header line. `kite_circuit.sid`: 51 tracks, 143 kB archive.
  - Opened in REAPER by the user (2026-12-14, Linux): "open fine". Which tunes, and
    whether the tracks were also played and compared by ear, was not said.
  - Not tried: Windows, macOS, another REAPER version. The rest of the project file (a
    minimal set of lines, the `|` lines of the project notes, the `E` lines of a MIDI
    source) is written from memory of the format, not from a sample. Four unit tests here and one
    in `state.rs` pass (workspace run of 2026-12-14, 40 passed).
- [x] 4c. The tune's sampled sound as a file of its own, on request (handover from
  `undead-sid`, 2026-12-14): `samples.wav`, what the tune plays through the volume
  register and nothing else, from the tune's start so that it lines up with the notes.
  `--samples` in the standalone, a box on the page (bit 2 of `export_begin`'s third
  argument; `export::Extras` holds the three options). With a REAPER project too, the
  project gets a last track with one item that plays the file.
  - Built 2026-12-14 in `export.rs`: `sid_player::recon::original` and `recon::samples`
    find the writes, `sid_core::trace::render` and the C64 output path make the sound, on
    the chip the file's header names. No file if the tune plays none; `mapping.json`
    (`samples`) and `README.txt` say what the file is and what it is not: samples played
    through a voice's test bit or pulse width are not found.
  - It is done in `Export::finish`, in one go: the tune runs once more (1.3 s in the wasm
    for a minute with no samples) and the render comes on top. The page says "looking for
    samples" first. Not sliced: `trace::render` has no way to continue.
  - Checked 2026-12-14 with a 156-byte test tune written for it in the scratchpad (one
    held note, 32 volume writes a frame): 5.0 s of samples found, a 44.1 kHz file of
    220,831 samples that starts at the tune's start, the entry in `mapping.json`, the
    lines in `README.txt` and the track in `song.rpp`. The two original tunes play no
    samples and get no file. One unit test (volume writes become sound where they were
    written), passed in the workspace run of 2026-12-14 12:24.
  - Inferred: the wave source lines of the REAPER project (`<SOURCE WAVE`, `FILE`), like
    the MIDI item lines. Not known to have been opened in REAPER: the user's check of
    2026-12-14 did not say whether a project with a sample track was among them.
- [ ] 5. The DAW workflow, tested as a user would do it and written into `docs/INSTALL.md`
  or a page of its own: import, one instance per track, bank, patch, save, reopen. Record
  the host and version. This is the pass criterion for the remix goal.
  - So far (2026-12-14): the REAPER project of step 4b opens in REAPER on Linux (user).
    Not done: the by-hand route, save and reopen, the written steps, another host.
- [ ] 6. Program change, so the host picks the patch per track and step 3 of the workflow
  stops being manual. See "Open questions": this is the hard one.
- [ ] 7. Channel routing and multitimbral playback on one chip. Only after the user
  decides the goal and `undead-sid` has its step 6: `sid-instrument` has one patch and one
  program for all three voices today.

**Pass when** (remix goal) a tester exports one of the original tunes, follows the written
steps in a DAW without developer tools, hears the tune's notes played by its instruments,
edits a note, and finds everything again after reopening the project.

## Known limits, stated up front

- One instance per track is not one chip (above). The exported projects leave every
  instance at one chip: an instrument's track rarely holds more than three notes, and the
  chip count (2026-12-14, [architecture-plugin.md](architecture-plugin.md), "More voices") is the user's to raise.
- The plugin plays `Program`, not `PatchSynth`: at most eight waveform steps and 64 pitch
  steps, no test bit. The reconstruction check in
  `undead-sid` measures `PatchSynth`, so the plugin is further from the tune than that
  check reports. `mapping.json` lists what was dropped per patch.
- Notes on a voice that still sounds mostly start about 33 ms late, as the tune's own did.
  The projects and `--replay` have the plugin's TIGHT off for that reason: with it on,
  `clean_room.sid` ran 30 ms ahead of the tune ([architecture-plugin.md](architecture-plugin.md), "Tight timing").
- The plugin steps programs from its own sample count (50 times a second, times
  `Program::speed`), not from the tune's frames. A note starts on its sample, and its
  program then runs on a grid up to one step off the tune's.
- Notes the tune tied are played legato only with the Legato parameter on, and only
  within one track ("Tied notes", above).
- As knobs, a pitch table that is neither an arpeggio nor a vibrato is a steady note
  ("Pitch tables", above).
- No export from inside the plugin's editor in the first version: there is no file dialog
  (see "Open questions").
- PAL only, the file's start song unless asked (the first until 2026-12-28), one chip.

## Open questions

- Tunes with many instruments (`kite_circuit.sid`: 51). Not a blocker for the workflow,
  since that tune is an extreme case. Options if it matters later: the export merges
  patches the plugin's `Program` cannot tell apart (the rule would belong to
  `undead-sid`), or program change (step 6) lets fewer instances switch patches.

- The bank's call rate as a directive line instead of a comment: a change in
  `undead-sid` ("Tunes that call their player several times a frame", above).
- The goal: remix, faithful single-chip playback, or both (user). It is the same question
  as in the `undead-sid` plan and decides step 7.
- A stored ZIP by hand, as planned here, or a reviewed crate for compression (user). The
  recommendation is by hand: the content is a few kilobytes without reference audio.
- Export from the plugin's editor: wanted? It needs a way to name a file. Options: a fixed
  folder (which one, per platform), a dependency for a dialog (budget), or leaving export
  to the standalone and the page.
- Program change in VST3. A program list is declared through `IUnitInfo` with a parameter
  flagged as program change; the list here would change when a bank is loaded, which
  means telling the host to re-read it, and the bank would have to be saved in the
  project for the list to exist after a reload (a new state section holding tune-derived
  data for every patch, not only the one in use). Inferred from the VST3 documentation,
  not tried; how REAPER shows and stores it is unknown.
- Per-patch presets in the package (`.vstpreset`), so the user loads a preset per track
  instead of dropping a bank and choosing. The format is documented and small; whether
  hosts on all three platforms take one made this way is untested.
- More than 16 patches, and what `mapping.json` says then: follows the `undead-sid`
  decision.
- Whether the window stays 60 s for export. Extraction time grows with it (about 1.2 s
  per minute natively), and the nine-patch limit is the plugin's choice, not the
  extractor's.
- Whether the bank drop of step 1 should also take the package itself (the ZIP), reading
  the bank out of it. Reading a stored ZIP made here is easy; reading any ZIP is not.

## Ableton Live set (2026-12-14)

Asked by the user: the export as a Live set, as it exists for REAPER. `sid_params::ableton` writes one from the same inputs as `reaper::project` (the export's MIDI bytes, the length, a name and a plugin state per track, plus the plain parameter values). Since the same day it is in the export: extras bit 8, `song.als` in the archive, `--ableton` on the standalone, a "Live set" checkbox on the page, and `"live_set"` in `mapping.json`.

- Live's format is not documented by Ableton. Everything here is read from one set saved by Live 12.4.25b3 on macOS with UndeadSID on a MIDI track (user, 2026-12-14). A set is gzip around XML.
- What that set showed: the plugin's state is stored unchanged as hex under `ProcessorState` (`ControllerState` empty), the class ID as four signed 32-bit numbers under `Uid`, and 128 parameter entries per device, the unused ones empty. An entry's value (`Manual`) is the plain value, its range the parameter's minimum and maximum.
- The pieces in `crates/sid-params/src/ableton/` are cut from that set by script: head, one MIDI track, one clip, a parameter entry, an empty one, and the rest (two return tracks, main track, what follows). Taken out: the user's clips and takes, the plugin state, the two audio tracks, the second MIDI track and the groove in the groove pool (Ableton's own content). The parameter list is generated; regenerating the saved set's 128 entries from the two entry pieces gave the same text.
- Live numbers every automation and modulation target and every pointee, and a number must not occur twice (inferred from the saved set, where none does; `NextPointeeId` is above them all). The fixed pieces keep their numbers (up to 22191), tracks count on from 30000, 422 per track.
- Notes go into one arrangement clip per track, grouped by key, times in beats. A tempo outside 20 to 999 is brought into that range and the beats rescaled, so times in seconds stay.
- gzip with stored blocks, written in the module (`ableton::gzip`): no compressor, no new crate. Inferred that Live reads it: any inflate does.
- Checked here: the trial set (`cargo run --release -p sid-params --example ableton_trial -- OUT.als`, two tracks of hand-made notes, different chip model and level) unpacks with Python's gzip, parses as XML, has 1042 numbers and none twice, and its parameter names, IDs and ranges equal the saved set's. Its five unit tests pass (workspace run of 2026-12-14 18:31, 54 passed).
- Not known: whether a Live older than 12.4.25b3 opens it.
- Open: the pieces are 100 kB of XML saved by Ableton's program from the user's own set, committed as source. The user decides whether that is acceptable in an Apache-2.0 repository. A set saved by a beta may not open in an older Live (`MinorVersion="12.0_12402"`).
- Live 12.4.25b3 opened the trial set with the right notes, clip length and plugin settings (user, 2026-12-14), so Live takes the plugin's state from the stored bytes. A set from a real export (`kite_circuit.sid`, 52 tracks) parses and has no number twice; nobody has opened that one in Live. Sets exported from the panel in REAPER on Linux (several tunes, copied to the Mac) work in Live 12.4.25b3 (user, 2026-12-14: "works", no detail on which were opened). It is on the user's Mac as `~/Documents/undead-sid-export-test.als`.
- Size: 118 kB of XML per track. Since the evening of 2026-12-14 the set is packed by `sid_params::deflate` (one block, the fixed Huffman codes, matches through a hash of three bytes; no new crate): the 7.9 MB of XML of a `kite_circuit.sid` export become 599 kB, and Python's gzip, which checks the CRC, unpacks the same XML as before. Whether Live opens a set packed this way has not been reported. The build of 2026-12-14 20:56 with these works in REAPER on Linux (user: "works", with no detail on what was tried). The page's wasm grew from 585 kB to 747 kB with the pieces and the panel's export.
- No samples track: an audio track piece has to be cut from a set saved with a sample on an audio track. The README in the archive says to drag `samples.wav` in.


## Export from the panel (2026-12-14)

Asked by the user: the export from the plugin too, as on the page. An EXPORT button right of the PROGRAM switch, shown while the patch list holds a tune that was dropped as a `.sid` file from a disk.

- It writes `NAME-export.zip` into the folder `UndeadSID` in the user's documents (`NAME-export-2.zip` and so on if that exists: never over a file) and names it in the footer. First it wrote beside the tune's file; the user's first export from REAPER landed deep in a tune collection inside another repository and could not be found, so the user chose one fixed folder (2026-12-14). The documents folder is `XDG_DOCUMENTS_DIR` from `user-dirs.dirs` on Linux, else `Documents` in the home folder (`HOME`, on Windows `USERPROFILE`); with no home folder it falls back to beside the tune. No file dialog: that would be a new crate with a GTK or portal tree on Linux. Inferred, not seen: macOS asks the user once whether the host may use the Documents folder.
- Fixed choices: the REAPER project, the Live set and the samples, without the tune's own sound (`editing.rs`, `export_tune`). The subsong is the stepper's. The length is 1, 3 or 5 minutes (user, 2026-12-14), chosen with a small button at the right of the title's row that a press moves on (`EXPORT_MINUTES`); the page has a select for the same. A longer export finds its own instruments over its own length, so it can hold instruments the panel's list, read from the first minute, does not.
- The editor keeps the dropped file's path and bytes in `sid_editor::Kept` (`TuneFile`), so the button survives closing the window. It is not saved with the project: after a reload there is no button until the tune is dropped again. A patch bank or a tune given as bytes (the page) has no button; the page has its own.
- It runs on the frame timer in slices like reading (`Ui::export_more`, `sid_editor::ExportJob`). The search for samples was one call of a second in the last slice; since the evening of 2026-12-14 `Export::step` does it in slices too (the tune run once more, then the volume writes rendered, `SoundRender`), with the same bytes out. The last slice is now the packing and the write: 62 ms for a minute of `kite_circuit.sid`, 74 ms for five (1,005 slices, 8.8 s headless, a 1.0 MB archive). The footer says EXPORTING: WRITING before it.
- Subsongs (user, 2026-12-14): a stepper at the right end of the same row, shown while the tune's file has more than one subsong. An arrow reads the next or previous subsong in slices, as a drop does, and replaces the patch list; the number between the arrows is the subsong in the list. EXPORT exports that subsong as `NAME-N-export.zip`; the page's export asks the panel for it (`ui_song`) and names its download the same way. The editor keeps the file's bytes for this (`TuneFile`, with a path only for a drop from a disk), on the page too. Checked headless with a copy of `kite_circuit.sid` whose header is changed to claim three subsongs: `+` and `-` step and wrap, the export is named after subsong 3, a file with one subsong has no stepper. The build with the stepper, PLAY and the label works in REAPER on Linux (user, 2026-12-14: "works", with no detail on what was tried).
- Label (user, 2026-12-14: an exported project's plugin did not show that it held a tune's sound): each track's state carries a `NAME` section with the instrument's name and the tune's title, which the panel shows when the project is opened. Checked: all 67 plugin states of a `kite_circuit.sid` export hold it, and a rendered panel with a program and a label shows both. The build with the stepper, PLAY and the label works in REAPER on Linux (user, 2026-12-14: "works", with no detail on what was tried).
- PLAY (user, 2026-12-14: "just to provide feedback that we have the right thing"): a button in the place of the TUNE label plays the tune itself, and follows the stepper. How it reaches the audio side is in [architecture-tune-patches.md](architecture-tune-patches.md), "Playing the tune itself". Checked headless with `--example panel_play`: nothing before PLAY, two seconds of sound without a gap after it (rendered in 0.1 s), it goes on after a step, nothing after STOP. The page's carrying of samples has not been run in a browser. The build with the stepper, PLAY and the label works in REAPER on Linux (user, 2026-12-14: "works", with no detail on what was tried).
- Checked headless with `cargo run --release -p sid-params --features editor,tune --example panel_export -- TUNE.sid [+-...]`: reads the tune, presses the button, and the archive with six files is in the folder; a second run writes `-export-2.zip`; with a `user-dirs.dirs` naming `Dokument` it goes there. Run with `HOME` set to a scratch folder. In REAPER on Linux the button exported several tunes into the folder (user, 2026-12-14). Two tunes came out twice with identical bytes; whether from two presses is not known.

## Built, as the plan recorded it

**New in v2026.12.1 (2026-12-14): exports of 1, 3 or 5 minutes, a packed Live set, no stall at the end of an export.** In [plan-song-export.md](plan-song-export.md). The build of 2026-12-14 20:56 with these works in REAPER on Linux (user: "works", with no detail on what was tried).

**Export from the panel and as a Live set (2026-12-14).** An EXPORT button on the panel writes a dropped tune's archive to `UndeadSID` in the user's documents; the archive can hold an Ableton Live set beside the REAPER project. Both are in [plan-song-export.md](plan-song-export.md).
- Record of the first spike (2026-12-13): extraction and playback already existed in `sid-player`; `PatchSynth::frame` allocates and starts notes on a 20 ms grid, so the plugin plays programs through `sid-instrument` instead. The first distance figures (knobs 16 to 30 dB off for arpeggios, noise and swept basses) compared raw chip output against the instrument's output stage, without aligning the starts and over the silent tail; the figures in the architecture doc replace them. Extraction of a one-minute tune takes about 1.2 s native and 1.6 s in wasm. The page's wasm grew from 148 kB to about 300 kB. baseview sets `WM_NAME` and not `_NET_WM_NAME`, so the standalone window shows no title on GNOME Wayland (inferred from `xprop`).

**Song export (2026-12-14): steps 1 to 4 built.** A tune as a MIDI file plus its instruments, to open in a DAW and play with this plugin: a dropped `.sidpatch` bank loads, `undead-sid --export` and the page's export button write the archive, on request with a REAPER project that has every track set up and with the tune's sampled sound as a file. The REAPER projects open in REAPER (user, 2026-12-14); the written DAW workflow (step 5) is not done, and program change and multitimbral playback are open. Its own plan: [plan-song-export.md](plan-song-export.md). It makes one existing open item matter more: the program list.
