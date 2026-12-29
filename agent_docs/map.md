# UndeadSID: a map of the public repositories

UndeadSID is the Commodore 64's sound chip, the SID, written again as software from its
documented behaviour and from recordings of real chips, with what has been built on it:
a player for C64 music, an instrument for a DAW, a page for looking into tunes, and tools
that let an AI assistant write for the chip.

This page explains how the parts fit together. It starts with the one idea everything
rests on, then says why there are two repositories, goes through each crate and why it
exists, and follows five uses through the code. Lookup tables are at the end.

Written from `undead-sid-synth` on 2026-12-29. This repository's part is kept current
here; `undead-sid`'s part is a snapshot of that day, and its own `CLAUDE.md` wins where
they differ. Only public repositories are on this page: never add another to it.

## Everything is register writes

The SID has 25 registers that a program writes: each voice's pitch, waveform and
envelope, the filter's cutoff, the volume. The sound depends on which values are written
and on which cycle of the machine's clock. A C64 tune is a program that writes them.

`sid-core`, the model of the chip, takes only that as input: a register, a value and
the cycle it arrives on. Three crates produce such writes.

```
     a tune: .sid, .MUS            a key, a MIDI note            one captured sound
              │                             │                             │
              ▼                             ▼                             ▼
┌──────────────────────────┐  ┌──────────────────────────┐  ┌──────────────────────────┐
│ sid-player               │  │ sid-instrument           │  │ sid-grains               │
│ runs the tune's own code │  │ plays notes with a patch │  │ a chip for every grain   │
└─────────────┬────────────┘  └─────────────┬────────────┘  └─────────────┬────────────┘
              │                             │                             │
              └─────────────────────────────┼─────────────────────────────┘
                                            ▼
             ┌─────────────────────────────────────────────────────────────┐
             │ register writes: a register, a value, the cycle it lands on │
             └──────────────────────────────┬──────────────────────────────┘
                                            ▼
            ┌──────────────────────────────────────────────────────────────┐
            │ sid-core: the chip, run cycle by cycle, and the C64's output │
            └───────────────────────────────┬──────────────────────────────┘
                                            ▼
                                         samples
```

- **A tune.** A `.sid` file holds the C64 program that played the music, not a
  recording of it, so `sid-player` runs it on a 6502 of its own and catches what it
  writes to the chip. Music that is notes and not a program (Sidplayer `.MUS`, a `.sidsong`) it plays
  by rule.
- **A played note.** `sid-instrument` takes notes and a patch and writes the registers
  the way a C64 music routine did: a gate, then vibrato, pulse-width sweep and arpeggio
  stepped 50 times a second.
- **Grains.** `sid-grains` keeps the writes of one captured sound and, for every grain,
  starts a whole chip from a point in them.

Consequences:

- A tune, a played note and a grain go through the same chip model, so a correction to
  `sid-core` changes all three.
- Whatever plays can be kept as a list of writes, shown, compared and played again. The
  lab is that list drawn on a timeline. The check against real hardware compares what
  the list sounds like with a recording. A song an assistant writes becomes a real
  `.sid` file by packing its list with a small player.
- The path can be walked backwards. `sid-player`'s extractor watches a tune's writes and
  states them as notes and instruments. The patches of a dropped tune, the MIDI export
  and the lab's piano roll all come from that.

## Two repositories, and why

```
┌─ undead-sid-synth: the instrument ───────────────────────────────────────────────┐
│                                                                                  │
│  ┌─────────────┐ ┌─────────────┐ ┌─────────────┐ ┌─────────────┐ ┌─────────────┐ │
│  │ VST3 plugin │ │ standalone  │ │ web panel   │ │ the lab     │ │ MCP server  │ │
│  └─────────────┘ └─────────────┘ └─────────────┘ └─────────────┘ └─────────────┘ │
└─────────────────────────────────────────┬────────────────────────────────────────┘
                                          │
                                          │ path dependency: ../undead-sid
                                          ▼
┌─ undead-sid: the engine ─────────────────────────────────────────────────────────┐
│                                                                                  │
│    ┌──────────┐ ┌──────┐ ┌─────────────┐ ┌────────────┐ ┌────────┐ ┌─────────┐   │
│    │ SID chip │ │ 6502 │ │ tune player │ │ instrument │ │ grains │ │ formats │   │
│    └──────────┘ └──────┘ └─────────────┘ └────────────┘ └────────┘ └─────────┘   │
└──────────────────────────────────────────────────────────────────────────────────┘
```

`undead-sid` models the chip, the CPU and the running of a tune. It is written
clean-room (no existing emulator is run or read), it is deterministic, it is compared
with recordings of real hardware and never with another emulator, and its lock file
names no external crate. It has no window and no host code. Keeping it that small is
what keeps those four claims quick to check.

`undead-sid-synth` is everything with a host, a window, a page or a package. That needs
a few outside crates (the VST3 bindings, a window), builds for three systems, releases,
and rules about what a saved DAW project may rely on. Kept in one repository with the
chip, those would blur what the chip's claims cover and tie its history to the plugin's
releases.

The dependency runs one way. The synth builds against the engine checked out beside it,
`../undead-sid`. A change to the chip is made there and arrives here with the next
build. From here it is asked for with a hand-over file, never edited.

## The engine, crate by crate

**`sid-core`** is the chip and nothing else: the oscillators, the envelopes, the filter,
and the C64's output path after the chip's pin. Its door is `SidRunner`: writes with
their cycles go in, samples come out, and the same writes always give the same samples.
It knows no notes, no tunes and no files. It can save and restore its whole state, which
is what lets the lab jump into the middle of a tune and lets a grain start anywhere. It
also carries the chip explained as text with examples that its own tests play, which
the MCP server hands to a model.

**`mos6502`** is the C64's processor, needed to run a tune's program.

**`sid-player`** is the rest of the machine around those two, as much of a C64 as a
tune needs: memory, the timers that call the music routine, the trap that catches writes
to the chip. It also holds the extractor, which reads a tune's writes back as notes
(`song`), and writes the result as a MIDI file and a bank of instruments. The two file
formats are defined here. `.sidpatch` is a
bank of instruments, each as the register moves of one note in a form a person can
edit. `.sidsong` is a whole song: notes, their bank, and tracks for instruments other
than the chip. It reads, writes and plays both, and can write a song out as a `.sid`
file with a player of its own inside.

**`sid-instrument`** goes from notes to writes. It decides which of the three voices
takes a note and steps a patch's modulation. A patch can carry a register program in
place of that modulation: what a tune's player did to a voice, frame by frame, replayed
for any note. That is how an instrument taken from a tune keeps its character.

**`sid-grains`** is granular synthesis where a grain is not a slice of audio but a chip
restarted from a saved point of a captured sound, with its pitch or filter changed from
there on. It costs a chip for every grain that sounds, which is why there is a cap on
how many do.

**`specmetric`** measures how far two sounds are apart in a way that forgives level and
tone controls. It is how the chip is held to recordings of real ones.

**`sid-web`** and **`sid-grains-web`** are the engine's own site: a tune player and a
grain experiment, each a thin wasm layer over the crates above. They are not the synth's
pages.

## The synth, crate by crate

The instrument runs in a DAW, in a program of its own, in a browser tab and inside an
assistant's tool, and has to sound the same in each. So it is built once in
`sid-params`, with no host code, and the five programs call it.

```
┌─ undead-sid-synth ──────────────────────────────────────────────────────────────────────────┐
│                                                                                             │
│  ┌───────────────┐ ┌───────────────┐ ┌───────────────┐ ┌───────────────┐ ┌───────────────┐  │
│  │ sid-vst3      │ │ sid-standalone│ │ sid-web       │ │ sid-lab       │ │ sid-mcp       │  │
│  │ the plugin    │ │ the program   │ │ panel, wasm   │ │ lab, wasm     │ │ AI tools      │  │
│  └───────┬───────┘ └───────┬───────┘ └───────┬───────┘ └───────┬───────┘ └───────┬───────┘  │
│          │                 │                 │                 │                 │          │
│          └─────────────────┴─────────────────┼─────────────────┴─────────────────┘          │
│                                              ▼                                              │
│  ┌───────────────────────────────────────────────────────────────────────────────────────┐  │
│  │ sid-params: parameters, patches, chips, player, tune patches, grains, export          │  │
│  └───────────────────────────────────────────┬───────────────────────────────────────────┘  │
└──────────────────────────────────────────────┼──────────────────────────────────────────────┘
                                               │
┌─ undead-sid ─────────────────────────────────┼──────────────────────────────────────────────┐
│                                              │                                              │
│                ┌─────────────────────────────┼─────────────────────────────┐                │
│                ▼                             ▼                             ▼                │
│  ┌───────────────────────────┐ ┌───────────────────────────┐ ┌───────────────────────────┐  │
│  │ sid-instrument            │ │ sid-grains                │ │ sid-player                │  │
│  │ notes to registers        │ │ each grain a chip         │ │ tunes, formats            │  │
│  └─────────────┬─────────────┘ └─────────────┬─────────────┘ └─────┬───────────────┬─────┘  │
│                └──────────────┬──────────────┴─────────────────────┘               │        │
│                               ▼                                                    ▼        │
│  ┌────────────────────────────────────────────────────────┐     ┌────────────────────────┐  │
│  │ sid-core: the chip, its output path, SidRunner         │     │ mos6502: the CPU       │  │
│  └────────────────────────────────────────────────────────┘     └────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────────────────────────────┘
```

**`sid-params`** has the parameter table, where
every setting has an ID; DAW projects and song files store settings by that ID, which
is why a published ID never changes. It has the factory patches, the playing of up to
four chips as one instrument (which chip takes a note, where it sits between left and
right), and `Player`: set values, send notes, take samples. The conversions live here as
well, because every program needs some of them: a tune's instruments into patches, a
patch into a register program, a tune into an export archive, a song into a REAPER
project or a Live set.

**`sid-draw`** and **`sid-editor`** are the panel. It is drawn by the project's own code
into a plain buffer of pixels, with no GUI toolkit, and that is why the same panel
appears pixel for pixel in the plugin's window, in the standalone, in the web page and
in the pictures on the site. `sid-draw` is lines, rectangles and a bitmap font.
`sid-editor` is the panel's layout and what input does to it. The window itself sits
behind a feature, so a browser build and a plugin without an editor leave it out.

```
sid-vst3 (optional)  ────┐
                         │    ┌────────────┐     ┌──────────┐
sid-standalone       ────┼──▶ │ sid-editor │ ──▶ │ sid-draw │
                         │    └────────────┘     └──────────┘
sid-web              ────┘
```

**`sid-vst3`** turns what a host sends into what `sid-params`
takes: events into notes, automation into values, a saved project into state and back.
The rules a host forces live here: nothing on the audio thread allocates or waits, and
the same events give the same audio whatever the block size and whether the window is
open.

**`sid-standalone`** is the program `undead-sid`: the same editor and `Player` with the
sound piped to the system's player, on Linux. It is also where the command-line uses
are: `--export` for a tune, `--mcp` for the tools below.

**`sid-web`** is the editor and the instrument as one wasm file, which the project page
loads twice: once for the panel, once on the audio thread for the sound.

**`sid-lab`** does not play the instrument. It runs a tune once, keeps every register write, and gives the
lab page its views of that list: the notes, the instruments, what the chip was asked to
do and how hard it was driven. It can play from any point by restoring a saved chip
state.

**`sid-mcp`** is the instrument and the chip as tools a language model can call. The
server reads no input and touches no file by itself: it takes one line, returns one
line, and asks whatever runs it for files. That is why the same code runs as wasm under
Node, which is the download, and inside the standalone.

What the figure leaves out, so that no line crosses another: `sid-lab`, `sid-mcp` and
`sid-standalone` also use `sid-core` and `sid-player` directly, `sid-vst3` and
`sid-standalone` use `sid-instrument`, `sid-lab` uses `sid-grains`, `sid-mcp` draws its
pictures with `sid-draw`, and `sid-standalone` contains `sid-mcp`.

## Five uses, followed through the code

### A key is pressed in a DAW

1. The host gives `sid-vst3` a note with its place in the block of audio.
2. `sid_params::chips` chooses the chip that takes it, when the instrument has more
   than one.
3. That chip's `sid-instrument` chooses a voice and schedules the writes: waveform,
   envelope, gate, and then the patch's modulation every 50th of a second.
4. `sid-core` runs the chip to the end of the block and fills the host's buffer.

With the grains switched on, one note of the patch has been captured beforehand, off
the audio thread, and the key starts grains from that capture.

### A .sid file is dropped on the panel

1. `sid-editor` takes the file and `sid_params::tune` feeds it to `sid-player`'s
   extractor a piece at a time, so the window keeps answering.
2. The extractor runs the tune's code, watches the registers and says which
   instruments it found and which note used which.
3. Each instrument becomes a patch in two forms at once: knob values, as near as the
   panel's settings come to it, and a register program, what the tune did frame by
   frame. A switch on the panel chooses between them.
4. The program is not a parameter, so it travels beside them: from the editor through
   a slot to the audio side and into `sid-instrument`. The project saves the program.
   The tune is never saved.

### A tune is opened in the lab

1. `sid-lab` runs the tune once with `sid-player` and keeps every write with its cycle,
   and the chip's whole state every tenth of a second.
2. The page draws that list: the notes the extractor found, each register over time,
   what the player cost the CPU, and findings in sentences.
3. Playing from a point restores the nearest saved state and feeds the writes from
   there to a chip on the audio thread. Two chips take turns, so a jump has no gap.
4. Muting, transposing and holding a register change the writes on their way to the
   chip. The recording stays as it was.

### An assistant is asked for a song

1. The assistant's program starts the server and lists its tools. The model reads the
   guide, which the server itself serves.
2. The model writes the song as JSON, with chips, sounds and tracks of notes, and
   calls `render_song`.
3. `sid-mcp` makes a `.sidsong` of it, counts that out into register writes and plays
   them on `sid-core`. Tracks meant for the whole synth are played by `Player`.
4. The answer is a WAV file, a picture of the notes and figures for the levels, since
   the model cannot hear. The song is kept as one `.sidsong` file to go on from.
5. `write_sid` packs the chip's part with a small player into a real `.sid` file, and
   `write_project` writes a REAPER project or a Live set.

### A tune is exported for a DAW

1. The extractor gives the tune as notes and instruments, as for a dropped file.
2. `sid_params::export` writes the notes as MIDI, the instruments as a bank and a
   description of both into one archive.
3. On request it adds a REAPER project or a Live set: one UndeadSID on each track,
   already holding that track's instrument.

## Which one to use

| To                                        | Use                                   | How                                                              |
|-------------------------------------------|---------------------------------------|------------------------------------------------------------------|
| play the chip in a DAW                    | the VST3 plugin                       | a release of `undead-sid-synth`, then `docs/INSTALL.md`          |
| try it without installing anything        | the panel on the project page         | `undead-sid.org`                                                 |
| play it without a DAW, on Linux           | the standalone                        | `cargo run --release -p sid-standalone`                          |
| see what a tune does to the chip          | the lab                               | `undead-sid.org/lab.html`, open a `.sid` file                    |
| take a tune into a DAW                    | the export                            | EXPORT on the panel or the page, or `undead-sid --export OUT.zip --sid TUNE.sid` |
| have an AI assistant write a song         | the MCP server                        | `undead-sid.org/mcp.html`                                        |
| turn a `.sid` file into a WAV file        | `sid2wav` in `undead-sid`             | `sid2wav tune.sid out.wav`                                       |
| listen in a terminal                      | `sidterm` in `undead-sid`             | `sidterm tune.sid`                                               |
| use the chip in a program of your own     | `sid-core`                            | `SidRunner`, or its wasm build (`scripts/build-sid-wasm.sh`)     |
| play notes on it from your own code       | `sid-instrument`                      | `Instrument` and `Patch`                                         |
| read or write the two formats             | `sid-player`                          | `bank` and `sidsong`; the specs are `docs/sidpatch.md` and `docs/sidsong.md` there |
| compare the chip with real hardware       | the harness in `undead-sid`           | `scripts/soasc-harness.sh`                                       |

## The files

From top to bottom they get further from the C64 and easier to change. A `.sid` file
can only be run, a `.regstream` can be looked at, and from `.sidpatch` on a person or a
program can edit them.

| File               | What it is                                                          | Written by                                  | Read by                                    |
|--------------------|---------------------------------------------------------------------|---------------------------------------------|--------------------------------------------|
| `.sid`             | a C64 program that plays music, with a header                       | composers; `sid-player` from a song          | `sid-player`                               |
| `.MUS`             | Sidplayer music: notes and commands                                 | Sidplayer's users                            | `sid-player`, by measured rule             |
| `.regstream`       | a tune after it was run: register writes with their cycles          | `undead-sid`'s `psid_trace`                  | `sid-core`'s tools and tests               |
| `.sidpatch`        | a bank of instruments, each one note's register moves, as JSON      | the extractor, the lab's instrument editor   | the plugin (dropped on it), `sid-player`   |
| `.mid`             | an exported tune's notes                                            | the export                                   | any DAW                                    |
| `.sidsong`         | a whole song as JSON: notes, bank, tracks for other instruments     | the MCP server, `undead-sid`'s `export_song` | the lab, the engine's player, the MCP server |
| the export archive | MIDI, bank and description, with a REAPER project or Live set if asked | the export                                | a DAW                                      |
| the plugin's state | settings by parameter ID, then tagged sections, a register program among them | the DAW, when it saves a project    | `sid-vst3`                                 |

`undead-sid` owns `.sidpatch`, `.sidsong` and `.regstream`. `undead-sid-synth` owns the
plugin's state, the register program's bytes, and what a synth track's sound holds
inside a `.sidsong` (`docs/sidsong-sound.md`).

## Where a change goes

| To change                                      | Go to                                               | Then                                                          |
|------------------------------------------------|-----------------------------------------------------|---------------------------------------------------------------|
| how the chip sounds                            | `sid-core`, in `undead-sid`, by hand-over            | everything here rebuilds against it; the pages' wasm too      |
| how a tune is run, or read as notes            | `sid-player`, in `undead-sid`, by hand-over          | the same                                                      |
| what a note does to the voices                 | `sid-instrument`, in `undead-sid`, by hand-over      | the same                                                      |
| a setting or a factory patch                   | `sid-params` (`params.rs`, `patches.rs`)             | never change a published ID; `docs/reference.html` is held to the table by a test |
| how the panel looks or answers                 | `sid-editor` (`panel.rs`, `ui.rs`), `sid-draw`       | `scripts/build-web.sh`, `scripts/build-shots.sh`              |
| how the plugin talks to a host                 | `sid-vst3`                                          | the validator, and a try in a DAW                             |
| the lab                                        | `sid-lab` and `docs/lab*.js`                        | `scripts/build-web.sh`                                        |
| what an assistant can ask for                  | `sid-mcp` and its guide                             | `scripts/build-mcp.sh`; keep `docs/mcp.html` and its README in step |
| a file format                                  | the spec in `undead-sid`'s `docs/`, by hand-over     | readers on both sides                                         |

## Every crate

| Crate            | Repository         | What it is                                   | Needs                                                      | Built into                                     |
|------------------|--------------------|----------------------------------------------|------------------------------------------------------------|------------------------------------------------|
| `sid-core`       | `undead-sid`       | the chip                                     | nothing                                                    | everything                                     |
| `mos6502`        | `undead-sid`       | the CPU                                      | nothing                                                    | `sid-player`                                   |
| `sid-player`     | `undead-sid`       | tunes run and read; the formats              | `mos6502`, `sid-core`                                      | `sid2wav`, `sidterm`, the tools; the synth     |
| `sid-instrument` | `undead-sid`       | notes to writes                              | `sid-core`                                                 | the synth                                      |
| `sid-grains`     | `undead-sid`       | grains, each a chip                          | `sid-core`                                                 | the synth, the engine's grain page             |
| `specmetric`     | `undead-sid`       | a distance between two sounds                | nothing                                                    | the engine's tests and harness                 |
| `sid-web`        | `undead-sid`       | the engine's web player                      | `sid-core`, `sid-player`                                   | `docs/sid_web.wasm` there                      |
| `sid-grains-web` | `undead-sid`       | the engine's grain page                      | `sid-grains`, `sid-player`, `sid-core`                     | `docs/sid_grains.wasm` there                   |
| `sid-params`     | `undead-sid-synth` | the instrument without a host                | `sid-core`, `sid-instrument`, `sid-grains`; optional `sid-player`, `sid-editor` | every program here       |
| `sid-draw`       | `undead-sid-synth` | pixels and a font                            | nothing                                                    | `sid-editor`, `sid-mcp`                        |
| `sid-editor`     | `undead-sid-synth` | the panel and its input                      | `sid-draw`; outside crates for the window                  | the plugin, the standalone, the web panel      |
| `sid-vst3`       | `undead-sid-synth` | the plugin                                   | `sid-params`, `sid-instrument`, optional `sid-editor`; the `vst3` crate | `UndeadSID.vst3`                  |
| `sid-standalone` | `undead-sid-synth` | the program `undead-sid`                     | `sid-editor`, `sid-params`, `sid-instrument`, `sid-mcp`, `sid-core`, `sid-player`, `specmetric` | `target/release/undead-sid` |
| `sid-web`        | `undead-sid-synth` | the panel and instrument for the page        | `sid-editor`, `sid-params`                                 | `docs/undead_sid.wasm`                         |
| `sid-lab`        | `undead-sid-synth` | a tune taken apart, for the lab page         | `sid-params`, `sid-core`, `sid-player`, `sid-grains`       | `docs/sid_lab.wasm`, the `activity` program    |
| `sid-mcp`        | `undead-sid-synth` | tools for an AI assistant                    | `sid-params`, `sid-draw`, `sid-core`, `sid-player`         | `UndeadSID.mcpb`, `UndeadSID-MCP.zip`, `undead-sid --mcp` |

Two crates share the name `sid-web`, one in each repository. They are different things.
