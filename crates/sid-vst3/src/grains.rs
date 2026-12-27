//! Where the grains' captured note is made and handed to the audio thread
//! (`sid_params::grains::Source`). Capturing runs a note and allocates a pool of chips, so
//! it is never done in `process`: a thread of this instance makes it when asked, and
//! `setState` and `setupProcessing`, which are not the audio thread, make it themselves so
//! that a project that opens with grains has them from its first sample.
//!
//! When it is captured (user, 2026-12-27): when the Grains switch is turned on, when the
//! register program changes, when a state is loaded, and when asked ([Maker::ask]: the
//! panel's button and its patch step). Not when a knob moves: the note stays as it was
//! captured, and the state saves the parameters it was captured with.
//!
//! The audio thread's side never waits, locks or frees: it swaps pointers.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use sid_params::grains::Source;
use sid_params::program::Slot;

use crate::params::{self, Settings};

/// How often the maker's thread looks for something to do.
const LOOK: Duration = Duration::from_millis(15);
/// How long after the panel's ask the note is captured: a patch's edits reach the
/// processor through the host, some blocks later than the ask.
const PANEL_WAIT: Duration = Duration::from_millis(150);

struct Shared {
    /// A source made and not yet taken; null for none waiting.
    ready: AtomicPtr<Source>,
    /// The word that the source in use is to be taken away, not yet heard.
    cleared: AtomicBool,
    /// Held by whoever makes or clears: the thread, `setState` and `setupProcessing` may
    /// all do so, and the last to begin is to be the last heard. Never the audio thread.
    making: Mutex<()>,
    /// A source the audio thread is done with, to be dropped here.
    trash: AtomicPtr<Source>,
    /// Captures asked for, and those begun.
    asked: AtomicU32,
    begun: AtomicU32,
    quit: AtomicBool,
    /// The sample rate to capture at; 0 before the host has said.
    rate: AtomicU32,
    /// The parameters of the capture in use, for the state. Never taken by the audio thread.
    captured: Mutex<Option<[i32; params::COUNT]>>,
    values: Arc<[AtomicI32; params::COUNT]>,
    program: Arc<Slot>,
}

impl Shared {
    /// With `making` held. A source: the word to clear is withdrawn first, so that it is
    /// never heard after the source. None: the one waiting goes, then the word is given.
    fn put(&self, source: Option<Box<Source>>) {
        let clear = source.is_none();
        if !clear {
            self.cleared.store(false, Ordering::Release);
        }
        let pointer = source.map_or(null_mut(), Box::into_raw);
        let before = self.ready.swap(pointer, Ordering::AcqRel);
        if clear {
            self.cleared.store(true, Ordering::Release);
        }
        if !before.is_null() {
            // SAFETY: only pointers from Box::into_raw are stored, and a swap gives each to one owner.
            drop(unsafe { Box::from_raw(before) });
        }
    }

    fn empty_trash(&self) {
        let old = self.trash.swap(null_mut(), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: as in put.
            drop(unsafe { Box::from_raw(old) });
        }
    }

    /// Captures the sound `plain` means, with the program in use, and hands it over.
    fn make(&self, plain: [i32; params::COUNT]) {
        let _one = self.making.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let rate = self.rate.load(Ordering::Acquire);
        *self.captured.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(plain);
        if rate == 0 {
            // No rate yet: setupProcessing makes it from what was just kept.
            return;
        }
        let mut settings = Settings::from_plain(&plain);
        settings.patch.program = self.program.get();
        self.put(Some(Box::new(Source::capture(settings.model, rate, &settings.patch, settings.tight))));
    }
}

pub struct Maker {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Maker {
    pub fn new(values: Arc<[AtomicI32; params::COUNT]>, program: Arc<Slot>) -> Maker {
        let shared = Shared { ready: AtomicPtr::new(null_mut()), cleared: AtomicBool::new(false), making: Mutex::new(()), trash: AtomicPtr::new(null_mut()), asked: AtomicU32::new(0), begun: AtomicU32::new(0), quit: AtomicBool::new(false), rate: AtomicU32::new(0), captured: Mutex::new(None), values, program };
        Maker { shared: Arc::new(shared), thread: Mutex::new(None) }
    }

    /// Starts the thread, once. Not for the audio thread.
    pub fn start(&self) {
        let mut thread = self.thread.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if thread.is_some() {
            return;
        }
        let shared = self.shared.clone();
        *thread = std::thread::Builder::new()
            .name("undead-sid grains".to_string())
            .spawn(move || {
                let mut program_seen = shared.program.grains_asked();
                let mut panel_due: Option<std::time::Instant> = None;
                while !shared.quit.load(Ordering::Acquire) {
                    shared.empty_trash();
                    // The panel asks through the program's slot, which it shares with the
                    // processor. Its ask comes with a patch's edits, which go round by the
                    // host and land after it: the capture waits for them.
                    let program_asked = shared.program.grains_asked();
                    if program_asked != program_seen {
                        program_seen = program_asked;
                        panel_due = Some(std::time::Instant::now() + PANEL_WAIT);
                    }
                    let due = panel_due.is_some_and(|at| std::time::Instant::now() >= at);
                    let asked = shared.asked.load(Ordering::Acquire);
                    if asked != shared.begun.load(Ordering::Acquire) || due {
                        panel_due = if due { None } else { panel_due };
                        shared.begun.store(asked, Ordering::Release);
                        shared.make(std::array::from_fn(|index| shared.values[index].load(Ordering::Relaxed)));
                    }
                    std::thread::sleep(LOOK);
                }
            })
            .ok();
    }

    /// Asks for the note to be captured again from the parameters as they stand. Safe on
    /// the audio thread: one atomic add.
    pub fn ask(&self) {
        self.shared.asked.fetch_add(1, Ordering::AcqRel);
    }

    /// Captures now, on the calling thread, from `plain`; `None`: no capture, and the one
    /// in use is taken away. For `setState`. Not for the audio thread.
    pub fn load(&self, plain: Option<[i32; params::COUNT]>) {
        match plain {
            Some(plain) => self.shared.make(plain),
            None => {
                let _one = self.shared.making.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                *self.shared.captured.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                self.shared.put(None);
            }
        }
    }

    /// The host's sample rate: a capture is of one rate, so the one in use is made again.
    /// For `setupProcessing`. Not for the audio thread.
    pub fn set_rate(&self, rate: u32) {
        self.shared.rate.store(rate, Ordering::Release);
        let captured = *self.shared.captured.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(plain) = captured {
            self.shared.make(plain);
        }
    }

    /// The parameters of the capture in use, for `getState`. Not for the audio thread.
    pub fn captured(&self) -> Option<[i32; params::COUNT]> {
        *self.shared.captured.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// For the audio thread: a newly made source, or the word that there is none now
    /// (`Some(None)`); `None` when nothing changed. Never waits.
    pub fn take(&self) -> Option<Option<Box<Source>>> {
        let pointer = self.shared.ready.swap(null_mut(), Ordering::AcqRel);
        if !pointer.is_null() {
            // SAFETY: as in Shared::put.
            return Some(Some(unsafe { Box::from_raw(pointer) }));
        }
        self.shared.cleared.swap(false, Ordering::AcqRel).then_some(None)
    }

    /// For the audio thread: gives a source back to be dropped elsewhere. False when the
    /// last one given is still waiting: keep it and try again.
    pub fn retire(&self, source: *mut Source) -> bool {
        self.shared.trash.compare_exchange(null_mut(), source, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        if let Some(thread) = self.thread.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            let _ = thread.join();
        }
        self.shared.empty_trash();
        self.shared.put(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maker() -> Maker {
        let defaults = params::default_plain();
        Maker::new(Arc::new(std::array::from_fn(|index| AtomicI32::new(defaults[index]))), Arc::new(Slot::new()))
    }

    #[test]
    fn a_source_made_after_a_clear_is_not_cleared() {
        let maker = maker();
        maker.set_rate(8_000);
        assert!(maker.take().is_none(), "nothing was made yet");
        maker.load(None);
        maker.load(Some(params::default_plain()));
        assert!(matches!(maker.take(), Some(Some(_))), "the source");
        assert!(maker.take().is_none(), "and no word to clear after it");
        maker.load(None);
        assert!(matches!(maker.take(), Some(None)), "the word to clear");
        assert!(maker.take().is_none());
        assert!(maker.captured().is_none());
    }
}
