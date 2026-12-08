//! Editor-only execution context around the unique shared publication compiler.
#[cfg(test)]
mod shared;
#[cfg(test)]
pub(crate) mod test_support;
use crate::run_input::FrozenRunInput;
#[cfg(test)]
use crate::run_input::{FrozenAssetKey, FrozenRunAsset};
use blueprint::HostOperationSpec;
#[cfg(test)]
use blueprint::{CompiledProgram, ObjectKind, ResourceKind, ResourceVersion, SourceOwner};
#[cfg(test)]
use blueprint_editor::{BlueprintDefinition, CompileModuleKind};
#[cfg(test)]
use db::AssetKind;
use std::{collections::BTreeMap, sync::Arc};

pub use cell_publish::compile::{CompiledRunInput, RunEntryKind, frozen_reference};

pub struct PreparedRunInput {
    pub compiled: CompiledRunInput,
    pub function_libraries: Arc<crate::frozen_function_input::PreparedFunctionLibraries>,
    pub sync_functions: Arc<crate::frozen_sync_input::PreparedSyncLibraries>,
    pub scenes: BTreeMap<
        cell_publish::input::FrozenAssetKey,
        Arc<crate::frozen_scene_input::PreparedSceneRuntimeInput>,
    >,
    pub trial_graph: Option<cell_publish::compile::TrialSelection>,
}
impl std::ops::Deref for PreparedRunInput {
    type Target = CompiledRunInput;
    fn deref(&self) -> &Self::Target {
        &self.compiled
    }
}
impl std::ops::DerefMut for PreparedRunInput {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.compiled
    }
}
impl From<CompiledRunInput> for PreparedRunInput {
    fn from(compiled: CompiledRunInput) -> Self {
        Self {
            compiled,
            function_libraries: Arc::default(),
            sync_functions: Arc::default(),
            scenes: BTreeMap::new(),
            trial_graph: None,
        }
    }
}
pub fn prepare_run(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
) -> Result<PreparedRunInput, String> {
    cell_publish::compile::prepare_run(input, specs, crate::builtin_function_libraries::catalog())
        .map(Into::into)
}
pub fn prepare_graph_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    context: crate::blueprint_actions::BlueprintEditContext,
) -> Result<PreparedRunInput, String> {
    prepare_graph_trial_from_entry(input, specs, context, None)
}
pub fn prepare_graph_trial_from_entry(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    context: crate::blueprint_actions::BlueprintEditContext,
    selected: Option<blueprint_editor::NodeId>,
) -> Result<PreparedRunInput, String> {
    let blueprint_editor::GraphTarget::Definition { definition, graph } = context.graph;
    let selection = cell_publish::compile::TrialSelection {
        project: context.project,
        asset: context.asset,
        project_revision: context.project_revision,
        document_revision: context.document_revision,
        definition,
        graph,
        selected,
    };
    prepare_graph_trial_selection(input, specs, selection)
}

/// Neutral entry shared with non-Widget Hosts. The compatibility GUI wrapper
/// above converts its view context once and uses this identical compiler path.
pub fn prepare_graph_trial_selection(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    selection: cell_publish::compile::TrialSelection,
) -> Result<PreparedRunInput, String> {
    let mut prepared: PreparedRunInput = cell_publish::compile::prepare_graph_trial(
        input,
        specs,
        crate::builtin_function_libraries::catalog(),
        selection,
    )?
    .into();
    prepared.trial_graph = Some(selection);
    Ok(prepared)
}

pub fn prepare_interactive_graph_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    selection: cell_publish::compile::TrialSelection,
) -> Result<PreparedRunInput, String> {
    let mut prepared: PreparedRunInput = cell_publish::compile::prepare_interactive_graph_trial(
        input,
        specs,
        crate::builtin_function_libraries::catalog(),
        selection,
    )?
    .into();
    prepared.trial_graph = Some(selection);
    Ok(prepared)
}

#[cfg(test)]
#[path = "run_compile/shared_tests.rs"]
mod shared_tests;
