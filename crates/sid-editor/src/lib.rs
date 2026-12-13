//! The UndeadSID editor.
//!
//! The panel (layout, drawing, hit testing) is in `panel.rs` and what input does to it in
//! `ui.rs`. Neither needs a window, so they also build for a web page. The window itself
//! (`window.rs`, [Editor], [run_standalone]) is behind the default feature `window`.
//!
//! This crate knows nothing about VST3. The plugin gives it the host's window, a shared
//! table of normalized parameter values and a wake-up callback; it gives back gestures.
//!
//! Threads: on Linux baseview runs the window on its own thread, on Windows and macOS on
//! the host's main thread. So everything shared with the plugin is atomic or behind a
//! mutex, and gestures are queued, not delivered: the plugin drains them on the host's
//! main thread, where the host expects to be told about edits. Nothing here is ever
//! touched by the audio thread.

pub mod monitor;
pub mod panel;
pub mod ui;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
mod open;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(feature = "window")]
pub use open::{run_standalone, Editor, Parent};

/// The panel size in logical pixels. The plan's 3:2 panel plus the modulation row and
/// the keyboard strip.
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 422;
/// The largest window, as a multiple of the panel size.
pub const MAX_SCALE: u32 = 4;

/// The smallest window, as a fraction of the panel size (one half). The same as the
/// smallest scale `sid_draw::Scale` draws at: below it the panel would be cropped.
const MIN_DIVISOR: u32 = 2;

/// The nearest size the window may have to the one asked for. Any shape is accepted, so
/// the host never has to scroll: the panel is scaled to fit and centered.
pub fn constrain_size(width: i32, height: i32) -> (u32, u32) {
    ((width.max(0) as u32).clamp(WIDTH / MIN_DIVISOR, WIDTH * MAX_SCALE), (height.max(0) as u32).clamp(HEIGHT / MIN_DIVISOR, HEIGHT * MAX_SCALE))
}

/// What the user did to a parameter. `Begin` and `End` bracket one drag, so the host can
/// record it as one automation gesture and one undo step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Begin(u32),
    Perform(u32, f64),
    End(u32),
    /// The edits up to the next [Gesture::GroupEnd] are one action of the user's (a
    /// patch change), for the host to undo as one. Each is still a complete edit.
    GroupBegin,
    GroupEnd,
}

/// State shared between the plugin and the window.
pub struct Shared {
    /// Normalized parameter values by parameter index, as `f64` bits. Written by the
    /// plugin when the host changes a parameter and by the window when the user does.
    values: Arc<[AtomicU64]>,
    /// The factory patch last chosen. Owned by the plugin, so it outlives the window.
    patch: Arc<AtomicUsize>,
    gestures: Mutex<Vec<Gesture>>,
}

impl Shared {
    pub fn new(values: Arc<[AtomicU64]>, patch: Arc<AtomicUsize>) -> Arc<Shared> {
        Arc::new(Shared { values, patch, gestures: Mutex::new(Vec::with_capacity(128)) })
    }

    fn patch(&self) -> usize {
        self.patch.load(Ordering::Relaxed)
    }

    fn set_patch(&self, patch: usize) {
        self.patch.store(patch, Ordering::Relaxed);
    }

    pub fn value(&self, index: usize) -> f64 {
        self.values.get(index).map_or(0.0, |v| f64::from_bits(v.load(Ordering::Relaxed)))
    }

    fn set_value(&self, index: usize, value: f64) {
        if let Some(slot) = self.values.get(index) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn push(&self, gesture: Gesture) {
        if let Ok(mut queue) = self.gestures.lock() {
            queue.push(gesture);
        }
    }

    /// Hands every queued gesture to `each`, in order. Call on the host's main thread.
    pub fn drain_gestures(&self, mut each: impl FnMut(Gesture)) {
        // Taken out first, so the lock is not held while the host is called.
        let pending = match self.gestures.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return,
        };
        for gesture in pending {
            each(gesture);
        }
    }
}

/// One parameter as the editor needs it. Its position in [EditorParams::infos] is its
/// index in the shared value table.
#[derive(Clone, Copy)]
pub struct ParamInfo {
    /// The host's parameter ID, reported in gestures.
    pub id: u32,
    pub title: &'static str,
    /// Normalized default, for double-click reset.
    pub default: f64,
    /// Number of steps above the minimum; values snap to `n / steps`.
    pub steps: u32,
}

/// Which parameter index each control of a voice row edits.
#[derive(Clone, Copy)]
pub struct VoiceMap {
    pub wave: usize,
    pub tune: usize,
    pub width: usize,
    pub attack: usize,
    pub decay: usize,
    pub sustain: usize,
    pub release: usize,
    /// Whether the voice goes through the filter.
    pub filter: usize,
}

/// Which parameter index each control of the panel edits.
#[derive(Clone, Copy)]
pub struct ParamMap {
    pub model: usize,
    pub level: usize,
    pub cutoff: usize,
    pub resonance: usize,
    pub low_pass: usize,
    pub band_pass: usize,
    pub high_pass: usize,
    pub vibrato_rate: usize,
    pub vibrato_depth: usize,
    pub vibrato_delay: usize,
    pub sweep_rate: usize,
    pub sweep_depth: usize,
    pub arp: usize,
    pub arp_speed: usize,
    pub bend_range: usize,
    pub voices: [VoiceMap; 3],
}

/// A factory patch: the normalized value it gives each parameter index it sets.
#[derive(Clone)]
pub struct PatchInfo {
    pub name: &'static str,
    pub values: Vec<(usize, f64)>,
}

/// The plugin's parameters, as handed to the editor.
#[derive(Clone)]
pub struct EditorParams {
    pub infos: Vec<ParamInfo>,
    pub map: ParamMap,
    /// Factory patches, in selector order. May be empty: then there is no selector.
    pub patches: Vec<PatchInfo>,
    /// The text for a parameter index and normalized value.
    pub display: fn(usize, f64) -> String,
}
