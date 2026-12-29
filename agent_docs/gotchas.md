# Gotchas and findings

Append traps as they are diagnosed.

## Traps

- **`vst3-sys` is not `vst3`.** `vst3-sys` (RustAudio) is GPLv3 and would force the plugin
  to GPL. The crate to use is `vst3` from coupler-rs (vst3-rs), MIT OR Apache-2.0.
- **`vst3` before 0.3.0 needs the Steinberg SDK and libclang at build time.** It generated
  its bindings in a build script from `VST3_SDK_DIR`. From 0.3.0 the bindings ship in the
  crate. Always pin 0.3.0 or later.
- **The VST 3 SDK is MIT only from 3.8.** Earlier versions were GPLv3 or
  Steinberg-proprietary. Advice and code samples older than October 2025 assume the old
  terms.
- **"VST" is a trademark with its own rules.** The MIT license does not cover it. Never put
  "VST" in the product or company name; the product is "UndeadSID".
- **A local `[patch]` to `../undead-sid` must never be committed.** A committed path
  override breaks every build that does not have the sibling checkout, CI included.
- **The macOS entry points are lowercase: `bundleEntry` and `bundleExit`.** Linux uses
  `ModuleEntry`/`ModuleExit` and Windows `InitDll`/`ExitDll`. The `gain` example in
  `vst3` 0.3.0 exports `BundleEntry`/`BundleExit`, which SDK-based hosts reject with
  "Bundle does not export the required 'bundleEntry' function". Checked against
  `macmain.cpp` and `module_mac.mm` in the SDK; not yet tested on a Mac.
- **Some SDK constants are C macros and missing from the bindings.** `kVstAudioEffectClass`
  is the string `"Audio Module Class"` and `kVstComponentControllerClass` is
  `"Component Controller Class"`. `lib.rs` spells them out.
- **Hosts classify the plugin from `PClassInfo2::subCategories`.** The factory must
  implement `IPluginFactory2` and report `Instrument|Synth`, or hosts list it as an effect.
  Inferred from the SDK documentation. REAPER 7.86 on Linux accepts the current factory; whether it needs the sub category was not tested.
- **`vst3` and `com-scrape-types` ship incomplete license files.** See
  [dependencies.md](dependencies.md). Keep `THIRD-PARTY-NOTICES.md` in every archive.
- **Zip a macOS bundle with `ditto`, not `zip`.** Inferred: plain zip can drop the
  attributes the ad-hoc signature depends on. `scripts/package-macos.sh` does this.
- **A check build must not write `Cargo.lock` from path overrides.** A lock file made with
  a `[patch]` to local sources has no registry checksums. Let the first plain
  `cargo build` create it.
- **Never use `SidRunner::advance_to_cycle` to skip time before rendering.** It leaves the
  runner's sample position behind its cycle count; `process` then clocks one chip cycle
  per sample until it catches up, which sounds like 0.4 s of silence and a slow first
  note. Render and discard instead, as `sid-instrument` does at construction.
- **`SidRunner`'s queue starts with no capacity.** The first `enqueue` allocates unless
  `reserve_events` was called. `sid-instrument` reserves at construction.
- **Writing the 6581 volume register thumps.** The model has a large mixer DC scaled by
  the volume nibble. The instrument sets volume once at construction, renders the step
  away, and never touches it again.
- **Replace an installed module by rename, never by copying over it.** A host that has
  the `.so` loaded maps the file; overwriting it in place can crash the host. Copy to a
  temporary name in the same folder and `mv`. The host keeps the old code until the
  plugin is reloaded, usually by restarting the host.
- **The `sid-instrument` path dependency also changes `Cargo.lock`.** The lock file has
  path entries for `sid-core` and `sid-instrument` until the dependency is a git revision.
- **Hosts call `getState` and `setState` while `process` runs.** Never borrow the audio
  engine from them. They go through `Processor::shared` (atomics); `process` picks up a
  load at its next call. The same goes for `setActive`, which only sets a flag.
- **Never build the plugin with `panic = "abort"`.** On Linux `baseview` runs the editor
  window on its own thread; with unwinding a panic there ends that thread, with abort it
  ends the DAW.
- **On macOS and Windows a panic in the editor ends the DAW all the same:** the window runs
  on the host's thread and `baseview` catches nothing. Always call the `Ui` from
  `window.rs` through `Handler::guarded`. `process` has the same guard.
- **A `.sid` file can hold anything.** Always call a tune job from `ui.rs` through
  `attempt`, which turns a panic into a message. Up to v2026.12.1 a file that ran into a
  halting or unstable opcode ended the editor, because `mos6502` panicked on it (found
  2026-12-15 by random input); `undead-sid` returns an error for it since then. In wasm a panic cannot be caught: the page stops the panel,
  ends its notes and forgets the tune (`guard` and `stopPanel` in `docs/player.js`).
- **`baseview` needs the host window as a `raw-window-handle` type and does not re-export
  the crate.** On X11 the VST3 parent pointer is the window ID itself, passed as
  `XcbWindowHandle`.
- **The editor never calls the host from its window thread.** `IComponentHandler` is
  main-thread only. Gestures go into `sid_editor::Shared` and `view.rs` drains them from
  the host's `IRunLoop` timer.
- **`softbuffer`'s default features pull Wayland and KMS.** Keep
  `default-features = false` with `x11` and `x11-dlopen`.
- **Always keep the `TimerHandle` that `baseview`'s `create_timer` returns.** Its docs
  call it a weak handle, but on X11 the timer stops firing once it is dropped. The editor
  then repaints only on expose: clicks apply and the picture stays stale.
- **Never read the monitor address from a message of another process.** `link.rs` sends a
  raw `Arc<Monitor>` address from processor to controller and checks the process ID
  before using it.
- **Never let the audio thread wait on the monitor.** It only stores into atomics.
- **Always present pixels with the top byte set on Linux.** A top-level `baseview` window
  can get a 32-bit X11 visual, where a zero top byte is transparent: the standalone
  window showed blank white under a Wayland compositor. Inferred cause; the fix is in
  `window.rs` `draw`. A plugin child window (24-bit visual) never showed it.
- **Always draw the first seconds of a window whether anything changed or not.** The
  panel is drawn only when stale, twice at the start. Started from its desktop entry the
  standalone's window was see-through at least once and fine the next time
  (user, 2026-12-27): inferred, the first frames were presented before the desktop showed
  the window. `window.rs` `on_timer` asks for a redraw for 2 s after opening.
  **Open:** that did not end it. Forty minutes later the window was see-through on every
  start, also after a resize, and fine again on the next build with nothing in the window
  code changed. Not explained: the panel's drawing does not fail (the page build draws),
  and no trace was taken in the failing state. Suspects, untested: the title, class and
  icon set over a second X connection (`open.rs` `name_window`, added minutes before the
  first case), and the desktop entry GNOME now matches the window to. Take a trace first.
  `UNDEAD_SID_TRACE=1` in the environment prints what the window does (size, draws,
  present errors) to stderr.
- **Changes reach the instrument at the start of a render call.** For a sample-accurate
  note or automation point the wrapper must end one `Instrument::render` there and start
  the next, as `process` does. Applying an event and rendering the whole block puts it at
  the block start, and timing then varies with the host's buffer size.
- **VST3 has no pitch-bend event.** The wheel arrives only if the controller implements
  `IMidiMapping` and maps `kPitchBend` to a parameter (`PITCH_BEND`). `state::decode`
  resets that parameter, or a project saved mid-bend reopens out of tune.
- **Parameter indices moved when parameters were added; IDs did not.** Never store or
  compare a parameter index across builds. Saved state and hosts use IDs.
- **Never end a drag on focus loss while the mouse button is down.** Inside a host the
  click that starts the drag can also move keyboard focus, and `baseview` reports every
  X11 focus-out. Inferred from knobs failing to follow in REAPER only.
- **Always retake the page's panel pictures with `scripts/build-shots.sh`**, never from the
  `render_panel` example (its values and monitor are made up). It writes
  `docs/screenshot.png`, `docs/panel-ring.png` and `docs/panel-tune.png`. The boxes over them
  in `docs/reference.html` are SVG in the panel's own coordinates: move them by hand when a
  control moves.
- **`docs/reference.html` is written by hand.** A test in `sid_params::params` fails when a
  parameter's name, range or default is missing there, or the setting or patch count is wrong there, on the main page or in the
  README.
  It does not check the descriptions or the drawings.
- The site is called "UndeadSID Synth" in its header, titles and link previews, since the chip model's
  site is called "undead-sid" (user, 2026-12-15). The plugin itself is still "UndeadSID".
- **`docs/style.css` copies the color variables of `undead-sid/docs/style.css`.** Change
  them there first and keep the two in step.
- `docs/undead_sid.wasm` and `docs/sid_lab.wasm` are not in the repository since 2026-12-29: `.github/workflows/pages.yml` builds them for the site on every push to main. A local page uses the local file: always run `scripts/build-web.sh` in a new checkout and after changing the panel, the parameters, the patches, the lab or the chip, or the page you look at is missing its program or plays an older instrument than the plugin. What the site serves is a fresh build of the pushed source against `undead-sid`'s main branch, not the files that were tried locally.
- Never change a `ui_*` or `synth_*` export of `sid-web` without changing `docs/player.js` and `docs/player-worklet.js` in the same edit, and bump `VERSION` in `player.js` and the `?v=` strings in `index.html` and `reference.html`, or browsers pair a cached script with a new module.
- The wasm module also exports `sid-core`'s `ev_*` functions, because they are `#[no_mangle]` in the chip crate. The page ignores them.
- Headless Chrome with `--virtual-time-budget` never resolves `audioWorklet.addModule`. Test the worklet in real time (an `OfflineAudioContext` works).
- Never put a window type into `sid-editor/src/ui.rs` or `panel.rs`: they must build for wasm32 without the `window` feature.
- Extracting a tune's instruments runs its 6502 code for a minute of tune time: about a second. It runs in slices from `Ui::tick`, on the window's thread or the page's main thread. Never call `Ui::tick`, `Ui::drop_files`, `Ui::drop_tune` or anything in `sid_params::tune` except `Program` values from the audio thread.
- Never commit or bundle anything `sid_params::tune` produces, and never paste extracted patch lines into docs: they are derived from the tune. The two tunes in `undead-sid/docs/tunes` are original and are the ones to test with.
- `magick import -window TITLE` of the standalone window sometimes returns an all-black picture on this GNOME Wayland desktop (seen 2026-12-13, also for the unchanged player). A black capture says nothing about the panel; render through the wasm or the `render_panel` example.
- The register program is not a parameter. It travels editor to processor through `sid_params::program::Slot`, never through the host, and the engine's `Settings` are rebuilt from parameters alone: `Engine::render` puts the program back into the patch each time it is dirty. Never read `settings.patch.program` as the truth.
- Never call `Slot::set` or `Slot::get` on the audio thread: `set` takes a mutex and `get` waits out a write. `Slot::read` is the audio thread's.
- `sid_instrument::{PitchStep, TableEnd}` and `sid_player::patch::{PitchStep, TableEnd}` are different types with the same names: the instrument's steps are 1/256 semitone and `u8` loop targets, the player's are cents and `usize`. `tune.rs` imports the player's and names the instrument's in full.
- The size of a stored program is in three places that must agree: `sid_params::program::BYTES`, `sid_editor::PROGRAM_BYTES` (asserted equal in `editing.rs`) and the page, which asks the wasm (`program_message_length`) instead of knowing.
- The panel's export writes to `UndeadSID` in the user's documents, not beside the tune: a tune can lie deep in a collection, or inside another repository, where the archive is not found and could be committed by mistake (user, 2026-12-14). Never write beside the dropped file while a home folder is known.
- Never run `sid_player::stream::TuneStream` (or any tune code) on an audio thread: it allocates. The PLAY button's sound is rendered by the editor's tick and crosses in the monitor's ring.
- A new `sid_instrument::Program` field is not saved until `sid_params::program` stores it: add it to `encode` and `decode` under a new format number, keep the older formats reading, and move the "not known yet" format in the `state.rs` test up by one.
- Never call `Instrument::note_on` directly for a played note: `sid_params::player::note_on` (which is `Chips::note_on`) is the one place that knows the chip count and the Legato parameter, and the processor, the standalone and the page must agree on it.
- A parameter that says how notes are played rather than how they sound (bend range, legato, tight timing) or how the instance is set up (chip count, spread) belongs in `tune::NOT_IN_A_PATCH`, or choosing a tune patch resets it.
- The export's REAPER project (`sid_params::reaper`) holds the plugin's class ID, REAPER's number for it and the saved state's layout a second time. Changing the plugin ID or what `getState` writes breaks it: the test `the_exports_state_is_this_one` in `state.rs` catches the state, nothing catches the ID. How REAPER wraps a VST3 state is copied from one saved project (REAPER 7.86, Linux), not from documentation.
- A project saved with a tune patch's program on holds a few hundred bytes derived from that tune (state section `PROG`). Never commit or ship such a project, a preset made from one, or a test fixture cut from one.
- `sid_editor::Kept` is what outlives the editor window: the program choice and the dropped tune's patch list. Anything the editor must still know after closing and reopening goes there, never in `Ui`.
- `cargo build` does not compile examples. `crates/sid-editor/examples/render_panel.rs` builds its own `ParamMap`, so a new field there fails only under `cargo test` (seen 2026-12-14 with `legato`). After changing `ParamMap` or `EditorParams`, run `cargo test --release --workspace --no-run`.
- Always clock every chip of the count in `sid_params::chips::Chips::render`, also the ones that hold no note. Skipping an idle chip would make its state depend on where a block ended, and the same events would no longer give the same audio at another buffer size. Four chips cost four times one (measured 2026-12-14 in the wasm under Deno: 26 ms and 99 ms per second of sound).
- All settings have to be in force before a note-on: the chip count decides which chip takes it, and ring or sync which voices can. `Player` and the processor call `settle` before a note as well as before a render. Without it a patch change and a note on the same sample can lose the note.
- A voice that holds no note is not always free: a source of ring or sync never takes one. Ask `Instrument::takes_notes`.
- The default of `TIGHT` is on, but a saved state without it means off (`state::decode`). A later parameter whose default changes how old projects play needs the same.
- A factory patch sets every parameter that is part of a sound. Add a new one to `Factory::plain`, or stepping to the next patch leaves it as the last one had it.
- `sid_editor::monitor::Frame::notes` has 12 entries (chip by chip, three voices each) and the page passes them as three words (`synth_notes(word)`, `ui_monitor`). `docs/player.js`, `docs/player-worklet.js` and the wasm must be of the same build: the cache version ties them.
- A VST3 host gives view sizes in points on macOS and in device pixels on Windows and Linux. Always pass a host's size to `baseview` through `sid_editor::open::host_size`, never as `PhysicalSize` directly: as pixels on a Retina display the editor is half the size the host asked for and sits in the lower left (Ableton Live 12, 2026-12-14). What the window reports back (`WindowSize::physical`) is device pixels on every platform, and the panel works in those.
- Ableton Live remembers a plugin that failed its scan and skips it on a plain rescan. After fixing whatever blocked it, rescan with Option held (macOS), or the plugin stays missing with no message.
- Never read `AudioContext.outputLatency` in Firefox, least of all for every drawn frame. The page's thread and the audio threads then wait for each other for good, without using the CPU: the lab hung in 5 of 5 runs within 7 plays, and in none of 40 plays without the call (Firefox 161, Linux, 2026-12-16). `docs/lab.js` assumes 40 ms there.
- Never start a worker, a timer or a loop on a web page from the end of another without a limit that holds for any tune. The lab started the states of one chip after the other's "if there are none yet": for a tune that stops at once there never are, so it started 250 workers a second, and the tune was kept in the tab's storage, so opening the page did it again (Firefox, 2026-12-16). The limits are in `docs/lab.js`: `WORKERS`, `PATIENCE`, the share of time that drawing gets, and the tune being out of the storage while it is opened. Try a change of the lab with a tune that stops in its first call, one that plays samples and one with a note every call.
- Never read `memory.buffer` of a page's wasm before the call whose result it is for: any call may grow the memory, which detaches the buffer taken earlier. Call first, then make the view (`docs/lab.js`, `lab-worker.js`, `lab-worklet.js`).
- Never put the commit of a build into the wasm: `crates/sid-editor/build.rs` leaves it empty for wasm, and the panel's back and the lab show the page's own `VERSION` there (`docs/player.js`, `docs/lab.js`). The `?v=` in the pages and `VERSION` in the scripts are still raised by hand between releases when a script or the wasm changes: browsers keep the old ones until the address changes, and nothing checks it now that `scripts/release.sh` no longer compares the wasm.

## macOS release decision


Start with a locally verifiable ad-hoc signature on the final universal build. A browser download can still trigger Gatekeeper. Document the supported Privacy & Security approval flow and how to rescan a failed plugin. Avoid requiring Terminal commands or disabling system protections.

First test (user, 2026-12-14): the archive from the GitHub runner, downloaded with Chrome and copied to `/Library/Audio/Plug-Ins/VST3/` on macOS 26.4.1 (Apple Silicon), was refused by Ableton Live 12 Beta with "Not opened. Apple could not verify...". The "Open Anyway" button appeared in Privacy & Security and did nothing when clicked. The bundle was intact: universal, ad-hoc signature valid, every file carrying the quarantine mark from the download, `spctl` verdict "rejected". So the ordinary approval failed in the one host tried. After `xattr -dr com.apple.quarantine` on the bundle the plugin loads, shows its editor and plays in Live 12.4.25b3 (user, same day). Live had cached the failed scan and skipped the plugin on a plain rescan (its `PluginScanner.txt` shows no check of the file); a rescan with Option held scans everything again. Not yet known: whether approval works in other hosts.

Found in that test: the editor was half the size of Live's window, anchored at the lower left, and followed a resize at half size. Cause (read from `baseview`'s macOS code; the symptom matches it exactly): a VST3 host on macOS counts in points and the view passed its sizes on as device pixels, so on a Retina display the window was half of what the host asked for. `sid_editor::open::host_size` now gives points on macOS. Confirmed by the user with a new macOS build in Live the same day: the editor fills its window.

If ordinary approval consistently fails, label the build experimental and prioritize Developer ID signing and notarization for a public Mac release. Keep manual ZIP installation either way. A signed installer is optional.
