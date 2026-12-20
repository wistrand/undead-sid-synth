//! The analyzer's notes and instruments played back as register writes, and how far they
//! are the tune's: [sid_player::recon], in the form the page has the tune's recording in.

use sid_core::RegWrite;
use sid_player::patch::Patch;
use sid_player::recon::{self, Share};
use sid_player::song::Song;

use crate::trace::FRAME_WORDS;

pub struct Replay {
    /// As [crate::trace::Recorder]'s, a frame being one of the tune's machine.
    pub writes: Vec<u32>,
    pub frames: Vec<u32>,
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
/// a tab and its patch line. Lines are as the export's bank writes them, on PAL
/// ([sid_params::tune::on_pal]); for an NTSC tune the register values a table or a swell holds
/// are for the PAL clock, so where the edit left the pitch as the tune had it, the song's own
/// is kept. The editor changes no table or swell, and arpeggio, fall and vibrato are in
/// semitones, the same on both.
pub fn edited(song: &Song, edits: &str) -> Result<Song, String> {
    let mut out = song.clone();
    let on_pal = sid_params::tune::on_pal(song.clone());
    for line in edits.lines().filter(|line| !line.trim().is_empty()) {
        let (number, text) = line.split_once('\t').ok_or("an edit without its instrument's number")?;
        let index: usize = number.trim().parse().map_err(|_| format!("no instrument number: {number}"))?;
        if index >= out.patches.len() {
            return Err(format!("no instrument {index}"));
        }
        let Some(mut patch) = Patch::parse_line(text)? else { continue };
        if patch.wave.is_empty() {
            return Err("an edit with no waveform step".to_string());
        }
        if patch.pitch == on_pal.patches[index].pitch {
            patch.pitch = song.patches[index].pitch.clone();
        }
        // The analyzer's name stays: the notes and the export know the instrument by it.
        patch.name = song.patches[index].name.clone();
        out.patches[index] = patch;
    }
    Ok(out)
}

/// `original`: the tune's writes as the recorder's words. Also gives the comparison as JSON:
/// the share of cases that agree, 0 to 1, or null where there was nothing to compare.
pub fn make(song: &Song, original: &[u8]) -> (Replay, String) {
    let original: Vec<RegWrite> =
        original.chunks_exact(8).map(|write| RegWrite { cycle: u32::from_le_bytes([write[0], write[1], write[2], write[3]]) as u64, addr: write[4], val: write[5] }).collect();
    let played = recon::replay(song);
    let report = recon::compare(song, &original, &played);
    let share = |share: Share| if share.of == 0 { "null".to_string() } else { format!("{:.5}", share.fraction()) };
    let shift = shift(song);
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
    let mut replay = Replay { writes: Vec::with_capacity(played.len() * 2), frames: Vec::new() };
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
