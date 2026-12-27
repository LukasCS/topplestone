//! Mod scripts: WASM modules that hear events and give back actions (design chapter 14.3).
//!
//! [`ScriptHost`] runs the scripts of all packs. The game shows it the world through the trait
//! [`ScriptWorld`], calls [`ScriptHost::tick`] 20 times per second and does the [`Action`]s that
//! come back. Scripts have no files, no network and no clock. A broken or hostile script only
//! stops itself.
//!
//! [`vox`] turns MagicaVoxel models into pack files. [`files`] finds scripts in the pack folder.
//! [`practice`] is a small world for tests and for the tool `tp_mod`.
//!
//! This crate does not know `tp_core`. `docs/MODDING.md` is the guide for people who make mods.

mod calls;
pub mod files;
mod host;
mod limits;
pub mod picture;
pub mod practice;
mod types;
pub mod vox;
mod wire;
mod world;

pub use calls::Level;
pub use glam;
pub use host::{API, Message, OLDEST_API, ScriptHost, ScriptInfo, ScriptSave, ScriptState};
pub use limits::Limits;
pub use types::*;
pub use world::ScriptWorld;