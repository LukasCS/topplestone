//! Contraptions: hinges, axles, wheels, ropes and rails on what the player built, so that
//! gates, windmills, cranes, wrecking balls and carts work. And stamps: a building that is
//! copied, turned, mirrored and saved as a file of a pack.
//!
//! Everything is made of the same voxels as the rest of the world. A part is built where the
//! player points ([`Machines::fit`], [`Machines::place`]). Nothing moves until he uses it
//! ([`Machines::use_part`]): then the voxels that hang on the part are found, taken out of the
//! world and become a body of the physics, joined to the rest. A gate that is shut again, or a
//! machine that is parked, becomes ordinary ground.
//!
//! The order of calls in one step of the simulation:
//!
//! 1. edits and `tp_break` as always; after `Bodies::add` for each loose piece:
//!    [`Machines::came_loose`]; after a body fell apart: [`Machines::body_split`]
//! 2. [`Machines::step`]
//! 3. `Bodies::step`
//! 4. for each body that lands: write its voxels, then [`Machines::landed`], then remove it;
//!    for each body that is gone: [`Machines::forget_body`]

mod defs;
mod find;
mod machines;
mod place;
mod rails;
mod run;
mod show;
mod stamp;
mod start;

pub use defs::{Kind, PartDef, Parts, Problem};
pub use machines::{Arm, Event, Host, Machines, Moved, News, Part, PartId, Rope, RopeEnd, Site, Spot};
pub use place::Fit;
pub use rails::{OnRail, Ride};
pub use run::{MAX_ROPE, ROPE_STRENGTH};
pub use show::Block;
pub use stamp::{Pasted, Stamp, StampError, StampPart, StampRope};
pub use start::{Group, Plan, Refused};
