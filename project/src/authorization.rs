#![allow(dead_code)]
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
            ProjectResourceOperation::SetCheckpoint { before, after, .. } => {
                required.insert(AuthorizationRequirement::project(
                    catalog,
                    "project.checkpoint",
                ));
                for asset in before.iter().chain(after).flat_map(|c| c.revisions.keys()) {
                    required.insert(AuthorizationRequirement::asset(
                        catalog,
                        "asset.view",
                        *asset,
                    ));
                }
            }
            ProjectResourceOperation::ApplyResourceTopology {
                before,
                after,
                bodies,
            } => {
                topology_body_requirements(catalog, before, after, bodies, &mut required);
                let (old, next) = if reverse {
                    (after.as_ref(), before.as_ref())
                } else {
                    (before.as_ref(), after.as_ref())
                };
                required.insert(AuthorizationRequirement::project(catalog, "project.view"));
                for id in old
                    .catalog
                    .assets
                    .keys()
                    .chain(next.catalog.assets.keys())
                    .copied()
                    .collect::<BTreeSet<_>>()
                {
                    let before = old.catalog.assets.get(&id);
                    let after = next.catalog.assets.get(&id);
                    let cap = match (before, after) {
                        (Some(_), None) => Some("project.resource.delete"),
                        (None, Some(_)) => Some(
                            if catalog.retired_assets.contains_key(&id)
                                || old.catalog.retired_assets.contains_key(&id)
                            {
                                "project.resource.restore"
                            } else {
                                "project.resource.create"
                            },
                        ),
                        _ => None,
                    };
                    if let Some(cap) = cap {
                        required.insert(AuthorizationRequirement::project(catalog, cap));
                        required.insert(AuthorizationRequirement::asset(catalog, cap, id));
                        required.insert(AuthorizationRequirement::asset(catalog, "asset.view", id));
                    }
                }
                for role in old
                    .entrypoints
                    .keys()
                    .chain(next.entrypoints.keys())
                    .collect::<BTreeSet<_>>()
                {
                    if old.entrypoints.get(role) != next.entrypoints.get(role) {
                        required.insert(AuthorizationRequirement::project(
                            catalog,
                            "project.resource.set_entrypoint",
                        ));
                        for id in old
                            .entrypoints
                            .get(role)
                            .into_iter()
                            .chain(next.entrypoints.get(role))
                        {
                            required.insert(AuthorizationRequirement::asset(
                                catalog,
                                "project.resource.set_entrypoint",
                                *id,
                            ));
                            required.insert(AuthorizationRequirement::asset(
                                catalog,
                                "asset.view",
                                *id,
                            ));
                        }
                    }
                }
            }
            ProjectResourceOperation::SetFolderAssetPath {
                id,
                before_root,
                after_root,
                before_path,
                after_path,
            } => {
                required.insert(AuthorizationRequirement::project(catalog, "project.view"));
                required.insert(AuthorizationRequirement::asset(catalog, "asset.view", *id));
                let old_parent = before_root.as_str().rsplit_once('/').map(|(p, _)| p);
                let new_parent = after_root.as_str().rsplit_once('/').map(|(p, _)| p);
                let cap = if old_parent == new_parent {
                    "project.resource.rename"
                } else {
                    "project.resource.move"
                };
                // prefix/suffix由窄操作及原Command候选共同验证，不信serialized capability。
                let _ = (before_path, after_path, reverse);
                required.insert(AuthorizationRequirement::project(catalog, cap));
                required.insert(AuthorizationRequirement::asset(catalog, cap, *id));
            }
            ProjectResourceOperation::SetAssetPath {
                id,
                before_path,
                after_path,
                before_display_name,
                after_display_name,
            } => {
                // 路径审阅携原路径；写权限不能代替当前读取授权，正反应用都重验。
                required.insert(AuthorizationRequirement::project(catalog, "project.view"));
                required.insert(AuthorizationRequirement::asset(catalog, "asset.view", *id));
                let (old_path, next_path, old_name, next_name) = if reverse {
                    (
                        after_path,
                        before_path,
                        after_display_name,
                        before_display_name,
                    )
                } else {
                    (
                        before_path,
                        after_path,
                        before_display_name,
                        after_display_name,
                    )
                };
                let old_parent = old_path.as_str().rsplit_once('/').map(|(p, _)| p);
                let next_parent = next_path.as_str().rsplit_once('/').map(|(p, _)| p);
                for (changed, capability) in [
                    (
                        old_path != next_path,
                        if old_parent == next_parent {
                            "project.resource.rename"
                        } else {
                            "project.resource.move"
                        },
                    ),
                    (old_name != next_name, "project.resource.rename"),
                ] {
                    if changed {
                        required.insert(AuthorizationRequirement::project(catalog, capability));
                        required.insert(AuthorizationRequirement::asset(catalog, capability, *id));
                    }
                }
            }
            ProjectResourceOperation::SetAsset { id, before, after } => {
                let (before, after) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                let effect = match (before.is_some(), after.is_some()) {
                    (true, false) => "project.resource.delete",
                    (false, true)
                        if effect == "project.resource.restore"
                            || catalog.retired_assets.contains_key(id) =>
                    {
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
            | ProjectResourceOperation::ApplyDomainDelta { asset, .. }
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

/// Recovery history is untrusted input. Derive minimum write capabilities from
/// actual reversible operations rather than accepting a serialized capability
/// name as proof that a metadata/content/layout mutation was authorized.
pub(crate) fn history_minimum_requirements(
    catalog: &ResourceCatalog,
    operations: &[ProjectResourceOperation],
    reverse: bool,
) -> Vec<AuthorizationRequirement> {
    let mut required = BTreeSet::new();
    for operation in operations {
        match operation {
            ProjectResourceOperation::SetCheckpoint { before, after, .. } => {
                required.insert(AuthorizationRequirement::project(catalog, "project.checkpoint"));
                for asset in before.iter().chain(after).flat_map(|c| c.revisions.keys()) {
                    required.insert(AuthorizationRequirement::asset(catalog, "asset.view", *asset));
                }
            }
            ProjectResourceOperation::ApplyResourceTopology{before,after,bodies}=>{
                topology_body_requirements(catalog, before, after, bodies, &mut required);
                let (old,next)=if reverse{(after.as_ref(),before.as_ref())}else{(before.as_ref(),after.as_ref())};
                required.insert(AuthorizationRequirement::project(catalog,"project.view"));
                for id in old.catalog.assets.keys().chain(next.catalog.assets.keys()).copied().collect::<BTreeSet<_>>(){
                    let before=old.catalog.assets.get(&id);let after=next.catalog.assets.get(&id);
                    let cap=match(before,after){(Some(_),None)=>Some("project.resource.delete"),(None,Some(_))=>Some(if catalog.retired_assets.contains_key(&id)||old.catalog.retired_assets.contains_key(&id){"project.resource.restore"}else{"project.resource.create"}),_=>None};
                    if let Some(cap)=cap{required.insert(AuthorizationRequirement::project(catalog,cap));required.insert(AuthorizationRequirement::asset(catalog,cap,id));required.insert(AuthorizationRequirement::asset(catalog,"asset.view",id));}
                }
                for role in old.entrypoints.keys().chain(next.entrypoints.keys()).collect::<BTreeSet<_>>(){if old.entrypoints.get(role)!=next.entrypoints.get(role){required.insert(AuthorizationRequirement::project(catalog,"project.resource.set_entrypoint"));for id in old.entrypoints.get(role).into_iter().chain(next.entrypoints.get(role)){required.insert(AuthorizationRequirement::asset(catalog,"project.resource.set_entrypoint",*id));required.insert(AuthorizationRequirement::asset(catalog,"asset.view",*id));}}}
            }
            ProjectResourceOperation::SetFolderAssetPath{id,before_root,after_root,before_path,after_path}=>{
                required.insert(AuthorizationRequirement::project(catalog,"project.view"));
                required.insert(AuthorizationRequirement::asset(catalog,"asset.view",*id));
                let old_parent=before_root.as_str().rsplit_once('/').map(|(p,_)|p);
                let new_parent=after_root.as_str().rsplit_once('/').map(|(p,_)|p);
                let cap=if old_parent==new_parent{"project.resource.rename"}else{"project.resource.move"};
                // prefix/suffix由窄操作及原Command候选共同验证，不信serialized capability。
                let _=(before_path,after_path,reverse);
                required.insert(AuthorizationRequirement::project(catalog,cap));
                required.insert(AuthorizationRequirement::asset(catalog,cap,*id));
            }
            ProjectResourceOperation::SetAssetPath { id, before_path, after_path, before_display_name, after_display_name } => {
                // 不信历史中自报的读能力；从实际窄操作重建最低读取要求。
                required.insert(AuthorizationRequirement::project(catalog, "project.view"));
                required.insert(AuthorizationRequirement::asset(catalog, "asset.view", *id));
                let (old_path, next_path, old_name, next_name) = if reverse { (after_path, before_path, after_display_name, before_display_name) } else { (before_path, after_path, before_display_name, after_display_name) };
                let old_parent = old_path.as_str().rsplit_once('/').map(|(p, _)| p);
                let next_parent = next_path.as_str().rsplit_once('/').map(|(p, _)| p);
                for (changed, capability) in [
                    (old_path != next_path, if old_parent == next_parent { "project.resource.rename" } else { "project.resource.move" }),
                    (old_name != next_name, "project.resource.rename"),
                ] {
                    if changed {
                        required.insert(AuthorizationRequirement::project(catalog, capability));
                        required.insert(AuthorizationRequirement::asset(catalog, capability, *id));
                    }
                }
            }
            ProjectResourceOperation::SetAsset { id, before, after } => {
                let (before, after) = if reverse { (after, before) } else { (before, after) };
                match (before, after) {
                    (None, Some(_)) => {
                        let capability = if catalog.retired_assets.contains_key(id) { "project.resource.restore" } else { "project.resource.create" };
                        required.insert(AuthorizationRequirement::project(catalog, capability));
                        required.insert(AuthorizationRequirement::asset(catalog, capability, *id));
                    }
                    (Some(_), None) => {
                        required.insert(AuthorizationRequirement::project(catalog, "project.resource.delete"));
                        required.insert(AuthorizationRequirement::asset(catalog, "project.resource.delete", *id));
                    }
                    (Some(before), Some(after)) => {
                        let before_parent = before.path.as_str().rsplit_once('/').map(|(parent, _)| parent);
                        let after_parent = after.path.as_str().rsplit_once('/').map(|(parent, _)| parent);
                        let path_capability = if before_parent == after_parent { "project.resource.rename" } else { "project.resource.move" };
                        for (changed, capability) in [(before.path != after.path, path_capability), (before.display_name != after.display_name, "project.resource.rename")] {
                            if changed {
                                required.insert(AuthorizationRequirement::project(catalog, capability));
                                required.insert(AuthorizationRequirement::asset(catalog, capability, *id));
                            }
                        }
                        if before.current_revision != after.current_revision {
                            required.insert(AuthorizationRequirement::asset(catalog, "project.domain.commit", *id));
                        }
                    }
                    _ => {}
                }
            }
            ProjectResourceOperation::SetWorkingCopy { asset, .. } => {
                if !operations.iter().any(|operation| matches!(operation, ProjectResourceOperation::SetAsset { id, before, after } if id == asset && (before.is_none() || after.is_none()))) {
                    required.insert(AuthorizationRequirement::asset(catalog, "project.domain.edit", *asset));
                }
            }
            ProjectResourceOperation::ApplyDomainDelta { asset, .. } => { required.insert(AuthorizationRequirement::asset(catalog, "project.domain.edit", *asset)); }
            ProjectResourceOperation::SetProjectMetadata { .. } => { required.insert(AuthorizationRequirement::project(catalog, "project.settings.edit")); }
            _ => {}
        }
    }
    required.into_iter().collect()
}

/// Reconstruct minimum authorization from both actual topology endpoints.
/// Lifecycle permissions remain unchanged; edits of an existing body require domain.edit.
fn topology_body_requirements(
    catalog: &ResourceCatalog,
    before: &crate::ProjectResourceTopologyState,
    after: &crate::ProjectResourceTopologyState,
    bodies: &[crate::ProjectResourceBodyTransition],
    required: &mut BTreeSet<AuthorizationRequirement>,
) {
    for body in bodies {
        if before.catalog.assets.contains_key(&body.owner)
            && after.catalog.assets.contains_key(&body.owner)
            && body.before.is_some()
            && body.after.is_some()
        {
            required.insert(AuthorizationRequirement::asset(
                catalog,
                "project.domain.edit",
                body.owner,
            ));
            for edge in before
                .catalog
                .dependencies
                .iter()
                .chain(&after.catalog.dependencies)
                .filter(|edge| edge.source == body.owner)
            {
                required.insert(AuthorizationRequirement::asset(
                    catalog,
                    "asset.view",
                    edge.target,
                ));
            }
        }
    }
}
