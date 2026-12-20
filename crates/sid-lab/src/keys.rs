//! The analyzer's instruments as the front page's synth plays them, for the lab's keyboard:
//! each one's parameter values and register program, in the form the synth's audio thread
//! takes them (`synth_values` and `synth_program` in crates/sid-web/src/lib.rs). Made the
//! way the panel makes a dropped tune's patches (`sid_params::tune`), so a key sounds as
//! the plugin would play that instrument.

use std::fmt::Write as _;

use sid_params::{params, program, tune};
use sid_player::song::Song;

/// `count`: parameters; `model`: the index of the chip model's; `filter`: those of the cutoff,
/// the resonance, low, band and high pass and the filter switch of voices 1 to 3, which the
/// page sets from its held filter bits; `patches`: for each of the
/// song's instruments, `values` (normalized, by index) and `program` (a byte saying there is
/// one, then the program's bytes).
pub fn json(song: &Song) -> String {
    let song = tune::on_pal(song.clone());
    let defaults: Vec<f64> = (0..params::COUNT).map(|index| params::def(index).map_or(0.0, |def| def.default_normalized())).collect();
    let model = params::index_of(params::MODEL).unwrap_or(0);
    let filter = [params::CUTOFF, params::RESONANCE, params::LOW_PASS, params::BAND_PASS, params::HIGH_PASS]
        .into_iter()
        .chain((1..=3).map(|voice| params::VOICE_BASE * voice + params::V_FILTER))
        .map(|id| params::index_of(id).map_or("-1".to_string(), |index| index.to_string()))
        .collect::<Vec<_>>()
        .join(",");
    let mut out = format!("{{\"count\":{},\"model\":{model},\"filter\":[{filter}],\"patches\":[", params::COUNT);
    for (number, patch) in song.patches.iter().enumerate() {
        let mut values = defaults.clone();
        for (index, value) in tune::to_knobs(&tune::at_frame_rate(patch, song.frame_cycles)).patch_values() {
            values[index] = value;
        }
        let bytes = program::encode(&tune::to_program(patch, song.frame_cycles).0);
        if number > 0 {
            out.push(',');
        }
        out += "{\"values\":[";
        for (index, value) in values.iter().enumerate() {
            let _ = write!(out, "{}{value}", if index > 0 { "," } else { "" });
        }
        out += "],\"program\":[1";
        for byte in bytes {
            let _ = write!(out, ",{byte}");
        }
        out += "]}";
    }
    out + "]}"
}
