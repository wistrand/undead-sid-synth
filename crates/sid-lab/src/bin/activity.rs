//! Measures a collection of tunes for the lab's Chip activity card and writes what the page holds:
//! each figure's percentiles, the score's levels and percentiles (docs/lab-activity.js), and the
//! table and charts of docs/activity.html between its "activity:" marks. Counts only: no tune,
//! name or per-tune result is written anywhere.
//!
//! cargo run --release -p sid-lab --bin activity -- C64MUSIC [DOCS] [--raw FILE] [--from-raw FILE]
//!
//! --from-raw takes the figures from a raw file an earlier run wrote instead of playing the
//! tunes (seconds instead of half an hour), with the release years from the collection's
//! headers where the file has none: for a change in how the figures are summed or drawn, not
//! in what is counted.
//!
//! --raw writes each tune's figures, by its path in the collection, to FILE as tab-separated
//! text, in the order the tunes finish and flushed every RAW_BATCH of them, so that it can be
//! followed while the run goes: a local record to look into, never committed (it names the
//! collection's tunes).
//!
//! Each tune is played from its start song for its length in DOCUMENTS/Songlengths.md5 (at most
//! LONGEST, UNKNOWN when none is listed), through the same counting as the page (sid_lab::activity).

use sid_lab::activity::{Figures, Activity};
use sid_player::psid::Psid;
use sid_player::Tune;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const LONGEST: f64 = 900.0;
const UNKNOWN: f64 = 180.0;
/// Tunes that play less than this are left out.
const SHORTEST: f64 = 5.0;
/// What one tune may cost before it is cut short: a broken tune can loop without end.
const MAX_CALLS: u64 = 3_000_000;
/// The eras the page compares, by release year: first years, each to the next.
const ERAS: [u32; 9] = [1982, 1985, 1990, 1995, 2000, 2005, 2010, 2015, 2020];
const LAST_YEAR: u32 = 2030;
/// Each figure is cut into this many bands of the collection's tunes for the card's era likeness.
const ERA_BANDS: usize = 12;
/// The --raw file is flushed after this many tunes.
const RAW_BATCH: usize = 500;
/// How the score folds its sum into 0 to 10: 10 s / (s + FOLD).
const FOLD: f64 = 4.0;

/// The card's figures: key, name, what it counts, unit, weight, group. The order is that of the
/// page's file.
const FIGURES: [(&str, &str, &str, &str, f64, usize); 15] = [
    ("speed", "Calls per frame", "How many times per frame the player is called; omitted for self-timed (RSID) tunes.", "x", 1.5, 0),
    ("writes", "Writes per second", "Register writes per second.", "", 2.0, 0),
    ("peakMs", "Most in 1 ms", "The most register writes in any millisecond.", "", 1.5, 0),
    ("slots", "Spread over a frame", "In how many of a frame's 32 parts it writes, on average.", " of 32", 2.0, 0),
    ("volume", "Volume changes", "Volume register changes per second.", "/s", 3.0, 1),
    ("test", "Test bit set", "Times per second a voice's test bit is set.", "/s", 2.5, 1),
    ("flips", "Waveform within notes", "Waveform changes per second while a note sounds.", "/s", 1.5, 2),
    ("envelope", "Envelope within notes", "Envelope changes per second while a note sounds.", "/s", 1.0, 2),
    ("gates", "Gate twice a frame", "Times per second a voice's gate goes both ways in one frame.", "/s", 1.0, 2),
    ("multiplex", "3+ pitches per frame", "Times per second a voice gets three or more pitches in one frame.", "/s", 1.5, 2),
    ("combined", "Combined waveforms", "The share of the voices' time with more than one waveform on and the gate on.", "%", 0.5, 3),
    ("ring", "Ring modulation", "The share of the voices' time with ring modulation and the triangle on and the gate on.", "%", 0.5, 3),
    ("sync", "Hard sync", "The share of the voices' time with hard sync and a waveform on and the gate on.", "%", 0.5, 3),
    ("cpu", "Processor time", "The share of each call the player's code runs, on average.", "", 1.5, 0),
    ("perByte", "States per byte", "Different register states the calls end with, per call rate, for each byte of the program (counted only from 500 states).", "", 3.0, 4),
];
/// The groups as the page has them (docs/lab.js, ACTIVITY_GROUPS), and the names they give.
const GROUPS: [(&str, &str); 5] = [
    ("Speed", "fast player"),
    ("Samples", "sample player"),
    ("Within notes", "shaping within notes"),
    ("Chip features", "chip features"),
    ("Code size", "small program"),
];
/// The order the page's table lists the figures in, by group.
const TABLE: [&str; 15] = ["speed", "writes", "peakMs", "slots", "cpu", "volume", "test", "flips", "envelope", "gates", "multiplex", "combined", "ring", "sync", "perByte"];

/// A tune that runs on its own has no call rate: NaN, left out of the speed's percentiles and
/// of the score.
fn values(f: &Figures) -> [f64; 15] {
    [if f.own_time { f64::NAN } else { f.speed }, f.writes, f.peak_ms, f.slots, f.volume, f.test, f.flips, f.envelope, f.gates, f.multiplex, f.combined, f.ring, f.sync, f.cpu, Activity::per_byte(f)]
}

/// Songlengths.md5: each tune's song lengths in seconds by its path from the collection's root.
fn lengths(path: &Path) -> HashMap<String, Vec<f64>> {
    let mut out = HashMap::new();
    let mut at = String::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        if let Some(p) = line.strip_prefix("; ") {
            at = p.trim().trim_start_matches('/').to_string();
        } else if let Some((_, rest)) = line.split_once('=') {
            let songs = rest
                .split_whitespace()
                .filter_map(|t| {
                    let (m, s) = t.split('(').next()?.split_once(':')?;
                    Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
                })
                .collect();
            out.insert(std::mem::take(&mut at), songs);
        }
    }
    out
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sid")) {
            out.push(path);
        }
    }
}

/// The release year from a SID header's "released" field: its first year from 1980 to
/// LAST_YEAR, if any.
fn released(bytes: &[u8]) -> Option<u32> {
    let field = bytes.get(0x56..0x76)?;
    field.windows(4).find_map(|w| {
        let year = std::str::from_utf8(w).ok()?.parse::<u32>().ok()?;
        (1980..=LAST_YEAR).contains(&year).then_some(year)
    })
}

fn era(year: u32) -> Option<usize> {
    (year >= ERAS[0]).then(|| ERAS.iter().rposition(|first| year >= *first).unwrap())
}

fn era_name(i: usize) -> String {
    let last = ERAS.get(i + 1).map_or(LAST_YEAR, |next| next - 1).min(2026);
    format!("{}-{:02}", ERAS[i], last % 100)
}

/// One tune's figures, or None when it cannot be played or plays too briefly.
fn measure(bytes: &[u8], known: Option<f64>) -> Option<[f64; 15]> {
    let header = Psid::parse_any(bytes).ok()?;
    let mut tune = Tune::load_as(bytes, header.start_song.max(1) - 1, header.video).ok()?;
    let clock = header.video.clock_hz();
    let data = bytes.len().saturating_sub(header.data_offset);
    let own_time = matches!(tune, Tune::Rsid(_));
    let mut activity = Activity::new(clock, header.video.frame_cycles() as u64, tune.frame_cycles(), data, own_time);
    let target = (known.map_or(UNKNOWN, |s| s.clamp(1.0, LONGEST)) * clock as f64) as u64;
    let mut calls = 0u64;
    while tune.machine_time() < target && calls < MAX_CALLS {
        let began = tune.machine_time();
        let Ok(writes) = tune.play_frame() else { break };
        let busy = tune.busy_cycles();
        activity.call(began, writes.iter().map(|w| (w.cycle, w.addr as u8 & 0x1F, w.val)), busy);
        calls += 1;
    }
    let figures = activity.figures(tune.machine_time());
    (figures.seconds >= SHORTEST).then(|| values(&figures))
}

/// A number with `digits` significant digits, written as briefly as it reads.
fn prec(x: f64, digits: usize) -> f64 {
    format!("{:.*e}", digits.saturating_sub(1), x).parse().unwrap_or(x)
}

/// The value at each percentile from 0 to 100.
fn percentiles(mut values: Vec<f64>) -> Vec<f64> {
    values.retain(|v| !v.is_nan());
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len().max(1);
    (0..=100).map(|i| prec(values[((i as f64 / 100.0) * (n - 1) as f64) as usize], 4)).collect()
}

fn joined(values: &[f64]) -> String {
    values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Today as YYYY-MM-DD, from the system clock.
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

struct Levels {
    common: f64,
    rare: f64,
    weight: f64,
}

/// What a tune's figures add to the score's sum, by group.
fn parts(values: &[f64; 15], levels: &[Levels]) -> [f64; 5] {
    let mut sums = [0.0; 5];
    for (i, figure) in FIGURES.iter().enumerate() {
        let level = &levels[i];
        let value = values[i];
        if value > level.common && level.rare > level.common {
            let way = ((value / level.common).ln() / (level.rare / level.common).ln()).min(1.5);
            sums[figure.5] += level.weight * way * way;
        }
    }
    sums
}

fn score(sum: f64) -> f64 {
    10.0 * sum / (sum + FOLD)
}

// The drawings, as SVG text, styled by docs/activity.html.

fn n1(x: f64) -> String {
    format!("{x:.1}")
}

/// How the tunes spread over an axis, from percentiles: tunes per bin.
fn spread(table: &[f64], x: &dyn Fn(f64) -> f64, bins: usize) -> Vec<f64> {
    let mut count = vec![0.0; bins];
    let b = bins as f64;
    for i in 0..100 {
        let (lo, hi) = (x(table[i]), x(table[i + 1]));
        if hi - lo < 1.0 / b {
            count[((lo * b) as usize).min(bins - 1)] += 1.0;
            continue;
        }
        for k in (lo * b) as usize..((hi * b).ceil() as usize).min(bins) {
            let over = hi.min((k + 1) as f64 / b) - lo.max(k as f64 / b);
            count[k] += over / (hi - lo);
        }
    }
    count
}

fn bars(count: &[f64], width: f64, height: f64, x0: f64, y0: f64) -> String {
    let most = count.iter().map(|c| c.sqrt()).fold(1e-9, f64::max);
    let w = width / count.len() as f64;
    count
        .iter()
        .enumerate()
        .filter(|(_, c)| **c > 0.0)
        .map(|(i, c)| {
            let h = c.sqrt() / most * height;
            format!("<rect class=\"world\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>", n1(x0 + i as f64 * w + 0.5), n1(y0 + height - h), n1((w - 1.0).max(0.5)), n1(h))
        })
        .collect()
}

/// A figure's axis: logarithmic from 0, as the card draws it.
fn axis(level: &Levels) -> impl Fn(f64) -> f64 {
    let most = level.rare * 3.0;
    let scale = level.common / 4.0;
    move |v: f64| (v.max(0.0) / scale).ln_1p() / (most / scale).ln_1p()
}

fn mini(name: &str, table: &[f64], level: &Levels) -> String {
    let x = axis(level);
    format!(
        "<svg class=\"mini\" viewBox=\"0 0 160 26\" role=\"img\" aria-label=\"How the collection spreads over {name}\">{}<line class=\"common\" x1=\"{c}\" x2=\"{c}\" y1=\"0\" y2=\"26\"/><line class=\"rare\" x1=\"{r}\" x2=\"{r}\" y1=\"0\" y2=\"26\"/></svg>",
        bars(&spread(table, &x, 40), 160.0, 20.0, 0.0, 2.0),
        c = n1(x(level.common) * 160.0),
        r = n1(x(level.rare) * 160.0),
    )
}

fn shown(key: &str, unit: &str, v: f64) -> String {
    if key == "cpu" || unit == "%" {
        format!("{} %", prec(v * 100.0, 2))
    } else if v >= 100.0 {
        format!("{}{unit}", thousands(v.round() as usize))
    } else {
        format!("{}{unit}", prec(v, 3))
    }
}

fn rows(tables: &[Vec<f64>], levels: &[Levels]) -> String {
    let mut out = Vec::new();
    for (group, (title, _)) in GROUPS.iter().enumerate() {
        let keys: Vec<usize> = TABLE.iter().map(|k| FIGURES.iter().position(|f| f.0 == *k).unwrap()).filter(|i| FIGURES[*i].5 == group).collect();
        for (n, &i) in keys.iter().enumerate() {
            let (key, name, what, unit, weight, _) = FIGURES[i];
            let first = if n == 0 { format!("<td rowspan=\"{}\">{title}</td>", keys.len()) } else { String::new() };
            out.push(format!(
                "        <tr>{first}<td>{name}</td><td>{what}</td><td class=\"spreadcell\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{weight}</td></tr>",
                mini(name, &tables[i], &levels[i]),
                shown(key, unit, tables[i][50]),
                shown(key, unit, levels[i].common),
                shown(key, unit, levels[i].rare),
            ));
        }
    }
    out.join("\n")
}

fn score_spread(table: &[f64]) -> String {
    let (w, h, left, bottom) = (640.0, 150.0, 40.0, 30.0);
    let xs = |v: f64| left + v / 10.0 * w;
    let mut s = format!("<svg class=\"chart\" viewBox=\"0 0 {} {}\" role=\"img\" aria-label=\"How the collection's tunes spread over the score from 0 to 10\">", left + w + 20.0, h + bottom + 20.0);
    s += &bars(&spread(table, &|v| v / 10.0, 50), w, h, left, 10.0);
    s += &format!("<line class=\"axis\" x1=\"{left}\" x2=\"{}\" y1=\"{}\" y2=\"{}\"/>", left + w, h + 10.0, h + 10.0);
    for v in 0..=10 {
        s += &format!("<text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{v}</text>", xs(v as f64), h + 26.0);
    }
    for (p, label, class, y) in [(50, "half below", "common", 20.0), (90, "one in ten above", "common", 44.0), (99, "one in a hundred above", "rare", 68.0)] {
        let v = table[p];
        s += &format!("<line class=\"{class}\" x1=\"{x}\" x2=\"{x}\" y1=\"6\" y2=\"{}\"/><text class=\"note\" x=\"{}\" y=\"{y}\">{label} {v:.1}</text>", h + 10.0, n1(xs(v) + 5.0), x = n1(xs(v)));
    }
    s + &format!("<text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">score</text></svg>", left + w / 2.0, h + 44.0)
}

fn contribution() -> String {
    let (w, h, left, top) = (400.0, 180.0, 44.0, 14.0);
    let xs = |q: f64| left + (q + 0.5) / 2.5 * w;
    let ys = |y: f64| top + h - y / 2.4 * h;
    let points: Vec<String> = (0..=125).map(|i| -0.5 + i as f64 * 0.02).map(|q| { let c = q.clamp(0.0, 1.5); format!("{},{}", n1(xs(q)), n1(ys(c * c))) }).collect();
    let mut s = format!("<svg class=\"chart small\" viewBox=\"0 0 {} {}\" role=\"img\" aria-label=\"What one figure adds to the sum, by its place between the common and the rare level\">", left + w + 16.0, top + h + 46.0);
    for y in [0.0, 1.0, 2.25] {
        s += &format!("<line class=\"grid\" x1=\"{left}\" x2=\"{}\" y1=\"{y1}\" y2=\"{y1}\"/><text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{y}</text>", left + w, left - 6.0, n1(ys(y) + 4.0), y1 = n1(ys(y)));
    }
    s += &format!(
        "<line class=\"common\" x1=\"{a}\" x2=\"{a}\" y1=\"{top}\" y2=\"{b}\"/><line class=\"rare\" x1=\"{r}\" x2=\"{r}\" y1=\"{top}\" y2=\"{b}\"/><line class=\"grid\" x1=\"{c}\" x2=\"{c}\" y1=\"{top}\" y2=\"{b}\" stroke-dasharray=\"3 3\"/>",
        a = xs(0.0), r = xs(1.0), c = xs(1.5), b = top + h,
    );
    s += &format!("<polyline class=\"curve\" points=\"{}\"/>", points.join(" "));
    s += &format!(
        "<text class=\"tick\" x=\"{}\" y=\"{y}\" text-anchor=\"middle\">common</text><text class=\"tick\" x=\"{}\" y=\"{y}\" text-anchor=\"middle\">rare</text><text class=\"tick\" x=\"{}\" y=\"{y}\" text-anchor=\"middle\">cap</text>",
        xs(0.0), xs(1.0), xs(1.5), y = top + h + 16.0,
    );
    s + &format!("<text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">the figure, on a logarithmic scale</text></svg>", left + w / 2.0, top + h + 36.0)
}

fn fold(table: &[f64]) -> String {
    let (w, h, left, top, most) = (400.0, 180.0, 44.0, 14.0, 40.0);
    let xs = |s: f64| left + s / most * w;
    let ys = |v: f64| top + h - v / 10.0 * h;
    let points: Vec<String> = (0..=80).map(|i| i as f64 * 0.5).map(|s| format!("{},{}", n1(xs(s)), n1(ys(score(s))))).collect();
    let mut s = format!("<svg class=\"chart small\" viewBox=\"0 0 {} {}\" role=\"img\" aria-label=\"How the sum becomes the score\">", left + w + 16.0, top + h + 46.0);
    for v in [0.0, 5.0, 10.0] {
        s += &format!("<line class=\"grid\" x1=\"{left}\" x2=\"{}\" y1=\"{y}\" y2=\"{y}\"/><text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{v}</text>", left + w, left - 6.0, n1(ys(v) + 4.0), y = n1(ys(v)));
    }
    for v in [0, 10, 20, 30, 40] {
        s += &format!("<text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{v}</text>", xs(v as f64), top + h + 16.0);
    }
    s += &format!("<polyline class=\"curve\" points=\"{}\"/>", points.join(" "));
    for p in [50, 90, 99] {
        let v = table[p];
        s += &format!("<circle class=\"{} dot\" cx=\"{}\" cy=\"{}\" r=\"4\"/>", if p == 99 { "rare" } else { "common" }, n1(xs(FOLD * v / (10.0 - v))), n1(ys(v)));
    }
    s + &format!("<text class=\"tick\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">the sum s</text></svg>", left + w / 2.0, top + h + 36.0)
}

fn names(count: &[(usize, usize)], top: usize) -> String {
    let (w, row, left) = (420.0, 26.0, 170.0);
    let most = count.iter().map(|c| c.1).max().unwrap_or(1).max(1) as f64;
    let mut s = format!("<svg class=\"chart small\" viewBox=\"0 0 {} {}\" role=\"img\" aria-label=\"Which groups name the tunes in the top one percent\">", left + w + 50.0, count.len() as f64 * row + 10.0);
    for (i, &(group, n)) in count.iter().enumerate() {
        let y = 6.0 + i as f64 * row;
        let width = n as f64 / most * w;
        s += &format!(
            "<text class=\"label\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text><rect class=\"bar\" x=\"{left}\" y=\"{}\" width=\"{}\" height=\"16\" rx=\"3\"/><text class=\"tick\" x=\"{}\" y=\"{}\">{} %</text>",
            left - 8.0, y + 14.0, GROUPS[group].1, y + 2.0, n1(width), n1(left + width + 6.0), y + 14.0, (100.0 * n as f64 / top.max(1) as f64).round(),
        );
    }
    s + "</svg>"
}

/// One small chart per figure: the share of each era's tunes past its common level, on one scale
/// for all, with the era where it was most common named.
fn era_charts(share: &dyn Fn(usize, usize) -> f64) -> String {
    let most = (0..15).flat_map(|i| (0..ERAS.len()).map(move |e| (e, i))).map(|(e, i)| share(e, i)).fold(0.05, f64::max);
    let (w, h, top, bottom) = (220.0, 64.0, 16.0, 14.0);
    let n = ERAS.len() as f64;
    let xs = |e: usize| 8.0 + e as f64 * (w - 16.0) / (n - 1.0);
    let ys = |v: f64| top + (1.0 - v / most) * (h - top - bottom) ;
    let mut out = String::from("      <div class=\"erachart\">\n");
    for key in TABLE {
        let i = FIGURES.iter().position(|f| f.0 == key).unwrap();
        let values: Vec<f64> = (0..ERAS.len()).map(|e| share(e, i)).collect();
        let peak = (0..ERAS.len()).fold(0, |a, e| if values[e] > values[a] { e } else { a });
        let line: Vec<String> = values.iter().enumerate().map(|(e, v)| format!("{},{}", n1(xs(e)), n1(ys(*v)))).collect();
        let area = format!("{},{} {} {},{}", n1(xs(0)), n1(ys(0.0)), line.join(" "), n1(xs(ERAS.len() - 1)), n1(ys(0.0)));
        // The label keeps inside the chart: from the dot rightward near the left, leftward near the right.
        let at = xs(peak);
        let (anchor, label_x) = if at < w * 0.35 { ("start", (at - 4.0).max(2.0)) } else if at > w * 0.65 { ("end", (at + 4.0).min(w - 2.0)) } else { ("middle", at) };
        out += &format!(
            "        <figure><svg viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"{name} by era: most common in {era}, {pct} %\"><line class=\"axis\" x1=\"{x0}\" x2=\"{x1}\" y1=\"{yb}\" y2=\"{yb}\"/><polygon class=\"era\" points=\"{area}\"/><polyline class=\"curve\" points=\"{line}\"/><circle class=\"dot rare\" cx=\"{px}\" cy=\"{py}\" r=\"3.5\"/><text class=\"note\" x=\"{lx}\" y=\"{ty}\" text-anchor=\"{anchor}\">{era} {pct} %</text><text class=\"tick\" x=\"{x0}\" y=\"{h}\" text-anchor=\"start\">{first}</text><text class=\"tick\" x=\"{x1}\" y=\"{h}\" text-anchor=\"end\">{last}</text></svg><figcaption>{name}</figcaption></figure>\n",
            name = FIGURES[i].1,
            era = era_name(peak),
            pct = (values[peak] * 100.0).round(),
            x0 = n1(xs(0)),
            x1 = n1(xs(ERAS.len() - 1)),
            yb = n1(ys(0.0)),
            px = n1(xs(peak)),
            lx = n1(label_x),
            py = n1(ys(values[peak])),
            ty = n1((ys(values[peak]) - 6.0).max(10.0)),
            first = ERAS[0],
            last = 2026,
            line = line.join(" "),
        );
    }
    out + "      </div>"
}

/// Eras against figures as a table whose cells are shaded by the share of each era's tunes past
/// the figure's common level.
fn era_table(tunes: &[usize], share: &dyn Fn(usize, usize) -> f64) -> String {
    let mut s = String::from("      <table class=\"eras\">\n        <tr><th>Figure</th>");
    for e in 0..ERAS.len() {
        s += &format!("<th>{}</th>", era_name(e));
    }
    s += "</tr>\n";
    for key in TABLE {
        let i = FIGURES.iter().position(|f| f.0 == key).unwrap();
        s += &format!("        <tr><td>{}</td>", FIGURES[i].1);
        for e in 0..ERAS.len() {
            let v = share(e, i);
            s += &format!("<td style=\"background: color-mix(in srgb, var(--accent) {}%, transparent)\">{} %</td>", ((v * 250.0).min(80.0)).round(), (v * 100.0).round());
        }
        s += "</tr>\n";
    }
    s += "        <tr class=\"count\"><td>Tunes</td>";
    for n in tunes {
        s += &format!("<td>{}</td>", thousands(*n));
    }
    s + "</tr>\n      </table>"
}

/// Puts `content` between every "<!-- activity:NAME -->" and "<!-- /activity:NAME -->".
fn fill(page: &mut String, name: &str, content: &str) {
    let (open, close) = (format!("<!-- activity:{name} -->"), format!("<!-- /activity:{name} -->"));
    let mut from = 0;
    let mut found = false;
    while let Some(start) = page[from..].find(&open).map(|i| from + i + open.len()) {
        let end = start + page[start..].find(&close).unwrap_or_else(|| panic!("{close} is missing"));
        page.replace_range(start..end, content);
        from = start + content.len() + close.len();
        found = true;
    }
    assert!(found, "{open} is missing from the page");
}

/// Plays every tune of the collection and counts its figures, with its release year; with a raw
/// file, writes each tune's row to it as it finishes.
fn measure_all(root: &Path, raw: Option<PathBuf>) -> Vec<([f64; 15], Option<u32>)> {
    let root = root.to_path_buf();
    let songs = Arc::new(lengths(&root.join("DOCUMENTS/Songlengths.md5")));
    let mut list = Vec::new();
    files(&root, &mut list);
    let list = Arc::new(list);
    let next = Arc::new(AtomicUsize::new(0));
    let found = Arc::new(Mutex::new(Vec::new()));
    let raw = raw.map(|path| {
        let file = std::fs::File::create(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut out = std::io::BufWriter::new(file);
        let head: Vec<&str> = FIGURES.iter().map(|f| f.0).collect();
        writeln!(out, "path\treleased\t{}", head.join("\t")).expect("the --raw file");
        eprintln!("writing {}", path.display());
        Arc::new(Mutex::new((out, 0usize)))
    });
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    eprintln!("{} tunes on {threads} threads", list.len());
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let (list, next, found, songs, root, raw) = (list.clone(), next.clone(), found.clone(), songs.clone(), root.clone(), raw.clone());
            std::thread::spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = list.get(i) else { break };
                if i % 2000 == 0 {
                    eprintln!("{i}/{}", list.len());
                }
                let Ok(bytes) = std::fs::read(path) else { continue };
                let name = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/");
                let start = Psid::parse_any(&bytes).map_or(0, |h| h.start_song.max(1) as usize - 1);
                let known = songs.get(name.trim_start_matches('/')).and_then(|l| l.get(start).copied());
                let year = released(&bytes);
                if let Ok(Some(values)) = std::panic::catch_unwind(|| measure(&bytes, known)) {
                    if let Some(raw) = &raw {
                        let cells: Vec<String> = values.iter().map(|v| if v.is_nan() { String::new() } else { prec(*v, 6).to_string() }).collect();
                        let mut raw = raw.lock().unwrap();
                        let (out, rows) = &mut *raw;
                        writeln!(out, "{name}\t{}\t{}", year.map_or(String::new(), |y| y.to_string()), cells.join("\t")).expect("the --raw file");
                        *rows += 1;
                        if *rows % RAW_BATCH == 0 {
                            out.flush().expect("the --raw file");
                        }
                    }
                    found.lock().unwrap().push((values, year));
                }
            })
        })
        .collect();
    for handle in handles {
        let _ = handle.join();
    }
    if let Some(raw) = &raw {
        raw.lock().unwrap().0.flush().expect("the --raw file");
    }
    let measured = std::mem::take(&mut *found.lock().unwrap());
    measured
}

/// The figures and years a raw file holds. A file without a "released" column (written before
/// it had one) gets the years from the collection's headers.
fn read_raw(file: &Path, root: &Path) -> Vec<([f64; 15], Option<u32>)> {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    let column = |key: &str| head.iter().position(|h| *h == key);
    let at: Vec<usize> = FIGURES.iter().map(|f| column(f.0).unwrap_or_else(|| panic!("{} has no column {}", file.display(), f.0))).collect();
    let year_at = column("released");
    let out: Vec<_> = lines
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            let mut values = [0.0; 15];
            for (value, i) in values.iter_mut().zip(&at) {
                *value = cells.get(*i).and_then(|c| c.parse().ok()).unwrap_or(f64::NAN);
            }
            let year = match year_at {
                Some(i) => cells.get(i).and_then(|c| c.parse().ok()),
                None => std::fs::read(root.join(cells[0])).ok().and_then(|bytes| released(&bytes)),
            };
            (values, year)
        })
        .collect();
    eprintln!("{} tunes read from {}", out.len(), file.display());
    out
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let raw = args.iter().position(|a| a == "--raw").map(|at| {
        let path = args.get(at + 1).cloned().unwrap_or_else(|| {
            eprintln!("--raw needs a file");
            std::process::exit(2);
        });
        args.drain(at..at + 2);
        PathBuf::from(path)
    });
    let from_raw = args.iter().position(|a| a == "--from-raw").map(|at| {
        let path = args.get(at + 1).cloned().unwrap_or_else(|| {
            eprintln!("--from-raw needs a file");
            std::process::exit(2);
        });
        args.drain(at..at + 2);
        PathBuf::from(path)
    });
    let Some(root) = args.get(1).map(PathBuf::from) else {
        eprintln!("usage: activity C64MUSIC [DOCS] [--raw FILE] [--from-raw FILE]   (DOCS defaults to docs)");
        std::process::exit(2);
    };
    let docs = PathBuf::from(args.get(2).map_or("docs", String::as_str));
    let measured = match from_raw {
        Some(file) => read_raw(&file, &root),
        None => measure_all(&root, raw),
    };
    let tunes = measured.len();
    eprintln!("{tunes} tunes measured");

    let tables: Vec<Vec<f64>> = (0..15).map(|i| percentiles(measured.iter().map(|(v, _)| v[i]).collect())).collect();
    let levels: Vec<Levels> = FIGURES
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let rare = tables[i][99];
            let common = tables[i][90].max(rare * 0.03).max(1e-6);
            Levels { common: prec(common, 3), rare: prec(rare, 3), weight: f.4 }
        })
        .collect();
    let sums: Vec<[f64; 5]> = measured.iter().map(|(v, _)| parts(v, &levels)).collect();
    // For each era: its tunes, and for each figure the share of them past its common level.
    let mut era_tunes = [0usize; ERAS.len()];
    let mut era_past = [[0usize; 15]; ERAS.len()];
    for (values, year) in &measured {
        let Some(e) = year.and_then(era) else { continue };
        era_tunes[e] += 1;
        for (i, level) in levels.iter().enumerate() {
            if values[i] > level.common {
                era_past[e][i] += 1;
            }
        }
    }
    // For the card's era likeness: each figure's band edges (at the collection's percentiles,
    // repeats dropped), and per era the share of its tunes in each band, one added to each count.
    let edges: Vec<Vec<f64>> = tables
        .iter()
        .map(|t| {
            let mut e: Vec<f64> = (1..ERA_BANDS).map(|j| t[(j * 100 + ERA_BANDS / 2) / ERA_BANDS]).collect();
            e.dedup();
            e
        })
        .collect();
    let band = |i: usize, x: f64| edges[i].iter().filter(|edge| x > **edge).count();
    let mut in_band: Vec<Vec<Vec<f64>>> = edges.iter().map(|e| vec![vec![1.0; e.len() + 1]; ERAS.len()]).collect();
    for (values, year) in &measured {
        let Some(e) = year.and_then(era) else { continue };
        for (i, v) in values.iter().enumerate() {
            if !v.is_nan() {
                in_band[i][e][band(i, *v)] += 1.0;
            }
        }
    }
    let bands_json: Vec<String> = FIGURES
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let eras: Vec<String> = in_band[i]
                .iter()
                .map(|counts| {
                    let total: f64 = counts.iter().sum();
                    format!("[{}]", counts.iter().map(|c| prec(c / total, 3).to_string()).collect::<Vec<_>>().join(","))
                })
                .collect();
            format!("\"{}\":{{\"edges\":[{}],\"eras\":[{}]}}", f.0, joined(&edges[i]), eras.join(","))
        })
        .collect();
    let era_share = |e: usize, i: usize| if era_tunes[e] > 0 { era_past[e][i] as f64 / era_tunes[e] as f64 } else { 0.0 };
    let score_table = percentiles(sums.iter().map(|p| score(p.iter().sum())).collect());
    // The groups that name the tunes in the top 1 %: those giving a quarter of the sum or more.
    let cut = score_table[99];
    let mut named = [0usize; 5];
    let mut top = 0;
    for p in &sums {
        let total: f64 = p.iter().sum();
        if score(total) >= cut {
            top += 1;
            for (g, sum) in p.iter().enumerate() {
                if *sum >= total / 4.0 {
                    named[g] += 1;
                }
            }
        }
    }
    let mut named: Vec<(usize, usize)> = named.into_iter().enumerate().filter(|n| n.1 > 0).collect();
    named.sort_by(|a, b| b.1.cmp(&a.1));
    let made = today();

    let level_json: Vec<String> = FIGURES.iter().zip(&levels).map(|(f, l)| format!("\"{}\":[{},{},{}]", f.0, l.common, l.rare, l.weight)).collect();
    let table_json: Vec<String> = FIGURES.iter().zip(&tables).map(|(f, t)| format!("\"{}\":[{}]", f.0, joined(t))).collect();
    // Per era: its name, its tunes, and per figure the share past the common level.
    let era_names: Vec<String> = (0..ERAS.len()).map(|e| format!("\"{}\"", era_name(e))).collect();
    let shares: Vec<String> = FIGURES
        .iter()
        .enumerate()
        .map(|(i, f)| format!("\"{}\":[{}]", f.0, (0..ERAS.len()).map(|e| prec(era_share(e, i), 3).to_string()).collect::<Vec<_>>().join(",")))
        .collect();
    let eras_json = format!(
        "{{\"names\":[{}],\"tunes\":[{}],\"share\":{{{}}},\"bands\":{{{}}}}}",
        era_names.join(","),
        era_tunes.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","),
        shares.join(","),
        bands_json.join(","),
    );
    let script = format!(
        "// What the lab's Chip activity card measures a tune against: for each of its figures, the value at\n// each percentile from 0 to 100 over the tunes of the High Voltage SID Collection, the levels its\n// score starts and reaches its mark at with each figure's weight, and the score's own percentiles.\n// Counts only, no tune or name. Made {made} from {tunes} tunes, each played from its start song\n// for its listed length (at most 15 minutes, 3 when none is listed), all chips together, by\n// crates/sid-lab/src/bin/activity.rs; never edit it by hand.\nexport default {{\"tunes\":{tunes},\"made\":\"{made}\",\"levels\":{{{}}},\"tables\":{{{}}},\"score\":[{}],\"eras\":{}}};\n",
        level_json.join(","),
        table_json.join(","),
        joined(&score_table),
        eras_json,
    );
    std::fs::write(docs.join("lab-activity.js"), script).expect("docs/lab-activity.js");

    let page_path = docs.join("activity.html");
    let mut page = std::fs::read_to_string(&page_path).expect("docs/activity.html");
    fill(&mut page, "tunes", &thousands(tunes));
    fill(&mut page, "made", &made);
    fill(&mut page, "rows", &format!("\n{}\n        ", rows(&tables, &levels)));
    fill(&mut page, "contribution", &contribution());
    fill(&mut page, "fold", &fold(&score_table));
    fill(&mut page, "half", &format!("{:.1}", score_table[50]));
    fill(&mut page, "tenth", &format!("{:.1}", score_table[90]));
    fill(&mut page, "hundredth", &format!("{:.1}", score_table[99]));
    fill(&mut page, "spread", &score_spread(&score_table));
    fill(&mut page, "names", &names(&named, top));
    fill(&mut page, "top", &top.to_string());
    fill(&mut page, "eracharts", &format!("\n{}\n    ", era_charts(&|e, i| era_share(e, i))));
    fill(&mut page, "eras", &format!("\n{}\n      ", era_table(&era_tunes, &|e, i| era_share(e, i))));
    fill(&mut page, "dated", &thousands(era_tunes.iter().sum()));
    std::fs::write(&page_path, page).expect("docs/activity.html");
    eprintln!("wrote {} and {}", docs.join("lab-activity.js").display(), page_path.display());
}
