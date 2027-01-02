//! A tune's register writes, recorded by running its code.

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
    /// The same of the tune's second and third chip, where it has them.
    pub others: Vec<crate::findings::Findings>,
    /// How its player goes about it, for the Chip activity card.
    pub activity: crate::activity::Activity,
    /// What the last step recorded.
    pub writes: Vec<u32>,
    pub frames: Vec<u32>,
    /// The step's writes to the tune's second and third chip, where it has them, apart from
    /// [Recorder::writes]: the cycle, then the register in the low byte, the value in the
    /// next and the chip in the third (1 for the second chip). The page makes a
    /// recording of each from them, to show beside the first chip's.
    pub extra: Vec<u32>,
    extra_last: u64,
    extra_total: u32,
    /// Why the recording ended before its length, if it did.
    pub stopped: Option<String>,
}

/// A text field of the header, which is Latin-1.
fn field(bytes: &[u8], at: usize) -> String {
    let text: String = bytes.get(at..at + 32).unwrap_or(&[]).iter().take_while(|byte| **byte != 0).map(|byte| if *byte < 0x20 { ' ' } else { *byte as char }).collect();
    text.trim().to_string()
}

/// A big-endian word of the header, 0 past its end.
fn word(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

/// The chip the header names (version 2 and later: flag bits 4 and 5): "" when it names none,
/// "6581", "8580" or "either" (made to sound right on both). Read here because `Psid::model`
/// is None for "either" and for none alike.
fn model(bytes: &[u8]) -> &'static str {
    if word(bytes, 4) < 2 {
        return "";
    }
    ["", "6581", "8580", "either"][(word(bytes, 0x76) >> 4 & 3) as usize]
}

/// Whether a PSID file says it is made for PlaySID's samples (flag bit 1, version 2 and later;
/// in an RSID file the bit means something else).
fn playsid(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PSID") && word(bytes, 4) >= 2 && word(bytes, 0x76) & 2 != 0
}

impl Recorder {
    pub fn new(bytes: &[u8], subsong: u32, seconds: f64) -> Result<(Recorder, String), String> {
        // A SID file's header, or what stands for one for Sidplayer music: its text is
        // then the header's, the file having none at a SID header's places.
        let header = sid_params::tune::header(bytes)?;
        let (title, author, released) = if header.mus { (header.name.clone(), header.author.clone(), header.released.clone()) } else { (field(bytes, 0x16), field(bytes, 0x36), field(bytes, 0x56)) };
        // On the machine the header names, as the analyzer runs it: cycles are that machine's.
        let tune = Tune::load_as(bytes, subsong, header.video)?;
        let clock = header.video.clock_hz();
        let about = format!(
            "{{\"title\":{},\"author\":{},\"released\":{},\"songs\":{},\"song\":{},\"host\":\"{}\",\"mos8580\":{},\"model\":\"{}\",\"chips\":{},\"playsid\":{},\"rate\":{:.2},\"clock\":{},\"ntsc\":{}}}",
            crate::notes::quoted(&title),
            crate::notes::quoted(&author),
            crate::notes::quoted(&released),
            header.songs,
            subsong,
            match tune {
                Tune::Rsid(_) => "RSID",
                Tune::Mus(_) => "MUS",
                Tune::Psid(_) => "PSID",
                // A tune in BASIC, played by `undead-sid`'s BASIC host. A wildcard, and
                // allowed to be unreachable, so that this builds against an `undead-sid`
                // from before that host too.
                #[allow(unreachable_patterns)]
                _ => "BASIC",
            },
            header.model == Some(sid_core::ChipModel::Mos8580),
            if header.mus { "" } else { model(bytes) },
            header.sids,
            !header.mus && playsid(bytes),
            clock as f64 / tune.frame_cycles().max(1) as f64,
            clock,
            header.video == sid_player::Video::Ntsc,
        );
        let target = (seconds.clamp(1.0, MAX_SECONDS) * clock as f64) as u64;
        let findings = crate::findings::Findings::new(clock, tune.frame_cycles().min(u32::MAX as u64) as u32, header.video.frame_cycles() as u32, matches!(tune, Tune::Rsid(_)));
        let activity = crate::activity::Activity::new(clock, header.video.frame_cycles() as u64, tune.frame_cycles(), bytes.len().saturating_sub(header.data_offset), matches!(tune, Tune::Rsid(_)));
        let others = (1..header.sids as usize).map(|_| crate::findings::Findings::new(clock, tune.frame_cycles().min(u32::MAX as u64) as u32, header.video.frame_cycles() as u32, matches!(tune, Tune::Rsid(_)))).collect();
        Ok((Recorder { findings, others, activity, tune, target, registers: [0; 25], total: 0, last: 0, over: false, writes: Vec::new(), frames: Vec::new(), extra: Vec::new(), extra_last: 0, extra_total: 0, stopped: None }, about))
    }

    pub fn end(&self) -> u64 {
        self.tune.machine_time()
    }

    pub fn step(&mut self, frames: u32) -> f64 {
        self.writes.clear();
        self.frames.clear();
        self.extra.clear();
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
        let mut theirs: Vec<Vec<(u64, u8, u8)>> = vec![Vec::new(); self.others.len()];
        for (chip, write) in self.tune.take_extra_writes() {
            if let Some(list) = (chip as usize).checked_sub(1).and_then(|index| theirs.get_mut(index)) {
                list.push((write.cycle, write.addr as u8, write.val));
            }
            // In order, as the first chip's are.
            self.extra_last = self.extra_last.max(write.cycle);
            self.extra.push(self.extra_last as u32);
            self.extra.push(write.addr as u32 | (write.val as u32) << 8 | (chip as u32) << 16);
            self.extra_total += 1;
        }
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
        for (findings, writes) in self.others.iter_mut().zip(theirs) {
            findings.call(began, writes.into_iter(), busy);
        }
        self.activity.call(began, writes.iter().map(|write| (write.cycle, write.addr as u8 & 0x1F, write.val)), busy);
        // Each chip may write as much as the first.
        if self.total >= MAX_WRITES || self.extra_total >= 2 * MAX_WRITES {
            self.stopped = Some(format!("too many register writes ({:.0} million)", (self.total + self.extra_total) as f64 / 1e6));
            self.over = true;
        }
    }
}
