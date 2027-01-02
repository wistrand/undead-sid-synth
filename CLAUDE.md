Guidance for agents working in this repo. Read this first, then the relevant file in
`agent_docs/`.

## What this is

UndeadSID, a VST3 instrument plugin that plays the SID chip model from the sibling
repository `undead-sid` (https://github.com/wistrand/undead-sid). This repository is
`undead-sid-synth` (renamed from `undead-sid-vst3` on 2026-12-14; a local checkout may
still have the old folder name). It holds the host wrapper, the pixel editor, the
standalone, the web page, the tune export and the packaging. The chip, the 6502 core and the player
stay in `undead-sid` and are used as a pinned git dependency.

Status: milestones 1 to 4 in progress, tested in REAPER on Linux x64 (the grains page there on 2026-12-27) and in Ableton Live 12
Beta on macOS. Windows is untested. v2027.1.1 is published as a pre-release (2027-01-02; before it v2026.12.6, v2026.12.5, v2026.12.4, v2026.12.3, v2026.12.2, v2026.12.1 and v0.1.0), so
the invariants below about published builds are in force. `sid-vst3`
plays one to four chips through `sid-instrument` with host parameters and saves its settings in the
project. The editor has every control (legato and tight timing switches among them), a live monitor, a keyboard,
factory patches and a resizable window. A dropped `.sid` file or `.sidpatch` bank gives its instruments as
patches, each with a register program that the project saves with a label naming it; the tune itself is never saved. The panel steps through a
file's subsongs and plays the tune itself (PLAY), rendered by the editor and mixed in by the audio side. The
plugin's panel, the standalone and the web page export a tune (1, 3 or 5 minutes) as MIDI plus its instruments.
The stepper, PLAY, the label, the export lengths, the packed Live set, ring, sync and the pitch sweep, and tight timing are new in v2026.12.1. The back of the panel (a click on the logo turns it over and shows the chip's registers at work) is new in v2026.12.2. Program format 4, the chip chosen by a loaded tune, the rights notice in every exported file and much faster loading are new in v2026.12.3. The lab's instrument editor, its MIDI keyboard with Ableton Push pads, folder browsing and findings are new in v2026.12.4. Tunes for two or three SID chips (all chips in PLAY and the lab, an export with a track for each chip and instrument, the lab's SID 1, 2 and 3) are new in v2026.12.5. Grains (the lab's Grains card and, in the plugin, the instrument as grains with a panel page of its own: `sid_params::grains`, `crates/sid-vst3/src/grains.rs`, the page in `sid-editor`'s `panel.rs`), Sidplayer music, `.sidpatch` banks as JSON, FINE and STACK are new in v2026.12.6. The chip fitted again to recordings, a `.sidsong` song in the lab, WIDE for the grains, ARP MINOR as the patch a new instance opens with, the arrow keys through the patches and the lab's "From the song" are new in v2027.1.1, which also opens tunes written in BASIC (`undead-sid`'s BASIC host; not in its notes). What the next release adds is in `.github/release-notes/next.md` (the lab's timeline as a staff and as a tracker's rows). It needs the sibling checkout at
`../undead-sid` to build, at `4570deb` or later (v2027.1.1 was built against `8f299ad`, which has `Tune::Basic`; the grains' `spread` over left and right; `SidSong::tracks`, `mix`, `tempo` and `without_tracks`; a song in the `.sidsong` format with patterns and with tracks that an instrument plays, its player `songplay` and its `.sid` writer `songsid`, the chip's guide `sid_core::guide`; sawtooth with triangle fitted to recordings too; a note on the 8580 starts with a noise register that can sound; a tune's reads of the chip answer as the chip its header names; combined waveforms fitted to recordings in `sid-core`; an idle `Instrument` sleeps, `is_asleep`; `sid_player::bank`, `Song::programs`, `Song::filter`, `Song::too_many_notes`, `Program`'s envelope, cutoff and chord tables, `Tune::Mus` and `sid_player::mus_host` for Sidplayer music, its `join` and `length_cycles`, the `sid-grains` crate with `Engine::note_position`, `Settings::bounds` and a note as a burst (`burst`, `strum`, `release`, `damp`), `sid-instrument`'s `Patch::stack` and `VoicePatch::fine`; temporary path dependency, see the
plan).

```
DAW host -> sid-vst3 (events, automation, state) -> sid_params::chips (which chip takes a note, stereo mix)
         -> sid-instrument, one per chip (notes to register writes)
         -> sid-core (chip + C64 output path) -> audio buffer
sid-editor (window, input) -> sid-draw (pixels)        # optional, feature `gui`
sid-standalone: the same editor and instrument without a host, audio piped to a player
sid-web: the same again as wasm for the web page (docs/player.js, docs/player-worklet.js)
sid-lab: wasm for the lab page (docs/lab.html), a tune as a recording to look into; over sid-core, sid-player and sid-params
sid-params: parameters, factory patches, tune patches and a host-free player, shared by all three
a .sid file dropped on the panel -> sid-player (extractor) -> knob values + a register program
  the program is not a parameter: editor -> program::Slot -> processor -> sid-instrument
```

## Layout

| Path                     | Role                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
|--------------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `agent_docs/`            | the plan, the dependency record and the gotchas (linked below)                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `crates/sid-vst3/`       | the plugin module: factory, processor, controller, parameters                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `crates/sid-draw/`       | software drawing into a caller-owned pixel buffer, bitmap font                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `crates/sid-params/`     | parameter table, factory patches, `chips` (up to four chips played as one instrument, in stereo), `Player`, `tune` (a `.sid` file's or a `.sidpatch` bank's instruments as patches), `program` (program bytes and the slot to the audio thread), `songfile` (a `.sidsong` song for those who play it: its register writes call by call, its tracks for the whole synth as sound, and the song as a REAPER project or Live set), `zip` (an uncompressed archive writer), `deflate` (a small packer, for the Live set), `grains` (the instrument as grains: one captured note of the patch and the engine that plays it), `export` (a tune as MIDI, bank and description in one archive), `reaper` (that export as a REAPER project), `ableton` (that export as an Ableton Live set) |
| `crates/sid-editor/`     | the panel, its back (`panel/back.rs`), its input logic (`ui.rs`: drag, keys, file drop, program switch, the turn) and, behind feature `window`, its window                                                                                                                                                                                                                                                                                                                                        |
| `crates/sid-web/`        | the `ui_*`, `synth_*` and `export_*` wasm exports for the web page                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `crates/sid-lab/`        | the lab page's wasm: a tune's register writes (`trace`), what those say about it (`findings`), how it drives the chip, for the Chip activity card (`activity`, and `src/bin/activity.rs`, which measures a collection for it), its notes as JSON (`notes`), its instruments as the synth plays them, for the keyboard and the instrument editor (`keys`), what an instrument does that its patch cannot hold (`moves`), saved chip states (`state`), two chips that play from any point (`play`) and the tune as grains (`grains`)                                                                                                                               |
| `crates/sid-mcp/`        | the tools for an AI assistant (the MCP server, given out from `docs/mcp.html`): the server without stdin, stdout or files of its own (`lib.rs`), a song as a model writes it and as the `.sidsong` file it is kept as, with the written song inside (`song.rs`), register writes on the bare chip as sound, numbers and a picture (`probe.rs`), the guide it serves, `undead-sid-mcp.mjs`, which runs it as wasm under Node, `tests/server.rs`, which talks to it as a client does, `manifest.json` for the Claude Desktop bundle and `README.md`, how to install it |
| `crates/sid-standalone/` | `undead-sid`: the editor as its own program (Linux, piped audio), the tune-patch check tool and `--export`                                                                                                                                                                                                                                                                                                                                                                                        |
| `scripts/`               | user-run packaging per platform and the dependency listing; `.github/workflows/` runs the macOS and Windows ones on GitHub runners, started by hand, `pages.yml` tests, builds what the web page needs (its wasm, the MCP server's downloads) and publishes `docs/` as the site on every push to main (a push that changes nothing they are built from reuses the last build's files and skips tests and compiling: keep the cache key in the workflow right), `tests.yml` runs the tests and the VST 3 validator on all three, and `release.yml` runs those and then builds all three into a draft release when a version tag is pushed                                                                                                                                                                    |
| `docs/INSTALL.md`        | the user install guide shipped in every archive                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `docs/` (the rest)       | the project web page with the live panel, `reference.html`, every control explained (a test checks its parameter tables), `mcp.html`, the tools for an AI assistant and how to install them (keep it in step with `crates/sid-mcp/README.md`), `sidsong-sound.md`, what a `.sidsong` file's track for this synth holds as its sound (the settings by parameter ID; a test checks its table), `grains.html`, the grains explained with the instrument and a melody (`grains.js`, `grains-worklet.js`), and `activity.html`, how the lab's activity score is worked out (its table is written from `lab-activity.js`); `demo/`, `lab.png` and the pages' pictures are committed build products; `undead_sid.wasm`, `sid_lab.wasm`, `UndeadSID.mcpb` and `UndeadSID-MCP.zip` are built and not committed (ignored; `.github/workflows/pages.yml` builds them into the site)                                                                                                                                                                                                                                                                                               |

## Commands

The packaging, listing, validator and release scripts are user-run.

```bash
cargo build --release -p sid-vst3                        # with the editor (feature gui, default)
cargo build --release -p sid-vst3 --no-default-features  # host-generic controls only
cargo run --release -p sid-standalone                    # the standalone player (Linux)
cargo run --release -p sid-standalone -- --mcp [FOLDER]  # the instrument as tools for a model (MCP on stdin and stdout: sounds, whole songs as WAV, every song as one .sidsong file, a song for one to three chips as a .sid file, a song as a REAPER project or Live set, and the chip explained with register writes played as sound, numbers and a picture), written files go to FOLDER, or without one to a folder for the run in the machine's temporary place; see the plan
cargo run --release -p sid-standalone -- --export OUT.zip --sid TUNE.sid   # a tune as MIDI plus instruments (--reaper adds a REAPER project, --ableton a Live set, --samples its sampled sound, --reference the tune's own sound, --replay the notes as the plugin plays them); never commit the result
scripts/package-linux.sh                                 # dist/UndeadSID-Linux-x64.tar.gz
scripts/package-macos.sh                                 # on macOS, universal, ad-hoc signed
scripts/package-windows.ps1                              # on Windows x64
scripts/build-web.sh                                     # sid-web -> docs/undead_sid.wasm, sid-lab -> docs/sid_lab.wasm, neither in the repository (`pages.yml` builds them for the site); run it once in a new checkout and after any panel, parameter, patch, lab, extractor or chip change, or the local pages are missing or old
scripts/build-mcp.sh                                     # the tools for an AI assistant as a Node program (sid-mcp as wasm): dist/mcp/ (`node dist/mcp/undead-sid-mcp.mjs [FOLDER]`), and what the page gives out, docs/UndeadSID.mcpb (a bundle for Claude Desktop) and docs/UndeadSID-MCP.zip (the two files for an install by hand), neither in the repository (`pages.yml` builds them for the site); needs zip; installing either is in `crates/sid-mcp/README.md`
scripts/build-demo.sh                                    # docs/demo/: clean_room.sid, its sound, the export's sound and the export; needs lame; rerun after an extractor, instrument or export change
cargo run --release -p sid-lab --bin activity -- C64MUSIC docs --raw target/activity.tsv   # docs/lab-activity.js and docs/activity.html's tables and charts from a local HVSC, each tune's figures in target/activity.tsv (never commit it); user-run, about 25 minutes; rerun after a change to what activity.rs counts; add `--from-raw target/activity.tsv` to remake the pages in a second when only the sums or drawings change
scripts/build-shots.sh                                   # the page's panel pictures, docs/screenshot.png and docs/panel-*.png (the grains page among them), `docs/mcp-*.png` (the AI tools page's pictures, drawn by the server from its tests' song) and the bundle's icon; needs ImageMagick; rerun after a panel change
scripts/install-desktop.sh                               # a desktop entry and icon for the standalone, for this user (GNOME takes a window's icon from the entry); `--remove` takes them away; user-run
scripts/dep-review.sh [--editor]                         # crates and licenses per target
scripts/validate.sh dist/linux/UndeadSID.vst3            # Steinberg's VST 3 validator on a packaged plugin; downloads and builds it the first time
scripts/release.sh [--check]                             # a release: tests, version, notes, commit, tag, push; GitHub then tests and builds the draft
scripts/release.sh --publish                             # after the draft's archives were tried: adds where, publishes
```

## Docs

- [agent_docs/plan.md](agent_docs/plan.md): what is still open: the five milestones' checklists and pass criteria, the planned macOS sound for the standalone, the tools for an AI assistant (the MCP server: what was tried, decided and built day by day, and what is open), open questions. Read "Open questions" before starting a milestone.
- [agent_docs/architecture-plugin.md](agent_docs/architecture-plugin.md): the crates, the dependency on `undead-sid` and the budget, build options, the instrument's features (modulation, ring and sync, tight timing, legato, more chips, factory patches), the releases so far. Read before touching `sid-vst3`, `sid-params` or `chips`.
- [agent_docs/architecture-editor.md](agent_docs/architecture-editor.md): the panel's regions and input, the back of the panel, and where it runs: the plugin's window, the standalone, the project page, the reference page and the demo. Read before touching `sid-editor`, `sid-draw` or `sid-web`.
- [agent_docs/architecture-tune-patches.md](agent_docs/architecture-tune-patches.md): how a dropped tune or patch bank becomes patches, what a register program is and how it reaches the chip, what the project saves. Read before touching `sid_params::tune`, `sid_params::program`, the `PROG` state section or the PROGRAM switch.
- [agent_docs/plan-song-export.md](agent_docs/plan-song-export.md): exporting a tune as MIDI plus its instruments, the plugin's part: bank loading, the package, the standalone's `--export`, the page's export button, the panel's EXPORT button, the optional REAPER project, Live set and samples file are built; the DAW workflow and program change are not. The song and MIDI layout are owned by `undead-sid`'s plan of the same name.
- [agent_docs/architecture-lab.md](agent_docs/architecture-lab.md): the lab page: recording, playing from any point, the timeline (its notes as a roll, a staff or a tracker's rows), held registers, folders and search, findings, the page's rules. Read before touching `sid-lab` or `docs/lab*.js`.
- [agent_docs/architecture-lab-keyboard.md](agent_docs/architecture-lab-keyboard.md): the lab's Keyboard card, Web MIDI and the Ableton Push: pads, buttons, lights, pressure and bend, the echo guard. Read before touching `docs/lab-keys.js`.
- [agent_docs/architecture-lab-grains.md](agent_docs/architecture-lab-grains.md): the lab's Grains card: a tune or one of its instruments as grains, the shared filter, notes from the keyboard, MIDI and MPE. Read before touching `grains.rs`, the worklet's grains or the card.
- [agent_docs/architecture-lab-activity.md](agent_docs/architecture-lab-activity.md): the Chip activity card, its score, the collection statistics and the `activity` program that makes them. Read before touching `activity.rs`, `docs/lab-activity.js` or `docs/activity.html`.
- [agent_docs/architecture-lab-editor.md](agent_docs/architecture-lab-editor.md): the lab's instrument editor: a tune's instrument as its patch line, edited in a window with drawings, played on the lab's keyboard and saved as a `.sidpatch` bank, and heard in the song, built; table editing is not.
- [agent_docs/dependencies.md](agent_docs/dependencies.md): every linked crate with version, license and cost, and the licensing rules. Read "Licensing" before adding any dependency; update it with any `Cargo.toml` or `Cargo.lock` change.
- [agent_docs/gotchas.md](agent_docs/gotchas.md): licensing, dependency and VST3 module traps, and the macOS release decision. Skim before touching `Cargo.toml` or the entry points.
- [agent_docs/map.md](agent_docs/map.md): how the two public repositories fit together, `undead-sid` and this one: the idea everything rests on (all sound is register writes into one chip model), why there are two repositories, each crate and why it exists, five uses followed through the code, which program to use for what, the file formats, and where a change goes. Read when a task touches `undead-sid`, when you cannot place a crate, or to explain the project to someone. Update it when a crate, a program or a dependency between crates is added or removed here. Never name a repository there that is not public.

## Related repositories

| Repository   | Provides                                                             | Entry point     |
|--------------|----------------------------------------------------------------------|-----------------|
| `undead-sid` | `sid-core` (chip), `sid-player` (tunes, extractor), `sid-instrument` | its `CLAUDE.md` |

`undead-sid` owns the clean-room rules, the chip's determinism rule, and the `SidRunner`
and snapshot contracts. They are not restated here: read its `CLAUDE.md` "Invariants"
before changing how this plugin calls the chip, and tell the user before asking for a
change to those contracts.

## Invariants

- Never run or read any existing SID emulator, here either. The clean-room rules of
  `undead-sid` apply to everything that links its code.
- Never add an external crate beyond the plan's dependency budget without the user. Every
  dependency is reviewed for license and transitive tree before it is adopted.
- Never use a GPL dependency. The license is Apache-2.0 (`LICENSE`).
- Never allocate, lock or touch files on the audio thread. The one exception is the grains' capture in a block the host renders offline (`Processor::capture_here`).
- Never change a plugin ID, a parameter ID or the meaning of a saved patch version once a
  build has been published. DAW projects depend on them. A parameter ID is also what a `.sidsong` file holds a synth track's sound by (`docs/sidsong-sound.md`).
- Always keep the saved state extensible: parameters by ID, anything else as a tagged,
  length-prefixed section after them (`crates/sid-vst3/src/state.rs`). Never write a
  reader that rejects what it does not know inside a version it accepts.
- Identical events and automation always produce identical audio, whatever the buffer
  size and whether the editor is open, closed or compiled out. The one exception is the
  tune the editor's PLAY button plays, which exists only while the window is open and the
  user pressed it.
- Never run a tune's code on the audio thread: it allocates. The editor renders PLAY's
  sound and the audio side only mixes it.
- Never bundle tunes, recordings or tune-derived patches. Factory patches are written for
  this project. The one exception is the page's demo, `docs/demo/`, made by
  `scripts/build-demo.sh` from `clean_room.sid`, a tune written for `undead-sid` (user,
  2026-12-14), and `kite_circuit.sid` (user, 2026-12-16) and `neon_drift.sid` (user, 2026-12-28), the
  other tunes written for `undead-sid`, for the lab page. Never add another tune to it without the user.
- Never change the meaning of a saved program format (`sid_params::program`) once a build
  has been published. Formats 1 to 4 are fixed.
- Always version releases by calendar: `YYYY.M.N`, N counting the releases of that month from 1, without leading
  zeros. The version says nothing about compatibility; the saved state's own rules do.

## Conventions

- Rust only, except the web pages' glue (`docs/player.js`, `docs/player-worklet.js`, `docs/grains.js`, `docs/grains-worklet.js`, `docs/lab*.js`, `docs/theme.js`) and the MCP spike's Node launcher (`crates/sid-mcp/undead-sid-mcp.mjs`; user, 2026-12-29). No build step beyond Cargo, the packaging scripts, `scripts/build-web.sh`, `scripts/build-mcp.sh`, `scripts/build-demo.sh` and `scripts/build-shots.sh`.
- Never run tests, formatters or installers unless the user asks. Scripts that download or
  need platform tools are user-run.
- Verify headless where possible: render through the instrument and assert on samples.
  Host behavior is verified in a real DAW and recorded with the versions tested.
- Mark a platform experimental until its downloaded archive has been tested as a user
  would install it.

## Releases

- Always add a line to `.github/release-notes/next.md` with a change that users notice, one
  line per item, starting with `- `. It is published as it stands: keep it minimal.
- Never write a version number into `docs/index.html`, `docs/reference.html` or `docs/lab.html` for something
  not released yet. Put the sentence between a `<!-- unreleased -->` line and a
  `<!-- /unreleased -->` line: `scripts/release.sh` takes it out.
- Never run `scripts/release.sh` as an agent: it commits, tags, pushes and publishes.
- Never claim a host in the notes: `--publish` asks the user where the draft was tried.
- Always try the draft's archives in a DAW before publishing. A version that was never
  published is made again under the same number by running the script again.

## Documentation Style

- Markdown links for docs an agent should follow, backticks for source paths and code.
  Align table columns.
- No AI-isms, no em dashes, no emojis. State the point directly.
- Concise; add only what cannot be inferred from the code, and the why.
- State each rule on its own line as always/never.
- Mark inferred claims and open questions.
- Keep this file the routing entry point; subsystem detail goes in `agent_docs/`.
- When the plan's milestones land, promote the built parts into `architecture*.md` and
  trim the plan.
