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
            ring: index(base + params::V_RING),
            sync: index(base + params::V_SYNC),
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
        pitch_sweep: index(params::PITCH_SWEEP),
        pitch_sweep_time: index(params::PITCH_SWEEP_TIME),
        legato: index(params::LEGATO),
        tight: index(params::TIGHT),
        chips: index(params::CHIPS),
        spread: index(params::SPREAD),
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
        #[cfg(feature = "tune")]
        export_tune: Some(export_tune),
        #[cfg(not(feature = "tune"))]
        export_tune: None,
        #[cfg(feature = "tune")]
        play_tune: Some(play_tune),
        #[cfg(not(feature = "tune"))]
        play_tune: None,
        display: |index, value| match params::def(index) {
            Some(def) if def.units.is_empty() => def.display(value),
            Some(def) => format!("{} {}", def.display(value), def.units),
            None => String::new(),
        },
    }
}

/// Starts reading a dropped file for instruments, each a register program on top of knob
/// values that come as near as knobs can. A `.sid` file gives those of its first subsong;
/// a `.sidpatch` bank gives the patches it lists. Chosen by content, not by file name.
#[cfg(feature = "tune")]
fn load_tune(bytes: &[u8], subsong: u32) -> Result<Box<dyn sid_editor::TuneJob>, String> {
    if bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID") {
        let songs = crate::tune::songs(bytes);
        let song = subsong.min(songs - 1);
        return Ok(Box::new(TuneReading { extraction: crate::tune::Extraction::new(bytes, song)?, title: crate::tune::title(bytes), songs, song }));
    }
    match crate::tune::bank(bytes) {
        Some(found) => Ok(Box::new(BankReading { found })),
        None => Err("NOT A TUNE OR A PATCH BANK".to_string()),
    }
}

#[cfg(feature = "tune")]
struct Previewing {
    stream: sid_player::stream::TuneStream,
    /// What the stream reports of each call of the tune's code. Not used here.
    frames: Vec<sid_player::stream::Frame>,
}

#[cfg(feature = "tune")]
impl sid_editor::PreviewJob for Previewing {
    fn render(&mut self, out: &mut [f32]) -> Result<(), String> {
        self.frames.clear();
        self.stream.render(out, &mut self.frames)
    }
}

/// The tune itself, as it sounds on the chip its header asks for (a 6581 if it names
/// none): what the PLAY button plays.
#[cfg(feature = "tune")]
fn play_tune(bytes: &[u8], subsong: u32, rate: u32) -> Result<Box<dyn sid_editor::PreviewJob>, String> {
    // Header version 2 and up: bits 4 and 5 of the flags at 0x76 name the chip.
    let version = bytes.get(4..6).map_or(1, |field| u16::from_be_bytes([field[0], field[1]]));
    let wants_8580 = version >= 2 && bytes.get(0x77).is_some_and(|flags| flags >> 4 & 3 == 2);
    let model = if wants_8580 { sid_core::ChipModel::Mos8580 } else { sid_core::ChipModel::Mos6581 };
    let stream = sid_player::stream::TuneStream::new(bytes, Some(subsong), model, rate).map_err(|_| "CANNOT PLAY THIS TUNE".to_string())?;
    Ok(Box::new(Previewing { stream, frames: Vec::with_capacity(64) }))
}

#[cfg(feature = "tune")]
struct Exporting(crate::export::Export);

#[cfg(feature = "tune")]
impl sid_editor::ExportJob for Exporting {
    fn step(&mut self) -> f32 {
        self.0.step()
    }

    fn finish(self: Box<Self>) -> Result<Vec<u8>, String> {
        self.0.finish()?.zip().map_err(|error| format!("{error:?}"))
    }
}

/// The panel's export: the subsong's first `seconds` with both projects and the
/// tune's samples, without the tune's own sound (the user has the tune).
#[cfg(feature = "tune")]
fn export_tune(bytes: &[u8], subsong: u32, seconds: f64) -> Result<Box<dyn sid_editor::ExportJob>, String> {
    let extras = crate::export::Extras { reference: false, reaper: true, samples: true, ableton: true, replay: false };
    Ok(Box::new(Exporting(crate::export::Export::new(bytes, subsong, seconds, extras)?)))
}

/// A tune's or a bank's instruments as the editor's patches.
#[cfg(feature = "tune")]
fn patch_infos(found: &crate::tune::Instruments) -> Vec<PatchInfo> {
    (0..found.patches.len())
        .map(|index| PatchInfo {
            // What fits between the arrows and the footer's readout.
            name: found.patches[index].0.name.chars().take(crate::tune::NAME_CHARS).collect(),
            values: found.knobs(index).patch_values(),
            program: Some(crate::program::encode(&found.program(index).0)),
        })
        .collect()
}

/// A bank is parsed at the drop: there is nothing to do in slices.
#[cfg(feature = "tune")]
struct BankReading {
    found: crate::tune::Instruments,
}

#[cfg(feature = "tune")]
impl sid_editor::TuneJob for BankReading {
    fn step(&mut self) -> f32 {
        1.0
    }

    fn finish(self: Box<Self>) -> Result<sid_editor::Tune, String> {
        // No title: the editor shows the file's name.
        Ok(sid_editor::Tune { title: String::new(), patches: patch_infos(&self.found), songs: 1, song: 0 })
    }
}

#[cfg(feature = "tune")]
struct TuneReading {
    extraction: crate::tune::Extraction,
    title: String,
    songs: u32,
    song: u32,
}

#[cfg(feature = "tune")]
impl sid_editor::TuneJob for TuneReading {
    fn step(&mut self) -> f32 {
        self.extraction.step()
    }

    fn finish(self: Box<Self>) -> Result<sid_editor::Tune, String> {
        let found = self.extraction.finish().map_err(|_| "NO INSTRUMENT FOUND".to_string())?;
        let patches = patch_infos(&found);
        Ok(sid_editor::Tune { title: self.title, patches, songs: self.songs, song: self.song })
    }
}

const _: () = assert!(crate::program::BYTES == sid_editor::PROGRAM_BYTES);
