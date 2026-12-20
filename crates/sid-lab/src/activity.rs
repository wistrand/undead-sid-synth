//! How a tune's player goes about it, in figures a second, from its register writes alone:
//! the lab's Chip activity card. Rates, not judgements: the page shows each against a level few
//! tunes reach. Fed as the recording is made, as the findings are.

use std::collections::HashSet;

pub struct Activity {
    clock: f64,
    video: u64,
    call: u64,
    data: usize,
    regs: [u8; 25],
    writes: u64,
    volume: u64,
    test: u64,
    flips: u64,
    envelope: u64,
    /// Cycles a voice had each feature on with its gate on, summed over the voices, and since
    /// when each voice has had its control register as it is.
    combined: u64,
    ring: u64,
    sync: u64,
    since: [u64; 3],
    own_time: bool,
    gates: u64,
    multiplex: u64,
    frame: u64,
    slots: u32,
    slot_sum: u64,
    frames: u64,
    bucket: u64,
    bucket_count: u64,
    peak_ms: u64,
    busy: u64,
    busy_most: u64,
    calls: u64,
    freqs: [Vec<u16>; 3],
    gate_changes: [u8; 3],
    states: HashSet<u64>,
    new_until: u64,
    last: u64,
}

impl Activity {
    /// clock: the machine's; video: its frame, in cycles; call: the player's call; data: the
    /// bytes of its program.
    /// own_time: the tune runs its own code in its own time (RSID), so that its "calls" are only
    /// the recording's frames.
    pub fn new(clock: u32, video: u64, call: u64, data: usize, own_time: bool) -> Activity {
        Activity {
            clock: clock as f64, video: video.max(1), call: call.max(1), data, regs: [0; 25],
            writes: 0, volume: 0, test: 0, flips: 0, envelope: 0, combined: 0, ring: 0, sync: 0, since: [0; 3], own_time, gates: 0, multiplex: 0,
            frame: u64::MAX, slots: 0, slot_sum: 0, frames: 0, bucket: u64::MAX, bucket_count: 0, peak_ms: 0,
            busy: 0, busy_most: 0, calls: 0, freqs: Default::default(), gate_changes: [0; 3], states: HashSet::new(), new_until: 0, last: 0,
        }
    }

    fn end_frame(&mut self) {
        if self.frame == u64::MAX {
            return;
        }
        self.slot_sum += self.slots.count_ones() as u64;
        self.frames += 1;
        for voice in 0..3 {
            // Three pitches or more in one frame with the gate on: one voice playing several.
            if self.freqs[voice].len() >= 3 {
                self.multiplex += 1;
            }
            self.freqs[voice].clear();
            if self.gate_changes[voice] >= 2 {
                self.gates += 1;
            }
            self.gate_changes[voice] = 0;
        }
    }

    /// The cycles a control register's value had each feature on for, if its gate was on: more
    /// than one waveform, ring modulation with the triangle (the only one it changes), hard sync
    /// with a waveform.
    fn features(control: u8, cycles: u64) -> [u64; 3] {
        if control & 1 == 0 {
            return [0; 3];
        }
        let waves = control >> 4;
        [
            if waves.count_ones() > 1 { cycles } else { 0 },
            if control & 0x14 == 0x14 { cycles } else { 0 },
            if control & 2 != 0 && waves != 0 { cycles } else { 0 },
        ]
    }

    pub fn call(&mut self, began: u64, writes: impl Iterator<Item = (u64, u8, u8)>, busy: u64) {
        self.calls += 1;
        self.busy += busy;
        self.busy_most = self.busy_most.max(busy);
        let ms = (self.clock / 1000.0) as u64;
        for (cycle, addr, val) in writes {
            let a = addr as usize;
            if a > 24 {
                continue;
            }
            self.writes += 1;
            self.last = self.last.max(cycle);
            let frame = cycle / self.video;
            if frame != self.frame {
                self.end_frame();
                self.frame = frame;
                self.slots = 0;
            }
            self.slots |= 1 << ((cycle % self.video) * 32 / self.video);
            let bucket = cycle / ms.max(1);
            if bucket != self.bucket {
                self.bucket = bucket;
                self.bucket_count = 0;
            }
            self.bucket_count += 1;
            self.peak_ms = self.peak_ms.max(self.bucket_count);
            let old = self.regs[a];
            let voice = a / 7;
            let gate = a < 21 && self.regs[voice * 7 + 4] & 1 != 0;
            match a {
                24 => {
                    if (old ^ val) & 0x0F != 0 {
                        self.volume += 1;
                    }
                }
                21..=23 => {}
                _ => match a % 7 {
                    0 | 1 if gate => {
                        let at = voice * 7;
                        let freq = if a % 7 == 0 { (self.regs[at + 1] as u16) << 8 | val as u16 } else { (val as u16) << 8 | self.regs[at] as u16 };
                        if !self.freqs[voice].contains(&freq) {
                            self.freqs[voice].push(freq);
                        }
                    }
                    4 => {
                        if val & 8 != 0 && old & 8 == 0 {
                            self.test += 1;
                        }
                        if old & 1 != 0 && val & 1 != 0 && (old ^ val) & 0xF0 != 0 {
                            self.flips += 1;
                        }
                        if (old ^ val) & 1 != 0 {
                            self.gate_changes[voice] = self.gate_changes[voice].saturating_add(1);
                        }
                        let [combined, ring, sync] = Self::features(old, cycle - self.since[voice].min(cycle));
                        (self.combined, self.ring, self.sync) = (self.combined + combined, self.ring + ring, self.sync + sync);
                        self.since[voice] = cycle;
                    }
                    5 | 6 if gate && old != val => self.envelope += 1,
                    _ => {}
                },
            }
            self.regs[a] = val;
        }
        let state = self.regs.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        if self.states.insert(state) {
            self.new_until = began;
        }
    }

    /// The figures over the recording up to cycle `end`, as the Chip activity card shows them: rates
    /// are a second.
    pub fn figures(&self, end: u64) -> Figures {
        let seconds = (end as f64 / self.clock).max(0.001);
        let rate = |n: u64| n as f64 / seconds;
        // The share of the voices' time, up to the end.
        let mut feature = [self.combined, self.ring, self.sync];
        for voice in 0..3 {
            let now = Self::features(self.regs[voice * 7 + 4], end.saturating_sub(self.since[voice]));
            for (sum, add) in feature.iter_mut().zip(now) {
                *sum += add;
            }
        }
        let share = |n: u64| n as f64 / (3.0 * end.max(1) as f64);
        Figures {
            seconds,
            speed: self.video as f64 / self.call as f64,
            writes: rate(self.writes),
            volume: rate(self.volume),
            test: rate(self.test),
            flips: rate(self.flips),
            envelope: rate(self.envelope),
            gates: rate(self.gates),
            multiplex: rate(self.multiplex),
            combined: share(feature[0]),
            ring: share(feature[1]),
            sync: share(feature[2]),
            own_time: self.own_time,
            slots: if self.frames > 0 { self.slot_sum as f64 / self.frames as f64 } else { 0.0 },
            peak_ms: self.peak_ms as f64,
            cpu: self.busy as f64 / self.calls.max(1) as f64 / self.call as f64,
            cpu_most: self.busy_most as f64 / self.call as f64,
            states: self.states.len(),
            new_until: self.new_until as f64 / self.clock,
            data: self.data,
        }
    }

    /// {"seconds", "speed", ..., "states", "newUntil", "data"}: [Activity::figures] for the page.
    pub fn json(&self, end: u64) -> String {
        let f = self.figures(end);
        format!(
            "{{\"seconds\":{:.1},\"speed\":{:.2},\"writes\":{:.1},\"volume\":{:.1},\"test\":{:.1},\"flips\":{:.1},\"envelope\":{:.1},\"gates\":{:.1},\"multiplex\":{:.1},\"combined\":{:.4},\"ring\":{:.4},\"sync\":{:.4},\"ownTime\":{},\"slots\":{:.2},\"peakMs\":{},\"cpu\":{:.3},\"cpuMost\":{:.3},\"states\":{},\"newUntil\":{:.1},\"data\":{}}}",
            f.seconds, f.speed, f.writes, f.volume, f.test, f.flips, f.envelope, f.gates, f.multiplex, f.combined, f.ring, f.sync, f.own_time,
            f.slots, f.peak_ms, f.cpu, f.cpu_most, f.states, f.new_until, f.data,
        )
    }

    /// States per byte as the card counts it: the different states the calls end with, per call
    /// a frame, for each byte of the program, and 0 under 500 of them or with no program.
    pub fn per_byte(f: &Figures) -> f64 {
        let states = f.states as f64 / f.speed.max(1.0);
        if f.data > 0 && states >= 500.0 { states / f.data as f64 } else { 0.0 }
    }
}

/// What [Activity::figures] gives.
pub struct Figures {
    pub seconds: f64,
    pub speed: f64,
    pub writes: f64,
    pub volume: f64,
    pub test: f64,
    pub flips: f64,
    pub envelope: f64,
    pub gates: f64,
    pub multiplex: f64,
    pub combined: f64,
    pub ring: f64,
    pub sync: f64,
    /// combined, ring and sync: the share of the voices' time with it on and the gate on.
    pub own_time: bool,
    pub slots: f64,
    pub peak_ms: f64,
    pub cpu: f64,
    pub cpu_most: f64,
    pub states: usize,
    pub new_until: f64,
    pub data: usize,
}
