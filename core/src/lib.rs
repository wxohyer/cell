// Bevy-inspired lightweight ECS core used across the workspace. The crate
// exposes a tiny set of building blocks (`App`, `World`, `System`, `Plugin`,
// `Schedule`) that mirror Bevy’s architecture while remaining easy to reason
// about for editor utilities.

pub mod core;

pub use core::{App, Component, Entity, Plugin, Resource, Schedule, System, SystemStage, World};
