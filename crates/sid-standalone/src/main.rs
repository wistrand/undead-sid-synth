//! UndeadSID without a DAW: the plugin's editor in a window of its own, played from the
//! on-screen and computer keyboards.
//!
//! Audio leaves through a pipe to a player program the system already has (PipeWire's
//! `pw-cat`, PulseAudio's `pacat` or ALSA's `aplay`), because this project links no audio
//! library. That makes it Linux-only, mono, without MIDI input, and paced by this
//! program's clock rather than the sound card's: after a long time the two drift and a
//! click is possible. A proper backend is an open question in agent_docs/plan.md.
//!
//! The synth thread is this program's "audio thread": it never locks or allocates in its
//! loop, and it reads the editor's values the same way the plugin's processor does.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sid_editor::monitor::{Monitor, NO_NOTE};
use sid_editor::Shared;
use sid_instrument::Instrument;
use sid_vst3::params::{self, Settings};

const RATE: u32 = 48_000;
/// Samples per round: 2.7 ms, the grain of note timing.
const BLOCK: usize = 128;
/// How far ahead of real time samples are written. Together with the player's own buffer
/// this is the delay from key to sound.
const LEAD: Duration = Duration::from_millis(10);

/// Starts the first player program that exists, reading raw mono 32-bit float samples.
fn player() -> Option<Child> {
    let rate = RATE.to_string();
    let candidates: [(&str, Vec<&str>); 3] = [
        ("pw-cat", vec!["--playback", "--raw", "--format", "f32", "--rate", &rate, "--channels", "1", "--latency", "20ms", "-"]),
        ("pacat", vec!["--playback", "--raw", "--format=float32le", "--channels=1", "--latency-msec=20", "--rate", &rate]),
        ("aplay", vec!["-q", "-t", "raw", "-f", "FLOAT_LE", "-c", "1", "-B", "20000", "-r", &rate, "-"]),
    ];
    let started = candidates.into_iter().find_map(|(program, arguments)| {
        Command::new(program).args(arguments).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
    });
    started
}

fn synth(shared: Arc<Shared>, monitor: Arc<Monitor>, stop: Arc<AtomicBool>, mut sink: impl Write) {
    let mut settings = Settings::new();
    let mut instrument = Instrument::new(settings.model, RATE);
    let mut dirty = true;
    let mut keys_seen = [0u64; 2];
    let mut block = [0.0f32; BLOCK];
    let mut bytes = [0u8; BLOCK * 4];
    let start = Instant::now();
    let mut written = 0u64;

    while !stop.load(Ordering::Relaxed) {
        // The editor's values are the only source of settings.
        for index in 0..params::COUNT {
            let Some(def) = params::def(index) else { continue };
            let plain = def.to_plain(shared.value(index));
            if settings.plain()[index] != plain {
                settings.set_plain(index, plain);
                dirty = true;
            }
        }
        if dirty {
            instrument.set_model(settings.model);
            instrument.set_level(settings.level);
            instrument.set_patch(&settings.patch);
            instrument.set_pitch_bend(settings.bend);
            dirty = false;
        }

        let keys = monitor.keys();
        for (word, (now, seen)) in keys.iter().zip(keys_seen.iter_mut()).enumerate() {
            let mut changed = *now ^ *seen;
            while changed != 0 {
                let bit = changed.trailing_zeros();
                changed &= changed - 1;
                let note = (word * 64 + bit as usize) as u8;
                if *now >> bit & 1 == 1 {
                    instrument.note_on(note);
                } else {
                    instrument.note_off(note);
                }
            }
            *seen = *now;
        }

        instrument.render(&mut block);
        monitor.push(&block, std::array::from_fn(|v| instrument.envelope(v)), std::array::from_fn(|v| instrument.held_note(v).unwrap_or(NO_NOTE)));
        for (chunk, sample) in bytes.chunks_exact_mut(4).zip(block) {
            chunk.copy_from_slice(&sample.to_le_bytes());
        }
        if sink.write_all(&bytes).and_then(|()| sink.flush()).is_err() {
            // The player went away.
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
struct Options {
    title: String,
    patch: usize,
    hold: Vec<u8>,
    silent: bool,
}

fn options() -> Options {
    let mut options = Options { title: "UndeadSID".to_string(), patch: 0, hold: Vec::new(), silent: false };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--patch" => options.patch = arguments.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "--hold" => options.hold = arguments.next().unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).filter(|n| *n < 128).collect(),
            "--silent" => options.silent = true,
            "--title" => options.title = arguments.next().unwrap_or(options.title),
            other => {
                eprintln!("undead-sid: unknown option {other}. Options: --patch N, --hold A,B,C, --silent, --title TEXT");
                std::process::exit(2);
            }
        }
    }
    options
}

fn main() {
    let options = options();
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
    let patch = options.patch.min(sid_vst3::patches::FACTORY.len() - 1);
    for (index, plain) in sid_vst3::patches::FACTORY[patch].plain() {
        if let Some(def) = params::def(index) {
            values[index].store(def.to_normalized(plain).to_bits(), Ordering::Relaxed);
        }
    }
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(patch)));
    let monitor = Monitor::new();
    monitor.set_sample_rate(RATE);
    for note in &options.hold {
        monitor.set_key(*note, true);
    }
    let stop = Arc::new(AtomicBool::new(false));

    let thread = {
        let (shared, monitor, stop) = (shared.clone(), monitor.clone(), stop.clone());
        std::thread::spawn(move || synth(shared, monitor, stop, sink))
    };

    // There is no host to tell about edits: the synth reads the values. The queue is
    // emptied so it does not grow.
    let wake = {
        let shared = shared.clone();
        Box::new(move || shared.drain_gestures(|_| {}))
    };
    let result = sid_editor::run_standalone(&options.title, shared, sid_vst3::editing::editor_params(), Some(monitor), wake);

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
