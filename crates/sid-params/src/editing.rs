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
            fine: index(base + params::V_FINE),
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
        stack: index(params::STACK),
        chips: index(params::CHIPS),
        spread: index(params::SPREAD),
        grains: sid_editor::GrainMap {
            on: index(params::GRAINS),
            length: index(params::GRAIN_LENGTH),
            density: index(params::GRAIN_DENSITY),
            scatter: index(params::GRAIN_SCATTER),
            place: index(params::GRAIN_PLACE),
            scan: index(params::GRAIN_SCAN),
            attack: index(params::GRAIN_ATTACK),
            detune: index(params::GRAIN_DETUNE),
            once: index(params::GRAIN_ONCE),
        },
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
    // The grains page's presets, as the values their knobs take.
    let grain_presets = crate::grains::PRESETS
        .iter()
        .map(|(name, values, attack)| {
            let ids = [params::GRAIN_LENGTH, params::GRAIN_DENSITY, params::GRAIN_SCATTER, params::GRAIN_SCAN, params::GRAIN_DETUNE];
            // A preset is a stream: with ONCE left on from a stroke its density would be the
            // grains of one key.
            let pairs = ids.into_iter().zip(*values).chain(attack.map(|attack| (params::GRAIN_ATTACK, attack))).chain([(params::GRAIN_ONCE, 0)]);
            let values = pairs.filter_map(|(id, plain)| params::index_of(id).and_then(|at| params::def(at).map(|def| (at, def.to_normalized(plain))))).collect();
            PatchInfo { name: name.to_string(), values, program: None }
        })
        .collect();
    EditorParams {
        infos,
        map,
        patches,
        grain_presets,
        #[cfg(feature = "tune")]
        load_tune: Some(load_tune),
        #[cfg(feature = "tune")]
        join_tune: Some(|mus, second| sid_player::mus_host::join(mus, second)),
        #[cfg(not(feature = "tune"))]
        load_tune: None,
        #[cfg(not(feature = "tune"))]
        join_tune: None,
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
/// values that come as near as knobs can. A `.sid` file gives those of the subsong asked for;
/// a `.sidpatch` bank gives the patches it lists. Chosen by content, not by file name.
#[cfg(feature = "tune")]
fn load_tune(bytes: &[u8], subsong: u32) -> Result<Box<dyn sid_editor::TuneJob>, String> {
    if bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID") {
        let songs = crate::tune::songs(bytes);
        let song = if subsong == sid_editor::START_SONG { crate::tune::start_song(bytes) } else { subsong.min(songs - 1) };
        return Ok(Box::new(TuneReading { extraction: crate::tune::Extraction::new(bytes, song)?, title: crate::tune::title(bytes), songs, song, chip: chip_of(bytes), ntsc: sid_player::psid::Psid::parse_any(bytes).is_ok_and(|head| head.video == sid_player::Video::Ntsc), six: false }));
    }
    if let Some(found) = crate::tune::bank(bytes) {
        return Ok(Box::new(BankReading { found }));
    }
    // Sidplayer music, a `.MUS` file: known by its layout, after everything that says
    // what it is. One song, and its header is made up (`tune::header`).
    if sid_player::mus_host::looks_like(bytes) {
        let head = crate::tune::header(bytes).map_err(|error| error.find("no rule for").map_or("CANNOT PLAY THIS MUS FILE".to_string(), |at| error[at..].to_uppercase()))?;
        return Ok(Box::new(TuneReading { extraction: crate::tune::Extraction::new(bytes, 0)?, title: head.name.clone(), songs: 1, song: 0, chip: None, ntsc: head.video == sid_player::Video::Ntsc, six: head.sids > 1 }));
    }
    Err("NOT A TUNE OR A PATCH BANK".to_string())
}

#[cfg(feature = "tune")]
struct Previewing {
    player: crate::preview::TunePlayer,
    made_for: Option<&'static str>,
}

#[cfg(feature = "tune")]
impl sid_editor::PreviewJob for Previewing {
    fn render(&mut self, out: &mut [f32]) -> Result<(), String> {
        self.player.render(out)
    }

    fn registers(&self) -> [u8; 25] {
        self.player.registers()
    }

    fn envelopes(&self) -> Option<[u8; 3]> {
        Some(self.player.envelopes())
    }

    fn set_model(&mut self, choice: usize) {
        self.player.set_model(if choice == 0 { sid_core::ChipModel::Mos6581 } else { sid_core::ChipModel::Mos8580 });
    }

    fn model(&self) -> &'static str {
        match self.player.model() {
            sid_core::ChipModel::Mos6581 => "6581",
            sid_core::ChipModel::Mos8580 => "8580",
        }
    }

    fn made_for(&self) -> Option<&'static str> {
        self.made_for
    }
}

/// The chip a `.sid` file's header asks for, as the chip model parameter's choice; None if
/// it names none or says that both will do.
#[cfg(feature = "tune")]
fn chip_of(bytes: &[u8]) -> Option<usize> {
    match sid_player::psid::Psid::parse_any(bytes).ok()?.model? {
        sid_core::ChipModel::Mos6581 => Some(0),
        sid_core::ChipModel::Mos8580 => Some(1),
    }
}

/// The tune itself: what the PLAY button plays. On the chip the panel has, which the
/// editor sets; the one the file's header asks for, if it asks for one, is told.
#[cfg(feature = "tune")]
fn play_tune(bytes: &[u8], subsong: u32, rate: u32) -> Result<Box<dyn sid_editor::PreviewJob>, String> {
    let made_for = chip_of(bytes).map(|choice| if choice == 0 { "6581" } else { "8580" });
    let player = crate::preview::TunePlayer::new(bytes, subsong, sid_core::ChipModel::Mos6581, rate).map_err(|_| "CANNOT PLAY THIS TUNE".to_string())?;
    Ok(Box::new(Previewing { player, made_for }))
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
        Ok(sid_editor::Tune { title: String::new(), patches: patch_infos(&self.found), songs: 1, song: 0, chip: None, ntsc: false, six: false })
    }
}

#[cfg(feature = "tune")]
struct TuneReading {
    extraction: crate::tune::Extraction,
    title: String,
    songs: u32,
    song: u32,
    chip: Option<usize>,
    ntsc: bool,
    six: bool,
}

#[cfg(feature = "tune")]
impl sid_editor::TuneJob for TuneReading {
    fn step(&mut self) -> f32 {
        self.extraction.step()
    }

    fn finish(self: Box<Self>) -> Result<sid_editor::Tune, String> {
        // A tune that only plays samples has no instruments. It is a tune all the same.
        let patches = self.extraction.finish().map_or_else(|_| Vec::new(), |found| patch_infos(&found));
        Ok(sid_editor::Tune { title: self.title, patches, songs: self.songs, song: self.song, chip: self.chip, ntsc: self.ntsc, six: self.six })
    }
}

const _: () = assert!(crate::program::BYTES == sid_editor::PROGRAM_BYTES);

#[cfg(all(test, feature = "tune"))]
mod tests {
    use super::*;
    use sid_editor::{monitor::Monitor, ui::Ui, Kept, ProgramChoice, Shared};
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    use std::sync::Arc;

    fn editor(width: u32, height: u32) -> Ui {
        let params = editor_params();
        let values: Arc<[AtomicU64]> = params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect();
        let shared = Shared::new(values, Arc::new(AtomicUsize::new(0)), Arc::new(Kept::new(ProgramChoice::default())));
        Ui::new(shared, params, Some(Monitor::new()), width, height)
    }

    /// A .sid file can hold anything. An opcode that halts the processor ended the editor
    /// up to v2026.12.1 (found 2026-12-15).
    #[test]
    fn a_tune_that_halts_the_processor_leaves_the_editor_working() {
        // Init at $1000, play at $1003; first a halt in the one, then in the other.
        for code in [[0x02, 0x60, 0x60, 0x60], [0x60, 0x60, 0x60, 0x02]] {
            let mut tune = vec![0u8; 0x7C];
            tune[..4].copy_from_slice(b"PSID");
            for (at, word) in [(4, 2u16), (6, 0x7C), (8, 0x1000), (10, 0x1000), (12, 0x1003), (14, 1), (16, 1)] {
                tune[at..at + 2].copy_from_slice(&word.to_be_bytes());
            }
            tune.extend(code);
            let mut ui = editor(480, 422);
            ui.drop_tune("halt.sid", &tune);
            for _ in 0..10_000 {
                if !ui.reading() {
                    break;
                }
                ui.tick();
            }
            assert!(!ui.reading());
            assert!(ui.draw(&mut vec![0; 480 * 422]));
        }
    }

    /// A tune that only plays samples gives no instruments, and was refused for it up to
    /// v2026.12.2: it could not be played either.
    #[test]
    fn a_tune_without_instruments_can_be_played_on_the_panels_chip_and_level() {
        let mut tune = vec![0u8; 0x7C];
        tune[..4].copy_from_slice(b"PSID");
        for (at, word) in [(4, 2u16), (6, 0x7C), (8, 0x1000), (10, 0x1000), (12, 0x1001), (14, 1), (16, 1)] {
            tune[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
        // Init: RTS. Play: the volume up and down 255 times (LDX #0; loop: TXA, AND #15,
        // STA $D418, INX, BNE loop; RTS).
        tune.extend([0x60, 0xA2, 0x00, 0x8A, 0x29, 0x0F, 0x8D, 0x18, 0xD4, 0xE8, 0xD0, 0xF7, 0x60]);
        let params = editor_params();
        let (model, level, factory) = (params.map.model, params.map.level, params.patches.len());
        let values: Arc<[AtomicU64]> = params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect();
        let kept = Arc::new(Kept::new(ProgramChoice::default()));
        let shared = Shared::new(values.clone(), Arc::new(AtomicUsize::new(factory + 3)), kept.clone());
        let monitor = Monitor::new();
        let mut ui = Ui::new(shared.clone(), params, Some(monitor.clone()), 480, 422);
        ui.drop_tune("samples.sid", &tune);
        while ui.reading() {
            ui.tick();
        }
        assert_eq!(shared.patch(), 0);
        // Nothing of it can be saved, so the panel does not say so; a sound that a reopened
        // project brought from another tune is still there.
        assert!(!ui.holds_tune_data());
        kept.set_label("lead\nAnother Tune");
        assert!(ui.holds_tune_data());
        kept.set_label("");
        let loudest = |ui: &mut Ui| {
            let (mut block, mut peak) = ([0.0f32; 800], 0.0f32);
            for tick in 0..60 {
                ui.tick();
                let count = monitor.preview_take(&mut block);
                // Past what was rendered before a change.
                if tick > 30 {
                    peak = block[..count].iter().fold(peak, |peak, sample| peak.max(sample.abs()));
                }
            }
            peak
        };
        // PLAY.
        ui.pointer_moved(286.0, 242.0, false);
        ui.button(true, 0);
        ui.button(false, 0);
        assert!(ui.playing());
        let full = loudest(&mut ui);
        assert!(full > 0.01, "{full}");
        values[level].store(0.35f64.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let half = loudest(&mut ui);
        assert!((half / full - 0.5).abs() < 0.05, "{full} {half}");
        // The volume register is far louder on a 6581 than on an 8580.
        values[model].store(1f64.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let other = loudest(&mut ui);
        assert!(ui.playing() && other < half * 0.8, "{half} {other}");
    }

    /// The chip is chosen when a file comes in, not by PLAY and not by another subsong.
    #[test]
    fn a_new_tune_sets_the_chip_it_was_made_for() {
        let params = editor_params();
        let model = params.map.model;
        let values: Arc<[AtomicU64]> = params.infos.iter().map(|info| AtomicU64::new(info.default.to_bits())).collect();
        let shared = Shared::new(values.clone(), Arc::new(AtomicUsize::new(0)), Arc::new(Kept::new(ProgramChoice::default())));
        let mut ui = Ui::new(shared.clone(), params, Some(Monitor::new()), 480, 422);
        let drop = |ui: &mut Ui, flags: u8| {
            let mut tune = vec![0u8; 0x7C];
            tune[..4].copy_from_slice(b"PSID");
            for (at, word) in [(4, 2u16), (6, 0x7C), (8, 0x1000), (10, 0x1000), (12, 0x1001), (14, 2), (16, 1)] {
                tune[at..at + 2].copy_from_slice(&word.to_be_bytes());
            }
            tune[0x77] = flags;
            tune.extend([0x60, 0x60]);
            ui.drop_tune("chip.sid", &tune);
            while ui.reading() {
                ui.tick();
            }
        };
        let press = |ui: &mut Ui, x: f64| {
            ui.pointer_moved(x, 242.0, false);
            ui.button(true, 0);
            ui.button(false, 0);
        };
        drop(&mut ui, 0x20);
        assert_eq!(shared.value(model), 1.0);
        // The user's choice stays through PLAY and through the next subsong.
        values[model].store(0f64.to_bits(), std::sync::atomic::Ordering::Relaxed);
        press(&mut ui, 286.0);
        assert!(ui.playing());
        press(&mut ui, 462.0);
        for _ in 0..2_000 {
            ui.tick();
        }
        assert_eq!((ui.song(), shared.value(model)), (1, 0.0));
        // Either chip, or none named: the panel's stays.
        values[model].store(1f64.to_bits(), std::sync::atomic::Ordering::Relaxed);
        for flags in [0x00, 0x30] {
            drop(&mut ui, flags);
            assert_eq!(shared.value(model), 1.0);
        }
        drop(&mut ui, 0x10);
        assert_eq!(shared.value(model), 0.0);
    }

    #[test]
    fn a_window_without_an_area_draws_nothing() {
        for (width, height) in [(0, 0), (0, 5), (5, 0)] {
            assert!(!editor(width, height).draw(&mut []));
        }
    }
}
