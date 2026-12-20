# Plan: the lab's instrument editor

Status: planned (user, 2026-12-20), nothing built. The lab plan's next item in
[plan.md](plan.md) ("an instrument editor that saves `.sidpatch`, played from a MIDI
keyboard where the browser has Web MIDI") is this plan.

## What an instrument is

- Knob values: the panel's parameters (envelope, waveforms, pulse, filter, modulation), as
  `sid_params::tune::to_knobs` makes them for a dropped tune.
- A register program, format 4, 304 bytes (`sid_params::program`): waveform steps, pulse
  mode, pitch mode (arpeggio, fall, vibrato, table, swell), gate and cut ticks and a
  64-step table. It carries most of what makes an extracted instrument sound like the
  tune, and the knobs cannot express it.

The lab already has both for every instrument: `notes_instruments`
(`crates/sid-lab/src/keys.rs`) gives them to the keyboard (`docs/lab-keys.js`), which plays
them in the front page's worklet as the plugin does.

## What it edits (user, 2026-12-20)

Everything the published formats express, nothing that needs a new one.

| Effect                                      | Where   | In the editor                                                   |
|---------------------------------------------|---------|-----------------------------------------------------------------|
| Envelope, voice tune, filter routing        | knobs   | edited from the first version; read with or without a program   |
| Filter cutoff, resonance, mode              | knobs   | edited from the first version; fixed per patch                  |
| Ring, sync, pitch sweep                     | knobs   | edited from the first version, for patches without a program    |
| Waveform steps (8, a loop), gate ticks      | program | edited from the first version, as cells                         |
| Combined waveforms                          | program | edited from the first version, other bits of the same cell      |
| Pulse: fixed, sweep, swing, wrap            | program | edited from the first version                                   |
| Arpeggio, fall                              | program | edited from the first version                                   |
| Pitch table, swell, speed, cut              | program | shown first (step 3), edited later (step 4)                     |
| Ring and sync bits in program steps         | program | shown with a warning and a way to clear them, never offered     |
| Test bit, filter sweeps                     | none    | not edited: no published format has them                        |

- Always grey out the knobs a program replaces: waveform, pulse width and its sweep,
  arpeggio, vibrato, ring, sync and pitch sweep are not read while a patch has a program
  (`sid-instrument`, `Patch::program` and `Patch::is_source`). Envelope, tune, filter and
  routing are.
- Never offer ring or sync in a program step: with a program no voice is kept as the
  modulator, so the bits modulate against whatever the voice before it plays. Steps that
  have them from a tune say so ("depends on the other voices").
- Always offer "remove the program": the patch becomes knobs only through
  `sid_params::tune::to_knobs`, which names what is lost.

## Steps

Build 1 and 3 together, then 2. Build 4 only if 3 shows that programs are wanted for
changing and not only for reading.

### 1. Values in the real panel

- An Edit button on an instrument opens the front page's panel (`undead_sid.wasm`, `ui_*`)
  in the lab with that instrument's values and program. The lab loads the module already
  for the keyboard.
- `sid-web` reads the panel's values and program (`ui_values`, `ui_program`) but has no
  export to set them: add `ui_set(values, program)` (inferred from the export list, not
  from reading the code behind it).
- The keyboard plays the edited instrument at once: it takes the same values and program.
- An edited instrument is marked in the list and has a way back to the tune's, as the
  filter's held values have.
- Edits are kept in IndexedDB under the tune's MD5, as kept tunes are, and survive a reload.
- Save as `.sidpatch`: the bank of the tune's instruments with the edits, droppable on the
  plugin as it is.
- Web MIDI input for the keyboard where the browser has it: small, and named by the plan.
- Place: the panel is 480x422 at its smallest, so a dialog over the timeline or in the
  timeline's place while editing, not the narrow right column.

### 2. The edit in the song

- The lab's Extracted playback plays the found notes through the instruments
  (`replay::make` takes the analyzed song with its patches). Run it again with the edited
  patches, so the whole tune plays with the edit, and the timeline and the comparison show
  what it changed.
- A run takes about a second for a usual tune (estimate); long tunes need a progress line.

### 3. The program, read-only

- Per instrument: the waveform steps as a strip of wave marks with their ticks, the pulse
  and pitch modes in words (for example "arpeggio 0 +4 +7, 2 ticks a step"), the table as a
  small graph of pitch over ticks.
- Needs no new wasm: the bytes are in the keyboard's data already.

### 4. The program, edited

- Waveform steps as cells to click, the modes as menus, ticks, deltas and offsets as
  fields, the table drawn by dragging.
- Each change encodes the 304 bytes again and reaches the keyboard and the replay.
- Never produce what format 4 does not allow: eight wave steps, 64 table steps, its modes.
  The plugin's PROGRAM switch must read the result unchanged.

## Rules

- Never change the meaning of a program format: formats 1 to 4 are fixed. A program the
  editor cannot make in format 4 needs the user before any new format.
- Never ship an edited instrument as a factory patch, a demo or a fixture: it is still
  derived from the tune. Saving it locally is the user's own use.
- Always put the rights notice that exported files carry into a saved `.sidpatch`.
- Never require a change in the plugin: a bank saved by the lab is a bank the plugin reads.

## Open questions

- A format 5, the user's decision: a filter lane (cutoff sweeps, the strongest case), a
  modulator for ring and sync with a program (interval and waveform of the source voice),
  in one new format number. Formats 1 to 4 stay as they are. The editor does not wait for
  it.

- Whether the panel's own patch stepper and file drop stay on in the lab, or are hidden
  there.
- Whether an edit applies to one instrument or to all instruments that share its values.
- How the edited bank and the export's MIDI go together: export with the edits, or the
  tune's instruments only.
