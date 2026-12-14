//! Drives the panel's PLAY button without a window or a sound card: drops a .sid file,
//! presses PLAY, takes what the audio side would play, steps a subsong, presses STOP.
//!
//!   cargo run --release -p sid-params --features editor,tune --example panel_play -- TUNE.sid

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;

use sid_editor::monitor::Monitor;
use sid_editor::ui::Ui;
use sid_editor::{Kept, ProgramChoice, Shared, HEIGHT, WIDTH};

const RATE: u32 = 48_000;

/// What the audio side takes in `ticks` ticks of a sixtieth of a second: how many samples
/// came, how many were asked for, and their loudest.
fn listen(ui: &mut Ui, monitor: &Monitor, ticks: usize) -> (usize, usize, f32) {
    let (mut left, mut got, mut peak) = (vec![0.0f32; RATE as usize / 60], 0, 0.0f32);
    for _ in 0..ticks {
        ui.tick();
        got += monitor.preview_take(&mut left);
        peak = left.iter().fold(peak, |peak, sample| peak.max(sample.abs()));
    }
    (got, ticks * left.len(), peak)
}

fn main() {
    let Some(path) = std::env::args().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("usage: panel_play TUNE.sid");
        std::process::exit(2);
    };
    let params = sid_params::editing::editor_params();
    let values: Arc<[AtomicU64]> = params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect();
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(0)), Arc::new(Kept::new(ProgramChoice::default())));
    let monitor = Monitor::new();
    monitor.set_sample_rate(RATE);
    let mut ui = Ui::new(shared, params, Some(monitor.clone()), WIDTH, HEIGHT);
    ui.drop_files(&[path]);
    while ui.reading() {
        ui.tick();
    }
    let press = |ui: &mut Ui, x: f64| {
        ui.pointer_moved(x, 242.0, false);
        ui.button(true, 0);
        ui.button(false, 0);
    };
    println!("before PLAY: playing {}, {:?}", ui.playing(), listen(&mut ui, &monitor, 30));
    press(&mut ui, 286.0);
    let started = std::time::Instant::now();
    let heard = listen(&mut ui, &monitor, 120);
    println!("after PLAY: playing {}, {heard:?}, 2 s of sound in {:?}", ui.playing(), started.elapsed());
    press(&mut ui, 462.0);
    println!("after the next arrow: playing {}, subsong being read {}, {:?}", ui.playing(), ui.reading(), listen(&mut ui, &monitor, 60));
    press(&mut ui, 286.0);
    println!("after STOP: playing {}, {:?}", ui.playing(), listen(&mut ui, &monitor, 30));
}
