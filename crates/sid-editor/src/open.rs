//! Opening the editor in a window: inside a host's window, or as a window of its own.

use std::ffi::c_void;
use std::num::{NonZeroIsize, NonZeroU32};
use std::ptr::NonNull;
use std::sync::Arc;

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

use crate::{monitor, window, EditorParams, Shared, HEIGHT, WIDTH};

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
/// `dropped` are files to load at once, as if dropped on the panel.
pub fn run_standalone(
    title: &str,
    shared: Arc<Shared>,
    params: EditorParams,
    monitor: Option<Arc<monitor::Monitor>>,
    wake: Box<dyn Fn() + Send>,
    dropped: Vec<std::path::PathBuf>,
) -> Result<(), String> {
    let settings = baseview::WindowSettings::new()
        .with_title(title)
        .with_size(baseview::dpi::PhysicalSize::new(WIDTH * 2, HEIGHT * 2))
        .with_resizable(true);
    let name = title.to_string();
    let window = baseview::Window::create(settings, move |context| {
        #[cfg(target_os = "linux")]
        name_window(&context, &name);
        let _ = &name;
        window::Handler::new(context, shared, params, monitor, wake, &dropped)
    })
        .map_err(|e| e.to_string())?;
    window.run_until_closed().map_err(|e| e.to_string())
}

/// Gives the standalone's window the title, the class and the icon a desktop of today reads:
/// baseview sets the old `WM_NAME` alone, and GNOME showed the window with no title
/// (user, 2026-12-27). Over a connection of its own, closed again; nothing happens if any
/// step fails.
#[cfg(target_os = "linux")]
fn name_window(context: &baseview::WindowContext, title: &str) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let Ok(handle) = context.window_handle() else {
        return;
    };
    let window = match handle.as_raw() {
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        RawWindowHandle::Xlib(handle) => handle.window as u32,
        _ => return,
    };
    let Ok((connection, _)) = x11rb::connect(None) else {
        return;
    };
    let atom = |name: &[u8]| connection.intern_atom(false, name).ok().and_then(|cookie| cookie.reply().ok()).map(|reply| reply.atom);
    if let (Some(net_name), Some(utf8)) = (atom(b"_NET_WM_NAME"), atom(b"UTF8_STRING")) {
        let _ = connection.change_property8(PropMode::REPLACE, window, net_name, utf8, title.as_bytes());
    }
    // Instance, then class: what the desktop names the program by.
    let _ = connection.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, AtomEnum::STRING, b"undead-sid\0UndeadSID\0");
    // The logo as the window's icon, at three sizes: width, height, then the pixels, each.
    if let Some(net_icon) = atom(b"_NET_WM_ICON") {
        let mut data = Vec::new();
        for percent in [100, 200, 400] {
            let (side, pixels) = crate::panel::logo_icon(percent);
            data.extend([side, side]);
            data.extend(pixels);
        }
        let _ = connection.change_property32(PropMode::REPLACE, window, net_icon, AtomEnum::CARDINAL, &data);
    }
    // Sent and taken in before the connection closes.
    let _ = connection.sync();
}

/// A size as a host gives it. On macOS a host counts in points, which the window turns
/// into device pixels with the display's scale; elsewhere it counts in device pixels.
/// Read as pixels on macOS, a size came out at half on a Retina display: the panel sat
/// in the lower left quarter of the host's window (Ableton Live 12, 2026-12-14).
fn host_size(width: u32, height: u32) -> baseview::dpi::Size {
    if cfg!(target_os = "macos") {
        baseview::dpi::LogicalSize::new(width as f64, height as f64).into()
    } else {
        baseview::dpi::PhysicalSize::new(width, height).into()
    }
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
            .with_size(host_size(size.0, size.1))
            .with_resizable(true)
            .with_parent(&parent);
        let window = baseview::Window::create(settings, move |context| window::Handler::new(context, shared, params, monitor, wake, &[]))
            .map_err(|e| e.to_string())?;
        window.show().map_err(|e| e.to_string())?;
        Ok(Editor { window })
    }

    /// Resizes the window to a size in the host's units (see [host_size]); the panel
    /// rescales to fit it.
    pub fn resize(&self, width: u32, height: u32) {
        let _ = self.window.resize(host_size(width, height));
    }
}
