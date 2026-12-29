//! The audio component: one event input bus, one stereo output bus.
//!
//! `process` never allocates, locks or touches files. The instrument is built in
//! `setupProcessing`, which the host calls off the audio thread.

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use sid_params::chips::Chips;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{uid, Class, ComPtr, ComRef};

use crate::controller::Controller;
use crate::params::{self, Settings};
use crate::state;
use crate::util::copy_wstring;

/// Samples rendered per instrument call, on the stack.
const CHUNK: usize = 256;
/// Parameter queues read per block: one for every parameter and a few to spare, so none
/// is dropped. It was a plain 64, which the 65th parameter outgrew on 2026-12-27: a host
/// that sent every parameter in one block had its last queue ignored.
const MAX_QUEUES: usize = sid_params::params::COUNT + 8;

struct Engine {
    settings: Settings,
    /// Set when `settings` changed and the instrument has not been told yet.
    dirty: bool,
    /// The `Processor::loads` count this engine has taken its settings from.
    loads_seen: u32,
    /// The chips, up to four of them played as one instrument.
    instrument: Option<Box<Chips>>,
    /// The register program in use, and the write of `Processor::program` it came with.
    program: Option<sid_instrument::Program>,
    program_seen: u32,
    /// The instrument's sample rate, and a captured note taken out of it that the maker
    /// has had no room for yet (crate::grains).
    rate: u32,
    retired: *mut sid_params::grains::Source,
    /// Where rendered samples are copied for the editor's monitor. Write-only here.
    #[cfg(feature = "gui")]
    monitor: std::sync::Arc<sid_editor::monitor::Monitor>,
    /// The on-screen keyboard keys already played, one bit per note.
    #[cfg(feature = "gui")]
    keys_seen: [u64; 2],
}

impl Drop for Engine {
    fn drop(&mut self) {
        if !self.retired.is_null() {
            // SAFETY: from Box::into_raw in `play`, and given to nobody since.
            drop(unsafe { Box::from_raw(self.retired) });
        }
    }
}

impl Engine {
    /// Brings the instrument up to the settings. Before a note as well as before sound:
    /// the chip count and the patch decide which voices can take one.
    fn settle(&mut self) {
        let Some(instrument) = self.instrument.as_deref_mut() else {
            return;
        };
        if self.dirty {
            // Settings are rebuilt from the parameters, which know no program.
            self.settings.patch.program = self.program;
            instrument.set_count(self.settings.chips);
            instrument.set_spread(self.settings.spread);
            instrument.set_model(self.settings.model);
            instrument.set_level(self.settings.level);
            instrument.set_tight(self.settings.tight);
            instrument.set_patch(&self.settings.patch);
            instrument.set_pitch_bend(self.settings.bend);
            instrument.set_grains(&self.settings.grains, &self.settings.patch, self.settings.level, sid_params::player::bend_cents(&self.settings));
            self.dirty = false;
        }
    }

    /// Plays what changed on the editor's keyboard since the last block. Like a live
    /// player, it lands on block boundaries.
    #[cfg(feature = "gui")]
    fn apply_keys(&mut self) {
        self.settle();
        let keys = self.monitor.keys();
        let legato = self.settings.legato;
        let Some(instrument) = self.instrument.as_deref_mut() else {
            return;
        };
        for (word, (now, seen)) in keys.iter().zip(self.keys_seen.iter_mut()).enumerate() {
            let mut changed = *now ^ *seen;
            while changed != 0 {
                let bit = changed.trailing_zeros();
                changed &= changed - 1;
                let note = (word * 64 + bit as usize) as u8;
                if *now >> bit & 1 == 1 {
                    sid_params::player::note_on(instrument, note, legato);
                } else {
                    instrument.note_off(note);
                }
            }
            *seen = *now;
        }
    }

    /// Renders `count` samples into every non-null channel, starting at `from`: left into
    /// the first, right into the second, and their mean into any further one or into a
    /// single one. Advances
    /// the instrument even with no channels, so its state does not depend on which calls
    /// carried buffers.
    unsafe fn render(&mut self, channels: &[*mut Sample32], from: usize, count: usize) {
        let (mut left, mut right, mut mean) = ([0.0f32; CHUNK], [0.0f32; CHUNK], [0.0f32; CHUNK]);
        let mut done = 0;
        while done < count {
            let n = (count - done).min(CHUNK);
            let (left, right, mean) = (&mut left[..n], &mut right[..n], &mut mean[..n]);
            self.settle();
            match self.instrument.as_deref_mut() {
                Some(instrument) => {
                    instrument.render(left, right);
                }
                None => {
                    left.fill(0.0);
                    right.fill(0.0);
                }
            }
            // A tune the editor's PLAY button plays, rendered by the editor: only while
            // its window is open and the user asked for it.
            #[cfg(feature = "gui")]
            self.monitor.preview_mix(left, right);
            for (sample, (l, r)) in mean.iter_mut().zip(left.iter().zip(right.iter())) {
                *sample = (l + r) * 0.5;
            }
            #[cfg(feature = "gui")]
            if let Some(instrument) = self.instrument.as_deref() {
                self.monitor.push(mean, instrument.envelopes(), instrument.notes());
                self.monitor.push_chips(&instrument.registers().map(|(registers, envelopes)| sid_editor::monitor::Chip { registers, envelopes }));
                self.monitor.push_grains(&instrument.grain_view());
            }
            for (index, channel) in channels.iter().enumerate() {
                if !channel.is_null() {
                    // A host that gives one channel gets both sides in it.
                    let block: &[f32] = match index {
                        0 if channels.len() > 1 => left,
                        1 => right,
                        _ => mean,
                    };
                    slice::from_raw_parts_mut(channel.add(from + done), n).copy_from_slice(block);
                }
            }
            done += n;
        }
    }

    fn apply_event(&mut self, event: &Event) {
        self.settle();
        let legato = self.settings.legato;
        let Some(instrument) = self.instrument.as_deref_mut() else {
            return;
        };
        let kind = event.r#type as Event_::EventTypes;
        if kind == Event_::EventTypes_::kNoteOnEvent {
            // SAFETY: the type tag says which union member the host wrote.
            let note = unsafe { event.__field0.noteOn };
            let pitch = note.pitch.clamp(0, 127) as u8;
            if note.velocity > 0.0 {
                sid_params::player::note_on_velocity(instrument, pitch, legato, note.velocity);
            } else {
                instrument.note_off(pitch);
            }
        } else if kind == Event_::EventTypes_::kNoteOffEvent {
            // SAFETY: as above.
            let note = unsafe { event.__field0.noteOff };
            instrument.note_off(note.pitch.clamp(0, 127) as u8);
        }
    }
}

/// The right to use the engine, given to one caller at a time and returned on drop.
struct Turn<'a>(&'a AtomicBool);

impl<'a> Turn<'a> {
    fn take(busy: &'a AtomicBool) -> Option<Turn<'a>> {
        busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).ok().map(|_| Turn(busy))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub struct Processor {
    /// Touched only by `process` and `setupProcessing`, which the host never runs at the
    /// same time (VST3 threading contract), and only while holding `busy`.
    engine: RefCell<Engine>,
    /// Held by whichever of `process` and `setupProcessing` is using the engine. A
    /// `RefCell` cannot tell two threads apart, so this is what makes a host that breaks
    /// the contract get silence or a refusal instead of a data race.
    busy: AtomicBool,
    /// Every parameter's current plain value. Hosts call `getState` and `setState` from
    /// another thread while audio runs, so those two never touch the engine: they read
    /// and write here, and `process` keeps it current and picks up loads.
    shared: std::sync::Arc<[AtomicI32; params::COUNT]>,
    /// Makes the grains' captured note off the audio thread.
    grains: crate::grains::Maker,
    /// Counts `setState` loads. `process` reloads `shared` when it changes.
    loads: AtomicU32,
    /// Asks `process` to silence the chip before its next sample.
    reset: AtomicBool,
    /// The register program in use. Not a parameter, so the host does not carry it: the
    /// editor and `setState` write it here, `process` and `getState` read it.
    program: std::sync::Arc<sid_params::program::Slot>,
    /// The host, to create the message that tells the controller about the monitor.
    host: RefCell<Option<ComPtr<IHostApplication>>>,
    #[cfg(feature = "gui")]
    monitor: std::sync::Arc<sid_editor::monitor::Monitor>,
}

impl Class for Processor {
    type Interfaces = (IComponent, IAudioProcessor, IProcessContextRequirements, IConnectionPoint);
}

impl Processor {
    /// Never change once a build has been published. DAW projects store it.
    pub const CID: TUID = uid(0x00D94F8B, 0x429F1643, 0xAD13A283, 0x3C0DBEE0);

    pub fn new() -> Processor {
        // The start patch, as the controller has it: a project's state replaces both.
        let defaults = sid_params::patches::start_plain();
        let shared: std::sync::Arc<[AtomicI32; params::COUNT]> = std::sync::Arc::new(std::array::from_fn(|index| AtomicI32::new(defaults[index])));
        let program = std::sync::Arc::new(sid_params::program::Slot::new());
        #[cfg(feature = "gui")]
        let monitor = sid_editor::monitor::Monitor::new();
        Processor {
            busy: AtomicBool::new(false),
            engine: RefCell::new(Engine {
                settings: Settings::from_plain(&defaults),
                dirty: true,
                loads_seen: 0,
                instrument: None,
                program: None,
                program_seen: u32::MAX,
                rate: 0,
                retired: std::ptr::null_mut(),
                #[cfg(feature = "gui")]
                monitor: monitor.clone(),
                #[cfg(feature = "gui")]
                keys_seen: [0; 2],
            }),
            host: RefCell::new(None),
            #[cfg(feature = "gui")]
            monitor,
            grains: crate::grains::Maker::new(shared.clone(), program.clone()),
            shared,
            loads: AtomicU32::new(0),
            reset: AtomicBool::new(false),
            program,
        }
    }

    /// Captures the grains' note here and now, from the parameters as they stand, and puts
    /// it in place: for a block the host renders offline, where waiting is what makes two
    /// renders alike and a capture that arrives in its own time is not. It runs a note,
    /// allocates and frees: never for a block that is played as it is made.
    fn capture_here(&self, engine: &mut Engine) {
        let Some(instrument) = engine.instrument.as_deref_mut() else {
            return;
        };
        self.grains.load(Some(self.shared_plain()));
        if let Some(Some(source)) = self.grains.take() {
            if source.rate() == engine.rate {
                drop(instrument.set_source(Some(source)));
                engine.dirty = true;
            }
        }
    }

    fn shared_plain(&self) -> [i32; params::COUNT] {
        std::array::from_fn(|index| self.shared[index].load(Ordering::Relaxed))
    }
}

impl IPluginBaseTrait for Processor {
    unsafe fn initialize(&self, context: *mut FUnknown) -> tresult {
        *self.host.borrow_mut() = ComRef::from_raw(context).and_then(|context| context.cast::<IHostApplication>());
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        *self.host.borrow_mut() = None;
        kResultOk
    }
}

impl IConnectionPointTrait for Processor {
    /// The host connects processor and controller once both exist. The only thing said
    /// over the connection is where the monitor's display data and the program slot are.
    unsafe fn connect(&self, other: *mut IConnectionPoint) -> tresult {
        #[cfg(feature = "gui")]
        crate::link::send(&self.host.borrow(), other, &self.monitor, &self.program);
        let _ = other;
        kResultOk
    }

    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }

    unsafe fn notify(&self, _message: *mut IMessage) -> tresult {
        kResultFalse
    }
}

impl IComponentTrait for Processor {
    unsafe fn getControllerClassId(&self, classId: *mut TUID) -> tresult {
        if classId.is_null() {
            return kInvalidArgument;
        }
        *classId = Controller::CID;
        kResultOk
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, r#type: MediaType, dir: BusDirection) -> int32 {
        let is_input = dir as BusDirections == BusDirections_::kInput;
        match r#type as MediaTypes {
            MediaTypes_::kAudio if !is_input => 1,
            MediaTypes_::kEvent if is_input => 1,
            _ => 0,
        }
    }

    unsafe fn getBusInfo(
        &self,
        r#type: MediaType,
        dir: BusDirection,
        index: int32,
        bus: *mut BusInfo,
    ) -> tresult {
        if bus.is_null() || index != 0 {
            return kInvalidArgument;
        }
        let bus = &mut *bus;
        let is_input = dir as BusDirections == BusDirections_::kInput;

        match r#type as MediaTypes {
            MediaTypes_::kAudio if !is_input => {
                bus.channelCount = 2;
                copy_wstring("Output", &mut bus.name);
            }
            MediaTypes_::kEvent if is_input => {
                bus.channelCount = 16;
                copy_wstring("Notes", &mut bus.name);
            }
            _ => return kInvalidArgument,
        }
        bus.mediaType = r#type;
        bus.direction = dir;
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as uint32;

        kResultOk
    }

    unsafe fn getRoutingInfo(
        &self,
        _inInfo: *mut RoutingInfo,
        _outInfo: *mut RoutingInfo,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(
        &self,
        _type: MediaType,
        _dir: BusDirection,
        _index: int32,
        _state: TBool,
    ) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        if state == 0 {
            // No hung note survives a deactivation. Applied by the next process call.
            self.reset.store(true, Ordering::Release);
        }
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        // A bad state is rejected whole and the current settings stay.
        let Ok(loaded) = state::read(state) else {
            return kResultFalse;
        };
        for (slot, value) in self.shared.iter().zip(loaded.plain) {
            slot.store(value, Ordering::Relaxed);
        }
        // A state without a program section has none: it replaces the one in use.
        self.program.set(loaded.program);
        self.program.set_label(&loaded.label);
        // The grains' note as the project had it: captured here, off the audio thread, so
        // that it is there from the first sample. A project from before the section, with
        // grains on, gets the note of the sound as loaded.
        let on = params::index_of(params::GRAINS).is_some_and(|index| loaded.plain[index] != 0);
        self.grains.load(loaded.grains.or(on.then_some(loaded.plain)));
        // Published after the values, so process sees all of them.
        self.loads.fetch_add(1, Ordering::Release);
        kResultOk
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        if state::write(state, &self.shared_plain(), self.program.get().as_ref(), &self.program.label(), self.grains.captured().as_ref()) {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

/// Zeros every output channel of the block.
unsafe fn silence(data: *const ProcessData) {
    let data = &*data;
    if data.numOutputs <= 0 || data.outputs.is_null() || data.symbolicSampleSize as SymbolicSampleSizes != SymbolicSampleSizes_::kSample32 {
        return;
    }
    let (bus, samples) = (&*data.outputs, data.numSamples.max(0) as usize);
    let pointers = bus.__field0.channelBuffers32;
    if bus.numChannels > 0 && !pointers.is_null() {
        for channel in slice::from_raw_parts(pointers, bus.numChannels as usize) {
            if !channel.is_null() {
                slice::from_raw_parts_mut(*channel, samples).fill(0.0);
            }
        }
    }
}

impl Processor {
    /// One block: what `process` does.
    unsafe fn play(&self, data: *mut ProcessData) -> tresult {
        if data.is_null() {
            return kInvalidArgument;
        }
        let data = &*data;
        // Never waits: if the engine is in use, this block outputs nothing.
        let Some(_turn) = Turn::take(&self.busy) else {
            return kResultOk;
        };
        let Ok(mut engine) = self.engine.try_borrow_mut() else {
            return kResultOk;
        };
        let engine = &mut *engine;

        // Rendering offline, the grains' note is captured in the block that asks for it.
        let offline = data.processMode as i64 == ProcessModes_::kOffline as i64;
        let mut capture = false;
        let loads = self.loads.load(Ordering::Acquire);
        if loads != engine.loads_seen {
            engine.loads_seen = loads;
            engine.settings = Settings::from_plain(&self.shared_plain());
            engine.dirty = true;
        }
        // One load tells that nothing changed, which is nearly every block. A write under
        // way reads as None: the program is picked up by the next block.
        if self.program.written() != engine.program_seen {
            if let Some((written, program)) = self.program.read() {
                // Another program is another sound: its note is captured again. Not the
                // first one seen, which is the state's, already captured by setState.
                if engine.program_seen != u32::MAX && engine.program != program && engine.settings.grains.on {
                    capture = true;
                }
                engine.program_seen = written;
                engine.program = program;
                engine.dirty = true;
            }
        }
        // A knob changed the sound and no key is held: the note is captured again.
        if engine.instrument.as_deref_mut().is_some_and(|instrument| instrument.capture_due()) {
            capture = true;
        }
        match (capture, offline) {
            (true, true) => self.capture_here(engine),
            (true, false) => self.grains.ask(),
            _ => {}
        }
        // A captured note the maker has ready, or its word that there is none. The one it
        // replaces goes back to be dropped there: dropping frees memory.
        if !engine.retired.is_null() && self.grains.retire(engine.retired) {
            engine.retired = std::ptr::null_mut();
        }
        // One that has gone out under its successor.
        if engine.retired.is_null() {
            if let Some(left) = engine.instrument.as_deref_mut().and_then(|instrument| instrument.take_left()) {
                engine.retired = Box::into_raw(left);
            }
        }
        // Taken only where it can be put: a source dropped here would free memory.
        if engine.retired.is_null() {
            if let Some(instrument) = engine.instrument.as_deref_mut() {
                if let Some(source) = self.grains.take() {
                    // One made for another sample rate is of no use here: it goes back.
                    let (source, other) = match source {
                        Some(source) if source.rate() != engine.rate => (None, Some(source)),
                        source => (source, None),
                    };
                    let old = match other {
                        // Nothing changes: the one in use stays.
                        Some(other) => Some(other),
                        None => instrument.set_source(source),
                    };
                    if let Some(old) = old {
                        engine.retired = Box::into_raw(old);
                    }
                    engine.dirty = true;
                }
            }
        }
        if self.reset.swap(false, Ordering::AcqRel) {
            if let Some(instrument) = engine.instrument.as_deref_mut() {
                instrument.reset();
            }
        }

        #[cfg(feature = "gui")]
        engine.apply_keys();

        let num_samples = data.numSamples.max(0) as usize;

        // Output channels of the first bus. Empty on a flush call, where the host sends
        // events or parameter changes without buffers.
        let channels: &[*mut Sample32] = if data.numOutputs > 0
            && !data.outputs.is_null()
            && data.symbolicSampleSize as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32
        {
            let bus = &*data.outputs;
            let pointers = bus.__field0.channelBuffers32;
            if bus.numChannels > 0 && !pointers.is_null() {
                slice::from_raw_parts(pointers, bus.numChannels as usize)
            } else {
                &[]
            }
        } else {
            &[]
        };

        // Parameter queues, each with a cursor and the offset of its next point.
        // Automation points are applied as steps at their sample offsets.
        let changes = ComRef::from_raw(data.inputParameterChanges);
        let queue_count = changes.as_ref().map_or(0, |c| c.getParameterCount().max(0) as usize).min(MAX_QUEUES);
        let mut cursors = [0i32; MAX_QUEUES];
        let mut next_offsets = [i32::MAX; MAX_QUEUES];
        let point_offset = |index: usize, cursor: i32| -> i32 {
            let Some(queue) = changes.as_ref().and_then(|c| ComRef::from_raw(c.getParameterData(index as int32))) else {
                return i32::MAX;
            };
            let (mut offset, mut value) = (0, 0.0);
            if cursor < queue.getPointCount() && queue.getPoint(cursor, &mut offset, &mut value) == kResultOk {
                offset
            } else {
                i32::MAX
            }
        };
        for index in 0..queue_count {
            next_offsets[index] = point_offset(index, 0);
        }

        let events = ComRef::from_raw(data.inputEvents);
        let event_count = events.as_ref().map_or(0, |e| e.getEventCount());
        let mut event_index = 0;
        let mut pending: Option<Event> = None;

        // Walk parameter points and events in sample order, rendering up to each one.
        // At the same offset parameters go first, so a note starts with the new settings.
        // Hosts deliver both sorted; an out-of-order item applies at the current position.
        let mut position = 0;
        loop {
            if pending.is_none() {
                while event_index < event_count {
                    let mut event: Event = std::mem::zeroed();
                    let ok = events.as_ref().is_some_and(|e| e.getEvent(event_index, &mut event) == kResultOk);
                    event_index += 1;
                    if ok {
                        pending = Some(event);
                        break;
                    }
                }
            }
            let mut queue = None;
            let mut queue_offset = i32::MAX;
            for index in 0..queue_count {
                if next_offsets[index] < queue_offset {
                    queue_offset = next_offsets[index];
                    queue = Some(index);
                }
            }
            let event_offset = pending.as_ref().map_or(i32::MAX, |e| e.sampleOffset);
            if queue.is_none() && pending.is_none() {
                break;
            }

            let offset = (queue_offset.min(event_offset).max(0) as usize).min(num_samples);
            if offset > position {
                engine.render(channels, position, offset - position);
                position = offset;
            }

            match queue {
                Some(index) if queue_offset <= event_offset => {
                    if let Some(points) = changes.as_ref().and_then(|c| ComRef::from_raw(c.getParameterData(index as int32))) {
                        let (mut point_at, mut value) = (0, 0.0);
                        if points.getPoint(cursors[index], &mut point_at, &mut value) == kResultOk {
                            let was = engine.settings.grains.on;
                            if let Some((slot, plain)) = engine.settings.apply(points.getParameterId(), value) {
                                self.shared[slot].store(plain, Ordering::Relaxed);
                                // Grains switched on: the note of the sound as it stands.
                                // Offline at this very point, so that the next note is grains.
                                if engine.settings.grains.on && !was {
                                    match offline {
                                        true => self.capture_here(engine),
                                        false => self.grains.ask(),
                                    }
                                }
                                engine.dirty = true;
                            }
                        }
                    }
                    cursors[index] += 1;
                    next_offsets[index] = point_offset(index, cursors[index]);
                }
                _ => {
                    if let Some(event) = pending.take() {
                        engine.apply_event(&event);
                    }
                }
            }
        }
        engine.render(channels, position, num_samples - position);

        kResultOk
    }
}

impl IAudioProcessorTrait for Processor {
    unsafe fn setBusArrangements(
        &self,
        _inputs: *mut SpeakerArrangement,
        numIns: int32,
        outputs: *mut SpeakerArrangement,
        numOuts: int32,
    ) -> tresult {
        if numIns == 0 && numOuts == 1 && !outputs.is_null() && *outputs == SpeakerArr::kStereo {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: int32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if arr.is_null() || index != 0 || dir as BusDirections != BusDirections_::kOutput {
            return kInvalidArgument;
        }
        *arr = SpeakerArr::kStereo;
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, symbolicSampleSize: int32) -> tresult {
        if symbolicSampleSize as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> uint32 {
        0
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        if setup.is_null() {
            return kInvalidArgument;
        }
        let rate = (*setup).sampleRate;
        if !(rate >= 8000.0 && rate <= 768_000.0) {
            return kResultFalse;
        }
        let Some(_turn) = Turn::take(&self.busy) else {
            return kResultFalse;
        };
        let Ok(mut engine) = self.engine.try_borrow_mut() else {
            return kResultFalse;
        };
        // Allocates and settles the chips: allowed here, never in process.
        engine.instrument = Some(Box::new(Chips::new(engine.settings.model, rate.round() as u32)));
        engine.rate = rate.round() as u32;
        // The captured note was in the instrument just replaced, and is of one rate.
        self.grains.set_rate(engine.rate);
        self.grains.start();
        #[cfg(feature = "gui")]
        self.monitor.set_sample_rate(rate.round() as u32);
        engine.dirty = true;
        kResultOk
    }

    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        // The host calls this: a panic that got out would end it, with the user's work. It
        // ends the sound instead, until the host sets the plugin up again.
        catch_unwind(AssertUnwindSafe(|| self.play(data))).unwrap_or_else(|_| {
            if let Some(_turn) = Turn::take(&self.busy) {
                if let Ok(mut engine) = self.engine.try_borrow_mut() {
                    // Not dropped, which would free memory on the audio thread.
                    std::mem::forget(engine.instrument.take());
                }
            }
            silence(data);
            kResultOk
        })
    }

    unsafe fn getTailSamples(&self) -> uint32 {
        // The longest release is about 24 s; the host may cut it, and usually asks.
        kInfiniteTail
    }
}

impl IProcessContextRequirementsTrait for Processor {
    unsafe fn getProcessContextRequirements(&self) -> uint32 {
        0
    }
}
