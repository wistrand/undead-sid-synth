//! The parameter table: IDs, ranges, labels and how each value lands in the instrument.
//!
//! Every parameter is a whole number in its plain form, so a host value maps to exactly
//! one register setting. Saved state stores those plain numbers by ID (`state.rs`).
//!
//! Never change an ID, or what a plain value means, once a build has been published: DAW
//! projects and their automation depend on both. New parameters take new IDs.

use sid_instrument::{Arp, ChipModel, Patch, Waveform, VOICES};

pub const MODEL: u32 = 0;
pub const LEVEL: u32 = 1;
pub const CUTOFF: u32 = 10;
pub const RESONANCE: u32 = 11;
pub const LOW_PASS: u32 = 12;
pub const BAND_PASS: u32 = 13;
pub const HIGH_PASS: u32 = 14;
pub const BEND_RANGE: u32 = 20;
/// The pitch wheel, as a parameter: VST3 delivers it through `IMidiMapping`
/// (`controller.rs`). It is not part of a sound: saved states never restore it.
pub const PITCH_BEND: u32 = 21;
/// A note played while exactly one other is held moves that voice to the new pitch
/// with no new attack ([crate::player::note_on]). Off, every note starts anew. How notes
/// are played, not part of a sound: a patch leaves it alone.
pub const LEGATO: u32 = 22;
/// How many chips play, 1 to 4: three voices and a filter each ([crate::chips]). How the
/// instance is set up, not part of a sound: a patch leaves it alone.
pub const CHIPS: u32 = 23;
/// How far the chips are spread over left and right, in percent. With one chip, nothing.
pub const SPREAD: u32 = 24;
/// Whether a note on a voice that still sounds starts on time
/// ([sid_instrument::Instrument::set_tight]) or up to 33 ms late, as the chip's envelope
/// has it. How notes are played, not part of a sound. On by default; a state from before
/// it existed means off (`sid-vst3`'s `state::decode`), so old projects play as they did.
pub const TIGHT: u32 = 25;
pub const VIBRATO_RATE: u32 = 30;
pub const VIBRATO_DEPTH: u32 = 31;
pub const VIBRATO_DELAY: u32 = 32;
pub const SWEEP_RATE: u32 = 33;
pub const SWEEP_DEPTH: u32 = 34;
pub const ARP: u32 = 35;
pub const ARP_SPEED: u32 = 36;
/// Where the pitch of a voice with RING or SYNC starts, in semitones from its own, and how
/// long it takes to get home. Not [SWEEP_RATE]'s sweep, which is the pulse width's.
pub const PITCH_SWEEP: u32 = 37;
pub const PITCH_SWEEP_TIME: u32 = 38;
/// The instrument as grains ([crate::grains]): notes play grains of one captured note of
/// the patch in place of the chip's voices. How the sound is played: a tune's patch leaves
/// all of these alone, a factory patch sets the switch, and the factory sounds written for
/// grains set the rest too. `GRAIN_SCAN` 0 stands still at `GRAIN_PLACE`.
pub const GRAINS: u32 = 40;
pub const GRAIN_LENGTH: u32 = 41;
pub const GRAIN_DENSITY: u32 = 42;
pub const GRAIN_SCATTER: u32 = 43;
pub const GRAIN_PLACE: u32 = 44;
pub const GRAIN_SCAN: u32 = 45;
pub const GRAIN_ATTACK: u32 = 46;
pub const GRAIN_DETUNE: u32 = 47;
/// A note's grains go through the sound once from where the key went down, and stop
/// at its end (`grains::Source`): for sounds that are struck or plucked. With
/// `GRAIN_SCAN` 0 a key is one stroke of `GRAIN_DENSITY` grains, each the sound from
/// `GRAIN_PLACE` to its end.
pub const GRAIN_ONCE: u32 = 48;
/// A key plays the three voice rows together, in one chip, where it plays one of them
/// otherwise (`sid_instrument::Patch::stack`). Part of the sound: a patch sets it.
pub const STACK: u32 = 49;
/// Voice parameters are `VOICE_BASE * (voice + 1) + offset`.
pub const VOICE_BASE: u32 = 100;
pub const V_WAVE: u32 = 0;
pub const V_TUNE: u32 = 1;
pub const V_WIDTH: u32 = 2;
pub const V_ATTACK: u32 = 3;
pub const V_DECAY: u32 = 4;
pub const V_SUSTAIN: u32 = 5;
pub const V_RELEASE: u32 = 6;
pub const V_FILTER: u32 = 7;
/// Ring modulation and hard sync by the voice before this one, which then plays no notes
/// ([sid_instrument::Patch::is_source]).
pub const V_RING: u32 = 8;
pub const V_SYNC: u32 = 9;
/// The row's pitch in cents on top of its tune (`sid_instrument::VoicePatch::fine`): two
/// rows a few cents apart beat. Part of the sound.
pub const V_FINE: u32 = 10;

#[derive(Clone, Copy)]
pub enum Kind {
    Number,
    Toggle,
    /// A list the host may show as a menu.
    Choice(&'static [&'static str]),
    /// A number shown as a fixed text per value (envelope times).
    Labeled(&'static [&'static str]),
}

pub struct ParamDef {
    pub id: u32,
    pub title: &'static str,
    pub short: &'static str,
    pub units: &'static str,
    pub min: i32,
    pub max: i32,
    pub default: i32,
    pub kind: Kind,
}

const MODELS: &[&str] = &["6581", "8580"];
const WAVES: &[&str] = &["Triangle", "Saw", "Pulse", "Noise"];
const ARPS: &[&str] = &["Off", "Octave", "Fifth", "Major", "Minor", "Major + Octave", "Minor + Octave"];
/// Datasheet envelope times per rate nibble.
const ATTACK_TIMES: &[&str] = &[
    "2 ms", "8 ms", "16 ms", "24 ms", "38 ms", "56 ms", "68 ms", "80 ms", "100 ms", "250 ms", "500 ms", "800 ms", "1 s", "3 s", "5 s", "8 s",
];
const DECAY_TIMES: &[&str] = &[
    "6 ms", "24 ms", "48 ms", "72 ms", "114 ms", "168 ms", "204 ms", "240 ms", "300 ms", "750 ms", "1.5 s", "2.4 s", "3 s", "9 s", "15 s", "24 s",
];
/// The sweep's times, and what each is in modulation ticks (50 a second).
const SWEEP_TIMES: &[&str] = &[
    "20 ms", "40 ms", "60 ms", "80 ms", "120 ms", "160 ms", "200 ms", "260 ms", "320 ms", "400 ms", "500 ms", "700 ms", "1 s", "1.5 s", "2 s", "3 s",
];
const SWEEP_TICKS: [u8; 16] = [1, 2, 3, 4, 6, 8, 10, 13, 16, 20, 25, 35, 50, 75, 100, 150];

const fn number(id: u32, title: &'static str, short: &'static str, units: &'static str, min: i32, max: i32, default: i32) -> ParamDef {
    ParamDef { id, title, short, units, min, max, default, kind: Kind::Number }
}

const fn time(id: u32, title: &'static str, short: &'static str, names: &'static [&'static str], default: i32) -> ParamDef {
    ParamDef { id, title, short, units: "", min: 0, max: 15, default, kind: Kind::Labeled(names) }
}

const fn toggle(id: u32, title: &'static str, short: &'static str) -> ParamDef {
    ParamDef { id, title, short, units: "", min: 0, max: 1, default: 0, kind: Kind::Toggle }
}

macro_rules! voice {
    ($n:literal, $voice:expr) => {
        [
            ParamDef {
                id: VOICE_BASE * ($voice + 1) + V_WAVE,
                title: concat!("V", $n, " Waveform"),
                short: concat!("V", $n, " Wave"),
                units: "",
                min: 0,
                max: 3,
                default: 2,
                kind: Kind::Choice(WAVES),
            },
            number(VOICE_BASE * ($voice + 1) + V_TUNE, concat!("V", $n, " Tune"), concat!("V", $n, " Tune"), "st", -24, 24, 0),
            number(VOICE_BASE * ($voice + 1) + V_WIDTH, concat!("V", $n, " Pulse Width"), concat!("V", $n, " PW"), "", 0, 4095, 2048),
            time(VOICE_BASE * ($voice + 1) + V_ATTACK, concat!("V", $n, " Attack"), concat!("V", $n, " A"), ATTACK_TIMES, 1),
            time(VOICE_BASE * ($voice + 1) + V_DECAY, concat!("V", $n, " Decay"), concat!("V", $n, " D"), DECAY_TIMES, 6),
            number(VOICE_BASE * ($voice + 1) + V_SUSTAIN, concat!("V", $n, " Sustain"), concat!("V", $n, " S"), "", 0, 15, 10),
            time(VOICE_BASE * ($voice + 1) + V_RELEASE, concat!("V", $n, " Release"), concat!("V", $n, " R"), DECAY_TIMES, 6),
            ParamDef {
                id: VOICE_BASE * ($voice + 1) + V_FILTER,
                title: concat!("V", $n, " To Filter"),
                short: concat!("V", $n, " Filt"),
                units: "",
                min: 0,
                max: 1,
                default: 1,
                kind: Kind::Toggle,
            },
            toggle(VOICE_BASE * ($voice + 1) + V_RING, concat!("V", $n, " Ring Mod"), concat!("V", $n, " Ring")),
            toggle(VOICE_BASE * ($voice + 1) + V_SYNC, concat!("V", $n, " Hard Sync"), concat!("V", $n, " Sync")),
            number(VOICE_BASE * ($voice + 1) + V_FINE, concat!("V", $n, " Fine Tune"), concat!("V", $n, " Fine"), "ct", -100, 100, 0),
        ]
    };
}

const GLOBAL_COUNT: usize = 32;
const VOICE_COUNT: usize = 11;

const GLOBALS: [ParamDef; GLOBAL_COUNT] = [
    ParamDef { id: MODEL, title: "Chip Model", short: "Model", units: "", min: 0, max: 1, default: 0, kind: Kind::Choice(MODELS) },
    number(LEVEL, "Output Level", "Level", "%", 0, 100, 70),
    number(CUTOFF, "Filter Cutoff", "Cutoff", "", 0, 2047, 1024),
    number(RESONANCE, "Filter Resonance", "Res", "", 0, 15, 0),
    toggle(LOW_PASS, "Low-pass", "LP"),
    toggle(BAND_PASS, "Band-pass", "BP"),
    toggle(HIGH_PASS, "High-pass", "HP"),
    number(BEND_RANGE, "Pitch Bend Range", "Bend Rng", "st", 0, 24, 2),
    number(PITCH_BEND, "Pitch Bend", "Bend", "", -8192, 8191, 0),
    // Modulation steps 50 times a second. Rate or depth 0 turns a part off.
    number(VIBRATO_RATE, "Vibrato Rate", "Vib Rate", "", 0, 15, 0),
    number(VIBRATO_DEPTH, "Vibrato Depth", "Vib Depth", "", 0, 15, 0),
    number(VIBRATO_DELAY, "Vibrato Delay", "Vib Delay", "", 0, 15, 0),
    number(SWEEP_RATE, "Pulse Sweep Rate", "PWM Rate", "", 0, 15, 0),
    number(SWEEP_DEPTH, "Pulse Sweep Depth", "PWM Depth", "", 0, 15, 0),
    ParamDef { id: ARP, title: "Arpeggio", short: "Arp", units: "", min: 0, max: 6, default: 0, kind: Kind::Choice(ARPS) },
    number(ARP_SPEED, "Arpeggio Speed", "Arp Speed", "ticks", 1, 16, 2),
    number(PITCH_SWEEP, "Pitch Sweep", "Ptch Swp", "st", -24, 24, 0),
    time(PITCH_SWEEP_TIME, "Pitch Sweep Time", "Swp Time", SWEEP_TIMES, 10),
    toggle(LEGATO, "Legato", "Legato"),
    ParamDef { id: TIGHT, title: "Tight Timing", short: "Tight", units: "", min: 0, max: 1, default: 1, kind: Kind::Toggle },
    number(CHIPS, "Chips", "Chips", "", 1, 4, 1),
    number(SPREAD, "Chip Spread", "Spread", "%", 0, 100, 0),
    toggle(GRAINS, "Grains", "Grains"),
    number(GRAIN_LENGTH, "Grain Length", "Gr Length", "ms", 20, 800, 360),
    // No unit: grains a second for each held note, and grains a key where a key is a stroke.
    number(GRAIN_DENSITY, "Grain Density", "Gr Dens", "", 1, 48, 24),
    number(GRAIN_SCATTER, "Grain Scatter", "Gr Scat", "ms", 0, 1000, 120),
    number(GRAIN_PLACE, "Grain Place", "Gr Place", "%", 0, 100, 15),
    number(GRAIN_SCAN, "Grain Scan", "Gr Scan", "%", 0, 100, 0),
    number(GRAIN_ATTACK, "Grain Attack", "Gr Attack", "%", 1, 99, 30),
    number(GRAIN_DETUNE, "Grain Detune", "Gr Detune", "ct", 0, 100, 12),
    toggle(GRAIN_ONCE, "Grain One Shot", "Gr Once"),
    toggle(STACK, "Stack Voices", "Stack"),
];
const VOICE_1: [ParamDef; VOICE_COUNT] = voice!("1", 0);
const VOICE_2: [ParamDef; VOICE_COUNT] = voice!("2", 1);
const VOICE_3: [ParamDef; VOICE_COUNT] = voice!("3", 2);

pub const COUNT: usize = GLOBAL_COUNT + VOICE_COUNT * VOICES;

/// The parameter at a host index: globals first, then the three voice rows. A host
/// addresses parameters by ID, never by index, so new ones may be added anywhere here.
pub fn def(index: usize) -> Option<&'static ParamDef> {
    if index < GLOBAL_COUNT {
        return GLOBALS.get(index);
    }
    let index = index - GLOBAL_COUNT;
    match index / VOICE_COUNT {
        0 => VOICE_1.get(index % VOICE_COUNT),
        1 => VOICE_2.get(index % VOICE_COUNT),
        2 => VOICE_3.get(index % VOICE_COUNT),
        _ => None,
    }
}

pub fn index_of(id: u32) -> Option<usize> {
    (0..COUNT).find(|&i| def(i).is_some_and(|d| d.id == id))
}

impl ParamDef {
    pub fn steps(&self) -> i32 {
        self.max - self.min
    }

    pub fn to_plain(&self, normalized: f64) -> i32 {
        let normalized = if normalized.is_nan() { 0.0 } else { normalized.clamp(0.0, 1.0) };
        self.min + (normalized * self.steps() as f64 + 0.5).floor() as i32
    }

    pub fn to_normalized(&self, plain: i32) -> f64 {
        (plain.clamp(self.min, self.max) - self.min) as f64 / self.steps() as f64
    }

    pub fn default_normalized(&self) -> f64 {
        self.to_normalized(self.default)
    }

    /// The text a host shows for a value.
    pub fn display(&self, normalized: f64) -> String {
        let plain = self.to_plain(normalized);
        match self.kind {
            Kind::Number => plain.to_string(),
            Kind::Toggle => if plain != 0 { "On" } else { "Off" }.to_string(),
            Kind::Choice(names) | Kind::Labeled(names) => names[(plain - self.min) as usize].to_string(),
        }
    }

    /// The value for text a user typed, if it names one.
    pub fn parse(&self, text: &str) -> Option<f64> {
        let text = text.trim();
        let plain = match self.kind {
            Kind::Choice(names) | Kind::Labeled(names) => names.iter().position(|n| n.eq_ignore_ascii_case(text)).map(|i| i as i32 + self.min),
            Kind::Toggle if text.eq_ignore_ascii_case("on") => Some(1),
            Kind::Toggle if text.eq_ignore_ascii_case("off") => Some(0),
            _ => None,
        }
        .or_else(|| text.parse::<f64>().ok().map(|v| v.round() as i32))?;
        Some(self.to_normalized(plain))
    }
}

/// Every parameter's default plain value, by index.
pub fn default_plain() -> [i32; COUNT] {
    std::array::from_fn(|index| def(index).map_or(0, |d| d.default))
}

/// What the parameters add up to: the plain values and the instrument state they mean.
#[derive(Clone, Copy)]
pub struct Settings {
    plain: [i32; COUNT],
    pub model: ChipModel,
    pub level: f32,
    pub patch: Patch,
    /// Pitch wheel position, -8192..=8191.
    pub bend: i32,
    /// Whether a note played over one held note is tied to it.
    pub legato: bool,
    /// Whether a note on a sounding voice starts on time.
    pub tight: bool,
    /// Chips playing, 1..=4.
    pub chips: usize,
    /// Their spread over left and right, 0 to 1.
    pub spread: f32,
    /// The instrument as grains.
    pub grains: crate::grains::GrainParams,
}

impl Settings {
    /// The state with every parameter at its default.
    pub fn new() -> Settings {
        Settings::from_plain(&default_plain())
    }

    pub fn from_plain(plain: &[i32; COUNT]) -> Settings {
        let mut settings = Settings { plain: [0; COUNT], model: ChipModel::Mos6581, level: 1.0, patch: Patch::default(), bend: 0, legato: false, tight: true, chips: 1, spread: 0.0, grains: crate::grains::GrainParams::new() };
        for (index, value) in plain.iter().enumerate() {
            settings.set_plain(index, *value);
        }
        settings
    }

    pub fn plain(&self) -> &[i32; COUNT] {
        &self.plain
    }

    /// Applies a normalized host value. Returns the parameter index and the plain value
    /// it became, or None for an unknown ID. No allocation.
    pub fn apply(&mut self, id: u32, normalized: f64) -> Option<(usize, i32)> {
        let index = index_of(id)?;
        let plain = def(index)?.to_plain(normalized);
        self.set_plain(index, plain);
        Some((index, plain))
    }

    /// Sets a parameter by index to a plain value, clamped to its range. No allocation.
    pub fn set_plain(&mut self, index: usize, plain: i32) {
        let Some(def) = def(index) else {
            return;
        };
        let plain = plain.clamp(def.min, def.max);
        self.plain[index] = plain;
        match def.id {
            MODEL => self.model = if plain == 0 { ChipModel::Mos6581 } else { ChipModel::Mos8580 },
            LEVEL => self.level = plain as f32 / 100.0,
            CUTOFF => self.patch.cutoff = plain as u16,
            RESONANCE => self.patch.resonance = plain as u8,
            LOW_PASS => self.patch.low_pass = plain != 0,
            BAND_PASS => self.patch.band_pass = plain != 0,
            HIGH_PASS => self.patch.high_pass = plain != 0,
            BEND_RANGE => self.patch.bend_range = plain as u8,
            LEGATO => self.legato = plain != 0,
            TIGHT => self.tight = plain != 0,
            CHIPS => self.chips = plain as usize,
            SPREAD => self.spread = plain as f32 / 100.0,
            PITCH_BEND => self.bend = plain,
            GRAINS => self.grains.on = plain != 0,
            GRAIN_LENGTH => self.grains.length_ms = plain as u32,
            GRAIN_DENSITY => self.grains.density = plain as u32,
            GRAIN_SCATTER => self.grains.scatter_ms = plain as u32,
            GRAIN_PLACE => self.grains.place = plain as u32,
            GRAIN_SCAN => self.grains.scan = plain as u32,
            GRAIN_ATTACK => self.grains.attack = plain as u32,
            GRAIN_DETUNE => self.grains.detune = plain as u32,
            GRAIN_ONCE => self.grains.once = plain != 0,
            STACK => self.patch.stack = plain != 0,
            VIBRATO_RATE => self.patch.modulation.vibrato_rate = plain as u8,
            VIBRATO_DEPTH => self.patch.modulation.vibrato_depth = plain as u8,
            VIBRATO_DELAY => self.patch.modulation.vibrato_delay = plain as u8,
            SWEEP_RATE => self.patch.modulation.sweep_rate = plain as u8,
            SWEEP_DEPTH => self.patch.modulation.sweep_depth = plain as u8,
            ARP => {
                self.patch.modulation.arp = match plain {
                    1 => Arp::Octave,
                    2 => Arp::Fifth,
                    3 => Arp::Major,
                    4 => Arp::Minor,
                    5 => Arp::MajorOctave,
                    6 => Arp::MinorOctave,
                    _ => Arp::Off,
                }
            }
            ARP_SPEED => self.patch.modulation.arp_speed = plain as u8,
            PITCH_SWEEP | PITCH_SWEEP_TIME => {
                let of = |id: u32| index_of(id).map_or(0, |index| self.plain[index]);
                let (from, time) = (of(PITCH_SWEEP), of(PITCH_SWEEP_TIME));
                self.patch.pitch_sweep = from as i8;
                // With nowhere to come from the time means nothing.
                self.patch.pitch_sweep_ticks = if from == 0 { 0 } else { SWEEP_TICKS[time as usize & 15] };
            }
            id => {
                let voice = &mut self.patch.voices[(id / VOICE_BASE - 1) as usize];
                match id % VOICE_BASE {
                    V_WAVE => {
                        voice.waveform = match plain {
                            0 => Waveform::Triangle,
                            1 => Waveform::Saw,
                            2 => Waveform::Pulse,
                            _ => Waveform::Noise,
                        }
                    }
                    V_TUNE => voice.tune = plain as i8,
                    V_WIDTH => voice.pulse_width = plain as u16,
                    V_ATTACK => voice.attack = plain as u8,
                    V_DECAY => voice.decay = plain as u8,
                    V_SUSTAIN => voice.sustain = plain as u8,
                    V_RELEASE => voice.release = plain as u8,
                    V_FILTER => voice.filtered = plain != 0,
                    V_RING => voice.ring = plain != 0,
                    V_SYNC => voice.sync = plain != 0,
                    V_FINE => voice.fine = plain as i8,
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_indexable() {
        for index in 0..COUNT {
            let def = def(index).expect("every index has a parameter");
            assert_eq!(index_of(def.id), Some(index), "{}", def.title);
            assert!(def.min < def.max && (def.min..=def.max).contains(&def.default), "{}", def.title);
            if let Kind::Choice(names) | Kind::Labeled(names) = def.kind {
                assert_eq!(names.len() as i32, def.steps() + 1, "{}", def.title);
            }
        }
        assert!(def(COUNT).is_none());
    }

    #[test]
    fn every_plain_value_survives_normalization_and_text() {
        for index in 0..COUNT {
            let def = def(index).unwrap();
            for plain in def.min..=def.max {
                let normalized = def.to_normalized(plain);
                assert_eq!(def.to_plain(normalized), plain, "{}", def.title);
                assert_eq!(def.parse(&def.display(normalized)), Some(normalized), "{} {}", def.title, plain);
            }
        }
    }

    /// docs/reference.html is written by hand. Every parameter has a row there with its
    /// name in the DAW, its range and its default; the voices share V1's rows.
    #[test]
    fn the_reference_page_has_every_parameter() {
        let page = include_str!("../../../docs/reference.html");
        for index in 0..COUNT {
            let def = def(index).unwrap();
            let show = |plain: i32| def.display(def.to_normalized(plain));
            let unit = if def.units.is_empty() { String::new() } else { format!(" {}", def.units) };
            let range = match def.kind {
                Kind::Toggle => "Off, On".to_string(),
                Kind::Choice(names) => names.join(", "),
                _ => format!("{} to {}{unit}", show(def.min), show(def.max)),
            };
            let name = def.title.replace("V2 ", "V1 ").replace("V3 ", "V1 ");
            let row = format!("<td>{name}</td><td>{range}</td><td>{}{unit}</td>", show(def.default));
            assert!(page.contains(&row), "docs/reference.html has no row with {row}");
        }
        let (front, readme) = (include_str!("../../../docs/index.html"), include_str!("../../../README.md"));
        let patches = format!("{} factory patches", crate::patches::FACTORY.len());
        for (name, text) in [("docs/reference.html", page), ("docs/index.html", front), ("README.md", readme)] {
            assert!(text.contains(&patches), "{name} does not say {patches}");
        }
        for (name, text) in [("docs/reference.html", page), ("docs/index.html", front)] {
            assert!(text.contains(&format!("All {COUNT} settings")), "{name} does not say {COUNT} settings");
        }
    }

    /// docs/sidsong-sound.md is written by hand: what a .sidsong file's track for this
    /// synth holds. Every parameter has a row there with its ID, its range and its default.
    #[test]
    fn the_sound_page_has_every_parameter() {
        let page = include_str!("../../../docs/sidsong-sound.md");
        for index in 0..COUNT {
            let def = def(index).unwrap();
            let (id, range, default) = (format!("`{}`", def.id), format!("| {} to {} ", def.min, def.max), def.default.to_string());
            let row = page.lines().find(|line| line.split('|').nth(1).is_some_and(|ids| ids.split(',').any(|one| one.trim() == id)));
            let row = row.unwrap_or_else(|| panic!("docs/sidsong-sound.md has no row for {id}, {}", def.title));
            assert!(row.contains(&range), "{row}: the range is {} to {}", def.min, def.max);
            assert_eq!(row.split('|').map(str::trim).filter(|cell| !cell.is_empty()).last(), Some(default.as_str()), "{row}");
        }
    }

    #[test]
    fn settings_follow_the_parameters() {
        let mut settings = Settings::new();
        assert_eq!(settings.patch, Patch::default());
        assert!((settings.level - 0.7).abs() < 1e-6);
        settings.apply(MODEL, 1.0);
        settings.apply(VOICE_BASE * 2 + V_TUNE, 0.0);
        settings.apply(VOICE_BASE * 3 + V_WAVE, 1.0);
        settings.apply(HIGH_PASS, 1.0);
        assert_eq!(settings.model, ChipModel::Mos8580);
        assert_eq!(settings.patch.voices[1].tune, -24);
        assert_eq!(settings.patch.voices[2].waveform, Waveform::Noise);
        assert!(settings.patch.high_pass);
        settings.apply(VOICE_BASE + V_FILTER, 0.0);
        settings.apply(ARP, 1.0);
        settings.apply(PITCH_BEND, 0.0);
        assert!(!settings.patch.voices[0].filtered && settings.patch.voices[1].filtered);
        assert_eq!(settings.patch.modulation.arp, Arp::MinorOctave);
        assert_eq!(settings.bend, -8192);
        // Ring and sync are their own switches: the filter's stays where it was.
        settings.apply(VOICE_BASE * 2 + V_RING, 1.0);
        settings.apply(VOICE_BASE * 3 + V_SYNC, 1.0);
        let voices = &settings.patch.voices;
        assert_eq!([0, 1, 2].map(|v| (voices[v].ring, voices[v].sync, voices[v].filtered)), [(false, false, false), (true, false, true), (false, true, true)]);
        // The sweep is off without a depth, whatever its time.
        settings.apply(PITCH_SWEEP_TIME, 1.0);
        assert_eq!((settings.patch.pitch_sweep, settings.patch.pitch_sweep_ticks), (0, 0));
        settings.apply(PITCH_SWEEP, 1.0);
        assert_eq!((settings.patch.pitch_sweep, settings.patch.pitch_sweep_ticks), (24, 150));
        assert!(settings.apply(9999, 0.5).is_none());
        // Rebuilding from the plain values gives the same state.
        let rebuilt = Settings::from_plain(settings.plain());
        assert_eq!(rebuilt.patch, settings.patch);
        assert_eq!(rebuilt.model, settings.model);
    }
}
