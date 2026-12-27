# Architecture: the panel, the standalone and the web page

The pixel editor: its regions and controls, how it takes input, and the three places it runs
(the plugin's window, the standalone `undead-sid` program, the project page), with the
reference page and the page's demo. What the instrument does is in
[architecture-plugin.md](architecture-plugin.md).


Use the UNDEAD SID concept as a single panel: 3:2 as first planned, 480x422 since the keyboard strip was added. Draw crisp, stepped edges and bitmap labels in the dark color scale of `undead-sid/docs/style.css` (first planned as cream on charcoal with lavender borders). Pair each voice color with a persistent number so the panel remains readable without color cues.

| Region | Controls and behavior |
| --- | --- |
| Header | The undead-sid logo (`docs/logo.svg` in `undead-sid`, redrawn on a 30x30 pixel grid; user, 2026-12-12, replacing the planned pixel skull), UNDEAD SID wordmark in the dark color scale of `undead-sid/docs/style.css` (user, 2026-12-12, replacing cream on charcoal), 6581 or 8580 selector, the chip count (X1 to X4), master level, and the PAL timing label in the subtitle |
| Monitor | Mixed output waveform (the mean of left and right) on a dotted grid and three envelope activity bars labeled V1, V2 and V3, each the highest level of that voice row among the chips |
| Voice rows | Orange V1, green V2 and blue V3 (the scale's `--v1` to `--v3`; first planned as mint, peach and lavender). Each row selects triangle, saw, pulse or noise and sets tuning, pulse width, attack, decay, sustain and release. Dim width unless pulse is selected. |
| Shared filter | Cutoff, resonance and low-pass, band-pass and high-pass switches for the shared SID filter |
| Footer | Previous and next factory patch, patch name, edited indicator, the WIDE bar (chip spread) and the TIGHT and LEGATO switches. Show the current parameter value while editing. |

**Proposed voice behavior.** One chip provides three voices and one filter. Start with matching settings for chords. Each row edits a specific physical voice, so successive notes can sound different after editing. Allocate the lowest free voice first and steal the oldest held note when all are busy. Show which row received each note. Store all three rows in each patch.

**On-screen keyboard (user, 2026-12-12).** A strip of keys, C1 to C8, under the filter row, making the panel 480x422. Click or slide to play one note at a time; keys light in the color of the voice playing them, for host notes too. Key presses travel as a bit mask in the monitor link and are played at block starts, so they need the same-process link the monitor needs.

**Standalone player (user, 2026-12-12).** `crates/sid-standalone` builds `undead-sid`: the same editor in a window of its own, with a synth thread that reads the editor's values and keyboards as the plugin's processor does. It adds no dependency: audio is piped as raw float samples (two channels since 2026-12-14) to `pw-cat`, `pacat` or `aplay`, whichever exists. So it is Linux-only, has no MIDI input, does not save its settings, is paced by the program's clock instead of the sound card's (drift can click after a long time), and its delay is set by the player program. It started and ran for 3 s on Linux x64; nobody has played it yet. A real audio and MIDI backend (for example `cpal` and `midir`) would be new dependencies and would bring Windows and macOS: undecided, needs the user. It is not in any packaging script.

**Web page player (user, 2026-12-13).** The panel on the project page is the real one. `crates/sid-web` compiles the editor and the instrument to one wasm module (147 kB, no imports, no `wasm-bindgen`) that the page instantiates twice: on the main thread for the panel (`ui_*`), on the audio thread for the instrument (`synth_*`). The two share no memory, because that needs cross-origin isolation headers GitHub Pages cannot send, so `docs/player.js` copies parameter values and held keys one way and samples and envelope levels the other. To make this possible the editor's input logic moved from `window.rs` to `ui.rs` (no window, no clock), the window became the default feature `window` of `sid-editor`, and the parameter and patch tables moved from `sid-vst3` to the new `sid-params`. No new external crate: the wasm links `keyboard-types` and `bitflags` only. Checked headless on 2026-12-13: the module draws and plays under Deno (1 s of audio in 72 ms), the page shows the live panel in headless Chrome, and the worklet renders the same peak level in an offline audio context. The user played the page in a browser and confirmed the refactored plugin in REAPER on Linux x64 the same day (browser not recorded); Firefox and Safari are untried unless that was one of them. No MIDI input, nothing is saved, one pointer at a time (no chords by touch). Page text (user, 2026-12-14): the intro runs the editor block's full width and names the tune feature; the caption under the panel and the note under its bar are short; the running prose was rewritten in plain short sentences (the user found the earlier text read as machine-written); the status table has a web browser row (tried in headless Chrome on Linux only). Write page text that way: short sentences, no "X, not Y" framing, no colon-led explanations.

**Full repaint per frame: left as is (user, 2026-12-13).** Every redraw copies the cached backdrop, draws the dynamic layer and fills and copies the whole window. Measured on 2026-12-13 with the web build under Deno, which also converts to RGBA: 1.1 ms a frame at 480x422, 1.3 ms at 960x844, 4.5 ms at 1920x1688. At 30 frames a second that is about 4% of a core at 2x and 13% at 4x, only while the picture changes, and never on the audio thread. The native plugin was not measured (inferred to be no slower), and the copy to the screen is not in these numbers. Dirty rectangles are not worth their stale-pixel risk at this cost. If 4x ever matters, first skip the background fill when the panel covers the window and fold the Linux alpha pass into the row copy.

**Computer keyboard (user, 2026-12-12).** With the editor focused (a click on the panel takes focus), the two-row tracker layout plays notes: Z S X D C V G B H N J M and on to slash from C3, Q 2 W 3 E R 5 T 6 Y 7 U I 9 O 0 P an octave higher; minus and equals move it an octave. Several keys sound together. Keys with Ctrl, Alt or the meta key, and every other key, go back to the host. Notes travel the same way as the on-screen keyboard's. Not yet tried in a host. Key codes come from `keyboard-types`, a direct dependency since 2026-12-12 (user-approved).

**Modulation row in the editor (2026-12-12).** The panel has a MOD row under the filter with knobs for vibrato rate, depth and delay, pulse sweep rate and depth, arpeggio, arpeggio speed and pitch-bend range, and a FILTER switch in each voice row. That made it 480x422. The pitch wheel itself (ID 21) has no control on the panel. Not yet opened in a host.

**Scope for later.** Defer a full preset browser, tune import, additional plugin formats and multi-chip layering. Keep the first preset selector limited to bundled patches, including Night Drive.

**The back of the panel (idea and go-ahead: user, 2026-12-15): new in v2026.12.2.** Clicking the logo turns the panel over and shows the chip at work; clicking again turns it back. Notes, the keys and the patch arrows work on both sides. Its use is to show what the front cannot: the registers as they are written, above all with PROGRAM on, where the knobs are dimmed and nothing shows the tune's steps.

- Drawing: `crates/sid-editor/src/panel/back.rs`. Everything on it comes from the 25 registers and three envelope levels of one chip (`Monitor::chip`), except the output scope, which is all chips together. The waveforms and the filter curve are simple drawings, not the chip's output.
- Way there: `Instrument::registers` (`undead-sid` `aec5f51`), `Chips::registers`, `Player::registers`, `Monitor::push_chips`; on the page `synth_chips` in the worklet's message and `ui_chips`.
- PLAY of a tune for two or three chips plays them all (2026-12-21, user): `sid_params::preview::TunePlayer` has a runner for each, all of the model chosen, summed as `sid_player::stream::TuneStream` sums them (checked: the same samples). The back, the monitor and the patches are the first chip's.
- While PLAY plays a tune the back shows the tune's chip (user, 2026-12-15): `PreviewJob::registers`, looked at every 512 samples as the editor renders ahead, kept with their place in the tune and shown when that place is heard (`Ui::hear_preview`; the page reports what its audio thread still holds with `ui_preview_held`). Notes played on top are not on it, and CHIP is dimmed. The levels are `TuneStream::envelopes` (`undead-sid` `f2f0229`). A job without them (`PreviewJob::envelopes` gives None) leaves the bars empty and counts an open gate as full level.
- CHIP 1 to 4 on the back choose the view. They are not the front's X1 to X4, which choose the count.
- The turn takes 420 ms by the clock (`Ui::tick_at`), whatever the screen's rate, and costs 6 ms a frame at 1920x1688 (measured on the user's Linux machine, 2026-12-15).
- With the pointer on the logo the footer says what a click does.
- The picture on the main page and the reference page is the back while PLAY plays Clean Room (user, 2026-12-15), from `scripts/build-shots.sh`.

Rules:

- Never let the view change the sound: the audio thread stores the values whether or not anyone looks. Reading the registers leaves the sound bit for bit the same (three patches, 2026-12-15).
- Never use a 3D library or a CSS transform for the turn: it is drawn in our own pixel buffer, so all three programs look the same.
- Never trace or copy a die photo. The layout is our own drawing.
- Never save the side shown. A window opens on the front.
- Always end a drag before the turn starts. Controls take no clicks until it is over.

Limits: only the last write of a render block is seen, so a gate that goes off and on within one block does not show; while a retriggered note is held back, its envelope registers can differ from the knobs for up to 12 ms; after a change of chip model all registers read 0 until the next block.

Left: the turn and the back in REAPER on Linux (user). v2026.12.2 was tried in Ableton Live on macOS before it was published (user, with no detail on what was tried). Open: whether the back should name the instrument of a tune that is playing.

**The grains page (user, 2026-12-27): a second page of the front, not yet in a published build.** The button under the wordmark (`PAGE_BUTTON`, "GRAINS" on the voices' page and "VOICES" on the other) changes `Panel::page`; the subtitle beside it is now "PAL" alone. Every `Control` has a `page` (`FRONT`, `GRAINS` or both): header, filter row, keys and footer are on both, the three voice rows and the MOD row on the first, and on the second the GRAINS switch, ONCE under it and seven knobs where voice 2 is, text where voices 1 and 3 are, RECAPTURE, and the grains' picture where the MOD row is. What the instrument does with them is in [architecture-plugin.md](architecture-plugin.md), "Grains".

- The backdrop is a page's own: a page change empties `Ui::backdrop`, and `Panel::hit`, the knob labels and `draw_dynamic` skip the other page's controls.
- The tune's buttons (PLAY, PROGRAM, EXPORT, its length, the stepper) are in the filter row, which both pages have: they are drawn and work on both (`Ui::front` is either page). For an hour they were drawn on the grains page and dead there (found in review, 2026-12-27).
- RECAPTURE and a patch chosen while GRAINS is on push `Gesture::Capture`, which is no parameter: the plugin's view passes it to the processor through the program slot (`Slot::ask_grains`). The standalone counts the asks in an atomic and captures on a thread of its own; the web page passes the count with its state message (`ui_captures` to `synth_captures`) to `Player::capture_asked`, which captures on the audio side, heard once as a gap.
- The page change takes 520 ms (`PAGE_MS`) and arrives as grains (user, 2026-12-27): `grains_in` in `ui.rs` mixes the new page over a copy of the old one (`Ui::page_from`, the last frame drawn) in strips 4 panel pixels high and 24 to 87 long, each starting at a moment of its own and fading in. Where both pages are alike nothing moves.
- Seven presets beside the title (user, 2026-12-27; `sid_params::grains::PRESETS`, handed over as `EditorParams::grain_presets`): the granular engine's own in `undead-sid`, less what the instrument has no setting for (a pitch and a cutoff shift, spread, jitter) and inside its ranges. A click sets length, density, scatter, scan, detune, ONCE off (a preset is a stream; left on from a stroke patch, its density would be the grains of one key) and for two of them attack as one grouped edit; PLACE and the captured note stay.
- Where the processor runs in another process the monitor is empty, so the picture says the note is being captured for as long as GRAINS is on. Left so.
- The picture (`Panel::draw_grains`): the audio side packs the grains that sound into 25 words (`sid_params::grains::Source::view`: shares of the recording, so the panel needs no rates), `Monitor::push_grains` carries them, and on the web page they ride after the chips in the chip message. With no captured note it says so.
- Checked: both pages drawn with `cargo run -p sid-editor --example render_panel -- out.png 200 [grains]` and looked at (2026-12-27). On the project page in headless Chrome: the page change, GRAINS on, a held key's grains in the picture, RECAPTURE, no page errors. Not tried: the window in a host, the standalone.
- `docs/screenshot.png` and the reference page's pictures predate the button and the page: `scripts/build-shots.sh` (user-run).

## Web pages

**Reference page (user, 2026-12-15): built.** `docs/reference.html` explains every control with a marked picture of the panel, drawn examples and one table per part, and the main page is shorter for it. A test checks its tables and the counts. The pictures come from `scripts/build-shots.sh`. Seen in headless Chrome, desktop and phone width.

**New in v2026.12.1 (2026-12-14): the page's demo.** `clean_room.sid` in four forms as a chart after the editor, with the export's notes played by the plugin's instruments (`--replay`) as the new part. `docs/demo/` is the one exception to the rule against bundling tune-derived files. In [plan-song-export.md](plan-song-export.md).
