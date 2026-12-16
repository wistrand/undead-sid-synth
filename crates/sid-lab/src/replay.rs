//! The analyzer's notes and instruments played back as register writes, and how far they
//! are the tune's: [sid_player::recon], in the form the page has the tune's recording in.

use sid_core::{RegWrite, PAL_FRAME_CYCLES};
use sid_player::recon::{self, Share};
use sid_player::song::Song;

use crate::trace::FRAME_WORDS;

pub struct Replay {
    /// As [crate::trace::Recorder]'s, a frame being a PAL frame.
    pub writes: Vec<u32>,
    pub frames: Vec<u32>,
}

/// How far into a PAL frame the tune's notes start, for most of them. The replay writes at
/// the start of the frame instead; moved by this much the two start together.
pub fn shift(song: &Song) -> u64 {
    let mut phases: Vec<u64> = song.notes.iter().map(|note| note.start_cycle % PAL_FRAME_CYCLES).collect();
    phases.sort_unstable();
    phases.get(phases.len() / 2).copied().unwrap_or(0)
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
    let text = format!(
        "{{\"shift\":{shift},\"frame\":{PAL_FRAME_CYCLES},\"notes\":{},\"played\":{},\"gate\":{},\"waveform\":{},\"ring\":{},\"pitch\":{},\"cents\":{:.2},\"after\":{},\"pulse\":{:.5},\"routing\":{},\"mode\":{},\"cutoff\":{:.5}}}",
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
    for frame in 0..song.duration_cycles.div_ceil(PAL_FRAME_CYCLES) {
        replay.frames.extend([(frame * PAL_FRAME_CYCLES + shift) as u32, next as u32]);
        while let Some(write) = played.get(next).filter(|write| write.cycle < (frame + 1) * PAL_FRAME_CYCLES) {
            replay.writes.extend([(write.cycle + shift) as u32, write.addr as u32 | (write.val as u32) << 8]);
            if write.addr < 25 {
                registers[write.addr as usize] = write.val;
            }
            next += 1;
        }
        let volume = registers[24] & 0x0F;
        registers[26..].copy_from_slice(&[volume, volume]);
        replay.frames.extend(registers.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])));
        debug_assert_eq!(replay.frames.len() % FRAME_WORDS, 0);
    }
    (replay, text)
}
