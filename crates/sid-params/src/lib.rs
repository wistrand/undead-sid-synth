//! What UndeadSID is apart from any host: its parameters (`params`), its factory patches
//! (`patches`) and an instrument played from the two (`player`). Also what a dropped tune
//! or patch bank becomes (`tune`, `program`) and a writer for the archive an export is
//! handed over in (`zip`).
//!
//! The VST3 plugin, the standalone player and the web page all build on this crate, so a
//! parameter ID or a patch means the same in each. The rules about never changing a
//! published ID are in `params.rs`.

#[cfg(feature = "editor")]
pub mod editing;
pub mod params;
pub mod patches;
pub mod player;
pub mod program;
pub mod ableton;
pub mod chips;
pub mod deflate;
pub mod grains;
pub mod reaper;
#[cfg(feature = "tune")]
pub mod export;
#[cfg(feature = "tune")]
pub mod preview;
#[cfg(feature = "tune")]
pub mod songfile;
#[cfg(feature = "tune")]
pub mod tune;
pub mod zip;
