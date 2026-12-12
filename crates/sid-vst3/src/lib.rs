//! UndeadSID VST3 instrument: module entry points and the class factory.
//!
//! The sound is `sid-instrument` from the undead-sid repository. This crate carries host
//! events, parameters and audio buffers to and from it.

// The VST3 bindings keep the C++ names.
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]
// Every trait method of the bindings is an unsafe fn called by the host across FFI.
#![allow(clippy::missing_safety_doc)]

mod controller;
pub mod params;
mod processor;
pub mod state;
mod util;
#[cfg(feature = "gui")]
mod link;
#[cfg(feature = "gui")]
pub mod editing;
#[cfg(feature = "gui")]
pub mod patches;
#[cfg(feature = "gui")]
mod view;

use std::ffi::{c_void, CStr};

use vst3::Steinberg::Vst::SDKVersionString;
use vst3::Steinberg::*;
use vst3::{Class, ComWrapper};

use controller::Controller;
use processor::Processor;
use util::copy_cstring;

/// Shown in the host's plugin list. Never contains "VST" (trademark, see agent_docs/gotchas.md).
const PLUGIN_NAME: &str = "UndeadSID";
const VENDOR: &str = "UndeadSID";
const URL: &str = "https://github.com/wistrand/undead-sid";
const VERSION: &str = env!("CARGO_PKG_VERSION");

// Class categories from the SDK headers (kVstAudioEffectClass, kVstComponentControllerClass).
// They are C macros, so the bindings do not carry them.
const AUDIO_EFFECT_CLASS: &str = "Audio Module Class";
const CONTROLLER_CLASS: &str = "Component Controller Class";
/// Makes hosts list the plugin as an instrument.
const SUB_CATEGORIES: &str = "Instrument|Synth";

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

impl Factory {
    /// (class ID, category, sub categories) per class index.
    fn class(index: int32) -> Option<(TUID, &'static str, &'static str)> {
        match index {
            0 => Some((Processor::CID, AUDIO_EFFECT_CLASS, SUB_CATEGORIES)),
            1 => Some((Controller::CID, CONTROLLER_CLASS, "")),
            _ => None,
        }
    }
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        if info.is_null() {
            return kInvalidArgument;
        }
        let info = &mut *info;
        copy_cstring(VENDOR, &mut info.vendor);
        copy_cstring(URL, &mut info.url);
        copy_cstring("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> int32 {
        2
    }

    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        let Some((cid, category, _)) = Self::class(index) else {
            return kInvalidArgument;
        };
        if info.is_null() {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_cstring(PLUGIN_NAME, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        let instance = match *(cid as *const TUID) {
            Processor::CID => ComWrapper::new(Processor::new()).to_com_ptr::<FUnknown>(),
            Controller::CID => ComWrapper::new(Controller::new()).to_com_ptr::<FUnknown>(),
            _ => None,
        };
        let Some(instance) = instance else {
            *obj = std::ptr::null_mut();
            return kInvalidArgument;
        };
        // queryInterface takes the reference the host receives; `instance` drops its own.
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *const TUID, obj)
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: int32, info: *mut PClassInfo2) -> tresult {
        let Some((cid, category, sub_categories)) = Self::class(index) else {
            return kInvalidArgument;
        };
        if info.is_null() {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_cstring(PLUGIN_NAME, &mut info.name);
        info.classFlags = 0;
        copy_cstring(sub_categories, &mut info.subCategories);
        copy_cstring(VENDOR, &mut info.vendor);
        copy_cstring(VERSION, &mut info.version);
        let sdk = CStr::from_ptr(SDKVersionString).to_str().unwrap_or("VST 3.8.0");
        copy_cstring(sdk, &mut info.sdkVersion);
        kResultOk
    }
}

// Module entry points. The names are fixed by the VST 3 SDK and differ per platform; hosts
// refuse the module when a mandatory one is missing.

#[cfg(target_os = "windows")]
#[no_mangle]
pub extern "system" fn InitDll() -> bool {
    true
}

#[cfg(target_os = "windows")]
#[no_mangle]
pub extern "system" fn ExitDll() -> bool {
    true
}

// Lowercase on macOS, unlike the other platforms and unlike the vst3 crate's example.
#[cfg(target_os = "macos")]
#[no_mangle]
pub extern "system" fn bundleEntry(_bundle_ref: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
pub extern "system" fn bundleExit() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
pub extern "system" fn ModuleEntry(_library_handle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
pub extern "system" fn ModuleExit() -> bool {
    true
}

#[no_mangle]
pub extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .map_or(std::ptr::null_mut(), |factory| factory.into_raw())
}
