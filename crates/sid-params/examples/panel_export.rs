//! Drives the panel's export without a window: drops a .sid file, waits for it to be
//! read, presses EXPORT and waits for the archive in Documents/UndeadSID (set HOME to
//! send it elsewhere).
//!
//!   cargo run --release -p sid-params --features editor,tune --example panel_export -- TUNE.sid [+-...]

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
    // PANEL_LABEL="name|title" with PANEL_PPM: the panel as a reloaded project shows it,
    // with a program and its label and no patch list. Nothing is dropped or exported.
    if let (Ok(label), Some(file)) = (std::env::var("PANEL_LABEL"), std::env::var_os("PANEL_PPM")) {
        let mut held = [0u8; sid_editor::PROGRAM_BYTES];
        (held[0], held[1]) = (3, 1);
        let kept = Arc::new(Kept::new(ProgramChoice { held: Some(held), on: true }));
        kept.set_label(&label.replace('|', "\n"));
        let shared = Shared::new(params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect(), Arc::new(AtomicUsize::new(0)), kept);
        let mut ui = Ui::new(shared, params, None, WIDTH, HEIGHT);
        let mut picture = vec![0u32; (WIDTH * HEIGHT) as usize];
        ui.draw(&mut picture);
        let mut ppm = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
        ppm.extend(picture.iter().flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]));
        std::fs::write(file, ppm).expect("the picture file");
        return;
    }
    let mut ui = Ui::new(shared, params, None, WIDTH, HEIGHT);
    let mut picture = vec![0u32; (WIDTH * HEIGHT) as usize];
    ui.drop_files(&[path]);
    let mut ticks = 0;
    while ui.reading() {
        ui.tick();
        ticks += 1;
    }
    println!("read in {ticks} ticks");
    // With a second argument, first step through the subsongs: `+` presses the next
    // arrow, `-` the previous, once for each character.
    for way in std::env::args().nth(2).unwrap_or_default().chars() {
        ui.pointer_moved(if way == '-' { 426.0 } else { 462.0 }, 242.0, false);
        ui.button(true, 500);
        ui.button(false, 500);
        ticks = 0;
        while ui.reading() {
            ui.tick();
            ticks += 1;
        }
        println!("subsong {} read in {ticks} ticks", ui.song() + 1);
    }
    // PANEL_LENGTH=N presses the export's length N times first (1, 3, 5 minutes, around).
    for _ in 0..std::env::var("PANEL_LENGTH").ok().and_then(|presses| presses.parse().ok()).unwrap_or(0) {
        ui.pointer_moved(456.0, 256.0, false);
        ui.button(true, 800);
        ui.button(false, 800);
    }
    // The export button, in the panel's own pixels (the window is the panel's size).
    ui.pointer_moved(390.0, 242.0, false);
    ui.draw(&mut picture);
    let lit = picture.iter().filter(|pixel| **pixel != picture[0]).count();
    // PANEL_PPM=FILE writes the picture, to look at the buttons.
    if let Some(file) = std::env::var_os("PANEL_PPM") {
        let mut ppm = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
        ppm.extend(picture.iter().flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]));
        std::fs::write(file, ppm).expect("the picture file");
    }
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
