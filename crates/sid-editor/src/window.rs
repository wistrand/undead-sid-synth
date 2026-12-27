//! The baseview window: hands its events to the [Ui] and presents the picture.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use baseview::{DropData, DropEffect, Event, EventStatus, HandlerError, MouseButton, MouseEvent, TimerHandle, WindowContext, WindowEvent, WindowHandler, WindowSize};
use keyboard_types::KeyState;

use crate::monitor::Monitor;
use crate::ui::Ui;
use crate::{EditorParams, Shared};

/// Host automation is polled, and redraws capped, at 30 frames a second.
const FRAME: Duration = Duration::from_millis(33);

/// How long after it opens the window is drawn every frame.
const FIRST_FRAMES: std::time::Duration = std::time::Duration::from_millis(2000);

/// Whether to say on stderr what the window does: UNDEAD_SID_TRACE in the environment.
/// For a window that shows nothing.
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("UNDEAD_SID_TRACE").is_some())
}

pub struct Handler {
    draws: Cell<u64>,
    ticks: Cell<u64>,
    context: WindowContext,
    ui: RefCell<Ui>,
    surface: RefCell<softbuffer::Surface<WindowContext, WindowContext>>,
    wake: Box<dyn Fn() + Send>,
    /// Must be kept: on X11 the timer stops firing once its handle is dropped.
    _timer: TimerHandle,
    /// The clock presses are timed against.
    opened: Instant,
    /// A call into the editor panicked: it is not called again.
    broken: Cell<bool>,
}

impl Handler {
    /// `dropped` are files to take as if they had been dropped on the panel at once.
    pub fn new(
        context: WindowContext,
        shared: Arc<Shared>,
        params: EditorParams,
        monitor: Option<Arc<Monitor>>,
        wake: Box<dyn Fn() + Send>,
        dropped: &[std::path::PathBuf],
    ) -> Result<Handler, HandlerError> {
        let display = softbuffer::Context::new(context.clone())?;
        let mut surface = softbuffer::Surface::new(&display, context.clone())?;
        let size = context.size().physical;
        if trace() {
            eprintln!("trace: opened {}x{}", size.width, size.height);
            for (name, value) in std::env::vars().filter(|(name, _)| ["DISPLAY", "WAYLAND_DISPLAY", "DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN", "GDK_BACKEND", "XAUTHORITY"].contains(&name.as_str()) || name.starts_with("GIO_")) {
                eprintln!("trace: {name}={value}");
            }
        }
        surface.resize(size.width.try_into()?, size.height.try_into()?)?;
        // Stops with the window; nothing runs while the editor is closed.
        let timer = context.create_timer(FRAME)?;
        let mut ui = Ui::new(shared, params, monitor, size.width, size.height);
        if !dropped.is_empty() {
            ui.drop_files(dropped);
            wake();
        }
        Ok(Handler { draws: Cell::new(0), ticks: Cell::new(0), context, ui: RefCell::new(ui), surface: RefCell::new(surface), wake, _timer: timer, opened: Instant::now(), broken: Cell::new(false) })
    }

    /// Calls into the editor. The system calls this window, and on macOS and Windows the
    /// host's own thread does: a panic that got out of here would end the host. It ends
    /// the editor instead, with what it held let go; the sound goes on. None then, and for
    /// an event that arrives while the editor is at work on another.
    fn guarded<T>(&self, work: impl FnOnce(&mut Ui) -> T) -> Option<T> {
        if self.broken.get() {
            return None;
        }
        let mut ui = self.ui.try_borrow_mut().ok()?;
        let done = catch_unwind(AssertUnwindSafe(|| work(&mut ui))).ok();
        if done.is_none() {
            self.broken.set(true);
            let _ = catch_unwind(AssertUnwindSafe(|| ui.closing()));
        }
        done
    }
}

impl WindowHandler for Handler {
    fn draw(&self) -> Result<(), HandlerError> {
        let mut surface = self.surface.borrow_mut();
        let mut buffer = match surface.buffer_mut() {
            Ok(buffer) => buffer,
            Err(error) => {
                if trace() {
                    eprintln!("trace: no buffer: {error}");
                }
                return Err(error.into());
            }
        };
        let drawn = self.guarded(|ui| ui.draw(&mut buffer));
        let count = self.draws.get();
        self.draws.set(count + 1);
        if trace() && (count < 6 || count % 120 == 0) {
            eprintln!("trace: draw {count}: {drawn:?}, buffer {} pixels, {} ms", buffer.len(), self.opened.elapsed().as_millis());
        }
        if drawn != Some(true) {
            return Ok(());
        }
        // A window of its own can get a 32-bit visual on X11, where the top byte is alpha
        // and zero means transparent. A 24-bit visual ignores the byte.
        #[cfg(target_os = "linux")]
        for pixel in buffer.iter_mut() {
            *pixel |= 0xFF00_0000;
        }
        if let Err(error) = buffer.present() {
            if trace() {
                eprintln!("trace: present failed: {error}");
            }
            return Err(error.into());
        }
        Ok(())
    }

    fn resized(&self, new_size: WindowSize) -> Result<(), HandlerError> {
        if trace() {
            eprintln!("trace: resized {}x{}", new_size.physical.width, new_size.physical.height);
        }
        if let (Some(width), Some(height)) = (NonZeroU32::new(new_size.physical.width), NonZeroU32::new(new_size.physical.height)) {
            self.surface.borrow_mut().resize(width, height)?;
            self.guarded(|ui| ui.resize(width.get(), height.get()));
        }
        Ok(())
    }

    fn on_timer(&self, _timer: &TimerHandle) {
        let ticks = self.ticks.get();
        self.ticks.set(ticks + 1);
        if trace() && (ticks < 3 || ticks % 120 == 0) {
            eprintln!("trace: tick {ticks}, {} draws, {} ms", self.draws.get(), self.opened.elapsed().as_millis());
        }
        let Some((reading, stale)) = self.guarded(|ui| {
            let reading = ui.reading();
            ui.tick_at(self.opened.elapsed().as_millis() as u64);
            if reading {
                // Frames here are twice as far apart as a slice needs.
                ui.read_more();
            }
            (reading, ui.stale())
        }) else {
            return;
        };
        // A tune read to its end loads a patch: gestures to deliver, as after an event,
        // and with the editor released for the same reason.
        if reading {
            (self.wake)();
        }
        // The first frames can be lost: presented before the desktop shows the window,
        // which then stays empty (see-through on a 32-bit visual) until something on the
        // panel changes. Seen when started from a desktop entry (user, 2026-12-27; inferred
        // cause, it came and went). So the first seconds are drawn whether stale or not.
        if stale || self.opened.elapsed() < FIRST_FRAMES {
            self.context.request_redraw();
        }
    }

    fn on_event(&self, event: Event) -> EventStatus {
        // Take the keyboard, so the computer keys play after a click on the panel. Done
        // before the editor is borrowed: where taking focus delivers the focus events at
        // once (Windows), they arrive in this same handler.
        if matches!(event, Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. })) && !self.context.has_focus() {
            let _ = self.context.focus();
        }
        // A dragged or dropped file: a tune whose instruments go to the patch selector.
        match &event {
            Event::Mouse(MouseEvent::DragEntered { data, .. } | MouseEvent::DragMoved { data, .. }) => {
                return if matches!(data, DropData::Files(_)) { EventStatus::AcceptDrop(DropEffect::Copy) } else { EventStatus::Ignored };
            }
            Event::Mouse(MouseEvent::DragDropped { data: DropData::Files(paths), .. }) => {
                let taken = self.guarded(|ui| ui.drop_files(paths)).unwrap_or(false);
                (self.wake)();
                self.context.request_redraw();
                return if taken { EventStatus::AcceptDrop(DropEffect::Copy) } else { EventStatus::Ignored };
            }
            _ => {}
        }
        // None for an event that goes back to the host.
        let handled = self.guarded(|ui| {
            match event {
                Event::Mouse(MouseEvent::CursorMoved { position, modifiers }) => ui.pointer_moved(position.x, position.y, modifiers.shift()),
                Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. }) => ui.button(true, self.opened.elapsed().as_millis() as u64),
                Event::Mouse(MouseEvent::ButtonReleased { button: MouseButton::Left, .. }) => ui.button(false, 0),
                Event::Mouse(MouseEvent::CursorLeft) => ui.pointer_left(),
                Event::Keyboard(key) => {
                    let modifiers = key.modifiers;
                    let plain = !(modifiers.ctrl() || modifiers.alt() || modifiers.meta());
                    if !ui.key(key.code, key.state == KeyState::Down, key.repeat, plain) {
                        return None;
                    }
                }
                Event::Window(WindowEvent::WillClose) => ui.closing(),
                Event::Window(WindowEvent::Unfocused) => ui.focus_lost(),
                Event::Mouse(_) => {}
                // Other events go back to the host.
                _ => return None,
            }
            Some(ui.stale())
        });
        let Some(Some(stale)) = handled else {
            return EventStatus::Ignored;
        };
        // Gestures may have been queued; the plugin decides when to deliver them. Called
        // with the editor released: on Windows and macOS this calls the host, which may
        // send events back before it returns.
        (self.wake)();
        if stale {
            self.context.request_redraw();
        }
        EventStatus::Captured
    }
}
