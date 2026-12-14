# UndeadSID

A free VST3 instrument that plays the MOS 6581 and 8580 sound chips of the Commodore 64.

Status: early development. The plugin plays the chip and has its own pixel-art interface with
an oscilloscope, a keyboard and factory patches. It has only been tested in REAPER on Linux, and
there is nothing to download yet.

The sound comes from [undead-sid](https://github.com/wistrand/undead-sid), a clean-room
model of the SID chip written without reading or running any existing emulator. This
repository adds what a DAW needs around it: the plugin wrapper, the interface, and packaged
builds for Windows, macOS and Linux.

The goal: download one archive, copy one plugin bundle, rescan, and play. No installer, no
account, no sample packs, no internet connection.

## Planned features

- One chip per instance: three voices and one shared filter
- Triangle, saw, pulse and noise per voice, with pulse width and ADSR
- Low-pass, band-pass and high-pass filter with cutoff and resonance, per-voice routing
- Vibrato, pulse-width sweep and arpeggio, stepped 50 times a second as on the C64
- Pitch bend, and a legato switch that ties a note played over a held one
- Drop a `.sid` tune on the panel to play its instruments: each one as knob settings you
  can edit, or as the frame-by-frame register program the tune used
- Export a tune as a MIDI file plus its instruments, from the web page or the standalone
  program, to open in a DAW with one UndeadSID per track
- 6581 or 8580, selectable
- Its own pixel-art interface, and a build without it for hosts that show their own controls

## Tunes and saved projects

UndeadSID includes no tunes and no patches made from tunes. Patches made by dropping a
`.sid` file are derived from that tune and are saved with your DAW project. If the tune is
someone else's work, sharing the project shares data derived from it. The same goes for
an archive exported from a tune. See "Tunes you drop
on the panel" in [docs/INSTALL.md](docs/INSTALL.md).

## Web page

<https://wistrand.github.io/undead-sid-synth/>, built from `docs/`. The panel on that page is the plugin's own, compiled to WebAssembly. It can be played there without installing anything, takes a `.sid` tune by drop or by the Import SID button, and exports it as MIDI plus instruments.

## Plan

See [agent_docs/plan.md](agent_docs/plan.md).

## License

Apache License 2.0. See [LICENSE](LICENSE).

VST is a registered trademark of Steinberg Media Technologies GmbH.
