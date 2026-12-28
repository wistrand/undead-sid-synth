//! The web page's pictures of the panel: the plugin's own panel code with the real
//! parameters, a patch and held notes, at twice its base size, without a window.
//! scripts/build-shots.sh turns them into docs/*.png.
//!
//!   panel_shots OUT_DIR TUNE.sid

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;

use sid_editor::monitor::Monitor;
use sid_editor::ui::Ui;
use sid_editor::{Kept, ProgramChoice, Shared, HEIGHT, WIDTH};

/// Blocks of 256 samples into the tune the picture of the back is taken.
const PLAYING_BLOCKS: u64 = 1180;

fn shot(out: &std::path::Path, patch: &str, notes: &[u8], tune: Option<&std::path::Path>, back: bool, grains: bool) {
    let params = sid_params::editing::editor_params();
    let chosen = params.patches.iter().find(|one| one.name == patch).expect("a factory patch").clone();
    let values: Vec<f64> = params.infos.iter().enumerate().map(|(index, info)| chosen.values.iter().find(|(at, _)| *at == index).map_or(info.default, |(_, value)| *value)).collect();
    let mut player = sid_params::player::Player::new(44_100);
    values.iter().enumerate().for_each(|(index, value)| player.set_value(index, *value));
    let monitor = Monitor::new();
    let table: Arc<[AtomicU64]> = values.iter().map(|value| AtomicU64::new(value.to_bits())).collect();
    let shared = Shared::new(table, Arc::new(AtomicUsize::new(0)), Arc::new(Kept::new(ProgramChoice::default())));
    let (width, height) = (WIDTH * 2, HEIGHT * 2);
    let mut ui = Ui::new(shared, params, Some(monitor.clone()), width, height);
    if let Some(tune) = tune {
        ui.drop_files(&[tune.to_path_buf()]);
        while ui.reading() {
            ui.tick();
        }
        // Past the message that says how many instruments it found.
        (0..600).for_each(|_| {
            ui.tick();
        });
    }
    if grains {
        // The note the grains are of, and the button to their page.
        player.capture_grains(44_100);
        ui.pointer_moved(74.0 * 2.0, 37.0 * 2.0, false);
        ui.button(true, 0);
        ui.button(false, 0);
        ui.pointer_left();
    }
    if back {
        // PLAY, then the logo.
        for (x, y) in [(286.0, 242.0), (27.0, 26.0)] {
            ui.pointer_moved(x * 2.0, y * 2.0, false);
            ui.button(true, 0);
            ui.button(false, 0);
        }
        ui.pointer_left();
    }
    let mut block = [0.0f32; 256];
    notes.iter().for_each(|note| player.note(*note, true));
    // The tune until all three of its voices sound; a held note until it has settled.
    for step in 0..if back { PLAYING_BLOCKS } else { 120 } {
        player.render(&mut block);
        let mut other = block;
        monitor.preview_mix(&mut block, &mut other);
        monitor.push(&block, player.envelopes(), player.notes());
        if grains {
            monitor.push_grains(&player.grain_view());
        }
        monitor.push_chips(&player.registers().map(|(registers, envelopes)| sid_editor::monitor::Chip { registers, envelopes }));
        ui.tick_at(step * 256 * 1000 / 44_100);
    }
    let mut picture = vec![0u32; (width * height) as usize];
    if !back {
        ui.tick();
    }
    ui.draw(&mut picture);
    let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
    ppm.extend(picture.iter().flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]));
    std::fs::write(out, ppm).expect("the picture file");
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let (Some(dir), Some(tune)) = (args.next(), args.next()) else {
        eprintln!("usage: panel_shots OUT_DIR TUNE.sid");
        std::process::exit(2);
    };
    shot(&dir.join("panel.ppm"), "NIGHT DRIVE", &[60, 63, 67], None, false, false);
    shot(&dir.join("ring.ppm"), "SYNC LEAD", &[60], None, false, false);
    shot(&dir.join("tune.ppm"), "INIT", &[], Some(&tune), false, false);
    shot(&dir.join("back.ppm"), "INIT", &[], Some(&tune), true, false);
    shot(&dir.join("grains.ppm"), "GRAIN STRINGS", &[55, 62, 67], None, false, true);
}
