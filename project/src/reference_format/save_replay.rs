//! Shared contextual history replay. Callers separately prove the contiguous
//! source/cursor/tail and semantic endpoints; this is not a disk trust token.
use super as refs;
use super::*;
use crate::{ProjectChangeSet, ProjectCommandError, ProjectResourceState};
use db::{AssetId, OperationHistory};
use std::collections::BTreeMap;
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
) -> Result<()> {
    match effect {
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
            ..
        } => {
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
                let current = owners
                    .get(&edge.owner)
                    .ok_or_else(|| refs::invalid("tail selected owner missing"))?;
                refs::require(
                    current.image == edge.after.image
                        && current.revision == edge.after.author_revision,
                    "tail selection semantic image",
                )?;
                selections.insert(
                    edge.owner,
                    if undo {
                        edge.before.clone()
                    } else {
                        edge.after.clone()
                    },
                );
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
