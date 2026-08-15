//! Platform-neutral foundation services used across the Cell workspace.
//!
//! [`ecs`] contains the existing lightweight ECS. Runtime control variables
//! and commands live in the sibling [`control`] module so both systems remain
//! independent from UI, rendering, networking, and platform event loops.

pub mod control;
pub mod ecs;

pub use ecs::{App, Component, Entity, Plugin, Resource, Schedule, System, SystemStage, World};
