//! Editor compatibility adapter for the existing saved resource-exchange export.
//! Actual freezing, compilation, archive verification and report encoding are shared.
#[cfg(test)]
use crate::run_input::{FrozenRunInput, RunInputLimits, RunReadPolicy};
use blueprint::HostOperationSpec;
use cell_blueprint_function::LibraryTarget;
#[cfg(test)]
use cell_project::SavedResourcePackageExport;
use cell_project::{ProjectRevision, ProjectSessionPort};
pub use cell_publish::legacy_release::*;
use cell_storage::OperationContext;
#[cfg(test)]
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
#[cfg(test)]
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) fn publication_contracts() -> cell_publish::PublishContracts<'static> {
    cell_publish::PublishContracts {
        builtin_catalog: crate::builtin_function_libraries::catalog(),
        supports_function_profile:
            crate::application_runtime_host::supports_function_release_profile,
        authorize_builtin: |catalog, call| {
            crate::builtin_function_libraries::authorize(catalog, call).map_err(|e| e.to_string())
        },
    }
}
pub(crate) async fn publish_saved_main(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    target: LibraryTarget,
    trusted_host_specs: &[HostOperationSpec],
    context: OperationContext,
) -> Result<RunRelease, String> {
    cell_publish::legacy_release::publish_saved_main(
        session,
        expected,
        target,
        trusted_host_specs,
        publication_contracts(),
        context,
    )
    .await
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "run_release_tests.rs"]
mod tests;
