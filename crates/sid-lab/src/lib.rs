//! The lab page's C ABI. One wasm file, instantiated once per job: three kinds of worker
//! and the audio thread each use their own part (docs/lab-worker.js, docs/lab-worklet.js).
//!
//! - `trace_*`: runs a tune's code and gives its register writes, each with its chip cycle,
//!   and what those say about the tune (`trace_findings`).
//! - `notes_*`: the analyzer's notes and instruments, as JSON. The same analysis as the
//!   MIDI export's, so both name the same notes for the same song and length.
//! - `replay_*`: those notes played back as register writes, compared with the tune's.
//! - `notes_instruments`: the instruments found, as the front page's synth plays them, for
//!   the lab's keyboard.
//! - `state_*`: runs the chip over the writes and saves its state at fixed cycles, with the
//!   envelope levels and the output's peaks in between for display.
//! - `chip_*`: two chips to play with. One sounds while the other is brought from a saved
//!   state to where a jump goes, so a jump, a loop and a change of chip have no gap.
//! - `scope_*`, `filter_*`: the voices' waveforms at a point, and the filter's curve.
//!
//! Chip cycles cross the boundary as f64 (exact far past any tune's length).
//! Single-threaded wasm, so the static singletons are sound.

use core::ptr::addr_of_mut;

pub mod findings;
pub mod grains;
pub mod activity;
pub mod keys;
pub mod moves;
pub mod notes;
pub mod play;
pub mod replay;
pub mod scope;
pub mod state;
pub mod trace;

/// Room for a .sid file, a batch of writes or a saved state.
static mut INPUT: Vec<u8> = Vec::new();
static mut TEXT: String = String::new();
static mut TRACE: Option<trace::Recorder> = None;
static mut NOTES: Option<notes::Search> = None;
static mut SONG: Option<sid_player::song::Song> = None;
static mut REPLAY: Option<replay::Replay> = None;
static mut SONG_SID: Vec<u8> = Vec::new();
static mut SONG_TRACKS: Vec<i16> = Vec::new();
static mut STATES: Option<state::States> = None;
static mut CHIPS: Option<[play::Chip; 6]> = None;
static mut SCOPE: Option<scope::Scope> = None;
static mut GRAINS: Option<grains::Grains> = None;
static mut GRAIN_WRITES: Vec<u32> = Vec::new();
/// The clock of the machine the recording at hand was made on.
static mut CLOCK: u32 = sid_core::PAL_CLOCK_HZ;

/// The largest input taken: more than any .sid file or batch of writes.
const INPUT_MAX: u32 = 1 << 24;

macro_rules! global {
    ($name:ident) => {
        unsafe { &mut *addr_of_mut!($name) }
    };
}

fn input(length: u32) -> &'static [u8] {
    let input: &'static mut Vec<u8> = global!(INPUT);
    &input[..(length as usize).min(input.len())]
}

/// Puts a result or an error where the page reads it; returns 1 or 0.
fn answer(result: Result<String, String>) -> i32 {
    let ok = result.is_ok();
    *global!(TEXT) = result.unwrap_or_else(|error| error);
    ok as i32
}

/// Makes room for `length` bytes of input and returns where the page writes them, or null
/// if that is too much.
#[no_mangle]
pub extern "C" fn lab_input(length: u32) -> *mut u8 {
    let input: &'static mut Vec<u8> = global!(INPUT);
    if length > INPUT_MAX {
        return core::ptr::null_mut();
    }
    if input.len() < length as usize {
        input.resize(length as usize, 0);
    }
    input.as_mut_ptr()
}

/// The last text: UTF-8, [lab_text_length] bytes.
#[no_mangle]
pub extern "C" fn lab_text() -> *const u8 {
    global!(TEXT).as_ptr()
}

#[no_mangle]
pub extern "C" fn lab_text_length() -> u32 {
    global!(TEXT).len() as u32
}

/// How long the Sidplayer music in the input plays, in seconds, by its own end; 0 for
/// anything else and for a piece with no end that is known ([sid_params::tune::mus_seconds]).
#[no_mangle]
pub extern "C" fn mus_seconds(length: u32) -> f64 {
    sid_params::tune::mus_seconds(input(length)).unwrap_or(0.0)
}

// ---- the recording ----------------------------------------------------------

/// Loads the .sid file in the input and runs its init routine. Returns 1 with a JSON
/// description in the text, or 0 with the reason.
#[no_mangle]
pub extern "C" fn trace_begin(length: u32, subsong: u32, seconds: f64) -> i32 {
    let made = trace::Recorder::new(input(length), subsong, seconds);
    answer(made.map(|(recorder, about)| {
        *global!(TRACE) = Some(recorder);
        about
    }))
}

/// Runs up to `frames` more calls of the tune's player. Returns how far the recording has
/// come, 0 to 1; at 1 it is over, and the text says why if the tune's code stopped early.
/// What it recorded is at [trace_writes] and [trace_frames] until the next step.
#[no_mangle]
pub extern "C" fn trace_step(frames: u32) -> f64 {
    let Some(recorder) = global!(TRACE) else { return 1.0 };
    let progress = recorder.step(frames);
    *global!(TEXT) = recorder.stopped.clone().unwrap_or_default();
    progress
}

/// The step's register writes, two words each: the chip cycle, then the register in the
/// low byte and the value in the next.
#[no_mangle]
pub extern "C" fn trace_writes() -> *const u32 {
    global!(TRACE).as_ref().map_or(core::ptr::null(), |recorder| recorder.writes.as_ptr())
}

#[no_mangle]
pub extern "C" fn trace_writes_length() -> u32 {
    global!(TRACE).as_ref().map_or(0, |recorder| recorder.writes.len() as u32)
}

/// The step's writes to the tune's second and third chip, two words each: the cycle, then
/// the register in the low byte, the value in the next and the chip (1 or 2) in the third.
#[no_mangle]
pub extern "C" fn trace_extra() -> *const u32 {
    global!(TRACE).as_ref().map_or(core::ptr::null(), |recorder| recorder.extra.as_ptr())
}

#[no_mangle]
pub extern "C" fn trace_extra_length() -> u32 {
    global!(TRACE).as_ref().map_or(0, |recorder| recorder.extra.len() as u32)
}

/// The step's calls of the player, [trace::FRAME_WORDS] words each.
#[no_mangle]
pub extern "C" fn trace_frames() -> *const u32 {
    global!(TRACE).as_ref().map_or(core::ptr::null(), |recorder| recorder.frames.as_ptr())
}

#[no_mangle]
pub extern "C" fn trace_frames_length() -> u32 {
    global!(TRACE).as_ref().map_or(0, |recorder| recorder.frames.len() as u32)
}

/// What the recording so far says about the tune, as JSON in the text ([findings::Findings::json]),
/// with how its player goes about it as "activity" ([activity::Activity::json]).
/// Returns 1, or 0 if nothing is being recorded.
#[no_mangle]
pub extern "C" fn trace_findings() -> i32 {
    match global!(TRACE) {
        Some(recorder) => {
            let found = recorder.findings.json();
            let activity = recorder.activity.json(recorder.end());
            // "others": the same of a tune's second and third chip.
            let others: Vec<String> = recorder.others.iter().map(|findings| findings.json()).collect();
            answer(Ok(format!("{},\"activity\":{activity},\"others\":[{}]}}", &found[..found.len() - 1], others.join(","))))
        }
        None => answer(Err("nothing was recorded".to_string())),
    }
}

/// The cycle the recording reaches to: every write before it has been given.
#[no_mangle]
pub extern "C" fn trace_end() -> f64 {
    global!(TRACE).as_ref().map_or(0.0, |recorder| recorder.end() as f64)
}

// ---- the notes --------------------------------------------------------------

#[no_mangle]
pub extern "C" fn notes_begin(length: u32, subsong: u32, seconds: f64) -> i32 {
    let made = notes::Search::new(input(length), subsong, seconds);
    answer(made.map(|search| {
        *global!(NOTES) = Some(search);
        String::new()
    }))
}

/// Listens to up to `frames` more calls of the player. Returns 0 to 1; at 1
/// [notes_finish] is due.
#[no_mangle]
pub extern "C" fn notes_step(frames: u32) -> f64 {
    global!(NOTES).as_mut().map_or(1.0, |search| search.step(frames))
}

/// Returns 1 with the notes and instruments as JSON in the text ([notes::json]), or 0
/// with the reason there are none.
#[no_mangle]
pub extern "C" fn notes_finish() -> i32 {
    match global!(NOTES).take() {
        Some(search) => answer(search.finish().map(|song| {
            // Every chip's notes, each with its chip: the page shows one chip at a time.
            let text = notes::json(&song);
            *global!(SONG) = Some(song);
            text
        })),
        None => answer(Err("nothing was analyzed".to_string())),
    }
}

// ---- a song in the .sidsong format --------------------------------------------

/// The song in the input, a .sidsong file's text.
fn sidsong(length: u32) -> Result<sid_player::sidsong::SidSong, String> {
    let text = core::str::from_utf8(input(length)).map_err(|_| "the file is not text".to_string())?;
    sid_player::sidsong::SidSong::parse(text)
}

/// Whether the input is a .sidsong file's text, and as what the page records it: returns 1
/// with the song as a .sid file at [song_sid_data] ([sid_player::songsid::write]) and its length in seconds as JSON in
/// the text, or 0 with why not.
#[no_mangle]
pub extern "C" fn song_sid(length: u32) -> i32 {
    answer(sidsong(length).and_then(|song| {
        // The chips' part: a track is played by an instrument the page's recorder has not.
        let out: Vec<String> = song.tracks_with_notes().iter().map(|id| sid_player::json::quote(id)).collect();
        let seconds = song.calls as f64 * song.call_cycles() as f64 / song.clock.hz() as f64;
        *global!(SONG_SID) = sid_player::songsid::write(&song.without_tracks())?.bytes;
        Ok(format!("{{\"seconds\":{seconds:.3},\"without\":[{}]}}", out.join(",")))
    }))
}

/// The sample rate of [song_tracks]: the page's player reads it by the tune's time.
const TRACKS_RATE: u32 = 44_100;

/// The tracks of the .sidsong file in the input that the whole synth plays and no chip,
/// as their sound: returns 1 with left and right in turn, 16 bits each, at
/// [song_tracks_data], and the rate and the tracks' ids as JSON in the text; 0 with why
/// not, or with an empty text where the song has no such track.
#[no_mangle]
pub extern "C" fn song_tracks(length: u32) -> i32 {
    answer(sidsong(length).and_then(|song| {
        let Some((left, right, ids)) = sid_params::songfile::tracks(&song, TRACKS_RATE) else { return Err(String::new()) };
        let to = |sample: f32| (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        *global!(SONG_TRACKS) = left.iter().zip(&right).flat_map(|(left, right)| [to(*left), to(*right)]).collect();
        let ids: Vec<String> = ids.iter().map(|id| sid_player::json::quote(id)).collect();
        Ok(format!("{{\"rate\":{TRACKS_RATE},\"tracks\":[{}]}}", ids.join(",")))
    }))
}

#[no_mangle]
pub extern "C" fn song_tracks_data() -> *const i16 {
    global!(SONG_TRACKS).as_ptr()
}

#[no_mangle]
pub extern "C" fn song_tracks_length() -> u32 {
    global!(SONG_TRACKS).len() as u32
}

#[no_mangle]
pub extern "C" fn song_sid_data() -> *const u8 {
    global!(SONG_SID).as_ptr()
}

#[no_mangle]
pub extern "C" fn song_sid_length() -> u32 {
    global!(SONG_SID).len() as u32
}

/// In place of [notes_begin] to [notes_finish] for a .sidsong file in the input: its notes
/// and instruments are the file's own, and nothing is searched for. Returns 1 with them
/// as JSON in the text ([notes::json]), or 0 with why not.
#[no_mangle]
pub extern "C" fn notes_song(length: u32) -> i32 {
    answer(sidsong(length).map(|file| {
        let mut song = file.to_song();
        // What the page draws of an instrument is the nearest patch of the older kind;
        // what is played is the bank's own ([sid_player::song::Song::programs]).
        song.patches = file.bank.patches.iter().map(|slot| sid_params::tune::as_version0(&slot.name, &slot.played())).collect();
        let text = notes::json(&song);
        *global!(SONG) = Some(song);
        text
    }))
}

/// An edited patch (a JSON object of a version 1 bank), the first `length` bytes of the input, as the front page's synth
/// plays it ([keys::play]), its programs a step every `frame_cycles`: returns 1 with it as JSON
/// in the text, or 0 with why the line is no patch. Needs no tune: the page's own instance.
#[no_mangle]
pub extern "C" fn edit_play(length: u32, frame_cycles: u32) -> i32 {
    let line = String::from_utf8_lossy(input(length)).into_owned();
    answer(keys::play(&line, frame_cycles))
}

/// The instruments [notes_finish] found, as the front page's synth plays them: returns 1
/// with them as JSON in the text ([keys::json]).
#[no_mangle]
pub extern "C" fn notes_instruments() -> i32 {
    match global!(SONG) {
        Some(song) => answer(Ok(keys::json(song))),
        None => answer(Err("nothing was analyzed".to_string())),
    }
}

/// Plays the notes [notes_finish] found back, and compares them with the tune's writes in
/// the input: `count` of the first chip's, as [trace_writes] gives them, then `extra` of the
/// other chips', as [trace_extra] gives them. Returns 1 with the comparison as JSON in the
/// text ([replay::make_all]); the writes and frames are at [replay_writes] and
/// [replay_frames], in the form of the recording's, and the other chips' writes at
/// [replay_extra].
#[no_mangle]
pub extern "C" fn replay_make(count: u32, extra: u32) -> i32 {
    let Some(song) = global!(SONG) else { return answer(Err("nothing was analyzed".to_string())) };
    let length = count.saturating_mul(8) as usize;
    let input = input((length as u32).saturating_add(extra.saturating_mul(8)));
    let (original, extra) = input.split_at(length.min(input.len()));
    // With what the instruments do that their patches cannot hold, in the same answer.
    let (made, text) = replay::make_all(song, original, extra, true);
    *global!(REPLAY) = Some(made);
    answer(Ok(text))
}

/// [replay_make] again with edited instruments: after the writes the input has `edits` bytes
/// of text, a line each, the instrument's number, a tab and its patch line as
/// the lab's editor made it ([replay::edited]). The comparison is with the tune's own, so it
/// says how far the edits took the instruments from it; without moves, which the
/// recording alone decides.
#[no_mangle]
pub extern "C" fn replay_edit(count: u32, extra: u32, edits: u32) -> i32 {
    let Some(song) = global!(SONG) else { return answer(Err("nothing was analyzed".to_string())) };
    let (length, more) = (count.saturating_mul(8) as usize, extra.saturating_mul(8) as usize);
    let input = input((length + more) as u32 + edits);
    let (original, rest) = input.split_at(length.min(input.len()));
    let (extra, edits) = rest.split_at(more.min(rest.len()));
    let song = match replay::edited(song, &String::from_utf8_lossy(edits)) {
        Ok(song) => song,
        Err(why) => return answer(Err(why)),
    };
    let (made, text) = replay::make_all(&song, original, extra, false);
    *global!(REPLAY) = Some(made);
    answer(Ok(text))
}

/// The second and third chip's writes of the notes played back, where the song has them.
#[no_mangle]
pub extern "C" fn replay_extra() -> *const u32 {
    global!(REPLAY).as_ref().map_or(core::ptr::null(), |replay| replay.extra.as_ptr())
}

#[no_mangle]
pub extern "C" fn replay_extra_length() -> u32 {
    global!(REPLAY).as_ref().map_or(0, |replay| replay.extra.len() as u32)
}

#[no_mangle]
pub extern "C" fn replay_writes() -> *const u32 {
    global!(REPLAY).as_ref().map_or(core::ptr::null(), |replay| replay.writes.as_ptr())
}

#[no_mangle]
pub extern "C" fn replay_writes_length() -> u32 {
    global!(REPLAY).as_ref().map_or(0, |replay| replay.writes.len() as u32)
}

#[no_mangle]
pub extern "C" fn replay_frames() -> *const u32 {
    global!(REPLAY).as_ref().map_or(core::ptr::null(), |replay| replay.frames.as_ptr())
}

#[no_mangle]
pub extern "C" fn replay_frames_length() -> u32 {
    global!(REPLAY).as_ref().map_or(0, |replay| replay.frames.len() as u32)
}

// ---- the machine's clock -------------------------------------------------------

/// Says which machine the recording was made on, by its clock in Hz ("clock" in what
/// [trace_begin] tells): the NTSC one, or else PAL. For [state_begin], [scope_run] and the
/// chips that play, each of which begins anew. Allocates if it changes the clock: never
/// call it from the render call.
#[no_mangle]
pub extern "C" fn lab_clock(hz: u32) {
    let hz = if hz == sid_core::NTSC_CLOCK_HZ { hz } else { sid_core::PAL_CLOCK_HZ };
    if *global!(CLOCK) == hz {
        return;
    }
    *global!(CLOCK) = hz;
    *global!(SCOPE) = None;
    if let Some(chips) = global!(CHIPS) {
        chips.iter_mut().for_each(|chip| chip.set_clock(hz));
    }
}

// ---- saved states -----------------------------------------------------------

#[no_mangle]
pub extern "C" fn state_begin(mos8580: i32) {
    *global!(STATES) = Some(state::States::new(play::model(mos8580), *global!(CLOCK)));
}

/// Takes `count` more writes from the input, as [trace_writes] gives them, and runs the
/// chip to cycle `end`, before which no more may come. The states and points made on the way
/// are at [state_blobs] and [state_points] until the next call.
#[no_mangle]
pub extern "C" fn state_run(count: u32, end: f64) {
    if let Some(states) = global!(STATES) {
        states.run(input(count.saturating_mul(8)), end as u64);
    }
}

/// Saved states, [state_size] bytes each, one every [state_interval] cycles from 0.
#[no_mangle]
pub extern "C" fn state_blobs() -> *const u8 {
    global!(STATES).as_ref().map_or(core::ptr::null(), |states| states.blobs.as_ptr())
}

#[no_mangle]
pub extern "C" fn state_blobs_length() -> u32 {
    global!(STATES).as_ref().map_or(0, |states| states.blobs.len() as u32)
}

#[no_mangle]
pub extern "C" fn state_size() -> u32 {
    global!(STATES).as_ref().map_or(0, |states| states.size as u32)
}

#[no_mangle]
pub extern "C" fn state_interval() -> u32 {
    state::INTERVAL as u32
}

/// Display points, one every [point_interval] cycles: the three envelope levels at its
/// end, then the output's lowest and highest value in it (signed, 127 full scale).
#[no_mangle]
pub extern "C" fn state_points() -> *const u8 {
    global!(STATES).as_ref().map_or(core::ptr::null(), |states| states.points.as_ptr())
}

#[no_mangle]
pub extern "C" fn state_points_length() -> u32 {
    global!(STATES).as_ref().map_or(0, |states| states.points.len() as u32)
}

#[no_mangle]
pub extern "C" fn point_interval() -> u32 {
    state::POINT as u32
}

// ---- the chips that play ------------------------------------------------------
// Chips 0 and 1 are the two that play a recording, one heard and one prepared. Chips 2 and 3
// are the second and third chip of a tune beside chip 0, and 4 and 5 those beside chip 1.

fn chip(index: u32) -> Option<&'static mut play::Chip> {
    global!(CHIPS).as_mut().and_then(|chips| chips.get_mut(index as usize))
}

/// What the sum of a tune's chips is scaled by, as the tune's own player has it.
#[no_mangle]
pub extern "C" fn chip_gain(chips: u32) -> f32 {
    sid_player::chip_mix_gain(chips as usize)
}

/// Builds the chips. Allocates, as [lab_input] does: call both when the worklet is set
/// up. No other `chip_*` call allocates.
#[no_mangle]
pub extern "C" fn chip_init(rate: f64) {
    let mut chips: [play::Chip; 6] = std::array::from_fn(|_| play::Chip::new(rate as u32));
    chips.iter_mut().for_each(|chip| chip.set_clock(*global!(CLOCK)));
    *global!(CHIPS) = Some(chips);
}

/// Samples that must pass after [chip_restore] before the output is the chip's again.
#[no_mangle]
pub extern "C" fn chip_settle() -> u32 {
    chip(0).map_or(0, |chip| chip.settle())
}

/// Continues from the saved state in the input. Returns 0 if it is not one.
#[no_mangle]
pub extern "C" fn chip_restore(index: u32, length: u32) -> i32 {
    chip(index).map_or(0, |chip| chip.restore(input(length)) as i32)
}

/// Starts a chip that was just switched on, as if its cycle 0 were `cycle`.
#[no_mangle]
pub extern "C" fn chip_fresh(index: u32, mos8580: i32, cycle: f64) {
    if let Some(chip) = chip(index) {
        chip.fresh(play::model(mos8580), cycle as u64);
    }
}

#[no_mangle]
pub extern "C" fn chip_write(index: u32, cycle: f64, register: u32, value: u32) {
    if let Some(chip) = chip(index) {
        chip.write(cycle as u64, register as u8, value as u8);
    }
}

/// Leaves voices out of the mix from a cycle on, bit 0 for voice 1. In order, and anew after
/// [chip_restore] and [chip_fresh].
#[no_mangle]
pub extern "C" fn chip_mute(index: u32, cycle: f64, voices: u32) {
    if let Some(chip) = chip(index) {
        chip.mute(cycle as u64, voices as u8);
    }
}

/// The cycle the chip has come to.
#[no_mangle]
pub extern "C" fn chip_cycle(index: u32) -> f64 {
    chip(index).map_or(0.0, |chip| chip.cycle() as f64)
}

/// Renders `count` samples, at most [play::BLOCK], and returns where they are. `fade` 1 fades
/// them in from silence, -1 out to it, 0 leaves them alone.
#[no_mangle]
pub extern "C" fn chip_render(index: u32, count: u32, fade: i32) -> *const f32 {
    chip(index).map_or(core::ptr::null(), |chip| chip.render(count as usize, fade).as_ptr())
}

// ---- grains of the recording ---------------------------------------------------

/// Makes the grains of the recording whose writes are in the input: `count` pairs of words
/// (the cycle, then the register in the low byte and the value in the next), in order, of
/// one chip, up to the cycle `end`. Runs the whole recording once, which takes seconds and
/// allocates: on the audio thread only while nothing plays. No other `grains_*` call
/// allocates but [grains_end].
#[no_mangle]
pub extern "C" fn grains_begin(count: u32, end: f64, mos8580: i32, rate: f64) -> i32 {
    let bytes = input(count.saturating_mul(8));
    *global!(GRAINS) = Some(grains::Grains::new(bytes, end.max(1.0) as u64, mos8580, rate as u32, *global!(CLOCK)));
    1
}

#[no_mangle]
pub extern "C" fn grains_end() {
    *global!(GRAINS) = None;
}

/// See [grains::Grains::set].
#[no_mangle]
pub extern "C" fn grains_set(frozen: i32, scan: f64, length_ms: f64, density: f64, scatter_ms: f64, pitch_cents: f64, detune_cents: f64, cutoff_cents: f64, jitter: f64, level: f64, attack: f64) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.set(frozen != 0, scan, length_ms, density, scatter_ms, pitch_cents, detune_cents, cutoff_cents, jitter, level, attack);
    }
}

/// The filter all grains share: see [grains::Grains::bus].
#[no_mangle]
pub extern "C" fn grains_bus(on: i32, follow: i32, cutoff: u32, resonance: u32, mode: u32) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.bus(on != 0, follow != 0, cutoff, resonance, mode);
    }
}

/// The stretch the scan and the grains' starts stay in, in cycles: see [grains::Grains::bounds].
/// `to` not after `from`: the whole recording.
#[no_mangle]
pub extern "C" fn grains_bounds(from: f64, to: f64) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.bounds(if from.is_finite() { from } else { -1.0 }, if to.is_finite() { to } else { -1.0 });
    }
}

/// With `on`, grains start for the notes held with [grains_note] only.
#[no_mangle]
pub extern "C" fn grains_gated(on: i32) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.gated(on != 0);
    }
}

/// A note held (`on`) or let go: `note` names it, `cents` is its pitch from MIDI note 0 (a key
/// with its bend), `level` how loud its grains are, 1 a key without a velocity. Held again
/// while held, it is changed in place: a bend or a pressure under the finger. `root` is the MIDI note the
/// recording is of, for one of an instrument's note: the grains are then moved by the
/// interval from it. Negative for a tune: the note is played by its pitch. See [grains::Grains::note].
#[no_mangle]
pub extern "C" fn grains_note(note: u32, cents: i32, root: i32, level: f64, on: i32) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        let cents = cents.clamp(0, 12_700);
        let (cents, absolute) = if root < 0 { (cents, true) } else { (cents - root * 100, false) };
        grains.note(note.min(127), cents, absolute, level.clamp(0.0, 2.0) as f32, on != 0);
    }
}

/// Where the grains of a note held with [grains_note] start, in cycles from the position:
/// see [grains::Grains::note_position].
#[no_mangle]
pub extern "C" fn grains_note_position(note: u32, cycles: f64) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.note_position(note.min(127), if cycles.is_finite() { cycles } else { 0.0 });
    }
}

/// One note of instrument `patch` of the song [notes_finish] found, as a recording to make
/// grains of ([grains::instrument]): returns 1 with `{"root": the note or null, "end": cycles, "sound": cycles}` (where the recording ends and how long its sound is)
/// in the text and the writes at [grains_instrument_writes], or 0 with the reason.
#[no_mangle]
pub extern "C" fn grains_instrument(patch: u32, mos8580: i32) -> i32 {
    let Some(song) = global!(SONG) else { return answer(Err("nothing was analyzed".to_string())) };
    answer(grains::instrument(song, patch as usize, mos8580).map(|(words, end, sound, root)| {
        *global!(GRAIN_WRITES) = words;
        format!("{{\"root\":{},\"end\":{end},\"sound\":{sound}}}", root.map_or("null".to_string(), |note| note.to_string()))
    }))
}

#[no_mangle]
pub extern "C" fn grains_instrument_writes() -> *const u32 {
    global!(GRAIN_WRITES).as_ptr()
}

#[no_mangle]
pub extern "C" fn grains_instrument_writes_length() -> u32 {
    global!(GRAIN_WRITES).len() as u32
}

#[no_mangle]
pub extern "C" fn grains_seek(cycle: f64) {
    if let Some(grains) = global!(GRAINS).as_mut() {
        grains.seek(cycle);
    }
}

/// The cursor, as a cycle of the recording.
#[no_mangle]
pub extern "C" fn grains_cursor() -> f64 {
    global!(GRAINS).as_ref().map_or(0.0, |grains| grains.cursor())
}

/// Grains that sound now, and those left out so far for want of a chip.
#[no_mangle]
pub extern "C" fn grains_sounding() -> u32 {
    global!(GRAINS).as_ref().map_or(0, |grains| grains.sounding())
}

/// Fills the words of the grains that sound, [grains::VIEW] each (see there), and returns
/// how many grains; the words are at [grains_views].
#[no_mangle]
pub extern "C" fn grains_view() -> u32 {
    global!(GRAINS).as_mut().map_or(0, |grains| grains.view())
}

#[no_mangle]
pub extern "C" fn grains_views() -> *const u32 {
    global!(GRAINS).as_ref().map_or(core::ptr::null(), |grains| grains.views().as_ptr())
}

#[no_mangle]
pub extern "C" fn grains_dropped() -> f64 {
    global!(GRAINS).as_ref().map_or(0.0, |grains| grains.dropped())
}

/// Renders `count` samples, at most [grains::BLOCK], and returns where the left side is;
/// the right side is at [grains_right]. Null with no grains made.
#[no_mangle]
pub extern "C" fn grains_render(count: u32) -> *const f32 {
    global!(GRAINS).as_mut().map_or(core::ptr::null(), |grains| grains.render(count as usize).as_ptr())
}

#[no_mangle]
pub extern "C" fn grains_right() -> *const f32 {
    global!(GRAINS).as_ref().map_or(core::ptr::null(), |grains| grains.right().as_ptr())
}

// ---- the chip's inside, for display --------------------------------------------

fn scope_parts() -> &'static mut scope::Scope {
    let clock = *global!(CLOCK);
    global!(SCOPE).get_or_insert_with(|| scope::Scope::new(clock))
}

/// The waveforms of the lab's keyboard: its chip's 25 registers and three envelope levels are
/// the first 28 bytes of the input ([scope::Scope::run_held]). As [scope_run] gives them.
#[no_mangle]
pub extern "C" fn scope_held(mos8580: i32, step: u32, points: u32) -> *const f32 {
    let held = input(28);
    if held.len() < 28 {
        return core::ptr::null();
    }
    let scope = scope_parts();
    scope.run_held(play::model(mos8580), sid_core::PAL_CLOCK_HZ, &held[..25], &held[25..28], step as u64, points.min(1 << 16) as usize);
    scope.levels.as_ptr()
}

/// The input holds a saved state of `state` bytes, then `count` writes of eight bytes from
/// its cycle on. Gives `points` points from cycle `from`, `step` cycles apart, of four levels
/// each: the voices, then the filter's output ([scope::Scope::levels]). Null if it is no state.
#[no_mangle]
pub extern "C" fn scope_run(state: u32, count: u32, from: f64, step: u32, points: u32, muted: u32) -> *const f32 {
    let all = input(state.saturating_add(count.saturating_mul(8)));
    let (state, writes) = all.split_at((state as usize).min(all.len()));
    let scope = scope_parts();
    if scope.run(state, writes, from as u64, step as u64, points.min(1 << 16) as usize, muted as u8) {
        scope.levels.as_ptr()
    } else {
        core::ptr::null()
    }
}

/// The filter's gain in dB at `points` frequencies from 20 Hz to 20 kHz on a logarithmic
/// scale. For a quiet signal: a loud one moves the 6581's cutoff.
#[no_mangle]
pub extern "C" fn filter_curve(mos8580: i32, cutoff: u32, resonance: u32, mode: u32, points: u32) -> *const f32 {
    let scope = scope_parts();
    scope.draw_curve(play::model(mos8580), cutoff as u16, resonance as u8, mode as u8, points.min(1 << 12) as usize);
    scope.curve.as_ptr()
}

/// The cutoff in Hz at a value of the 11-bit cutoff register.
#[no_mangle]
pub extern "C" fn filter_cutoff(mos8580: i32, cutoff: u32) -> f64 {
    scope::params(play::model(mos8580)).cutoff_hz(cutoff as u16)
}
