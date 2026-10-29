//! 保存选择只解释原不可变Entry；稀疏Saved与三个metadata根一次校验后安装。
use super::*;
use crate::reference_format as refs;
use db::{AssetId, AssetRecord};

pub(super) struct SelectionReplay {
    updates: Vec<SelectionUpdate>,
    pub saved: refs::Index,
    pub selections: BTreeMap<AssetId, refs::SavedOwner>,
    pub selected_settings: refs::ObjectRef,
    pub selected_settings_value: Arc<db::ProjectSettings>,
    pub selected_resource_catalog: refs::ObjectRef,
    pub selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    pub selected_folders: Option<refs::ObjectRef>,
    pub selected_folders_ref: refs::ObjectRef,
    pub selected_folders_value: Arc<refs::Folders>,
    pub selected_archive: refs::ObjectRef,
    pub selected_archive_value: Arc<refs::ResourceArchive>,
    pub changes: Vec<ProjectChange>,
}
struct SelectionUpdate {
    owner: AssetId,
    expected_asset: AssetRecord,
    expected_root: crate::ProjectDocumentRootId,
    expected_domain: String,
    expected_revision: u64,
    expected_dirty: bool,
    pin: Option<db::AssetRevisionId>,
    updated_at: chrono::DateTime<chrono::Utc>,
    dirty: bool,
}
impl SelectionReplay {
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
            .ok_or_else(|| refs::invalid("selection original entry missing"))?;
        let refs::Effect::SavedSelection {
            owners,
            settings,
            folders,
            resource_catalog,
            archive,
            ..
        } = &stored.effect
        else {
            return Err(refs::invalid("selection original effect kind"));
        };
        refs::require(
            (!owners.is_empty()
                || settings.is_some()
                || folders.is_some()
                || resource_catalog.is_some()
                || archive.is_some())
                && owners.len() <= refs::MAX_OWNER_SET_DIFFERENCES
                && owners.windows(2).all(|w| w[0].owner < w[1].owner),
            "selection bounded sparse difference",
        )?;
        let selected_settings = settings
            .as_ref()
            .map(|edge| if undo { &edge.before } else { &edge.after })
            .unwrap_or(&reference.selected_settings)
            .clone();
        let selected_settings_value = if settings.is_some() {
            entry
                .resource_settings(&selected_settings)
                .ok_or_else(|| refs::invalid("selection Settings exact cache absent"))?
                .clone()
        } else {
            reference.selected_settings_value.clone()
        };
        if let Some(edge) = settings {
            refs::require(
                reference.settings == edge.after,
                "selection author Settings endpoint changed",
            )?;
        }
        let selected_resource_catalog = resource_catalog
            .as_ref()
            .map(|edge| if undo { &edge.before } else { &edge.after })
            .unwrap_or(&reference.selected_resource_catalog)
            .clone();
        let selected_resource_catalog_value = if let Some(edge) = resource_catalog {
            let semantic = entry
                .asset_path_catalog(&edge.after)
                .ok_or_else(|| refs::invalid("selection resource author cache absent"))?;
            refs::require(
                super::reference_resources::resource_projection_token(&state.catalog, b)?
                    == super::reference_resources::resource_projection_token(semantic.as_ref(), b)?,
                "selection author resource endpoint changed",
            )?;
            entry
                .asset_path_catalog(&selected_resource_catalog)
                .ok_or_else(|| refs::invalid("selection resource target cache absent"))?
                .clone()
        } else {
            reference.selected_resource_catalog_value.clone()
        };
        let selected_folders_ref = folders
            .as_ref()
            .map(|edge| if undo { &edge.before } else { &edge.after })
            .unwrap_or(&reference.selected_folders_ref)
            .clone();
        let selected_folders_value = if let Some(edge) = folders {
            refs::require(
                reference.folders_ref == edge.after,
                "selection author Folders endpoint changed",
            )?;
            entry
                .resource_folders(&selected_folders_ref)
                .ok_or_else(|| refs::invalid("selection Folders target cache absent"))?
                .clone()
        } else {
            reference.selected_folders_value.clone()
        };
        let selected_archive = archive
            .as_ref()
            .map(|edge| if undo { &edge.before } else { &edge.after })
            .unwrap_or(&reference.selected_archive)
            .clone();
        let selected_archive_value = if let Some(edge) = archive {
            refs::require(
                reference.archive == edge.after,
                "selection author Archive endpoint changed",
            )?;
            entry
                .resource_archive(&selected_archive)
                .ok_or_else(|| refs::invalid("selection Archive target cache absent"))?
                .clone()
        } else {
            reference.selected_archive_value.clone()
        };
        let mut saved = reference.saved.clone();
        let mut selections = reference.selections.clone();
        // 先移除目标层中不存在的 owner，再安装目标值，避免 before/after 并集
        // 暂时超过单 leaf 容量。历史边的原顺序不变；这里只组装未安装的索引候选。
        let target_present = |edge: &&refs::SelectionChange| {
            if undo {
                edge.before.is_some()
            } else {
                edge.after.is_some()
            }
        };
        for edge in owners
            .iter()
            .filter(|edge| !target_present(edge))
            .chain(owners.iter().filter(target_present))
        {
            refs::require(
                edge.before.as_ref().is_none_or(|s| s.owner == edge.owner)
                    && edge.after.as_ref().is_none_or(|s| s.owner == edge.owner),
                "selection sparse owner binding",
            )?;
            if let Some(after) = &edge.after {
                if let Some(current) = reference.owners.get(&edge.owner) {
                    refs::require(
                        current.image == after.image && current.revision == after.author_revision,
                        "selection frozen author body endpoint",
                    )?;
                } else {
                    refs::require(
                        resource_catalog.is_some(),
                        "selection removed author needs resource proof",
                    )?;
                }
            }
            let target = if undo { &edge.before } else { &edge.after };
            if let Some(target) = target {
                let record = state
                    .catalog
                    .revisions
                    .get(&target.revision)
                    .ok_or_else(|| {
                        refs::invalid("selection exact immutable Saved revision missing")
                    })?;
                refs::saved_content_reference(reference.project, target, record, b)?;
                let value = objects.put(reference.project, refs::Role::SavedOwner, target, b)?;
                saved = saved.put(edge.owner.to_string(), value, b)?;
                selections.insert(edge.owner, target.clone());
            } else {
                saved = saved.remove(&edge.owner.to_string(), b)?;
                selections.remove(&edge.owner);
            }
        }
        refs::require(
            selections.len() <= refs::MAX_ACTIVE_AUTHORS
                && selections
                    .keys()
                    .eq(selected_resource_catalog_value.assets.keys()),
            "selection complete sparse inventory",
        )?;
        let layer = super::reference_resources::project_resource_metadata(
            reference.catalog_value.as_ref(),
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        super::reference_folders::validate_state(
            selected_folders_value.as_ref(),
            layer.as_ref(),
            b,
        )?;
        super::reference_resource_save::validate_archive_layer(
            selected_archive_value.as_ref(),
            layer.as_ref(),
            b,
        )?;
        refs::require(
            selected_settings_value
                .main
                .is_none_or(|id| layer.assets.contains_key(&id)),
            "selection main outside chosen inventory",
        )?;
        let mut updates = Vec::new();
        let mut changes = Vec::new();
        for (&owner, author) in &reference.owners {
            let asset = state
                .catalog
                .assets
                .get(&owner)
                .ok_or_else(|| refs::invalid("selection active author metadata absent"))?;
            let copy = state
                .working_copies
                .get(&owner)
                .ok_or_else(|| refs::invalid("selection active author body absent"))?;
            let target = selections.get(&owner);
            let pin = target.map(|s| s.revision);
            let dirty = target.is_none_or(|s| s.image != author.image);
            if asset.current_revision != pin {
                changes.push(ProjectChange::AssetRevisionChanged {
                    asset: owner,
                    before: asset.current_revision,
                    after: pin,
                });
            }
            if copy.dirty != dirty {
                changes.push(ProjectChange::WorkingCopyChanged {
                    asset: owner,
                    dirty,
                });
            }
            updates.push(SelectionUpdate {
                owner,
                expected_asset: asset.clone(),
                expected_root: copy.bytes.root_identity(),
                expected_domain: copy.domain.clone(),
                expected_revision: copy.revision,
                expected_dirty: copy.dirty,
                pin,
                updated_at: target.map_or(asset.updated_at, |s| asset.updated_at.max(s.updated_at)),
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
        let before = super::reference_resources::resource_projection_token(
            reference.selected_resource_catalog_value.as_ref(),
            b,
        )?;
        let after = super::reference_resources::resource_projection_token(
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        if before != after {
            changes.push(ProjectChange::ResourceSavedSelectionChanged { before, after });
        }
        if selected_archive != reference.selected_archive {
            changes.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: reference.selected_archive.digest,
                after: selected_archive.digest,
            });
        }
        Ok(Self {
            updates,
            saved,
            selections,
            selected_settings,
            selected_settings_value,
            selected_resource_catalog,
            selected_resource_catalog_value,
            selected_folders: Some(selected_folders_ref.clone()),
            selected_folders_ref,
            selected_folders_value,
            selected_archive,
            selected_archive_value,
            changes,
        })
    }
    pub(super) fn matches(&self, state: &ProjectResourceState) -> bool {
        self.updates.iter().all(|u| {
            state.catalog.assets.get(&u.owner) == Some(&u.expected_asset)
                && state.working_copies.get(&u.owner).is_some_and(|copy| {
                    copy.bytes.root_identity() == u.expected_root
                        && copy.domain == u.expected_domain
                        && copy.revision == u.expected_revision
                        && copy.dirty == u.expected_dirty
                })
        })
    }
    pub(super) fn install(
        self,
        state: &mut ProjectResourceState,
    ) -> Result<(), ProjectCommandError> {
        // 先全量核证再写known pins；retired没有活动WC，不能靠active更新循环解释它。
        super::reference_resources::normalize_known_pins_from_sparse(
            &mut state.catalog,
            &self.selections,
        )?;
        for update in self.updates {
            let asset = state
                .catalog
                .assets
                .get_mut(&update.owner)
                .expect("verified selection active metadata");
            asset.current_revision = update.pin;
            asset.updated_at = update.updated_at;
            state
                .working_copies
                .get_mut(&update.owner)
                .expect("verified selection active copy")
                .dirty = update.dirty;
        }
        Ok(())
    }
}
