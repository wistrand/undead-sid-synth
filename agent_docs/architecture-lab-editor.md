# Architecture: the lab's instrument editor

Status: the editor of the patch is built (user, 2026-12-20: it edits the bank's patch, not the
panel's knobs, so that what it saves is a bank the plugin reads). Since 2026-12-22 the patch is
one of a version 1 bank, a JSON object on one line (`undead-sid`'s `docs/sidpatch.md`), where
it was the version 0 patch line: the keyboard, the editor, the replay of an edit and Save bank
all use it, and an edit kept from before is not used again. Editing tables, slides and swells
is not built, and stays a plan here. The rest of the lab is in
[architecture-lab.md](architecture-lab.md).

## What an instrument is

- Knob values: the panel's parameters (envelope, waveforms, pulse, filter, modulation), as
  `sid_params::tune::to_knobs` makes them for a dropped tune.
- A register program, format 4 or 5, 304 or 504 bytes (`sid_params::program`): waveform steps, pulse
  mode, pitch mode (arpeggio, fall, vibrato, table, swell), gate and cut ticks, a
  64-step table and, in format 5, envelope steps and a cutoff table. It carries most of what makes an extracted instrument sound like the
  tune, and the knobs cannot express it.

The lab already has both for every instrument: `notes_instruments`
(`crates/sid-lab/src/keys.rs`) gives them to the keyboard (`docs/lab-keys.js`), which plays
them in the front page's worklet as the plugin does.

## Built (2026-12-20)

- `docs/lab-edit.js`: the patch parsed into fields and made again (`parse`, `compose`; a round
  trip gave all 817 patches of 42 tunes, a local HVSC sample among them, back as the same text,
  2026-12-22). What the fields do not show is kept as it is and named under its drawing: the
  envelope written again under the gate (Drop removes it), a cutoff that moves with the note
  (the cutoff field moves the whole curve, "Hold it" makes it fixed), a voice only routed to
  the filter, a table, slide, swell or chords pitch, the modulator. An arpeggio is recognised
  from its table; a fall or a vibrato made in the editor is saved as the table it is and opens
  as a table. The fields and their drawings
  (`form`, `envelope`, `plot`), the bank (`bank`) and the edits kept in IndexedDB
  `undead-sid.edits` under the tune's MD5 and subsong.
- `crates/sid-lab/src/keys.rs`: the instruments message carries each instrument's patch as
  the export's bank writes it (the song on PAL, `tune::on_pal`, `tune::bank_of`), the program
  step and the bank's rate; `edit_play` turns a patch into the synth's values and program
  (`tune::patch_of`, `as_version0` for the knobs, `program_of` for the program), in the
  page's own instance of the wasm.
- In the Note card, under the instrument's heading: Edit, "Back to the tune's" and Save
  bank; the line itself after the facts. The list marks changed instruments with a dot after the
  name.
- Edit opens a window over the timeline that is not modal: the list, the timeline and the
  keyboard stay in use. It follows the instrument chosen in the list or by a note, and
  closes with Escape. Keys typed in it never reach the timeline.
- The envelope, the waveform steps, the pulse width, the pitch and the filter are drawings
  with handles to drag, the buttons and numbers under them. Waveform and filter mode
  buttons use the lab's icons. A table is drawn and kept; a slide or a swell is named and
  kept. The filter is the chip's own response on the chosen chip, as the Filter card draws
  it (log Hz along, dB up; `filterChip` in `docs/lab.js`, user, 2026-12-20): an earlier
  sketch over the cutoff register looked unlike the card for the same values. Its handle, and the
  Filter card's curve, take the cutoff drawn under the pointer (`cutoffAt` in
  `docs/lab.js`). The 6581 draws its cutoffs 0 to about 800 within a few pixels, so of the
  values within a pixel of the pointer the one nearest the last is taken: a search by
  frequency alone jumped to 0 there and seemed stuck, and a drag by the register (tried,
  user, 2026-12-20) left the handle away from the pointer.
- The waveform steps are drawn in the instrument's color from the list, each waveform with
  the lab's icon (user, 2026-12-20): voice colors would say a voice, and an instrument plays
  on any.
- The window is dragged by its head, kept inside the browser's window, and opens where it
  was left until the page is reloaded (user, 2026-12-20).
- Each change is played by the keyboard at once and kept 0.4 s after the last one. An edit
  kept for a tune is used again only where the analysis gives the same line it was made
  from.
- The edit in the song: half a second after the last change, the notes' worker plays the
  notes again with the edited lines, every chip's of a tune for several (`replay_edit`, `replay::edited`; for an NTSC tune the
  song's own pitch is kept where the edit left it), and the page puts that in place of the
  Extracted take, the comparison included. A take that plays starts over where it is (the
  worklet's `retake` message, then its `trace` with `renew`); the old take's state workers
  stop and their places count again against the page's limit of workers.
- Not yet: editing tables, slides and swells, the export with the edits.

## What it edits (user, 2026-12-20)

The patch line (`.sidpatch`, owned by `undead-sid`), not the panel's knobs: a bank the lab
saves is one the plugin reads. Everything the line expresses, nothing that needs a new format.

| Effect                                  | In the line          | In the editor                                       |
|-----------------------------------------|----------------------|-----------------------------------------------------|
| Envelope                                | `adsr`               | drawn, three handles, and four numbers              |
| Waveform steps (8, a loop), gate        | wave program         | drawn steps with lengths to drag, waveform buttons  |
| Combined waveforms                      | wave program         | several waveform buttons on in one step             |
| Pulse: fixed, sweep, wrap, between two  | pulse                | drawn width over 48 calls, handles, numbers         |
| Arpeggio, fall, vibrato                 | pitch                | drawn semitones over 48 calls, handles, numbers     |
| Pitch table, slide, swell               | pitch                | table drawn, kept; slide and swell named, kept      |
| Filter mode, cutoff, resonance          | filter               | drawn response, one handle, mode buttons, numbers   |
| Cut after the note                      | `cut@`               | a switch, calls and an envelope value               |
| Ring and sync bits in steps             | wave program         | shown with a warning and a way to clear them        |
| Test bit, filter sweeps, modulator      | none                 | not edited: no published format has them            |

- Never offer ring or sync in a step: with a program no voice is kept as the modulator, so
  the bits modulate against whatever the voice before it plays.
- Knob values (voice tune, vibrato knobs, routing) are not in a line and not edited.

## Steps

1 and 3 were built as the patch line editor above, not as the panel (user, 2026-12-20), and 2
as the edit in the song. Left:

### 4. Tables, slides and swells edited

- The table drawn by dragging its steps; slide and swell as fields. Only if the drawn
  table shows they are wanted for changing and not only for reading.
- Never produce what format 4 does not allow: eight wave steps, 64 table steps, its modes.

## Rules

- Never change the meaning of a program format: formats 1 to 4 are fixed. A program the
  editor cannot make in format 4 needs the user before any new format.
- Never ship an edited instrument as a factory patch, a demo or a fixture: it is still
  derived from the tune. Saving it locally is the user's own use.
- Always put the rights notice that exported files carry into a saved `.sidpatch`.
- Never require a change in the plugin: a bank saved by the lab is a bank the plugin reads.

## Open questions

- Measured (2026-12-20, `crates/sid-lab/src/moves.rs`, shown in the lab's Note card): per
  instrument, whether the cutoff starts the same curve with its notes (a filter program of
  its own) or moves with the song, and what modulates a voice with ring or sync: the voice
  before it at a steady interval, at one pitch, stopped, or playing a part of its own. A
  local run over HVSC (numbers not kept here, tune-derived) found song-level sweeps far more
  common than instrument ones, and most ring and sync against a voice playing its own part,
  which no instrument field can hold; a steady interval or a fixed pitch is the minority
  that a modulator field would fix.
- A format 5, the user's decision: a filter lane (cutoff sweeps, the strongest case), a
  modulator for ring and sync with a program (interval and waveform of the source voice),
  in one new format number. Formats 1 to 4 stay as they are. The editor does not wait for
  it.

- Whether an edit applies to one instrument or to all instruments that share its values.
- How the edited bank and the export's MIDI go together: export with the edits, or the
  tune's instruments only.
