//! A song a model wrote, as sound and as a .sid file. The format and the reasons
//! are in agent_docs/plan.md, "UndeadSID as tools for an AI assistant"; the model's own
//! description of it is mcp-guide-songs.md.
//!
//! A track plays either a sound in the .sidpatch form on a voice of a named chip, through
//! the format's reference player (`sid_player::play`), or a plugin patch on a chip of its
//! own, through the plugin's instrument. A song whose tracks are all of the first kind,
//! on one chip, is the registers of that chip frame by frame, and that is what the .sid
//! file replays: its sound and the rendered sound are then the same writes.

use std::collections::BTreeMap;
use std::sync::Arc;

use sid_core::runner::SidRunner;
use sid_core::ChipModel;
use sid_params::params;
use sid_params::player::Player as Plugin;
use sid_player::bank::{Bank, Clock, Model, Patch, Pitch, PitchEnd, PitchStep, Slot};
use sid_player::json::Value;
use sid_player::sidsong::{self, SidSong, Tie};

pub const RATE: u32 = 44_100;
/// What a server has played and may be asked for again: each chip's sound by the
/// register writes that made it, each of the synth's tracks by its settings and notes,
/// both before level and place. A change to one track or to the mix then plays only
/// what changed: a track of grains is a chip for every grain. Only whole songs are
/// kept, and a stretch is cut from one that is. What was played is what would be played
/// again, sample for sample, since nothing in it is left to chance between two runs.
#[derive(Default)]
pub struct Kept {
    chips: Vec<Arc<KeptChip>>,
    tracks: Vec<Arc<KeptTrack>>,
}

struct KeptChip {
    model: ChipModel,
    volume: u8,
    frames: Vec<Vec<(u8, u8)>>,
    out: Vec<f32>,
    /// Each voice on its own: its peak and its rms.
    peaks: [f32; 3],
    rms: [f32; 3],
}

struct KeptTrack {
    plain: Box<[i32; params::COUNT]>,
    /// Each note's first sample, the sample it is let go on, and the note.
    notes: Vec<(usize, usize, u8)>,
    sides: (Vec<f32>, Vec<f32>),
}

impl Kept {
    /// Samples kept at the most, about 190 MB: some eleven minutes of tracks. The
    /// oldest go first.
    const SAMPLES: usize = 48_000_000;

    fn keep(&mut self, add: impl FnOnce(&mut Kept)) {
        add(self);
        let held = |kept: &Kept| kept.chips.iter().map(|chip| chip.out.len()).sum::<usize>() + kept.tracks.iter().map(|track| track.sides.0.len() * 2).sum::<usize>();
        while held(self) > Kept::SAMPLES && self.chips.len() + self.tracks.len() > 1 {
            // The larger store's oldest: tracks are what fill it.
            if self.tracks.len() > 1 || self.chips.is_empty() {
                self.tracks.remove(0);
            } else {
                self.chips.remove(0);
            }
        }
    }
}

/// How long before a stretch of a song a track of the synth's starts playing for it, in
/// seconds: what a release or a grain that began earlier still gives is in the stretch.
pub const LEAD: f64 = 3.0;
const MAX_SECONDS: f64 = 300.0;
const MAX_NOTES: usize = 20_000;
/// What a .sidsong file calls this synth, on a track it plays. Its sound there is
/// `{"settings": {"ID": value}}`: docs/sidsong-sound.md.
pub const INSTRUMENT: &str = sid_params::songfile::INSTRUMENT;
/// One video frame of the PAL machine, which is one call of a patch.
const FRAME: u64 = 19_656;
const CLOCK: u64 = 985_248;
/// Where a write of a frame lands after the frame's start, and how far apart two are: as
/// the .sid file's play routine spaces them, to within a few cycles.
const FIRST_WRITE: u64 = 60;
const WRITE_APART: u64 = 47;

struct Chip {
    name: String,
    model: ChipModel,
    volume: u8,
    level: f32,
    pan: f32,
    /// Cutoff, resonance and mode bits written before the first note, for patches that
    /// only route their voice.
    filter: Option<(u16, u8, u8)>,
    /// The cutoff moved by the song: (seconds, cutoff), rising in time. A line from each
    /// to the next, and the last held.
    moves: Vec<(f64, u16)>,
}

enum Sound {
    /// One voice's sound, in the .sidpatch form.
    Voice(Box<Patch>),
    /// A whole plugin patch, as plain parameter values.
    Plugin(Box<[i32; params::COUNT]>),
}

struct Note {
    /// Where the song has it, for a message.
    beat: f64,
    start: f64,
    length: f64,
    midi: u8,
    chord: usize,
    /// A slide into the note: the note it comes from, and how long it takes, in seconds.
    slide: Option<(u8, f64)>,
}

struct Track {
    name: String,
    sound: String,
    chip: Option<usize>,
    /// 0 to 2 when the song names the voice.
    voice: Option<usize>,
    level: f32,
    pan: f32,
    notes: Vec<Note>,
}

pub struct Song {
    pub title: String,
    pub author: String,
    pub released: String,
    tail: f64,
    /// The second each whole beat falls on, from beat 0 to the last note's end.
    beats: Vec<f64>,
    /// The tempo from a second on, in beats a minute, the first from 0.
    tempo: Vec<(f64, f64)>,
    /// A song that was read from a .sidsong file and not written for these tools: it is
    /// played as it is. Its chips are [Song::chips] in its order, its tracks for the synth
    /// are [Song::tracks], and its notes on the chips are only here.
    given: Option<SidSong>,
    chips: Vec<Chip>,
    sounds: BTreeMap<String, Sound>,
    tracks: Vec<Track>,
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.text().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}

fn whole(value: Option<&Value>, what: &str, low: i64, high: i64, default: i64) -> Result<i64, String> {
    match value {
        None => Ok(default),
        Some(value) => value.as_i64().filter(|n| (low..=high).contains(n)).ok_or_else(|| format!("{what} must be a whole number from {low} to {high}")),
    }
}

fn members<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a [(String, Value)], String> {
    match value {
        None => Ok(&[]),
        Some(value) => value.as_object().ok_or_else(|| format!("{what} must be an object")),
    }
}

/// A number as a JSON value.
fn value_of(number: f64) -> Value {
    sid_player::json::parse(&format!("{number}")).unwrap_or(Value::Null)
}

/// A track's notes as they are written out: its own `notes`, and each pattern its `play`
/// places, moved to its beat and transposed, all in the order of their starts. A pattern
/// is a list of notes from beat 0, or `{"length": beats, "notes": [...]}`; a placing is
/// `[pattern, beat]`, `[pattern, beat, semitones]` or an object with `pattern`, `at` (a
/// beat or a list of them), `times`, `every` and `transpose`.
fn placed(track: &Value, patterns: Option<&Value>, name: &str) -> Result<Vec<Value>, String> {
    let mut notes: Vec<Value> = match (track.get("notes"), track.get("play")) {
        (Some(notes), _) => notes.as_array().ok_or_else(|| format!("{name}: notes is a list"))?.to_vec(),
        (None, Some(_)) => Vec::new(),
        (None, None) => return Err(format!("{name}: notes is missing (or play, a list of patterns to place)")),
    };
    for (at, one) in track.get("play").map(|play| play.as_array().ok_or_else(|| format!("{name}: play is a list of placings"))).transpose()?.unwrap_or(&[]).iter().enumerate() {
        let wrong = || format!("{name}: placing {} of play is [pattern, beat], [pattern, beat, semitones] or an object with pattern, at (a beat or a list of beats), and optionally times, every (beats from one time to the next) and transpose", at + 1);
        let (pattern, beats, times, every, transpose) = match one {
            Value::Array(parts) if (2..=3).contains(&parts.len()) => (parts[0].as_str(), vec![number(&parts[1]).ok_or_else(wrong)?], 1, None, parts.get(2).map(|semitones| semitones.as_i64().ok_or_else(wrong)).transpose()?.unwrap_or(0)),
            Value::Object(_) => {
                let beats = match one.get("at") {
                    Some(Value::Array(beats)) => beats.iter().map(|beat| number(beat).ok_or_else(wrong)).collect::<Result<Vec<_>, _>>()?,
                    Some(beat) => vec![number(beat).ok_or_else(wrong)?],
                    None => vec![0.0],
                };
                let times = one.get("times").map_or(Some(1), Value::as_i64).filter(|times| (1..=2000).contains(times)).ok_or_else(|| format!("{name}: times is 1 to 2000"))?;
                let every = one.get("every").map(|every| number(every).filter(|every| *every > 0.0).ok_or_else(|| format!("{name}: every is beats above 0"))).transpose()?;
                (one.get("pattern").and_then(Value::as_str), beats, times, every, one.get("transpose").map_or(Some(0), Value::as_i64).ok_or_else(wrong)?)
            }
            _ => return Err(wrong()),
        };
        let pattern = pattern.ok_or_else(wrong)?;
        let found = patterns.and_then(|patterns| patterns.get(pattern)).ok_or_else(|| format!("{name}: no pattern is called {pattern:?}: patterns go beside tracks, each a name and its notes"))?;
        let (length, written) = match found {
            Value::Array(written) => (None, written.as_slice()),
            Value::Object(_) => (found.get("length").and_then(number).filter(|length| *length > 0.0), found.get("notes").and_then(Value::as_array).ok_or_else(|| format!("pattern {pattern}: notes is missing"))?),
            _ => return Err(format!("pattern {pattern}: a pattern is a list of notes from beat 0, or an object with length and notes")),
        };
        let every = match every.or(length) {
            Some(every) => every,
            None if times == 1 => 0.0,
            None => return Err(format!("{name}: pattern {pattern} is placed {times} times, which needs every (beats from one time to the next), or a length in the pattern")),
        };
        if notes.len() + written.len() * times as usize * beats.len() > MAX_NOTES {
            return Err(format!("a song has at most {MAX_NOTES} notes"));
        }
        for beat in &beats {
            for time in 0..times {
                let offset = beat + every * time as f64;
                // The note moved: its start, and its pitch with the note a slide comes from.
                let moved = |start: &Value| number(start).map(|start| value_of(start + offset)).ok_or_else(|| format!("pattern {pattern}: a note's start is a beat from 0"));
                let raised = |note: &Value| note.as_i64().map(|note| Value::from(note + transpose)).ok_or_else(|| format!("pattern {pattern}: a note is a whole MIDI number"));
                for note in written {
                    notes.push(match note {
                        Value::Array(parts) if parts.len() >= 3 => {
                            let mut parts = parts.clone();
                            parts[0] = moved(&parts[0])?;
                            parts[2] = raised(&parts[2])?;
                            Value::Array(parts)
                        }
                        Value::Object(members) => Value::Object(
                            members
                                .iter()
                                .map(|(key, value)| {
                                    Ok((
                                        key.clone(),
                                        match key.as_str() {
                                            "start" => moved(value)?,
                                            "note" | "from" => raised(value)?,
                                            _ => value.clone(),
                                        },
                                    ))
                                })
                                .collect::<Result<_, String>>()?,
                        ),
                        _ => return Err(format!("pattern {pattern}: a note is [start beat, length in beats, MIDI note] or an object")),
                    });
                }
            }
        }
    }
    // In the order of their starts, those of one start in the order written: a slide
    // comes from the note before it.
    let start = |note: &Value| match note {
        Value::Array(parts) => parts.first().and_then(number),
        _ => note.get("start").and_then(number),
    };
    notes.sort_by(|a, b| start(a).unwrap_or(0.0).total_cmp(&start(b).unwrap_or(0.0)));
    Ok(notes)
}

/// The parameter a model named, by ID or by title (case and spaces aside).
pub fn setting(key: &str) -> Option<usize> {
    if let Ok(id) = key.trim().parse::<u32>() {
        return params::index_of(id);
    }
    let plain = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    (0..params::COUNT).find(|&index| params::def(index).is_some_and(|def| plain(def.title) == plain(key)))
}

/// A factory patch, or the defaults for no name, with settings on top, as plain values.
pub fn plugin_patch(patch: Option<&str>, settings: &[(String, Value)]) -> Result<[i32; params::COUNT], String> {
    let mut plain: [i32; params::COUNT] = std::array::from_fn(|index| params::def(index).map_or(0, |def| def.default));
    if let Some(name) = patch {
        let factory = sid_params::patches::FACTORY.iter().find(|patch| patch.name.eq_ignore_ascii_case(name.trim())).ok_or_else(|| format!("no factory patch is called {name:?}: list_patches gives the names"))?;
        for (index, value) in factory.plain() {
            plain[index] = value;
        }
    }
    for (key, value) in settings {
        let index = setting(key).ok_or_else(|| format!("no setting is called {key:?}: read_guide with part 'settings' lists them"))?;
        let def = params::def(index).ok_or("no such setting")?;
        let asked = value.as_i64().ok_or_else(|| format!("{key}: the value must be a whole number"))?;
        if asked < def.min as i64 || asked > def.max as i64 {
            return Err(format!("{}: {asked} is outside {} to {}", def.title, def.min, def.max));
        }
        plain[index] = asked as i32;
    }
    Ok(plain)
}

impl Song {
    pub fn read(value: &Value) -> Result<Song, String> {
        if value.as_object().is_none() {
            return Err("song must be an object: read_guide with part 'songs' describes it".to_string());
        }
        let said = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let rate = |tempo: &Value| number(tempo).filter(|t| (20.0..=400.0).contains(t)).ok_or("a tempo is 20 to 400 beats a minute");
        let tempo = match value.get("tempo") {
            None => vec![(0.0, 120.0)],
            Some(Value::Array(changes)) => {
                let mut tempo: Vec<(f64, f64)> = Vec::new();
                for change in changes {
                    let pair = change.as_array().filter(|pair| pair.len() == 2).ok_or("a tempo change is [beat, beats a minute]")?;
                    let beat = number(&pair[0]).filter(|beat| *beat >= 0.0).ok_or("a tempo change is at a beat from 0")?;
                    if tempo.last().map_or(beat != 0.0, |last| beat <= last.0) {
                        return Err("the tempo changes start at beat 0 and rise in beat".to_string());
                    }
                    tempo.push((beat, rate(&pair[1])?));
                }
                if tempo.is_empty() {
                    return Err("tempo is a number, or a list of [beat, beats a minute] that starts at beat 0".to_string());
                }
                tempo
            }
            Some(tempo) => vec![(0.0, rate(tempo)?)],
        };
        // Seconds from the start to a beat, through every change of tempo before it.
        let seconds = |beat: f64| -> f64 {
            let mut at = 0.0;
            for (index, (from, rate)) in tempo.iter().enumerate() {
                let until = tempo.get(index + 1).map_or(beat, |next| next.0.min(beat));
                if until > *from {
                    at += (until - from) * 60.0 / rate;
                }
            }
            at
        };
        let tail = match value.get("tail") {
            None => 2.0,
            Some(tail) => number(tail).filter(|t| (0.0..=20.0).contains(t)).ok_or("tail must be 0 to 20 seconds")?,
        };

        let mut chips = Vec::new();
        for (name, chip) in members(value.get("chips"), "chips")? {
            let model = match chip.get("model").and_then(Value::as_str) {
                None | Some("8580") => ChipModel::Mos8580,
                Some("6581") => ChipModel::Mos6581,
                Some(other) => return Err(format!("chip {name}: model {other:?} is not 6581 or 8580")),
            };
            let filter = match chip.get("filter") {
                None => None,
                Some(filter) => {
                    let mut modes = 0;
                    for mode in filter.get("modes").and_then(Value::as_array).unwrap_or(&[]) {
                        modes |= match mode.as_str() {
                            Some("low") => 0x10,
                            Some("band") => 0x20,
                            Some("high") => 0x40,
                            _ => return Err(format!("chip {name}: a filter mode is low, band or high")),
                        };
                    }
                    Some((whole(filter.get("cutoff"), "a chip's filter cutoff", 0, 2047, 1024)? as u16, whole(filter.get("resonance"), "a chip's filter resonance", 0, 15, 0)? as u8, modes))
                }
            };
            let mut moves: Vec<(f64, u16)> = Vec::new();
            for point in chip.get("filter").and_then(|filter| filter.get("moves")).and_then(Value::as_array).unwrap_or(&[]) {
                let pair = point.as_array().filter(|pair| pair.len() == 2).ok_or_else(|| format!("chip {name}: a filter move is [beat, cutoff]"))?;
                let beat = number(&pair[0]).filter(|beat| *beat >= 0.0).ok_or_else(|| format!("chip {name}: a filter move is at a beat from 0"))?;
                let at = seconds(beat);
                if moves.last().is_some_and(|last| at <= last.0) {
                    return Err(format!("chip {name}: the filter's moves rise in beat"));
                }
                moves.push((at, whole(Some(&pair[1]), "a filter move's cutoff", 0, 2047, 0)? as u16));
            }
            chips.push(Chip { name: name.clone(), model, volume: whole(chip.get("volume"), "a chip's volume", 0, 15, 15)? as u8, level: whole(chip.get("level"), "a chip's level", 0, 200, 100)? as f32 / 100.0, pan: whole(chip.get("pan"), "a chip's pan", -100, 100, 0)? as f32 / 100.0, filter, moves });
        }

        let mut sounds = BTreeMap::new();
        for (name, sound) in members(value.get("sounds"), "sounds")? {
            let read = if let Some(patch) = sound.get("sidpatch") {
                // A patch in a bank has an id and a name; in a song the sound's key is both.
                let mut whole = patch.as_object().ok_or_else(|| format!("sound {name}: sidpatch must be an object"))?.to_vec();
                for key in ["id", "name"] {
                    if !whole.iter().any(|(member, _)| member == key) {
                        whole.push((key.to_string(), Value::String(name.clone())));
                    }
                }
                let patch = Patch::from_json(&Value::Object(whole)).map_err(|why| format!("sound {name}: {why}"))?;
                if patch.clock.is_some_and(|clock| clock != Clock::Pal) || patch.rate.is_some_and(|rate| rate as u64 != FRAME) {
                    return Err(format!("sound {name}: only the PAL clock and one call a frame are played here; leave clock and rate out"));
                }
                Sound::Voice(Box::new(patch))
            } else if sound.get("instrument").is_some() || sound.get("settings").is_some() {
                let patch = match sound.get("instrument") {
                    None => None,
                    Some(patch) => Some(patch.as_str().ok_or_else(|| format!("sound {name}: instrument is a factory patch's name"))?),
                };
                Sound::Plugin(Box::new(plugin_patch(patch, members(sound.get("settings"), "settings")?).map_err(|why| format!("sound {name}: {why}"))?))
            } else {
                return Err(format!("sound {name}: give sidpatch (one voice's sound) or instrument (a plugin patch)"));
            };
            sounds.insert(name.clone(), read);
        }

        let mut tracks = Vec::new();
        let mut count = 0;
        for (at, track) in value.get("tracks").and_then(Value::as_array).ok_or("tracks is missing: a list of tracks")?.iter().enumerate() {
            let name = track.get("name").and_then(Value::as_str).map_or_else(|| format!("track {}", at + 1), str::to_string);
            let sound = track.get("sound").and_then(Value::as_str).ok_or_else(|| format!("{name}: sound is missing"))?.to_string();
            let kind = sounds.get(&sound).ok_or_else(|| format!("{name}: no sound is called {sound:?}"))?;
            let chip = match track.get("chip").and_then(Value::as_str) {
                None => None,
                Some(chip) => Some(chips.iter().position(|known| known.name == chip).ok_or_else(|| format!("{name}: no chip is called {chip:?}"))?),
            };
            match (kind, chip) {
                (Sound::Voice(_), None) => return Err(format!("{name}: its sound is one voice's (sidpatch), so the track must name the chip it plays on")),
                (Sound::Plugin(_), Some(_)) => return Err(format!("{name}: its sound is a plugin instrument, which brings a chip of its own; leave chip out, or give the track a sidpatch sound")),
                _ => {}
            }
            let voice = match track.get("voice") {
                None => None,
                Some(_) if chip.is_none() => return Err(format!("{name}: voice is for a track on a named chip")),
                Some(voice) => Some(whole(Some(voice), "voice", 1, 3, 1)? as usize - 1),
            };
            let mut notes: Vec<Note> = Vec::new();
            let written = placed(track, value.get("patterns"), &name)?;
            for note in &written {
                // A list, or an object where the note has more to say (a slide).
                let wrong = || format!("{name}: a note is [start beat, length in beats, MIDI note], with the chord's number as an optional fourth, or an object with start, length, note and optionally chord, slide and from");
                let (start, length, midi, chord) = match note {
                    Value::Array(parts) if (3..=4).contains(&parts.len()) => (Some(&parts[0]), Some(&parts[1]), Some(&parts[2]), parts.get(3)),
                    Value::Object(_) => (note.get("start"), note.get("length"), note.get("note"), note.get("chord")),
                    _ => return Err(wrong()),
                };
                let beat = start.and_then(number).filter(|s| *s >= 0.0).ok_or_else(|| format!("{name}: a note's start is a beat from 0"))?;
                let length = length.and_then(number).filter(|l| *l > 0.0).ok_or_else(|| format!("{name}: a note's length is above 0 beats"))?;
                let midi = midi.and_then(Value::as_i64).filter(|n| (0..128).contains(n)).ok_or_else(|| format!("{name}: a note is a whole MIDI number from 0 to 127"))? as u8;
                let chord = whole(chord, "a note's chord", 0, 63, 0)? as usize;
                let slide = match note.get("slide") {
                    None => None,
                    Some(_) if chip.is_none() => return Err(format!("{name}: a slide is for a track on a chip; a plugin instrument has Bend and the pitch sweep in its settings")),
                    Some(slide) => {
                        let beats = number(slide).filter(|beats| *beats > 0.0).ok_or_else(|| format!("{name}: slide is the beats the slide takes, above 0"))?;
                        let from = match note.get("from") {
                            Some(from) => from.as_i64().filter(|n| (0..128).contains(n)).ok_or_else(|| format!("{name}: from is the MIDI note a slide starts on"))? as u8,
                            None => notes.last().map(|before| before.midi).ok_or_else(|| format!("{name}: the first note of a track slides from the note that from names"))?,
                        };
                        Some((from, seconds(beat + beats.min(length)) - seconds(beat)))
                    }
                };
                notes.push(Note { beat, start: seconds(beat), length: seconds(beat + length) - seconds(beat), midi, chord, slide });
            }
            count += notes.len();
            tracks.push(Track { name, sound, chip, voice, level: whole(track.get("level"), "a track's level", 0, 200, 100)? as f32 / 100.0, pan: whole(track.get("pan"), "a track's pan", -100, 100, 0)? as f32 / 100.0, notes });
        }
        if count == 0 || count > MAX_NOTES {
            return Err(format!("a song has 1 to {MAX_NOTES} notes"));
        }
        let end = tracks.iter().flat_map(|track: &Track| &track.notes).fold(0.0f64, |end, note| end.max(note.start + note.length));
        let beats: Vec<f64> = (0..8000).map(|beat| seconds(beat as f64)).take_while(|second| *second <= end).collect();
        let tempo = tempo.iter().map(|(beat, rate)| (seconds(*beat), *rate)).collect();
        let song = Song { title: said("title"), author: said("author"), released: said("released"), tail, beats, tempo, given: None, chips, sounds, tracks };
        if song.seconds() > MAX_SECONDS {
            return Err(format!("the song is {:.0} seconds; at most {MAX_SECONDS:.0} are played here", song.seconds()));
        }
        Ok(song)
    }

    /// A song from a .sidsong file, to be played as the file has it: its notes on the
    /// chips as they are, and its tracks for this synth by their settings.
    pub fn from_sidsong(song: SidSong) -> Result<Song, String> {
        if song.clock != Clock::Pal || song.rate.is_some() {
            return Err("only a song called once a PAL frame is played here yet".to_string());
        }
        let second = |calls: u32| calls as f64 * FRAME as f64 / CLOCK as f64;
        if second(song.calls) > MAX_SECONDS {
            return Err(format!("the song is {:.0} seconds; at most {MAX_SECONDS:.0} are played here", second(song.calls)));
        }
        let chips = (0..song.chips as usize)
            .map(|at| {
                let place = song.mix.get(at).copied().unwrap_or(sidsong::Place { level: 100, pan: 0 });
                Chip { name: (at + 1).to_string(), model: if song.models.get(at) == Some(&Model::Mos6581) { ChipModel::Mos6581 } else { ChipModel::Mos8580 }, volume: 15, level: place.level as f32 / 100.0, pan: place.pan as f32 / 100.0, filter: None, moves: Vec::new() }
            })
            .collect();
        let (mut sounds, mut tracks) = (BTreeMap::new(), Vec::new());
        for track in &song.tracks {
            if track.instrument != INSTRUMENT {
                return Err(format!("track {} is for the instrument {:?}, which these tools do not have: they play {INSTRUMENT:?} and the chips", track.id, track.instrument));
            }
            sounds.insert(track.id.clone(), Sound::Plugin(Box::new(sid_params::songfile::settings(&track.sound))));
            let notes = song.track_notes(&track.id).iter().map(|note| Note { beat: 0.0, start: second(note.at), length: second(note.length), midi: note.note, chord: 0, slide: None }).collect();
            tracks.push(Track { name: track.name.clone().unwrap_or_else(|| track.id.clone()), sound: track.id.clone(), chip: None, voice: None, level: track.place.level as f32 / 100.0, pan: track.place.pan as f32 / 100.0, notes });
        }
        // The beats: from the tempo the file has, else from its calls a beat.
        let cycles = |cycles: u32| cycles as f64 / CLOCK as f64;
        let changes: Vec<(f64, f64)> = match (song.tempo.is_empty(), song.beat) {
            (false, _) => song.tempo.iter().map(|one| (second(one.at), cycles(one.cycles))).collect(),
            (true, Some(beat)) => vec![(0.0, second(beat))],
            (true, None) => Vec::new(),
        };
        let mut beats = Vec::new();
        for (at, (from, length)) in changes.iter().enumerate() {
            let until = changes.get(at + 1).map_or(second(song.calls), |next| next.0);
            let mut now = *from;
            while now < until - 1e-9 && beats.len() < 8000 && *length > 0.0 {
                beats.push(now);
                now += length;
            }
        }
        let tempo = changes.iter().map(|(from, length)| (*from, 60.0 / length)).collect();
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        Ok(Song { title: text(&song.title), author: text(&song.author), released: text(&song.released), tail: 0.0, beats, tempo, given: Some(song), chips, sounds, tracks })
    }

    /// The given song's part on some of its chips, those numbered from 0 in that order.
    fn part(given: &SidSong, chips: &[usize]) -> SidSong {
        let mut song = given.clone().without_tracks();
        song.mix.clear();
        let place = |chip: u8| chips.iter().position(|&one| one == chip as usize).map(|at| at as u8);
        song.notes.retain_mut(|note| place(note.chip).map(|at| note.chip = at).is_some());
        song.plays.retain_mut(|play| place(play.chip).map(|at| play.chip = at).is_some());
        song.filter.retain_mut(|one| place(one.chip).map(|at| one.chip = at).is_some());
        song.volume.retain_mut(|one| place(one.chip).map(|at| one.chip = at).is_some());
        song.models = if given.models.is_empty() { Vec::new() } else { chips.iter().filter_map(|&chip| given.models.get(chip).copied()).collect() };
        song.chips = chips.len().max(1) as u8;
        song
    }

    /// The whole song as a .sidsong: the chips' notes, and with them what a chips-only
    /// song has no place for: the tracks the synth plays, each with its settings by
    /// their IDs, the chips' levels and places, and the tempo.
    pub fn whole(&self) -> Result<SidSong, String> {
        if let Some(given) = &self.given {
            return Ok(given.clone());
        }
        let used = self.used();
        let mut song = self.sidsong(&used)?;
        let call = |seconds: f64| (seconds * CLOCK as f64 / FRAME as f64).round() as u32;
        let place = |level: f32, pan: f32| sidsong::Place { level: (level * 100.0).round().clamp(0.0, sidsong::LEVEL_MAX as f32) as u8, pan: (pan * 100.0).round().clamp(-100.0, 100.0) as i8 };
        let mut ids: Vec<String> = Vec::new();
        for track in self.tracks.iter().filter(|track| track.chip.is_none()) {
            let Some(Sound::Plugin(plain)) = self.sounds.get(&track.sound) else { continue };
            // By ID, which a published build never changes, and every one of them, so
            // that a later build's other defaults change nothing.
            let settings: Vec<String> = (0..params::COUNT).filter_map(|index| params::def(index).map(|def| format!("\"{}\": {}", def.id, plain[index]))).collect();
            let sound = sid_player::json::parse(&format!("{{\"settings\": {{{}}}}}", settings.join(", "))).map_err(|error| error.to_string())?;
            // An id is 1 to 64 characters, and no two tracks have the same.
            let mut id: String = track.name.chars().take(56).collect();
            if id.is_empty() {
                id = "track".to_string();
            }
            while ids.contains(&id) {
                id.push('\'');
            }
            ids.push(id.clone());
            let mut notes: Vec<sidsong::TrackNote> = track.notes.iter().map(|note| sidsong::TrackNote { at: call(note.start), length: (call(note.start + note.length).saturating_sub(call(note.start))).max(1), note: note.midi }).collect();
            notes.sort_by_key(|note| note.at);
            song.tracks.push(sidsong::Track { id, name: Some(track.name.clone()), instrument: INSTRUMENT.to_string(), sound, place: place(track.level, track.pan), notes });
        }
        if !used.is_empty() {
            song.mix = used.iter().map(|&chip| place(self.chips[chip].level, self.chips[chip].pan)).collect();
        }
        // One tempo a call: of two changes that fall on the same call the later holds.
        for (from, rate) in &self.tempo {
            let one = sidsong::Tempo { at: call(*from), cycles: (60.0 / rate * CLOCK as f64).round() as u32 };
            match song.tempo.last_mut().filter(|last| last.at == one.at) {
                Some(last) => *last = one,
                None => song.tempo.push(one),
            }
        }
        Ok(song)
    }

    /// The length with the tail.
    pub fn seconds(&self) -> f64 {
        if let Some(given) = &self.given {
            return given.calls as f64 * FRAME as f64 / CLOCK as f64;
        }
        self.tracks.iter().flat_map(|track| &track.notes).map(|note| note.start + note.length).fold(0.0, f64::max) + self.tail
    }

    /// The chips given, as a song in the .sidsong format: the first of them its chip 0.
    /// This is where a model's song (parts, beats, free voices, lines, slides) is
    /// counted out into calls, voices and moves.
    pub fn sidsong(&self, chips: &[usize]) -> Result<SidSong, String> {
        if let Some(given) = &self.given {
            return Ok(Self::part(given, chips));
        }
        let call = |seconds: f64| (seconds * CLOCK as f64 / FRAME as f64).round() as u32;
        let calls = call(self.seconds()).max(1);
        let mut bank = Bank::default();
        let mut notes: Vec<sidsong::Note> = Vec::new();
        let (mut filter, mut volume) = (Vec::new(), Vec::new());
        // A slide's patch: the sound with a pitch table that comes from the interval.
        let mut slides: BTreeMap<(String, i32, u32), String> = BTreeMap::new();
        let slot = |bank: &mut Bank, id: &str, patch: Patch| {
            if !bank.patches.iter().any(|slot| slot.id.as_deref() == Some(id)) {
                bank.patches.push(Slot { id: Some(id.to_string()), name: id.chars().take(64).collect(), patch: Ok(patch) });
            }
        };
        for (place, &chip) in chips.iter().enumerate() {
            struct Placed<'a> {
                on: u32,
                off: u32,
                note: &'a Note,
                track: &'a Track,
            }
            let setup = &self.chips[chip];
            let mut voices: [Vec<Placed>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            let span = |note: &Note| -> (u32, u32) {
                let on = call(note.start);
                (on, call(note.start + note.length).max(on + 1))
            };
            // The tracks that name their voice first: the others take what is free.
            for track in self.tracks.iter().filter(|track| track.chip == Some(chip) && track.voice.is_some()) {
                for note in &track.notes {
                    let (on, off) = span(note);
                    voices[track.voice.unwrap_or(0)].push(Placed { on, off, note, track });
                }
            }
            let mut free: Vec<(&Track, &Note)> = self.tracks.iter().filter(|track| track.chip == Some(chip) && track.voice.is_none()).flat_map(|track| track.notes.iter().map(move |note| (track, note))).collect();
            free.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
            for (track, note) in free {
                let (on, off) = span(note);
                let voice = voices.iter().position(|placed| placed.iter().all(|other| other.off <= on || other.on >= off));
                let Some(voice) = voice else {
                    return Err(format!("{}: at beat {:.2} all three voices of chip {} are taken, and a fourth note cannot sound. Shorten or remove a note there, or give tracks a voice of their own (\"voice\": 1 to 3) so that one cuts another on purpose", track.name, note.beat, setup.name));
                };
                voices[voice].push(Placed { on, off, note, track });
            }
            for (voice, placed) in voices.iter_mut().enumerate() {
                placed.sort_by_key(|note| note.on);
                // A note cut by the next on its voice ends in the call the next starts
                // in: the gate falls and rises there, and the envelope starts again.
                for at in 1..placed.len() {
                    let next = placed[at].on;
                    if placed[at - 1].off > next {
                        placed[at - 1].off = next.max(placed[at - 1].on + 1);
                    }
                }
                for (at, one) in placed.iter().enumerate() {
                    let Some(Sound::Voice(patch)) = self.sounds.get(&one.track.sound) else { continue };
                    slot(&mut bank, &one.track.sound, (**patch).clone());
                    let mut played = sidsong::Note { at: one.on, length: one.off - one.on, chip: place as u8, voice: voice as u8, note: Some(one.note.midi), cents: 0, patch: Some(one.track.sound.clone()), tie: Tie::None, chord: one.note.chord as u8, slide: 0, label: Some(one.track.name.clone()) };
                    if let Some((from, time)) = one.note.slide {
                        let held = at.checked_sub(1).map(|before| &placed[before]).filter(|before| before.off >= one.on);
                        if let Some(_before) = held.filter(|before| before.note.midi == from) {
                            // The note before lasts up to this one and is where the
                            // slide comes from: the note says it, and the sound goes on.
                            played.tie = Tie::Program;
                            played.slide = call(time).max(1);
                        } else {
                            // A slide from another note than the one held, or after a
                            // gap: the format's slide sets out from the held pitch, so
                            // this one is a patch with the way in its pitch table.
                            // The slide's steps in cents, one a call, down to the note; then
                            // the sound's own pitch table, where it has one.
                            let (interval, length) = ((from as i32 - one.note.midi as i32) * 100, call(time).max(1));
                            let id = slides.entry((one.track.sound.clone(), interval, length)).or_insert_with(|| format!("{} slide {interval} {length}", one.track.sound)).clone();
                            let mut steps: Vec<PitchStep> = (0..length).map(|step| PitchStep::Cents((interval as f64 * (1.0 - step as f64 / length as f64)).round().clamp(-32000.0, 32000.0) as i16)).collect();
                            let end = match patch.pitch.as_ref().and_then(|pitch| pitch.table(one.note.chord)) {
                                Some((own, end)) => {
                                    steps.extend_from_slice(own);
                                    match *end {
                                        PitchEnd::Loop(from) => PitchEnd::Loop(from + length as u16),
                                        other => other,
                                    }
                                }
                                None => {
                                    steps.push(PitchStep::Cents(0));
                                    PitchEnd::Hold
                                }
                            };
                            if steps.len() > 1024 {
                                return Err(format!("{}: the slide at beat {:.2} is too long for a pitch table with the sound's own after it (1024 calls)", one.track.name, one.note.beat));
                            }
                            let mut sliding = (**patch).clone();
                            sliding.pitch = Some(Pitch::Table { steps, end });
                            slot(&mut bank, &id, sliding);
                            played.patch = Some(id);
                            played.chord = 0;
                            // Tied on where the note before is still held at this call, so
                            // that the sound goes on and only the pitch moves.
                            if at > 0 && placed[at - 1].off >= one.on {
                                played.tie = Tie::Program;
                            }
                        }
                    }
                    notes.push(played);
                }
            }
            volume.push(sidsong::VolumeMove { at: 0, chip: place as u8, volume: setup.volume });
            if let Some((cutoff, resonance, modes)) = setup.filter {
                // The points as moves, each a line to the next where the cutoff differs.
                let points: Vec<(u32, u16)> = setup.moves.iter().map(|point| (call(point.0), point.1)).collect();
                if points.first().is_none_or(|first| first.0 > 0) {
                    filter.push(sidsong::FilterMove { at: 0, chip: place as u8, cutoff, line: None, resonance, modes });
                }
                for (at, point) in points.iter().enumerate() {
                    if point.0 >= calls {
                        break;
                    }
                    let line = points.get(at + 1).filter(|next| next.1 != point.1 && next.0 > point.0).map(|next| (next.1, next.0 - point.0));
                    filter.push(sidsong::FilterMove { at: point.0, chip: place as u8, cutoff: point.1, line, resonance, modes });
                }
            }
        }
        notes.sort_by_key(|note| note.at);
        filter.sort_by_key(|one: &sidsong::FilterMove| one.at);
        let text = |text: &String| Some(text.clone()).filter(|text| !text.is_empty());
        Ok(SidSong {
            clock: Clock::Pal,
            rate: None,
            chips: chips.len().max(1) as u8,
            calls,
            loop_at: None,
            models: chips.iter().map(|&chip| if self.chips[chip].model == ChipModel::Mos6581 { Model::Mos6581 } else { Model::Mos8580 }).collect(),
            beat: None,
            notice: None,
            title: text(&self.title),
            author: text(&self.author),
            released: text(&self.released),
            tool: Some(format!("UndeadSID {}", env!("CARGO_PKG_VERSION"))),
            bank,
            notes,
            filter,
            volume,
            // No pattern: the layer's are written out above, and passing them through
            // is still to do (see the plan). The tracks, the mix and the tempo are
            // [Song::whole]'s.
            ..SidSong::default()
        })
    }

    /// The song's notes from one second to another as a picture, a PNG: a lane for each
    /// chip's voice and each plugin track, time across and pitch up, a colour a track,
    /// a line at every fourth beat with its bar's number.
    pub fn roll(&self, from: f64, to: f64) -> Result<Vec<u8>, String> {
        use crate::probe::{png, BACK, FAINT, GRID, INK, PANEL};
        use sid_draw::{Canvas, Scale};
        const COLORS: [u32; 8] = [0xFFFF_9A4D, 0xFF4F_D08A, 0xFF5A_A8F0, 0xFFE8_6A9A, 0xFFE5_D062, 0xFFB0_8CF0, 0xFF5F_D4D4, 0xFFD0_9070];
        const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let (left, plot) = (132i32, 900i32);
        // A colour for each track, or in a song that was read from a file for each label.
        let mut named: Vec<String> = self.tracks.iter().map(|track| track.name.clone()).collect();
        for note in self.given.iter().flat_map(|given| given.all_notes().into_owned()) {
            if let Some(label) = note.label.filter(|label| !named.contains(label)) {
                named.push(label);
            }
        }
        let color = |track: &str| COLORS[named.iter().position(|one| one == track).unwrap_or(0) % COLORS.len()];
        // A lane: its name, and its notes as start, length, MIDI note and track.
        let mut lanes: Vec<(String, Vec<(f64, f64, i32, String)>)> = Vec::new();
        for (at, chip) in self.chips.iter().enumerate().filter(|(at, _)| self.used().contains(at)) {
            let song = self.sidsong(&[at])?;
            let second = |calls: u32| calls as f64 * FRAME as f64 / CLOCK as f64;
            for voice in 0..3u8 {
                let notes: Vec<(f64, f64, i32, String)> = song.all_notes().iter().filter(|note| note.voice == voice).filter_map(|note| Some((second(note.at), second(note.length), note.note? as i32, note.label.clone().unwrap_or_default()))).collect();
                if !notes.is_empty() {
                    lanes.push((format!("{} VOICE {}", chip.name.to_uppercase(), voice + 1), notes));
                }
            }
        }
        for track in self.tracks.iter().filter(|track| track.chip.is_none()) {
            lanes.push((format!("{} (SYNTH)", track.name.to_uppercase()), track.notes.iter().map(|note| (note.start, note.length, note.midi as i32, track.name.clone())).collect()));
        }
        // Each lane as high as its notes need, and as its names need.
        let shape: Vec<(i32, i32, i32, Vec<String>)> = lanes
            .iter()
            .map(|(_, notes)| {
                let (low, high) = notes.iter().fold((127, 0), |(low, high), note| (low.min(note.2), high.max(note.2)));
                let (low, high) = (low - 1, high + 1);
                let row = if high - low < 20 { 5 } else if high - low < 40 { 4 } else { 3 };
                let mut names: Vec<String> = Vec::new();
                for note in notes {
                    if !names.contains(&note.3) {
                        names.push(note.3.clone());
                    }
                }
                (low, high, row, names)
            })
            .collect();
        let heights: Vec<i32> = shape.iter().map(|(low, high, row, names)| ((high - low + 1) * row).max(16 + 11 * names.len() as i32)).collect();
        let (width, height) = ((left + plot + 14) as usize, (44 + heights.iter().map(|height| height + 8).sum::<i32>() + 24) as usize);
        let mut pixels = vec![BACK; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, height, Scale::ONE);
        let title = if self.title.is_empty() { "SONG".to_string() } else { self.title.to_uppercase() };
        canvas.text(8, 9, &format!("{title}  {from:.1} TO {to:.1} S"), INK);
        let x_of = |second: f64| left + ((second - from) / (to - from) * plot as f64) as i32;
        // Bars: every fourth beat, numbered from 1 where there is room.
        let bars: Vec<(usize, i32)> = self.beats.iter().enumerate().filter(|(beat, second)| beat % 4 == 0 && (from..to).contains(*second)).map(|(beat, second)| (beat / 4 + 1, x_of(*second))).collect();
        let every = (1..).find(|every| bars.len() / every * 34 <= plot as usize).unwrap_or(1);
        for (bar, x) in bars.iter().filter(|(bar, _)| (bar - 1) % every == 0) {
            canvas.text(*x + 2, 28, &bar.to_string(), FAINT);
        }
        let mut top = 42;
        for (((name, notes), (low, high, row, names)), lane) in lanes.iter().zip(&shape).zip(&heights) {
            canvas.fill_rect(left, top, plot, *lane, PANEL);
            canvas.text(8, top + 3, name, INK);
            for (at, track) in names.iter().enumerate() {
                canvas.text(8, top + 15 + 11 * at as i32, &track.to_uppercase(), color(track));
            }
            let y_of = |note: i32| top + lane - (note - low + 1) * row;
            // Each C as a line, the lowest and highest named.
            for note in (*low..=*high).filter(|note| note % 12 == 0) {
                canvas.hline(left, y_of(note) + row, plot, GRID);
            }
            for (note, y) in [(high - 1, top + 2), (low + 1, top + lane - 9)] {
                let label = format!("{}{}", NAMES[(note % 12) as usize], note / 12 - 1);
                canvas.text(left - 4 - sid_draw::text_width(&label), y, &label, FAINT);
            }
            for (_, x) in &bars {
                canvas.vline(*x, top, *lane, GRID);
            }
            for (start, length, note, track) in notes.iter().filter(|note| note.0 < to && note.0 + note.1 > from) {
                let (a, b) = (x_of(start.max(from)), x_of((start + length).min(to)));
                canvas.fill_rect(a, y_of(*note), (b - a - 1).max(1), row - 1, color(track));
            }
            top += lane + 8;
        }
        for tick in 0..=6 {
            let x = left + plot * tick / 6;
            let label = format!("{:.1} S", from + (to - from) * tick as f64 / 6.0);
            let wide = sid_draw::text_width(&label);
            canvas.vline(x.min(left + plot - 1), top - 6, 5, FAINT);
            canvas.text(x - if tick == 6 { wide } else if tick == 0 { 0 } else { wide / 2 }, top + 3, &label, INK);
        }
        Ok(png(&pixels, width, height))
    }

    /// The song with only the tracks named, for hearing them alone.
    pub fn only(&mut self, names: &[&str]) -> Result<(), String> {
        // A given song: its notes on the chips by their labels, its tracks by their names.
        if let Some(given) = &mut self.given {
            let mut known: Vec<String> = given.all_notes().iter().filter_map(|note| note.label.clone()).chain(self.tracks.iter().map(|track| track.name.clone())).collect();
            known.sort();
            known.dedup();
            if let Some(wrong) = names.iter().find(|name| !known.iter().any(|one| one == **name)) {
                return Err(format!("nothing in the song is called {wrong:?}; its parts: {}", known.join(", ")));
            }
            let mut out = given.written_out();
            out.notes.retain(|note| note.label.as_deref().is_some_and(|label| names.contains(&label)));
            *given = out;
            self.tracks.retain(|track| names.contains(&track.name.as_str()));
            return Ok(());
        }
        if let Some(wrong) = names.iter().find(|name| !self.tracks.iter().any(|track| track.name == **name)) {
            return Err(format!("no track is called {wrong:?}; the tracks: {}", self.tracks.iter().map(|track| track.name.as_str()).collect::<Vec<_>>().join(", ")));
        }
        let seconds = self.seconds();
        self.tracks.retain(|track| names.contains(&track.name.as_str()));
        // The length stays the whole song's, so that a time means the same moment.
        self.tail += seconds - self.seconds();
        Ok(())
    }

    /// A stretch of the song as register writes on one chip, for the chip's picture: the
    /// registers as the song has them at `at` seconds, written at once, and then every
    /// write of the next `seconds`, in cycles from the stretch's start. With them the
    /// chip's name and model.
    pub fn stretch(&self, chip: Option<&str>, at: f64, seconds: f64) -> Result<(Vec<(u64, u8, u8)>, String, ChipModel), String> {
        let used = self.used();
        let which = match chip {
            Some(name) => self.chips.iter().position(|known| known.name == name).filter(|at| used.contains(at)).ok_or_else(|| format!("no track plays on a chip called {name:?}; the chips with tracks: {}", used.iter().map(|at| self.chips[*at].name.as_str()).collect::<Vec<_>>().join(", ")))?,
            None => *used.first().ok_or("no track plays on a chip: only a chip's voices can be shown")?,
        };
        if !(0.0..self.seconds()).contains(&at) {
            return Err(format!("at is seconds into the song, 0 to {:.1}", self.seconds()));
        }
        let frames = sid_params::songfile::frames(&self.sidsong(&[which])?).remove(0);
        let first = ((at * CLOCK as f64) as u64 / FRAME) as usize;
        let count = ((seconds * CLOCK as f64) as u64 / FRAME) as usize;
        let mut held = [None; 25];
        for (register, value) in frames.iter().take(first).flatten() {
            held[*register as usize] = Some(*value);
        }
        let mut writes: Vec<(u64, u8, u8)> = held.iter().enumerate().filter_map(|(register, value)| value.map(|value| (register as u64, register as u8, value))).collect();
        for (frame, list) in frames.iter().enumerate().skip(first).take(count) {
            for (order, (register, value)) in list.iter().enumerate() {
                writes.push(((frame - first) as u64 * FRAME + FIRST_WRITE + order as u64 * WRITE_APART, *register, *value));
            }
        }
        Ok((writes, self.chips[which].name.clone(), self.chips[which].model))
    }

    /// Where a song's register writes go, the most first: each voice's pitch, pulse
    /// width, waveform and envelope, each chip's filter. What makes a .sid file large.
    pub fn busy(&self) -> Result<Vec<(String, usize)>, String> {
        let used = self.used();
        let song = self.sidsong(&used)?;
        let frames = sid_params::songfile::frames(&song);
        let mut parts: BTreeMap<(usize, u8, &str), usize> = BTreeMap::new();
        for (chip, frames) in frames.iter().enumerate() {
            for (register, _) in frames.iter().flatten() {
                let (voice, kind) = match register {
                    0..=20 => (register / 7, ["pitch", "pitch", "pulse width", "pulse width", "waveform and gate", "envelope", "envelope"][(register % 7) as usize]),
                    21 | 22 => (3, "filter cutoff"),
                    _ => (3, "filter setting and volume"),
                };
                *parts.entry((chip, voice, kind)).or_default() += 1;
            }
        }
        let mut parts: Vec<(String, usize)> = parts
            .into_iter()
            .map(|((chip, voice, kind), writes)| {
                let who = if voice == 3 { format!("chip {}", self.chips[used[chip]].name) } else { self.voice_name(&song, used[chip], chip, voice) };
                (format!("{who}, {kind}"), writes)
            })
            .collect();
        parts.sort_by(|a, b| b.1.cmp(&a.1));
        Ok(parts)
    }

    /// A voice by what plays on it: "chip main voice 2 (bass, kick, snare)".
    fn voice_name(&self, song: &SidSong, chip: usize, place: usize, voice: u8) -> String {
        let mut labels: Vec<&str> = Vec::new();
        let notes = song.all_notes();
        for note in notes.iter().filter(|note| note.chip as usize == place && note.voice == voice) {
            if let Some(label) = note.label.as_deref().filter(|label| !labels.contains(label)) {
                labels.push(label);
            }
        }
        match labels.is_empty() {
            true => format!("chip {} voice {}", self.chips[chip].name, voice + 1),
            false => format!("chip {} voice {} ({})", self.chips[chip].name, voice + 1, labels.join(", ")),
        }
    }

    /// Both channels of the whole song, and how loud each voice and each plugin track is
    /// on its own before its level and place: its name, its peak and its rms.
    /// What `kept` has of it is not played again, and what is played of a whole song is
    /// kept there. That is the whole song, `from` 0 and `to` beyond its end. For a stretch of it, the
    /// samples `from` to `to`, only what the stretch needs is played: both channels are
    /// as long as the song up to `to`, and silent before what was played for the stretch. For a part to listen to, where the whole song
    /// would be played for nothing: a track of grains is a chip for every grain. The
    /// chips play from the beginning, since what they hold comes from everything before;
    /// a track of the synth's plays from [LEAD] seconds before the stretch, or from the
    /// start of the earliest note that sounds then, so that its notes begin as in the
    /// song. Its grains fall as their own chance has it, not as in the whole song's
    /// render. Each voice on its own is not measured for a stretch.
    pub fn render_stretch(&self, from: usize, to: usize, kept: &mut Kept) -> Result<(Vec<f32>, Vec<f32>, Vec<(String, f32, f32)>), String> {
        let whole = (self.seconds() * RATE as f64) as usize + 1;
        let length = to.min(whole);
        let part = from > 0 || length < whole;
        let (mut left, mut right) = (vec![0.0f32; length], vec![0.0f32; length]);
        let mut alone = Vec::new();
        let level = |samples: &[f32]| (samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs())), (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt());
        for (at, chip) in self.chips.iter().enumerate() {
            if !self.used().contains(&at) {
                continue;
            }
            let song = self.sidsong(&[at])?;
            let voiced = song.all_notes();
            let frames = sid_params::songfile::frames(&song).remove(0);
            let known = kept.chips.iter().find(|known| known.model == chip.model && known.volume == chip.volume && known.out.len() >= length && known.frames == frames).cloned();
            let played = match known {
                Some(known) => known,
                None => {
                    let mut runner = SidRunner::new(chip.model, RATE);
                    runner.start_settled(chip.volume);
                    for (frame, writes) in frames.iter().enumerate() {
                        for (order, (register, value)) in writes.iter().enumerate() {
                            runner.enqueue(frame as u64 * FRAME + FIRST_WRITE + order as u64 * WRITE_APART, *register, *value);
                        }
                    }
                    let mut out = vec![0.0f32; length];
                    runner.process(&mut out);
                    // Each voice on its own, from the same writes on a bare chip: what the voice
                    // gives before the filter and the volume, read every eighth cycle.
                    let mut sid = sid_core::Sid::new(chip.model);
                    let (mut peaks, mut squares, mut read) = ([0.0f32; 3], [0.0f64; 3], 0u64);
                    for (frame, writes) in frames.iter().enumerate().filter(|_| !part) {
                        for (register, value) in writes {
                            sid.write(*register, *value);
                        }
                        if frame as u64 * FRAME >= length as u64 * CLOCK / RATE as u64 {
                            break;
                        }
                        for cycle in 0..FRAME {
                            sid.clock();
                            if cycle % 8 == 0 {
                                read += 1;
                                for voice in 0..3 {
                                    let value = sid.voice_output(voice);
                                    peaks[voice] = peaks[voice].max(value.abs());
                                    squares[voice] += (value as f64).powi(2);
                                }
                            }
                        }
                    }
                    let played = Arc::new(KeptChip { model: chip.model, volume: chip.volume, frames, out, peaks, rms: squares.map(|sum| (sum / read.max(1) as f64).sqrt() as f32) });
                    if !part {
                        kept.keep(|kept| kept.chips.push(played.clone()));
                    }
                    played
                }
            };
            for voice in (0..3usize).filter(|voice| !part && voiced.iter().any(|note| note.voice as usize == *voice)) {
                alone.push((self.voice_name(&song, at, 0, voice as u8), played.peaks[voice], played.rms[voice]));
            }
            let gains = (chip.level * (1.0 - chip.pan).min(1.0), chip.level * (1.0 + chip.pan).min(1.0));
            for (sample, (left, right)) in played.out.iter().zip(left.iter_mut().zip(right.iter_mut())) {
                *left += sample * gains.0;
                *right += sample * gains.1;
            }
        }
        for track in self.tracks.iter().filter(|track| track.chip.is_none()) {
            let Some(Sound::Plugin(plain)) = self.sounds.get(&track.sound) else { continue };
            let span = |note: &Note| ((note.start * RATE as f64) as usize, ((note.start + note.length) * RATE as f64) as usize);
            let notes: Vec<(usize, usize, u8)> = track.notes.iter().map(|note| (span(note).0, span(note).1, note.midi)).collect();
            let known = kept.tracks.iter().find(|known| known.plain == *plain && known.sides.0.len() >= length && known.notes == notes).cloned();
            let played = match known {
                Some(known) => known,
                None => {
                    let mut plugin = Plugin::new(RATE);
                    // The grains' note is captured here, where they are switched on: this is no audio thread.
                    plugin.capture_when_switched_on();
                    plugin.set_plain(plain);
                    // Where this track starts playing: before the stretch, and not inside a note.
                    let lead = from.saturating_sub((LEAD * RATE as f64) as usize);
                    let first = notes.iter().filter(|(start, end, _)| *start < lead && *end > lead).map(|(start, _, _)| *start).min().unwrap_or(lead);
                    let mut events: Vec<(usize, bool, u8)> = notes.iter().filter(|(start, _, _)| *start >= first).flat_map(|(start, end, midi)| [(*start, true, *midi), (*end, false, *midi)]).collect();
                    events.sort_by_key(|event| (event.0, event.1));
                    let (mut a, mut b) = (vec![0.0f32; length], vec![0.0f32; length]);
                    let (mut at, mut next) = (first.min(length), 0);
                    while at < length {
                        while next < events.len() && events[next].0 <= at {
                            plugin.note(events[next].2, events[next].1);
                            next += 1;
                        }
                        let until = events.get(next).map_or(length, |event| event.0.min(length)).max(at + 1).min(length);
                        plugin.render_stereo(&mut a[at..until], &mut b[at..until]);
                        at = until;
                    }
                    let played = Arc::new(KeptTrack { plain: plain.clone(), notes, sides: (a, b) });
                    if !part {
                        kept.keep(|kept| kept.tracks.push(played.clone()));
                    }
                    played
                }
            };
            let (a, b) = (&played.sides.0[..length], &played.sides.1[..length]);
            let ((peak_a, rms_a), (peak_b, rms_b)) = (level(a), level(b));
            alone.push((format!("track {} (plugin)", track.name), peak_a.max(peak_b), ((rms_a * rms_a + rms_b * rms_b) / 2.0).sqrt()));
            let gains = (track.level * (1.0 - track.pan).min(1.0), track.level * (1.0 + track.pan).min(1.0));
            for at in 0..length {
                left[at] += a[at] * gains.0;
                right[at] += b[at] * gains.1;
            }
        }
        Ok((left, right, alone))
    }

    /// What [Song::busy] found, in words, for a song that does not fit a file: the
    /// largest parts, and for each kind among them what makes it cost.
    pub fn busy_said(&self) -> Result<String, String> {
        let parts = self.busy()?;
        let most: Vec<&(String, usize)> = parts.iter().take(6).collect();
        let mut said = format!(" What writes the chip's registers most in this song (writes): {}.", most.iter().map(|(name, writes)| format!("{name} {writes}")).collect::<Vec<_>>().join("; "));
        for (kind, why) in [
            ("pitch", " Pitch: a pitch table that goes on (vibrato, a chord's arpeggio, a slide) writes it every call the note lasts; a vibrato that starts later, shorter notes or a held pitch cost less."),
            ("pulse width", " Pulse width: a swing or sweep writes it every call; a fixed width is written once a note."),
            ("filter cutoff", " Filter cutoff: a line in a chip's moves writes it every call it moves; fewer or shorter lines, or steps in place of lines."),
        ] {
            if most.iter().any(|(name, _)| name.ends_with(kind)) {
                said += why;
            }
        }
        said += " A file keeps each different stretch of a voice once, from one note's start to the next, so notes that sound the same every time they come cost little: a vibrato or sweep that starts anew with each note repeats, one that runs on across notes does not.";
        Ok(said)
    }

    /// The song as a .sid file by `undead-sid`'s writer, which checks the file it wrote
    /// against the song, and what to say of it; or its words for why there is none.
    fn file(song: &SidSong) -> Result<(Vec<u8>, String), String> {
        let written = sid_player::songsid::write(song)?;
        let size = written.player + written.tracks + written.blocks;
        let chips = match song.chips {
            1 => String::new(),
            chips => format!(" It is for {chips} chips, the second at $D420{}: a player or a machine with one chip plays the first alone.", if chips == 3 { " and the third at $D440" } else { "" }),
        };
        Ok((written.bytes, format!("{size} bytes of the {} a file has ({:.0} %), {} calls.{chips} Checked: the file's own player, run here, leaves every chip's registers after every call as the song has them, and moves every gate as the song does.", size + written.free, 100.0 * size as f64 / (size + written.free) as f64, written.calls)))
    }

    /// What the song takes as a .sid file, in words, without keeping the file. None for
    /// a song that cannot be one whatever its length ([Song::in_the_way]).
    pub fn fits(&self) -> Result<Option<(bool, String)>, String> {
        let used = self.used();
        if used.is_empty() || !self.in_the_way().is_empty() {
            return Ok(None);
        }
        Ok(Some(match Self::file(&self.sidsong(&used)?) {
            Ok((_, said)) => (true, format!("As a .sid file{}: {}", if self.for_the_synth().is_empty() { "" } else { ", which has the chip's part only" }, said.split(" Checked:").next().unwrap_or(""))),
            Err(why) => (false, format!("As a .sid file it does not fit: {why}.{}", self.busy_said()?)),
        }))
    }

    /// Why the song cannot be a .sid file, in words to act on. Empty: it can.
    pub fn in_the_way(&self) -> Vec<String> {
        let mut why = Vec::new();
        let used: Vec<&str> = self.used().into_iter().map(|at| self.chips[at].name.as_str()).collect();
        if used.len() > 3 {
            why.push(format!("the tracks play on {} chips ({}); a .sid file has at most three", used.len(), used.join(", ")));
        }
        why
    }

    /// The chips that tracks play on, in the song's order.
    fn used(&self) -> Vec<usize> {
        if let Some(given) = &self.given {
            let notes = given.all_notes();
            return (0..self.chips.len()).filter(|at| notes.iter().any(|note| note.chip as usize == *at)).collect();
        }
        (0..self.chips.len()).filter(|at| self.tracks.iter().any(|track| track.chip == Some(*at))).collect()
    }

    /// The song in the .sidsong format, as a file's text.
    /// With the song as it was written, where there is one: kept inside the file under
    /// a key of this synth's, which the format's other readers pass over, so that the
    /// file is all there is to keep of a song and nothing of it is lost.
    pub fn sidsong_text(&self, written: Option<&Value>) -> Result<String, String> {
        let text = self.whole()?.to_json()?;
        let Some(written) = written else { return Ok(text) };
        let body = text.strip_suffix("\n}\n").ok_or("a .sidsong file ends its object on a line of its own")?;
        Ok(format!("{body},\n  {}: {{\"song\": {written}}}\n}}\n", sid_player::json::quote(INSTRUMENT)))
    }

    /// A .sidsong file's text as a song, and the song as it was written if the file has
    /// it and still is that song. A file that was made elsewhere, or changed since, is
    /// played as it stands, and has none.
    pub fn of_sidsong(text: &str) -> Result<(Song, Option<Value>), String> {
        let file = SidSong::parse(text)?;
        let whole = sid_player::json::parse(text).map_err(|error| error.to_string())?;
        if let Some(written) = whole.get(INSTRUMENT).and_then(|own| own.get("song")) {
            let plain = |mut song: SidSong| {
                (song.tool, song.remarks) = (None, Vec::new());
                song
            };
            if let Ok(song) = Song::read(written) {
                if song.whole().is_ok_and(|made| plain(made) == plain(file.clone())) {
                    return Ok((song, Some(written.clone())));
                }
            }
        }
        Ok((Song::from_sidsong(file)?, None))
    }

    /// Whether the song was read from a file as it stands, with no song as these tools
    /// take one behind it.
    pub fn as_it_stands(&self) -> bool {
        self.given.is_some()
    }

    /// The tracks the synth plays, which a chips-only player leaves out.
    pub fn for_the_synth(&self) -> Vec<&str> {
        self.tracks.iter().filter(|track| track.chip.is_none() && !track.notes.is_empty()).map(|track| track.name.as_str()).collect()
    }

    /// The song as a PSID file, and what was checked: its own play routine was run in
    /// the tune player, and left the registers after every frame as the song has them.
    pub fn sid(&self) -> Result<(Vec<u8>, String), String> {
        let why = self.in_the_way();
        if !why.is_empty() {
            return Err(format!("This song cannot be a .sid file as it is:\n- {}", why.join("\n- ")));
        }
        let used = self.used();
        let synth = self.for_the_synth();
        if used.is_empty() {
            return Err(match synth.is_empty() {
                true => "no track plays on a chip".to_string(),
                false => format!("This song has nothing for a .sid file: every track ({}) is played by the whole synth, which is more than a chip's voices. A .sid file holds only what the chip plays. The song is whole as a WAV (render_song) and as a .sidsong file (write_sidsong). For a .sid file, give a track a sidpatch sound on a chip.", synth.join(", ")),
            });
        }
        // The tracks the synth plays are in no .sid file: the answer says which.
        let out = match synth.is_empty() {
            true => String::new(),
            false => format!("THE FILE HAS ONLY THE CHIP'S PART OF THE SONG: {} {} played by the whole synth and {} not in it. Tell the user this. ", synth.join(", "), if synth.len() == 1 { "is" } else { "are" }, if synth.len() == 1 { "is" } else { "are" }),
        };
        let song = self.sidsong(&used)?.written_out();
        let why = match Self::file(&song) {
            Ok((file, said)) => return Ok((file, format!("{out}{said}"))),
            Err(why) if why.contains("bytes as a file") => why,
            Err(why) => return Err(why),
        };
        // Too long: the song as far as it fits, and the answer says so, with what
        // writes most, so that one change can be enough if the user wants one.
        let mut calls = song.calls;
        for _ in 0..40 {
            calls = calls * 9 / 10;
            let mut part = song.clone();
            part.calls = calls;
            part.loop_at = None;
            part.notes.retain(|note| note.at < calls);
            for note in &mut part.notes {
                note.length = note.length.min(calls - note.at);
            }
            part.filter.retain(|one| one.at < calls);
            part.volume.retain(|one| one.at < calls);
            if let Ok((file, said)) = Self::file(&part) {
                let seconds = |calls: u32| calls as f64 * FRAME as f64 / CLOCK as f64;
                return Ok((file, format!("{out}THE FILE DOES NOT HOLD THE WHOLE SONG: it has the first {:.0} s of {:.0} s and then falls silent ({why}).{} Tell the user this, and give them the file as it is; the WAV of render_song has the whole song. Rework the song to fit only if the user asks for the whole of it as a .sid file. {said}", seconds(calls), seconds(song.calls), self.busy_said()?)));
            }
        }
        Err(why)
    }
}

/// 16-bit PCM.
pub fn wav(left: &[f32], right: Option<&[f32]>) -> Vec<u8> {
    let channels = 1 + right.is_some() as u16;
    let data = (left.len() * 2 * channels as usize) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2 * channels as u32).to_le_bytes());
    out.extend_from_slice(&(2 * channels).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    let pcm = |sample: f32| ((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for (at, sample) in left.iter().enumerate() {
        out.extend_from_slice(&pcm(*sample));
        if let Some(right) = right {
            out.extend_from_slice(&pcm(right[at]));
        }
    }
    out
}
