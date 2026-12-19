//! A tune's register writes, recorded by running its code.

use sid_player::psid::Psid;
use sid_player::Tune;

/// Words per recorded call of the player: the cycle it began, how many writes came before
/// it, then 28 bytes: the 25 registers as it left them, and for sound played through the
/// volume register how often the volume changed during the call (255 at most) and the
/// lowest and highest value it took. Last, the CPU cycles the tune's code took in the call
/// ([Tune::busy_cycles]: for an RSID tune, every cycle the CPU was not waiting).
pub const FRAME_WORDS: usize = 10;
/// The longest recording, in seconds, and the most writes in one. Sampled sound makes the
/// most, several thousand a second; this is more than ten minutes of it.
const MAX_SECONDS: f64 = 1800.0;
const MAX_WRITES: u32 = 6_000_000;

pub struct Recorder {
    tune: Tune,
    target: u64,
    registers: [u8; 25],
    total: u32,
    last: u64,
    over: bool,
    /// What can be said of the tune from its writes, so far.
    pub findings: crate::findings::Findings,
    /// What the last step recorded.
    pub writes: Vec<u32>,
    pub frames: Vec<u32>,
    /// Why the recording ended before its length, if it did.
    pub stopped: Option<String>,
}

/// A text field of the header, which is Latin-1.
fn field(bytes: &[u8], at: usize) -> String {
    let text: String = bytes.get(at..at + 32).unwrap_or(&[]).iter().take_while(|byte| **byte != 0).map(|byte| if *byte < 0x20 { ' ' } else { *byte as char }).collect();
    text.trim().to_string()
}

/// Whether the header asks for the 8580 alone (version 2 and later: flag bits 4 and 5).
fn wants_8580(bytes: &[u8]) -> bool {
    let word = |at: usize| bytes.get(at..at + 2).map_or(0, |pair| u16::from_be_bytes([pair[0], pair[1]]));
    word(4) >= 2 && word(0x76) >> 4 & 3 == 2
}

impl Recorder {
    pub fn new(bytes: &[u8], subsong: u32, seconds: f64) -> Result<(Recorder, String), String> {
        let header = Psid::parse_any(bytes)?;
        // On the machine the header names, as the analyzer runs it: cycles are that machine's.
        let tune = Tune::load_as(bytes, subsong, header.video)?;
        let clock = header.video.clock_hz();
        let about = format!(
            "{{\"title\":{},\"author\":{},\"released\":{},\"songs\":{},\"song\":{},\"host\":\"{}\",\"mos8580\":{},\"rate\":{:.2},\"clock\":{},\"ntsc\":{}}}",
            crate::notes::quoted(&field(bytes, 0x16)),
            crate::notes::quoted(&field(bytes, 0x36)),
            crate::notes::quoted(&field(bytes, 0x56)),
            header.songs,
            subsong,
            if matches!(tune, Tune::Rsid(_)) { "RSID" } else { "PSID" },
            wants_8580(bytes),
            clock as f64 / tune.frame_cycles().max(1) as f64,
            clock,
            header.video == sid_player::Video::Ntsc,
        );
        let target = (seconds.clamp(1.0, MAX_SECONDS) * clock as f64) as u64;
        let findings = crate::findings::Findings::new(clock, tune.frame_cycles().min(u32::MAX as u64) as u32, header.video.frame_cycles() as u32, matches!(tune, Tune::Rsid(_)));
        Ok((Recorder { findings, tune, target, registers: [0; 25], total: 0, last: 0, over: false, writes: Vec::new(), frames: Vec::new(), stopped: None }, about))
    }

    pub fn end(&self) -> u64 {
        self.tune.machine_time()
    }

    pub fn step(&mut self, frames: u32) -> f64 {
        self.writes.clear();
        self.frames.clear();
        for _ in 0..frames {
            if self.over || self.end() >= self.target {
                self.over = true;
                break;
            }
            self.frame();
        }
        if self.over {
            return 1.0;
        }
        (self.end() as f64 / self.target as f64).min(0.999)
    }

    fn frame(&mut self) {
        let began = self.tune.machine_time();
        let mut writes = match self.tune.play_frame() {
            Ok(writes) => writes,
            Err(error) => {
                self.stopped = Some(error);
                self.over = true;
                return;
            }
        };
        // Searched by cycle later, so they have to be in order; they nearly always are.
        if writes.windows(2).any(|pair| pair[1].cycle < pair[0].cycle) {
            writes.sort_by_key(|write| write.cycle);
        }
        let before = self.total;
        let start = self.registers[24] & 0x0F;
        let (mut changes, mut low, mut high) = (0u8, start, start);
        for write in &writes {
            self.last = self.last.max(write.cycle);
            self.writes.push(self.last as u32);
            self.writes.push(write.addr as u32 | (write.val as u32) << 8);
            if write.addr == 24 && (write.val ^ self.registers[24]) & 0x0F != 0 {
                let volume = write.val & 0x0F;
                (changes, low, high) = (changes.saturating_add(1), low.min(volume), high.max(volume));
            }
            if let Some(register) = self.registers.get_mut(write.addr as usize) {
                *register = write.val;
            }
        }
        self.total += writes.len() as u32;
        let mut tail = [0u8; 28];
        tail[..25].copy_from_slice(&self.registers);
        tail[25..].copy_from_slice(&[changes, low, high]);
        self.frames.extend([began as u32, before]);
        self.frames.extend(tail.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])));
        let busy = self.tune.busy_cycles();
        self.frames.push(busy.min(u32::MAX as u64) as u32);
        self.findings.call(began, writes.iter().map(|write| (write.cycle, write.addr as u8, write.val)), busy);
        if self.total >= MAX_WRITES {
            self.stopped = Some(format!("the tune writes so much that the recording ends at {} writes", self.total));
            self.over = true;
        }
    }
}
