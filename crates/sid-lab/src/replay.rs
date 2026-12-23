//! The analyzer's notes and instruments played back as register writes, and how far they
//! are the tune's: [sid_player::recon], in the form the page has the tune's recording in.

use sid_core::RegWrite;
use sid_player::recon::{self, Share};
use sid_player::song::Song;

use crate::trace::FRAME_WORDS;

pub struct Replay {
    /// As [crate::trace::Recorder]'s, a frame being one of the tune's machine.
    pub writes: Vec<u32>,
    pub frames: Vec<u32>,
    /// The second and third chip's writes, of a song for several, as
    /// [crate::trace::Recorder::extra] has the tune's: in order, the chip in the third byte.
    pub extra: Vec<u32>,
}

/// The recorder's words as writes: the cycle, then the register in the low byte and the
/// value in the next.
pub fn writes_of(words: &[u8]) -> Vec<RegWrite> {
    words.chunks_exact(8).map(|write| RegWrite { cycle: u32::from_le_bytes([write[0], write[1], write[2], write[3]]) as u64, addr: write[4], val: write[5] }).collect()
}

/// [make] for every chip of the song: `original` is the first chip's writes, `extra` the
/// others' with the chip in the third byte of the second word. All start a frame at the same
/// cycle ([shift] of the whole song), so that the page can lay the other chips' writes on
/// the first chip's frames. The comparison is the first chip's, with the others' as
/// "others"; `moves` adds each chip's ([crate::moves]).
pub fn make_all(song: &Song, original: &[u8], extra: &[u8], moves: bool) -> (Replay, String) {
    let shift = shift(song);
    let mut answer: Option<(Replay, String)> = None;
    let mut others = Vec::new();
    let mut words: Vec<(u32, u32)> = Vec::new();
    for chip in 0..song.chips.max(1) {
        let (of_chip, theirs);
        let (song, original) = if song.chips > 1 {
            of_chip = song.of_chip(chip);
            theirs = if chip == 0 { writes_of(original) } else { extra.chunks_exact(8).filter(|write| write[6] == chip).map(|write| RegWrite { cycle: u32::from_le_bytes([write[0], write[1], write[2], write[3]]) as u64, addr: write[4], val: write[5] }).collect() };
            (&of_chip, theirs)
        } else {
            (song, writes_of(original))
        };
        let (made, mut text) = make(song, &original, shift);
        if moves {
            text = format!("{},\"moves\":{}}}", &text[..text.len() - 1], crate::moves::measure(song, &original, shift).json());
        }
        if chip == 0 {
            answer = Some((made, text));
        } else {
            words.extend(made.writes.chunks_exact(2).map(|write| (write[0], write[1] | (chip as u32) << 16)));
            others.push(text);
        }
    }
    let (mut made, text) = answer.unwrap_or_else(|| (Replay { writes: Vec::new(), frames: Vec::new(), extra: Vec::new() }, "{}".to_string()));
    // In order of cycle, each chip's own order kept.
    words.sort_by_key(|word| word.0);
    made.extra = words.into_iter().flat_map(|(cycle, word)| [cycle, word]).collect();
    (made, format!("{},\"others\":[{}]}}", &text[..text.len() - 1], others.join(",")))
}

/// A video frame of the machine the song's cycles are of, in cycles.
fn frame_cycles(song: &Song) -> u64 {
    let video = if song.clock_hz == sid_core::NTSC_CLOCK_HZ { sid_player::Video::Ntsc } else { sid_player::Video::Pal };
    video.frame_cycles() as u64
}

/// How far into a frame the tune's notes start, for most of them. The replay writes at
/// the start of the frame instead; moved by this much the two start together.
pub fn shift(song: &Song) -> u64 {
    let mut phases: Vec<u64> = song.notes.iter().map(|note| note.start_cycle % frame_cycles(song)).collect();
    phases.sort_unstable();
    phases.get(phases.len() / 2).copied().unwrap_or(0)
}

/// The song with some instruments replaced: `edits` has a line each, the instrument's number,
/// a tab and its patch, a JSON object as a version 1 bank has it. Patches are as the export's
/// bank writes them, on PAL ([sid_params::tune::on_pal]); for an NTSC tune the register values
/// a pitch program or a modulator holds are for the PAL clock, so where the edit left those
/// as the tune had them, the song's own are kept.
pub fn edited(song: &Song, edits: &str) -> Result<Song, String> {
    let mut out = song.clone();
    // What is played: one for each instrument.
    out.programs = song.played();
    let on_pal = sid_params::tune::on_pal(out.clone());
    for line in edits.lines().filter(|line| !line.trim().is_empty()) {
        let (number, text) = line.split_once('\t').ok_or("an edit without its instrument's number")?;
        let index: usize = number.trim().parse().map_err(|_| format!("no instrument number: {number}"))?;
        if index >= out.patches.len() {
            return Err(format!("no instrument {index}"));
        }
        let (_, mut patch) = sid_params::tune::patch_of(text)?;
        let theirs = &out.programs[index];
        if patch.pitch == on_pal.programs[index].pitch {
            patch.pitch = theirs.pitch.clone();
        }
        if patch.modulator == on_pal.programs[index].modulator {
            patch.modulator = theirs.modulator;
        }
        // The analyzer's name stays: the notes and the export know the instrument by it.
        out.patches[index] = sid_params::tune::as_version0(&song.patches[index].name, &patch);
        out.programs[index] = patch;
    }
    Ok(out)
}

/// One chip's song played back, with `original`, that chip's writes of the tune. Also gives
/// the comparison as JSON: the share of cases that agree, 0 to 1, or null where there was
/// nothing to compare. `shift`: how far into a frame the writes are put ([shift]).
pub fn make(song: &Song, original: &[RegWrite], shift: u64) -> (Replay, String) {
    let played = recon::replay(song);
    let report = recon::compare(song, original, &played);
    let share = |share: Share| if share.of == 0 { "null".to_string() } else { format!("{:.5}", share.fraction()) };
    let frame_cycles = frame_cycles(song);
    let text = format!(
        "{{\"shift\":{shift},\"frame\":{frame_cycles},\"notes\":{},\"played\":{},\"gate\":{},\"waveform\":{},\"ring\":{},\"pitch\":{},\"cents\":{:.2},\"after\":{},\"pulse\":{:.5},\"routing\":{},\"mode\":{},\"cutoff\":{:.5}}}",
        report.notes,
        report.notes_played,
        share(report.gate),
        share(report.waveform),
        share(report.ring_sync),
        share(report.pitch),
        report.pitch_median_cents,
        share(report.after_waveform),
        report.pulse_error,
        share(report.routing),
        share(report.filter_mode),
        report.cutoff_error,
    );
    let mut replay = Replay { writes: Vec::with_capacity(played.len() * 2), frames: Vec::new(), extra: Vec::new() };
    let (mut registers, mut next) = ([0u8; 28], 0);
    for frame in 0..song.duration_cycles.div_ceil(frame_cycles) {
        replay.frames.extend([(frame * frame_cycles + shift) as u32, next as u32]);
        while let Some(write) = played.get(next).filter(|write| write.cycle < (frame + 1) * frame_cycles) {
            replay.writes.extend([(write.cycle + shift) as u32, write.addr as u32 | (write.val as u32) << 8]);
            if write.addr < 25 {
                registers[write.addr as usize] = write.val;
            }
            next += 1;
        }
        let volume = registers[24] & 0x0F;
        registers[26..].copy_from_slice(&[volume, volume]);
        replay.frames.extend(registers.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])));
        // No tune's code runs here: no CPU time.
        replay.frames.push(0);
        debug_assert_eq!(replay.frames.len() % FRAME_WORDS, 0);
    }
    (replay, text)
}
