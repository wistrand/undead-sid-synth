//! SPIKE: register writes played on the bare chip, for a model that explains it: the
//! sound, what the chip's parts do cycle by cycle, and a picture of that. An example of
//! the chip's own guide (`sid_core::guide`) is read off its page and played as it is.

use sid_core::guide::{CHIP, TECHNIQUES};
use sid_core::runner::SidRunner;
use sid_core::{ChipModel, Sid, PAL_CLOCK_HZ};
use sid_draw::{Canvas, Scale};
use sid_player::json::Value;

use crate::song::RATE;

const MAX_SECONDS: f64 = 10.0;
const MAX_WRITES: usize = 20_000;
const MAX_READS: usize = 64;
/// The picture: a column of the plot is so many cycles of the view.
const PLOT: usize = 640;
const LEFT: i32 = 78;
const ROW: i32 = 74;

type Writes = Vec<(u64, u8, u8)>;

/// What a call answers with.
pub struct Probe {
    pub said: String,
    /// A sound for each chip played, with the chip's name.
    pub sounds: Vec<(&'static str, Vec<u8>)>,
    pub picture: Vec<u8>,
}

/// The names of the guide's examples, in its order.
pub fn examples() -> Vec<String> {
    [CHIP, TECHNIQUES].iter().flat_map(|text| text.split("**Example `").skip(1).map(|rest| rest.split('`').next().unwrap_or("").to_string())).collect()
}

/// An example of the guide: its writes, the chips its heading names and its "Look for".
fn example(name: &str) -> Result<(Writes, String, String), String> {
    let head = format!("**Example `{name}`**");
    let text = [CHIP, TECHNIQUES].into_iter().find(|text| text.contains(&head)).ok_or_else(|| format!("the guide has no example {name:?}. Its examples: {}", examples().join(", ")))?;
    let from = &text[text.find(&head).unwrap_or(0)..];
    let chips = from.lines().next().unwrap_or("").rsplit('(').next().unwrap_or("").trim_end_matches(')').to_string();
    let hex = |cell: &str| u32::from_str_radix(cell.trim().trim_start_matches('$'), 16).ok();
    let mut writes = Writes::new();
    for line in from.lines().skip(1).skip_while(|line| !line.starts_with('|')).take_while(|line| line.starts_with('|')) {
        let cells: Vec<&str> = line.split('|').collect();
        let (Some(cycle), Some(register), Some(value)) = (cells.get(1).and_then(|cell| cell.trim().parse::<u64>().ok()), cells.get(2).and_then(|cell| hex(cell)), cells.get(3).and_then(|cell| hex(cell))) else { continue };
        if (0xD400..=0xD418).contains(&register) && value <= 0xFF {
            writes.push((cycle, (register - 0xD400) as u8, value as u8));
        }
    }
    let look = from.lines().find(|line| line.starts_with("Look for")).unwrap_or("").to_string();
    Ok((writes, chips, look))
}

/// A number a model wrote: a JSON number, or text in hexadecimal ("$D404", "0x41").
fn number(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.text().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && n.fract() == 0.0).map(|n| n as u64),
        Value::String(text) => {
            let text = text.trim();
            let hex = text.strip_prefix('$').or_else(|| text.strip_prefix("0x")).or_else(|| text.strip_prefix("0X"))?;
            u64::from_str_radix(hex, 16).ok()
        }
        _ => None,
    }
}

fn writes_of(list: &[Value]) -> Result<Writes, String> {
    if list.len() > MAX_WRITES {
        return Err(format!("{} writes: at most {MAX_WRITES}", list.len()));
    }
    let mut writes = Writes::new();
    for (at, one) in list.iter().enumerate() {
        let wrong = || format!("write {}: a write is [cycle, register, value], the register 0 to 24 or its address (\"$D404\"), the value 0 to 255 (\"$41\")", at + 1);
        let parts = one.as_array().filter(|parts| parts.len() == 3).ok_or_else(wrong)?;
        let (cycle, register, value) = (number(&parts[0]).ok_or_else(wrong)?, number(&parts[1]).ok_or_else(wrong)?, number(&parts[2]).ok_or_else(wrong)?);
        let register = match register {
            0..=24 => register,
            0xD400..=0xD418 => register - 0xD400,
            _ => return Err(format!("write {}: the chip has the registers $D400 to $D418 to write (0 to 24); the rest are read", at + 1)),
        };
        if value > 255 {
            return Err(wrong());
        }
        writes.push((cycle, register as u8, value as u8));
    }
    // In the order given where the cycle is the same: the order is part of what is shown.
    writes.sort_by_key(|write| write.0);
    Ok(writes)
}

/// The lowest and highest of a value in a column of the picture.
#[derive(Clone, Copy)]
struct Span(f32, f32);

impl Span {
    const NONE: Span = Span(f32::MAX, f32::MIN);
    fn add(&mut self, value: f32) {
        *self = Span(self.0.min(value), self.1.max(value));
    }
}

/// One chip's run of the writes.
struct Run {
    model: ChipModel,
    samples: Vec<f32>,
    /// By column: the mix, each voice's output and envelope level, the filter's part.
    mix: Vec<Span>,
    voice: [Vec<Span>; 3],
    level: [Vec<Span>; 3],
    filter: Vec<Span>,
    /// Each voice: the cycle its level first left 0, its highest level and the cycle it
    /// got there, the level at the end.
    rise: [Option<u64>; 3],
    top: [(u8, u64); 3],
    last: [u8; 3],
    /// The readings asked for: the cycle, the levels, the outputs, the filter, OSC3, ENV3.
    read: Vec<(u64, [u8; 3], [f32; 3], f32, u8, u8)>,
    /// The level of each voice at so many places along the view.
    along: Vec<(u64, [u8; 3])>,
}

fn run(model: ChipModel, writes: &Writes, cycles: u64, view: (u64, u64), read_at: &[u64]) -> Run {
    let mut runner = SidRunner::new(model, RATE);
    for &(cycle, register, value) in writes {
        runner.enqueue(cycle, register, value);
    }
    let mut samples = vec![0.0f32; (cycles as f64 * RATE as f64 / PAL_CLOCK_HZ as f64) as usize];
    runner.process(&mut samples);

    // The same writes on a bare chip, a cycle at a time, to see inside.
    let mut sid = Sid::new(model);
    let column = |cycle: u64| ((cycle - view.0) as u128 * PLOT as u128 / (view.1 - view.0).max(1) as u128) as usize;
    let spans = || vec![Span::NONE; PLOT];
    let mut out = Run { model, samples, mix: spans(), voice: [spans(), spans(), spans()], level: [spans(), spans(), spans()], filter: spans(), rise: [None; 3], top: [(0, 0); 3], last: [0; 3], read: Vec::new(), along: Vec::new() };
    let step = ((view.1 - view.0) / 16).max(1);
    let mut next = 0;
    for cycle in 0..cycles {
        while next < writes.len() && writes[next].0 <= cycle {
            sid.write(writes[next].1, writes[next].2);
            next += 1;
        }
        sid.clock();
        let level = [0, 1, 2].map(|voice| sid.envelope(voice));
        for voice in 0..3 {
            if level[voice] > 0 && out.rise[voice].is_none() {
                out.rise[voice] = Some(cycle);
            }
            if level[voice] > out.top[voice].0 {
                out.top[voice] = (level[voice], cycle);
            }
        }
        out.last = level;
        if (view.0..view.1).contains(&cycle) {
            let at = column(cycle).min(PLOT - 1);
            out.mix[at].add(sid.output());
            out.filter[at].add(sid.filter_output());
            for voice in 0..3 {
                out.voice[voice][at].add(sid.voice_output(voice));
                out.level[voice][at].add(level[voice] as f32 / 255.0);
            }
            if (cycle - view.0) % step == 0 {
                out.along.push((cycle, level));
            }
        }
        if read_at.contains(&cycle) {
            out.read.push((cycle, level, [0, 1, 2].map(|voice| sid.voice_output(voice)), sid.filter_output(), sid.read(0x1B), sid.read(0x1C)));
        }
    }
    out
}

fn name(model: ChipModel) -> &'static str {
    if model == ChipModel::Mos6581 {
        "6581"
    } else {
        "8580"
    }
}

pub(crate) const BACK: u32 = 0xFF12_141C;
pub(crate) const PANEL: u32 = 0xFF1B_1F2B;
pub(crate) const GRID: u32 = 0xFF2E_3446;
pub(crate) const INK: u32 = 0xFFC8_CEDD;
pub(crate) const FAINT: u32 = 0xFF7C_859C;
const MARK: u32 = 0xFF4A_3F1E;
const VOICES: [(u32, u32); 3] = [(0xFF8A_4A22, 0xFFFF_9A4D), (0xFF1F_6B45, 0xFF4F_D08A), (0xFF24_5A8F, 0xFF5A_A8F0)];

/// The picture as a PNG file: 8 bits of red, green and blue, no filter on any row.
pub(crate) fn png(pixels: &[u32], width: usize, height: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in pixels.chunks_exact(width) {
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
    let mut packed = vec![0x78, 0x01];
    packed.extend(sid_params::deflate::deflate(&raw));
    packed.extend((b << 16 | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend(sid_params::zip::crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &packed);
    chunk(b"IEND", &[]);
    out
}

/// Which rows a run has: the sound, the voices that were written to, the filter if a
/// voice went through it.
fn rows(writes: &Writes) -> (Vec<usize>, bool) {
    let voices = (0..3).filter(|voice| writes.iter().any(|write| (write.1 as usize) / 7 == *voice && write.1 < 21)).collect();
    (voices, writes.iter().any(|write| write.1 == 0x17 && write.2 & 0x0F != 0))
}

fn draw(title: &str, runs: &[Run], writes: &Writes, view: (u64, u64)) -> Vec<u8> {
    let (voices, filtered) = rows(writes);
    let per_run = 1 + voices.len() + filtered as usize;
    let (width, height) = (LEFT as usize + PLOT + 14, 30 + runs.len() * (per_run * ROW as usize + 8) + 38);
    let mut pixels = vec![BACK; width * height];
    let mut canvas = Canvas::new(&mut pixels, width, height, Scale::ONE);
    canvas.text(8, 9, title, INK);
    let x_of = |cycle: u64| LEFT + ((cycle - view.0) as u128 * PLOT as u128 / (view.1 - view.0).max(1) as u128) as i32;
    let mut top = 28;
    for run in runs {
        let mut row = |canvas: &mut Canvas, label: &str, second: &str, band: &[Span], dark: u32, line: Option<(&[Span], u32)>| {
            let (mid, half) = (top + ROW / 2 - 1, (ROW / 2 - 6) as f32);
            canvas.fill_rect(LEFT, top, PLOT as i32, ROW - 4, PANEL);
            canvas.hline(LEFT, mid, PLOT as i32, GRID);
            for write in writes.iter().filter(|write| (view.0..view.1).contains(&write.0)) {
                canvas.vline(x_of(write.0), top, ROW - 4, MARK);
            }
            canvas.text(8, top + 6, label, INK);
            canvas.text(8, top + 18, second, FAINT);
            // The widest the band gets decides its scale, so that a quiet voice is seen.
            let most = band.iter().filter(|span| span.0 <= span.1).fold(0.0f32, |most, span| most.max(span.0.abs()).max(span.1.abs())).max(1e-6);
            let scale = if line.is_some() { 1.0 } else { most.max(0.05) };
            for (at, span) in band.iter().enumerate().filter(|(_, span)| span.0 <= span.1) {
                let (low, high) = (mid - (span.1 / scale * half) as i32, mid - (span.0 / scale * half) as i32);
                canvas.vline(LEFT + at as i32, low, (high - low).max(1), dark);
            }
            if let Some((levels, color)) = line {
                // The envelope's level as the outline the voice fills: above and below.
                for (at, span) in levels.iter().enumerate().filter(|(_, span)| span.0 <= span.1) {
                    for sign in [-1.0f32, 1.0] {
                        let (a, b) = (mid + (sign * span.0 * half) as i32, mid + (sign * span.1 * half) as i32);
                        canvas.vline(LEFT + at as i32, a.min(b), (a - b).abs().max(1), color);
                    }
                }
            }
            top += ROW;
        };
        let chip = name(run.model);
        row(&mut canvas, "SOUND", chip, &run.mix, INK, None);
        for &voice in &voices {
            row(&mut canvas, &format!("VOICE {}", voice + 1), chip, &run.voice[voice], VOICES[voice].0, Some((&run.level[voice], VOICES[voice].1)));
        }
        if filtered {
            row(&mut canvas, "FILTER", chip, &run.filter, FAINT, None);
        }
        top += 8;
    }
    // The time under the plot: the cycle, and the milliseconds it is.
    for tick in 0..=4u64 {
        let cycle = view.0 + (view.1 - view.0) * tick / 4;
        let x = LEFT + (PLOT as u64 * tick / 4) as i32;
        canvas.vline(x.min(LEFT + PLOT as i32 - 1), top - 6, 5, FAINT);
        for (line, label) in [format!("{:.1} MS", cycle as f64 * 1000.0 / PAL_CLOCK_HZ as f64), format!("CYCLE {cycle}")].iter().enumerate() {
            let width = sid_draw::text_width(label);
            canvas.text((x - if tick == 4 { width } else if tick == 0 { 0 } else { width / 2 }).max(2), top + 3 + 11 * line as i32, label, if line == 0 { INK } else { FAINT });
        }
    }
    png(&pixels, width, height)
}

/// Plays what a call names and says what the chip did.
/// `given`: writes found elsewhere (a stretch of a song), their title and their chip, in
/// place of the call's example or writes.
pub fn play(arguments: &Value, given: Option<(Writes, String, ChipModel)>) -> Result<Probe, String> {
    let model = given.as_ref().map(|given| given.2);
    let (writes, title, chips, look) = match (arguments.get("example").and_then(Value::as_str), arguments.get("writes").and_then(Value::as_array)) {
        (None, None) if given.is_some() => {
            let (writes, title, _) = given.unwrap();
            (writes, title, String::new(), String::new())
        }
        _ if given.is_some() => return Err("give a song (song or file) or example or writes, not two of them".to_string()),
        (Some(name), None) => {
            let (writes, chips, look) = example(name)?;
            (writes, format!("EXAMPLE {name}"), chips, look)
        }
        (None, Some(list)) => (writes_of(list)?, "REGISTER WRITES".to_string(), String::new(), String::new()),
        _ => return Err(format!("give example, the name of one of the guide's examples ({}), or writes, a list of [cycle, register, value], or a song (file or song) with at, the seconds into it", examples().join(", "))),
    };
    if writes.is_empty() {
        return Err("there is no write to play".to_string());
    }
    let seconds = match arguments.get("seconds") {
        None => 1.0,
        Some(value) => match value {
            Value::Number(number) => number.text().parse::<f64>().ok().filter(|n| (0.02..=MAX_SECONDS).contains(n)),
            _ => None,
        }
        .ok_or_else(|| format!("seconds is 0.02 to {MAX_SECONDS}"))?,
    };
    let cycles = (seconds * PAL_CLOCK_HZ as f64) as u64;
    if let Some(late) = writes.iter().find(|write| write.0 >= cycles) {
        return Err(format!("a write at cycle {} is after the end at cycle {cycles} ({seconds} s): give more seconds (a second is {PAL_CLOCK_HZ} cycles)", late.0));
    }
    // The chips: what the call says, else what the example's heading names first.
    let models: Vec<ChipModel> = match arguments.get("model").and_then(Value::as_str) {
        Some("6581") => vec![ChipModel::Mos6581],
        Some("8580") => vec![ChipModel::Mos8580],
        Some("both") => vec![ChipModel::Mos6581, ChipModel::Mos8580],
        Some(other) => return Err(format!("model is \"6581\", \"8580\" or \"both\", not {other:?}")),
        None if chips.contains("6581") && chips.contains("8580") => vec![ChipModel::Mos6581, ChipModel::Mos8580],
        None if chips.contains("6581") => vec![ChipModel::Mos6581],
        None => vec![model.unwrap_or(ChipModel::Mos8580)],
    };
    let view = match arguments.get("view").and_then(Value::as_array) {
        None => (0, cycles),
        Some(pair) => match (pair.first().and_then(number), pair.get(1).and_then(number)) {
            (Some(from), Some(to)) if pair.len() == 2 && from < to && to <= cycles => (from, to),
            _ => return Err(format!("view is [from, to] in cycles, within 0 to {cycles}")),
        },
    };
    let read_at: Vec<u64> = arguments.get("read_at").and_then(Value::as_array).unwrap_or(&[]).iter().map(|value| number(value).filter(|cycle| *cycle < cycles).ok_or_else(|| format!("read_at is a list of cycles below {cycles}"))).collect::<Result<_, _>>()?;
    if read_at.len() > MAX_READS {
        return Err(format!("read_at: at most {MAX_READS} cycles"));
    }

    let runs: Vec<Run> = models.iter().map(|model| run(*model, &writes, cycles, view, &read_at)).collect();
    let (voices, filtered) = rows(&writes);
    let mut said = format!("{} register writes on a chip just made, PAL clock ({PAL_CLOCK_HZ} cycles a second), {cycles} cycles ({seconds} s).", writes.len());
    if !chips.is_empty() {
        said += &format!(" The guide's example for: {chips}.");
    }
    if !look.is_empty() {
        said += &format!("\n{look}");
    }
    for run in &runs {
        let peak = run.samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        let rms = (run.samples.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>() / run.samples.len().max(1) as f64).sqrt();
        said += &format!("\n\nMOS {}: sound peak {peak:.3}, rms {rms:.3}.", name(run.model));
        for &voice in &voices {
            said += &match run.rise[voice] {
                Some(rise) => format!("\n- Voice {}: the envelope's level leaves 0 at cycle {rise}, is highest at {} of 255 from cycle {}, and is {} at the end.", voice + 1, run.top[voice].0, run.top[voice].1, run.last[voice]),
                None => format!("\n- Voice {}: the envelope's level stays 0.", voice + 1),
            };
        }
        if !run.along.is_empty() && !voices.is_empty() {
            said += &format!("\n- The level along the picture (cycle: {}):", voices.iter().map(|voice| format!("voice {}", voice + 1)).collect::<Vec<_>>().join(", "));
            said += &run.along.iter().map(|(cycle, level)| format!(" {cycle}: {}", voices.iter().map(|voice| level[*voice].to_string()).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join(";");
        }
        for (cycle, level, output, filter, osc3, env3) in &run.read {
            said += &format!("\n- At cycle {cycle}: levels {}, {}, {}; voice outputs {:.3}, {:.3}, {:.3}; filter {filter:.3}; OSC3 (read of $D41B) {osc3}; ENV3 (read of $D41C) {env3}.", level[0], level[1], level[2], output[0], output[1], output[2]);
        }
    }
    said += &format!(
        "\n\nThe picture: time from cycle {} to {}, a faint upright line at each write. SOUND is the chip's output. A voice's row is its output before the filter and the volume, inside the outline of its envelope's level.{} Each SOUND and FILTER row is drawn to its own height, so compare shapes there and levels by the numbers. Values are the chip model's, to the cycle. A level is 0 to 255; an output is -1 to 1.",
        view.0,
        view.1,
        if filtered { " FILTER is the filter's part of the mix." } else { "" }
    );
    let title = format!("{title}  {}  {} CYCLES", runs.iter().map(|run| name(run.model)).collect::<Vec<_>>().join(" AND "), view.1 - view.0);
    Ok(Probe { said, sounds: runs.iter().map(|run| (name(run.model), crate::song::wav(&run.samples, None))).collect(), picture: draw(&title, &runs, &writes, view) })
}
