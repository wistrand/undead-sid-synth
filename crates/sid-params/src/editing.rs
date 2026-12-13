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
            name: patch.name.to_string(),
            values: patch.plain().filter_map(|(index, plain)| Some((index, params::def(index)?.to_normalized(plain)))).collect(),
            program: None,
        })
        .collect();
    EditorParams {
        infos,
        map,
        patches,
        #[cfg(feature = "tune")]
        load_tune: Some(load_tune),
        #[cfg(not(feature = "tune"))]
        load_tune: None,
        display: |index, value| match params::def(index) {
            Some(def) if def.units.is_empty() => def.display(value),
            Some(def) => format!("{} {}", def.display(value), def.units),
            None => String::new(),
        },
    }
}

/// Starts reading a `.sid` file's first subsong for its instruments: each a register
/// program on top of knob values that come as near as knobs can.
#[cfg(feature = "tune")]
fn load_tune(bytes: &[u8]) -> Result<Box<dyn sid_editor::TuneJob>, String> {
    if !(bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID")) {
        return Err("NOT A SID FILE".to_string());
    }
    Ok(Box::new(TuneReading { extraction: crate::tune::Extraction::new(bytes, 0)?, title: crate::tune::title(bytes) }))
}

#[cfg(feature = "tune")]
struct TuneReading {
    extraction: crate::tune::Extraction,
    title: String,
}

#[cfg(feature = "tune")]
impl sid_editor::TuneJob for TuneReading {
    fn step(&mut self) -> f32 {
        self.extraction.step()
    }

    fn finish(self: Box<Self>) -> Result<sid_editor::Tune, String> {
        let ranked = self.extraction.finish().map_err(|_| "NO INSTRUMENT FOUND".to_string())?;
        let patches = ranked.iter().map(|(patch, _)| PatchInfo { name: patch.name.clone(), values: crate::tune::to_knobs(patch).patch_values(), program: Some(crate::program::encode(&crate::tune::to_program(patch).0)) }).collect();
        Ok(sid_editor::Tune { title: self.title, patches })
    }
}

const _: () = assert!(crate::program::BYTES == sid_editor::PROGRAM_BYTES);
