//! Fixed-size string copies into host structs. No allocation.

use std::ffi::c_char;

use vst3::Steinberg::Vst::TChar;

/// Copies `src` into `dst` as a NUL-terminated C string, truncating if needed.
pub fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let Some(room) = dst.len().checked_sub(1) else {
        return;
    };
    let bytes = src.as_bytes();
    let len = bytes.len().min(room);
    for (d, s) in dst.iter_mut().zip(&bytes[..len]) {
        *d = *s as c_char;
    }
    dst[len] = 0;
}

/// Copies `src` into `dst` as a NUL-terminated UTF-16 string, truncating if needed.
pub fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let Some(room) = dst.len().checked_sub(1) else {
        return;
    };
    let mut len = 0;
    for unit in src.encode_utf16().take(room) {
        dst[len] = unit as TChar;
        len += 1;
    }
    dst[len] = 0;
}
