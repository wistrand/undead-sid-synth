//! UndeadSID without a DAW: the plugin's editor in a window of its own, played from the
//! on-screen and computer keyboards.
//!
//! Audio leaves through a pipe to a player program the system already has (PipeWire's
//! `pw-cat`, PulseAudio's `pacat` or ALSA's `aplay`), because this project links no audio
//! library. That makes it Linux-only, without MIDI input, and paced by this
//! program's clock rather than the sound card's: after a long time the two drift and a
//! click is possible. A proper backend is an open question in agent_docs/architecture-editor.md.
//!
//! The synth thread is this program's "audio thread": it never locks or allocates in its
//! loop, and it reads the editor's values the same way the plugin's processor does.

mod mcp;
mod tune;

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sid_editor::monitor::Monitor;
use sid_editor::Shared;
use sid_params::params;
use sid_params::player::Player;

const RATE: u32 = 48_000;
/// Samples per round: 2.7 ms, the grain of note timing.
const BLOCK: usize = 128;
/// How far ahead of real time samples are written. Together with the player's own buffer
/// this is the delay from key to sound.
const LEAD: Duration = Duration::from_millis(10);

/// Starts the first player program that exists, reading raw 32-bit float samples, left
/// and right in turn.
fn player() -> Option<Child> {
    let rate = RATE.to_string();
    let candidates: [(&str, Vec<&str>); 3] = [
        ("pw-cat", vec!["--playback", "--raw", "--format", "f32", "--rate", &rate, "--channels", "2", "--latency", "20ms", "-"]),
        ("pacat", vec!["--playback", "--raw", "--format=float32le", "--channels=2", "--latency-msec=20", "--rate", &rate]),
        ("aplay", vec!["-q", "-t", "raw", "-f", "FLOAT_LE", "-c", "2", "-B", "20000", "-r", &rate, "-"]),
    ];
    let started = candidates.into_iter().find_map(|(program, arguments)| {
        Command::new(program).args(arguments).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
    });
    started
}

fn synth(shared: Arc<Shared>, monitor: Arc<Monitor>, stop: Arc<AtomicBool>, captures: Arc<AtomicU32>, mut sink: impl Write) {
    // The same player the web page uses.
    let mut player = Player::new(RATE);
    // The grains' note is captured on a thread of its own, so that the sound goes on
    // meanwhile: when grains are switched on and when the panel asks.
    let (made, ready) = std::sync::mpsc::channel();
    let (mut grains_on, mut asked) = (false, 0);
    let (mut serial, mut newest) = (0u64, 0u64);
    let (mut left, mut right, mut mean) = ([0.0f32; BLOCK], [0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut bytes = [0u8; BLOCK * 8];
    let start = Instant::now();
    let mut written = 0u64;

    while !stop.load(Ordering::Relaxed) {
        // Counted before the values are read: an ask comes after the values it is about.
        let asks = captures.load(Ordering::Relaxed);
        // The editor's values and keyboards are the only source of settings and notes.
        for index in 0..params::COUNT {
            player.set_value(index, shared.value(index));
        }
        // The program the editor's switch has on, if the editor is not just changing it.
        if let Some(choice) = shared.try_program() {
            player.set_program(choice.in_use().and_then(|bytes| sid_params::program::decode(&bytes)));
        }
        // The panel's RECAPTURE, a patch chosen with grains on, or the switch: after the
        // values that came with it.
        let on = player.grains_on();
        // Or a knob that changed the sound, once no key is held.
        let due = player.capture_due();
        if on && (!grains_on || asks != asked || due) {
            // Numbered: two under way may end in either order, and the later ask is the
            // sound that stands.
            serial += 1;
            let (capture, made, serial) = (player.grain_capture(RATE), made.clone(), serial);
            std::thread::spawn(move || {
                let _ = made.send((serial, capture()));
            });
        }
        (grains_on, asked) = (on, asks);
        if let Ok((number, source)) = ready.try_recv() {
            if number > newest {
                newest = number;
                player.set_grain_source(source);
            }
        }
        player.set_keys(monitor.keys());
        player.render_stereo(&mut left, &mut right);
        monitor.preview_mix(&mut left, &mut right);
        for (sample, (l, r)) in mean.iter_mut().zip(left.iter().zip(&right)) {
            *sample = (l + r) * 0.5;
        }
        monitor.push(&mean, player.envelopes(), player.notes());
        monitor.push_chips(&player.registers().map(|(registers, envelopes)| sid_editor::monitor::Chip { registers, envelopes }));
        monitor.push_grains(&player.grain_view());
        for (chunk, (l, r)) in bytes.chunks_exact_mut(8).zip(left.iter().zip(&right)) {
            chunk[..4].copy_from_slice(&l.to_le_bytes());
            chunk[4..].copy_from_slice(&r.to_le_bytes());
        }
        if sink.write_all(&bytes).and_then(|()| sink.flush()).is_err() {
            // The player program went away.
            return;
        }

        written += BLOCK as u64;
        let due = start + Duration::from_secs_f64(written as f64 / RATE as f64);
        if let Some(ahead) = due.checked_duration_since(Instant::now()) {
            if ahead > LEAD {
                std::thread::sleep(ahead - LEAD);
            }
        }
    }
}

/// Command-line options, for trying things and for taking screenshots:
///   --patch N        start on factory patch N (0 is the first)
///   --hold A,B,C     hold these MIDI notes from the start
///   --silent         start no audio player; everything else runs
///   --title TEXT     the window title, to tell two windows apart
///   --drop FILE      load a .sid file as if it had been dropped on the panel
/// Export, no window (agent_docs/plan-song-export.md):
///   --export OUT.zip write the --sid tune's notes (song.mid), instruments (song.sidpatch)
///                    and a description as one archive, and stop. Never overwrites.
///   --seconds S      how much of the tune to export (60 if not given)
///   --reference      add the tune's own sound to the archive (reference.wav)
///   --replay         add the notes as the plugin plays them, one instance per track,
///                    mixed (replay.wav), to compare with the reference
///   --samples        add the tune's sampled sound alone (samples.wav), if it plays any
///                    through the volume register
///   --reaper         add a REAPER project to the archive (song.rpp): a track per
///                    instrument with its notes and the plugin holding the instrument
///   --ableton        add an Ableton Live set to the archive (song.als): the same
/// Spike, see tune.rs:
///   --sid FILE       list this tune's instruments in the patch selector, each played by
///                    its register program on top of its knob values; --patch N picks one
///   --subsong N      which subsong to extract from (1 is the first, as the lab and the panel count);
///                    without it, the one the file names as its start, as the panel opens it
///   --model 8580     the chip for tune mode (6581 if not given)
///   --list           print the extracted instruments and stop
///   --knobs          give the instruments no register programs: knob values alone
///   --wav FILE       render the --hold notes with the extractor's own synth (FILE), the
///                    instrument's program (FILE.program.wav) and the knobs alone
///                    (FILE.knobs.wav), print how far each is from the first, and stop
struct Options {
    title: String,
    /// The factory patch to open with, or in tune mode the instrument; without it the
    /// start patch, or the tune's first instrument.
    patch: Option<usize>,
    hold: Vec<u8>,
    silent: bool,
    drop: Vec<std::path::PathBuf>,
    sid: Option<String>,
    /// None: the one the file names.
    subsong: Option<u32>,
    model_8580: bool,
    list: bool,
    knobs: bool,
    wav: Option<String>,
    export: Option<String>,
    seconds: f64,
    reference: bool,
    replay: bool,
    reaper: bool,
    samples: bool,
    ableton: bool,
}

fn options() -> Options {
    let mut options = Options { title: "UndeadSID".to_string(), patch: None, hold: Vec::new(), silent: false, drop: Vec::new(), sid: None, subsong: None, model_8580: false, list: false, knobs: false, wav: None, export: None, seconds: 60.0, reference: false, replay: false, reaper: false, samples: false, ableton: false };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--patch" => options.patch = Some(arguments.next().and_then(|n| n.parse().ok()).unwrap_or(0)),
            "--hold" => options.hold = arguments.next().unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).filter(|n| *n < 128).collect(),
            "--silent" => options.silent = true,
            "--title" => options.title = arguments.next().unwrap_or(options.title),
            "--drop" => options.drop.extend(arguments.next().map(std::path::PathBuf::from)),
            "--sid" => options.sid = arguments.next(),
            "--subsong" => options.subsong = Some(arguments.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(1).saturating_sub(1)),
            "--model" => options.model_8580 = arguments.next().as_deref() == Some("8580"),
            "--list" => options.list = true,
            "--knobs" => options.knobs = true,
            "--wav" => options.wav = arguments.next(),
            "--export" => options.export = arguments.next(),
            // An unreadable number is refused by the export, not replaced by a default.
            "--seconds" => options.seconds = arguments.next().and_then(|n| n.parse().ok()).unwrap_or(f64::NAN),
            "--reference" => options.reference = true,
            "--replay" => options.replay = true,
            "--reaper" => options.reaper = true,
            "--samples" => options.samples = true,
            "--ableton" => options.ableton = true,
            // SPIKE (mcp.rs): the instrument as tools for a model, on stdin and stdout.
            "--mcp" => mcp::serve(arguments.next()),
            other => {
                eprintln!("undead-sid: unknown option {other}. Options: --patch N, --hold A,B,C, --silent, --title TEXT, --drop FILE, --sid FILE, --subsong N, --model 8580, --list, --knobs, --wav FILE, --export OUT.zip, --seconds S, --reference, --reaper, --samples, --ableton, --mcp [FOLDER]");
                std::process::exit(2);
            }
        }
    }
    options
}

/// Tune mode: the tune's instruments, which the panel's patch selector steps through.
struct Tune {
    /// Selector names, in the extractor's order.
    names: Vec<String>,
    /// Each instrument as knob values. Played when `player` is None (--knobs).
    knobs: Vec<[i32; params::COUNT]>,
    /// Each instrument's register program, played on top of the knobs unless --knobs.
    programs: Vec<sid_instrument::Program>,
    with_programs: bool,
    chosen: usize,
}

use sid_params::tune::NOT_IN_A_PATCH;

/// Tune mode's instrument, if asked for. Prints what was extracted, and ends the program
/// here for --list and --wav.
fn tune_mode(options: &mut Options) -> Option<Tune> {
    let path = options.sid.clone()?;
    let fail = |error: String| -> ! {
        eprintln!("undead-sid: {error}");
        std::process::exit(1);
    };
    let found = tune::extract(&path, options.subsong).unwrap_or_else(|error| fail(error));
    let ranked = &found.patches;
    if found.frame_cycles as u64 != sid_player::PAL_FRAME_CYCLES {
        // The reference synth of --wav steps once a frame whatever the tune did.
        println!("the tune's player is called every {} cycles, not once a frame", found.frame_cycles);
    }
    let chosen = options.patch.unwrap_or(0).min(ranked.len() - 1);
    for (index, (patch, notes)) in ranked.iter().enumerate() {
        println!("{} {index}: {} ({notes} notes)", if index == chosen { ">" } else { " " }, patch.to_line());
    }
    if options.list {
        std::process::exit(0);
    }
    options.title = format!("{}: {}{}", options.title, ranked[chosen].0.name, if options.knobs { " as knobs" } else { " as program" });
    let converted: Vec<tune::Knobs> = (0..ranked.len()).map(|index| found.knobs(index)).collect();
    let programs: Vec<(sid_instrument::Program, Vec<String>)> = (0..ranked.len()).map(|index| found.program(index)).collect();
    for lost in &programs[chosen.min(programs.len() - 1)].1 {
        println!("  not in the program: {lost}");
    }
    let names: Vec<String> = ranked.iter().map(|(patch, _)| patch.name.clone()).collect();
    if options.knobs || options.wav.is_some() {
        for (index, knobs) in converted.iter().enumerate() {
            for lost in &knobs.lost {
                if options.knobs || index == chosen {
                    println!("  {}, not in the knobs: {lost}", names[index]);
                }
            }
        }
    }
    let knobs = &converted[chosen];
    let model = if options.model_8580 { sid_core::ChipModel::Mos8580 } else { sid_core::ChipModel::Mos6581 };
    let mut plain = knobs.plain;
    if let Some(index) = params::index_of(params::MODEL) {
        plain[index] = options.model_8580 as i32;
    }
    let player = tune::TunePlayer::new(ranked.iter().map(|(patch, _)| patch.clone()).collect(), chosen, model, RATE);
    if let Some(wav) = &options.wav {
        let program = tune::render_program(player, &options.hold);
        let converted = tune::render_knobs(&plain, None, &options.hold, RATE);
        let programmed = tune::render_knobs(&plain, Some(programs[chosen].0), &options.hold, RATE);
        let mut untouched = params::default_plain();
        if let Some(index) = params::index_of(params::MODEL) {
            untouched[index] = options.model_8580 as i32;
        }
        let default = tune::render_knobs(&untouched, None, &options.hold, RATE);
        let (knobs_wav, program_wav) = (format!("{wav}.knobs.wav"), format!("{wav}.program.wav"));
        if let Err(error) = tune::write_wav(wav, RATE, &program)
            .and_then(|()| tune::write_wav(&knobs_wav, RATE, &converted))
            .and_then(|()| tune::write_wav(&program_wav, RATE, &programmed))
        {
            fail(error);
        }
        println!(
            "reference rms {:.4}; distance from the reference: instrument program {:.2} dB, knobs {:.2} dB, default patch {:.2} dB",
            tune::rms(&program),
            tune::distance(&programmed, &program),
            tune::distance(&converted, &program),
            tune::distance(&default, &program)
        );
        std::process::exit(0);
    }
    Some(Tune { names, knobs: converted.into_iter().map(|knobs| knobs.plain).collect(), programs: programs.into_iter().map(|(program, _)| program).collect(), with_programs: !options.knobs, chosen })
}

/// --export: writes the package and ends the program.
fn export(options: &Options, out: &str) -> ! {
    let fail = |error: String| -> ! {
        eprintln!("undead-sid: {error}");
        std::process::exit(1);
    };
    let Some(path) = &options.sid else { fail("--export needs --sid FILE".to_string()) };
    let bytes = sid_player::read_tune(path).unwrap_or_else(|error| fail(format!("{path}: {error}")));
    let package = sid_params::export::export(&bytes, options.subsong.unwrap_or_else(|| sid_params::tune::start_song(&bytes)), options.seconds, sid_params::export::Extras { reference: options.reference, reaper: options.reaper, samples: options.samples, ableton: options.ableton, replay: options.replay }).unwrap_or_else(|error| fail(format!("{path}: {error}")));
    let archive = package.zip().unwrap_or_else(|error| fail(format!("could not pack the files: {error:?}")));
    // create_new: an existing file is left as it is, whatever it is.
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(out).and_then(|mut file| file.write_all(&archive));
    if let Err(error) = written {
        // Half an archive is worse than none. Only what this run created is removed:
        // a file that was already there made the open fail, and is not ours.
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            let _ = std::fs::remove_file(out);
        }
        fail(format!("{out}: {error}"));
    }
    println!("{} notes, {} instruments, {:.1} s", package.notes, package.patches, package.seconds);
    for (index, track) in package.tracks.iter().enumerate() {
        println!("  track {:>2}: {:<16} {:>5} notes", index + 1, track.name, track.notes);
    }
    if let Some(rate) = package.too_many_notes {
        println!("warning: {}", sid_params::export::too_many_notes_text(rate));
    }
    if package.left_out > 0 {
        println!("{} notes have no pitch MIDI can name and are not in song.mid", package.left_out);
    }
    if package.unclassified > 0 {
        println!("{} notes have no instrument and are on the last track", package.unclassified);
    }
    match package.sample_frames {
        Some(0) => println!("the tune plays no samples through the volume register: no samples.wav"),
        Some(frames) => println!("samples.wav: samples in {frames} frames ({:.1} s)", frames as f64 / 50.0),
        None => {}
    }
    if let Some(reason) = &package.reference_stopped {
        println!("reference.wav is short: the tune's code stopped ({reason})");
    }
    if package.reference_gain < 1.0 {
        println!("reference.wav was scaled by {:.3} so that it does not clip", package.reference_gain);
    }
    println!("wrote {out} ({} bytes): {}", archive.len(), package.files.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", "));
    println!("It is derived from the tune, whose rights stay with its original rights holders: sharing it may need their permission.");
    std::process::exit(0);
}

fn main() {
    let mut options = options();
    if let Some(out) = options.export.clone() {
        export(&options, &out);
    }
    let tune = tune_mode(&mut options);
    let mut player = None;
    let sink: Box<dyn Write + Send> = if options.silent {
        Box::new(std::io::sink())
    } else {
        let Some(mut child) = self::player() else {
            eprintln!("undead-sid: no audio player found. Install one of pw-cat (PipeWire), pacat (PulseAudio) or aplay (ALSA).");
            std::process::exit(1);
        };
        let stdin = child.stdin.take().expect("piped stdin");
        player = Some(child);
        Box::new(stdin)
    };

    let values: Arc<[AtomicU64]> =
        (0..params::COUNT).map(|index| AtomicU64::new(params::def(index).map_or(0.0, |d| d.default_normalized()).to_bits())).collect();
    let patch = options.patch.unwrap_or(sid_params::patches::start()).min(sid_params::patches::FACTORY.len() - 1);
    for (index, plain) in sid_params::patches::FACTORY[patch].plain() {
        if let Some(def) = params::def(index) {
            values[index].store(def.to_normalized(plain).to_bits(), Ordering::Relaxed);
        }
    }
    // In tune mode the selector lists the tune's instruments in place of the factory
    // patches, as knob values. Unless --knobs was given, each also has its register
    // program, which the panel's switch turns on and off.
    let mut editor_params = sid_params::editing::editor_params();
    let mut patch = patch;
    let mut choice = sid_editor::ProgramChoice::default();
    if let Some(tune) = tune {
        let in_a_patch = |index: &usize| params::def(*index).is_some_and(|def| !NOT_IN_A_PATCH.contains(&def.id));
        editor_params.patches = tune
            .names
            .iter()
            .zip(&tune.knobs)
            .zip(&tune.programs)
            .map(|((name, plain), program)| sid_editor::PatchInfo {
                name: name.clone(),
                values: (0..params::COUNT).filter(in_a_patch).filter_map(|index| Some((index, params::def(index)?.to_normalized(plain[index])))).collect(),
                program: tune.with_programs.then(|| sid_params::program::encode(program)),
            })
            .collect();
        patch = tune.chosen;
        let held = editor_params.patches[patch].program;
        choice = sid_editor::ProgramChoice { held, on: held.is_some() };
        for (index, value) in tune.knobs[patch].iter().enumerate().filter(|(index, _)| in_a_patch(index)) {
            if let Some(def) = params::def(index) {
                values[index].store(def.to_normalized(*value).to_bits(), Ordering::Relaxed);
            }
        }
        if options.model_8580 {
            if let Some(index) = params::index_of(params::MODEL) {
                values[index].store(1.0f64.to_bits(), Ordering::Relaxed);
            }
        }
    }
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(patch)), Arc::new(sid_editor::Kept::new(choice)));
    let monitor = Monitor::new();
    monitor.set_sample_rate(RATE);
    for note in &options.hold {
        monitor.set_key(*note, true);
    }
    let stop = Arc::new(AtomicBool::new(false));

    let captures = Arc::new(AtomicU32::new(0));
    let thread = {
        let (shared, monitor, stop, captures) = (shared.clone(), monitor.clone(), stop.clone(), captures.clone());
        std::thread::spawn(move || synth(shared, monitor, stop, captures, sink))
    };

    // There is no host to tell about edits: the synth reads the values. The queue is
    // emptied so it does not grow; an ask for the grains' note is counted for the synth.
    let wake = {
        let (shared, captures) = (shared.clone(), captures.clone());
        Box::new(move || {
            shared.drain_gestures(|gesture| {
                if let sid_editor::Gesture::Capture = gesture {
                    captures.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
    };
    let result = sid_editor::run_standalone(&options.title, shared, editor_params, Some(monitor), wake, options.drop);

    stop.store(true, Ordering::Relaxed);
    let _ = thread.join();
    if let Some(mut player) = player {
        let _ = player.kill();
        let _ = player.wait();
    }
    if let Err(error) = result {
        eprintln!("undead-sid: {error}");
        std::process::exit(1);
    }
}
