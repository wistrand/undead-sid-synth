//! What UndeadSID is apart from any host: its parameters (`params`), its factory patches
//! (`patches`) and an instrument played from the two (`player`).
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
#[cfg(feature = "tune")]
pub mod tune;
