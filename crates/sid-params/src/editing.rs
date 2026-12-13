//! The plugin's parameters and factory patches in the form the editor takes them. Shared
//! by the VST3 view and the standalone player.

use sid_editor::{EditorParams, ParamInfo, ParamMap, PatchInfo, VoiceMap};

use crate::params;

/// The parameter table as the editor wants it: one entry per parameter index, and which
/// index each panel control edits.
pub fn editor_params() -> EditorParams {
    let infos = (0..params::COUNT)
        .filter_map(params::def)
        .map(|def| ParamInfo { id: def.id, title: def.title, default: def.default_normalized(), steps: def.steps() as u32 })
        .collect();
    let index = |id: u32| params::index_of(id).unwrap_or(0);
    let voice = |n: u32| {
        let base = params::VOICE_BASE * (n + 1);
        VoiceMap {
            wave: index(base + params::V_WAVE),
            tune: index(base + params::V_TUNE),
            width: index(base + params::V_WIDTH),
            attack: index(base + params::V_ATTACK),
            decay: index(base + params::V_DECAY),
            sustain: index(base + params::V_SUSTAIN),
            release: index(base + params::V_RELEASE),
            filter: index(base + params::V_FILTER),
        }
    };
    let map = ParamMap {
        model: index(params::MODEL),
        level: index(params::LEVEL),
        cutoff: index(params::CUTOFF),
        resonance: index(params::RESONANCE),
        low_pass: index(params::LOW_PASS),
        band_pass: index(params::BAND_PASS),
        high_pass: index(params::HIGH_PASS),
        vibrato_rate: index(params::VIBRATO_RATE),
        vibrato_depth: index(params::VIBRATO_DEPTH),
        vibrato_delay: index(params::VIBRATO_DELAY),
        sweep_rate: index(params::SWEEP_RATE),
        sweep_depth: index(params::SWEEP_DEPTH),
        arp: index(params::ARP),
        arp_speed: index(params::ARP_SPEED),
        bend_range: index(params::BEND_RANGE),
        voices: [voice(0), voice(1), voice(2)],
    };
    let patches = crate::patches::FACTORY
        .iter()
        .map(|patch| PatchInfo {
            name: patch.name,
            values: patch.plain().filter_map(|(index, plain)| Some((index, params::def(index)?.to_normalized(plain)))).collect(),
        })
        .collect();
    EditorParams {
        infos,
        map,
        patches,
        display: |index, value| match params::def(index) {
            Some(def) if def.units.is_empty() => def.display(value),
            Some(def) => format!("{} {}", def.display(value), def.units),
            None => String::new(),
        },
    }
}
