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
    #[cfg(feature = "memory-authoring-test")]
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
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
    #[cfg(feature = "memory-authoring-test")]
    pub(super) deferred_projection: Option<UiDeferredProjection>,
    // Read-projection demand only; ProjectSession remains the author authority.
    pub(super) layout_projection_active: bool,
    pub(super) layout_projection_deferred: bool,
    pub(super) pending: Option<UiRequestKey>,
    pub(super) snapshot_qualification: Option<UiSnapshotQualification>,
    pub(super) select_created: Option<UiCreatedSelection>,
    pub(super) font_receipt: Option<UiFontReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) property_receipt: Option<ui_editor_frontend::UiPropertyReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) embedded_content_receipt: Option<ui_editor_frontend::UiEmbeddedContentReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) root_lease: Option<cell_project::ProjectAuthorRootLease>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) accepted_projection: Option<(
        UiRequestKey,
        ProjectSessionHandle,
        cell_project::ProjectSessionEditResult,
    )>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) receipt_delivery: Option<UiPendingReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) session_edits: bool,
    pub(super) resource_pending: Option<UiResourceSubmitSource>,
    pub(super) resource_receipt: Option<UiResourceSubmitReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) publication_read: Option<UiPublicationRead>,
}
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
pub(super) struct UiPublicationRead {
    pub(super) session: ProjectSessionHandle,
    pub(super) binding_generation: u64,
    pub(super) key: UiRequestKey,
    pub(super) command: cell_project::ProjectCommandId,
    pub(super) saved_through: cell_project::ProjectEditCursor,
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
#[cfg(feature = "memory-authoring-test")]
pub(super) struct UiPendingReceipt {
    pub(super) key: UiRequestKey,
    pub(super) session: ProjectSessionHandle,
    pub(super) label: String,
    pub(super) receipt: cell_project::ProjectSessionEditReceipt,
    pub(super) bytes: Vec<u8>,
    pub(super) offset: usize,
    pub(super) due: web_time::Instant,
    pub(super) retries: u8,
}
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum UiDeferredProjection {
    AwaitingActivation(UiRequestKey),
    Reading(UiRequestKey),
}

pub(in crate::project_controller) enum UiTaskEvent {
    #[cfg(feature = "memory-authoring-test")]
    SessionReceipt {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionEditReceipt, ProjectSessionPortError>,
    },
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
    #[cfg(feature = "memory-authoring-test")]
    SessionEdited {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
        delivery: Option<Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionSaved {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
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
    pub(super) command_id: Option<cell_project::ProjectCommandId>,
    pub(super) label: String,
}

pub(in crate::project_controller) enum UiResourceSubmitResult {
    Published(Result<cell_project::ProjectCommandResult, ProjectSessionPortError>),
    #[cfg(feature = "memory-authoring-test")]
    Session(Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>),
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

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) fn ordinary_ui_target(asset: AssetId, target: &SemanticRef) -> bool {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &target.identity else {
        return false;
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .and_then(|value| value.parse::<UiNodeId>().ok())
        .is_some_and(|node| *target == ui_editor::widget_ref(asset, node))
}

#[cfg(feature = "memory-authoring-test")]
pub(in crate::project_controller) fn ordinary_ui_node_update(
    before: &cell_semantics::SemanticNode,
    after: &cell_semantics::SemanticNode,
) -> bool {
    let mut before_state = before.state.clone();
    before_state.enabled = after.state.enabled;
    before.reference == after.reference
        && before.kind == after.kind
        && before.description == after.description
        && before_state == after.state
        && before.relations == after.relations
        && before.affordances == after.affordances
        && before.origin == after.origin
        && before.properties.len() == after.properties.len()
        && before.properties.iter().all(|(name, value)| {
            after.properties.get(name).is_some_and(|next| {
                value.mutable == next.mutable
                    && value.sensitive == next.sensitive
                    && (matches!(
                        name.as_str(),
                        "ui.text" | "ui.name" | "ui.visible" | "ui.attributes"
                    ) || value.value == next.value)
            })
        })
}

pub(super) fn decode_ui_author_snapshot(
    project: ProjectId,
    asset: AssetId,
    project_revision: ProjectRevision,
    document: cell_project::ProjectWorkingCopy,
    #[cfg(feature = "memory-authoring-test")] edit_cursor: Option<cell_project::ProjectEditCursor>,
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
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor,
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
}
#[cfg(test)]
impl UiControllerState {
    pub(in crate::project_controller) fn set_test_snapshot(&mut self, snapshot: UiAuthorSnapshot) {
        self.snapshot = Some(Arc::new(snapshot));
    }
}
