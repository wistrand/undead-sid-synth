//! The edit controller: tells the host which parameters exist and holds their values for
//! the generic editor. The host carries parameter changes to the processor; the only
//! thing the processor tells it directly is where the monitor's display data is.

use std::cell::RefCell;
use std::ffi::c_char;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{uid, Class, ComPtr, ComRef};

use crate::params::{self, Kind};
use crate::state;
use crate::util::copy_wstring;

pub struct Controller {
    /// Normalized values as `f64` bits, by parameter index. Atomic and shared because the
    /// editor window reads and writes them, on Linux from its own thread.
    values: Arc<[AtomicU64]>,
    /// The host's edit callbacks, for the editor's gestures.
    handler: RefCell<Option<ComPtr<IComponentHandler>>>,
    /// The factory patch last chosen in the editor, kept across closing and reopening it.
    #[cfg(feature = "gui")]
    patch: Arc<std::sync::atomic::AtomicUsize>,
    /// The processor's display data, once the host has connected the two.
    #[cfg(feature = "gui")]
    monitor: RefCell<Option<Arc<sid_editor::monitor::Monitor>>>,
    /// The processor's program slot, likewise: where the editor puts a tune patch's program.
    #[cfg(feature = "gui")]
    program: RefCell<Option<Arc<sid_params::program::Slot>>>,
    /// What the editor keeps across closing and reopening: the program of the sound in
    /// hand, set here when a project loads, and the tune in its patch list.
    #[cfg(feature = "gui")]
    kept: Arc<sid_editor::Kept>,
}

impl Class for Controller {
    type Interfaces = (IEditController, IConnectionPoint, IMidiMapping);
}

/// VST3 has no pitch-bend event: the host asks which parameter the wheel drives and then
/// sends it as ordinary parameter changes, sample offsets included.
impl IMidiMappingTrait for Controller {
    unsafe fn getMidiControllerAssignment(
        &self,
        busIndex: int32,
        _channel: int16,
        midiControllerNumber: CtrlNumber,
        id: *mut ParamID,
    ) -> tresult {
        if busIndex != 0 || id.is_null() || midiControllerNumber as ControllerNumbers != ControllerNumbers_::kPitchBend {
            return kResultFalse;
        }
        *id = params::PITCH_BEND;
        kResultOk
    }
}

impl IConnectionPointTrait for Controller {
    unsafe fn connect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }

    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }

    unsafe fn notify(&self, message: *mut IMessage) -> tresult {
        #[cfg(feature = "gui")]
        if let Some((monitor, program)) = crate::link::receive(message) {
            *self.monitor.borrow_mut() = Some(monitor);
            *self.program.borrow_mut() = Some(program);
            return kResultOk;
        }
        let _ = message;
        kResultFalse
    }
}

impl Controller {
    /// Never change once a build has been published. DAW projects store it.
    pub const CID: TUID = uid(0xB57C4162, 0x2D2A837C, 0x00E85C60, 0x93D11C9D);

    pub fn new() -> Controller {
        Controller {
            // A new instance opens with the start patch; a project's state replaces it.
            values: sid_params::patches::start_plain().iter().enumerate().map(|(index, plain)| AtomicU64::new(params::def(index).map_or(0.0, |d| d.to_normalized(*plain)).to_bits())).collect(),
            handler: RefCell::new(None),
            #[cfg(feature = "gui")]
            patch: Arc::new(std::sync::atomic::AtomicUsize::new(sid_params::patches::start())),
            #[cfg(feature = "gui")]
            monitor: RefCell::new(None),
            #[cfg(feature = "gui")]
            program: RefCell::new(None),
            #[cfg(feature = "gui")]
            kept: Arc::default(),
        }
    }
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for Controller {
    /// The host hands over the processor's state after loading it, so the controls show
    /// what the processor plays. A bad state leaves the controls as they are.
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        let Ok(loaded) = state::read(state) else {
            return kResultFalse;
        };
        #[cfg(feature = "gui")]
        {
            let held = loaded.program.as_ref().map(sid_params::program::encode);
            self.kept.set_program(sid_editor::ProgramChoice { held, on: held.is_some() });
            self.kept.set_label(&loaded.label);
            // A project's values are named by the patch they equal, and else by INIT with
            // the edited mark, as before there was a start patch.
            self.patch.store(0, Ordering::Relaxed);
        }
        for (index, value) in loaded.plain.iter().enumerate() {
            if let Some(def) = params::def(index) {
                self.values[index].store(def.to_normalized(*value).to_bits(), Ordering::Relaxed);
            }
        }
        kResultOk
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> int32 {
        params::COUNT as int32
    }

    unsafe fn getParameterInfo(&self, paramIndex: int32, info: *mut ParameterInfo) -> tresult {
        let Some(def) = usize::try_from(paramIndex).ok().and_then(params::def) else {
            return kInvalidArgument;
        };
        if info.is_null() {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.id = def.id;
        copy_wstring(def.title, &mut info.title);
        copy_wstring(def.short, &mut info.shortTitle);
        copy_wstring(def.units, &mut info.units);
        info.stepCount = def.steps();
        info.defaultNormalizedValue = def.default_normalized();
        info.unitId = 0;
        let mut flags = ParameterInfo_::ParameterFlags_::kCanAutomate;
        // Envelope times are labeled too but stay sliders: a 16-entry menu is worse to use.
        if matches!(def.kind, Kind::Choice(_)) {
            flags |= ParameterInfo_::ParameterFlags_::kIsList;
        }
        info.flags = flags as int32;
        kResultOk
    }

    unsafe fn getParamStringByValue(
        &self,
        id: ParamID,
        valueNormalized: ParamValue,
        string: *mut String128,
    ) -> tresult {
        let Some(def) = params::index_of(id).and_then(params::def) else {
            return kInvalidArgument;
        };
        if string.is_null() {
            return kInvalidArgument;
        }
        copy_wstring(&def.display(valueNormalized), &mut *string);
        kResultOk
    }

    unsafe fn getParamValueByString(
        &self,
        id: ParamID,
        string: *mut TChar,
        valueNormalized: *mut ParamValue,
    ) -> tresult {
        let Some(def) = params::index_of(id).and_then(params::def) else {
            return kInvalidArgument;
        };
        if string.is_null() || valueNormalized.is_null() {
            return kInvalidArgument;
        }
        let mut len = 0;
        while len < 127 && *string.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(string as *const u16, len));
        match def.parse(&text) {
            Some(value) => {
                *valueNormalized = value;
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn normalizedParamToPlain(&self, id: ParamID, valueNormalized: ParamValue) -> ParamValue {
        match params::index_of(id).and_then(params::def) {
            Some(def) => def.to_plain(valueNormalized) as ParamValue,
            None => valueNormalized,
        }
    }

    unsafe fn plainParamToNormalized(&self, id: ParamID, plainValue: ParamValue) -> ParamValue {
        match params::index_of(id).and_then(params::def) {
            Some(def) if plainValue.is_finite() => def.to_normalized(plainValue.round() as i32),
            _ => 0.0,
        }
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        params::index_of(id).map_or(0.0, |index| f64::from_bits(self.values[index].load(Ordering::Relaxed)))
    }

    unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
        match params::index_of(id) {
            Some(index) => {
                let value = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
                self.values[index].store(value.to_bits(), Ordering::Relaxed);
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        *self.handler.borrow_mut() = ComRef::from_raw(handler).map(|handler| handler.to_com_ptr());
        kResultOk
    }

    #[cfg(feature = "gui")]
    unsafe fn createView(&self, name: *const c_char) -> *mut IPlugView {
        if name.is_null() || std::ffi::CStr::from_ptr(name) != std::ffi::CStr::from_ptr(ViewType::kEditor) {
            return ptr::null_mut();
        }
        let shared = sid_editor::Shared::new(self.values.clone(), self.patch.clone(), self.kept.clone());
        let view = crate::view::EditorView::new(shared, self.handler.borrow().clone(), self.monitor.borrow().clone(), self.program.borrow().clone());
        vst3::ComWrapper::new(view).to_com_ptr::<IPlugView>().map_or(ptr::null_mut(), |view| view.into_raw())
    }

    /// Without the editor the host shows its generic controls.
    #[cfg(not(feature = "gui"))]
    unsafe fn createView(&self, _name: *const c_char) -> *mut IPlugView {
        ptr::null_mut()
    }
}
