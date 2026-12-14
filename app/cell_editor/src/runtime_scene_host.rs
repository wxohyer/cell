//! Author-input adapter to the single shared Scene Host.
#[cfg(test)]
use crate::run_compile::{PreparedRunInput, frozen_reference};
#[cfg(test)]
use crate::run_input::{FrozenAssetKey, FrozenRunAsset};
#[cfg(test)]
use blueprint::*;
#[cfg(test)]
use cell_3d::{asset::*, document::*, projection::*};
#[cfg(test)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(test)]
use cell_player::ApplicationHost;
pub use cell_player::runtime_scene_host::*;
#[cfg(test)]
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
#[cfg(test)]
use std::{collections::BTreeMap, sync::Arc};
#[cfg(test)]
#[path = "runtime_scene_host/library_animator/tests.rs"]
mod library_animator_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_scene_host/tests.rs"]
mod tests;
