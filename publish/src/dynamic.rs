//! Explicit dynamic resource selections use the same saved reader and baseline.
use crate::{
    build::{PublishOptions, RuntimePublication},
    input::{FrozenRunInput, RunInputLimits, RunReadPolicy},
};
use cell_project::{ProjectRevision, ProjectSessionPort};
use cell_release::{DynamicResourceSet, ResourceKey};
use cell_storage::OperationContext;
use db::{AssetId, BlobId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Assets selectable by the published program, not paths to query at runtime.
/// Dependencies are frozen transitively through the existing domain adapters.
#[derive(Clone, Debug)]
pub struct DynamicResourceSelection {
    pub id: String,
    pub assets: Vec<AssetId>,
}

pub async fn publish_saved_main_with_dynamic(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    options: PublishOptions<'_>,
    selections: &[DynamicResourceSelection],
    context: OperationContext,
) -> Result<RuntimePublication, String> {
    if selections.len() > 256 {
        return Err("dynamic resource set budget exceeded".into());
    }
    let mut ordered = BTreeMap::new();
    let mut selection_count = 0usize;
    for selection in selections {
        if selection.id.is_empty()
            || selection.id.len() > 1024
            || selection.id.chars().any(char::is_control)
        {
            return Err("invalid explicit dynamic resource set identity".into());
        }
        if ordered.insert(selection.id.as_str(), selection).is_some() {
            return Err("duplicate dynamic resource set".into());
        }
        selection_count = selection_count
            .checked_add(selection.assets.len())
            .filter(|count| *count <= 4096)
            .ok_or("dynamic selected asset budget exceeded")?;
        let ids: BTreeSet<_> = selection.assets.iter().collect();
        if ids.len() != selection.assets.len() {
            return Err("duplicate asset in dynamic resource set".into());
        }
        if ids.is_empty() {
            return Err("dynamic resource set must not be empty".into());
        }
    }
    let limits = RunInputLimits::default();
    let mut frozen = crate::input::resolve_main(
        session,
        expected,
        RunReadPolicy::SavedPublished,
        limits,
        context.clone(),
    )
    .await
    .map_err(|error| error.to_string())?;
    let root_fingerprint = frozen.fingerprint;
    let mut sets = Vec::new();
    let mut read_fingerprints = BTreeMap::new();
    for (id, selection) in ordered {
        let mut resources = BTreeSet::new();
        let mut selected = selection.assets.clone();
        selected.sort();
        for asset in selected {
            context.check(0).map_err(|error| error.to_string())?;
            let candidate = crate::input::resolve_asset(
                session,
                asset,
                expected,
                RunReadPolicy::SavedPublished,
                limits,
                context.clone(),
            )
            .await
            .map_err(|error| error.to_string())?;
            let root = candidate.root;
            read_fingerprints.insert((id.to_owned(), asset), candidate.fingerprint);
            merge(&mut frozen, candidate, limits)?;
            resources.insert(ResourceKey {
                source_project: frozen.project,
                asset: root.asset,
                revision: root
                    .pinned
                    .ok_or("dynamic resource did not resolve to a saved revision")?,
            });
        }
        sets.push(DynamicResourceSet {
            id: id.to_owned(),
            resources: resources.into_iter().collect(),
        });
    }
    // A derived compile cache stamp, not a format or additional content identity.
    // Container content_id independently covers the complete explicit sets.
    let reads: Vec<_> = read_fingerprints
        .into_iter()
        .map(|((set, asset), fingerprint)| (set, asset, fingerprint))
        .collect();
    if !sets.is_empty() {
        frozen.fingerprint = BlobId::for_bytes(
            &serde_json::to_vec(&(root_fingerprint, reads)).map_err(|error| error.to_string())?,
        );
    }
    let compiled = crate::compile::prepare_run(
        Arc::new(frozen),
        options.host_specs,
        options.contracts.builtin_catalog,
    )?;
    crate::build::build_from_compiled_with_dynamic(&compiled, session, options, context, sets).await
}

fn merge(
    target: &mut FrozenRunInput,
    candidate: FrozenRunInput,
    limits: RunInputLimits,
) -> Result<(), String> {
    if target.project != candidate.project
        || target.project_revision != candidate.project_revision
        || target.author_cursor != candidate.author_cursor
        || target.policy != candidate.policy
        || target.payload_bytes_limit != candidate.payload_bytes_limit
    {
        return Err("dynamic closure does not share original saved baseline".into());
    }
    for (key, value) in candidate.assets {
        if let Some(original) = target.assets.get(&key) {
            if original != &value {
                return Err(
                    "same exact resource key has conflicting frozen content or references".into(),
                );
            }
        } else {
            target.assets.insert(key, value);
        }
    }
    for (asset, key) in candidate.floating {
        if let Some(original) = target.floating.get(&asset) {
            if original != &key {
                return Err("dynamic floating reference changed its exact saved selection".into());
            }
        } else {
            target.floating.insert(asset, key);
        }
    }
    if target.assets.len() > limits.assets {
        return Err("combined dynamic resource count budget exceeded".into());
    }
    let mut bytes = 0u64;
    let mut references = 0usize;
    let mut blobs = 0usize;
    let mut metadata = 0usize;
    for asset in target.assets.values() {
        bytes = bytes
            .checked_add(asset.bytes.len() as u64)
            .filter(|bytes| *bytes <= limits.total_bytes)
            .ok_or("combined dynamic document byte budget exceeded")?;
        references = references
            .checked_add(asset.references.len())
            .filter(|count| *count <= limits.references)
            .ok_or("combined dynamic reference budget exceeded")?;
        blobs = blobs
            .checked_add(asset.blobs.len())
            .filter(|count| *count <= 16_384)
            .ok_or("combined dynamic blob count budget exceeded")?;
        for role in asset.blobs.keys() {
            metadata = metadata
                .checked_add(role.len() + 128)
                .filter(|bytes| *bytes <= 4 * 1024 * 1024)
                .ok_or("combined dynamic blob metadata budget exceeded")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{FrozenAssetKey, FrozenRunAsset};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn fixture() -> FrozenRunInput {
        let mut ids = SequenceIdGenerator::new(51_000_000);
        let project = ids.generate();
        let asset = ids.generate();
        let revision = ids.generate();
        let key = FrozenAssetKey {
            asset,
            pinned: Some(revision),
        };
        let bytes = b"same exact saved bytes".to_vec();
        let fingerprint = BlobId::for_bytes(&bytes);
        FrozenRunInput {
            project,
            project_revision: ProjectRevision::new(1),
            root: key,
            policy: RunReadPolicy::SavedPublished,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path: db::AssetPath::new("Scenes/Main.scene").unwrap(),
                    kind: db::AssetKind::Scene,
                    domain: "cell.scene".into(),
                    saved_revision: Some(revision),
                    author_revision: None,
                    dirty: false,
                    bytes: Arc::new(bytes),
                    fingerprint,
                    references: vec![],
                    blobs: BTreeMap::new(),
                },
            )]),
            fingerprint,
            floating: BTreeMap::from([(asset, key)]),
            payload_bytes_limit: 1024,
            author_cursor: None,
        }
    }
    #[test]
    fn repeated_exact_key_requires_same_bytes_and_all_references() {
        let original = fixture();
        let mut target = original.clone();
        merge(&mut target, original.clone(), Default::default()).unwrap();
        assert_eq!(target.assets.len(), 1);
        let mut changed = original.clone();
        changed
            .assets
            .get_mut(&changed.root)
            .unwrap()
            .references
            .push(cell_project::ProjectDomainAssetReference {
                asset: changed.root.asset,
                pinned_revision: changed.root.pinned,
                expected_kind: Some(db::AssetKind::Scene),
            });
        assert!(merge(&mut target, changed, Default::default()).is_err());
        let mut changed = original.clone();
        changed.assets.get_mut(&changed.root).unwrap().bytes = Arc::new(b"other bytes".to_vec());
        assert!(merge(&mut original.clone(), changed, Default::default()).is_err());
    }
    #[test]
    fn source_baseline_and_combined_budgets_cannot_be_replaced_by_last_write() {
        let original = fixture();
        let mut changed = original.clone();
        changed.project_revision = ProjectRevision::new(2);
        assert!(merge(&mut original.clone(), changed, Default::default()).is_err());
        let limits = RunInputLimits {
            total_bytes: 1,
            ..Default::default()
        };
        assert!(merge(&mut original.clone(), original.clone(), limits).is_err());
        let mut changed = original.clone();
        let mut ids = SequenceIdGenerator::new(52_000_000);
        changed
            .floating
            .get_mut(&changed.root.asset)
            .unwrap()
            .pinned = Some(ids.generate());
        assert!(merge(&mut original.clone(), changed, Default::default()).is_err());
    }
}
