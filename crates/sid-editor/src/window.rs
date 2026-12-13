//! The baseview window: hands its events to the [Ui] and presents the picture.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use baseview::{Event, EventStatus, HandlerError, MouseButton, MouseEvent, TimerHandle, WindowContext, WindowEvent, WindowHandler, WindowSize};
use keyboard_types::KeyState;

use crate::monitor::Monitor;
use crate::ui::Ui;
use crate::{EditorParams, Shared};

/// Host automation is polled, and redraws capped, at 30 frames a second.
const FRAME: Duration = Duration::from_millis(33);

pub struct Handler {
    context: WindowContext,
    ui: RefCell<Ui>,
    surface: RefCell<softbuffer::Surface<WindowContext, WindowContext>>,
    wake: Box<dyn Fn() + Send>,
    /// Must be kept: on X11 the timer stops firing once its handle is dropped.
    _timer: TimerHandle,
    /// The clock presses are timed against.
    opened: Instant,
}

impl Handler {
    pub fn new(context: WindowContext, shared: Arc<Shared>, params: EditorParams, monitor: Option<Arc<Monitor>>, wake: Box<dyn Fn() + Send>) -> Result<Handler, HandlerError> {
        let display = softbuffer::Context::new(context.clone())?;
        let mut surface = softbuffer::Surface::new(&display, context.clone())?;
        let size = context.size().physical;
        surface.resize(size.width.try_into()?, size.height.try_into()?)?;
        // Stops with the window; nothing runs while the editor is closed.
        let timer = context.create_timer(FRAME)?;
        let ui = Ui::new(shared, params, monitor, size.width, size.height);
        Ok(Handler { context, ui: RefCell::new(ui), surface: RefCell::new(surface), wake, _timer: timer, opened: Instant::now() })
    }
}

impl WindowHandler for Handler {
    fn draw(&self) -> Result<(), HandlerError> {
        let mut surface = self.surface.borrow_mut();
        let mut buffer = surface.buffer_mut()?;
        if !self.ui.borrow_mut().draw(&mut buffer) {
            return Ok(());
        }
        // A window of its own can get a 32-bit visual on X11, where the top byte is alpha
        // and zero means transparent. A 24-bit visual ignores the byte.
        #[cfg(target_os = "linux")]
        for pixel in buffer.iter_mut() {
            *pixel |= 0xFF00_0000;
        }
        buffer.present()?;
        Ok(())
    }

    fn resized(&self, new_size: WindowSize) -> Result<(), HandlerError> {
        if let (Some(width), Some(height)) = (NonZeroU32::new(new_size.physical.width), NonZeroU32::new(new_size.physical.height)) {
            self.surface.borrow_mut().resize(width, height)?;
            self.ui.borrow_mut().resize(width.get(), height.get());
        }
        Ok(())
    }

    fn on_timer(&self, _timer: &TimerHandle) {
        let mut ui = self.ui.borrow_mut();
        ui.tick();
        if ui.stale() {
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
        let stale = {
            let mut ui = self.ui.borrow_mut();
            match event {
                Event::Mouse(MouseEvent::CursorMoved { position, modifiers }) => ui.pointer_moved(position.x, position.y, modifiers.shift()),
                Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. }) => ui.button(true, self.opened.elapsed().as_millis() as u64),
                Event::Mouse(MouseEvent::ButtonReleased { button: MouseButton::Left, .. }) => ui.button(false, 0),
                Event::Mouse(MouseEvent::CursorLeft) => ui.pointer_left(),
                Event::Keyboard(key) => {
                    let modifiers = key.modifiers;
                    let plain = !(modifiers.ctrl() || modifiers.alt() || modifiers.meta());
                    if !ui.key(key.code, key.state == KeyState::Down, key.repeat, plain) {
                        return EventStatus::Ignored;
                    }
                }
                Event::Window(WindowEvent::WillClose) => ui.closing(),
                Event::Window(WindowEvent::Unfocused) => ui.focus_lost(),
                Event::Mouse(_) => {}
                // Other events go back to the host.
                _ => return EventStatus::Ignored,
            }
            ui.stale()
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
