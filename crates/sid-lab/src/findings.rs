//! What a tune's register writes alone say about it: whether its filter is ever heard, what
//! its voices do, how its player goes about it. Counted while the recording is made and told
//! as sentences, each with the cycle to look at where there is one, and as plain figures.
//!
//! Nothing here knows of the lab page: it takes writes and calls, so that it can be used
//! on a whole collection as well.

/// How close before a note a hard restart's preparation lies, in calls of the player.
const RESTART_CALLS: u64 = 3;
/// Volume changes in one call from which on they are taken for sampled sound, and from
/// which on a single such call is enough: a few changes now and then are a player's own.
const SAMPLE_CHANGES: u32 = 4;
const SAMPLE_SURE: u32 = 16;
/// Writes a second to the voices' registers from which on they are taken for sampled sound.
/// A player called eight times a frame that writes every one of them each time makes 8,400.
const VOICE_SAMPLE_RATE: f64 = 12_000.0;
/// How long a release takes at each of its sixteen settings, in milliseconds (the chip's data sheet).
const RELEASE_MS: [u64; 16] = [6, 24, 48, 72, 114, 168, 204, 240, 300, 750, 1500, 2400, 3000, 9000, 15000, 24000];

/// How long a voice is taken to be heard after its gate went off, in cycles: a release falls
/// fast at first and is faint for most of its time, so a third of it is counted, and less
/// from a low sustain. An estimate: the level of the envelope is not known here.
fn fade(envelope: u8, clock: u64) -> u64 {
    RELEASE_MS[(envelope & 15) as usize] * clock / 1000 * (envelope >> 4) as u64 / 15 / 3
}

#[derive(Default)]
struct Voice {
    notes: u32,
    sounding: u32,
    /// The waveform nibbles it sounded with, a bit for each of the sixteen.
    waves: u16,
    noise: Option<u64>,
    combined: Option<u64>,
    ring: Option<u64>,
    sync: Option<u64>,
    test: Option<u64>,
    pulses: Vec<bool>,
    pulse_values: u32,
    last_release_zero: Option<u64>,
    last_test: Option<u64>,
    restarts_envelope: u32,
    restarts_test: u32,
    /// With the gate off: the cycle its release has run out by. Many players gate a note for
    /// one call and let it sound in its release.
    fading_until: u64,
}

pub struct Findings {
    own_time: bool,
    /// Whether anything but zero was ever written to the filter's registers or its outputs.
    filter_set: bool,
    /// Writes to the three voices' registers.
    voice_writes: u64,
    clock: u32,
    call_cycles: u32,
    video_cycles: u32,
    calls: u32,
    writes: u32,
    same: u32,
    registers: [u8; 25],
    written: [bool; 25],
    first_note: Option<u64>,
    voices: [Voice; 3],
    filter_writes: u32,
    routed_calls: u32,
    mode_calls: u32,
    heard_calls: u32,
    first_heard: Option<u64>,
    cutoffs: Vec<bool>,
    cutoff_values: u32,
    cutoff_low: u16,
    cutoff_high: u16,
    idle_cutoff_moves: u32,
    routed: u8,
    modes: u8,
    resonances: u16,
    three_off: Option<u64>,
    volumes: u16,
    sample_calls: u32,
    first_sample: Option<u64>,
    most_changes: u32,
    busy: u64,
    busiest: u64,
    busiest_at: u64,
}

fn at(cycle: Option<u64>) -> String {
    cycle.map_or("-1".to_string(), |cycle| cycle.to_string())
}

/// A share in percent as it is said: none of the calls is not "0 %" of them.
fn percent(share: f64) -> String {
    if share > 0.0 && share < 1.0 {
        "under 1 %".to_string()
    } else {
        format!("{share:.0} %")
    }
}

fn waveform(nibble: u8) -> String {
    let names = [(8, "noise"), (4, "pulse"), (2, "sawtooth"), (1, "triangle")];
    names.iter().filter(|(bit, _)| nibble & bit != 0).map(|(_, name)| *name).collect::<Vec<_>>().join("+")
}

impl Findings {
    /// call_cycles: between two calls of the player. video_cycles: in a frame of
    /// the machine's picture, for telling a player that is called several times a frame.
    /// own_time: the tune runs its own code in its own time (RSID), so that a "call" is only
    /// the step it is looked at in.
    pub fn new(clock: u32, call_cycles: u32, video_cycles: u32, own_time: bool) -> Findings {
        Findings {
            own_time,
            filter_set: false,
            voice_writes: 0,
            clock,
            call_cycles: call_cycles.max(1),
            video_cycles: video_cycles.max(1),
            calls: 0,
            writes: 0,
            same: 0,
            registers: [0; 25],
            written: [false; 25],
            first_note: None,
            voices: Default::default(),
            filter_writes: 0,
            routed_calls: 0,
            mode_calls: 0,
            heard_calls: 0,
            first_heard: None,
            cutoffs: vec![false; 2048],
            cutoff_values: 0,
            cutoff_low: u16::MAX,
            cutoff_high: 0,
            idle_cutoff_moves: 0,
            routed: 0,
            modes: 0,
            resonances: 0,
            three_off: None,
            volumes: 0,
            sample_calls: 0,
            first_sample: None,
            most_changes: 0,
            busy: 0,
            busiest: 0,
            busiest_at: 0,
        }
    }

    fn filter_heard(&self) -> bool {
        self.registers[23] & 7 != 0 && self.registers[24] & 0x70 != 0
    }

    fn cutoff(&self) -> u16 {
        (self.registers[22] as u16) << 3 | (self.registers[21] & 7) as u16
    }

    /// One call of the player: the cycle it began at, its writes as (cycle, register,
    /// value) in order, and the CPU cycles its code took (0 if not known).
    pub fn call(&mut self, began: u64, writes: impl Iterator<Item = (u64, u8, u8)>, busy: u64) {
        let window = RESTART_CALLS * self.call_cycles as u64;
        let mut changes = 0u32;
        let clock = self.clock as u64;
        // Notes of this call that began soon after the sustain and release were zeroed.
        let mut zeroed = [0u32; 3];
        let mut struck = [false; 3];
        for (cycle, register, value) in writes {
            let Some(&old) = self.registers.get(register as usize) else { continue };
            let index = register as usize;
            self.writes += 1;
            if self.written[index] && old == value {
                self.same += 1;
            }
            self.written[index] = true;
            if (21..=23).contains(&register) {
                self.filter_writes += 1;
                self.filter_set |= value != 0;
            }
            self.filter_set |= register == 24 && value & 0x70 != 0;
            let cutoff = self.cutoff();
            self.registers[index] = value;
            if (21..=22).contains(&register) && self.cutoff() != cutoff && !self.filter_heard() {
                self.idle_cutoff_moves += 1;
            }
            if register < 21 {
                self.voice_writes += 1;
                let voice = &mut self.voices[index / 7];
                match index % 7 {
                    4 => {
                        if value & 1 != 0 && old & 1 == 0 {
                            voice.notes += 1;
                            struck[index / 7] = true;
                            self.first_note.get_or_insert(cycle);
                            // Prepared in an earlier call: an instrument whose own sustain and
                            // release are zero sets them in the call of its note.
                            let near = |then: Option<u64>| then.is_some_and(|then| then < began && cycle - then <= window);
                            zeroed[index / 7] += near(voice.last_release_zero) as u32;
                            voice.restarts_test += near(voice.last_test) as u32;
                        }
                        if value & 1 == 0 && old & 1 != 0 {
                            // From a sustain of zero there is nothing left to release.
                            voice.fading_until = cycle + fade(self.registers[index - index % 7 + 6], clock);
                        }
                        if value & 8 != 0 {
                            voice.test.get_or_insert(cycle);
                            voice.last_test = Some(cycle);
                        }
                    }
                    6 => {
                        if value == 0 {
                            voice.last_release_zero = Some(cycle);
                        }
                        // A release that is changed on its way goes on at the new speed.
                        if cycle < voice.fading_until {
                            voice.fading_until = voice.fading_until.min(cycle + fade(value, clock).max(fade(value | 0xF0, clock) / 15));
                        }
                    }
                    _ => {}
                }
            } else if register == 24 {
                changes += ((value ^ old) & 0x0F != 0) as u32;
                self.volumes |= 1 << (value & 0x0F);
                if value & 0x80 != 0 {
                    self.three_off.get_or_insert(cycle);
                }
            }
        }
        self.calls += 1;
        for (number, voice) in self.voices.iter_mut().enumerate() {
            // A hard restart gives the note its own envelope again; zero that stays is the instrument's.
            if self.registers[number * 7 + 6] != 0 {
                voice.restarts_envelope += zeroed[number];
            }
            // Zeroed in the call of a note: that note's own envelope, not a preparation.
            if struck[number] && voice.last_release_zero.is_some_and(|then| then >= began) {
                voice.last_release_zero = None;
            }
            let control = self.registers[number * 7 + 4];
            // Sounding as far as the registers tell: gate on or the release not run out yet, a
            // waveform, the oscillator not held. The level of the envelope is not known here.
            if (control & 1 == 0 && began >= voice.fading_until) || control & 0xF0 == 0 || control & 8 != 0 {
                continue;
            }
            voice.sounding += 1;
            voice.waves |= 1 << (control >> 4);
            if control & 0x80 != 0 {
                voice.noise.get_or_insert(began);
            }
            if (control >> 4).count_ones() > 1 {
                voice.combined.get_or_insert(began);
            }
            if control & 4 != 0 {
                voice.ring.get_or_insert(began);
            }
            if control & 2 != 0 {
                voice.sync.get_or_insert(began);
            }
            if control & 0x40 != 0 {
                let width = (self.registers[number * 7 + 2] as usize | (self.registers[number * 7 + 3] as usize & 15) << 8) & 4095;
                if voice.pulses.is_empty() {
                    voice.pulses = vec![false; 4096];
                }
                voice.pulse_values += !voice.pulses[width] as u32;
                voice.pulses[width] = true;
            }
        }
        let (routed, mode) = (self.registers[23] & 7, self.registers[24] & 0x70);
        self.routed_calls += (routed != 0) as u32;
        self.mode_calls += (mode != 0) as u32;
        if self.filter_heard() {
            self.heard_calls += 1;
            self.first_heard.get_or_insert(began);
            self.routed |= routed;
            self.modes |= mode;
            self.resonances |= 1 << (self.registers[23] >> 4);
            let cutoff = self.cutoff();
            self.cutoff_values += !self.cutoffs[cutoff as usize] as u32;
            self.cutoffs[cutoff as usize] = true;
            self.cutoff_low = self.cutoff_low.min(cutoff);
            self.cutoff_high = self.cutoff_high.max(cutoff);
        }
        self.most_changes = self.most_changes.max(changes);
        if changes >= SAMPLE_CHANGES {
            self.sample_calls += 1;
            self.first_sample.get_or_insert(began);
        }
        self.busy += busy;
        if busy > self.busiest {
            (self.busiest, self.busiest_at) = (busy, began);
        }
    }

    /// {"facts": {figures}, "findings": [{"key", "voice", "text", "at"}]}: "at" is a cycle to
    /// look at or -1, "voice" the voice a finding is about, from 0, or -1.
    pub fn json(&self) -> String {
        let mut told: Vec<(&str, String, Option<u64>)> = Vec::new();
        // How many findings there were when each voice's began, to say which voice one is about.
        let mut starts = [usize::MAX; 4];
        let calls = self.calls.max(1) as f64;
        let share = |part: u32| part as f64 * 100.0 / calls;
        let rate = self.clock as f64 / self.call_cycles as f64;
        let per_frame = (self.video_cycles as f64 / self.call_cycles as f64).round() as u32;

        // The player.
        // Only where it is a whole number of times: a timer of the tune's own gives any rate.
        let exact = self.video_cycles as f64 / self.call_cycles as f64;
        let per_frame = if (exact - per_frame as f64).abs() < 0.03 { per_frame } else { 1 };
        if self.own_time {
            told.push(("player.own_time", "The tune runs its own code in its own time, with no player that is called at a set rate.".to_string(), None));
        } else {
            let times = if per_frame >= 2 { format!(", {per_frame} times for each frame of the picture") } else { String::new() };
            told.push(("player.rate", format!("The player is called {rate:.0} times a second{times}."), None));
        }
        let whole = self.call_cycles as f64;
        if self.own_time && self.busy as f64 / calls / whole > 0.995 {
            told.push(("player.cpu", "It keeps the processor busy all the time.".to_string(), None));
        } else if self.busy > 0 {
            told.push((
                "player.cpu",
                if self.busiest as f64 > whole {
                    // A call may run past the next one's time: a share of over 100 % says that badly.
                    format!("Its code takes {:.1} % of the processor's time on average; its longest call runs for {:.1} times the time between two calls.", self.busy as f64 * 100.0 / calls / whole, self.busiest as f64 / whole)
                } else {
                    format!("Its code takes {:.1} % of the processor's time on average and {:.1} % in its busiest call.", self.busy as f64 * 100.0 / calls / whole, self.busiest as f64 * 100.0 / whole)
                },
                Some(self.busiest_at),
            ));
        }
        if self.writes > 0 {
            told.push((
                "player.writes",
                format!("It makes about {:.0} register writes {}; {:.0} % of them put in the value that was there already.", self.writes as f64 / calls, if self.own_time { "in a frame" } else { "in a call" }, self.same as f64 * 100.0 / self.writes as f64),
                None,
            ));
        }
        if let Some(first) = self.first_note.filter(|first| *first > self.clock as u64) {
            told.push(("player.lead", format!("The first note starts {:.1} s in.", first as f64 / self.clock as f64), Some(first)));
        }

        // Sound made by writing the voices' registers at the rate of a sample. What is read
        // as notes and waveforms below is then that stream, not a tune's notes.
        let seconds = (calls * self.call_cycles as f64 / self.clock as f64).max(0.02);
        let voice_rate = self.voice_writes as f64 / seconds;
        let voice_samples = voice_rate >= VOICE_SAMPLE_RATE;
        if voice_samples {
            told.push(("player.voice_samples", format!("The voices' registers are written about {:.0} times a second, the rate of sampled sound: the notes and waveforms told here are a reading of that stream.", (voice_rate / 1000.0).round() * 1000.0), None));
        }

        // The voices.
        for (number, voice) in self.voices.iter().enumerate() {
            starts[number] = told.len();
            let name = number + 1;
            let source = [3, 1, 2][number];
            if voice.sounding == 0 {
                told.push(("voice.silent", format!("Voice {name} never sounds: its gate is never on with a waveform."), None));
                continue;
            }
            let waves: Vec<String> = (1..16u8).filter(|nibble| voice.waves >> nibble & 1 != 0).map(waveform).collect();
            told.push(("voice.waves", format!("Voice {name} plays {} {} with {}.", voice.notes, if voice.notes == 1 { "note" } else { "notes" }, waves.join(", ")), None));
            if let Some(cycle) = voice.combined {
                told.push(("voice.combined", format!("Voice {name} uses combined waveforms, which the two chip models play differently."), Some(cycle)));
            }
            if voice.pulse_values > 8 {
                told.push(("voice.pulse", format!("Voice {name} moves its pulse width over {} values.", voice.pulse_values), None));
            }
            if let Some(cycle) = voice.ring {
                told.push(("voice.ring", format!("Voice {name} is ring modulated by voice {source}."), Some(cycle)));
            }
            if let Some(cycle) = voice.sync {
                told.push(("voice.sync", format!("Voice {name} is synchronized to voice {source}."), Some(cycle)));
            }
            if voice.notes >= 8 && voice.restarts_envelope * 2 > voice.notes {
                told.push((
                    "voice.restart",
                    format!("Voice {name} prepares its notes with a hard restart: {} of {} begin within {RESTART_CALLS} calls of the sustain and release being set to zero for it.", voice.restarts_envelope, voice.notes),
                    None,
                ));
            } else if voice.notes >= 8 && voice.restarts_test * 2 > voice.notes {
                told.push((
                    "voice.restart",
                    format!("Voice {name} prepares its notes with the test bit: {} of {} begin within {RESTART_CALLS} calls of it being set.", voice.restarts_test, voice.notes),
                    voice.test,
                ));
            }
        }

        // The filter.
        starts[3] = told.len();
        if self.heard_calls == 0 {
            let why = match (self.routed_calls, self.mode_calls) {
                (0, 0) => "no voice is ever sent through it and none of its outputs is ever switched on",
                (0, _) => "no voice is ever sent through it",
                (_, 0) => "none of its outputs is ever switched on",
                _ => "a voice is never sent through it while one of its outputs is on",
            };
            let text = if self.filter_writes == 0 {
                "The filter is not used: its registers are never written.".to_string()
            } else if !self.filter_set {
                format!("The filter is not used: its registers are written {} {}, always with zero.", self.filter_writes, if self.filter_writes == 1 { "time" } else { "times" })
            } else if self.idle_cutoff_moves > 1 {
                format!("The filter is never heard: its cutoff is moved {} times, but {why}.", self.idle_cutoff_moves)
            } else {
                format!("The filter is never heard: its registers are written {} times, but {why}.", self.filter_writes)
            };
            told.push(("filter.unheard", text, None));
        } else {
            let modes: Vec<&str> = [(0x10, "low-pass"), (0x20, "band-pass"), (0x40, "high-pass")].iter().filter(|(bit, _)| self.modes & bit != 0).map(|(_, name)| *name).collect();
            let voices: Vec<String> = (0..3).filter(|voice| self.routed >> voice & 1 != 0).map(|voice| (voice + 1).to_string()).collect();
            let cutoff = if self.cutoff_values > 1 {
                format!("the cutoff moves over {} values from {} to {} of 2047", self.cutoff_values, self.cutoff_low, self.cutoff_high)
            } else {
                format!("the cutoff stays at {} of 2047", self.cutoff_low)
            };
            told.push((
                "filter.heard",
                format!("The filter is heard in {} of the calls: {}, on voice {}; {cutoff}.", percent(share(self.heard_calls)), modes.join(" and "), voices.join(" and ")),
                self.first_heard,
            ));
        }
        if let Some(cycle) = self.three_off {
            told.push(("filter.three_off", "Voice 3 is cut from the sound at times, by bit 7 of $D418.".to_string(), Some(cycle)));
        }

        // The volume register.
        let sampled = self.most_changes >= SAMPLE_SURE || self.sample_calls as f64 >= calls * 0.02;
        if self.sample_calls > 0 && sampled {
            told.push((
                "volume.samples",
                format!("Sampled sound is played through the volume register in {} of the calls, with up to {} volume changes in one.", percent(share(self.sample_calls)), self.most_changes),
                self.first_sample,
            ));
        } else if self.volumes.count_ones() >= 6 {
            told.push(("volume.fades", format!("The volume is faded: {} of its 16 steps are used.", self.volumes.count_ones()), None));
        }

        let voices: Vec<String> = self
            .voices
            .iter()
            .map(|voice| {
                let (restarts, by) = if voice.notes >= 8 && voice.restarts_envelope * 2 > voice.notes {
                    (voice.restarts_envelope, "envelope")
                } else if voice.notes >= 8 && voice.restarts_test * 2 > voice.notes {
                    (voice.restarts_test, "test")
                } else {
                    (0, "")
                };
                format!(
                    "{{\"notes\":{},\"sounding\":{},\"waves\":{},\"pulseValues\":{},\"ring\":{},\"sync\":{},\"combined\":{},\"restarts\":{restarts},\"restartBy\":\"{by}\"}}",
                    voice.notes,
                    voice.sounding,
                    voice.waves,
                    voice.pulse_values,
                    at(voice.ring),
                    at(voice.sync),
                    at(voice.combined),
                )
            })
            .collect();
        let facts = format!(
            "\"calls\":{},\"voiceSamples\":{voice_samples},\"voiceRate\":{voice_rate:.0},\"ownTime\":{},\"rate\":{rate:.2},\"perFrame\":{per_frame},\"callCycles\":{},\"writes\":{},\"same\":{},\"busy\":{},\"busiest\":{},\"busiestAt\":{},\"firstNote\":{},\"voices\":[{}],\"filter\":{{\"writes\":{},\"set\":{},\"routedCalls\":{},\"modeCalls\":{},\"heardCalls\":{},\"firstHeard\":{},\"modes\":{},\"voices\":{},\"cutoffValues\":{},\"cutoffLow\":{},\"cutoffHigh\":{},\"idleMoves\":{},\"threeOff\":{}}},\"volume\":{{\"steps\":{},\"sampled\":{sampled},\"sampleCalls\":{},\"firstSample\":{},\"mostChanges\":{}}}",
            self.calls,
            self.own_time,
            self.call_cycles,
            self.writes,
            self.same,
            self.busy,
            self.busiest,
            self.busiest_at,
            at(self.first_note),
            voices.join(","),
            self.filter_writes,
            self.filter_set,
            self.routed_calls,
            self.mode_calls,
            self.heard_calls,
            at(self.first_heard),
            self.modes >> 4,
            self.routed,
            self.cutoff_values,
            if self.heard_calls > 0 { self.cutoff_low } else { 0 },
            self.cutoff_high,
            self.idle_cutoff_moves,
            at(self.three_off),
            self.volumes,
            self.sample_calls,
            at(self.first_sample),
            self.most_changes,
        );
        let list: Vec<String> = told
            .iter()
            .enumerate()
            .map(|(index, (key, text, cycle))| {
                let voice = (0..3).find(|voice| index >= starts[*voice] && index < starts[*voice + 1]).map_or(-1, |voice| voice as i32);
                format!("{{\"key\":\"{key}\",\"voice\":{voice},\"text\":{},\"at\":{}}}", crate::notes::quoted(text), at(*cycle))
            })
            .collect();
        format!("{{\"facts\":{{{facts}}},\"findings\":[{}]}}", list.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player that writes the filter's registers in every call but routes no voice says so,
    /// and a voice that is never gated is told as silent.
    #[test]
    fn a_filter_that_is_written_but_never_heard_is_told() {
        let mut findings = Findings::new(985_248, 19_656, 19_656, false);
        for call in 0..100u64 {
            let began = call * 19_656;
            let writes = [(began + 10, 22u8, (call % 50) as u8), (began + 20, 23, 0x00), (began + 30, 24, 0x0F), (began + 40, 0, 0x51), (began + 41, 1, 0x07), (began + 50, 4, if call % 10 < 8 { 0x41 } else { 0x40 })];
            findings.call(began, writes.into_iter(), 400);
        }
        let text = findings.json();
        assert!(text.contains("\"key\":\"filter.unheard\""), "{text}");
        assert!(text.contains("no voice is ever sent through it"), "{text}");
        assert!(text.contains("Voice 2 never sounds"), "{text}");
        assert!(text.contains("Voice 1 plays 10 notes with pulse."), "{text}");
        assert!(!text.contains("filter.heard"), "{text}");
    }
}
