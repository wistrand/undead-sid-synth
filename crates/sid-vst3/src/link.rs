//! How the processor's display data reaches the controller.
//!
//! VST3 keeps the two apart and lets them talk only through host messages. When the host
//! connects them, the processor sends the address of its `Monitor` and its process ID.
//! The controller takes the address only if it runs in that same process; a host that
//! runs the two in different processes gets an editor with an empty monitor.

use std::ffi::{c_void, CStr};
use std::ptr;
use std::sync::Arc;

use sid_editor::monitor::Monitor;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{ComPtr, ComRef};

const MESSAGE: &CStr = c"UndeadSID.monitor";
const PROCESS: &CStr = c"process";
const ADDRESS: &CStr = c"address";

/// Main thread, from the processor's `connect`.
pub unsafe fn send(host: &Option<ComPtr<IHostApplication>>, other: *mut IConnectionPoint, monitor: &Arc<Monitor>) {
    let (Some(host), Some(other)) = (host, ComRef::from_raw(other)) else {
        return;
    };
    let (mut class, mut interface) = (IMessage_iid, IMessage_iid);
    let mut object: *mut c_void = ptr::null_mut();
    if host.createInstance(&mut class, &mut interface, &mut object) != kResultOk {
        return;
    }
    // The host hands over one reference; dropping `message` releases it.
    let Some(message) = ComPtr::from_raw(object as *mut IMessage) else {
        return;
    };
    message.setMessageID(MESSAGE.as_ptr());
    if let Some(attributes) = ComRef::from_raw(message.getAttributes()) {
        attributes.setInt(PROCESS.as_ptr(), std::process::id() as int64);
        attributes.setInt(ADDRESS.as_ptr(), Arc::as_ptr(monitor) as usize as int64);
        // Delivered before this returns, while the processor still holds its monitor.
        other.notify(message.as_ptr());
    }
}

/// Main thread, from the controller's `notify`.
pub unsafe fn receive(message: *mut IMessage) -> Option<Arc<Monitor>> {
    let message = ComRef::from_raw(message)?;
    let id = message.getMessageID();
    if id.is_null() || CStr::from_ptr(id) != MESSAGE {
        return None;
    }
    let attributes = ComRef::from_raw(message.getAttributes())?;
    let (mut process, mut address): (int64, int64) = (0, 0);
    if attributes.getInt(PROCESS.as_ptr(), &mut process) != kResultOk || attributes.getInt(ADDRESS.as_ptr(), &mut address) != kResultOk {
        return None;
    }
    if process != std::process::id() as int64 || address == 0 {
        return None;
    }
    let monitor = address as usize as *const Monitor;
    // SAFETY: same process, and the sender holds an `Arc` to this address for the whole
    // call, so it is a live `Arc<Monitor>`; take a reference of our own.
    Arc::increment_strong_count(monitor);
    Some(Arc::from_raw(monitor))
}
