//! The UndeadSID editor window.
//!
//! The panel itself (layout, drawing, hit testing) is in `panel.rs` and needs no window.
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
mod window;

use std::ffi::c_void;
use std::num::{NonZeroIsize, NonZeroU32};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

/// The panel size in logical pixels. The plan's 3:2 panel plus the modulation row and
/// the keyboard strip.
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 422;
/// The largest window, as a multiple of the panel size.
pub const MAX_SCALE: u32 = 4;

/// The smallest window, as a fraction of the panel size (one third).
const MIN_DIVISOR: u32 = 3;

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

/// The host window to attach to.
#[derive(Clone, Copy)]
pub enum Parent {
    /// An X11 window ID.
    X11(NonZeroU32),
    /// A Win32 `HWND`.
    Win32(NonZeroIsize),
    /// A macOS `NSView*`.
    AppKit(NonNull<c_void>),
}

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = match *self {
            Parent::X11(id) => RawWindowHandle::Xcb(raw_window_handle::XcbWindowHandle::new(id)),
            Parent::Win32(hwnd) => RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(hwnd)),
            Parent::AppKit(view) => RawWindowHandle::AppKit(raw_window_handle::AppKitWindowHandle::new(view)),
        };
        // SAFETY: the host keeps its window alive from `attached` to `removed`, and the
        // plugin drops the editor in `removed`.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

/// Opens the editor as a window of its own and returns when the user closes it. For the
/// standalone player. `wake` is called after gestures were queued, as in [Editor::open].
pub fn run_standalone(
    title: &str,
    shared: Arc<Shared>,
    params: EditorParams,
    monitor: Option<Arc<monitor::Monitor>>,
    wake: Box<dyn Fn() + Send>,
) -> Result<(), String> {
    let settings = baseview::WindowSettings::new()
        .with_title(title)
        .with_size(baseview::dpi::PhysicalSize::new(WIDTH * 2, HEIGHT * 2))
        .with_resizable(true);
    let window = baseview::Window::create(settings, move |context| window::Handler::new(context, shared, params, monitor, wake))
        .map_err(|e| e.to_string())?;
    window.run_until_closed().map_err(|e| e.to_string())
}

/// An open editor window. Dropping it closes the window.
pub struct Editor {
    window: baseview::Window,
}

impl Editor {
    /// Opens the editor inside `parent`. `wake` is called, on the window's thread, after
    /// gestures were queued; it must only schedule a drain, never block.
    /// `monitor` is the audio thread's display data; without it the monitor stays empty.
    pub fn open(
        parent: Parent,
        shared: Arc<Shared>,
        params: EditorParams,
        monitor: Option<Arc<monitor::Monitor>>,
        size: (u32, u32),
        wake: Box<dyn Fn() + Send>,
    ) -> Result<Editor, String> {
        let settings = baseview::WindowSettings::new()
            .with_title("UndeadSID")
            .with_size(baseview::dpi::PhysicalSize::new(size.0, size.1))
            .with_resizable(true)
            .with_parent(&parent);
        let window = baseview::Window::create(settings, move |context| window::Handler::new(context, shared, params, monitor, wake))
            .map_err(|e| e.to_string())?;
        window.show().map_err(|e| e.to_string())?;
        Ok(Editor { window })
    }

    /// Resizes the window to a size in device pixels; the panel rescales to fit it.
    pub fn resize(&self, width: u32, height: u32) {
        let _ = self.window.resize(baseview::dpi::PhysicalSize::new(width, height));
    }
}
