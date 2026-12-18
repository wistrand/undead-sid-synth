//! The chip's state at fixed cycles, to play from the middle of a recording exactly, and
//! what the page draws of the chip in between.

use sid_core::{ChipModel, SidRunner, PAL_FRAME_CYCLES};

/// Cycles from one display point to the next: a quarter of a PAL frame, 5 ms.
pub const POINT: u64 = PAL_FRAME_CYCLES / 4;
/// Cycles from one saved state to the next, a tenth of a second: a jump has to play that
/// much at most before it is where it goes.
pub const INTERVAL: u64 = POINT * 20;
/// The output is looked at this often for its peaks. Divides [POINT].
const LOOK: u64 = 78;
/// Any rate: no sample is rendered here.
const RATE: u32 = 48_000;

pub struct States {
    runner: SidRunner,
    /// Bytes of one saved state.
    pub size: usize,
    /// What the last run made.
    pub blobs: Vec<u8>,
    pub points: Vec<u8>,
}

impl States {
    /// `clock`: that of the machine the recording was made on.
    pub fn new(model: ChipModel, clock: u32) -> States {
        let runner = SidRunner::with_clock(model, RATE, clock);
        let size = runner.snapshot().len();
        States { runner, size, blobs: Vec::new(), points: Vec::new() }
    }

    /// `writes`: eight bytes each, as the recorder's words. Runs whole points only, so the
    /// rest waits for the next call.
    pub fn run(&mut self, writes: &[u8], end: u64) {
        self.blobs.clear();
        self.points.clear();
        for write in writes.chunks_exact(8) {
            let cycle = u32::from_le_bytes([write[0], write[1], write[2], write[3]]);
            self.runner.enqueue(cycle as u64, write[4], write[5]);
        }
        while self.runner.cycle() + POINT <= end {
            if self.runner.cycle() % INTERVAL == 0 {
                self.blobs.extend(self.runner.snapshot());
            }
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for _ in 0..POINT / LOOK {
                self.runner.advance_to_cycle(self.runner.cycle() + LOOK);
                let output = self.runner.sid().output();
                (low, high) = (low.min(output), high.max(output));
            }
            let byte = |level: f32| (level * 127.0).round().clamp(-127.0, 127.0) as i8 as u8;
            let chip = self.runner.sid();
            self.points.extend([chip.envelope(0), chip.envelope(1), chip.envelope(2), byte(low), byte(high)]);
        }
    }
}
