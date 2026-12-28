//! Renders the panel without a window and writes it as a PNG, to check the layout.
//!
//!   cargo run -p sid-editor --example render_panel -- out.png [scale percent]

use sid_draw::{Canvas, Scale};
use sid_editor::monitor::{Frame, SCOPE_COLUMNS};
use sid_editor::panel::Panel;
use sid_editor::{EditorParams, ParamInfo, ParamMap, PatchInfo, VoiceMap, HEIGHT, WIDTH};

fn params() -> EditorParams {
    // A stand-in table with the plugin's shape: 15 globals, then 8 per voice.
    let global = [
        ("Chip Model", 1), ("Output Level", 100), ("Filter Cutoff", 2047), ("Filter Resonance", 15), ("Low-pass", 1), ("Band-pass", 1),
        ("High-pass", 1), ("Vibrato Rate", 15), ("Vibrato Depth", 15), ("Vibrato Delay", 15), ("Pulse Sweep Rate", 15),
        ("Pulse Sweep Depth", 15), ("Arpeggio", 6), ("Arpeggio Speed", 15), ("Pitch Bend Range", 24),
    ];
    let voice = [("Waveform", 3), ("Tune", 48), ("Pulse Width", 4095), ("Attack", 15), ("Decay", 15), ("Sustain", 15), ("Release", 15), ("To Filter", 1)];
    let mut infos: Vec<ParamInfo> = global.iter().map(|(title, steps)| ParamInfo { id: 0, title, default: 0.5, steps: *steps }).collect();
    for _ in 0..3 {
        infos.extend(voice.iter().map(|(title, steps)| ParamInfo { id: 0, title, default: 0.5, steps: *steps }));
    }
    infos.push(ParamInfo { id: 0, title: "Legato", default: 0.0, steps: 1 });
    infos.push(ParamInfo { id: 0, title: "Chips", default: 0.0, steps: 3 });
    infos.push(ParamInfo { id: 0, title: "Chip Spread", default: 0.0, steps: 100 });
    for _ in 0..6 {
        infos.push(ParamInfo { id: 0, title: "Ring or Sync", default: 0.0, steps: 1 });
    }
    infos.push(ParamInfo { id: 0, title: "Pitch Sweep", default: 0.5, steps: 48 });
    infos.push(ParamInfo { id: 0, title: "Pitch Sweep Time", default: 0.5, steps: 15 });
    infos.push(ParamInfo { id: 0, title: "Tight Timing", default: 1.0, steps: 1 });
    // The grains page: 51 to 58.
    for (title, steps) in [("Grains", 1), ("Grain Length", 780), ("Grain Density", 47), ("Grain Scatter", 1000), ("Grain Place", 100), ("Grain Scan", 100), ("Grain Attack", 98), ("Grain Detune", 100), ("Grain One Shot", 1), ("Stack Voices", 1), ("V1 Fine Tune", 200), ("V2 Fine Tune", 200), ("V3 Fine Tune", 200)] {
        infos.push(ParamInfo { id: 0, title, default: 0.3, steps });
    }
    let row = |base: usize| VoiceMap { wave: base, tune: base + 1, fine: 61 + (base - 15) / 8, width: base + 2, attack: base + 3, decay: base + 4, sustain: base + 5, release: base + 6, filter: base + 7, ring: 42 + (base - 15) / 8, sync: 45 + (base - 15) / 8 };
    let map = ParamMap {
        model: 0, level: 1, cutoff: 2, resonance: 3, low_pass: 4, band_pass: 5, high_pass: 6,
        vibrato_rate: 7, vibrato_depth: 8, vibrato_delay: 9, sweep_rate: 10, sweep_depth: 11, arp: 12, arp_speed: 13, bend_range: 14,
        legato: 39,
        tight: 50,
        stack: 60,
        chips: 40,
        spread: 41,
        pitch_sweep: 48,
        pitch_sweep_time: 49,
        grains: sid_editor::GrainMap { on: 51, length: 52, density: 53, scatter: 54, place: 55, scan: 56, attack: 57, detune: 58, once: 59 },
        voices: [row(15), row(23), row(31)],
    };
    let patches = vec![PatchInfo { name: "NIGHT DRIVE".to_string(), values: vec![(2, 0.0)], program: None }];
    let grain_presets = ["AMBER", "GLASS", "RAIN", "ORBIT", "PAD", "DEEP", "SINGLE"].map(|name| PatchInfo { name: name.to_string(), values: Vec::new(), program: None }).to_vec();
    EditorParams { infos, map, patches, grain_presets, load_tune: None, join_tune: None, export_tune: None, play_tune: None, display: |_, value| format!("{:.0}%", value * 100.0) }
}

/// A PNG with stored (uncompressed) deflate blocks: no dependency needed.
fn png(width: u32, height: u32, pixels: &[u32]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= *byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        for pixel in row {
            raw.extend_from_slice(&[(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(blocks.peek().is_none() as u8);
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&(b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("usage: render_panel out.png [scale percent]");
    let percent: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(100);
    let (width, height) = (WIDTH * percent / 100, HEIGHT * percent / 100);

    let mut panel = Panel::new(params());
    // A third argument "grains": the grains page.
    if args.get(2).is_some_and(|page| page == "grains") {
        panel.page = sid_editor::panel::GRAINS;
    }
    let mut pixels = vec![0u32; (width * height) as usize];
    let mut canvas = Canvas::new(&mut pixels, width as usize, height as usize, Scale::from_percent(percent));
    panel.draw_static(&mut canvas);
    // Varied values, so every state of every control shows.
    let value = |param: usize| match param {
        0 => 1.0,
        4 => 1.0,
        15 => 2.0 / 3.0,
        22 | 38 => 1.0,
        23 => 1.0 / 3.0,
        31 => 1.0,
        _ => ((param * 37) % 100) as f64 / 100.0,
    };
    // A made-up monitor picture: a pulse wave and three envelope levels.
    let mut frame = Frame { scope: [(0, 0); SCOPE_COLUMNS], envelopes: [255, 140, 30], notes: [60, 64, 70, 255, 255, 255, 255, 255, 255, 255, 255, 255] };
    for (column, slot) in frame.scope.iter_mut().enumerate() {
        *slot = match column % 24 {
            0 | 12 => (-9, 9),
            1..=11 => (9, 9),
            _ => (-9, -9),
        };
    }
    panel.draw_dynamic(&mut canvas, &value, panel.controls.iter().position(|c| c.param == 2), Some(&frame), Some(72), 0, Some(48), false);
    panel.draw_page(&mut canvas, false);
    if panel.page == sid_editor::panel::GRAINS {
        panel.draw_capture(&mut canvas, false);
        panel.draw_presets(&mut canvas, Some(1));
        // Made-up grains: the position at a third, the sound two thirds of the recording.
        let mut words = [0u64; sid_editor::monitor::GRAIN_WORDS];
        words[0] = 5 | 21_000 << 16 | 44_000 << 32 | 1 << 63;
        for (index, word) in words[1..6].iter_mut().enumerate() {
            let index = index as u64;
            *word = (12_000 + index * 4_500) | 9_000 << 16 | (index * 13_000) << 32 | (index * 3 + 1) << 48;
        }
        panel.draw_grains(&mut canvas, &words, true, 7);
    }
    std::fs::write(path, png(width, height, &pixels)).expect("write png");
}
