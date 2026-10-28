//! K-only publication interpretation over the actual author state/history.
use super::*;
use crate::reference_format as refs;
use db::{AssetId, AssetRecord};

pub(super) struct SelectionReplay {
    updates: Vec<SelectionUpdate>,
    pub saved: refs::Index,
    pub selections: BTreeMap<AssetId, refs::SavedOwner>,
    pub selected_settings: refs::ObjectRef,
    pub selected_asset_catalog: Option<refs::ObjectRef>,
    pub selected_asset_catalog_ref: refs::ObjectRef,
    pub selected_asset_catalog_value: Arc<db::ResourceCatalog>,
    pub selected_folders: Option<refs::ObjectRef>,
    pub selected_folders_ref: refs::ObjectRef,
    pub changes: Vec<ProjectChange>,
}
struct SelectionUpdate {
    owner: AssetId,
    expected_asset: AssetRecord,
    expected_root: crate::ProjectDocumentRootId,
    expected_domain: String,
    expected_author_revision: u64,
    expected_dirty: bool,
    after: refs::SavedOwner,
    dirty: bool,
}
impl SelectionReplay {
    /// `entry` must come from the actual source-bound history top, never a
    /// decoded declaration or an equal logical ChangeSetId supplied by callers.
    pub(super) fn prepare(
        reference: &refs::Runtime,
        state: &ProjectResourceState,
        entry: &ProjectChangeSet,
        undo: bool,
        objects: &mut refs::ObjectBatch,
        b: &mut refs::Budget,
    ) -> Result<Self, ProjectCommandError> {
        let stored = entry
            .reference_entry()
            .ok_or_else(|| refs::invalid("selection history proof missing"))?;
        let refs::Effect::SavedSelection {
            owners,
            settings,
            folders,
            asset_paths,
            ..
        } = &stored.effect
        else {
            return Err(refs::invalid("selection entry kind"));
        };
        refs::require(
            (!owners.is_empty()
                || settings.is_some()
                || folders.is_some()
                || asset_paths.is_some())
                && owners.len() <= 2
                && owners.windows(2).all(|p| p[0].owner < p[1].owner),
            "selection K set",
        )?;
        let selected_settings = if let Some(edge) = settings {
            refs::require(
                reference.settings == edge.after,
                "Settings selection semantic endpoint changed",
            )?;
            if undo {
                edge.before.clone()
            } else {
                edge.after.clone()
            }
        } else {
            reference.selected_settings.clone()
        };
        let selected_folders_ref = if let Some(edge) = folders {
            refs::require(
                reference.folders_ref == edge.after,
                "folder selection semantic endpoint changed",
            )?;
            if undo {
                edge.before.clone()
            } else {
                edge.after.clone()
            }
        } else {
            reference.selected_folders_ref.clone()
        };
        let selected_folders = if folders.is_some() {
            Some(selected_folders_ref.clone())
        } else {
            reference.selected_folders.clone()
        };
        let (selected_asset_catalog, selected_asset_catalog_ref, selected_asset_catalog_value) =
            if let Some(edge) = asset_paths {
                let semantic = entry
                    .asset_path_catalog(&edge.after)
                    .ok_or_else(|| refs::invalid("saved path semantic cache missing"))?;
                refs::require(
                    super::reference_asset_paths::same_paths(&state.catalog, semantic.as_ref()),
                    "saved path semantic endpoint changed",
                )?;
                let target = if undo { &edge.before } else { &edge.after };
                let value = entry
                    .asset_path_catalog(target)
                    .ok_or_else(|| refs::invalid("saved path original target cache missing"))?
                    .clone();
                (Some(target.clone()), target.clone(), value)
            } else {
                (
                    reference.selected_asset_catalog.clone(),
                    reference.selected_asset_catalog_ref.clone(),
                    reference.selected_asset_catalog_value.clone(),
                )
            };
        let mut saved = reference.saved.clone();
        let mut selections = reference.selections.clone();
        let mut updates = Vec::new();
        let mut changes = Vec::new();
        for edge in owners {
            refs::require(
                edge.owner == edge.before.owner && edge.owner == edge.after.owner,
                "selection owner binding",
            )?;
            let current = reference
                .owners
                .get(&edge.owner)
                .ok_or_else(|| refs::invalid("current semantic owner missing"))?;
            // Both directions are publication interpretation at the frozen
            // selected author image. An AutoSave may have chosen a newer pin.
            // It never licenses replay at a different semantic body endpoint.
            refs::require(
                current.image == edge.after.image && current.revision == edge.after.author_revision,
                "selection replay semantic endpoint changed",
            )?;
            let target = if undo { &edge.before } else { &edge.after };
            let asset = state
                .catalog
                .assets
                .get(&edge.owner)
                .ok_or_else(|| refs::invalid("selected asset absent"))?;
            let copy = state
                .working_copies
                .get(&edge.owner)
                .ok_or_else(|| refs::invalid("selected author copy absent"))?;
            let revision = state
                .catalog
                .revisions
                .get(&target.revision)
                .ok_or_else(|| refs::invalid("selection exact saved revision absent"))?;
            refs::require(
                revision.asset_id == edge.owner,
                "selection saved revision owner",
            )?;
            let dirty = current.image != target.image;
            if asset.current_revision != Some(target.revision) {
                changes.push(ProjectChange::AssetRevisionChanged {
                    asset: edge.owner,
                    before: asset.current_revision,
                    after: Some(target.revision),
                });
            }
            if copy.dirty != dirty {
                changes.push(ProjectChange::WorkingCopyChanged {
                    asset: edge.owner,
                    dirty,
                });
            }
            let target_ref = objects.put(reference.project, refs::Role::SavedOwner, target, b)?;
            saved = saved.put(edge.owner.to_string(), target_ref, b)?;
            selections.insert(edge.owner, target.clone());
            updates.push(SelectionUpdate {
                owner: edge.owner,
                expected_asset: asset.clone(),
                expected_root: copy.bytes.root_identity(),
                expected_domain: copy.domain.clone(),
                expected_author_revision: copy.revision,
                expected_dirty: copy.dirty,
                after: target.clone(),
                dirty,
            });
        }
        if selected_settings != reference.selected_settings {
            changes.push(ProjectChange::SettingsSavedSelectionChanged {
                before: reference.selected_settings.digest,
                after: selected_settings.digest,
            });
        }
        if selected_folders_ref != reference.selected_folders_ref {
            changes.push(ProjectChange::FoldersSavedSelectionChanged {
                before: reference.selected_folders_ref.digest,
                after: selected_folders_ref.digest,
            });
        }
        let old_paths = super::reference_asset_paths::path_token(
            reference.selected_asset_catalog_value.as_ref(),
            b,
        )?;
        let next_paths =
            super::reference_asset_paths::path_token(selected_asset_catalog_value.as_ref(), b)?;
        if old_paths != next_paths {
            changes.push(ProjectChange::AssetPathsSavedSelectionChanged {
                before: old_paths,
                after: next_paths,
            });
        }
        Ok(Self {
            selected_asset_catalog,
            selected_asset_catalog_ref,
            selected_asset_catalog_value,
            selected_folders,
            selected_folders_ref,
            updates,
            saved,
            selections,
            selected_settings,
            changes,
        })
    }
    pub(super) fn matches(&self, state: &ProjectResourceState) -> bool {
        self.updates.iter().all(|u| {
            state.catalog.assets.get(&u.owner) == Some(&u.expected_asset)
                && state.working_copies.get(&u.owner).is_some_and(|copy| {
                    copy.bytes.root_identity() == u.expected_root
                        && copy.domain == u.expected_domain
                        && copy.revision == u.expected_author_revision
                        && copy.dirty == u.expected_dirty
                })
        })
    }
    /// Call only after matches + exact history/source checks under the owning
    /// Session acceptance gate. Only K publication fields change; body roots,
    /// unrelated records, retained versions and global metadata are preserved.
    pub(super) fn install(self, state: &mut ProjectResourceState) {
        for update in self.updates {
            let asset = state
                .catalog
                .assets
                .get_mut(&update.owner)
                .expect("checked selected asset source");
            asset.current_revision = Some(update.after.revision);
            asset.updated_at = update.after.updated_at;
            state
                .working_copies
                .get_mut(&update.owner)
                .expect("checked selected body source")
                .dirty = update.dirty;
        }
    }
}
