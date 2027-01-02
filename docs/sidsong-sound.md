# The sound of an `undead-sid-synth` track in a .sidsong file

A [.sidsong](https://github.com/wistrand/undead-sid/blob/main/docs/sidsong.md) file has
notes for the SID chip's voices and, beside them, tracks that a whole instrument plays.
A track names its instrument and carries a `sound` that only that instrument reads.
This page says what the `sound` is when the instrument is `undead-sid-synth`: the
UndeadSID synth, as the plugin, the standalone and the AI tools have it.

A draft, like the format it belongs to.

## The shape

```json
{
  "id": "bass",
  "name": "bass",
  "instrument": "undead-sid-synth",
  "sound": {"settings": {"0": 1, "1": 70, "10": 600, "40": 1, "41": 90}},
  "level": 100,
  "pan": 0,
  "notes": [{"at": 0, "length": 24, "note": 28}]
}
```

`settings` is an object. A key is a setting's ID as a decimal number, a value is
the setting's whole number. The IDs are the plugin's parameter IDs, the ones a DAW
project saves.

## Rules

- A reader always starts from the defaults below and then takes each setting the file has.
- A reader always ignores an ID it does not know, and a value that is not a whole number.
- A reader always brings a value outside its range to the nearest end.
- A reader always ignores a member of `sound` other than `settings`.
- A writer always writes every setting, so that a later build with another default
  plays the song as it was written.
- An ID never changes its meaning once a build that has it is published. New IDs may
  be added later.
- A sound never names a factory patch: those may be renamed.

## Playing a track

Each note is a key pressed at `at` and released `length` calls later. The synth assigns
it a voice automatically, across one to four chips as `23` specifies, and accepts any
number of simultaneous notes. Settings are not automated while the song plays, and `21`
(Pitch Bend) is written as 0. The track's `level` and `pan` are applied to the synth's two
channels as the format specifies.

A track is not sample-exact the way a chip voice is. With grains on, each grain starts at
a moment drawn from a seeded sequence: a given build plays a song the same way every time,
but another program might not.

## The settings

| ID   | Setting           | Range         | Default |
|------|-------------------|---------------|---------|
| `0`  | Chip Model        | 0 to 1        | 0       |
| `1`  | Output Level      | 0 to 100      | 70      |
| `10` | Filter Cutoff     | 0 to 2047     | 1024    |
| `11` | Filter Resonance  | 0 to 15       | 0       |
| `12` | Low-pass          | 0 to 1        | 0       |
| `13` | Band-pass         | 0 to 1        | 0       |
| `14` | High-pass         | 0 to 1        | 0       |
| `20` | Pitch Bend Range  | 0 to 24       | 2       |
| `21` | Pitch Bend        | -8192 to 8191 | 0       |
| `22` | Legato            | 0 to 1        | 0       |
| `23` | Chips             | 1 to 4        | 1       |
| `24` | Chip Spread       | 0 to 100      | 0       |
| `25` | Tight Timing      | 0 to 1        | 1       |
| `30` | Vibrato Rate      | 0 to 15       | 0       |
| `31` | Vibrato Depth     | 0 to 15       | 0       |
| `32` | Vibrato Delay     | 0 to 15       | 0       |
| `33` | Pulse Sweep Rate  | 0 to 15       | 0       |
| `34` | Pulse Sweep Depth | 0 to 15       | 0       |
| `35` | Arpeggio          | 0 to 6        | 0       |
| `36` | Arpeggio Speed    | 1 to 16       | 2       |
| `37` | Pitch Sweep       | -24 to 24     | 0       |
| `38` | Pitch Sweep Time  | 0 to 15       | 10      |
| `40` | Grains            | 0 to 1        | 0       |
| `41` | Grain Length      | 20 to 800     | 360     |
| `42` | Grain Density     | 1 to 48       | 24      |
| `43` | Grain Scatter     | 0 to 1000     | 120     |
| `44` | Grain Place       | 0 to 100      | 15      |
| `45` | Grain Scan        | 0 to 100      | 0       |
| `46` | Grain Attack      | 1 to 99       | 30      |
| `47` | Grain Detune      | 0 to 100      | 12      |
| `48` | Grain One Shot    | 0 to 1        | 0       |
| `49` | Stack Voices      | 0 to 1        | 0       |

Each of the synth's three voices has the same settings, at 100, 200 and 300:

| ID                  | Setting     | Range       | Default |
|---------------------|-------------|-------------|---------|
| `100`, `200`, `300` | Waveform    | 0 to 3      | 2       |
| `101`, `201`, `301` | Tune        | -24 to 24   | 0       |
| `102`, `202`, `302` | Pulse Width | 0 to 4095   | 2048    |
| `103`, `203`, `303` | Attack      | 0 to 15     | 1       |
| `104`, `204`, `304` | Decay       | 0 to 15     | 6       |
| `105`, `205`, `305` | Sustain     | 0 to 15     | 10      |
| `106`, `206`, `306` | Release     | 0 to 15     | 6       |
| `107`, `207`, `307` | To Filter   | 0 to 1      | 1       |
| `108`, `208`, `308` | Ring Mod    | 0 to 1      | 0       |
| `109`, `209`, `309` | Hard Sync   | 0 to 1      | 0       |
| `110`, `210`, `310` | Fine Tune   | -100 to 100 | 0       |

Where a setting is a choice, the numbers are: chip model 0 the 6581, 1 the 8580;
waveform 0 triangle, 1 sawtooth, 2 pulse, 3 noise; arpeggio 0 off, 1 octave, 2 fifth,
3 major, 4 minor, 5 major with octave, 6 minor with octave. A switch is 0 for off and
1 for on. What each setting does is in the
[reference](https://undead-sid.org/reference.html).
