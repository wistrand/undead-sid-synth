//! The back of the panel: an opened chip at work, drawn from its registers as they are
//! written. Our own layout, not any die's. Plan: "The back of the panel" in
//! agent_docs/architecture-editor.md.

use sid_draw::{text_width, Canvas, Color};

use super::*;
use crate::monitor::{Chip, CHIPS, REGISTERS};

/// How long a register stays lit after it changed, in milliseconds.
pub const MARK_MS: u16 = 330;
/// The colors of a dead line and of the package around the die.
const DEAD: Color = BORDER;
const PACKAGE: Color = 0x0008_0712;
const PIN: Color = 0x005A_567E;

/// The package, with its pins above and below.
const BODY: [i32; 4] = [12, 58, W - 24, 282];
/// The top of each voice's block, and the size of its wave.
const VOICE_Y: [i32; 3] = [68, 126, 184];
const VOICE_H: i32 = 36;
const WAVE_X: i32 = 62;
const WAVE_W: i32 = 72;
const LEVEL_X: i32 = 138;
const FACTS_X: i32 = 154;
const HEX_X: i32 = 280;
const HEX_STEP: i32 = 16;
/// Where each voice's signal goes down, and where it turns to the filter.
const TAP_X: [i32; 3] = [406, 418, 430];
const TURN_Y: [i32; 3] = [230, 236, 242];
const INPUT_X: [i32; 3] = [60, 80, 100];
const FILTER: [i32; 4] = [32, 252, 236, 54];
const OUTPUT: [i32; 4] = [344, 262, SCOPE_W, 36];
/// The chip choosers, where the front has X1 to X4.
const CHOOSER: [i32; 3] = [352, 28, 14];
const CHOOSER_STEP: i32 = 16;
/// What fits of a tune's title between the logo and the choosers.
const TITLE_CHARS: usize = 40;
/// The PAL clock, and the frequency register's step of it.
const HZ_PER_STEP: f32 = 985_248.0 / 16_777_216.0;

const GATE: u8 = 0x01;
const SYNC: u8 = 0x02;
const RING: u8 = 0x04;
const TEST: u8 = 0x08;
const TRIANGLE: u8 = 0x10;

/// Which build this is: the version, and the commits it was made from where build.rs knows
/// them. A build between two releases has the version of the last one, so the commit is
/// what tells them apart.
const BUILD: &str = concat!("SYNTH ", env!("CARGO_PKG_VERSION"), " ", env!("UNDEADSID_COMMIT"));
const CHIP_BUILD: &str = env!("UNDEADSID_CHIP_COMMIT");

/// What the back shows besides the parameters.
pub struct Inside<'a> {
    /// Which chip, from 0, and how many play.
    pub index: usize,
    pub count: usize,
    pub model: &'a str,
    /// The title of the tune whose chip this is, while the PLAY button plays one.
    pub tune: Option<&'a str>,
    /// Whether the envelope levels are known; if not they only say which gates are open.
    pub levels: bool,
    pub chip: &'a Chip,
    /// Per register, how long it stays lit yet: [MARK_MS] when it changes.
    pub marks: &'a [u16; REGISTERS],
    /// Counts up while there is sound: where the dots on the lines are.
    pub flow: u32,
    /// The chip chooser under the pointer.
    pub over: Option<usize>,
    /// What the web page says its build is; empty elsewhere, where the crate knows.
    pub page: &'a str,
}

/// One voice as its registers have it.
#[derive(Clone, Copy)]
struct Voice {
    step: u16,
    width: u16,
    control: u8,
    level: u8,
}

impl Voice {
    fn of(chip: &Chip, voice: usize) -> Voice {
        let at = |offset: usize| chip.registers[voice * 7 + offset];
        Voice { step: u16::from_le_bytes([at(0), at(1)]), width: u16::from_le_bytes([at(2), at(3)]) & 0x0FFF, control: at(4), level: chip.envelopes[voice] }
    }

    fn hz(&self) -> f32 {
        self.step as f32 * HZ_PER_STEP
    }

    /// The waveform at `phase` of a cycle, 0 to 1: a simple drawing, where several
    /// waveforms at once show the lowest of them. `source` is the phase of the voice
    /// before.
    fn wave(&self, phase: f32, source: f32, count: f32) -> f32 {
        if self.control & TEST != 0 {
            return 0.5;
        }
        let mut value: Option<f32> = None;
        let mut take = |level: f32| value = Some(value.map_or(level, |other| other.min(level)));
        if self.control & TRIANGLE != 0 {
            let down = (phase >= 0.5) != (self.control & RING != 0 && source >= 0.5);
            let rise = (phase * 2.0).fract();
            take(if down { 1.0 - rise } else { rise });
        }
        if self.control & 0x20 != 0 {
            take(phase);
        }
        if self.control & 0x40 != 0 {
            take(if phase * 4096.0 < self.width as f32 { 1.0 } else { 0.0 });
        }
        if self.control & 0x80 != 0 {
            // Not the chip's noise: any steps that look like it.
            let step = ((count * 12.0) as u32).wrapping_mul(0x9E37_79B9);
            take(((step ^ step >> 15).wrapping_mul(0x85EB_CA6B) >> 24) as f32 / 255.0);
        }
        value.unwrap_or(0.5)
    }
}

fn note_name(hz: f32) -> String {
    const NAMES: [&str; 12] = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];
    if hz < 8.0 {
        return "---".to_string();
    }
    let note = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
    format!("{}{}", NAMES[note.rem_euclid(12) as usize], (note / 12 - 1).max(0))
}

/// A straight line of a signal. While it is live, dots run along it in the direction it
/// was drawn.
fn wire(canvas: &mut Canvas, from: (i32, i32), to: (i32, i32), color: Color, live: bool, flow: u32) {
    let length = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    canvas.line(from.0, from.1, to.0, to.1, if live { color } else { DEAD });
    if live {
        for at in (((flow % 8) as i32)..=length).step_by(8) {
            canvas.fill_rect(from.0 + dx * at - 1, from.1 + dy * at - 1, 3, 3, color);
        }
    }
}

/// Text that is lit or not.
fn lamp(canvas: &mut Canvas, x: i32, y: i32, text: &str, on: bool, color: Color) -> i32 {
    canvas.text(x, y, text, if on { color } else { DISABLED })
}

impl Panel {
    /// Whether the point is on the logo, which turns the panel over. It is in the same
    /// place on both sides.
    pub fn logo_hit(&self, x: i32, y: i32) -> bool {
        (12..12 + LOGO_SIZE).contains(&x) && (HEADER_Y + 3..HEADER_Y + 3 + LOGO_SIZE).contains(&y)
    }

    /// The logo's edge, when the pointer is on it.
    pub fn draw_logo_mark(&self, canvas: &mut Canvas) {
        canvas.frame_rect(10, HEADER_Y + 1, LOGO_SIZE + 4, LOGO_SIZE + 4, TEXT);
    }

    /// The chip chooser at a point of the back.
    pub fn chooser_hit(&self, x: i32, y: i32) -> Option<usize> {
        let [cx, cy, size] = CHOOSER;
        (0..CHIPS).find(|index| (0..size).contains(&(x - cx - *index as i32 * CHOOSER_STEP)) && (cy..cy + size).contains(&y))
    }

    /// A control of the front that the back has too.
    pub fn back_hit(&self, x: i32, y: i32) -> Option<usize> {
        self.hit(x, y).filter(|index| matches!(self.controls[*index].kind, Kind::Patch(_)))
    }

    fn draw_hex(&self, canvas: &mut Canvas, x: i32, y: i32, first: usize, names: &[&str], color: Color, inside: &Inside) {
        for (offset, name) in names.iter().enumerate() {
            let (at, left) = (first + offset, x + offset as i32 * HEX_STEP);
            let lit = inside.marks[at] > 0;
            canvas.text(left, y, name, MUTED);
            if lit {
                canvas.fill_rect(left - 2, y + 10, 15, 11, color);
            }
            canvas.text(left, y + 12, &format!("{:02X}", inside.chip.registers[at]), if lit { BG } else { TEXT });
        }
        canvas.text(x, y + 25, &format!("D4{first:02X}"), DISABLED_INK);
    }

    fn draw_voice(&self, canvas: &mut Canvas, index: usize, inside: &Inside) {
        let (y, color) = (VOICE_Y[index], VOICE_COLORS[index]);
        let (voice, source) = (Voice::of(inside.chip, index), Voice::of(inside.chip, (index + 2) % 3));
        canvas.text_scaled(34, y + 11, ["V1", "V2", "V3"][index], color, 2);

        // The wave, as tall as the envelope has it. With sync two cycles of the source,
        // so the restart shows; else three of its own.
        canvas.fill_rect(WAVE_X, y, WAVE_W, VOICE_H, BG);
        canvas.frame_rect(WAVE_X, y, WAVE_W, VOICE_H, BORDER);
        let middle = y + VOICE_H / 2;
        let half = (VOICE_H / 2 - 3) as f32 * voice.level as f32 / 255.0;
        let ratio = if voice.step > 0 { (source.step as f32 / voice.step as f32).clamp(0.05, 20.0) } else { 1.0 };
        let mut last: Option<i32> = None;
        for column in 0..WAVE_W - 2 {
            let t = column as f32 / (WAVE_W - 2) as f32;
            let (cycles, other) = if voice.control & SYNC != 0 {
                let other = t * 2.0;
                (other.fract() / ratio, other)
            } else {
                (t * 3.0, t * 3.0 * ratio)
            };
            let value = voice.wave(cycles.fract(), other.fract(), cycles);
            let at = middle - ((value * 2.0 - 1.0) * half).round() as i32;
            let (top, bottom) = last.map_or((at, at), |before| (at.min(before), at.max(before)));
            canvas.fill_rect(WAVE_X + 1 + column, top, 1, bottom - top + 1, if voice.level > 0 { color } else { DEAD });
            last = Some(at);
        }

        canvas.fill_rect(LEVEL_X, y, 10, VOICE_H, BG);
        canvas.frame_rect(LEVEL_X, y, 10, VOICE_H, BORDER);
        let height = if inside.levels { (voice.level as i32 * (VOICE_H - 2) + 254) / 255 } else { 0 };
        canvas.fill_rect(LEVEL_X + 1, y + VOICE_H - 1 - height, 8, height, color);

        canvas.text(FACTS_X, y + 1, &note_name(voice.hz()), TEXT);
        canvas.text(FACTS_X + 24, y + 1, &format!("{:.1}HZ", voice.hz()), MUTED);
        if voice.control & 0x40 != 0 {
            let width = format!("{}%", (voice.width as i32 * 100 + 2048) / 4096);
            canvas.text(FACTS_X + 114 - text_width(&width), y + 1, &width, color);
        }
        let mut x = FACTS_X;
        for (bit, name) in [(TRIANGLE, "TRI"), (0x20, "SAW"), (0x40, "PULSE"), (0x80, "NOISE")] {
            x = lamp(canvas, x, y + 14, name, voice.control & bit != 0, color) + 5;
        }
        let mut x = FACTS_X;
        for (bit, name) in [(GATE, "GATE"), (RING, "RING"), (SYNC, "SYNC"), (TEST, "TEST")] {
            x = lamp(canvas, x, y + 27, name, voice.control & bit != 0, TEXT) + 6;
        }
        self.draw_hex(canvas, HEX_X, y + 1, index * 7, &["FL", "FH", "PL", "PH", "CT", "AD", "SR"], color, inside);
    }

    /// The whole back.
    pub fn draw_back(&self, canvas: &mut Canvas, inside: &Inside, frame: Option<&Frame>) {
        canvas.clear(BG);
        canvas.fill_rect(4, 4, W - 8, H - 8, PANEL);
        canvas.frame_rect(4, 4, W - 8, H - 8, ACCENT);
        draw_logo(canvas, 12, HEADER_Y + 3);
        canvas.text_scaled(52, HEADER_Y + 6, "INSIDE", TEXT, 2);
        match inside.tune {
            Some(title) => {
                let end = canvas.text(52, HEADER_Y + 26, "PLAYING", MUTED);
                let title: String = title.chars().take(TITLE_CHARS).collect();
                canvas.text(end + 5, HEADER_Y + 26, &title, ACCENT_2);
            }
            None => {
                canvas.text(52, HEADER_Y + 26, "THE REGISTERS AS THEY ARE WRITTEN", MUTED);
            }
        }
        let [cx, cy, size] = CHOOSER;
        canvas.text(cx, cy - 13, "CHIP", MUTED);
        for index in 0..CHIPS {
            let x = cx + index as i32 * CHOOSER_STEP;
            // A tune plays on one chip of its own: there is nothing to choose.
            let plays = inside.tune.is_none() && index < inside.count;
            let color = if plays { TEXT } else { DISABLED };
            let (back, ink) = if index == inside.index && inside.tune.is_none() { (color, BG) } else { (BG, color) };
            canvas.fill_rect(x, cy, size, size, back);
            canvas.frame_rect(x, cy, size, size, if plays && inside.over == Some(index) { ACCENT_2 } else { color });
            canvas.text(x + 5, cy + 4, ["1", "2", "3", "4"][index], ink);
        }

        // The package: pins, and at its foot the name between the builds.
        let [bx, by, bw, bh] = BODY;
        for pin in 0..14 {
            let x = bx + 14 + pin * 32;
            canvas.fill_rect(x, by - 5, 12, 5, PIN);
            canvas.fill_rect(x, by + bh, 12, 5, PIN);
        }
        canvas.fill_rect(bx, by, bw, bh, PACKAGE);
        canvas.frame_rect(bx, by, bw, bh, BORDER);
        let name = format!("UNDEAD SID {}", inside.model);
        canvas.text(W / 2 - text_width(&name) / 2, by + bh - 15, &name, DISABLED_INK);
        let build = if inside.page.is_empty() { BUILD.trim_end().to_string() } else { format!("SYNTH {} WEB", inside.page) };
        canvas.text(bx + 8, by + bh - 15, &build, DISABLED_INK);
        if !CHIP_BUILD.is_empty() {
            let chip = format!("CHIP {CHIP_BUILD}");
            canvas.text(bx + bw - 8 - text_width(&chip), by + bh - 15, &chip, DISABLED_INK);
        }

        let registers = &inside.chip.registers;
        let voices: [Voice; 3] = std::array::from_fn(|voice| Voice::of(inside.chip, voice));
        let modes = registers[24];
        for index in 0..3 {
            self.draw_voice(canvas, index, inside);
        }

        // Ring and sync: from a voice to the one after it, at the left.
        for index in 0..3 {
            let source = (index + 2) % 3;
            // Ring changes the triangle only.
            let live = voices[index].control & SYNC != 0 || voices[index].control & (RING | TRIANGLE) == RING | TRIANGLE;
            let x = if index == 0 { 18 } else { 24 };
            let (from, to) = (VOICE_Y[source] + if index == 0 { 18 } else { 22 }, VOICE_Y[index] + if index == 0 { 18 } else { 14 });
            let color = VOICE_COLORS[source];
            let moving = live && voices[index].level > 0;
            let ink = if live { color } else { DEAD };
            canvas.hline(x, from, 32 - x, ink);
            canvas.hline(x, to, 32 - x, ink);
            wire(canvas, (x, from), (x, to), if live { color } else { DEAD }, moving, inside.flow);
            if live {
                canvas.vline(x, from.min(to), (to - from).abs() + 1, color);
                // An arrowhead at the voice it works on.
                for i in 0..3 {
                    canvas.vline(31 - i, to - i, 2 * i + 1, color);
                }
            }
        }

        // Each voice's way to the output: through the filter or past it.
        let [fx, fy, fw, fh] = FILTER;
        let [ox, oy, ow, oh] = OUTPUT;
        let mut filtered = false;
        for (index, voice) in voices.iter().enumerate() {
            let (y, color) = (VOICE_Y[index] + VOICE_H / 2, VOICE_COLORS[index]);
            let x = TAP_X[index];
            let through = registers[23] >> index & 1 != 0;
            // Voice 3 can be cut off, unless it goes through the filter.
            let cut = index == 2 && !through && modes & 0x80 != 0;
            let live = voice.level > 0 && !cut;
            wire(canvas, (HEX_X + 7 * HEX_STEP + 2, y), (x, y), color, live, inside.flow);
            if through {
                filtered |= live;
                let turn = TURN_Y[index];
                wire(canvas, (x, y), (x, turn), color, live, inside.flow);
                wire(canvas, (x, turn), (INPUT_X[index], turn), color, live, inside.flow);
                wire(canvas, (INPUT_X[index], turn), (INPUT_X[index], fy - 1), color, live, inside.flow);
            } else {
                wire(canvas, (x, y), (x, oy - 1), color, live, inside.flow);
            }
        }
        wire(canvas, (fx + fw, oy + oh / 2), (ox - 1, oy + oh / 2), ACCENT_2, filtered && modes & 0x70 != 0, inside.flow);

        // The filter: its outputs, and a simple curve over the cutoff register's range.
        canvas.fill_rect(fx, fy, fw, fh, BG);
        canvas.frame_rect(fx, fy, fw, fh, if filtered { ACCENT } else { BORDER });
        let cutoff = (registers[22] as u32) << 3 | (registers[21] & 7) as u32;
        let resonance = registers[23] >> 4;
        let (left, width, foot) = (fx + 6, 84, fy + fh - 6);
        let mut last: Option<i32> = None;
        for column in 0..width {
            let w = 8f32.powf((column as f32 / width as f32 - cutoff as f32 / 2047.0) * 2.0);
            let q = 0.7 + resonance as f32 / 15.0 * 1.6;
            let below = 1.0 / ((1.0 - w * w).powi(2) + (w / q).powi(2)).sqrt();
            let gain = |bit: u8, level: f32| if modes & bit != 0 { level } else { 0.0 };
            let sum = gain(0x10, below).max(gain(0x20, below * w / q)).max(gain(0x40, below * w * w));
            let at = foot - (sum * 17.0).min((fh - 12) as f32).round() as i32;
            let (top, bottom) = last.map_or((at, at), |before: i32| (at.min(before), at.max(before)));
            canvas.fill_rect(left + column, top, 1, bottom - top + 1, if modes & 0x70 != 0 { ACCENT_2 } else { DEAD });
            last = Some(at);
        }
        let mut x = lamp(canvas, fx + 98, fy + 8, "LP", modes & 0x10 != 0, TEXT) + 8;
        x = lamp(canvas, x, fy + 8, "BP", modes & 0x20 != 0, TEXT) + 8;
        lamp(canvas, x, fy + 8, "HP", modes & 0x40 != 0, TEXT);
        canvas.text(fx + 98, fy + 22, &format!("CUT {cutoff}"), MUTED);
        canvas.text(fx + 98, fy + 36, &format!("RES {resonance}"), MUTED);
        self.draw_hex(canvas, fx + 170, fy + 9, 21, &["CL", "CH", "RF", "MV"], ACCENT_2, inside);

        // What leaves the synth: all chips together, and a tune that plays.
        canvas.fill_rect(ox, oy, ow, oh, BG);
        canvas.frame_rect(ox, oy, ow, oh, BORDER);
        if let Some(frame) = frame {
            for (column, (low, high)) in frame.scope.iter().enumerate() {
                canvas.fill_rect(ox + 1 + column as i32, oy + oh / 2 - *high as i32, 1, (*high - *low) as i32 + 1, ACCENT_2);
            }
        }
        canvas.text(ox, oy + oh + 5, if inside.tune.is_some() { "OUT + KEYS" } else if inside.count > 1 { "OUT, ALL CHIPS" } else { "OUT" }, MUTED);
        let volume = format!("VOL {}", modes & 0x0F);
        canvas.text(ox + ow - text_width(&volume), oy + oh + 5, &volume, MUTED);

        canvas.hline(8, KEYS_Y - 4, W - 16, BORDER);
        canvas.hline(8, FOOTER_Y - 1, W - 16, BORDER);
    }
}

/// The panel part way through its turn, seen from the front with a little perspective.
/// `picture` is the side that shows, `width` by `height`; `turned` goes from 0 to 1, and
/// past 0.5 the picture has to be the side turned to. `target` is as large as `picture`.
pub fn turn(target: &mut [u32], picture: &[u32], width: usize, height: usize, turned: f32) {
    let angle = std::f32::consts::PI * if turned < 0.5 { turned } else { turned - 1.0 };
    let (sin, cos) = angle.sin_cos();
    // The eye's distance in half widths, and a step back so that the near edge stays in.
    let eye = 3.0f32;
    let away = 1.0 + 0.45 * sin.abs();
    let light = (255.0 * (0.45 + 0.55 * cos)) as u32;
    let (half_w, half_h) = (width as f32 / 2.0, height as f32 / 2.0);
    // Where each column comes from, and how much its height shrinks.
    let columns: Vec<Option<(usize, f32)>> = (0..width)
        .map(|column| {
            let x = (column as f32 + 0.5 - half_w) / half_w * away;
            let under = eye * cos - x * sin;
            let u = if under > 0.0 { x * eye / under } else { 2.0 };
            (u.abs() < 1.0).then(|| (((u * half_w + half_w) as usize).min(width - 1), (eye + u * sin) / eye * away))
        })
        .collect();
    for (row, line) in target.chunks_exact_mut(width).take(height).enumerate() {
        let y = row as f32 + 0.5 - half_h;
        for (pixel, column) in line.iter_mut().zip(&columns) {
            // The row's sum can round up to the height itself: kept inside the picture.
            *pixel = match column {
                Some((x, shrink)) if (y * shrink).abs() < half_h => {
                    let color = picture[((y * shrink + half_h) as usize).min(height - 1) * width + x];
                    let dim = |shift: u32| (((color >> shift) & 0xFF) * light / 255) << shift;
                    dim(16) | dim(8) | dim(0)
                }
                _ => BG,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sum that finds a pixel's row can round up to the height itself (2026-12-15: the
    /// web page's editor stopped in the middle of a turn).
    #[test]
    fn every_frame_of_a_turn_stays_inside_the_picture() {
        for (width, height) in [(480, 422), (613, 539), (720, 633)] {
            let picture = vec![TEXT; width * height];
            let mut target = vec![0; width * height];
            for step in 0..=420 {
                turn(&mut target, &picture, width, height, step as f32 / 420.0);
            }
            assert!(target.iter().all(|pixel| *pixel == TEXT), "flat again at the end");
        }
    }
}
