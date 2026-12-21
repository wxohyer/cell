//! UI 编辑控制器状态、快照结构、任务事件、资源提交回执与通用解码辅助。

use super::*;

// Errors from an uncertain delivery or retired result do not establish
// whether author state advanced. Preserve the old display until its source
// can be reconciled.
pub(super) fn definitive_ui_edit_rejection(code: ProjectSessionErrorCode) -> bool {
    use ProjectSessionErrorCode as Error;
    matches!(
        code,
        Error::InvalidRequest
            | Error::InvalidTarget
            | Error::BudgetExceeded
            | Error::Cancelled
            | Error::ReadOnly
            | Error::Busy
            | Error::LeaseBusy
            | Error::NotFound
            | Error::RevisionConflict
            | Error::PermissionDenied
            | Error::ExternalConflict
            | Error::Unsupported
    )
}

#[derive(Clone, Debug)]
pub struct UiAuthorSnapshot {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    /// Disposable layout presentation. Inline Blueprint geometry may retain its
    /// declaration baseline after a geometry-only receipt; current graph data
    /// comes from the exact root lease. Save/export/compile use Project sources.
    pub document: Option<LayoutDocument>,
    pub dirty: bool,
}
/// Immutable lease for a resource-composition form over the real UI document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiResourceAuthorContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub session_generation: u64,
    pub node: UiNodeId,
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Default)]
pub(in crate::project_controller) struct UiControllerState {
    pub asset: Option<AssetId>,
    pub(super) selected: Option<UiNodeId>,
    pub(super) selected_nodes: Vec<UiNodeId>,
    pub(super) snapshot: Option<Arc<UiAuthorSnapshot>>,
    pub(super) error: Option<String>,
    pub(super) generation: Arc<AtomicU64>,
    pub(in crate::project_controller) refresh_requested: bool,
    // Read-projection demand only; ProjectSession remains the author authority.
    pub(super) layout_projection_active: bool,
    pub(super) layout_projection_deferred: bool,
    pub(super) pending: Option<UiRequestKey>,
    pub(super) snapshot_qualification: Option<UiSnapshotQualification>,
    pub(super) select_created: Option<UiCreatedSelection>,
    pub(super) font_receipt: Option<UiFontReceipt>,
    pub(super) resource_pending: Option<UiResourceSubmitSource>,
    pub(super) resource_receipt: Option<UiResourceSubmitReceipt>,
}

pub(super) struct UiCreatedSelection {
    pub(super) key: UiRequestKey,
    pub(super) applied: Option<(ProjectRevision, std::collections::BTreeSet<UiNodeId>)>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::project_controller) struct UiRequestKey {
    pub(super) project: ProjectId,
    pub(super) asset: AssetId,
    pub(super) generation: u64,
}
/// Already decoded display candidate, never a second author/revision authority.
pub(super) struct UiSnapshotQualification {
    pub(super) key: UiRequestKey,
    pub(super) snapshot: Arc<UiAuthorSnapshot>,
    pub(super) session: ProjectSessionHandle,
    pub(super) binding_generation: u64,
    pub(super) attempts: u8,
    pub(super) due: web_time::Instant,
}
pub(super) const MAX_UI_SNAPSHOT_QUALIFICATION_ATTEMPTS: u8 = 8;

pub(in crate::project_controller) enum UiTaskEvent {
    ResourceEdited {
        source: Box<UiResourceSubmitSource>,
        result: UiResourceSubmitResult,
        delivery: Option<Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>>,
        apply_started: bool,
    },
    Loaded {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        result: Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>,
    },
    Edited {
        key: UiRequestKey,
        label: String,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
}
#[derive(Clone)]
pub(in crate::project_controller) struct UiResourceSubmitSource {
    pub(super) context: UiResourceAuthorContext,
    pub(super) session: ProjectSessionHandle,
    pub(super) key: UiRequestKey,
    pub(super) guard: Arc<AtomicU64>,
    pub(super) binding_generation: u64,
    pub(super) request: SemanticActionRequest,
    #[allow(dead_code)]
    pub(super) command_id: Option<cell_project::ProjectCommandId>,
    pub(super) label: String,
}

pub(in crate::project_controller) enum UiResourceSubmitResult {
    Published(Result<cell_project::ProjectCommandResult, ProjectSessionPortError>),
}

pub(super) struct UiResourceSubmitReceipt {
    pub(super) source: UiResourceSubmitSource,
    pub(super) resolution: Result<bool, String>,
}

pub(super) fn same_resource_request(a: &SemanticActionRequest, b: &SemanticActionRequest) -> bool {
    a.request_id == b.request_id
        && a.target == b.target
        && a.operation == b.operation
        && a.arguments == b.arguments
        && a.expected_revision == b.expected_revision
        && a.dry_run == b.dry_run
}

impl UiResourceSubmitSource {
    pub(super) fn validate(&self) -> Result<(), ProjectSessionPortError> {
        if self.guard.load(Ordering::Acquire) != self.key.generation {
            return Err(failure(
                ProjectSessionErrorCode::Cancelled,
                "UI resource view retired before acceptance",
            ));
        }
        let current = self.session.current_explorer_snapshot()?;
        if self.session.manifest().project_id != self.context.project
            || current.project_id != self.context.project
            || current.generation != self.context.project_revision.value()
            || self.session.author_cursor()? != self.context.edit_cursor
        {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "Frozen UI resource source changed",
            ));
        }
        Ok(())
    }
}

pub(super) fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static UI semantic name")
}
pub(super) fn failure(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "UI author", message)
}



pub(super) fn decode_ui_author_snapshot(
    project: ProjectId,
    asset: AssetId,
    project_revision: ProjectRevision,
    document: cell_project::ProjectWorkingCopy,
) -> Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError> {
    if document.domain != "cell.ui" {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "UI 作者文档领域不一致",
        ));
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let layout =
        if let Some(current) = ui_editor::owning_working::project_working_layout(&document.bytes) {
            Some(current.layout_projection())
        } else {
            Some(adapter.decode_layout(&document.bytes).map_err(|error| {
                failure(ProjectSessionErrorCode::InvalidRequest, error.to_string())
            })?)
        };
    Ok(Arc::new(UiAuthorSnapshot {
        project,
        asset,
        project_revision,
        document_revision: document.revision,
        document: layout,
        dirty: document.dirty,
    }))
}

pub(super) fn added_ui_nodes(changes: &[cell_project::ProjectChange], asset: AssetId) -> BTreeSet<UiNodeId> {
    let mut added = BTreeSet::new();
    for change in changes {
        let cell_project::ProjectChange::Semantic {
            asset: changed_asset,
            diff,
            ..
        } = change
        else {
            continue;
        };
        if *changed_asset != asset {
            continue;
        }
        for change in &diff.changes {
            if let Some(id) =
                ui_editor::owning_working::UiWorkingLayout::created_widget_record(asset, change)
            {
                added.insert(id);
                continue;
            }
            let cell_semantics::SemanticChange::NodeAdded { node } = change else {
                continue;
            };
            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                &node.reference.identity
            else {
                continue;
            };
            if node.reference.kind.as_str() == "ui.widget"
                && *document == asset.into_raw()
                && let Some(id) = path
                    .as_str()
                    .strip_prefix("ui/widget/")
                    .and_then(|id| id.parse::<UiNodeId>().ok())
                && path.as_str() == format!("ui/widget/{id}")
            {
                added.insert(id);
            }
        }
    }
    added
}
impl UiControllerState {
    pub(super) fn set_explicit_selection(
        &mut self,
        primary: Option<UiNodeId>,
        nodes: Vec<UiNodeId>,
    ) {
        // A later selection intent supersedes auto-selection, even when the user
        // clears an already empty selection while the command is in flight.
        self.select_created = None;
        self.selected = primary;
        self.selected_nodes = nodes;
    }

    pub(super) fn sync_layout_selection(&mut self, s: &UiAuthorSnapshot) {
        if self.selected.is_some_and(|id| {
            !s.document
                .as_ref()
                .is_some_and(|d| d.nodes.contains_key(&id))
        }) {
            self.selected = None;
        }
        self.selected_nodes.retain(|id| {
            s.document
                .as_ref()
                .is_some_and(|d| d.nodes.contains_key(id))
        });
        if self.selected.is_none() {
            self.selected = self.selected_nodes.first().copied();
        }
        if let Some(UiCreatedSelection {
            key,
            applied: Some((revision, added)),
        }) = self.select_created.take()
            && key.project == s.project
            && key.asset == s.asset
            && revision == s.project_revision
            && let Some(document) = s.document.as_ref()
        {
            // The installed layout is a validated tree. Only children of added
            // parents are nested, so inspect the new forest once per receipt.
            let nested: BTreeSet<_> = added
                .iter()
                .filter_map(|id| document.nodes.get(id))
                .flat_map(|node| node.children.iter().map(|link| link.child))
                .collect();
            let roots: Vec<_> = added
                .into_iter()
                .filter(|id| {
                    *id != document.root && document.nodes.contains_key(id) && !nested.contains(id)
                })
                .collect();
            if !roots.is_empty() {
                self.selected = roots.first().copied();
                self.selected_nodes = roots;
            }
        }
    }

    pub(in crate::project_controller) fn advance_revision_for_embedded_blueprint(
        &mut self,
        asset: AssetId,
        from_revision: ProjectRevision,
        to_revision: ProjectRevision,
        after_document_revision: Option<u64>,
        dirty: bool,
        updated_definition: Option<&blueprint_editor::BlueprintDefinition>,
    ) {
        if let Some(snapshot) = self.snapshot.as_mut()
            && snapshot.asset == asset
            && snapshot.project_revision == from_revision
        {
            let snapshot = Arc::make_mut(snapshot);
            snapshot.project_revision = to_revision;
            if let Some(doc_rev) = after_document_revision {
                snapshot.document_revision = doc_rev;
            }
            snapshot.dirty = dirty;
            if let Some(next_def) = updated_definition
                && let Some(document) = snapshot.document.as_mut()
                && let Some(attachment) = document.attachment.as_mut()
                && let blueprint_editor::BehaviorSource::Inline { definition } =
                    &mut attachment.source
            {
                definition.as_mut().clone_from(next_def);
            }
            self.error = None;
            self.refresh_requested = false;
        }
    }
}
#[cfg(test)]
impl UiControllerState {
    pub(in crate::project_controller) fn set_test_snapshot(&mut self, snapshot: UiAuthorSnapshot) {
        self.snapshot = Some(Arc::new(snapshot));
    }
}
