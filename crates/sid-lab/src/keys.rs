//! The analyzer's instruments as the front page's synth plays them, for the lab's keyboard:
//! each one's parameter values and register program, in the form the synth's audio thread
//! takes them (`synth_values` and `synth_program` in crates/sid-web/src/lib.rs). Made the
//! way the panel makes a dropped tune's patches (`sid_params::tune`), so a key sounds as
//! the plugin would play that instrument. Also their patch lines, as an export's bank has
//! them, for the lab's instrument editor, which plays an edited line the same way ([play]).

use std::fmt::Write as _;

use sid_params::{params, program, tune};
use sid_player::patch::Patch;
use sid_player::song::Song;

/// One instrument as the synth takes it: `{"values":[...],"program":[1,...]}`.
fn sound(patch: &Patch, frame_cycles: u32) -> String {
    let mut values: Vec<f64> = (0..params::COUNT).map(|index| params::def(index).map_or(0.0, |def| def.default_normalized())).collect();
    for (index, value) in tune::to_knobs(&tune::at_frame_rate(patch, frame_cycles)).patch_values() {
        values[index] = value;
    }
    let bytes = program::encode(&tune::to_program(patch, frame_cycles).0);
    let mut out = "{\"values\":[".to_string();
    for (index, value) in values.iter().enumerate() {
        let _ = write!(out, "{}{value}", if index > 0 { "," } else { "" });
    }
    out += "],\"program\":[1";
    for byte in bytes {
        let _ = write!(out, ",{byte}");
    }
    out + "]}"
}

/// `count`: parameters; `model`: the index of the chip model's; `filter`: those of the cutoff,
/// the resonance, low, band and high pass and the filter switch of voices 1 to 3, which the
/// page sets from its held filter bits; `patches`: for each of the song's instruments,
/// `values` (normalized, by index) and `program` (a byte saying there is one, then the
/// program's bytes). `frame`: the cycles a step of the programs lasts on the plugin's chip;
/// `rate`: the comment line a bank needs for that, or empty; `lines`: each instrument's
/// patch line, as the export's bank writes it.
pub fn json(song: &Song) -> String {
    let song = tune::on_pal(song.clone());
    let model = params::index_of(params::MODEL).unwrap_or(0);
    let filter = [params::CUTOFF, params::RESONANCE, params::LOW_PASS, params::BAND_PASS, params::HIGH_PASS]
        .into_iter()
        .chain((1..=3).map(|voice| params::VOICE_BASE * voice + params::V_FILTER))
        .map(|id| params::index_of(id).map_or("-1".to_string(), |index| index.to_string()))
        .collect::<Vec<_>>()
        .join(",");
    // The pitch bend and its range, for a MIDI keyboard's wheel or a Push's touch strip.
    let bend = [params::PITCH_BEND, params::BEND_RANGE].map(|id| params::index_of(id).map_or(-1, |index| index as i64));
    let rate = if song.frame_cycles as u64 != sid_player::PAL_FRAME_CYCLES { tune::bank_rate_comment(song.frame_cycles) } else { String::new() };
    let mut out = format!("{{\"count\":{},\"model\":{model},\"filter\":[{filter}],\"bend\":[{},{}],\"frame\":{},\"rate\":{},\"patches\":[", params::COUNT, bend[0], bend[1], song.frame_cycles, crate::notes::quoted(&rate));
    for (number, patch) in song.patches.iter().enumerate() {
        if number > 0 {
            out.push(',');
        }
        out += &sound(patch, song.frame_cycles);
    }
    out += "],\"lines\":[";
    for (number, patch) in song.patches.iter().enumerate() {
        let _ = write!(out, "{}{}", if number > 0 { "," } else { "" }, crate::notes::quoted(&patch.to_line()));
    }
    out + "]}"
}

/// An edited patch line as the synth takes it, its programs a step every `frame_cycles`; or
/// why it is no patch.
pub fn play(line: &str, frame_cycles: u32) -> Result<String, String> {
    match Patch::parse_line(line)? {
        Some(patch) if !patch.wave.is_empty() => Ok(sound(&patch, frame_cycles.max(1))),
        _ => Err("it has no waveform step".to_string()),
    }
}
