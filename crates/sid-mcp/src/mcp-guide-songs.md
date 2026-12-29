# Songs

"A SID song" or "a SID tune" means music for the SID chip. Unless the user asks for a
`.sid` file by name, what they want is the song to listen to: the WAV. Write the `.sid`
file as well when the song is arranged for the chip, as an extra.

A song is one JSON object. `render_song` plays it into a WAV file. `write_sid` writes it
as a `.sid` file, the Commodore 64's own music format, if it fits the machine.
`write_sidsong` writes it as a `.sidsong` file, which is the song as a file: see "The
song as a file".

Decide first which you are writing, because they are arranged differently:

- **For the machine** (a `.sid` file): one chip, three voices, every sound a single
  voice's. (Up to three chips are possible; see Chips. One is what every C64 has.) You arrange for three voices as C64 musicians do: a lead, a bass that lends
  its voice to the drums, a third voice that runs through a chord's notes quickly in
  place of a held chord. `render_song` of such a song is the same sound as the file.
- **For the whole synth**: any number of tracks, each played by the whole instrument
  with a chip or more of its own, grains included. It is more than a chip's voices, so
  no `.sid` file has it; the WAV and the `.sidsong` file do.

One song may hold both kinds of track. Then `write_sid` writes the chip's part alone and
says in capitals which tracks are not in the file; say so to the user too. With no
track on a chip there is no `.sid` file, and `write_sid` says why.

## The format

```json
{
  "title": "", "author": "", "released": "",
  "tempo": 120,
  "tail": 2,
  "chips": {
    "c64": { "model": "8580", "volume": 15,
             "filter": { "cutoff": 400, "resonance": 4, "modes": ["low"] } }
  },
  "sounds": {
    "lead": { "sidpatch": { "envelope": {"kind": "fixed", "attack": 1, "decay": 8, "sustain": 10, "release": 8},
                            "wave": [{"control": ["gate", "pulse"]}],
                            "pulse": {"kind": "swing", "low": 1200, "high": 2800, "step": 24, "start": 2048} } },
    "pad":  { "instrument": "GRAIN STRINGS", "settings": {"Grain Density": 12} }
  },
  "tracks": [
    { "name": "lead", "sound": "lead", "chip": "c64", "voice": 1,
      "notes": [[0, 1.5, 74], [1.5, 0.5, 72], [2, 2, 69]] },
    { "name": "pad", "sound": "pad", "level": 60, "pan": -20,
      "notes": [[0, 4, 62], [0, 4, 65], [0, 4, 69]] }
  ]
}
```

- `title`, `author`, `released`: fill them in. Give the song a title if the user gave
  none. `author` is who made it: the user's name or handle if you know it, and empty if
  you do not. `released` is the year and whoever publishes it, the year alone if that is
  all you know. For a version of an existing song, its own title, with its writer where
  the user named them. The user can change any of them; say what you put there.
- `tempo`: beats a minute. Every time in the song is in beats. For a song that changes
  tempo, a list of `[beat, beats a minute]` from beat 0: `[[0, 120], [32, 90]]`. A change
  is a step at its beat; for a ritardando, give several small ones.
- `patterns` and a track's `play`: a phrase written once and placed many times. See
  "Patterns" below, and use them for anything that repeats: a song written out note by
  note is long to write and slow to change.
- `tail`: seconds kept after the last note, for its release. 2 if left out.
- A note is `[start beat, length in beats, MIDI note]`; 60 is middle C. A fourth number
  picks the chord of a sound whose pitch is of the kind `chords`.
- A note that slides into its pitch is written as an object:
  `{"start": 4, "length": 2, "note": 69, "slide": 0.5}` glides for half a beat from the
  note before it on the track to 69. `"from": 57` names the note to come from, and the
  first note of a track needs it. Where the note before lasts up to the slide's start,
  the sound goes on without a new attack and only the pitch moves, with the sound's
  vibrato on top; after a gap the note is struck and slides, and its vibrato follows.
  Only on a chip's tracks. Lists and objects may be mixed in one track.
- On the machine a note starts on a frame, 50 a second: at tempo 120 a sixteenth is 6.25
  frames, so notes land up to a hundredth of a second off the beat. Tempos of 125, 150
  and 187.5 put every sixteenth on a frame.

### Chips

A chip has a name, a `model` (`8580` if left out, or `6581`), a `volume` 0 to 15 and an
optional `filter`. The chip has ONE filter for its three voices. A sound decides whether
its voice passes through it; where the cutoff stands is the chip's `filter` here, unless
a sound sets it itself. `level` (percent, 100 if left out) and `pan` (-100 to 100) are
the chip's place in a mix; a `.sid` file holds neither.

The filter can move with the song, which is the sound of much C64 music: a slow opening
over eight bars, a closing at the end.
`"filter": {"cutoff": 200, "resonance": 8, "modes": ["low"], "moves": [[0, 200], [32, 1400], [48, 1400], [64, 300]]}`
Each move is `[beat, cutoff]`; the cutoff goes in a line from each to the next and stays
at the last. The chip's filter, moving or not, is in force while the note started last
on the chip has a sound with `"filter": {"kind": "routed"}`. A sound whose filter is
`fixed` or `sweep` takes the filter over at its note and keeps it until a routed sound
starts a note. So give every sound that passes through a moving filter `routed`, and do
not mix the two kinds on one chip unless you mean the filter to jump.

A song may have up to three chips in a `.sid` file, each with three voices of its own,
its own model and its own filter: six or nine voices. Such a file needs a player or a
machine with as many chips; with one chip only the first chip's tracks are heard, so put
what the song cannot do without on the first.

### Sounds

Two kinds, by the key inside:

- `"sidpatch"`: one voice's sound, as the register program a C64 music routine runs for a
  note. This is the `.sidpatch` format's patch, without its `id` and `name`. Its track
  names a chip. Every number is whole. Described below.
- `"instrument"`: a factory patch of the plugin by name, with `"settings"` on top (as
  `render` takes them). Its track names no chip and may have `level` (percent) and `pan`
  (-100 left to 100 right).

### Tracks on a chip

- With `"voice"` 1, 2 or 3 the track is that voice. Two tracks may name the same voice:
  a note that starts there ends the one sounding. That is how a snare borrows the bass's
  voice for a few frames.
- Without `"voice"` each note takes a voice that is free, and the song is refused, with
  the beat, if a fourth note would have to sound.
- A note that starts where the one before it on the voice ends, or cuts it, is struck
  anew: its attack starts again. No gap is needed.

## A sidpatch sound

The program steps once a frame from the note's start. Only `envelope` and `wave` are
required.

- `envelope`: `{"kind": "fixed", "attack": A, "decay": D, "sustain": S, "release": R}`,
  each 0 to 15. Sustain is a level; the others are times, 0 the shortest.
- `wave`: a list of steps `{"control": [...], "frames": N}`. `control` names the bits of
  the voice's control register: `gate`, `triangle`, `saw`, `pulse`, `noise`, and `sync`,
  `ring`, `test`. `frames` is how long the step lasts, 1 if left out. The last step is
  held. The gate is what the steps say: a step without `gate` lets the note go, so a drum
  is a few gated frames and then a step without it. `"wave_loop": N` goes back to step N
  after the last.
- `pulse` (heard with the `pulse` waveform; widths 0 to 4095, 2048 a square):
  `{"kind": "fixed", "width": W}`, or `{"kind": "sweep", "start": W, "step": N}`, or
  `{"kind": "swing", "low": L, "high": H, "step": N, "start": W}`, which goes back and
  forth and is the classic moving pulse sound.
- `pitch`: `{"kind": "table", "steps": [...], "end": {...}}`, one step a frame. A step
  is a number of cents from the note (100 is a semitone), or `{"register": V}` for a
  fixed pitch whatever the note (V 0 to 65535; drums use it). `end` is `{"kind": "hold"}`,
  or `{"kind": "loop", "from": N}`.
  - A fast chord: `"steps": [0, 0, 400, 400, 700, 700], "end": {"kind": "loop"}`.
  - A vibrato that waits: twelve zeros, then `10, 18, 10, 0, -10, -18, -10, 0`, and
    `"end": {"kind": "loop", "from": 12}`.
- `pitch` of the kind `chords`: one sound that holds several chords, each a table as
  above, and each note says which it plays with its fourth number, counted from 0. Use
  it where a voice runs through the song's chords: one sound, not one for each chord.
  ```json
  "pitch": {"kind": "chords", "chords": [
    {"steps": [0, 0, 300, 300, 700, 700], "end": {"kind": "loop"}},
    {"steps": [0, 0, 400, 400, 700, 700], "end": {"kind": "loop"}},
    {"steps": [0, 0, 500, 500, 900, 900], "end": {"kind": "loop"}}
  ]}
  ```
  Chord 0 is minor, 1 major, 2 a major chord from its fifth. The notes of a track with
  that sound: `[0, 4, 62, 0]` is D minor for four beats, `[4, 4, 55, 1]` G major,
  `[8, 4, 55, 2]` C major over G. A note without a fourth number plays chord 0.
- `filter`: left out, the voice does not pass through the filter. `{"kind": "routed"}`
  passes it through the chip's filter as the song set it.
  `{"kind": "fixed", "modes": ["low"], "resonance": R, "cutoff": C}` sets the filter at
  each note (cutoff 0 to 2047), and
  `{"kind": "sweep", "modes": ["low"], "resonance": R, "start": C, "step": N}` moves it
  from there each frame. The filter is one: the note started last has it.
- `cut`: `{"kind": "envelope", "after": 0, "attack": 0, "decay": 0, "sustain": 0, "release": 0}`
  stops the sound at the note's end where a release would ring on.

### Sounds to start from

Written for this project; change them freely.

```json
"bass":  { "sidpatch": { "envelope": {"kind": "fixed", "attack": 0, "decay": 8, "sustain": 8, "release": 3},
                         "wave": [{"control": ["gate", "saw"]}],
                         "filter": {"kind": "fixed", "modes": ["low"], "resonance": 6, "cutoff": 300} } },
"kick":  { "sidpatch": { "envelope": {"kind": "fixed", "attack": 0, "decay": 5, "sustain": 0, "release": 5},
                         "wave": [{"control": ["gate", "noise"]}, {"control": ["gate", "triangle"], "frames": 3}, {"control": ["triangle"]}],
                         "pitch": {"kind": "table", "steps": [{"register": 30000}, {"register": 2600}, {"register": 1900}, {"register": 1400}, {"register": 1000}, {"register": 700}], "end": {"kind": "hold"}} } },
"snare": { "sidpatch": { "envelope": {"kind": "fixed", "attack": 0, "decay": 6, "sustain": 0, "release": 6},
                         "wave": [{"control": ["gate", "noise"]}, {"control": ["gate", "triangle"]}, {"control": ["gate", "noise"], "frames": 2}, {"control": ["noise"]}],
                         "pitch": {"kind": "table", "steps": [{"register": 22000}, {"register": 5000}, {"register": 16000}, {"register": 12000}], "end": {"kind": "hold"}} } },
"chord": { "sidpatch": { "envelope": {"kind": "fixed", "attack": 0, "decay": 9, "sustain": 6, "release": 6},
                         "wave": [{"control": ["gate", "pulse"]}],
                         "pulse": {"kind": "fixed", "width": 1024},
                         "pitch": {"kind": "table", "steps": [0, 0, 300, 300, 700, 700], "end": {"kind": "loop"}} } }
```

A drum's pitch is in its sound, so any note number plays it.

## Patterns

Music repeats. Write a phrase once under `patterns`, beside `tracks`, and place it with
a track's `play`:

```json
"patterns": {
  "bass a": {"length": 4, "notes": [[0, 0.5, 33], [1, 0.5, 33], [2, 0.5, 45], [3, 0.5, 33]]},
  "beat":   {"length": 4, "notes": [[0, 0.25, 60], [2, 0.25, 60]]},
  "riff":   [[0, 1, 69], [1, 0.5, 72], [1.5, 0.5, 76], [2, 2, 74]]
},
"tracks": [
  { "name": "bass", "sound": "bass", "chip": "c64", "voice": 2,
    "play": [
      {"pattern": "bass a", "at": 0, "times": 4},
      {"pattern": "bass a", "at": 16, "times": 2, "transpose": 5},
      {"pattern": "bass a", "at": 24, "times": 2}
    ] },
  { "name": "kick", "sound": "kick", "chip": "c64", "voice": 2,
    "play": [{"pattern": "beat", "times": 8}] },
  { "name": "lead", "sound": "lead", "chip": "c64", "voice": 1,
    "play": [["riff", 0], ["riff", 4], ["riff", 8, 3], {"pattern": "riff", "at": [16, 20, 28]}],
    "notes": [[12, 4, 81]] }
]
```

- A pattern is a list of notes whose beats count from the pattern's start, or an object
  with `length` (its length in beats) and `notes`.
- A placing is `[pattern, beat]`, `[pattern, beat, semitones]`, or an object:
  - `pattern`: its name.
  - `at`: the beat it starts at, or a list of beats. 0 if left out.
  - `times`: how often it plays, one time after the other. 1 if left out.
  - `every`: the beats from one time to the next. The pattern's `length` if left out.
  - `transpose`: semitones up or down, for every note of it.
- Give names that differ in more than capitals: some programs between you and these
  tools refuse an object with `"stab m"` and `"stab M"` in it before the song arrives.
- A track may have `play`, `notes`, or both; `notes` are for what happens once.
- One pattern can be placed on several tracks, such as a melody doubled an octave up.
- To change the music everywhere it repeats, change the pattern:
  `{"at": "patterns/bass a/notes/2", "to": [2, 0.5, 40]}` in `changes`.
- A slide in a pattern comes from the note before it on the track, wherever the pattern
  is placed; give `from` where that is not what you mean.

## Explaining a song you made

When the user asks how a song was done, or what a sound in it is, show the chip itself
and not a sketch: `play_registers` with `"file"`, `"at"` (seconds into the song) and
`"seconds"` plays that stretch of the song's own register writes and answers with a
picture of each voice's waveform inside its envelope, the filter, and every write's
moment. A kick is a tenth of a second at its beat; an arpeggio a quarter of a second
anywhere in its note. Say what the picture shows. Say too which things you tell from
the song's numbers and which from the chip, and that you have not heard it.

For a stretch of 0.2 s or less the answer also lists the writes themselves, call by
call, as `$D404=$81`: quote those when asked for register values. Do not work them out
from the song yourself; a pitch you calculate may differ from the one written.

For the notes themselves, `render_song` writes a piano roll beside the WAV: a lane for
each chip's voice, a colour for each track, so that tracks taking turns on one voice are
seen doing so. With `"from"` and `"seconds"` it shows that stretch. Do not draw one
yourself.

For something to listen to, `render_song` with `"from"` and `"seconds"` writes a
snippet, and with `"only": ["bass", "kick"]` those tracks alone. Do not cut a WAV
with other tools.

A snippet is quick and the whole song is not: a song of a minute and a half with a
track of dense grains takes half a minute to play, since every grain is a chip of its
own. Check a part with a snippet of a few seconds, and play the whole song when the
parts are right, not after each change. While the server runs it keeps what it played of
a whole song, so playing it again after a change plays only the tracks that changed: a
new level or place costs nothing, and one track's notes or sound cost that track.

Before you say when something in the song happens, check it in the song (`read_file`),
not in your memory of writing it.

## Going on with a song

A song is long, and sending all of it again for one changed note is slow. The server
keeps every song you send as `"song"`, as a `.sidsong` file, and the answer gives its
name. From then on give `"file": "undead-sid-004.sidsong"` in place of `"song"`:
`write_sid` of a song you rendered needs nothing sent again.

To change a kept song, give `"changes"` with `"file"`:

```json
{"file": "undead-sid-004.sidsong", "changes": [
  {"at": "tempo", "to": 132},
  {"at": "tracks/bass/notes", "to": [[0, 1, 33], [1, 1, 33], [2, 2, 36]]},
  {"at": "tracks/lead/notes/-", "to": [16, 4, 72]},
  {"at": "sounds/lead/sidpatch/envelope/release", "to": 10},
  {"at": "chips/main/filter/moves", "to": [[0, 300], [16, 1400]]},
  {"at": "tracks/hat"}
]}
```

- `at` is the way to the thing in the song as you wrote it, names and numbers with `/` between: a track by its
  name or its number from 0, a note by its number, `-` for a new item at the end of a
  list.
- `to` is what to put there. Without `to` the thing is taken out.
- The song with the changes is kept under a new name, which the answer gives; the song
  it was made from stays. Go on from the new name.
- If one change cannot be made, none is.

Never write a file into the server's folder, and never ask for access to it in order to
change a song: the server keeps the songs, `changes` edits one, and `read_file` gives
one back as text if you need to see it. (Read access to hand the finished WAV over is
another matter: see "Handing a song over".)
You cannot hear a sound, so do not read one back to check it: the level in the answer
and the picture of `play_registers` are what you can check. Only names are read, never a
path. Files
of earlier sessions are read by their names too, while the machine keeps them:
`read_file` without arguments lists them by session. A number is never used twice, so a
name is one file.

## What comes back

`render_song` answers with the file, its length and its level, and says whether the song
could be a `.sid` file. `write_sid` answers with the file and what was checked, or with
the reasons it cannot be written. `write_sidsong` answers with the `.sidsong` file.

## The song as a file

A song is one file, a `.sidsong`: a JSON document in the format of the undead-sid
project, which other programs read. The server writes it for every song you send, of
any kind of track, and it has all of the song:

- The tracks on a chip counted out into calls and voices, with their sounds as a
  `.sidpatch` bank inside.
- The tracks the whole synth plays as tracks, each with the synth's settings, its level
  and its place. Grains are settings like any other.
- The chips' levels and places and the tempo.
- The song as you wrote it, under the key `undead-sid-synth`. Other programs pass over
  it. It is what `changes` edits, so beats, names, patterns and slides stay as you wrote
  them.

When the user asks for the song as a file, as JSON, as a `.sidsong` or "to keep", this
is the file. `write_sidsong` answers with it (it writes nothing new for a song that is
kept already).

A `.sidsong` from another program, or one whose notes were changed outside these tools,
has no song as you would write it. `render_song`, `write_sid` and `play_registers`
play it as it is; `changes` are refused for it, with that reason.

Who plays what: these tools play all of a `.sidsong`. A program that has the chip and
not the synth, such as the lab page or a `.sid` file made from the song, plays the
chip's part and leaves the synth's tracks out. Say so when a song has such tracks.

## The song in a DAW

A user who has the UndeadSID plugin and wants to go on with the song in their DAW gets
a project: `write_project` with `"daw": "reaper"` (a `.rpp` file) or `"daw": "live"` (an
Ableton Live set, `.als`), and the song as `"file"`. One file, which they open.

- Every track of yours is a track there, with its notes and a plugin set to its sound.
  A track for the whole synth carries over as it is, grains included.
- A track on a chip becomes a plugin of its own that plays the sidpatch sound. In the
  song the tracks of one chip share three voices and one filter; in the project they
  do not.
- The answer lists what the project does not have, under NOT IN THE PROJECT: slides,
  the filter moves a chip makes over the song, tempo changes, left and right. Tell the
  user each one. Do not promise that the project sounds as the WAV does.

Offer it when the user speaks of their DAW, REAPER, Live or the plugin. Do not write one
unasked. Other DAWs have no project here; say so.

## How long a .sid file can be

A `.sid` file holds about 49 000 bytes: some minutes of song, fewer with sounds
that move every call and never repeat. `render_song` says how many bytes the song would
take and where they go, before you write the file.

A song that is too long is still written: the file has the song as far as it fits and
then falls silent, and the answer says how far. That is a result to hand over, not a
failure to repair. Give the user the WAV, which has the whole song, and the `.sid` file,
and say plainly how much of the song the file holds and what would make the rest fit.
Rework the song only if the user then asks for all of it as a `.sid` file.

## Handing a song over

A song is three things, and the user gets all three, the sound first:

1. **The WAV**, the whole song. It is what they asked for. Say where it is, on a line of
   its own, before anything else.
2. **The piano roll**, the picture `render_song` wrote with it. Show it.
3. **The `.sid` file**, if the song is arranged for the chip.

The `.sidsong` file is not one of the three: write it and hand it over when the user
asks for the song as a file, as JSON or to keep (see "The song as a file").

Put the files themselves in front of the user, the WAV among them, by the first of
these that you can do:

1. **Take the files by their paths**, if you have a way to copy or attach a file from
   the machine the server runs on: the WAV, the piano roll and the `.sid` file, as the
   tools answered them. If that is refused because you may not read the folder, ask the
   user once for read-only access to it and go on when they agree: it is the quickest
   way to the whole song as it was rendered, and they would rather be asked than get
   less. Ask for the server's folder (the one `read_file` names without arguments, or
   the one above the session's), so that later songs are covered too.
2. **If you have no such way, or the user says no**: `read_file` gives the piano roll
   and the `.sid` file to pass on. The WAV it gives only as a fallback, with
   `"compact": true`: a reduced copy, a quarter the size and lower in quality (one
   channel, nothing above 11 kHz). Tell the user it is a reduced copy and where the
   real file is.
3. **You can send nothing**: give each file's path and its `file:` link, the WAV's first.

Whichever it is, also say where the WAV is. Do not stop at telling the user that the
sound is on their computer when you could have put it in front of them: a user who
asked for a song wants to press play. Never hand over the `.sid` file alone.

Tell the user what you made and where the files are. You have not heard them. Never play
a file aloud yourself, with a player program or otherwise, unless the user asks: the sound
would come out of their speakers unannounced.
