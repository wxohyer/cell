//! Bevy-inspired lightweight ECS core used across the workspace.
//!
//! The `core` crate provides a minimal, composable framework with the
//! following building blocks:
//! - [`App`]: the application entry point that owns the [`World`] and [`Schedule`].
//! - [`World`]: entity/component storage plus shared resources.
//! - [`System`] and [`SystemStage`]: logic units scheduled each frame.
//! - [`Plugin`]: modular configuration that extends the [`App`].
//!
//! The design mirrors the architecture of the Bevy game engine, but keeps the
//! implementation compact so that other crates in this repository can quickly
//! bootstrap interactive demos and tooling.

pub mod core;

pub use core::{App, Component, Entity, Plugin, Resource, Schedule, System, SystemStage, World};
