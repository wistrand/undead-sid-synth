//! Writes a trial Ableton Live set: two tracks with a few hand-made notes each and
//! different plugin settings. For checking that Live opens what `sid_params::ableton`
//! writes. Nothing in it comes from a tune.
//!
//!   cargo run --release -p sid-params --example ableton_trial -- OUT.als

use sid_params::ableton::{set, SetTrack};
use sid_params::params;
use sid_params::reaper::plugin_state;

fn quantity(mut value: u32, out: &mut Vec<u8>) {
    let mut bytes = vec![(value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        bytes.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.extend(bytes.iter().rev());
}

/// A note track: every key for 400 ticks, 500 apart.
fn track(keys: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut wait = 0;
    for key in keys {
        quantity(wait, &mut body);
        body.extend([0x90, *key, 100]);
        quantity(400, &mut body);
        body.extend([0x80, *key, 0]);
        wait = 100;
    }
    body.extend([0x00, 0xFF, 0x2F, 0x00]);
    body
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: ableton_trial OUT.als");
        std::process::exit(2);
    };
    // 1000 ticks a quarter, half a second a quarter: 120 quarters a minute.
    let mut midi = b"MThd".to_vec();
    midi.extend([0, 0, 0, 6, 0, 1, 0, 3, 0x03, 0xE8]);
    let tempo = vec![0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20, 0x00, 0xFF, 0x2F, 0x00];
    for body in [tempo, track(&[48, 48, 55, 48, 51, 48, 55, 58]), track(&[72, 75, 79, 84, 79, 75, 72, 67])] {
        midi.extend(b"MTrk");
        midi.extend((body.len() as u32).to_be_bytes());
        midi.extend(body);
    }
    let mut bass = params::default_plain();
    let mut lead = params::default_plain();
    // Told apart by ear and in the editor: the lead on the other chip model and louder.
    if let Some(at) = params::index_of(params::MODEL) {
        lead[at] = 1;
    }
    if let Some(at) = params::index_of(params::LEVEL) {
        bass[at] = 50;
        lead[at] = 90;
    }
    let tracks = [SetTrack { name: "01 bass".to_string(), state: plugin_state(&bass, None), plain: bass }, SetTrack { name: "02 lead".to_string(), state: plugin_state(&lead, None), plain: lead }];
    let Some(bytes) = set(&midi, 4.0, &tracks, "") else {
        eprintln!("the MIDI bytes were not taken");
        std::process::exit(1);
    };
    if let Err(error) = std::fs::write(&path, &bytes) {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    }
    println!("{path}: {} bytes", bytes.len());
}
