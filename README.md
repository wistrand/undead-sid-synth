# UndeadSID

A free synthesizer that plays the MOS 6581 and 8580 sound chips of the Commodore 64. It
runs as a VST3 plugin in a DAW, as a standalone program on Linux, and in a web browser.

Try it without installing anything: <https://undead-sid.org/>

Every control explained: <https://undead-sid.org/reference.html>

Status: the plugin has been played in REAPER on Linux and in Ableton Live 12 Beta on
macOS. The macOS build is not notarized by Apple. The Windows build compiles and has
never been run.

Downloads: <https://github.com/wistrand/undead-sid-synth/releases>.
Install steps for each system, with what macOS asks of you for a build Apple has not
notarized, are in [docs/INSTALL.md](docs/INSTALL.md).

The sound comes from [undead-sid](https://github.com/wistrand/undead-sid), a clean-room
model of the SID chip written without reading or running any existing emulator. This
repository adds the instrument around it: the plugin, the interface, the standalone
program, the web page and the packaging.

The goal for the plugin: download one archive, copy one plugin bundle, rescan, and play.
No installer, no account, no sample packs, no internet connection.

## Features

- Three voices and one shared filter per chip, as in the machine, and up to four chips
  per instance for 12 voices, spread over left and right if you like
- Triangle, saw, pulse and noise per voice, with pulse width and ADSR
- Low-pass, band-pass and high-pass filter with cutoff and resonance, per-voice routing
- Vibrato, pulse-width sweep and arpeggio, stepped 50 times per second as on the C64
- Ring modulation and hard sync per voice, with a pitch sweep
- Pitch bend, and a legato switch that ties a note played over a held one
- A tight switch that starts fast notes on time. Off, they can be up to 33 ms late, as on
  the chip
- 6581 or 8580, selectable
- Grains: a note of the patch played as up to 24 grains, each a whole chip, with a page of
  the panel for them and fourteen patches written for it
- Its own pixel-art interface with an oscilloscope, a keyboard and 40 factory patches, and
  a plugin build without it for hosts that show their own controls
- Drop a `.sid` tune on the panel to play its instruments: each one as knob settings you
  can edit, or as the frame-by-frame register program the tune used. Step through the
  file's subsongs and press PLAY to hear the tune itself
- Export the first 1, 3 or 5 minutes of a tune as a MIDI file plus its instruments, from
  the plugin's panel, the web page or the standalone program, to open in a DAW with one
  UndeadSID per track. A REAPER project and an Ableton Live set with every track set up
  can be included
- Sidplayer music (`.mus`) opens as a `.sid` tune does
- The SID Lab, a page of the web site that shows a tune on a timeline: its notes,
  instruments, registers and filter, with an instrument editor, a MIDI keyboard and the
  tune played as grains
- Tools for an AI assistant (an MCP server): ask for a SID song and get it as sound, as a
  piano roll, as a `.sid` file, as one `.sidsong` file to keep and as a REAPER project or
  Live set. Installing it is on the web page (`docs/mcp.html`) and in
  `crates/sid-mcp/README.md`

## Tunes and saved projects

UndeadSID includes no tunes and no patches made from tunes. Patches made by dropping a
`.sid` file are derived from that tune, and the one you have loaded is saved with your DAW
project. The tune itself is not. If the tune is
someone else's work, sharing the project shares data derived from it. The same goes for
an archive exported from a tune. See "Tunes you drop on the panel" in
[docs/INSTALL.md](docs/INSTALL.md).

## Build

Rust and Cargo, with [undead-sid](https://github.com/wistrand/undead-sid) checked out next
to this repository.

```bash
cargo build --release -p sid-vst3        # the plugin
cargo run --release -p sid-standalone    # the standalone program (Linux)
scripts/build-web.sh                     # the web page's wasm, into docs/ (not in the repository: run it before opening a page locally)
scripts/build-demo.sh                    # the web page's demo, into docs/demo/ (needs lame)
scripts/build-shots.sh                   # the web page's pictures of the panel (needs ImageMagick)
scripts/build-mcp.sh                     # the tools for an AI assistant, into dist/mcp/ and docs/ (needs zip)
```

The web page is served from `docs/`. Its demo plays Clean Room, a tune written for the
project by an AI coding agent, beside its export played by the plugin. Its panel is the plugin's own, compiled to
WebAssembly.

## Plan

See [agent_docs/plan.md](agent_docs/plan.md).

## License

Apache License 2.0. See [LICENSE](LICENSE).

VST is a registered trademark of Steinberg Media Technologies GmbH.
