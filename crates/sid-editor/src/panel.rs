//! The panel: where every control is, how it is drawn and what a click at a point hits.
//!
//! Pure drawing and geometry in logical pixels, with no window: it can be rendered into
//! any buffer (the `render_panel` example writes a PNG). `ui.rs` owns the pointer state
//! and calls this.
//!
//! Layout follows agent_docs/architecture-editor.md: header, three voice rows, the
//! shared filter, the modulation row, the keyboard and a footer with the patch selector and
//! the value being edited. The monitor's grid and bar outlines are static; its trace and
//! levels come from a [Frame] taken from the audio thread's ring.

use sid_draw::{text_width, Bitmap, Canvas, Color};

use crate::monitor::{Frame, SCOPE_COLUMNS};
use crate::{EditorParams, HEIGHT, WIDTH};

pub mod back;

// The dark color scale of the undead-sid pages (docs/style.css in the undead-sid
// repository), one color per voice.
pub const BG: Color = 0x000E_0D1A;
pub const PANEL: Color = 0x0017_162A;
pub const BORDER: Color = 0x002F_2C55;
pub const TEXT: Color = 0x00E8_E6F5;
pub const MUTED: Color = 0x009A_96BD;
/// A control that is not in charge right now: gray, with none of the panel's hue.
pub const DISABLED: Color = 0x0046_464E;
/// The pointer and ring of such a knob: readable, plainly not lit.
pub const DISABLED_INK: Color = 0x006A_6A74;
pub const ACCENT: Color = 0x008B_7FF0;
pub const ACCENT_2: Color = 0x00B5_ACFF;
const VOICE_COLORS: [Color; 3] = [0x00FF_9E64, 0x007E_E0A2, 0x006C_C5FF];

const W: i32 = WIDTH as i32;
const H: i32 = HEIGHT as i32;

const KNOB_RADIUS: i32 = 11;
/// A knob is grabbed by its label too: 47 wide in the 52 between knob columns, and down
/// past the label's 7 rows.
const KNOB_PAD_X: i32 = 9;
const KNOB_PAD_BOTTOM: i32 = 11;
/// A knob turns from seven o'clock to five o'clock.
const SWEEP_START: f32 = 225.0;
const SWEEP: f32 = 270.0;

const HEADER_Y: i32 = 8;
const ROW_Y: [i32; 3] = [56, 114, 172];
const ROW_H: i32 = 56;
const FILTER_Y: i32 = 232;
const MOD_Y: i32 = 290;
/// Where the name of a dropped tune goes: right of the filter's knobs, with room for the
/// 32 characters a tune's title can have.
const TUNE_X: i32 = 272;
/// Shown while the instance holds patches or a program taken from a tune. Says what is
/// the case and leaves the judgement to the user; INSTALL.md says the rest.
const TUNE_NOTICE: [&str; 2] = ["HOLDS DATA DERIVED FROM A TUNE.", "IT IS SAVED WITH YOUR PROJECT."];
/// The program switch, right of the TUNE label: x, y, width, height.
const PROGRAM_SWITCH: [i32; 4] = [TUNE_X + 34, FILTER_Y + 3, 56, 15];
/// The export's length, at the right end of the title's row: x, y, width, height. A
/// press goes to the next of [EXPORT_MINUTES].
const LENGTH_BUTTON: [i32; 4] = [W - 12 - 23, FILTER_Y + 18, 23, 13];
/// The lengths an export from the panel can have, in minutes.
pub const EXPORT_MINUTES: [u32; 3] = [1, 3, 5];
/// The play button, where the TUNE label is when there is nothing to play with.
const PLAY_BUTTON: [i32; 4] = [TUNE_X, PROGRAM_SWITCH[1], 29, PROGRAM_SWITCH[3]];
/// The subsong stepper, at the row's right end: x, y, width, height. An arrow of
/// [SONG_ARROW] at each end and the subsong's number between them.
const SONG_STEPPER: [i32; 4] = [W - 12 - 48, PROGRAM_SWITCH[1], 48, PROGRAM_SWITCH[3]];
const SONG_ARROW: i32 = 13;
/// The export button, right of the program switch: x, y, width, height.
const EXPORT_BUTTON: [i32; 4] = [PROGRAM_SWITCH[0] + PROGRAM_SWITCH[2] + 6, PROGRAM_SWITCH[1], 46, PROGRAM_SWITCH[3]];
/// Knob columns of the modulation row: the six above and two more to their left.
const MOD_X: [i32; 8] = [72, 124, 176, 228, 280, 332, 384, 436];
const FOOTER_Y: i32 = 396;
/// The previous and next patch buttons: as large as the footer allows, since they are
/// the controls used most.
const PATCH_W: i32 = 34;
const PATCH_H: i32 = 16;
/// The legato switch, at the footer's right end under the keys it changes: x and width.
const LEGATO_X: i32 = W - 12 - LEGATO_W;
const LEGATO_W: i32 = 40;
/// Left of it, whether notes on sounding voices start on time.
const TIGHT_W: i32 = 34;
const TIGHT_X: i32 = LEGATO_X - 4 - TIGHT_W;
/// Where the footer's readout starts, and where it has to end: left of the clock label.
const READOUT_X: i32 = 200;
/// The spread of the chips over left and right, left of the two switches: a bar that
/// is dragged like a knob. x and width.
const SPREAD_W: i32 = 30;
const SPREAD_X: i32 = TIGHT_X - 4 - SPREAD_W;
const READOUT_END: i32 = SPREAD_X - 6;
/// Where the patch name starts, right of the two buttons.
const PATCH_NAME_X: i32 = 12 + 2 * (PATCH_W + 2) + 6;

// The keyboard: seven octaves and a top C, MIDI notes 24 (C1) to 108 (C8).
const KEYS_Y: i32 = 352;
const KEYS_X: i32 = 15;
const WHITE_KEYS: i32 = 50;
const WHITE_W: i32 = 9;
const WHITE_H: i32 = 36;
const BLACK_W: i32 = 5;
const BLACK_H: i32 = 22;
const LOWEST_NOTE: i32 = 24;
const WHITE_SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

fn white_note(index: i32) -> u8 {
    (LOWEST_NOTE + 12 * (index / 7) + WHITE_SEMITONES[(index % 7) as usize]) as u8
}

/// Whether a black key sits between white key `index` and the next one.
fn has_black(index: i32) -> bool {
    index + 1 < WHITE_KEYS && !matches!(index % 7, 2 | 6)
}

fn black_x(index: i32) -> i32 {
    KEYS_X + (index + 1) * WHITE_W - BLACK_W / 2 - 1
}
/// Knob columns shared by the voice rows and the filter row.
const KNOB_X: [i32; 6] = [176, 228, 280, 332, 384, 436];
/// A voice row has seven knobs between the same ends.
const VOICE_KNOB_X: [i32; 7] = [176, 219, 263, 306, 349, 393, 436];
const BUTTON_X: i32 = 44;
/// RING and SYNC, beside a voice's FILTER switch.
const CROSS_X: i32 = BUTTON_X + 48;
const CROSS_W: i32 = 31;
/// Clear of the first knob's label, which starts at x 48.
const SWEEP_BAR_X: i32 = 11;
const SWEEP_BAR_W: i32 = 33;
const MONITOR: [i32; 4] = [184, 12, 160, 36];
/// The scope inside the monitor: its width in columns, and its height either side of
/// the center line.
const SCOPE_W: i32 = SCOPE_COLUMNS as i32 + 2;
pub const SCOPE_HALF: i32 = 15;
const BAR_H: i32 = 18;

// The undead-sid logo (docs/logo.svg in the undead-sid repository), redrawn on a 30x30
// pixel grid: its 240-unit artboard divided by eight, strokes two pixels wide.
const LOGO_SIZE: i32 = 30;
const LOGO_CORNER: i32 = 6;
const LOGO_BACK: Color = ACCENT;
const LOGO_LEAD: Color = 0x004B_419F;
const LOGO_INK: Color = BG;

/// The logo alone as a picture, for a window's icon: its side in pixels at `percent` of
/// the panel's size, and its pixels as `0xAARRGGBB`, clear round the corners.
pub fn logo_icon(percent: u32) -> (u32, Vec<u32>) {
    // No color of the logo: what is left of it after drawing is outside the logo.
    const CLEAR: u32 = 0x00FF_00FF;
    let side = (LOGO_SIZE as u32 * percent / 100) as usize;
    let mut pixels = vec![CLEAR; side * side];
    draw_logo(&mut Canvas::new(&mut pixels, side, side, sid_draw::Scale::from_percent(percent)), 0, 0);
    (side as u32, pixels.into_iter().map(|pixel| if pixel == CLEAR { 0 } else { pixel | 0xFF00_0000 }).collect())
}

/// The logo with its top left at `(x, y)`: a pulse wave on a rounded square.
fn draw_logo(canvas: &mut Canvas, x: i32, y: i32) {
    let (size, r) = (LOGO_SIZE, LOGO_CORNER);
    canvas.fill_rect(x + r, y, size - 2 * r, size, LOGO_BACK);
    canvas.fill_rect(x, y + r, size, size - 2 * r, LOGO_BACK);
    for (cx, cy) in [(r, r), (size - 1 - r, r), (r, size - 1 - r), (size - 1 - r, size - 1 - r)] {
        canvas.fill_circle(x + cx, y + cy, r, LOGO_BACK);
    }
    // The lead-in, then the pulse: up, across, down, across, up, across.
    canvas.fill_rect(x + 4, y + 14, 7, 2, LOGO_LEAD);
    for (rx, ry, rw, rh) in [(11, 10, 2, 6), (11, 10, 6, 2), (15, 10, 2, 11), (15, 19, 7, 2), (20, 10, 2, 11), (20, 10, 6, 2)] {
        canvas.fill_rect(x + rx, y + ry, rw, rh, LOGO_INK);
    }
}

#[rustfmt::skip]
const WAVE_ICONS: [[u32; 5]; 4] = [
    // Triangle, saw, pulse, noise: 12 bits wide.
    [0b000100000001, 0b001010000010, 0b010001000100, 0b100000101000, 0b000000010000],
    [0b000010000100, 0b000110001100, 0b001010010100, 0b010010100100, 0b100011000100],
    [0b111100011110, 0b100100010010, 0b100100010010, 0b100100010010, 0b100111110011],
    [0b100101000101, 0b010001010100, 0b101010001001, 0b001001010010, 0b100010100101],
];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Knob,
    /// A button that sets the parameter to this plain step.
    Radio(u32),
    /// A button that flips a two-state parameter.
    Toggle,
    /// A button that steps to the previous (-1) or next (1) factory patch.
    Patch(i32),
}

/// What a button shows.
#[derive(Clone, Copy)]
enum Face {
    Text(&'static str),
    Wave(usize),
}

/// What makes a control do nothing.
#[derive(Clone, Copy)]
enum Idle {
    Never,
    /// The voice's waveform parameter is not at this step.
    UnlessWave(usize, i64),
    /// One chip plays (the chip count parameter): nothing to spread.
    AtOneChip(usize),
    /// No voice has ring or sync on: nothing to sweep.
    NoCarrier,
}

#[derive(Clone, Copy)]
pub struct Control {
    /// Index into the shared value table.
    pub param: usize,
    pub kind: Kind,
    /// Hit rectangle, in logical pixels.
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    face: Face,
    color: Color,
    /// The page it is on: [FRONT], [GRAINS] or [EVERY].
    page: u8,
    /// When the control does nothing and is drawn dim.
    idle: Idle,
    /// The voice row whose sound it shapes, if it is one voice's: dim while that voice is
    /// the source of another, which is heard in its place.
    sound_of: Option<usize>,
    /// A register program decides this in place of the control: drawn dim while one plays.
    overridden: bool,
    /// A knob drawn as a bar that fills with its value, its label inside.
    bar: bool,
    /// A bar that fills from its middle: a value with a sign.
    signed: bool,
    /// How far the grab area reaches beyond the rectangle: to each side, and below it
    /// over the label. Zero for buttons.
    pad_x: i32,
    pad_bottom: i32,
}

/// The front's pages: the voices, and the instrument as grains. Header, filter, keys and
/// footer are on both.
pub const FRONT: u8 = 0;
pub const GRAINS: u8 = 1;
const EVERY: u8 = 2;
/// The button that goes from one page to the other, under the wordmark: x, y, width, height.
const PAGE_BUTTON: [i32; 4] = [52, HEADER_Y + 23, 44, 13];
/// The picture of the grains that sound, where the modulation row is on the other page.
const GRAIN_PICTURE: [i32; 4] = [12, MOD_Y + 16, W - 24, KEYS_Y - 8 - (MOD_Y + 16)];
/// The first of the grains page's presets, beside the title: x, y, width, height. The
/// others follow to the right, 2 apart.
const PRESET_BUTTON: [i32; 4] = [104, ROW_Y[0] + 11, 50, 15];
/// The button that captures the grains' note again, on the grains page.
const CAPTURE_BUTTON: [i32; 4] = [14, ROW_Y[2] + 37, 64, 15];

pub struct Panel {
    pub controls: Vec<Control>,
    pub params: EditorParams,
    /// The page that shows: [FRONT] or [GRAINS].
    pub page: u8,
}

fn knob(param: usize, cx: i32, cy: i32, label: &'static str, color: Color) -> Control {
    let half = KNOB_RADIUS + 3;
    Control { param, kind: Kind::Knob, x: cx - half, y: cy - half, w: 2 * half + 1, h: 2 * half + 1, face: Face::Text(label), color, page: FRONT, idle: Idle::Never, sound_of: None, overridden: false, bar: false, signed: false, pad_x: KNOB_PAD_X, pad_bottom: KNOB_PAD_BOTTOM }
}

fn button(param: usize, kind: Kind, x: i32, y: i32, w: i32, face: Face, color: Color) -> Control {
    Control { param, kind, x, y, w, h: 15, face, color, page: FRONT, idle: Idle::Never, sound_of: None, overridden: false, bar: false, signed: false, pad_x: 0, pad_bottom: 0 }
}

impl Panel {
    pub fn new(params: EditorParams) -> Panel {
        let map = params.map;
        let mut controls = Vec::new();

        // Beside the button to the grains page, and read with it, "GRAINS ON": the Grains
        // switch, so that it does not take a change of page (user, 2026-12-28).
        controls.push(Control { h: PAGE_BUTTON[3], ..button(map.grains.on, Kind::Toggle, PAGE_BUTTON[0] + PAGE_BUTTON[2] + 3, PAGE_BUTTON[1], 20, Face::Text("ON"), ACCENT_2) });
        // Header: chip model and master level.
        controls.push(button(map.model, Kind::Radio(0), 352, HEADER_Y + 6, 30, Face::Text("6581"), TEXT));
        controls.push(button(map.model, Kind::Radio(1), 384, HEADER_Y + 6, 30, Face::Text("8580"), TEXT));
        // How many chips play, under the choice of chip: three voices more with each.
        for (i, label) in ["X1", "X2", "X3", "X4"].into_iter().enumerate() {
            controls.push(button(map.chips, Kind::Radio(i as u32), 352 + i as i32 * 16, HEADER_Y + 23, 14, Face::Text(label), TEXT));
        }
        controls.push(knob(map.level, 444, HEADER_Y + 18, "LEVEL", TEXT));

        for (row, voice) in map.voices.iter().enumerate() {
            let (y, color) = (ROW_Y[row], VOICE_COLORS[row]);
            for wave in 0..4 {
                controls.push(Control { sound_of: Some(row), ..button(voice.wave, Kind::Radio(wave as u32), BUTTON_X + wave * 24, y + 14, 22, Face::Wave(wave as usize), color) });
            }
            // Modulated by the voice before it. Ahead of the knobs: the first one's grab
            // area reaches over the end of SYNC.
            controls.push(Control { idle: Idle::UnlessWave(voice.wave, 0), ..button(voice.ring, Kind::Toggle, CROSS_X, y + 34, CROSS_W, Face::Text("RING"), color) });
            controls.push(button(voice.sync, Kind::Toggle, CROSS_X + CROSS_W + 2, y + 34, CROSS_W, Face::Text("SYNC"), color));
            let knobs = [(voice.tune, "TUNE"), (voice.fine, "FINE"), (voice.width, "WIDTH"), (voice.attack, "ATK"), (voice.decay, "DEC"), (voice.sustain, "SUS"), (voice.release, "REL")];
            for (column, (param, label)) in knobs.into_iter().enumerate() {
                let mut control = knob(param, VOICE_KNOB_X[column], y + 20, label, color);
                if column == 2 {
                    control.idle = Idle::UnlessWave(voice.wave, 2);
                }
                // A source's tune still counts: it sets the interval.
                control.sound_of = (column > 1).then_some(row);
                controls.push(control);
            }
            // Whether this voice goes through the shared filter.
            controls.push(Control { sound_of: Some(row), ..button(voice.filter, Kind::Toggle, BUTTON_X, y + 34, 46, Face::Text("FILTER"), color) });
        }

        let filters = [(map.low_pass, "LP"), (map.band_pass, "BP"), (map.high_pass, "HP")];
        for (i, (param, label)) in filters.into_iter().enumerate() {
            controls.push(button(param, Kind::Toggle, BUTTON_X + i as i32 * 32, FILTER_Y + 14, 30, Face::Text(label), TEXT));
        }
        // In the header, after the grains' switch: a key plays the three rows together.
        // On both pages: it is part of the sound with or without grains. First beside
        // RECAPTURE, then under the filter's outputs, where it read as the filter's
        // (user, 2026-12-28).
        controls.push(Control { h: PAGE_BUTTON[3], ..button(map.stack, Kind::Toggle, PAGE_BUTTON[0] + PAGE_BUTTON[2] + 3 + 20 + 3, PAGE_BUTTON[1], 34, Face::Text("STACK"), TEXT) });
        controls.push(knob(map.cutoff, KNOB_X[0], FILTER_Y + 20, "CUTOFF", TEXT));
        controls.push(knob(map.resonance, KNOB_X[1], FILTER_Y + 20, "RES", TEXT));

        // The pitch sweep of the voices with ring or sync: the row's knobs fill it, so it
        // is two bars under the row's name.
        for (i, (param, label)) in [(map.pitch_sweep, "SWEEP"), (map.pitch_sweep_time, "TIME")].into_iter().enumerate() {
            controls.push(Control { kind: Kind::Knob, bar: true, signed: i == 0, idle: Idle::NoCarrier, ..button(param, Kind::Toggle, SWEEP_BAR_X, MOD_Y + 15 + i as i32 * 17, SWEEP_BAR_W, Face::Text(label), TEXT) });
        }
        // Modulation, shared by the three voices, and the pitch wheel's range.
        let modulation = [
            (map.vibrato_rate, "VIB RATE"),
            (map.vibrato_depth, "VIB DEP"),
            (map.vibrato_delay, "VIB DLY"),
            (map.sweep_rate, "PWM RATE"),
            (map.sweep_depth, "PWM DEP"),
            (map.arp, "ARP"),
            (map.arp_speed, "ARP SPD"),
            (map.bend_range, "BEND"),
        ];
        for (column, (param, label)) in modulation.into_iter().enumerate() {
            controls.push(knob(param, MOD_X[column], MOD_Y + 20, label, TEXT));
        }

        // How the keys are played: beside them, not among the knobs of the sound.
        controls.push(button(map.legato, Kind::Toggle, LEGATO_X, FOOTER_Y + 4, LEGATO_W, Face::Text("LEGATO"), TEXT));
        controls.push(button(map.tight, Kind::Toggle, TIGHT_X, FOOTER_Y + 4, TIGHT_W, Face::Text("TIGHT"), TEXT));
        controls.push(Control { kind: Kind::Knob, bar: true, idle: Idle::AtOneChip(map.chips), ..button(map.spread, Kind::Toggle, SPREAD_X, FOOTER_Y + 4, SPREAD_W, Face::Text("WIDE"), TEXT) });

        if !params.patches.is_empty() {
            for (i, step) in [-1, 1].into_iter().enumerate() {
                let x = 12 + i as i32 * (PATCH_W + 2);
                controls.push(Control { h: PATCH_H, ..button(usize::MAX, Kind::Patch(step), x, FOOTER_Y + 3, PATCH_W, Face::Text(""), TEXT) });
            }
        }

        // What a register program decides for itself: waveform, pulse width, modulation.

        let mut programmed = vec![map.vibrato_rate, map.vibrato_depth, map.vibrato_delay, map.sweep_rate, map.sweep_depth, map.arp, map.arp_speed, map.pitch_sweep, map.pitch_sweep_time];

        programmed.extend(map.voices.iter().flat_map(|voice| [voice.wave, voice.width, voice.ring, voice.sync]));

        for control in &mut controls {

            control.overridden = !matches!(control.kind, Kind::Patch(_)) && programmed.contains(&control.param);

        }

        // On both pages: the header's, the filter's and the footer's.
        let every = [map.model, map.chips, map.level, map.low_pass, map.band_pass, map.high_pass, map.cutoff, map.resonance, map.legato, map.tight, map.spread, map.stack];
        for control in &mut controls {
            if matches!(control.kind, Kind::Patch(_)) || every.contains(&control.param) {
                control.page = EVERY;
            }
        }
        // The grains page: the switch, and a row of knobs where the second voice is.
        let grains = map.grains;
        controls.push(Control { page: GRAINS, ..button(grains.on, Kind::Toggle, BUTTON_X, ROW_Y[1] + 14, 46, Face::Text("GRAINS"), ACCENT_2) });
        // Under it: a note goes through the sound once.
        controls.push(Control { page: GRAINS, ..button(grains.once, Kind::Toggle, BUTTON_X, ROW_Y[1] + 32, 46, Face::Text("ONCE"), ACCENT_2) });
        let knobs = [(grains.length, "LENGTH"), (grains.density, "DENSITY"), (grains.scatter, "SCATTER"), (grains.place, "PLACE"), (grains.scan, "SCAN"), (grains.attack, "ATTACK"), (grains.detune, "DETUNE")];
        for (column, (param, label)) in knobs.into_iter().enumerate() {
            controls.push(Control { page: GRAINS, ..knob(param, MOD_X[column + 1], ROW_Y[1] + 20, label, ACCENT_2) });
        }

        Panel { controls, params, page: FRONT }
    }

    fn shows(&self, control: &Control) -> bool {
        control.page == EVERY || control.page == self.page
    }

    /// Whether the point is on the button that changes the page, which [Panel::draw_page] draws.
    pub fn page_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = PAGE_BUTTON;
        x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    /// The button to the other page: it names where it goes.
    pub fn draw_page(&self, canvas: &mut Canvas, highlighted: bool) {
        let [x, y, w, h] = PAGE_BUTTON;
        let text = if self.page == GRAINS { "VOICES" } else { "GRAINS" };
        canvas.fill_rect(x, y, w, h, BG);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width(text)) / 2 + 1, y + 3, text, ACCENT_2);
    }

    /// The grains that sound, on the grains page: the captured note from left to right, the
    /// part that is its sound brighter, the position as a line, and a bar for each grain
    /// from where it starts, as long as it is, the part it has played filled
    /// (`sid_params::grains::Source::view` packs the words). With no note captured it says so.
    /// `left_out`: grains left out in the last second for want of a free chip.
    pub fn draw_grains(&self, canvas: &mut Canvas, words: &[u64; crate::monitor::GRAIN_WORDS], on: bool, left_out: u32) {
        let [x, y, w, h] = GRAIN_PICTURE;
        canvas.fill_rect(x, y, w, h, BG);
        canvas.frame_rect(x, y, w, h, BORDER);
        if words[0] >> 63 == 0 {
            let text = if on { "THE NOTE IS BEING CAPTURED" } else { "SWITCH GRAINS ON TO CAPTURE A NOTE OF THE SOUND" };
            canvas.text(x + (w - text_width(text)) / 2, y + h / 2 - 3, text, MUTED);
            return;
        }
        let at = |share: u64| x + 1 + ((share & 0xFFFF) as i32 * (w - 3)) / 65_535;
        let (count, cursor, sound) = ((words[0] & 0xFFFF) as usize, at(words[0] >> 16), at(words[0] >> 32));
        // The sound, and after it the stretch that only dies away.
        canvas.fill_rect(x + 1, y + h - 3, sound - x - 1, 2, ACCENT);
        canvas.fill_rect(cursor, y + 1, 1, h - 2, TEXT);
        for word in words[1..].iter().take(count) {
            let (from, long, played, serial) = (at(*word), ((word >> 16 & 0xFFFF) as i32 * (w - 3)) / 65_535, (word >> 32 & 0xFFFF) as i32, (word >> 48) as i32);
            let to = (from + long.max(1)).min(x + w - 1);
            // Its row from its number alone, so that it stays where it is while it plays.
            let row = y + 3 + serial.rem_euclid((h - 8) / 3) * 3;
            canvas.fill_rect(from, row + 1, to - from, 1, ACCENT);
            canvas.fill_rect(from, row, ((to - from) * played / 65_535).max(1), 3, ACCENT_2);
        }
        // Grains that were due with every chip in use, in the last second: fewer are
        // heard than the knobs ask for.
        if left_out > 0 {
            let text = format!("{left_out} LEFT OUT A SECOND");
            let tx = x + w - 4 - text_width(&text);
            canvas.fill_rect(tx - 2, y + 2, text_width(&text) + 4, 9, BG);
            canvas.text(tx, y + 3, &text, TEXT);
        }
    }

    /// Which of the grains page's presets the point is on.
    pub fn preset_hit(&self, x: i32, y: i32) -> Option<usize> {
        let [sx, sy, w, h] = PRESET_BUTTON;
        if self.page != GRAINS || y < sy || y >= sy + h || x < sx {
            return None;
        }
        let index = ((x - sx) / (w + 2)) as usize;
        (index < self.params.grain_presets.len() && (x - sx) % (w + 2) < w).then_some(index)
    }

    /// The presets, beside the page's title: the one under the pointer framed bright.
    pub fn draw_presets(&self, canvas: &mut Canvas, highlighted: Option<usize>) {
        let [sx, y, w, h] = PRESET_BUTTON;
        for (index, preset) in self.params.grain_presets.iter().enumerate() {
            let x = sx + index as i32 * (w + 2);
            canvas.fill_rect(x, y, w, h, BG);
            canvas.frame_rect(x, y, w, h, if highlighted == Some(index) { TEXT } else { BORDER });
            canvas.text(x + (w - text_width(&preset.name)) / 2 + 1, y + 4, &preset.name, TEXT);
        }
    }

    /// Whether the point is on the grains page's RECAPTURE button.
    pub fn capture_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = CAPTURE_BUTTON;
        self.page == GRAINS && x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    pub fn draw_capture(&self, canvas: &mut Canvas, highlighted: bool) {
        let [x, y, w, h] = CAPTURE_BUTTON;
        canvas.fill_rect(x, y, w, h, BG);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width("RECAPTURE")) / 2 + 1, y + 4, "RECAPTURE", ACCENT_2);
    }

    /// The control at a logical position, if any.
    /// Whether the point is on the program switch, which [Panel::draw_program] draws.
    pub fn program_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = PROGRAM_SWITCH;
        x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    /// Whether the point is on the export's length, which [Panel::draw_length] draws.
    pub fn length_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = LENGTH_BUTTON;
        x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    /// How many minutes of the tune EXPORT takes.
    pub fn draw_length(&self, canvas: &mut Canvas, minutes: u32, highlighted: bool) {
        let [x, y, w, h] = LENGTH_BUTTON;
        let text = format!("{minutes}M");
        canvas.fill_rect(x, y, w, h, BG);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width(&text)) / 2 + 1, y + 3, &text, ACCENT_2);
    }

    /// How many characters of a tune's title fit left of the export's length.
    pub fn title_room(&self) -> usize {
        ((LENGTH_BUTTON[0] - 4 - TUNE_X) / (text_width("MM") - text_width("M"))) as usize
    }

    /// Whether the point is on the play button, which [Panel::draw_play] draws.
    pub fn play_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = PLAY_BUTTON;
        x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    /// The button that plays the tune itself, in the place of the TUNE label. It says
    /// STOP, filled, while the tune plays.
    pub fn draw_play(&self, canvas: &mut Canvas, playing: bool, highlighted: bool) {
        let [x, y, w, h] = PLAY_BUTTON;
        let (back, ink, text) = if playing { (ACCENT_2, BG, "STOP") } else { (BG, ACCENT_2, "PLAY") };
        canvas.fill_rect(x, y, w, h, back);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width(text)) / 2 + 1, y + 4, text, ink);
    }

    /// Which way the arrow of the subsong stepper at the point goes, -1 or 1.
    pub fn song_hit(&self, x: i32, y: i32) -> Option<i32> {
        let [sx, sy, sw, sh] = SONG_STEPPER;
        if y < sy || y >= sy + sh {
            return None;
        }
        if x >= sx && x < sx + SONG_ARROW {
            Some(-1)
        } else if x >= sx + sw - SONG_ARROW && x < sx + sw {
            Some(1)
        } else {
            None
        }
    }

    /// The stepper through a tune's subsongs: `song` is the one in the patch list, 0 the
    /// first; `over` the arrow the pointer is on.
    pub fn draw_song(&self, canvas: &mut Canvas, song: u32, over: Option<i32>) {
        let [x, y, w, h] = SONG_STEPPER;
        canvas.fill_rect(x, y, w, h, BG);
        canvas.frame_rect(x, y, w, h, ACCENT_2);
        for step in [-1, 1] {
            let left = if step < 0 { x } else { x + w - SONG_ARROW };
            canvas.frame_rect(left, y, SONG_ARROW, h, if over == Some(step) { TEXT } else { ACCENT_2 });
            let (cx, cy) = (left + SONG_ARROW / 2, y + h / 2);
            for i in 0..5 {
                canvas.fill_rect(cx + step * (2 - i), cy - i, 1, 2 * i + 1, ACCENT_2);
            }
        }
        let number = (song + 1).to_string();
        canvas.text(x + (w - text_width(&number)) / 2 + 1, y + 4, &number, ACCENT_2);
    }

    /// Whether the point is on the export button, which [Panel::draw_export] draws.
    pub fn export_hit(&self, x: i32, y: i32) -> bool {
        let [sx, sy, sw, sh] = EXPORT_BUTTON;
        x >= sx && x < sx + sw && y >= sy && y < sy + sh
    }

    /// The button that writes the tune as MIDI and instruments to the user's documents. Filled
    /// while an export runs.
    pub fn draw_export(&self, canvas: &mut Canvas, busy: bool, highlighted: bool) {
        let [x, y, w, h] = EXPORT_BUTTON;
        let (back, ink) = if busy { (ACCENT_2, BG) } else { (BG, ACCENT_2) };
        canvas.fill_rect(x, y, w, h, back);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width("EXPORT")) / 2 + 1, y + 4, "EXPORT", ink);
    }

    /// What anyone who saves or shares the project must know, shown from the moment a
    /// tune's data is in the instance: under the title, where no readout covers it.
    pub fn draw_tune_notice(&self, canvas: &mut Canvas) {
        canvas.text(TUNE_X, FILTER_Y + 35, TUNE_NOTICE[0], MUTED);
        canvas.text(TUNE_X, FILTER_Y + 45, TUNE_NOTICE[1], MUTED);
    }

    /// The switch between a tune patch's register program and its knobs alone.
    pub fn draw_program(&self, canvas: &mut Canvas, on: bool, highlighted: bool) {
        let [x, y, w, h] = PROGRAM_SWITCH;
        let (back, ink) = if on { (ACCENT_2, BG) } else { (BG, ACCENT_2) };
        canvas.fill_rect(x, y, w, h, back);
        canvas.frame_rect(x, y, w, h, if highlighted { TEXT } else { ACCENT_2 });
        canvas.text(x + (w - text_width("PROGRAM")) / 2 + 1, y + 4, "PROGRAM", ink);
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.controls.iter().position(|c| self.shows(c) && x >= c.x - c.pad_x && x < c.x + c.w + c.pad_x && y >= c.y && y < c.y + c.h + c.pad_bottom)
    }

    /// Whether ring or sync is on for voice row `row`.
    fn is_carrier(&self, row: usize, value: &dyn Fn(usize) -> f64) -> bool {
        let voice = &self.params.map.voices[row];
        value(voice.ring) >= 0.5 || value(voice.sync) >= 0.5
    }

    /// Whether turning on the switch `param` would make every voice the source of another,
    /// and the patch silent.
    pub fn would_silence(&self, param: usize, value: &dyn Fn(usize) -> f64) -> bool {
        let voices = &self.params.map.voices;
        let row = voices.iter().position(|voice| voice.ring == param || voice.sync == param);
        row.is_some_and(|row| (0..voices.len()).all(|other| other == row || self.is_carrier(other, value)))
    }

    /// Whether a control does nothing under the current values.
    fn is_idle(&self, control: &Control, value: &dyn Fn(usize) -> f64, program_on: bool) -> bool {
        // What a playing program decides is shown, but as not in charge.
        if program_on && control.overridden {
            return true;
        }
        let idle = match control.idle {
            Idle::Never => false,
            Idle::UnlessWave(wave, step) => self.step_of(wave, value(wave)) != step,
            Idle::AtOneChip(chips) => self.step_of(chips, value(chips)) == 0,
            Idle::NoCarrier => !(0..3).any(|row| self.is_carrier(row, value)),
        };
        // A program ignores the switches, so no voice is a source under one.
        idle || !program_on && control.sound_of.is_some_and(|row| self.is_carrier((row + 1) % 3, value))
    }

    fn step_of(&self, param: usize, value: f64) -> i64 {
        (value * self.params.infos.get(param).map_or(1, |info| info.steps.max(1)) as f64).round() as i64
    }

    /// Whether the current values are exactly those of factory patch `patch`.
    pub fn matches(&self, patch: usize, value: &dyn Fn(usize) -> f64) -> bool {
        self.params.patches.get(patch).is_some_and(|p| p.values.iter().all(|(param, want)| self.step_of(*param, value(*param)) == self.step_of(*param, *want)))
    }

    /// The patch to show: `remembered` if the values are still its own, else any patch
    /// they happen to equal, else `remembered` (shown as edited).
    pub fn current_patch(&self, remembered: usize, value: &dyn Fn(usize) -> f64) -> usize {
        let count = self.params.patches.len();
        let remembered = if remembered < count { remembered } else { 0 };
        if self.matches(remembered, value) {
            return remembered;
        }
        (0..count).find(|patch| self.matches(*patch, value)).unwrap_or(remembered)
    }

    /// The note of the keyboard key at a logical position, if any.
    pub fn key_at(&self, x: i32, y: i32) -> Option<u8> {
        if y < KEYS_Y || y >= KEYS_Y + WHITE_H || x < KEYS_X {
            return None;
        }
        let index = (x - KEYS_X) / WHITE_W;
        if y < KEYS_Y + BLACK_H {
            // A black key overlaps the white keys on both sides of it.
            for white in [index - 1, index] {
                if white >= 0 && has_black(white) && x >= black_x(white) && x < black_x(white) + BLACK_W {
                    return Some(white_note(white) + 1);
                }
            }
        }
        (index < WHITE_KEYS).then(|| white_note(index))
    }

    fn draw_keys(&self, canvas: &mut Canvas, frame: Option<&Frame>, pressed: Option<u8>) {
        // A key takes the color of the voice playing it; a pressed key no voice took yet
        // (or with no audio running) shows in the accent color.
        let color = |note: u8, idle: Color| match frame.and_then(|f| f.notes.iter().position(|n| *n == note)) {
            // Voice rows repeat chip by chip.
            Some(voice) => VOICE_COLORS[voice % 3],
            None if pressed == Some(note) => ACCENT_2,
            None => idle,
        };
        for index in 0..WHITE_KEYS {
            canvas.fill_rect(KEYS_X + index * WHITE_W, KEYS_Y, WHITE_W - 1, WHITE_H, color(white_note(index), TEXT));
        }
        for index in (0..WHITE_KEYS).filter(|index| has_black(*index)) {
            let x = black_x(index);
            canvas.fill_rect(x - 1, KEYS_Y, BLACK_W + 2, BLACK_H + 1, BG);
            canvas.fill_rect(x, KEYS_Y, BLACK_W, BLACK_H, color(white_note(index) + 1, PANEL));
        }
    }

    /// Everything that never changes: background, frames, labels, the monitor grid.
    pub fn draw_static(&self, canvas: &mut Canvas) {
        canvas.clear(BG);
        canvas.fill_rect(4, 4, W - 8, H - 8, PANEL);
        canvas.frame_rect(4, 4, W - 8, H - 8, ACCENT);

        // Header: logo, wordmark, monitor.
        draw_logo(canvas, 12, HEADER_Y + 3);
        canvas.text_scaled(52, HEADER_Y + 6, "UNDEAD", TEXT, 2);
        canvas.text_scaled(52 + 7 * 12, HEADER_Y + 6, "SID", ACCENT_2, 2);
        // Beside the page's button.
        canvas.text(PAGE_BUTTON[0] + PAGE_BUTTON[2] + 3 + 20 + 3 + 34 + 5, HEADER_Y + 26, "PAL", MUTED);

        let [mx, my, mw, mh] = MONITOR;
        canvas.fill_rect(mx, my, mw, mh, BG);
        canvas.frame_rect(mx, my, mw, mh, BORDER);
        // Dotted grid over the waveform area; the envelope bars sit to its right.
        let scope_w = SCOPE_W;
        for gx in (mx + 8..mx + scope_w).step_by(8) {
            for gy in (my + 6..my + mh - 2).step_by(6) {
                canvas.pixel(gx, gy, BORDER);
            }
        }
        for (i, color) in VOICE_COLORS.iter().enumerate() {
            let bx = mx + scope_w + 4 + i as i32 * 13;
            canvas.frame_rect(bx, my + 4, 9, mh - 16, BORDER);
            canvas.text(bx - 1, my + mh - 10, ["V1", "V2", "V3"][i], *color);
        }

        if self.page == GRAINS {
            // Where the voices are on the other page: what grains are, the knobs, and when
            // the note is captured.
            canvas.hline(8, ROW_Y[0] - 1, W - 16, BORDER);
            canvas.fill_rect(8, ROW_Y[0] + 2, 3, 3 * ROW_H + 2 * 2 - 6, ACCENT_2);
            canvas.text_scaled(14, ROW_Y[0] + 12, "GRAINS", ACCENT_2, 2);
            let lines = ["A NOTE PLAYS SHORT OVERLAPPING PIECES OF ONE NOTE OF THE", "SOUND, EACH PIECE A WHOLE CHIP. EXPERIMENTAL."];
            for (i, line) in lines.into_iter().enumerate() {
                canvas.text(14, ROW_Y[0] + 32 + i as i32 * 10, line, MUTED);
            }
            canvas.hline(8, ROW_Y[1] - 1, W - 16, BORDER);
            canvas.hline(8, ROW_Y[2] - 1, W - 16, BORDER);
            let lines = ["THE NOTE IS CAPTURED WHEN GRAINS IS SWITCHED ON, WHEN A PATCH IS", "CHOSEN, AND AFTER A VOICE KNOB WAS TURNED, ONCE NO KEY IS HELD:", "PLAY THE NEXT NOTE TO HEAR IT. THE FILTER BELOW IS HEARD AT ONCE."];
            for (i, line) in lines.into_iter().enumerate() {
                canvas.text(14, ROW_Y[2] + 4 + i as i32 * 10, line, MUTED);
            }
            canvas.hline(8, MOD_Y - 1, W - 16, BORDER);
            canvas.text(14, MOD_Y + 4, "ONE FILTER FOR ALL GRAINS. WITH NO OUTPUT ON, EACH GRAIN KEEPS ITS OWN.", MUTED);
        } else {
            for (row, color) in VOICE_COLORS.iter().enumerate() {
                let y = ROW_Y[row];
                canvas.hline(8, y - 1, W - 16, BORDER);
                // The number stays readable without the color.
                canvas.text_scaled(14, y + 12, ["V1", "V2", "V3"][row], *color, 2);
                canvas.fill_rect(8, y + 2, 3, ROW_H - 6, *color);
            }
            canvas.hline(8, MOD_Y - 1, W - 16, BORDER);
            canvas.text(14, MOD_Y + 4, "MOD", TEXT);
        }
        canvas.hline(8, FILTER_Y - 1, W - 16, BORDER);
        canvas.text(14, FILTER_Y + 4, "FILTER", TEXT);
        canvas.hline(8, KEYS_Y - 4, W - 16, BORDER);
        canvas.hline(8, FOOTER_Y - 1, W - 16, BORDER);

        for control in self.controls.iter().filter(|control| self.shows(control)) {
            if let (Kind::Knob, false, Face::Text(label)) = (control.kind, control.bar, control.face) {
                let cx = control.x + control.w / 2;
                canvas.text(cx - text_width(label) / 2, control.y + control.h + 2, label, TEXT);
            }
        }
    }

    /// The tune whose instruments are in the patch list, in the free end of the filter
    /// row, where no readout covers it.
    pub fn draw_tune(&self, canvas: &mut Canvas, title: &str, label: bool) {
        if label {
            canvas.text(TUNE_X, FILTER_Y + 7, "TUNE", MUTED);
        }
        canvas.text(TUNE_X, FILTER_Y + 22, title, ACCENT_2);
    }

    /// The name of the sound in hand where a patch's name goes, for a sound that is in no
    /// list: what a reloaded project holds from a tune.
    pub fn draw_patch_name(&self, canvas: &mut Canvas, name: &str) {
        canvas.text(PATCH_NAME_X, FOOTER_Y + 8, name, TEXT);
    }

    /// A line of text where the footer shows the value in hand: what a dropped file did.
    pub fn draw_message(&self, canvas: &mut Canvas, text: &str) {
        // Cut where the footer's right end begins. A tune's title is in full above.
        let advance = (text_width("MM") - text_width("M")).max(1);
        let fits: String = text.chars().take(((READOUT_END - READOUT_X) / advance) as usize).collect();
        canvas.text(READOUT_X, FOOTER_Y + 8, &fits, ACCENT_2);
    }

    /// What both sides have at the foot: the keys, the octaves the computer keys cover,
    /// and the patch with its arrows.
    pub fn draw_foot(&self, canvas: &mut Canvas, value: &dyn Fn(usize) -> f64, active: Option<usize>, frame: Option<&Frame>, pressed: Option<u8>, patch: usize, typing_base: Option<u8>) {
        if let Some(info) = self.params.patches.get(patch) {
            let end = canvas.text(PATCH_NAME_X, FOOTER_Y + 8, &info.name, TEXT);
            // The edited mark: the values are no longer the patch's own.
            if !self.matches(patch, value) {
                canvas.fill_rect(end + 3, FOOTER_Y + 9, 4, 4, ACCENT_2);
            }
        }
        self.draw_keys(canvas, frame, pressed);
        // A bar under the octaves the computer keys cover (Z to P: two octaves and a third).
        if let Some(base) = typing_base {
            let white = (base as i32 - LOWEST_NOTE) / 12 * 7;
            let from = white.clamp(0, WHITE_KEYS);
            let to = (white + 17).clamp(0, WHITE_KEYS);
            canvas.fill_rect(KEYS_X + from * WHITE_W, KEYS_Y + WHITE_H + 1, (to - from) * WHITE_W - 1, 2, ACCENT);
        }
        for (index, control) in self.controls.iter().enumerate() {
            if let Kind::Patch(step) = control.kind {
                let highlighted = active == Some(index);
                canvas.fill_rect(control.x, control.y, control.w, control.h, BG);
                canvas.frame_rect(control.x, control.y, control.w, control.h, if highlighted { TEXT } else { MUTED });
                // An arrowhead, drawn column by column from its tip.
                let (cx, cy) = (control.x + control.w / 2, control.y + control.h / 2);
                for i in 0..6 {
                    canvas.fill_rect(cx + step * (3 - i), cy - i, 1, 2 * i + 1, TEXT);
                }
            }
        }
    }

    /// Everything that follows the values: knobs, buttons and the footer readout.
    /// `active` is the control under the pointer or being dragged. Without a `frame` the
    /// monitor stays empty.
    /// `pressed` is the keyboard key the pointer holds down.
    /// `patch` is the factory patch to name in the footer.
    /// `typing_base` is the note the computer keyboard's Z key plays, marked on the strip.
    pub fn draw_dynamic(
        &self,
        canvas: &mut Canvas,
        value: &dyn Fn(usize) -> f64,
        active: Option<usize>,
        frame: Option<&Frame>,
        pressed: Option<u8>,
        patch: usize,
        typing_base: Option<u8>,
        program_on: bool,
    ) {
        self.draw_foot(canvas, value, active, frame, pressed, patch, typing_base);
        if let Some(frame) = frame {
            let [mx, my, _, mh] = MONITOR;
            let center = my + mh / 2;
            for (column, (low, high)) in frame.scope.iter().enumerate() {
                canvas.fill_rect(mx + 1 + column as i32, center - *high as i32, 1, (*high - *low) as i32 + 1, ACCENT_2);
            }
            for (voice, level) in frame.envelopes.iter().enumerate() {
                let height = (*level as i32 * BAR_H + 254) / 255;
                let bx = mx + SCOPE_W + 4 + voice as i32 * 13;
                canvas.fill_rect(bx + 1, my + 5 + BAR_H - height, 7, height, VOICE_COLORS[voice]);
            }
        }

        for (index, control) in self.controls.iter().enumerate() {
            if matches!(control.kind, Kind::Patch(_)) || !self.shows(control) {
                continue;
            }
            let v = value(control.param);
            let steps = self.params.infos.get(control.param).map_or(1, |i| i.steps.max(1));
            let step = (v * steps as f64).round() as u32;
            let highlighted = active == Some(index);
            let dimmed = self.is_idle(control, &value, program_on);
            match control.kind {
                Kind::Knob if control.bar => {
                    let (edge, fill, ink) = if dimmed { (DISABLED, DISABLED, DISABLED_INK) } else { (control.color, ACCENT, control.color) };
                    canvas.fill_rect(control.x, control.y, control.w, control.h, BG);
                    let (room, to) = (control.w - 2, ((control.w - 2) as f64 * v).round() as i32);
                    let from = if control.signed { room / 2 } else { 0 };
                    canvas.fill_rect(control.x + 1 + from.min(to), control.y + 1, (to - from).abs(), control.h - 2, fill);
                    canvas.frame_rect(control.x, control.y, control.w, control.h, if highlighted { TEXT } else { edge });
                    if let Face::Text(label) = control.face {
                        canvas.text(control.x + (control.w - text_width(label)) / 2 + 1, control.y + 4, label, ink);
                    }
                }
                Kind::Knob => {
                    let color = if dimmed { DISABLED_INK } else { control.color };
                    let (cx, cy) = (control.x + control.w / 2, control.y + control.h / 2);
                    for r in [KNOB_RADIUS + 3, KNOB_RADIUS + 2] {
                        canvas.arc(cx, cy, r, SWEEP_START, SWEEP_START + SWEEP, if dimmed { DISABLED } else { BORDER });
                        if v > 0.0 {
                            canvas.arc(cx, cy, r, SWEEP_START, SWEEP_START + SWEEP * v as f32, color);
                        }
                    }
                    canvas.fill_circle(cx, cy, KNOB_RADIUS, BG);
                    canvas.circle(cx, cy, KNOB_RADIUS, if highlighted { TEXT } else if dimmed { DISABLED } else { ACCENT });
                    let (sin, cos) = (SWEEP_START + SWEEP * v as f32).to_radians().sin_cos();
                    let tip = (KNOB_RADIUS - 3) as f32;
                    canvas.line(cx, cy, cx + (sin * tip).round() as i32, cy - (cos * tip).round() as i32, if dimmed { DISABLED_INK } else { TEXT });
                    // The label is part of the backdrop: drawn over, glyph for glyph.
                    if let (true, Face::Text(label)) = (dimmed, control.face) {
                        canvas.text(cx - text_width(label) / 2, control.y + control.h + 2, label, DISABLED_INK);
                    }
                }
                Kind::Patch(_) => {}
                Kind::Radio(_) | Kind::Toggle => {
                    let on = match control.kind {
                        Kind::Radio(plain) => step == plain,
                        _ => step != 0,
                    };
                    // The chosen one stays readable; the rest sink into the panel.
                    let color = if !dimmed { control.color } else if on { DISABLED_INK } else { DISABLED };
                    let (back, ink) = if on { (color, BG) } else { (BG, color) };
                    canvas.fill_rect(control.x, control.y, control.w, control.h, back);
                    canvas.frame_rect(control.x, control.y, control.w, control.h, if highlighted { TEXT } else { color });
                    match control.face {
                        Face::Text(label) => {
                            canvas.text(control.x + (control.w - text_width(label)) / 2 + 1, control.y + 4, label, ink);
                        }
                        Face::Wave(wave) => {
                            canvas.bitmap(control.x + 5, control.y + 5, &Bitmap { width: 12, rows: &WAVE_ICONS[wave] }, ink);
                        }
                    }
                }
            }
        }

        // Footer: the value of the control in hand.
        if let Some(control) = active.and_then(|index| self.controls.get(index)) {
            if let Some(info) = self.params.infos.get(control.param) {
                let end = canvas.text(READOUT_X, FOOTER_Y + 8, info.title, TEXT);
                canvas.text(end + 6, FOOTER_Y + 8, &(self.params.display)(control.param, value(control.param)), ACCENT_2);
            }
        }
    }
}
