//! A song in the .sidsong format as the register writes of each of its calls, for
//! playing it on a chip and for showing a stretch of it. The song as a .sid file is
//! `sid_player::songsid::write`'s; the spike's own writer, which was here, is gone.

use sid_player::sidsong::SidSong;
use sid_player::songplay::SongPlayer;

/// The register writes of each chip of a song, call by call, in the order they are
/// made, and a last call that leaves the chips silent, for a player that goes on. A
/// song that goes round is played once.
pub fn frames(song: &SidSong) -> Vec<Vec<Vec<(u8, u8)>>> {
    let mut player = SongPlayer::new(song);
    let mut out = vec![Vec::new(); song.chips as usize];
    for _ in 0..song.calls {
        if !player.call() {
            break;
        }
        for (chip, out) in out.iter_mut().enumerate() {
            out.push(player.take_writes(chip));
        }
    }
    for out in &mut out {
        out.push(vec![(4, 0), (11, 0), (18, 0), (0x18, 0)]);
    }
    out
}

/// What a .sidsong file calls this synth, on a track it plays: docs/sidsong-sound.md.
pub const INSTRUMENT: &str = "undead-sid-synth";

/// The synth's settings from a track's sound: the defaults, and on them each setting
/// the sound has by its ID, brought into its range. A setting this build does not know
/// is left alone, as a project's is.
pub fn settings(sound: &sid_player::json::Value) -> [i32; crate::params::COUNT] {
    let mut plain = crate::params::default_plain();
    for (id, value) in sound.get("settings").and_then(sid_player::json::Value::as_object).unwrap_or(&[]) {
        let (Some(index), Some(value)) = (id.parse().ok().and_then(crate::params::index_of), value.as_i64()) else { continue };
        if let Some(def) = crate::params::def(index) {
            plain[index] = value.clamp(def.min as i64, def.max as i64) as i32;
        }
    }
    plain
}

/// One track's notes played by the synth, each channel as long as the song. Not for an
/// audio thread: the grains' note is captured here.
pub fn track(song: &SidSong, track: &sid_player::sidsong::Track, rate: u32) -> (Vec<f32>, Vec<f32>) {
    let sample = |calls: u32| (calls as u64 * song.call_cycles() as u64 * rate as u64 / song.clock.hz() as u64) as usize;
    let length = sample(song.calls) + 1;
    let mut player = crate::player::Player::new(rate);
    player.capture_when_switched_on();
    player.set_plain(&settings(&track.sound));
    let mut events: Vec<(usize, bool, u8)> = song.track_notes(&track.id).iter().flat_map(|note| [(sample(note.at), true, note.note), (sample(note.at + note.length), false, note.note)]).collect();
    events.sort_by_key(|event| (event.0, event.1));
    let (mut left, mut right) = (vec![0.0f32; length], vec![0.0f32; length]);
    let (mut at, mut next) = (0, 0);
    while at < length {
        while next < events.len() && events[next].0 <= at {
            player.note(events[next].2, events[next].1);
            next += 1;
        }
        let until = events.get(next).map_or(length, |event| event.0.min(length)).max(at + 1).min(length);
        player.render_stereo(&mut left[at..until], &mut right[at..until]);
        at = until;
    }
    (left, right)
}

/// Every track of the song that this synth plays, at its level and place, summed; and
/// the tracks' ids. None: the song has no such track with a note.
pub fn tracks(song: &SidSong, rate: u32) -> Option<(Vec<f32>, Vec<f32>, Vec<String>)> {
    let with = song.tracks_with_notes();
    let mut sum: Option<(Vec<f32>, Vec<f32>, Vec<String>)> = None;
    for one in song.tracks.iter().filter(|one| one.instrument == INSTRUMENT && with.contains(&one.id.as_str())) {
        let (left, right) = track(song, one, rate);
        let (level, pan) = (one.place.level as f32 / 100.0, one.place.pan as f32 / 100.0);
        let gains = (level * (1.0 - pan).min(1.0), level * (1.0 + pan).min(1.0));
        let sum = sum.get_or_insert_with(|| (vec![0.0; left.len()], vec![0.0; right.len()], Vec::new()));
        for at in 0..left.len() {
            sum.0[at] += left[at] * gains.0;
            sum.1[at] += right[at] * gains.1;
        }
        sum.2.push(one.id.clone());
    }
    sum
}

/// A song as a DAW project: its bytes, the tracks' names, and what of the song the
/// project does not have, in words for the user.
pub struct Project {
    pub bytes: Vec<u8>,
    pub tracks: Vec<String>,
    pub lost: Vec<String>,
}

/// The song as a REAPER project or an Ableton Live set (`live`): a track for each part
/// with its notes and the plugin set to its sound, as [crate::export] writes them for a
/// tune. A part of the chip's is the notes of one label (else of one patch) on one
/// chip, played by a plugin that holds the patch as its program; a track for the synth
/// is itself. Not everything a song has can be in a project, and [Project::lost] says
/// what is not.
pub fn project(song: &SidSong, live: bool) -> Result<Project, String> {
    use crate::params::{self, COUNT};
    const TICKS: u16 = 480;
    let (hz, call) = (song.clock.hz() as f64, song.call_cycles() as f64);
    let beat = song.tempo.first().map(|tempo| tempo.cycles as f64).or(song.beat.map(|beat| beat as f64 * call)).unwrap_or(hz / 2.0);
    let tick = |calls: u32| (calls as f64 * call / beat * TICKS as f64).round() as u64;
    let level = |plain: &mut [i32; COUNT], percent: u8| {
        if let Some(at) = params::index_of(params::LEVEL) {
            plain[at] = (plain[at] * percent as i32 / 100).clamp(0, 100);
        }
    };
    let mut lost = Vec::new();
    // Name, settings, state and notes (start, length, note) of each track.
    let mut parts: Vec<(String, [i32; COUNT], Vec<u8>, Vec<(u32, u32, u8)>)> = Vec::new();

    let out = song.written_out();
    let mut groups: Vec<((u8, String), Vec<&sid_player::sidsong::Note>)> = Vec::new();
    for note in out.notes.iter().filter(|note| note.note.is_some()) {
        let key = (note.chip, note.label.clone().or(note.patch.clone()).unwrap_or_default());
        match groups.iter_mut().find(|group| group.0 == key) {
            Some(group) => group.1.push(note),
            None => groups.push((key, vec![note])),
        }
    }
    let (mut other, mut slid, mut chords) = (0, 0, 0);
    for ((chip, name), notes) in &groups {
        // The part's sound: the patch most of its notes have.
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for id in notes.iter().filter_map(|note| note.patch.as_deref()) {
            match counts.iter_mut().find(|count| count.0 == id) {
                Some(count) => count.1 += 1,
                None => counts.push((id, 1)),
            }
        }
        let most = counts.iter().max_by_key(|count| count.1).map(|count| count.0);
        other += notes.iter().filter(|note| note.patch.as_deref() != most).count();
        slid += notes.iter().filter(|note| note.slide != 0).count();
        chords += notes.iter().filter(|note| note.chord != 0).count();
        let slot = most.and_then(|id| song.bank.patches.iter().find(|slot| slot.id.as_deref() == Some(id)));
        let (mut plain, program) = match slot {
            Some(slot) => {
                let played = slot.played();
                let old = crate::tune::as_version0(&slot.name, &played);
                (crate::tune::to_knobs(&crate::tune::at_frame_rate(&old, song.call_cycles())).plain, Some(crate::tune::program_of(&old, Some(&played), song.call_cycles()).0))
            }
            None => (params::default_plain(), None),
        };
        // A sound that only routes its voice leaves the filter to the song: the filter
        // as the song has set it when the part starts, since a plugin has its own.
        let first = notes.iter().map(|note| note.at).min().unwrap_or(0);
        let set = song.filter.iter().filter(|one| one.chip == *chip && one.at <= first).last();
        if let (Some(set), Some(sid_player::bank::Filter::Routed)) = (set, slot.and_then(|slot| slot.played().filter)) {
            let cutoff = set.line.map_or(set.cutoff, |line| line.0);
            let mut put = |id: u32, value: i32| {
                if let Some(at) = params::index_of(id) {
                    plain[at] = value;
                }
            };
            put(params::CUTOFF, cutoff as i32);
            put(params::RESONANCE, set.resonance as i32);
            put(params::LOW_PASS, (set.modes & 0x10 != 0) as i32);
            put(params::BAND_PASS, (set.modes & 0x20 != 0) as i32);
            put(params::HIGH_PASS, (set.modes & 0x40 != 0) as i32);
            for voice in 1..=3 {
                put(params::VOICE_BASE * voice + params::V_FILTER, 1);
            }
        }
        if let (Some(at), Some(model)) = (params::index_of(params::MODEL), song.models.get(*chip as usize)) {
            plain[at] = (*model == sid_player::bank::Model::Mos8580) as i32;
        }
        level(&mut plain, song.mix.get(*chip as usize).map_or(100, |place| place.level));
        let name = if name.is_empty() { format!("chip {}", chip + 1) } else { name.clone() };
        let state = crate::reaper::plugin_state_labelled(&plain, program.as_ref(), &crate::program::label(&name, song.title.as_deref().unwrap_or("")));
        parts.push((name, plain, state, notes.iter().map(|note| (note.at, note.length, note.note.unwrap_or(60))).collect()));
    }
    let with = song.tracks_with_notes();
    for track in song.tracks.iter().filter(|track| with.contains(&track.id.as_str())) {
        if track.instrument != INSTRUMENT {
            lost.push(format!("track {}: it is for the instrument {:?}, which is not this plugin", track.id, track.instrument));
            continue;
        }
        let mut plain = settings(&track.sound);
        level(&mut plain, track.place.level);
        let name = track.name.clone().unwrap_or_else(|| track.id.clone());
        let state = crate::reaper::plugin_state_labelled(&plain, None, &crate::program::label(&name, song.title.as_deref().unwrap_or("")));
        parts.push((name, plain, state, song.track_notes(&track.id).iter().map(|note| (note.at, note.length, note.note)).collect()));
    }
    if parts.is_empty() {
        return Err("the song has no notes for a project".to_string());
    }

    if other > 0 || slid > 0 {
        lost.push(format!("slides: {} note{} that slide{} in the song start on their pitch here", other.max(slid), if other.max(slid) == 1 { "" } else { "s" }, if other.max(slid) == 1 { "s" } else { "" }));
    }
    if chords > 0 {
        lost.push(format!("chords that one voice runs through: {chords} such notes may play their root alone, since a plugin holds one chord"));
    }
    if song.filter.iter().any(|one| one.at > 0 || one.line.is_some()) {
        lost.push("the filter moves the song makes on a chip (a cutoff sweep over bars): each track has the filter its own sound sets".to_string());
    }
    if song.volume.iter().any(|one| one.at > 0) {
        lost.push("the chip's volume changes after the start".to_string());
    }
    if song.tempo.len() > 1 {
        lost.push("tempo changes: the notes are where they sound, and the project's grid is the first tempo's all through".to_string());
    }
    if song.mix.iter().chain(song.tracks.iter().map(|track| &track.place)).any(|place| place.pan != 0) {
        lost.push("where each part is between left and right: every track is in the middle".to_string());
    }
    if groups.iter().any(|(key, _)| groups.iter().filter(|(other, _)| other.0 == key.0).count() > 1) {
        lost.push("the sharing of a chip: in the song the parts on one chip have its three voices and its one filter between them, so a drum on the bass's voice cuts the bass; here each track has a chip of its own and nothing cuts anything".to_string());
    }

    // The notes as a MIDI file of the kind the project writers read: a tempo track and
    // a track for each part.
    let chunk = |kind: &[u8; 4], body: &[u8]| [&kind[..], &(body.len() as u32).to_be_bytes()[..], body].concat();
    let quantity = |mut value: u64, out: &mut Vec<u8>| {
        let mut bytes = vec![(value & 0x7F) as u8];
        value >>= 7;
        while value > 0 {
            bytes.push((value & 0x7F) as u8 | 0x80);
            value >>= 7;
        }
        out.extend(bytes.iter().rev());
    };
    let micros = ((beat / hz * 1e6).round() as u32).clamp(1, 0xFF_FFFF);
    let mut midi = chunk(b"MThd", &[&1u16.to_be_bytes()[..], &(parts.len() as u16 + 1).to_be_bytes()[..], &TICKS.to_be_bytes()[..]].concat());
    midi.extend(chunk(b"MTrk", &[0, 0xFF, 0x51, 3, (micros >> 16) as u8, (micros >> 8) as u8, micros as u8, 0, 0xFF, 0x2F, 0]));
    for (_, _, _, notes) in &parts {
        let mut events: Vec<(u64, bool, u8)> = notes.iter().flat_map(|(at, length, note)| [(tick(*at), true, *note), (tick(at + length).max(tick(*at) + 1), false, *note)]).collect();
        events.sort_by_key(|event| (event.0, event.1));
        let (mut body, mut now) = (Vec::new(), 0u64);
        for (at, on, note) in events {
            quantity(at - now, &mut body);
            now = at;
            body.extend(if on { [0x90, note & 0x7F, 100] } else { [0x80, note & 0x7F, 0] });
        }
        body.extend([0, 0xFF, 0x2F, 0]);
        midi.extend(chunk(b"MTrk", &body));
    }

    let seconds = song.calls as f64 * call / hz;
    let title = song.title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| "a song".to_string());
    let info = format!("{title}, written with UndeadSID's tools for an AI assistant.");
    let names: Vec<String> = parts.iter().enumerate().map(|(index, part)| format!("{:02} {}", index + 1, part.0)).collect();
    let bytes = match live {
        true => {
            let tracks: Vec<crate::ableton::SetTrack> = parts.into_iter().zip(&names).map(|((_, plain, state, _), name)| crate::ableton::SetTrack { name: name.clone(), state, plain }).collect();
            crate::ableton::set(&midi, seconds, &tracks, &info)
        }
        false => {
            let tracks: Vec<crate::reaper::ProjectTrack> = parts.into_iter().zip(&names).map(|((_, _, state, _), name)| crate::reaper::ProjectTrack { name: name.clone(), state }).collect();
            crate::reaper::project(&midi, seconds, &tracks, &[], &[&info]).map(String::into_bytes)
        }
    }
    .ok_or("the project could not be written from the song's notes")?;
    Ok(Project { bytes, tracks: names, lost })
}
