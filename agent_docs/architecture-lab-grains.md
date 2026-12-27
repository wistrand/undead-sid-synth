# Architecture: the lab's Grains card

The Grains card plays a tune, or one of its instruments, as grains, with `undead-sid`'s
granular engine (`sid-grains`). What a grain is, and the engine's own rules, are owned by
`undead-sid`'s `agent_docs/plan-granular-sid.md`. The rest of the lab is in
[architecture-lab.md](architecture-lab.md); the keyboard that plays the grains is in
[architecture-lab-keyboard.md](architecture-lab-keyboard.md). Experimental (2026-12-27).

## Where it lives

| Piece                              | Role                                                                                                   |
|------------------------------------|--------------------------------------------------------------------------------------------------------|
| `crates/sid-lab/src/grains.rs`     | `Grains`: a `Capture` of one chip's writes, an `Engine` of at most 12 chips, each side through the C64 output path after the mix; `instrument`: one note of an instrument as a recording |
| `crates/sid-lab/src/lib.rs`        | the `grains_*` exports                                                                                 |
| `docs/lab-worklet.js`              | `startGrains`, `setGrains`, `endGrains`; renders the grains in place of the tune                       |
| `docs/lab-worker.js`               | job `grain`: the worker that has the song plays an instrument's note                                   |
| `docs/lab.js`                      | the card: `GRAIN_ROWS`, `grainSet`, `showGrains`, `grainsStart`, `drawGrains`, the MIDI mappings       |

## Making and playing

- The engine lives in the worklet's wasm, so the capture is made there: it runs the whole
  recording once, about 3 s for 3 minutes in headless Chrome, on the audio thread.
- Always stop the tune first, and never make a capture while something plays.
- The worklet plays grains in place of the tune. Play, another chip model, another take,
  another chip shown and a new recording end them.
- The grains are of the tune's own writes: the page's mutes, held registers and
  transpositions are not in them, and the Filter card does not reach them.
- The level is one over the root of the overlap, worked out on the page (`grainSettings`).
- A tune with more writes than the player's input takes (`INPUT_MAX`, 8 bytes a write) is
  refused on the page: the worklet would stop for good.
- Never build on `sid-grains-web`'s `gr_*` exports: they serve `undead-sid`'s own grain page.

## The source

- With an instrument chosen in the list the grains are of that instrument's one note alone,
  as the Keyboard card plays the chosen one; with none, of the tune at the position (user,
  2026-12-27). Another choice makes the grains again (`grainsFollow`).
- The instrument's note is made by the worker that has the song (`grains::instrument` over
  `sid_player::capture::instrument_writes`) and its writes are handed to the worklet.
- The instrument is the extracted one: the editor's changes are not in it. A tune with no
  replay worker gets the tune's grains.
- Over an instrument a grain is never longer than the note's sound (`grainLength`), and Place and a finger's slide are
  shares of the sound, not of the recording, which runs on while the sound dies away.
- Place and the slide cover the part of the sound a grain can start in and still end inside
  it (`grainSpan`, `grainAt`), with the scatter kept inside too and no wider than fits
  (`grainScatter`). Placed at the sound's end, a grain played what comes after it: the far
  end of a pad was near silent on a 1080 ms bass (user, 2026-12-27; peak 0.17 before, 0.71 after).
- `grains::instrument` measures the sound as it is heard: the note through the C64 output
  path, the spread of each 5 ms round its own middle, ending at the first silence of a
  fifth of a second. Never measure it from lowest to highest sample, or to the last thing
  heard: a pulse swept to full width is a level with a needle in it, as tall as the wave and
  not heard, and a note that died away can click when let go. A lead silent after 0.9 s
  counted as 3 s of sound, and most of the pad played nothing (user, 2026-12-27).
- With Frozen off over an instrument the page turns the scan round inside the same stretch
  (`onGrains`: a `grains-seek` to its start when the reported position passes its end, up
  to a report late, some 30 ms). The recording runs on after the sound, and left to wrap at
  its end the grains were silent for most of every round of a short sound (user,
  2026-12-27). A sound no longer than a grain has no stretch (`grainStill`): the settings go out as frozen
  and every change puts the position back on Place, since a change of Length can make it so
  with the position left past the sound.
  The engine has no loop bounds of its own; ask `undead-sid` for them if the late turn is heard.
- Attack (user, 2026-12-27; as on `undead-sid`'s grain page): the share of a grain its window
  rises for, 30 % at first for tune and instrument alike. Low values let a short sound be
  heard from its start.
- Not covered: a key above the recording's note plays its grains faster, so they reach
  further into the recording than their length; and with Frozen off a slide is an offset
  from a cursor that moves, which can reach past the sound. A 40 ms
  drum under a 360 ms grain sat under the rise of the window and was not heard (user,
  2026-12-27; peak 0.017 before, 0.19 after, on the demo tune).
- Frozen over the tune, the grains' cursor is the page's position and a jump moves it; not
  frozen, the worklet reports it and the page follows. Over an instrument the frozen cursor is
  the Place slider and the page's position is left alone.

## The shared filter

- The Filter row: shared and set here (the default, as on `undead-sid`'s grain page), shared
  as the tune's, or each grain's own (`sid_grains::Bus`, `grains_bus`). No drive.
- With a shared filter a grain's own filter is bypassed: the sound passes one filter. The
  shared one takes the whole mix, also the voices the tune left unfiltered.
- `Grains` keeps the bus, because `set` writes all settings.
- Its cutoff, resonance and outputs are laid out as the Filter card has the tune's (user,
  2026-12-27): the curve (`paintCurve`, shared with `drawCurve`; a drag sets cutoff and
  resonance), the rows with their hex digits, and the three output switches, which add up as
  on the chip. The last output on stays on: none would be silence.

## The card's state

- Always draw the card's controls from `grainSet` and the flags in `showGrains`, never from
  the control that was clicked.
- Always show a row that has no effect off, with the reason as its title (`GRAIN_OFF`): the
  shared filter's curve, rows and switches without "set here", Cutoff shift with it, Scan
  while frozen, Place for the tune, Slide reach over an instrument or with the slide elsewhere.
- Every start has a number (`grainsRun`) that the worker's and the player's answers carry.
  Never act on an answer with another number: a start, a stop and another start follow each
  other faster than the player answers.
- The Grains button stays in reach while the grains are made and reads as on; a click takes
  the start back.
- "From keys" is on at first (user, 2026-12-27): turning Grains on is silent until a key is held.
- The card starts folded until the visitor unfolds it once (`FOLDED_FIRST`), gives way and
  scrolls inside when the column is full, and has its own tab on a narrow screen: the side
  column is no taller than the timeline, and a card that cannot shrink pushed the others out.

## Notes from the keyboard

- With "From keys" on, the engine is gated and the Keyboard card's notes go to it (`grab` in
  `lab-keys.js`, asked before the keyboard's own chip; `grainKey`). Keys, computer keys, MIDI
  and the Push all pass through `press`, so all play grains.
- Over the tune a note is played by its pitch (`Engine::note_on_at`): each of its grains has
  one voice, moved to the note. Over an instrument a key is an interval from the note the
  recording is of (`Engine::note_on`), and the whole grain is moved.
- A note held again is changed in place (`grains_note` takes the pitch in cents apart from
  the note's name). A grain keeps the pitch it started with (inferred from the engine's
  comments), so a bend is heard in the grains that start after it.
- Each held note has a stream at the full density: a chord asks for more grains than the 12
  chips, and the card says how many were left out.
- Grains made again while keys are held (another instrument chosen) lose those notes until
  the keys are pressed again.

## MIDI and MPE

| The finger           | MIDI                | Goes to                                                              |
|----------------------|---------------------|----------------------------------------------------------------------|
| strikes              | velocity            | the note's level, a quarter to full                                  |
| presses              | pressure            | the Pressure row: opens the shared filter (default), level, nothing  |
| moves sideways       | bend                | the note's pitch                                                     |
| moves along the key  | controller 74       | the Slide row: place of the grains (default), cutoff, resonance, nothing |
| (the wheel)          | controller 1        | Place over an instrument, the timeline's position over the tune      |

- Each finger has its own on an MPE instrument; how channels are read is in the keyboard's doc.
- The slide as a place (`grainSlide`, `grains_note_position` over `Engine::note_position`, an
  offset from the cursor): over an instrument a place in the note's sound from start to end,
  whatever Place says while frozen; over the tune within Slide reach of the position either
  way. The page keeps each held note's slide (`grainSlides`) and sends the offsets again when
  Place, Frozen or the reach changes, since the offset hangs on them.
- The shared filter is one filter, so the finger pressed hardest or furthest along has it
  (`grainFilterNow`). The sliders stay where they were set; the curve shows what the fingers
  made of it. Only with the filter "Shared, set here".
- Never use the pressure as it comes: a pad's strike is a burst of pressure, and it opened
  the filter or raised the level at the start of every note. A note's pressure counts from
  `PRESS_AFTER` (140 ms) after its start and is followed at a pace (`PRESS_GLIDE`,
  `grainPressTick`); `grainPresses` has the pressure in use, `grainTouches` what came.
- The pressure in use rises slower than it falls (`PRESS_RISE` 320 ms, `PRESS_GLIDE` 90 ms) and
  the filter opens by its square: a pad held with any weight sends most of its range at
  once, and the filter still cut in hard after the wait (user, 2026-12-27).
- "MIDI received" at the foot of the card shows what came in and what was sent on
  (`midiInfo` in `lab-keys.js`), with Copy and Hold: the way to tell what a finger does on a
  controller the code was never tried on.

## The pictures

- The card's picture (`drawGrains`) is `undead-sid`'s grain page's: a bar for each grain, from
  the words `grains_view` fills (start, age, length, number), reported some thirty times a
  second and run on by the clock between.
- Always draw the whole stretch a grain can start in: over the tune the scatter, with the
  Slide reach on top while the slide moves the place; over an instrument the whole note. A
  grain outside the picture was heard and not seen (user, 2026-12-27).
- While grains sound the frame loop runs, and the mix waveform and the spectrum read the
  lab's own analyser. Never let them switch to the keyboard's chip then (`live` is not set
  while grains sound): a note played before can leave an envelope of that chip up, and the
  graphs showed its silence in place of the grains.
- The Waveforms, Registers and Filter cards show the tune at the position, not the grains.

## Checked, and not

- Headless Chrome, the demo tune, with made-up MIDI messages: every mapping above, the
  card's states under fast clicks, each of the 18 instruments' peak (2026-12-27).
- The user on a Push 3 in Firefox on Linux: pads against computer keys, slide as place, the
  picture (2026-12-27).
- Not tried: an MPE controller other than the Push 3, Chrome with real MIDI, a tune with two
  or three chips, Sidplayer music.

## Not built

- The engine's voice masks, pulse width, held arpeggios and shared drive.
- Keeping the card's settings between visits.
- A per-finger filter: the filter is shared by design.
