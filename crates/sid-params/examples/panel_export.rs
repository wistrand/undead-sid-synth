//! Drives the panel's export without a window: drops a .sid file, waits for it to be
//! read, presses EXPORT and waits for the archive in Documents/UndeadSID (set HOME to
//! send it elsewhere).
//!
//!   cargo run --release -p sid-params --features editor,tune --example panel_export -- TUNE.sid

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;

use sid_editor::ui::Ui;
use sid_editor::{Kept, ProgramChoice, Shared, HEIGHT, WIDTH};

fn main() {
    let Some(path) = std::env::args().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("usage: panel_export TUNE.sid");
        std::process::exit(2);
    };
    let params = sid_params::editing::editor_params();
    let values: Arc<[AtomicU64]> = params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect();
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(0)), Arc::new(Kept::new(ProgramChoice::default())));
    let mut ui = Ui::new(shared, params, None, WIDTH, HEIGHT);
    let mut picture = vec![0u32; (WIDTH * HEIGHT) as usize];
    ui.drop_files(&[path]);
    let mut ticks = 0;
    while ui.reading() {
        ui.tick();
        ticks += 1;
    }
    println!("read in {ticks} ticks");
    // The export button, in the panel's own pixels (the window is the panel's size).
    ui.pointer_moved(390.0, 242.0, false);
    ui.draw(&mut picture);
    let lit = picture.iter().filter(|pixel| **pixel != picture[0]).count();
    ui.button(true, 1000);
    ui.button(false, 1000);
    println!("exporting: {}, {lit} pixels drawn", ui.reading());
    ticks = 0;
    let started = std::time::Instant::now();
    let mut longest = std::time::Duration::ZERO;
    while ui.reading() {
        let before = std::time::Instant::now();
        ui.tick();
        longest = longest.max(before.elapsed());
        ticks += 1;
    }
    println!("exported in {ticks} ticks, {:?}, longest tick {longest:?}", started.elapsed());
}
