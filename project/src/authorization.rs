use crate::ProjectResourceOperation;
use cell_permission::{CapabilityId, ScopePath};
use db::{AssetId, ResourceCatalog};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct AuthorizationRequirement {
    pub capability: CapabilityId,
    pub scope: ScopePath,
}
impl AuthorizationRequirement {
    pub(crate) fn project(catalog: &ResourceCatalog, capability: &str) -> Self {
        Self {
            capability: capability.parse().expect("built-in capability"),
            scope: db::project_scope(catalog).expect("typed project scope"),
        }
    }
    pub(crate) fn asset(catalog: &ResourceCatalog, capability: &str, asset: AssetId) -> Self {
        Self {
            capability: capability.parse().expect("built-in capability"),
            scope: db::asset_scope(catalog, asset).expect("typed asset scope"),
        }
    }
}

pub(crate) fn requirements(
    catalog: &ResourceCatalog,
    operations: &[ProjectResourceOperation],
    capability: &str,
    reverse: bool,
) -> Vec<AuthorizationRequirement> {
    let effect = if reverse {
        match capability {
            "project.resource.create"
            | "project.resource.import"
            | "project.resource.duplicate" => "project.resource.delete",
            "project.resource.delete" => "project.resource.restore",
            "project.resource.restore" => "project.resource.delete",
            _ => capability,
        }
    } else {
        capability
    };
    let mut required = BTreeSet::new();
    // Domain edits are scoped to assets; they do not change the project layout.
    if !capability.starts_with("project.domain.") {
        required.insert(AuthorizationRequirement::project(catalog, effect));
    }
    if !reverse && capability == "project.resource.duplicate" {
        required.insert(AuthorizationRequirement::project(
            catalog,
            "project.resource.create",
        ));
    }
    for operation in operations {
        match operation {
            ProjectResourceOperation::SetAsset { id, before, after } => {
                let (before, after) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                let effect = match (before.is_some(), after.is_some()) {
                    (true, false) => "project.resource.delete",
                    (false, true) if catalog.retired_assets.contains_key(id) => {
                        "project.resource.restore"
                    }
                    (false, true) => "project.resource.create",
                    (true, true) if capability == "project.resource.reconcile" => {
                        "project.domain.commit"
                    }
                    _ => effect,
                };
                required.insert(AuthorizationRequirement::asset(catalog, effect, *id));
                if capability == "project.resource.reconcile"
                    && (before.is_none() || after.is_none())
                {
                    required.insert(AuthorizationRequirement::project(catalog, effect));
                }
            }
            ProjectResourceOperation::SetWorkingCopy { asset, .. }
                if capability.starts_with("project.domain.")
                    || capability == "project.resource.reconcile" =>
            {
                if capability == "project.resource.reconcile"
                    && operations.iter().any(|operation| {
                        matches!(operation, ProjectResourceOperation::SetAsset { id, before, after }
                        if id == asset && (before.is_none() || after.is_none()))
                    })
                {
                    continue;
                }
                required.insert(AuthorizationRequirement::asset(
                    catalog,
                    "project.domain.edit",
                    *asset,
                ));
                if capability == "project.domain.commit"
                    || capability == "project.resource.reconcile"
                {
                    required.insert(AuthorizationRequirement::asset(
                        catalog,
                        "project.domain.commit",
                        *asset,
                    ));
                }
            }
            ProjectResourceOperation::SetEntrypoint { before, after, .. } => {
                required.insert(AuthorizationRequirement::project(
                    catalog,
                    "project.resource.set_entrypoint",
                ));
                for asset in before.iter().chain(after) {
                    required.insert(AuthorizationRequirement::asset(
                        catalog,
                        "project.resource.set_entrypoint",
                        *asset,
                    ));
                    required.insert(AuthorizationRequirement::asset(
                        catalog,
                        "asset.view",
                        *asset,
                    ));
                }
            }
            _ => {}
        }
    }
    required.into_iter().collect()
}
