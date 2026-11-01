//! Shared contextual history replay. Callers separately prove the contiguous
//! source/cursor/tail and semantic endpoints; this is not a disk trust token.
use super as refs;
use super::*;
use crate::{ProjectChangeSet, ProjectCommandError, ProjectResourceState};
use db::{AssetId, OperationHistory};
use std::collections::BTreeMap;
/// 原保存解释器的有限派生游标；所有token均由实际、已核ObjectRef的Catalog投影。
pub(crate) struct AssetPathsReplay {
    pub author: db::BlobId,
    pub selected: ObjectRef,
    pub archive: ObjectRef,
    pub selected_archive: ObjectRef,
    tokens: BTreeMap<db::BlobId, (ObjectRef, db::BlobId)>,
}
impl AssetPathsReplay {
    pub(crate) fn new(
        author: db::BlobId,
        selected: ObjectRef,
        archive: ObjectRef,
        selected_archive: ObjectRef,
    ) -> Self {
        Self {
            author,
            selected,
            archive,
            selected_archive,
            tokens: BTreeMap::new(),
        }
    }
    pub(crate) fn register(
        &mut self,
        reference: &ObjectRef,
        catalog: &db::ResourceCatalog,
        b: &mut Budget,
    ) -> Result<()> {
        reference.check(catalog.project_id, Role::Catalog)?;
        codec::expected_reference(catalog.project_id, Role::Catalog, catalog, reference, b)?;
        let token = crate::history::reference_resources::resource_projection_token(catalog, b)?;
        if let Some((old, old_token)) = self.tokens.get(&reference.digest) {
            return require(
                old == reference && *old_token == token,
                "path replay exact cached source",
            );
        }
        require(self.tokens.len() < 4096, "path replay bounded sources")?;
        let bytes = (4 * std::mem::size_of::<(ObjectRef, db::BlobId)>() + 128) as u64;
        b.work(bytes)?;
        b.stage(bytes)?;
        b.resident(bytes)?;
        self.tokens
            .insert(reference.digest, (reference.clone(), token));
        Ok(())
    }
    pub(crate) fn token(&self, reference: &ObjectRef) -> Result<db::BlobId> {
        let (actual, token) = self
            .tokens
            .get(&reference.digest)
            .ok_or_else(|| invalid("path replay source not read"))?;
        require(actual == reference, "path replay exact source reference")?;
        Ok(*token)
    }
    pub(crate) async fn read_effect<S: cell_storage::AsyncStorage>(
        &mut self,
        storage: &S,
        objects: &ObjectBatch,
        project: db::ProjectId,
        effect: &Effect,
        b: &mut Budget,
    ) -> Result<()> {
        let endpoints = match effect {
            Effect::ResourceTopology { before, after, .. } => {
                Some((&before.catalog, &after.catalog))
            }
            Effect::AssetPaths {
                before_catalog,
                after_catalog,
                ..
            }
            | Effect::Settings {
                before_catalog,
                after_catalog,
                ..
            } => Some((before_catalog, after_catalog)),
            Effect::Folders { before_catalog, .. } => Some((before_catalog, before_catalog)),
            Effect::SavedSelection {
                resource_catalog: Some(edge),
                ..
            } => Some((&edge.before, &edge.after)),
            // 完整领域首 profile 不拥有 Catalog/Settings/Folders/Archive 端点。
            Effect::DomainFull { .. } => None,
            _ => None,
        };
        if let Some((before, after)) = endpoints {
            for reference in [before, after] {
                reference.check(project, Role::Catalog)?;
                if self
                    .tokens
                    .get(&reference.digest)
                    .is_some_and(|(actual, _)| actual == reference)
                {
                    continue;
                }
                let catalog: db::ResourceCatalog =
                    refs::read_mixed(storage, objects, reference, project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&catalog).map_err(io)?;
                self.register(reference, &catalog, b)?;
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub(crate) enum SaveReplayKind {
    Execute,
    Undo,
    Redo,
    Noop,
}
fn history_error(error: impl std::fmt::Display) -> ProjectCommandError {
    invalid(error.to_string())
}
pub(crate) fn interpret_effect(
    effect: &refs::Effect,
    undo: bool,
    owners: &mut BTreeMap<AssetId, refs::AuthorOwner>,
    selections: &mut BTreeMap<AssetId, refs::SavedOwner>,
    settings: &mut ObjectRef,
    selected_settings: &mut ObjectRef,
    folders: &mut ObjectRef,
    selected_folders: &mut ObjectRef,
    paths: &mut AssetPathsReplay,
) -> Result<()> {
    match effect {
        refs::Effect::ResourceTopology {
            before,
            after,
            before_owners,
            after_owners,
            ..
        } => {
            let (source, target, old_owners, new_owners) = if undo {
                (after, before, after_owners, before_owners)
            } else {
                (before, after, before_owners, after_owners)
            };
            require(
                paths.author == paths.token(&source.catalog)?
                    && *folders == source.folders
                    && paths.archive == source.archive
                    && *settings == source.settings,
                "tail resource topology exact semantic source",
            )?;
            require(
                owners.len() == old_owners.len()
                    && old_owners.iter().all(|o| {
                        owners.get(&o.owner).is_some_and(|a| {
                            a.owner == o.owner
                                && a.image == o.image
                                && a.revision == o.revision
                                && a.auxiliary == o.auxiliary
                                && a.pinned_content == o.pinned_content
                        })
                    }),
                "tail resource topology complete owner source",
            )?;
            *owners = new_owners
                .iter()
                .map(|owner| (owner.owner, owner.clone()))
                .collect();
            paths.author = paths.token(&target.catalog)?;
            *folders = target.folders.clone();
            paths.archive = target.archive.clone();
            *settings = target.settings.clone();
        }
        refs::Effect::AssetPaths {
            before_catalog,
            after_catalog,
            before_folders,
            after_folders,
            before_archive,
            ..
        } => {
            let (source_folders, target_folders) = if undo {
                (after_folders, before_folders)
            } else {
                (before_folders, after_folders)
            };
            require(
                *folders == *source_folders && paths.archive == *before_archive,
                "tail asset path folder/archive source",
            )?;
            let (source, target) = if undo {
                (after_catalog, before_catalog)
            } else {
                (before_catalog, after_catalog)
            };
            require(
                paths.author == paths.token(source)?,
                "tail asset paths exact semantic source",
            )?;
            paths.author = paths.token(target)?;
            *folders = target_folders.clone();
        }
        refs::Effect::Folders { before, after, .. } => {
            let (source, target) = if undo {
                (after, before)
            } else {
                (before, after)
            };
            require(*folders == *source, "tail folders exact source")?;
            *folders = target.clone();
        }
        refs::Effect::Settings { before, after, .. } => {
            let (source, target) = if undo {
                (after, before)
            } else {
                (before, after)
            };
            require(*settings == *source, "tail Settings exact source")?;
            *settings = target.clone();
        }
        refs::Effect::Domain {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            ..
        }
        | refs::Effect::DomainFull {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            ..
        } => {
            let (source, target, a, b) = if undo {
                (after, before, after_revision, before_revision)
            } else {
                (before, after, before_revision, after_revision)
            };
            let slot = owners
                .get_mut(owner)
                .ok_or_else(|| refs::invalid("tail semantic owner missing"))?;
            refs::require(
                slot.image == *source && slot.revision == *a,
                "tail semantic source endpoint",
            )?;
            slot.image = *target;
            slot.revision = *b;
        }
        refs::Effect::SavedSelection {
            owners: selected,
            settings: settings_edge,
            folders: folders_edge,
            resource_catalog,
            archive,
            ..
        } => {
            if let Some(edge) = archive {
                require(
                    paths.archive == edge.after,
                    "tail archive selection author endpoint",
                )?;
                paths.selected_archive = if undo {
                    edge.before.clone()
                } else {
                    edge.after.clone()
                };
            }
            if let Some(edge) = resource_catalog {
                require(
                    paths.author == paths.token(&edge.after)?,
                    "tail path selection author endpoint",
                )?;
                paths.selected = if undo {
                    edge.before.clone()
                } else {
                    edge.after.clone()
                };
            }
            if let Some(edge) = folders_edge {
                require(
                    *folders == edge.after,
                    "tail folder selection semantic endpoint",
                )?;
                *selected_folders = if undo {
                    edge.before.clone()
                } else {
                    edge.after.clone()
                };
            }
            if let Some(edge) = settings_edge {
                require(
                    *settings == edge.after,
                    "tail Settings selection semantic endpoint",
                )?;
                *selected_settings = if undo {
                    edge.before.clone()
                } else {
                    edge.after.clone()
                };
            }
            for edge in selected {
                if let Some(after) = &edge.after {
                    if let Some(current) = owners.get(&edge.owner) {
                        require(
                            current.image == after.image
                                && current.revision == after.author_revision,
                            "tail selected author body endpoint",
                        )?;
                    } else {
                        require(
                            resource_catalog.is_some(),
                            "tail absent author requires inventory selection",
                        )?;
                    }
                }
                let target = if undo { &edge.before } else { &edge.after };
                if let Some(target) = target {
                    selections.insert(edge.owner, target.clone());
                } else {
                    selections.remove(&edge.owner);
                }
            }
        }
    }
    Ok(())
}
fn effect_of(
    entry: &db::operation_history::HistoryEntryLease<ProjectChangeSet>,
) -> Result<&refs::Effect> {
    entry
        .operation()
        .reference_entry()
        .map(|e| &e.effect)
        .ok_or_else(|| refs::invalid("accepted tail lacks immutable reference effect"))
}

pub(crate) fn step(
    kind: SaveReplayKind,
    entry: Option<&db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    checkpoint: Option<&ProjectChangeSet>,
    history: &mut OperationHistory<ProjectChangeSet>,
    owners: &mut BTreeMap<AssetId, AuthorOwner>,
    selections: &mut BTreeMap<AssetId, SavedOwner>,
    settings: &mut ObjectRef,
    selected_settings: &mut ObjectRef,
    folders: &mut ObjectRef,
    selected_folders: &mut ObjectRef,
    paths: &mut AssetPathsReplay,
) -> Result<()> {
    match kind {
        SaveReplayKind::Noop => refs::require(entry.is_none(), "tail no-op coordinates")?,
        SaveReplayKind::Execute => {
            let entry = entry.ok_or_else(|| refs::invalid("tail Execute entry missing"))?;
            interpret_effect(
                effect_of(entry)?,
                false,
                owners,
                selections,
                settings,
                selected_settings,
                folders,
                selected_folders,
                paths,
            )?;
            let plan = history
                .prepare_record_existing::<ProjectResourceState>(entry)
                .map_err(history_error)?;
            history.commit_prepared::<ProjectResourceState>(plan);
        }
        SaveReplayKind::Undo => {
            let target = entry.ok_or_else(|| refs::invalid("tail Undo target missing"))?;
            if let Some(checkpoint) = checkpoint {
                let saved_ref = &checkpoint
                    .reference_entry()
                    .ok_or_else(|| refs::invalid("Save checkpoint reference"))?
                    .reference;
                if history
                    .next_undo()
                    .and_then(|e| e.reference_entry())
                    .is_some_and(|e| e.reference == *saved_ref)
                    && target
                        .operation()
                        .reference_entry()
                        .is_some_and(|e| e.reference != *saved_ref)
                {
                    interpret_effect(
                        &checkpoint
                            .reference_entry()
                            .ok_or_else(|| refs::invalid("Save checkpoint effect"))?
                            .effect,
                        true,
                        owners,
                        selections,
                        settings,
                        selected_settings,
                        folders,
                        selected_folders,
                        paths,
                    )?;
                    refs::require(
                        history.commit_undo::<ProjectResourceState>(),
                        "implicit Save checkpoint crossing",
                    )?;
                }
            }
            let actual = history
                .next_undo_entry()
                .ok_or_else(|| refs::invalid("interpreted Undo source missing"))?;
            refs::require(
                actual.operation().reference_entry().map(|e| &e.reference)
                    == target.operation().reference_entry().map(|e| &e.reference),
                "interpreted Undo exact original target",
            )?;
            interpret_effect(
                effect_of(target)?,
                true,
                owners,
                selections,
                settings,
                selected_settings,
                folders,
                selected_folders,
                paths,
            )?;
            refs::require(
                history.commit_undo::<ProjectResourceState>(),
                "interpreted Undo move",
            )?;
        }
        SaveReplayKind::Redo => {
            let target = entry.ok_or_else(|| refs::invalid("tail Redo target missing"))?;
            if history
                .next_redo()
                .and_then(|e| e.reference_entry())
                .map(|e| &e.reference)
                == target.operation().reference_entry().map(|e| &e.reference)
            {
                interpret_effect(
                    effect_of(target)?,
                    false,
                    owners,
                    selections,
                    settings,
                    selected_settings,
                    folders,
                    selected_folders,
                    paths,
                )?;
                refs::require(
                    history.commit_redo::<ProjectResourceState>(),
                    "interpreted Redo move",
                )?;
            } else {
                // The frozen Redo branch was cleared by the new manual
                // checkpoint. This Redo was already accepted: append its
                // ORIGINAL EntryArc/payload/CID as suffix execution.
                interpret_effect(
                    effect_of(target)?,
                    false,
                    owners,
                    selections,
                    settings,
                    selected_settings,
                    folders,
                    selected_folders,
                    paths,
                )?;
                let plan = history
                    .prepare_record_existing::<ProjectResourceState>(target)
                    .map_err(history_error)?;
                history.commit_prepared::<ProjectResourceState>(plan);
            }
        }
    }
    Ok(())
}
