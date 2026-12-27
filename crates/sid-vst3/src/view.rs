//! The VST3 view: puts the editor window in the host's window and carries the user's
//! gestures to the host on its main thread.

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, CStr};
use std::sync::Arc;

use sid_editor::monitor::Monitor;
use sid_editor::{Editor, Gesture, Parent, Shared};
use sid_params::program::Slot;
use vst3::Steinberg::Linux::{IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait};
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandler2, IComponentHandler2Trait, IComponentHandlerTrait};
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper};


/// How often queued gestures are handed to the host, in milliseconds.
const PUMP_INTERVAL: u64 = 16;

/// Hands queued gestures to the host. Runs on the host's main thread only.
fn drain(shared: &Shared, handler: &Option<ComPtr<IComponentHandler>>, program: &Option<Arc<Slot>>) {
    shared.drain_gestures(|gesture| {
        if let Gesture::Capture = gesture {
            // To the processor's maker of the grains' note, through the slot the two share.
            if let Some(slot) = program {
                slot.ask_grains();
            }
            return;
        }
        if let Gesture::Program(bytes) = gesture {
            // Not the host's business except that the project has changed. Without the
            // slot (processor in another process) the patch plays as its knobs.
            if let Some(slot) = program {
                slot.set(bytes.and_then(|bytes| sid_params::program::decode(&bytes)));
                // What the project saves with it, for the editor to show after a reload.
                slot.set_label(&shared.label());
            }
        }
        let Some(handler) = handler else {
            return;
        };
        // SAFETY: a valid handler, called on the thread the host gave it to us on.
        unsafe {
            match gesture {
                Gesture::Begin(id) => handler.beginEdit(id),
                Gesture::Perform(id, value) => handler.performEdit(id, value),
                Gesture::End(id) => handler.endEdit(id),
                // Optional in a host: without it the edits arrive ungrouped, as before.
                Gesture::GroupBegin => handler.cast::<IComponentHandler2>().map_or(kResultFalse, |group| group.startGroupEdit()),
                Gesture::GroupEnd => handler.cast::<IComponentHandler2>().map_or(kResultFalse, |group| group.finishGroupEdit()),
                Gesture::Program(_) => handler.cast::<IComponentHandler2>().map_or(kResultFalse, |host| host.setDirty(1)),
                Gesture::Capture => kResultOk,
            };
        }
    });
}

/// The timer the host's run loop calls on Linux, where the window has its own thread.
struct Pump {
    shared: Arc<Shared>,
    handler: Option<ComPtr<IComponentHandler>>,
    program: Option<Arc<Slot>>,
}

impl Class for Pump {
    type Interfaces = (ITimerHandler,);
}

impl ITimerHandlerTrait for Pump {
    unsafe fn onTimer(&self) {
        drain(&self.shared, &self.handler, &self.program);
    }
}

#[derive(Default)]
struct Attached {
    editor: Option<Editor>,
    frame: Option<ComPtr<IPlugFrame>>,
    pump: Option<(ComPtr<IRunLoop>, ComPtr<ITimerHandler>)>,
}

pub struct EditorView {
    shared: Arc<Shared>,
    handler: Option<ComPtr<IComponentHandler>>,
    monitor: Option<Arc<Monitor>>,
    /// The processor's program slot, if it runs in this process.
    program: Option<Arc<Slot>>,
    /// The window size as last agreed with the host, in its units: points on macOS,
    /// device pixels elsewhere.
    size: Cell<(u32, u32)>,
    attached: RefCell<Attached>,
}

impl Class for EditorView {
    type Interfaces = (IPlugView,);
}

impl EditorView {
    pub fn new(shared: Arc<Shared>, handler: Option<ComPtr<IComponentHandler>>, monitor: Option<Arc<Monitor>>, program: Option<Arc<Slot>>) -> EditorView {
        EditorView { shared, handler, monitor, program, size: Cell::new((sid_editor::WIDTH, sid_editor::HEIGHT)), attached: RefCell::new(Attached::default()) }
    }

    /// The host window as the editor wants it, if `kind` is this platform's window type.
    unsafe fn parent(parent: *mut c_void, kind: FIDString) -> Option<Parent> {
        if kind.is_null() {
            return None;
        }
        let kind = CStr::from_ptr(kind);
        if cfg!(target_os = "linux") && kind == CStr::from_ptr(kPlatformTypeX11EmbedWindowID) {
            // The pointer is the X11 window ID itself.
            return u32::try_from(parent as usize).ok().and_then(|id| id.try_into().ok()).map(Parent::X11);
        }
        if cfg!(target_os = "windows") && kind == CStr::from_ptr(kPlatformTypeHWND) {
            return (parent as isize).try_into().ok().map(Parent::Win32);
        }
        if cfg!(target_os = "macos") && kind == CStr::from_ptr(kPlatformTypeNSView) {
            return std::ptr::NonNull::new(parent).map(Parent::AppKit);
        }
        None
    }

    /// Asks the host's run loop for the timer that delivers gestures on Linux. Does
    /// nothing if there is one already or the host has given no frame with a run loop.
    unsafe fn start_pump(&self, attached: &mut Attached) {
        if attached.pump.is_some() {
            return;
        }
        let Some(run_loop) = attached.frame.as_ref().and_then(|frame| frame.cast::<IRunLoop>()) else {
            return;
        };
        let pump = ComWrapper::new(Pump { shared: self.shared.clone(), handler: self.handler.clone(), program: self.program.clone() }).to_com_ptr::<ITimerHandler>();
        if let Some(pump) = pump {
            if run_loop.registerTimer(pump.as_ptr(), PUMP_INTERVAL) == kResultOk {
                attached.pump = Some((run_loop, pump));
            }
        }
    }

    /// Without a run-loop timer on Linux (a host that offers none), gestures are
    /// delivered whenever the host calls this view instead: late, but not only when the
    /// editor closes. Called on the host's main thread, where the view's calls arrive.
    unsafe fn deliver_without_pump(&self) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let waiting = self.attached.try_borrow().is_ok_and(|attached| attached.editor.is_some() && attached.pump.is_none());
        if waiting {
            drain(&self.shared, &self.handler, &self.program);
        }
    }

    fn rect((width, height): (u32, u32)) -> ViewRect {
        ViewRect { left: 0, top: 0, right: width as int32, bottom: height as int32 }
    }
}

/// On Windows and macOS the window runs on the host's main thread, so its wake-up call
/// may hand gestures to the host directly. Never constructed on Linux.
struct MainThread {
    shared: Arc<Shared>,
    handler: Option<ComPtr<IComponentHandler>>,
    program: Option<Arc<Slot>>,
}

// SAFETY: baseview requires `Send` on every platform, but on the platforms that build this
// value the window never leaves the main thread, so it is never used from another one.
unsafe impl Send for MainThread {}

impl IPlugViewTrait for EditorView {
    unsafe fn isPlatformTypeSupported(&self, r#type: FIDString) -> tresult {
        // Any non-null value stands in for the window: only the type is checked.
        if Self::parent(1 as *mut c_void, r#type).is_some() {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn attached(&self, parent: *mut c_void, r#type: FIDString) -> tresult {
        let Some(parent) = Self::parent(parent, r#type) else {
            return kResultFalse;
        };
        let mut attached = self.attached.borrow_mut();
        if attached.editor.is_some() {
            return kResultFalse;
        }

        // On Linux the host's run loop drains the gestures; the wake-up does nothing.
        let mut wake: Box<dyn Fn() + Send> = Box::new(|| {});
        if cfg!(target_os = "linux") {
            self.start_pump(&mut attached);
        } else {
            let direct = MainThread { shared: self.shared.clone(), handler: self.handler.clone(), program: self.program.clone() };
            wake = Box::new(move || {
                let direct = &direct;
                drain(&direct.shared, &direct.handler, &direct.program);
            });
        }

        match Editor::open(parent, self.shared.clone(), crate::editing::editor_params(), self.monitor.clone(), self.size.get(), wake) {
            Ok(editor) => {
                attached.editor = Some(editor);
                kResultOk
            }
            Err(_) => {
                if let Some((run_loop, pump)) = attached.pump.take() {
                    run_loop.unregisterTimer(pump.as_ptr());
                }
                kResultFalse
            }
        }
    }

    unsafe fn removed(&self) -> tresult {
        // Taken out before anything is closed, so the state is not borrowed while the
        // window goes away (closing it can call back into this view on some platforms).
        let (editor, pump) = {
            let mut attached = self.attached.borrow_mut();
            (attached.editor.take(), attached.pump.take())
        };
        // Close the window first, so no new gesture is queued; then deliver the last ones.
        drop(editor);
        if let Some((run_loop, pump)) = pump {
            run_loop.unregisterTimer(pump.as_ptr());
        }
        drain(&self.shared, &self.handler, &self.program);
        kResultOk
    }

    unsafe fn onWheel(&self, _distance: f32) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyDown(&self, _key: char16, _keyCode: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyUp(&self, _key: char16, _keyCode: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        self.deliver_without_pump();
        *size = Self::rect(self.size.get());
        kResultOk
    }

    /// The host resized its window: follow it. The panel rescales to the new size.
    unsafe fn onSize(&self, newSize: *mut ViewRect) -> tresult {
        if newSize.is_null() {
            return kInvalidArgument;
        }
        let rect = &*newSize;
        let (width, height) = ((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32);
        self.size.set((width, height));
        // Not while `attached` or `removed` is running: a host may call this from inside
        // them, and the window then gets its size when it opens.
        if let Ok(attached) = self.attached.try_borrow() {
            if let Some(editor) = attached.editor.as_ref() {
                editor.resize(width, height);
            }
        }
        self.deliver_without_pump();
        kResultOk
    }

    unsafe fn onFocus(&self, _state: TBool) -> tresult {
        self.deliver_without_pump();
        kResultOk
    }

    unsafe fn setFrame(&self, frame: *mut IPlugFrame) -> tresult {
        let mut attached = self.attached.borrow_mut();
        attached.frame = ComRef::from_raw(frame).map(|frame| frame.to_com_ptr());
        // A host may give the frame after `attached`: the timer starts then.
        if cfg!(target_os = "linux") && attached.editor.is_some() && attached.frame.is_some() {
            self.start_pump(&mut attached);
        }
        kResultOk
    }

    unsafe fn canResize(&self) -> tresult {
        kResultTrue
    }

    unsafe fn checkSizeConstraint(&self, rect: *mut ViewRect) -> tresult {
        if rect.is_null() {
            return kInvalidArgument;
        }
        // Any shape within the size limits is accepted; the panel scales to fit it.
        let asked = &mut *rect;
        let (width, height) = sid_editor::constrain_size(asked.right - asked.left, asked.bottom - asked.top);
        asked.right = asked.left + width as int32;
        asked.bottom = asked.top + height as int32;
        kResultOk
    }
}
