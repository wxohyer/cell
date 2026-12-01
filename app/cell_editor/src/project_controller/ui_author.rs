//! UI authoring owns transient selection only; all document changes use ProjectSession.
use super::*;

use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocumentRequest, ProjectRevision};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use std::collections::{BTreeMap, BTreeSet};
use ui_editor::{
    UiNodeId,
    author_commands::{UiAuthorCommandPlan, UiAuthorPlanError},
    layout_document::{LayoutBudget, LayoutDocument, StoredSlot},
};

// Errors from an uncertain delivery or retired result do not establish
// whether author state advanced. Preserve the old display until its source
// can be reconciled.
fn definitive_ui_edit_rejection(code: ProjectSessionErrorCode) -> bool {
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui_clipboard_tests.rs"]
mod clipboard_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui_publication_handoff_tests.rs"]
mod publication_handoff_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui_snapshot_qualification_tests.rs"]
mod snapshot_qualification_tests;

#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "ui_accepted_readwork_tests.rs"]
mod accepted_readwork_tests;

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
pub(super) struct UiControllerState {
    pub asset: Option<AssetId>,
    selected: Option<UiNodeId>,
    selected_nodes: Vec<UiNodeId>,
    snapshot: Option<Arc<UiAuthorSnapshot>>,
    error: Option<String>,
    generation: Arc<AtomicU64>,
    pub(super) refresh_requested: bool,
    #[cfg(feature = "memory-authoring-test")]
    deferred_projection: Option<UiDeferredProjection>,
    // Read-projection demand only; ProjectSession remains the author authority.
    layout_projection_active: bool,
    layout_projection_deferred: bool,
    pending: Option<UiRequestKey>,
    snapshot_qualification: Option<UiSnapshotQualification>,
    select_created: Option<UiCreatedSelection>,
    font_receipt: Option<UiFontReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    property_receipt: Option<ui_editor_frontend::UiPropertyReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    embedded_content_receipt: Option<ui_editor_frontend::UiEmbeddedContentReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    root_lease: Option<cell_project::ProjectAuthorRootLease>,
    #[cfg(feature = "memory-authoring-test")]
    accepted_projection: Option<(
        UiRequestKey,
        ProjectSessionHandle,
        cell_project::ProjectSessionEditResult,
    )>,
    #[cfg(feature = "memory-authoring-test")]
    receipt_delivery: Option<UiPendingReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) session_edits: bool,
    resource_pending: Option<UiResourceSubmitSource>,
    resource_receipt: Option<UiResourceSubmitReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    publication_read: Option<UiPublicationRead>,
}
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
struct UiPublicationRead {
    session: ProjectSessionHandle,
    binding_generation: u64,
    key: UiRequestKey,
    command: cell_project::ProjectCommandId,
    saved_through: cell_project::ProjectEditCursor,
}

struct UiCreatedSelection {
    key: UiRequestKey,
    applied: Option<(ProjectRevision, std::collections::BTreeSet<UiNodeId>)>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiRequestKey {
    project: ProjectId,
    asset: AssetId,
    generation: u64,
}
/// Already decoded display candidate, never a second author/revision authority.
struct UiSnapshotQualification {
    key: UiRequestKey,
    snapshot: Arc<UiAuthorSnapshot>,
    session: ProjectSessionHandle,
    binding_generation: u64,
    attempts: u8,
    due: web_time::Instant,
}
const MAX_UI_SNAPSHOT_QUALIFICATION_ATTEMPTS: u8 = 8;
#[cfg(feature = "memory-authoring-test")]
struct UiPendingReceipt {
    key: UiRequestKey,
    session: ProjectSessionHandle,
    label: String,
    receipt: cell_project::ProjectSessionEditReceipt,
    bytes: Vec<u8>,
    offset: usize,
    due: web_time::Instant,
    retries: u8,
}
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UiDeferredProjection {
    AwaitingActivation(UiRequestKey),
    Reading(UiRequestKey),
}

pub(super) enum UiTaskEvent {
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
pub(super) struct UiResourceSubmitSource {
    context: UiResourceAuthorContext,
    session: ProjectSessionHandle,
    key: UiRequestKey,
    guard: Arc<AtomicU64>,
    binding_generation: u64,
    request: SemanticActionRequest,
    command_id: Option<cell_project::ProjectCommandId>,
    label: String,
}

pub(super) enum UiResourceSubmitResult {
    Published(Result<cell_project::ProjectCommandResult, ProjectSessionPortError>),
    #[cfg(feature = "memory-authoring-test")]
    Session(Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>),
}

struct UiResourceSubmitReceipt {
    source: UiResourceSubmitSource,
    resolution: Result<bool, String>,
}

fn same_resource_request(a: &SemanticActionRequest, b: &SemanticActionRequest) -> bool {
    a.request_id == b.request_id
        && a.target == b.target
        && a.operation == b.operation
        && a.arguments == b.arguments
        && a.expected_revision == b.expected_revision
        && a.dry_run == b.dry_run
}

impl UiResourceSubmitSource {
    fn validate(&self) -> Result<(), ProjectSessionPortError> {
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

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static UI semantic name")
}
fn failure(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "UI author", message)
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn ordinary_ui_target(asset: AssetId, target: &SemanticRef) -> bool {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &target.identity else {
        return false;
    };
    path.as_str()
        .strip_prefix("ui/widget/")
        .and_then(|value| value.parse::<UiNodeId>().ok())
        .is_some_and(|node| *target == ui_editor::widget_ref(asset, node))
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn ordinary_ui_node_update(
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

fn decode_ui_author_snapshot(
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

fn added_ui_nodes(changes: &[cell_project::ProjectChange], asset: AssetId) -> BTreeSet<UiNodeId> {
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
    fn sync_layout_selection(&mut self, s: &UiAuthorSnapshot) {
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
            let roots: Vec<_> = added
                .iter()
                .copied()
                .filter(|id| {
                    document.nodes.contains_key(id)
                        && document
                            .parent_of(*id)
                            .is_some_and(|parent| !added.contains(&parent))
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
    pub(super) fn set_test_snapshot(&mut self, snapshot: UiAuthorSnapshot) {
        self.snapshot = Some(Arc::new(snapshot));
    }
}
impl ProjectController {
    pub(super) fn install_open_document_ui(
        &mut self,
        baseline: cell_project::ProjectDocumentBaseline,
        layout: LayoutDocument,
    ) -> Result<(), ProjectSessionPortError> {
        let source = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
            .ok_or_else(|| failure(ProjectSessionErrorCode::InvalidTarget, "主 UI 会话未安装"))?;
        source.authorize_document_view(baseline)?;
        let author = source.current_open_document(baseline.asset())?;
        if author.baseline != baseline || author.dirty {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "主 UI 作者来源已变化",
            ));
        }
        let snapshot = Arc::new(UiAuthorSnapshot {
            project: baseline.project(),
            asset: baseline.asset(),
            project_revision: baseline.project_revision(),
            document_revision: baseline.document_revision(),
            document: Some(layout),
            dirty: author.dirty,
            #[cfg(feature = "memory-authoring-test")]
            edit_cursor: Some(cell_project::ProjectEditCursor {
                session: baseline.session(),
                seq: baseline.project_revision().value(),
            }),
        });
        self.ui_author.asset = Some(baseline.asset());
        self.ui_author.sync_layout_selection(&snapshot);
        self.ui_author.snapshot = Some(snapshot);
        Ok(())
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn session_ui_projection_ready(
        &self,
        cursor: cell_project::ProjectEditCursor,
    ) -> bool {
        self.ui_author.snapshot.as_ref().is_some_and(|snapshot| {
            Some(snapshot.asset) == self.active_ui_asset() && snapshot.edit_cursor == Some(cursor)
        }) && !self.ui_author.refresh_requested
            && self.ui_author.error.is_none()
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn advance_session_ui_cursor(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(snapshot) = self.ui_author.snapshot.as_mut() else {
            return;
        };
        if snapshot.edit_cursor != Some(accepted.from)
            || super::production_authoring::author_body_changed(&accepted.changes, snapshot.asset)
        {
            return;
        }
        let next = Arc::make_mut(snapshot);
        next.edit_cursor = Some(accepted.to);
        for change in &accepted.changes {
            if let cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && *asset == next.asset
            {
                next.dirty = *dirty;
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn invalidate_session_ui_changes(
        &mut self,
        changes: &[cell_project::ProjectChange],
    ) {
        if self.ui_author.snapshot.as_ref().is_some_and(|snapshot| {
            super::production_authoring::author_body_changed(changes, snapshot.asset)
        }) {
            self.invalidate_ui_snapshot();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn defer_session_ui_projection(&mut self, asset: AssetId) {
        if self
            .ui_author
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.asset == asset)
        {
            self.invalidate_ui_snapshot();
            self.ui_author.deferred_projection = self
                .ui_request_key()
                .map(UiDeferredProjection::AwaitingActivation);
            self.ui_author.layout_projection_deferred = true;
            if !self.ui_author.layout_projection_active {
                self.ui_author.refresh_requested = false;
                self.ui_author.error = Some("界面待更新".into());
            }
        }
    }

    /// Resume only the retired lease of this active owner. A scalar receipt keeps
    /// its old host body for display, never as a current author/save authority.
    pub(crate) fn resume_deferred_ui_projection(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(UiDeferredProjection::AwaitingActivation(key)) =
            self.ui_author.deferred_projection
            && Some(key) == self.ui_request_key()
            && !self.ui_author.refresh_requested
            && self.ui_author.pending.is_none()
        {
            self.ui_author.deferred_projection = Some(UiDeferredProjection::Reading(key));
            self.ui_author.refresh_requested = true;
            self.ui_author.error = Some("正在读取 UI…".into());
            return self.start_ui_refresh();
        }
        None
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn rebase_session_ui_revision(
        &mut self,
        from: ProjectRevision,
        to: ProjectRevision,
    ) {
        if let Some(snapshot) = self.ui_author.snapshot.as_mut()
            && snapshot.project_revision == from
        {
            Arc::make_mut(snapshot).project_revision = to;
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn rebase_session_ui_publication(
        &mut self,
        saved: &cell_project::ProjectSessionSaveResult,
    ) {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return;
        };
        if snapshot.project_revision > saved.command.revision
            || self.current_project_id() != Some(snapshot.project)
        {
            return;
        }
        let asset = snapshot.asset;
        let document_revision = snapshot.document_revision;
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let metadata = publication_handoff_tests::at_ui_metadata(|| {
            self.checked_session_author_metadata(asset, saved.command.revision)
        });
        #[cfg(not(all(test, not(target_arch = "wasm32"))))]
        let metadata = self.checked_session_author_metadata(asset, saved.command.revision);
        match metadata {
            Ok(metadata)
                if metadata.document_revision == document_revision
                    && metadata.cursor.session == saved.saved_through.session
                    && self
                        .ui_author
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.edit_cursor)
                        .is_some_and(|cursor| cursor.session == metadata.cursor.session) =>
            {
                let next = Arc::make_mut(
                    self.ui_author
                        .snapshot
                        .as_mut()
                        .expect("checked UI snapshot"),
                );
                next.project_revision = saved.command.revision;
                next.dirty = metadata.dirty;
                next.edit_cursor = Some(metadata.cursor);
                self.ui_author.publication_read = None;
                if self
                    .ui_author
                    .error
                    .as_ref()
                    .is_some_and(|e| e.starts_with("保存已完成，UI 回显"))
                {
                    self.ui_author.error = None;
                }
            }
            Ok(_) => self.request_ui_publication_read(saved),
            Err(error)
                if matches!(
                    error.code(),
                    ProjectSessionErrorCode::Busy
                        | ProjectSessionErrorCode::RevisionConflict
                        | ProjectSessionErrorCode::Unsupported
                ) =>
            {
                self.request_ui_publication_read(saved)
            }
            Err(error) => {
                self.ui_author.publication_read = None;
                self.ui_author.error = Some(format!("保存已完成，UI 回显读取失败：{error}"));
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    fn request_ui_publication_read(&mut self, saved: &cell_project::ProjectSessionSaveResult) {
        // Retire the old view lease, not the confirmed author edit or save receipt.
        // Existing bounded UI read admission owns all subsequent IO and identity checks.
        let awaiting_layout = !self.ui_author.layout_projection_active
            && self.ui_author.deferred_projection.is_some_and(|deferred| {
                let (UiDeferredProjection::AwaitingActivation(key)
                | UiDeferredProjection::Reading(key)) = deferred;
                self.ui_request_key() == Some(key)
            });
        self.invalidate_ui_snapshot();
        if let (Some(key), Some(session)) = (self.ui_request_key(), self.session.clone()) {
            self.ui_author.publication_read = Some(UiPublicationRead {
                session,
                binding_generation: self.session_binding_generation,
                key,
                command: saved.command.command_id,
                saved_through: saved.saved_through,
            });
            if awaiting_layout {
                // Publication cannot turn inactive display payload into a current
                // author body. Preserve this exact save handoff, then let Layout
                // activation request its one authorized image through the same lane.
                self.ui_author.deferred_projection =
                    Some(UiDeferredProjection::AwaitingActivation(key));
                self.ui_author.layout_projection_deferred = true;
                self.ui_author.refresh_requested = false;
            }
            self.ui_author.error = Some("保存已完成，UI 回显待读取".into());
        }
    }

    #[cfg(all(feature = "memory-authoring-test", test))]
    pub fn enable_ui_session_edits_for_test(&mut self) {
        self.ui_author.session_edits = true;
        self.invalidate_ui_snapshot();
    }
    pub fn ui_editor_active(&self) -> bool {
        !self.author_surface_suspended && self.active_editor == EditorKind::Ui
    }
    pub fn active_ui_asset(&self) -> Option<AssetId> {
        self.ui_editor_active()
            .then_some(self.ui_author.asset)
            .flatten()
    }
    pub fn ui_snapshot(&self) -> Option<&UiAuthorSnapshot> {
        self.ui_author
            .snapshot
            .as_deref()
            .filter(|s| Some(s.asset) == self.active_ui_asset())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn ui_property_receipt(&self) -> Option<&ui_editor_frontend::UiPropertyReceipt> {
        self.ui_author.property_receipt.as_ref().filter(|receipt| {
            self.ui_snapshot().is_some_and(|snapshot| {
                snapshot.project == receipt.project
                    && snapshot.asset == receipt.asset
                    && snapshot.document_revision == receipt.after_revision
            })
        })
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn ui_embedded_content_receipt(
        &self,
    ) -> Option<&ui_editor_frontend::UiEmbeddedContentReceipt> {
        self.ui_author
            .embedded_content_receipt
            .as_ref()
            .filter(|receipt| {
                self.ui_snapshot().is_some_and(|snapshot| {
                    snapshot.project == receipt.project
                        && snapshot.asset == receipt.asset
                        && snapshot.edit_cursor == Some(receipt.after_cursor)
                })
            })
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn project_session_ui_embedded_content(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
        receipt: &blueprint_editor_frontend::content_receipt::BlueprintContentReceipt,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if snapshot.asset != lease.asset()
            || snapshot.project != lease.project()
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return false;
        }
        let blueprint_editor::GraphTarget::Definition {
            definition: definition_id,
            graph: graph_id,
        } = receipt.after.graph;
        let Some(graph) = snapshot
            .document
            .as_ref()
            .and_then(|document| document.attachment.as_ref())
            .and_then(|attachment| attachment.inline_definition())
            .filter(|definition| definition.id == definition_id)
            .and_then(|definition| definition.graphs.iter().find(|graph| graph.id == graph_id))
        else {
            return false;
        };
        let mut nodes = Vec::with_capacity(receipt.nodes.len());
        for patch in &receipt.nodes {
            let Some(before) = graph.data.nodes.iter().find(|node| node.id == patch.id) else {
                return false;
            };
            if patch
                .title
                .as_ref()
                .is_some_and(|(value, _)| before.title != *value)
                || patch
                    .enabled
                    .is_some_and(|(value, _)| before.enabled != value)
                || patch.property.as_ref().is_some_and(|(value, _)| {
                    !blueprint_editor_frontend::content_receipt::property_image_matches(
                        &before.property,
                        value,
                    )
                })
            {
                return false;
            }
            let mut after = before.clone();
            if let Some((_, value)) = &patch.title {
                after.title = value.clone();
            }
            if let Some((_, value)) = patch.enabled {
                after.enabled = value;
            }
            if let Some((_, value)) = &patch.property {
                after.property = value.clone();
            }
            nodes.push(ui_editor_frontend::UiEmbeddedContentNodePatch {
                before: before.clone(),
                after,
            });
        }
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        let blueprint_editor::BehaviorSource::Inline { definition } = &mut snapshot
            .document
            .as_mut()
            .expect("checked document")
            .attachment
            .as_mut()
            .expect("checked attachment")
            .source
        else {
            unreachable!()
        };
        let graph = definition
            .graphs
            .iter_mut()
            .find(|graph| graph.id == graph_id)
            .expect("checked graph");
        for patch in &nodes {
            *graph
                .data
                .nodes
                .iter_mut()
                .find(|node| node.id == patch.after.id)
                .expect("checked node") = patch.after.clone();
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.ui_author.embedded_content_receipt =
            Some(ui_editor_frontend::UiEmbeddedContentReceipt {
                project: lease.project(),
                asset: lease.asset(),
                project_revision: lease.published_revision(),
                before_revision,
                after_revision: lease.author_revision(),
                before_cursor: accepted.from,
                after_cursor: accepted.to,
                definition: definition_id,
                graph: graph_id,
                nodes,
            });
        self.ui_author.property_receipt = None;
        self.ui_author.font_receipt = None;
        self.ui_author.root_lease = Some(lease);
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.ui_author.deferred_projection = None;
        self.ui_author.layout_projection_deferred = false;
        true
    }
    #[cfg(test)]
    pub(super) fn ui_view_generation_for_test(&self) -> u64 {
        self.ui_author.generation.load(Ordering::Acquire)
    }
    /// Return to a retained UI document after a proven unrelated Blueprint/Scene
    /// author edit. The document revision and retained preview stay unchanged;
    /// only the ProjectSession-verified project baseline advances.
    pub(super) fn try_rebase_retained_ui(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if self.ui_author.pending.is_some()
            || self.ui_author.error.is_some()
            || self.ui_author.refresh_requested
        {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits {
            if snapshot.project != current.project_id || snapshot.asset != asset {
                return false;
            }
            let Some(metadata) = self.current_session_author_metadata(asset, target_revision)
            else {
                // A formally loaded saved-only body may not have a working-set
                // image yet. Reuse only its exact original author lease; never
                // infer unchanged content from the published revision alone.
                let Some(cursor) = snapshot.edit_cursor else {
                    return false;
                };
                let Some(session) = self.session.as_ref() else {
                    return false;
                };
                return snapshot.project_revision == target_revision
                    && self.scene.authoring_error.is_none()
                    && self
                        .scene
                        .authoring_binding
                        .as_ref()
                        .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, session))
                    && session
                        .session_author_image(
                            current.project_id,
                            asset,
                            target_revision,
                            cursor,
                            LayoutBudget::default().max_bytes as u64,
                        )
                        .is_err_and(|error| error.code() == ProjectSessionErrorCode::Unsupported)
                    && session.edit_cursor().is_ok_and(|actual| actual == cursor)
                    && session.current_explorer_snapshot().is_ok_and(|latest| {
                        latest.project_id == current.project_id
                            && latest.generation == current.generation
                            && latest.entries.iter().any(|entry| {
                                entry.key == (ProjectEntryRef::Asset { id: asset })
                                    && entry.kind
                                        == (ProjectEntryKind::Asset {
                                            asset_kind: AssetKind::Custom("ui".into()),
                                        })
                            })
                    });
            };
            if metadata.document_revision != snapshot.document_revision
                || snapshot
                    .edit_cursor
                    .is_none_or(|cursor| cursor.session != metadata.cursor.session)
            {
                return false;
            }
            let next = Arc::make_mut(
                self.ui_author
                    .snapshot
                    .as_mut()
                    .expect("checked UI snapshot"),
            );
            next.project_revision = target_revision;
            next.edit_cursor = Some(metadata.cursor);
            next.dirty = metadata.dirty;
            return true;
        }
        if snapshot.project_revision == target_revision {
            return snapshot.project == current.project_id && snapshot.asset == asset;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog.assets.get(&asset).is_none_or(|record| {
                record.id != asset || record.kind != AssetKind::Custom("ui".into())
            })
            || changed_assets.iter().any(|changed| {
                catalog.assets.get(changed).is_none_or(|record| {
                    record.id != *changed
                        || !matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                })
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let old_revision = snapshot.project_revision;
        Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"))
            .project_revision = target_revision;
        self.ui_author.font_receipt = self.ui_author.font_receipt.take().and_then(|mut receipt| {
            if receipt.project == current.project_id
                && receipt.asset == asset
                && receipt.project_revision == old_revision
            {
                receipt.project_revision = target_revision;
                Some(receipt)
            } else {
                None
            }
        });
        true
    }
    pub(crate) fn ui_font_receipt(&self) -> Option<&UiFontReceipt> {
        self.ui_author.font_receipt.as_ref()
    }
    pub fn ui_selected_node(&self) -> Option<UiNodeId> {
        self.active_ui_asset().and(self.ui_author.selected)
    }
    pub fn ui_error(&self) -> Option<&str> {
        self.ui_author.error.as_deref()
    }
    pub fn ui_status(&self) -> String {
        if let Some(error) = self.ui_error() {
            return error.into();
        }
        match self.ui_snapshot() {
            Some(s) => format!(
                "UI · Revision {}{}",
                s.project_revision.value(),
                if s.dirty {
                    " · 未保存"
                } else {
                    " · 已保存"
                }
            ),
            None => "请从 Project 打开 UI 资源".into(),
        }
    }
    fn current_ui_snapshot(&self) -> Result<&UiAuthorSnapshot, ProjectControllerOutcome> {
        if self.ui_author.error.is_some() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                self.ui_status(),
            ));
        }
        let s = self.ui_snapshot().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "UI 快照尚未加载")
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if s.project != session.manifest().project_id
            || current.project_id != s.project
            || current.generation != s.project_revision.value()
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 快照已过期，请刷新",
            ));
        }
        Ok(s)
    }
    pub fn ui_clear_selection(&mut self) -> ProjectControllerOutcome {
        if self.author_surface_suspended() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 作者表面当前未激活",
            );
        }
        self.ui_author.selected = None;
        self.ui_author.selected_nodes.clear();
        outcome("已清除 UI 选择")
    }
    pub fn ui_select_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if !snapshot
            .document
            .as_ref()
            .is_some_and(|d| d.nodes.contains_key(&node))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前文档",
            );
        }
        self.ui_author.selected = Some(node);
        self.ui_author.selected_nodes = vec![node];
        outcome("已选择 UI 节点")
    }
    pub fn ui_selected_nodes(&self) -> &[UiNodeId] {
        if self.active_ui_asset().is_some() {
            &self.ui_author.selected_nodes
        } else {
            &[]
        }
    }
    pub fn ui_select_nodes(
        &mut self,
        primary: Option<UiNodeId>,
        mut nodes: Vec<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        nodes.sort();
        nodes.dedup();
        if primary.is_some_and(|id| !nodes.contains(&id))
            || primary.is_none() != nodes.is_empty()
            || !snapshot
                .document
                .as_ref()
                .is_some_and(|doc| nodes.iter().all(|id| doc.nodes.contains_key(id)))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 选择与当前文档不一致",
            );
        }
        self.ui_author.selected = primary;
        self.ui_author.selected_nodes = nodes;
        outcome("已更新 UI 选择")
    }
    #[cfg(test)]
    fn ui_node_reference(&self, node: UiNodeId) -> Option<SemanticValue> {
        Some(SemanticValue::Reference(Box::new(
            SemanticRef::document_path(
                name("ui.widget"),
                self.active_ui_asset()?.into_raw(),
                SemanticPath::new(format!("ui/widget/{node}")).ok()?,
            ),
        )))
    }
    pub fn ui_set_layouts(
        &mut self,
        edits: Vec<(UiNodeId, StoredSlot)>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::layout_set(
            self.active_ui_asset(),
            edits,
        ))
    }
    pub fn ui_delete_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::delete_nodes(
            self.active_ui_asset(),
            nodes,
        ))
    }
    fn ui_apply_plan(
        &mut self,
        plan: Result<UiAuthorCommandPlan, UiAuthorPlanError>,
    ) -> ProjectControllerOutcome {
        match plan {
            Ok(plan) if self.active_ui_asset() == Some(plan.asset) => {
                self.ui_action(plan.operation, Some(plan.target), plan.arguments)
            }
            Ok(_) => scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 命令目标资源已改变",
            ),
            Err(error) => scene_controller_error(error.code, error.message),
        }
    }
    /// Existing handlers navigate without author writes; missing handlers use
    /// the same atomic owner-document behavior command as Agent authoring.
    pub fn ui_ensure_event_handler(
        &mut self,
        intent: &ui_editor_frontend::author_view::UiEventHandlerIntent,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        if snapshot.project != intent.project
            || snapshot.asset != intent.asset
            || snapshot.project_revision != intent.project_revision
            || snapshot.document_revision != intent.revision
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "事件入口的所属资源或原版本已变化",
            );
        }
        let Some(document) = &snapshot.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        if document.root != intent.root
            || intent
                .target
                .is_some_and(|target| !document.nodes.contains_key(&target))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "事件入口目标不属于当前界面",
            );
        }
        if intent.action == ui_editor_frontend::author_view::UiEventHandlerAction::Ensure
            && document
                .attachment
                .as_ref()
                .is_some_and(|a| a.inline_definition().is_none())
        {
            return ProjectControllerOutcome {
                status: "读取共享事件来源".into(),
                ..Default::default()
            };
        }
        use ui_editor_frontend::author_view::UiEventHandlerAction;
        if intent.action != UiEventHandlerAction::Ensure {
            let definition = document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition());
            let Some(definition) = definition else {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    "共享来源的事件属于蓝图库；请打开来源配置，不删除其他实例的处理器",
                );
            };
            let (target, operation, arguments) = match &intent.action {
                UiEventHandlerAction::Unbind => {
                    let Some((_, entry)) = ui_editor::behavior::event_handler_entry(
                        document,
                        &intent.host_event,
                        intent.target,
                    ) else {
                        return scene_controller_error(
                            ProjectSessionErrorCode::InvalidTarget,
                            "事件绑定已变化",
                        );
                    };
                    let slot = document.attachment.as_ref().map(|a| &a.slot).unwrap();
                    let handler = definition
                        .handlers
                        .iter()
                        .find(|h| {
                            h.entry == entry
                                && h.host_event == intent.host_event
                                && match (h.target, intent.target) {
                                    (None, None) => true,
                                    (Some(binding), Some(node)) => slot
                                        .targets
                                        .get(&binding)
                                        .is_some_and(|target| target.node() == node),
                                    _ => false,
                                }
                        })
                        .unwrap();
                    (
                        blueprint_editor::behavior::member_ref(
                            intent.asset.into_raw(),
                            definition.id,
                            "handlers",
                            handler.id,
                        ),
                        "behavior.handler_remove",
                        BTreeMap::new(),
                    )
                }
                UiEventHandlerAction::Bind(handler)
                | UiEventHandlerAction::BindEntry { event: handler, .. } => {
                    let mut args = BTreeMap::from([
                        (
                            name("behavior.host_event"),
                            SemanticValue::Text(intent.host_event.clone()),
                        ),
                        (
                            name("behavior.handler"),
                            SemanticValue::Reference(Box::new(handler.clone())),
                        ),
                    ]);
                    if let UiEventHandlerAction::BindEntry { event, entry } = &intent.action {
                        args.remove(&name("behavior.handler"));
                        args.insert(
                            name("behavior.event"),
                            SemanticValue::Reference(Box::new(event.clone())),
                        );
                        args.insert(
                            name("behavior.entry"),
                            SemanticValue::Reference(Box::new(entry.clone())),
                        );
                    }
                    if let Some(node) = intent.target {
                        args.insert(
                            name("behavior.target"),
                            SemanticValue::Reference(Box::new(SemanticRef::document_path(
                                name("ui.widget"),
                                intent.asset.into_raw(),
                                SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
                            ))),
                        );
                    }
                    (
                        blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                        "behavior.event_handler_bind",
                        args,
                    )
                }
                UiEventHandlerAction::Ensure => unreachable!(),
            };
            return self.execute_ui_command(
                ProjectCommand::ApplySemanticAction {
                    asset: intent.asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target,
                        operation: name(operation),
                        arguments,
                        expected_revision: Some(intent.revision),
                        dry_run: false,
                    },
                },
                "修改 UI 事件绑定",
            );
        }
        if ui_editor::behavior::event_handler_graph(document, &intent.host_event, intent.target)
            .is_some()
        {
            return ProjectControllerOutcome {
                status: "打开已有事件处理逻辑".into(),
                ..Default::default()
            };
        }
        let mut arguments = BTreeMap::from([(
            name("behavior.host_event"),
            SemanticValue::Text(intent.host_event.clone()),
        )]);
        if let Some(target) = intent.target {
            if let Some(widget) = document.nodes.get(&target) {
                let label = match intent.host_event.as_str() {
                    "ui.activate" => "点击 Click",
                    "ui.value_changed" => "值变化 ValueChanged",
                    "ui.submitted" => "提交 Submitted",
                    _ => intent.host_event.as_str(),
                };
                let default_name = format!("{}-{}", widget.tag.to_ascii_lowercase(), widget.id);
                let widget_name = if widget.name == default_name {
                    &widget.tag
                } else {
                    &widget.name
                };
                arguments.insert(
                    name("behavior.name"),
                    SemanticValue::Text(format!("{label} ({widget_name})")),
                );
            }
            arguments.insert(
                name("behavior.target"),
                SemanticValue::Reference(Box::new(SemanticRef::document_path(
                    name("ui.widget"),
                    intent.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{target}")).expect("UI widget path"),
                ))),
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: intent.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                operation: name("behavior.event_handler_ensure"),
                arguments,
                expected_revision: Some(intent.revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "创建 UI 事件处理逻辑")
    }
    pub(crate) fn ui_resource_author_context(&self) -> Option<UiResourceAuthorContext> {
        self.ui_resource_author_context_result().ok().flatten()
    }
    pub(crate) fn ui_resource_author_context_result(
        &self,
    ) -> Result<Option<UiResourceAuthorContext>, ProjectSessionPortError> {
        let Some(snapshot) = self.ui_snapshot() else {
            return Ok(None);
        };
        let Some(document) = snapshot.document.as_ref() else {
            return Ok(None);
        };
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        session.authorize_asset_views(
            snapshot.project,
            &[snapshot.asset],
            snapshot.project_revision,
        )?;
        let node = self.ui_selected_node().unwrap_or(document.root);
        if !document.nodes.contains_key(&node) {
            return Ok(None);
        }
        let edit_cursor = session.author_cursor()?;
        Ok(Some(UiResourceAuthorContext {
            project: snapshot.project,
            asset: snapshot.asset,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
            session_generation: self.application_session_generation(),
            node,
            edit_cursor,
        }))
    }

    /// Source reads are independent of the run-start Draft/read gate. The
    /// formal query port still authorizes every asset and preserves this lease.
    pub(crate) fn ui_resource_author_source(
        &self,
        context: UiResourceAuthorContext,
    ) -> Result<ProjectSessionHandle, String> {
        if self.ui_resource_author_context() != Some(context) {
            return Err("UI 资源读取的作者来源已过期".into());
        }
        let session = self.session.as_ref().ok_or("项目已关闭")?;
        session
            .authorize_asset_views(context.project, &[context.asset], context.project_revision)
            .map_err(|error| error.to_string())?;
        if self.application_session_generation() != context.session_generation {
            return Err("UI 资源读取的项目或会话已变化".into());
        }
        Ok(session.clone())
    }

    pub(crate) fn apply_ui_resource_author_request(
        &mut self,
        context: UiResourceAuthorContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.ui_resource_author_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 资源组合表单来源已过期，请重新读取",
            );
        }
        let owns_target = matches!(&request.target.identity,
            cell_semantics::SemanticIdentity::DocumentPath { document, .. }
                if *document == context.asset.into_raw());
        if !owns_target
            || !matches!(
                request.operation.as_str(),
                "ui.resource_instance_create"
                    | "ui.resource_instance_rebind"
                    | "ui.constructor_property_set"
                    | "ui.public_slot_declare"
                    | "ui.public_slot_remove"
                    | "ui.slot_content_attach"
                    | "ui.slot_content_detach"
            )
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "资源组合表单操作或完整作者目标身份无效",
            );
        }
        if !self.has_project_write_access() {
            return scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "UI resource project is not writable",
            );
        }
        if self.has_pending_author_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目未就绪或没有写权限");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        let Some(key) = self.ui_request_key() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI resource view is absent",
            );
        };
        #[cfg(feature = "memory-authoring-test")]
        let memory = self.ui_author.session_edits;
        #[cfg(not(feature = "memory-authoring-test"))]
        let memory = false;
        if memory && context.edit_cursor.is_none() {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI resource author cursor is absent",
            );
        }
        let source = UiResourceSubmitSource {
            context,
            session,
            key,
            guard: self.ui_author.generation.clone(),
            binding_generation: self.session_binding_generation,
            request,
            command_id: memory.then(|| cell_id::SystemIdGenerator.generate()),
            label: label.to_owned(),
        };
        self.ui_author.resource_receipt = None;
        self.ui_author.resource_pending = Some(source.clone());
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        self.dispatch_task(
            move || async move {
                let mut apply_started = false;
                #[cfg(feature = "memory-authoring-test")]
                let session_result = if memory {
                    Some(
                        async {
                            source.validate()?;
                            let prepared = source
                                .session
                                .prepare_session_edit(
                                    source.command_id.expect("frozen Session command ID"),
                                    ProjectCommand::ApplySemanticAction {
                                        asset: context.asset,
                                        request: source.request.clone(),
                                    },
                                    source.label.clone(),
                                    context.project_revision,
                                    context.edit_cursor.expect("validated full author cursor"),
                                )
                                .await?;
                            source.validate()?;
                            apply_started = true;
                            source.session.apply_prepared_session_edit(prepared).await
                        }
                        .await,
                    )
                } else {
                    None
                };
                #[cfg(feature = "memory-authoring-test")]
                if let Some(result) = session_result {
                    let delivery = match &result {
                        Ok(accepted)
                            if accepted.status
                                == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                        {
                            Some(
                                source
                                    .session
                                    .session_author_image(
                                        key.project,
                                        key.asset,
                                        context.project_revision,
                                        accepted.to,
                                        LayoutBudget::default().max_bytes as u64,
                                    )
                                    .and_then(|image| {
                                        if image.project != key.project
                                            || image.asset != key.asset
                                            || image.published_revision != context.project_revision
                                            || image.cursor != accepted.to
                                        {
                                            return Err(failure(
                                                ProjectSessionErrorCode::InvalidTarget,
                                                "UI resource author image identity changed",
                                            ));
                                        }
                                        decode_ui_author_snapshot(
                                            key.project,
                                            key.asset,
                                            context.project_revision,
                                            image.document,
                                            Some(accepted.to),
                                        )
                                    }),
                            )
                        }
                        _ => None,
                    };
                    return ProjectTaskEvent::Ui(UiTaskEvent::ResourceEdited {
                        source: Box::new(source),
                        result: UiResourceSubmitResult::Session(result),
                        delivery,
                        apply_started,
                    });
                }
                let result = async {
                    source.validate()?;
                    let prepared = source
                        .session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request: source.request.clone(),
                            },
                            source.label.clone(),
                            context.project_revision,
                        )
                        .await?;
                    source.validate()?;
                    apply_started = true;
                    source.session.apply_prepared(prepared).await
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::ResourceEdited {
                    source: Box::new(source),
                    result: UiResourceSubmitResult::Published(result),
                    delivery: None,
                    apply_started,
                })
            },
            "正在校验 UI 资源组合…".into(),
        )
    }

    pub(crate) fn ui_resource_submission_resolution(
        &self,
        context: UiResourceAuthorContext,
        request: &SemanticActionRequest,
        session: &ProjectSessionHandle,
    ) -> Option<Result<bool, String>> {
        let receipt = self.ui_author.resource_receipt.as_ref()?;
        (receipt.source.context == context
            && ProjectSessionHandle::ptr_eq(&receipt.source.session, session)
            && same_resource_request(&receipt.source.request, request))
        .then(|| receipt.resolution.clone())
    }

    fn apply_ui_resource_submit_result(
        &mut self,
        source: UiResourceSubmitSource,
        result: UiResourceSubmitResult,
        delivery: Option<Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>>,
        apply_started: bool,
    ) -> ProjectControllerOutcome {
        let own_pending = self
            .ui_author
            .resource_pending
            .as_ref()
            .is_some_and(|pending| {
                pending.context == source.context
                    && ProjectSessionHandle::ptr_eq(&pending.session, &source.session)
                    && same_resource_request(&pending.request, &source.request)
            });
        if own_pending {
            self.ui_author.resource_pending = None;
            if self.ui_author.pending == Some(source.key) {
                self.ui_author.pending = None;
            }
        }
        let same_binding = self.session_binding_generation == source.binding_generation
            && self.application_session_generation() == source.context.session_generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source.session));
        let resolution = match &result {
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Ok(accepted))
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                if source.command_id != Some(accepted.command_id)
                    || Some(accepted.from) != source.context.edit_cursor
                    || accepted.published_revision != source.context.project_revision
                {
                    Err("Accepted UI resource receipt does not match its frozen request".into())
                } else {
                    Ok(true)
                }
            }
            UiResourceSubmitResult::Published(Ok(result)) => {
                Ok(result.status == cell_project::ProjectCommandStatus::Applied)
            }
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Ok(_)) => Ok(false),
            UiResourceSubmitResult::Published(Err(error)) => {
                if apply_started {
                    Err(error.to_string())
                } else {
                    Ok(false)
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Err(error)) => {
                if apply_started {
                    Err(error.to_string())
                } else {
                    Ok(false)
                }
            }
        };
        self.ui_author.resource_receipt = Some(UiResourceSubmitReceipt {
            source: source.clone(),
            resolution,
        });
        match result {
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(result) => {
                if !same_binding {
                    if let Ok(accepted) = &result
                        && accepted.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession
                    {
                        self.record_session_accepted(
                            source.context.project,
                            source.session,
                            accepted,
                        );
                    }
                    return outcome(
                        "Original UI resource result consumed; current source was not changed",
                    );
                }
                self.apply_ui_event(UiTaskEvent::SessionEdited {
                    key: source.key,
                    session: source.session,
                    label: source.label,
                    result,
                    delivery,
                })
            }
            UiResourceSubmitResult::Published(result) => {
                if !same_binding {
                    return outcome(
                        "Original published UI resource result consumed; current source was not changed",
                    );
                }
                match result {
                    Ok(result) => self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result,
                        label: source.label,
                        effects: CommandCompletionEffects::default(),
                    }),
                    Err(error) => scene_port_outcome(error),
                }
            }
        }
    }

    #[cfg(test)]
    pub fn ui_behavior_graph(
        &self,
        host_event: &str,
        target: Option<UiNodeId>,
    ) -> Option<blueprint_editor::GraphTarget> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        ui_editor::behavior::event_handler_graph(document, host_event, target)
    }

    pub fn ui_behavior_entry(
        &self,
        host_event: &str,
        target: Option<ui_editor::UiNodeId>,
    ) -> Option<(u64, blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        let (graph, node) = ui_editor::behavior::event_handler_entry(document, host_event, target)?;
        Some((snapshot.document_revision, graph, node))
    }

    pub fn ui_create_widget(
        &mut self,
        tag: &str,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let kind = match tag {
            "AnchorPanel" => "anchor_panel",
            "OverlayPanel" => "overlay_panel",
            "Canvas" => "canvas",
            "Panel" => "panel",
            "VBox" => "vbox",
            "HBox" => "hbox",
            "Label" => "label",
            "Button" => "button",
            "TextInput" => "text_input",
            "Slider" => "slider",
            v => v,
        };
        self.ui_action(
            "ui.widget_create",
            parent,
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text(kind.into()))]),
        )
    }

    pub(crate) fn ui_create_widget_from_palette(
        &mut self,
        tag: &str,
        parent: UiNodeId,
    ) -> ProjectControllerOutcome {
        let result = self.ui_create_widget(tag, Some(parent));
        self.select_created_after(result)
    }

    fn select_created_after(
        &mut self,
        result: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if result.error_code.is_none() {
            self.ui_author.select_created = self
                .ui_author
                .pending
                .map(|key| UiCreatedSelection { key, applied: None });
        }
        result
    }

    pub fn ui_clone_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        self.ui_action("ui.widget_clone", Some(node), BTreeMap::new())
    }
    /// Copy only the current authorized snapshot; no command or history is produced.
    pub fn ui_copy_fragment(&self, nodes: &[UiNodeId]) -> Result<String, String> {
        let snapshot = self.current_ui_snapshot().map_err(|error| error.status)?;
        let document = snapshot
            .document
            .as_ref()
            .ok_or("当前 UI 作者映像尚未就绪")?;
        let registry = eui::WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        document
            .copy_fragment(nodes, &registry, budget)
            .and_then(|fragment| fragment.encode(&registry, budget))
            .map_err(|error| error.to_string())
    }
    /// Parent defaults to a selected container, the primary selection's parent, or root.
    pub fn ui_paste_fragment(
        &mut self,
        payload: String,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        let Some(document) = snapshot.document.as_ref() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        let registry = eui::WidgetFactoryRegistry::default();
        let parent = parent
            .or_else(|| {
                self.ui_selected_node().map(|selected| {
                    let container = document
                        .nodes
                        .get(&selected)
                        .and_then(|node| registry.descriptor(&node.tag))
                        .is_some_and(|descriptor| {
                            descriptor.child_policy != eui::WidgetChildPolicy::None
                        });
                    if container {
                        selected
                    } else {
                        document.parent_of(selected).unwrap_or(document.root)
                    }
                })
            })
            .unwrap_or(document.root);
        let result = self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.fragment"), SemanticValue::Text(payload))]),
        );
        self.select_created_after(result)
    }
    pub fn ui_duplicate_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        let root = self
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .map(|d| d.root);
        let result = self.ui_apply_plan(UiAuthorCommandPlan::duplicate_nodes(
            self.active_ui_asset(),
            root,
            nodes,
        ));
        self.select_created_after(result)
    }
    #[cfg(test)]
    pub fn ui_paste_node(
        &mut self,
        source: UiNodeId,
        parent: UiNodeId,
    ) -> ProjectControllerOutcome {
        let Some(source) = self.ui_node_reference(source) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 剪贴板来源已失效",
            );
        };
        self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.source"), source)]),
        )
    }
    pub fn ui_reorder_node(&mut self, node: UiNodeId, index: usize) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reorder(
            self.active_ui_asset(),
            node,
            index,
        ))
    }
    pub fn ui_reparent_node(
        &mut self,
        node: UiNodeId,
        parent: UiNodeId,
        index: usize,
        reset_layout: bool,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reparent(
            self.active_ui_asset(),
            node,
            parent,
            index,
            reset_layout,
        ))
    }
    pub fn ui_delete_selected(&mut self) -> ProjectControllerOutcome {
        self.ui_delete_nodes(self.ui_selected_nodes().to_vec())
    }

    pub fn ui_set_layout(&mut self, slot: StoredSlot) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        let value = match ui_editor::UiProjectAdapter::slot_value(&slot) {
            Ok(value) => value,
            Err(e) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    e.to_string(),
                );
            }
        };
        self.ui_action(
            "ui.layout_set",
            Some(node),
            BTreeMap::from([(name("ui.slot"), value)]),
        )
    }
    pub fn ui_set_properties(
        &mut self,
        edits: Vec<ui_editor::author_commands::UiPropertyEdit>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::properties_set(
            self.active_ui_asset(),
            edits,
        ))
    }

    pub(crate) fn ui_create_plot_curve(
        &mut self,
        context: Option<UiResourceAuthorContext>,
        curve: ui_editor::plot_authoring::PendingPlotCurve,
    ) -> ProjectControllerOutcome {
        if let Some(context) = context
            && (self.ui_resource_author_context() != Some(context) || context.node != curve.target)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "函数目录的作者来源已变化，请重新读取",
            );
        }
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(UiAuthorCommandPlan::plot_curve_create(asset, curve))
    }
    pub fn ui_set_plot_curve(
        &mut self,
        curve: ui_editor::plot_authoring::PlotCurveBinding,
    ) -> ProjectControllerOutcome {
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(UiAuthorCommandPlan::plot_curve_set(asset, curve))
    }
    pub(crate) fn ui_set_plot_curve_from_context(
        &mut self,
        context: UiResourceAuthorContext,
        curve: ui_editor::plot_authoring::PlotCurveBinding,
    ) -> ProjectControllerOutcome {
        if self.ui_resource_author_context() != Some(context) || context.node != curve.target {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "函数目录的作者来源已变化，请重新读取",
            );
        }
        self.ui_set_plot_curve(curve)
    }

    pub fn ui_remove_plot_curve(
        &mut self,
        node: UiNodeId,
        series: ui_editor::plot_authoring::PlotSeriesId,
    ) -> ProjectControllerOutcome {
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(Ok(UiAuthorCommandPlan::plot_curve_remove(
            asset, node, series,
        )))
    }

    pub fn ui_set_property(
        &mut self,
        property: &str,
        value: SemanticValue,
    ) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        self.ui_action(
            "ui.property_set",
            Some(node),
            BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text(property.into()),
                ),
                (name("ui.property_value"), value),
            ]),
        )
    }
    fn ui_action(
        &mut self,
        operation: &str,
        node: Option<UiNodeId>,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        let Some(d) = &s.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        let node = node.unwrap_or(d.root);
        if !d.nodes.contains_key(&node) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前资源",
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: s.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    name("ui.widget"),
                    s.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{node}")).expect("UI path"),
                ),
                operation: name(operation),
                arguments,
                expected_revision: Some(s.document_revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "编辑 UI")
    }
    pub fn ui_save(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(UiDeferredProjection::AwaitingActivation(key)) =
            self.ui_author.deferred_projection
            && Some(key) == self.ui_request_key()
        {
            if let Err(error) = self.ensure_bound_authoring() {
                return scene_port_outcome(error);
            }
            let owner = self.ui_request_key();
            if self.ui_author.session_edits
                && owner.is_some_and(|key| {
                    self.blueprint_snapshot().is_some_and(|snapshot| {
                        snapshot.project == key.project && snapshot.asset == key.asset
                    })
                })
            {
                // The accepted graph receipt has the complete current owner lease.
                // Its existing document-save lane publishes that UI asset once;
                // the retained Layout body must not supply an old save cursor.
                return self.save_blueprint_session_edits("保存 UI");
            }
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "请切回布局更新界面后保存",
            );
        }
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };

        if !s.dirty {
            return outcome("UI 已保存");
        }
        self.execute_ui_command(
            ProjectCommand::CommitWorkingCopy {
                asset: s.asset,
                message: "Save UI layout".into(),
            },
            "保存 UI",
        )
    }

    fn execute_ui_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits {
            return match command {
                ProjectCommand::ApplySemanticAction { .. } => {
                    self.execute_ui_session_edit(command, label)
                }
                ProjectCommand::CommitWorkingCopy { .. } => self.save_ui_session_edits(label),
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此 UI 命令",
                ),
            };
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_ui_snapshot() {
            Ok(s) => s.project_revision,
            Err(e) => return e,
        };
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Ui,
            key.project,
            key.asset,
            self.application_session_generation(),
            None,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let result =
            self.dispatch_task(
                move || async move {
                    if let Some(trace) = trace {
                        drop(trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ));
                    }
                    let _round_trip = trace.and_then(|trace| {
                        trace.span(
                            cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                        )
                    });
                    let result = async {
                        let check = || {
                            if generation.load(Ordering::Acquire) == key.generation {
                                Ok(())
                            } else {
                                Err(failure(
                                    ProjectSessionErrorCode::Cancelled,
                                    "UI 资源已切换，取消未发布操作",
                                ))
                            }
                        };
                        check()?;
                        let prepared = session
                            .prepare_command(command, label.clone(), revision)
                            .await?;
                        if let Some(trace) = &mut trace {
                            trace.prepared(prepared.preview().command_id);
                        }
                        check()?;
                        session.apply_prepared(prepared).await
                    }
                    .await;
                    if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                        trace.command = Some(result.command_id);
                        if result.status == cell_project::ProjectCommandStatus::Applied {
                            trace.revision = Some(result.revision);
                        }
                    }
                    ProjectTaskEvent::Ui(UiTaskEvent::Edited { key, label, result })
                        .observed(trace, busy)
                },
                "正在更新 UI…".into(),
            );
        if result.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        result
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn project_session_ui_receipt(
        &mut self,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(key) = self.ui_request_key() else {
            return Ok(false);
        };
        let projected = self.project_accepted_ui_fields(key, session, accepted)?;
        if projected {
            // The compatibility font acknowledgement belongs to the direct
            // Inspector submission. History delivery uses the cursor-bound
            // property receipt and cannot acknowledge an old submitted field.
            self.ui_author.font_receipt = None;
        }
        Ok(projected)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn mark_session_ui_receipt_pending(&mut self) {
        if self.ui_author.snapshot.is_some() {
            self.ui_author.error = Some("作者编辑已接受，完整变更待读取".into());
            self.ui_author.refresh_requested = false;
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn rebind_session_ui_geometry(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_mut() else {
            return false;
        };
        if snapshot.project != lease.project()
            || snapshot.asset != lease.asset()
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return false;
        }
        let Some(snapshot) = Arc::get_mut(snapshot) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: lease.project(),
            asset: lease.asset(),
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: Vec::new(),
        });
        self.ui_author.root_lease = Some(lease);
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.ui_author.deferred_projection = None;
        self.ui_author.layout_projection_deferred = false;
        true
    }

    #[cfg(feature = "memory-authoring-test")]
    fn project_accepted_ui_fields(
        &mut self,
        key: UiRequestKey,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return Ok(false);
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return Ok(false);
        }
        if accepted.from == accepted.to && accepted.changes.is_empty() {
            self.ui_author.error = None;
            self.ui_author.refresh_requested = false;
            return Ok(true);
        }
        let mut record_diff = None;
        let mut targets = BTreeSet::new();
        let mut enabled_changes = BTreeMap::new();
        let mut revision = None;
        let mut dirty = None;
        for change in &accepted.changes {
            match change {
                cell_project::ProjectChange::Semantic {
                    asset,
                    diff,
                    before_author_revision,
                    after_author_revision,
                } if *asset == key.asset
                    && *before_author_revision == Some(snapshot.document_revision) =>
                {
                    if revision.replace(*after_author_revision).is_some() {
                        return Ok(false);
                    }
                    if diff.changes.iter().any(|c|matches!(c,cell_semantics::SemanticChange::PropertyChanged{property,..} if property.as_str()=="ui.authoring_record")){
                        record_diff=Some(diff);
                        continue;
                    }
                    for change in &diff.changes {
                        let target = match change {
                            cell_semantics::SemanticChange::PropertyChanged {
                                target,
                                property,
                                ..
                            } if matches!(
                                property.as_str(),
                                "ui.text" | "ui.name" | "ui.visible" | "ui.attributes"
                            ) =>
                            {
                                target
                            }
                            cell_semantics::SemanticChange::NodeEnabledChanged {
                                target,
                                before,
                                after,
                            } if before != after => target,
                            cell_semantics::SemanticChange::NodeUpdated { before, after }
                                if ordinary_ui_node_update(before, after) =>
                            {
                                &after.reference
                            }
                            _ => return Ok(false),
                        };
                        let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                            &target.identity
                        else {
                            return Ok(false);
                        };
                        if *document != key.asset.into_raw() {
                            return Ok(false);
                        }
                        let Some(node) = path
                            .as_str()
                            .strip_prefix("ui/widget/")
                            .and_then(|id| id.parse::<UiNodeId>().ok())
                        else {
                            return Ok(false);
                        };
                        if *target != ui_editor::widget_ref(key.asset, node) {
                            return Ok(false);
                        }
                        if let cell_semantics::SemanticChange::NodeEnabledChanged {
                            before,
                            after,
                            ..
                        } = change
                        {
                            if enabled_changes.insert(node, (*before, *after)).is_some()
                                || snapshot
                                    .document
                                    .as_ref()
                                    .and_then(|doc| doc.nodes.get(&node))
                                    .is_none_or(|old| old.visible != *before)
                            {
                                return Ok(false);
                            }
                        }
                        targets.insert(node);
                    }
                }
                cell_project::ProjectChange::WorkingCopyChanged {
                    asset,
                    dirty: value,
                } if *asset == key.asset => dirty = Some(*value),
                _ => return Ok(false),
            }
        }
        let Some(Some(revision)) = revision else {
            return Ok(false);
        };
        if (targets.is_empty() && record_diff.is_none()) || targets.len() > 256 {
            return Ok(false);
        }
        let lease = session.session_author_root_lease(
            key.project,
            key.asset,
            accepted.published_revision,
            accepted.to,
            LayoutBudget::default().max_bytes as u64,
        )?;
        if lease.author_revision() != revision || dirty.is_some_and(|v| v != lease.dirty()) {
            return Ok(false);
        }
        let Some(component) = lease.read_component(
            session,
            ui_editor::owning_working::UI_OWNING_WORKING_COMPONENT,
        )?
        else {
            return Ok(self.project_legacy_ui_font(key, accepted, lease));
        };
        let Some(layout) = ui_editor::owning_working::UiWorkingLayout::from_component(component)
        else {
            return Ok(false);
        };
        let Some(document) = snapshot.document.as_ref() else {
            return Ok(false);
        };
        if let Some(diff) = record_diff {
            let Some(update) = layout.layout_read_patch(document, diff) else {
                return Ok(false);
            };
            let property_patches = update
                .property_rows()
                .map(|rows| {
                    rows.map(|after| {
                        Some(ui_editor_frontend::UiPropertyNodePatch {
                            before: document.nodes.get(&after.id)?.clone(),
                            after: after.clone(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()
                })
                .unwrap_or(Some(Vec::new()));
            let Some(patches) = property_patches else {
                return Ok(false);
            };
            let property_only = update.property_rows().is_some();
            let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
                return Ok(false);
            };
            let before_revision = snapshot.document_revision;
            update.apply(snapshot.document.as_mut().expect("verified layout source"));
            snapshot.document_revision = revision;
            snapshot.project_revision = accepted.published_revision;
            snapshot.edit_cursor = Some(accepted.to);
            snapshot.dirty = lease.dirty();
            self.ui_author.property_receipt =
                property_only.then_some(ui_editor_frontend::UiPropertyReceipt {
                    project: key.project,
                    asset: key.asset,
                    project_revision: accepted.published_revision,
                    before_revision,
                    after_revision: revision,
                    before_cursor: accepted.from,
                    after_cursor: accepted.to,
                    nodes: patches,
                });
            self.ui_author.font_receipt = None;
            self.ui_author.embedded_content_receipt = None;
            self.ui_author.root_lease = Some(lease.clone());
            self.ui_author.error = None;
            self.ui_author.refresh_requested = false;
            if self
                .ui_author
                .select_created
                .as_ref()
                .is_some_and(|selection| selection.key == key)
            {
                self.ui_author.select_created = Some(UiCreatedSelection {
                    key,
                    applied: Some((
                        accepted.published_revision,
                        added_ui_nodes(&accepted.changes, key.asset),
                    )),
                });
            }
            let current = self
                .ui_author
                .snapshot
                .as_ref()
                .expect("installed UI projection")
                .clone();
            self.ui_author.sync_layout_selection(&current);
            self.rebind_session_blueprint_ui_fields(accepted, lease);
            return Ok(true);
        }
        let font_patch = accepted.changes.iter().find_map(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. } if *asset == key.asset => {
                ui_editor::LabelFontPatch::prepare(key.asset, document, diff).ok()
            }
            _ => None,
        });
        if layout.root() != document.root || layout.stylesheet() != document.stylesheet {
            return Ok(false);
        }
        let mut patches = Vec::with_capacity(targets.len());
        for node in targets {
            let (Some(before), Some(after)) = (document.nodes.get(&node), layout.node(node)) else {
                return Ok(false);
            };
            if enabled_changes
                .get(&node)
                .is_some_and(|(a, b)| before.visible != *a || after.visible != *b)
            {
                return Ok(false);
            }
            if before.tag != after.tag
                || before.children != after.children
                || before.resource_instance != after.resource_instance
            {
                return Ok(false);
            }
            patches.push(ui_editor_frontend::UiPropertyNodePatch {
                before: before.clone(),
                after: after.clone(),
            });
        }
        let before_revision = snapshot.document_revision;
        // Only the current disposable cache is mutable. An externally retained
        // immutable snapshot is never patched or deep-cloned on this hot path.
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return Ok(false);
        };
        let Some(document) = snapshot.document.as_mut() else {
            return Ok(false);
        };
        for patch in &patches {
            document.nodes.insert(patch.after.id, patch.after.clone());
        }
        snapshot.document_revision = revision;
        snapshot.project_revision = accepted.published_revision;
        snapshot.edit_cursor = Some(accepted.to);
        snapshot.dirty = dirty.unwrap_or(lease.dirty());
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: accepted.published_revision,
            before_revision,
            after_revision: revision,
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: patches,
        });
        self.ui_author.root_lease = Some(lease.clone());
        self.ui_author.font_receipt = font_patch.map(|patch| UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: accepted.published_revision,
            before_revision,
            after_revision: revision,
            patch,
        });
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.rebind_session_blueprint_ui_fields(accepted, lease);
        Ok(true)
    }

    #[cfg(feature = "memory-authoring-test")]
    fn project_legacy_ui_font(
        &mut self,
        key: UiRequestKey,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        let Some(document) = snapshot.document.as_ref() else {
            return false;
        };
        let patch = accepted.changes.iter().find_map(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. } if *asset == key.asset => {
                ui_editor::LabelFontPatch::prepare(key.asset, document, diff).ok()
            }
            _ => None,
        });
        let Some(patch) = patch else { return false };
        let before_node = document.nodes[&patch.target].clone();
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        if patch
            .apply(snapshot.document.as_mut().expect("checked document"))
            .is_err()
        {
            return false;
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        let after_node =
            snapshot.document.as_ref().expect("checked document").nodes[&patch.target].clone();
        self.ui_author.font_receipt = Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            patch,
        });
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: vec![ui_editor_frontend::UiPropertyNodePatch {
                before: before_node,
                after: after_node,
            }],
        });
        self.ui_author.root_lease = Some(lease.clone());
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.rebind_session_blueprint_ui_fields(accepted, lease);
        true
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn execute_ui_session_edit(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Ui,
            key.project,
            key.asset,
            self.application_session_generation(),
            None,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let command_id = cell_id::SystemIdGenerator.generate();
        if let Some(trace) = &mut trace {
            trace.link(command_id);
        }
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace {
                    drop(
                        trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ),
                    );
                }
                let _round_trip = trace.and_then(|trace| {
                    trace.span(
                        cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                    )
                });
                let result = if generation.load(Ordering::Acquire) != key.generation {
                    Err(failure(
                        ProjectSessionErrorCode::Cancelled,
                        "UI 资源已切换，未发出的编辑已取消",
                    ))
                } else {
                    session
                        .accept_session_edit_receipt(
                            command_id,
                            command,
                            label.clone(),
                            revision,
                            cursor,
                        )
                        .await
                };
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                        trace.revision = Some(revision);
                        trace.cursor = Some(result.to);
                    }
                }
                // Acceptance is delivered before any projection work. The UI
                // consumes it once, then obtains a separately authorized root
                // lease and bounded field slices; projection failure never
                // changes this result or reissues this command.
                ProjectTaskEvent::Ui(UiTaskEvent::SessionReceipt {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
                .observed(trace, busy)
            },
            "正在接受 UI 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(outcome.status.clone());
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn save_ui_session_edits(&mut self, label: &str) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_document_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        key.asset,
                        label.clone(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::Ui(UiTaskEvent::SessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
            },
            "正在保存 UI 会话…".into(),
        )
    }
    fn ui_request_key(&self) -> Option<UiRequestKey> {
        Some(UiRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            asset: self.active_ui_asset()?,
            generation: self.ui_author.generation.load(Ordering::Acquire),
        })
    }
    pub(super) fn reset_ui_state(&mut self) {
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        self.ui_author = UiControllerState {
            generation: self.ui_author.generation.clone(),
            #[cfg(feature = "memory-authoring-test")]
            session_edits,
            ..Default::default()
        };
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn retire_session_ui_projection(&mut self) {
        self.invalidate_ui_snapshot();
        self.ui_author.snapshot = None;
        // pending/resource_pending/resource_receipt belong to original writes,
        // and their late definite outcomes must still be consumed normally.
    }
    pub(super) fn invalidate_ui_snapshot(&mut self) {
        self.clear_ui_snapshot_qualification();
        #[cfg(feature = "memory-authoring-test")]
        {
            self.ui_author.publication_read = None;
            self.ui_author.property_receipt = None;
            self.ui_author.root_lease = None;
            self.ui_author.accepted_projection = None;
        }
        self.ui_author.font_receipt = None;
        #[cfg(feature = "memory-authoring-test")]
        {
            self.ui_author.deferred_projection = None;
        }
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        self.ui_author.refresh_requested =
            self.active_ui_asset().is_some() && self.session.is_some();
        self.ui_author.error = self
            .ui_author
            .refresh_requested
            .then(|| "正在读取 UI…".into());
    }
    /// Device-independent view demand for the existing immutable UI reader.
    /// Reactivation never copies the Logic projection into an author document.
    pub(crate) fn set_ui_layout_projection_active(
        &mut self,
        active: bool,
    ) -> Option<ProjectControllerOutcome> {
        self.ui_author.layout_projection_active = active;
        if active && self.ui_author.layout_projection_deferred {
            self.ui_author.layout_projection_deferred = false;
            self.ui_author.refresh_requested = true;
            return self.start_ui_refresh();
        }
        None
    }

    pub fn ui_refresh(&mut self) -> ProjectControllerOutcome {
        self.invalidate_ui_snapshot();
        self.start_ui_refresh()
            .unwrap_or_else(|| outcome(self.ui_status()))
    }
    fn clear_ui_snapshot_qualification(&mut self) {
        if let Some(retained) = self.ui_author.snapshot_qualification.take()
            && self.ui_author.pending == Some(retained.key)
        {
            self.ui_author.pending = None;
        }
    }

    fn retire_ui_qualification_publication(
        &mut self,
        key: UiRequestKey,
        session: &ProjectSessionHandle,
        binding_generation: u64,
    ) {
        #[cfg(feature = "memory-authoring-test")]
        if self
            .ui_author
            .publication_read
            .as_ref()
            .is_some_and(|read| {
                read.key == key
                    && read.binding_generation == binding_generation
                    && ProjectSessionHandle::ptr_eq(&read.session, session)
            })
        {
            self.ui_author.publication_read = None;
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        let _ = (key, session, binding_generation);
    }

    fn fail_ui_snapshot_qualification(
        &mut self,
        key: UiRequestKey,
        session: &ProjectSessionHandle,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.retire_ui_qualification_publication(key, session, self.session_binding_generation);
        self.clear_ui_snapshot_qualification();
        self.ui_author.refresh_requested = false;
        self.ui_author.error = Some(error.to_string());
        scene_port_outcome(error)
    }

    fn defer_ui_snapshot_qualification(
        &mut self,
        key: UiRequestKey,
        session: ProjectSessionHandle,
        snapshot: Arc<UiAuthorSnapshot>,
        attempts: u8,
        error: Option<ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if attempts >= MAX_UI_SNAPSHOT_QUALIFICATION_ATTEMPTS {
            let error = error.expect("only an actual Busy probe consumes an attempt");
            return self.fail_ui_snapshot_qualification(key, &session, error);
        }
        self.ui_author.snapshot_qualification = Some(UiSnapshotQualification {
            key,
            snapshot,
            session,
            binding_generation: self.session_binding_generation,
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.ui_author.pending = Some(key);
        self.ui_author.refresh_requested = true;
        self.ui_author.error = Some("UI 快照等待原来源资格校验…".into());
        outcome("UI 快照等待原来源资格校验…")
    }

    fn poll_ui_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.ui_author.snapshot_qualification.as_ref()?;
        if self.ui_request_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the request flags owned by this exact old key. A
            // newer document generation may already own a different request.
            let owns_request = self.ui_author.pending == Some(retained.key)
                && self.ui_request_key() == Some(retained.key);
            let (key, session, binding_generation) = (
                retained.key,
                retained.session.clone(),
                retained.binding_generation,
            );
            self.retire_ui_qualification_publication(key, &session, binding_generation);
            self.clear_ui_snapshot_qualification();
            if owns_request {
                self.ui_author.refresh_requested = false;
                self.ui_author.error = Some("UI 快照来源已退休，请重新打开或刷新".into());
            }
            return Some(outcome("已忽略退役来源的 UI 资格校验候选"));
        }
        // Drain the actual original read/publication first. Waiting or rendering
        // frames never spends an attempt at a still-busy source qualification.
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < retained.due
        {
            return None;
        }
        let key = retained.key;
        let session = retained.session.clone();
        let snapshot = retained.snapshot.clone();
        Some(self.apply_ui_event(UiTaskEvent::Loaded {
            key,
            session,
            result: Ok(snapshot),
        }))
    }

    /// Exact outstanding read work, independent of whether an old UI view is
    /// still active. Accepted result delivery must finish its metadata phase;
    /// dirty/error state alone is never a scheduling signal.
    pub(super) fn ui_refresh_needed(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.receipt_delivery.is_some() || self.ui_author.accepted_projection.is_some()
        {
            return true;
        }
        self.ui_author.refresh_requested || self.ui_author.snapshot_qualification.is_some()
    }

    pub(super) fn start_ui_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(mut pending) = self.ui_author.receipt_delivery.take() {
            let same_session = self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session));
            if !same_session {
                return Some(outcome("UI 接受状态已保留，旧视图回执读取已退休"));
            }
            // A same-Session accepted command still owns project metadata when
            // its old view key retires. Finish the exact original result read;
            // SessionEdited records it before checking the old projection key.
            // Never apply that old view's delivery to the newly active view.
            if self.tasks.is_pending() || web_time::Instant::now() < pending.due {
                self.ui_author.receipt_delivery = Some(pending);
                return None;
            }
            match super::blueprint_author::read_accepted_result_page(
                pending.session.as_ref(),
                &pending.receipt,
                &mut pending.bytes,
                &mut pending.offset,
            ) {
                Ok(Some(result)) => {
                    return Some(self.apply_ui_event(UiTaskEvent::SessionEdited {
                        key: pending.key,
                        session: pending.session,
                        label: pending.label,
                        result: Ok(result),
                        delivery: None,
                    }));
                }
                Ok(None) => pending.retries = 0,
                Err(error)
                    if error.code() == ProjectSessionErrorCode::Busy && pending.retries < 3 =>
                {
                    pending.retries += 1;
                    pending.due = web_time::Instant::now()
                        + std::time::Duration::from_millis(25_u64 << pending.retries);
                }
                Err(error) => {
                    self.invalidate_ui_snapshot();
                    // Without the full Diff no cached author qualification can
                    // be advanced from its old cursor. Re-read wanted current
                    // sources through their existing gates, including a Scene
                    // opened after this UI command was already accepted.
                    self.retire_blueprint_projection();
                    self.invalidate_scene_snapshot_only();
                    return Some(outcome(format!(
                        "UI 已接受；完整回执不可读，视图将重新读取：{error}"
                    )));
                }
            }
            self.ui_author.receipt_delivery = Some(pending);
            return None;
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some((key, session, accepted)) = self.ui_author.accepted_projection.take() {
            if self.ui_request_key() == Some(key)
                && self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
            {
                match self.project_accepted_ui_fields(key, session.as_ref(), &accepted) {
                    Ok(true) => return Some(outcome("UI 已接受并更新")),
                    Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                        self.ui_author.accepted_projection = Some((key, session, accepted));
                        return None;
                    }
                    _ => {
                        self.ui_author.refresh_requested = true;
                        self.ui_author.error = Some("UI 已接受，回显等待重新读取".into());
                    }
                }
            }
        }
        if self.ui_author.snapshot_qualification.is_some() {
            return self.poll_ui_snapshot_qualification();
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return Some(scene_port_outcome(error));
        }
        if self.background_read_in_flight() {
            return None;
        }
        if !self.ui_author.refresh_requested || self.tasks.is_pending() {
            return None;
        }
        self.ui_author.refresh_requested = false;
        self.ui_author.layout_projection_deferred = false;
        let key = self.ui_request_key()?;
        let session = self.session.as_ref()?.clone();
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        let current = match session.current_explorer_snapshot() {
            Ok(s) => s,
            Err(e) => {
                self.ui_author.error = Some(e.to_string());
                return Some(scene_port_outcome(e));
            }
        };
        if current.project_id != key.project
            || !current.entries.iter().any(|e| {
                e.key == (ProjectEntryRef::Asset { id: key.asset })
                    && e.kind
                        == (ProjectEntryKind::Asset {
                            asset_kind: AssetKind::Custom("ui".into()),
                        })
            })
        {
            self.ui_author.snapshot = None;
            self.ui_author.asset = None;
            self.ui_author.selected = None;
            self.ui_author.error = Some("打开的 UI 资源已不存在".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 UI 资源已不存在",
            ));
        }
        self.ui_author.pending = Some(key);
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let read_context = OperationContext::default();
                    let revision = ProjectRevision::new(current.generation);
                    #[cfg(feature = "memory-authoring-test")]
                    let cursor = if session_edits {
                        Some(
                            crate::run_input::read_with_backoff(&read_context, || async {
                                session.edit_cursor()
                            })
                            .await?,
                        )
                    } else if session.document_session().is_some() {
                        session.author_cursor()?
                    } else {
                        None
                    };
                    #[cfg(feature = "memory-authoring-test")]
                    if session_edits && let Some(cursor) = cursor {
                        match crate::run_input::read_with_backoff(&read_context, || async {
                            session.session_author_image(
                                key.project,
                                key.asset,
                                revision,
                                cursor,
                                LayoutBudget::default().max_bytes as u64,
                            )
                        })
                        .await
                        {
                            Ok(image) => {
                                if image.project != key.project
                                    || image.asset != key.asset
                                    || image.published_revision != revision
                                    || image.cursor != cursor
                                {
                                    return Err(failure(
                                        ProjectSessionErrorCode::InvalidTarget,
                                        "UI 会话作者映像身份不一致",
                                    ));
                                }
                                return decode_ui_author_snapshot(
                                    key.project,
                                    key.asset,
                                    revision,
                                    image.document,
                                    Some(cursor),
                                );
                            }
                            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {}
                            Err(error) => return Err(error),
                        }
                    }
                    let request = ProjectAuthorDocumentRequest {
                        project: key.project,
                        asset: key.asset,
                        expected_project_revision: revision,
                        max_bytes: LayoutBudget::default().max_bytes as u64,
                    };
                    let author = crate::run_input::read_with_backoff(&read_context, || {
                        session.read_author_document(request.clone(), read_context.clone())
                    })
                    .await?;
                    if author.project != key.project
                        || author.asset != key.asset
                        || author.project_revision != revision
                    {
                        return Err(failure(
                            ProjectSessionErrorCode::InvalidTarget,
                            "UI 快照身份不一致",
                        ));
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(cursor) = cursor
                        && crate::run_input::read_with_backoff(&read_context, || async {
                            if session_edits {
                                session.edit_cursor().map(Some)
                            } else {
                                session.author_cursor()
                            }
                        })
                        .await?
                            != Some(cursor)
                    {
                        return Err(failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "UI 读取期间会话编辑序列已变化",
                        ));
                    }
                    decode_ui_author_snapshot(
                        key.project,
                        key.asset,
                        revision,
                        author.document,
                        #[cfg(feature = "memory-authoring-test")]
                        cursor,
                    )
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::Loaded {
                    key,
                    session,
                    result,
                })
            },
            "正在读取 UI…".into(),
        );
        if result.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(super) fn apply_ui_event(&mut self, event: UiTaskEvent) -> ProjectControllerOutcome {
        match event {
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionReceipt {
                key,
                session,
                label,
                result,
            } => {
                if result
                    .as_ref()
                    .is_ok_and(|receipt| receipt.project != key.project)
                    || session.manifest().project_id != key.project
                {
                    return outcome("UI 编辑结果的项目来源不一致，等待核对原请求");
                }
                match result {
                    Err(error) => self.apply_ui_event(UiTaskEvent::SessionEdited {
                        key,
                        session,
                        label,
                        result: Err(error),
                        delivery: None,
                    }),
                    Ok(receipt) => match receipt.into_inline_result() {
                        Ok(result) => self.apply_ui_event(UiTaskEvent::SessionEdited {
                            key,
                            session,
                            label,
                            result: Ok(result),
                            delivery: None,
                        }),
                        Err(receipt) => {
                            // The compact acceptance edge is complete even when
                            // its change set needs several bounded reads. Record
                            // recovery/history now; missing pages are never an
                            // empty authoritative Diff or a rejected command.
                            self.session_recovery.accepted_receipt(
                                key.project,
                                session.clone(),
                                &receipt,
                            );
                            let same_binding = self
                                .session
                                .as_ref()
                                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                            let current = self.ui_request_key() == Some(key) && same_binding;
                            if self.ui_author.pending == Some(key) {
                                self.ui_author.pending = None;
                            }
                            if same_binding {
                                self.model.can_undo = receipt.history.can_undo;
                                self.model.can_redo = receipt.history.can_redo;
                                if receipt.status
                                    == cell_project::ProjectSessionEditStatus::AcceptedInSession
                                    && receipt.from != receipt.to
                                    && let Some(item) = self
                                        .model
                                        .items
                                        .iter_mut()
                                        .find(|item| item.key == key.asset.to_string())
                                {
                                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                                }
                            }
                            if current {
                                self.ui_author.error = Some("UI 已接受，完整变更待读取".into());
                            }
                            self.ui_author.receipt_delivery = Some(UiPendingReceipt {
                                key,
                                session,
                                label,
                                receipt,
                                bytes: Vec::new(),
                                offset: 0,
                                due: web_time::Instant::now(),
                                retries: 0,
                            });
                            outcome("UI 已接受，完整变更待读取")
                        }
                    },
                }
            }
            UiTaskEvent::ResourceEdited {
                source,
                result,
                delivery,
                apply_started,
            } => self.apply_ui_resource_submit_result(*source, result, delivery, apply_started),
            UiTaskEvent::Loaded {
                key,
                session,
                result,
            } => {
                if !self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    return outcome("已忽略退役来源的 UI 读取回执");
                }
                // A same-source receipt still completes its own retired read.
                // It cannot install an old generation or clear another read key.
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                if self.ui_request_key() != Some(key) {
                    return outcome("已忽略退役来源的 UI 读取回执");
                }
                #[cfg(feature = "memory-authoring-test")]
                let publication = self
                    .ui_author
                    .publication_read
                    .as_ref()
                    .filter(|read| read.key == key)
                    .cloned();
                #[cfg(feature = "memory-authoring-test")]
                if publication.as_ref().is_some_and(|read| {
                    read.binding_generation != self.session_binding_generation
                        || !self.session.as_ref().is_some_and(|current| {
                            ProjectSessionHandle::ptr_eq(current, &read.session)
                        })
                }) {
                    self.ui_author.publication_read = None;
                    return outcome("原保存回显来源已退休");
                }
                match result {
                    Ok(s) => {
                        let previous_attempts = self
                            .ui_author
                            .snapshot_qualification
                            .as_ref()
                            .filter(|retained| {
                                retained.key == key
                                    && retained.binding_generation
                                        == self.session_binding_generation
                                    && ProjectSessionHandle::ptr_eq(&retained.session, &session)
                                    && Arc::ptr_eq(&retained.snapshot, &s)
                            })
                            .map_or(0, |retained| retained.attempts);
                        self.ui_author.refresh_requested = false;
                        if self.tasks.is_pending()
                            || self.background_read_in_flight()
                            || self.session_save_pending()
                        {
                            #[cfg(test)]
                            eprintln!(
                                "R6_UI_LOADED_QUALIFICATION stage=await_original_io attempts={previous_attempts} key={key:?}"
                            );
                            return self.defer_ui_snapshot_qualification(
                                key,
                                session,
                                s,
                                previous_attempts,
                                None,
                            );
                        }
                        let attempts = previous_attempts + 1;
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let snapshot_proof = snapshot_qualification_tests::at_proof(
                            snapshot_qualification_tests::ProofStage::Snapshot,
                            || session.current_explorer_snapshot(),
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let snapshot_proof = session.current_explorer_snapshot();
                        let current = match snapshot_proof {
                            Ok(v) => v,
                            Err(e) => {
                                #[cfg(test)]
                                eprintln!(
                                    "R6_UI_LOADED_QUALIFICATION stage=snapshot code={:?} key={key:?} binding={} pending={:?}",
                                    e.code(),
                                    self.session_binding_generation,
                                    self.ui_author.pending
                                );
                                if e.code() == ProjectSessionErrorCode::Busy {
                                    return self.defer_ui_snapshot_qualification(
                                        key,
                                        session,
                                        s,
                                        attempts,
                                        Some(e),
                                    );
                                }
                                return self.fail_ui_snapshot_qualification(key, &session, e);
                            }
                        };
                        if s.project != key.project
                            || s.asset != key.asset
                            || current.project_id != key.project
                            || current.generation != s.project_revision.value()
                        {
                            self.invalidate_ui_snapshot();
                            return outcome("UI 版本已变化，正在重新读取…");
                        }
                        // Recheck the actual asset permission on this exact original
                        // source/PR before closing its author cursor. A catalog or
                        // a previously decoded body is never a fresh view grant.
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let authorization = snapshot_qualification_tests::at_proof(
                            snapshot_qualification_tests::ProofStage::AssetView,
                            || {
                                session.authorize_asset_views(
                                    s.project,
                                    &[s.asset],
                                    s.project_revision,
                                )
                            },
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let authorization = session.authorize_asset_views(
                            s.project,
                            &[s.asset],
                            s.project_revision,
                        );
                        if let Err(error) = authorization {
                            #[cfg(test)]
                            eprintln!(
                                "R6_UI_LOADED_QUALIFICATION stage=asset_view code={:?} key={key:?}",
                                error.code()
                            );
                            if error.code() == ProjectSessionErrorCode::Busy {
                                return self.defer_ui_snapshot_qualification(
                                    key,
                                    session,
                                    s,
                                    attempts,
                                    Some(error),
                                );
                            }
                            return self.fail_ui_snapshot_qualification(key, &session, error);
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(cursor) = s.edit_cursor {
                            #[cfg(all(test, not(target_arch = "wasm32")))]
                            let cursor_proof = snapshot_qualification_tests::at_proof(
                                snapshot_qualification_tests::ProofStage::Cursor,
                                || session.author_cursor(),
                            );
                            #[cfg(not(all(test, not(target_arch = "wasm32"))))]
                            let cursor_proof = session.author_cursor();
                            match cursor_proof {
                                Ok(Some(current)) if current == cursor => {}
                                Ok(_) => {
                                    self.invalidate_ui_snapshot();
                                    return outcome("UI 作者游标已变化，正在重新读取…");
                                }
                                Err(error) => {
                                    #[cfg(test)]
                                    eprintln!(
                                        "R6_UI_LOADED_QUALIFICATION stage=cursor code={:?} key={key:?} binding={} pending={:?}",
                                        error.code(),
                                        self.session_binding_generation,
                                        self.ui_author.pending
                                    );
                                    if error.code() == ProjectSessionErrorCode::Busy {
                                        return self.defer_ui_snapshot_qualification(
                                            key,
                                            session,
                                            s,
                                            attempts,
                                            Some(error),
                                        );
                                    }
                                    return self
                                        .fail_ui_snapshot_qualification(key, &session, error);
                                }
                            }
                        }
                        self.clear_ui_snapshot_qualification();
                        self.ui_author.sync_layout_selection(&s);
                        self.ui_author.font_receipt = None;
                        self.ui_author.snapshot = Some(s);
                        self.ui_author.error = None;
                        #[cfg(feature = "memory-authoring-test")]
                        {
                            self.ui_author.deferred_projection = None;
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(read) = publication {
                            log::debug!(target:"cell_editor::ui_publication", "UI publication read completed: command={} saved_through={:?} key={:?}",read.command,read.saved_through,read.key);
                            self.ui_author.publication_read = None;
                        }
                        outcome(self.ui_status())
                    }
                    Err(e) => {
                        self.clear_ui_snapshot_qualification();
                        self.ui_author.refresh_requested = false;
                        #[cfg(feature = "memory-authoring-test")]
                        if publication.is_some() {
                            self.ui_author.publication_read = None;
                            self.ui_author.error =
                                Some(format!("保存已完成，UI 回显读取失败：{e}"));
                            return outcome(self.ui_status());
                        }
                        self.ui_author.error = Some(e.to_string());
                        scene_port_outcome(e)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionEdited {
                key,
                session,
                label,
                result,
                delivery,
            } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                let accepted = match result {
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(result) => {
                        if current {
                            self.ui_author.select_created = None;
                            self.ui_author.refresh_requested = true;
                        }
                        let mut outcome = scene_controller_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                        if current
                            && matches!(
                                result.status,
                                cell_project::ProjectSessionEditStatus::Rejected
                                    | cell_project::ProjectSessionEditStatus::Conflict
                                    | cell_project::ProjectSessionEditStatus::Unsupported
                            )
                        {
                            outcome.ui_projection_rejected = Some((key.project, key.asset));
                        }
                        return outcome;
                    }
                    Err(error) => {
                        if current {
                            self.ui_author.select_created = None;
                            self.ui_author.refresh_requested = true;
                        }
                        let rejected = current && definitive_ui_edit_rejection(error.code());
                        let mut outcome = scene_port_outcome(error);
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        return outcome;
                    }
                };
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.project, session.clone(), &accepted);
                if !same_binding || self.current_project_id() != Some(key.project) {
                    return outcome("原项目 UI 编辑已被会话接受");
                }
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(dirty) = accepted
                    .changes
                    .iter()
                    .rev()
                    .find_map(|change| match change {
                        cell_project::ProjectChange::WorkingCopyChanged { asset, dirty }
                            if *asset == key.asset =>
                        {
                            Some(*dirty)
                        }
                        _ => None,
                    })
                    && let Some(item) = self
                        .model
                        .items
                        .iter_mut()
                        .find(|item| item.key == key.asset.to_string())
                {
                    item.state = if dirty {
                        eui_components::ProjectExplorerItemState::Dirty
                    } else {
                        eui_components::ProjectExplorerItemState::Clean
                    };
                }
                if !current {
                    self.retire_session_blueprint_for_changes(&accepted.changes);
                    return outcome("UI 编辑已接受；切回时重新投影");
                }
                // Acceptance and history are already consumed above. A read
                // failure below leaves that accepted result intact.
                match self.project_accepted_ui_fields(key, session.as_ref(), &accepted) {
                    Ok(true) => {
                        return ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ui_projection_rejected: (accepted.from == accepted.to
                                && accepted.changes.is_empty())
                            .then_some((key.project, key.asset)),
                            ..Default::default()
                        };
                    }
                    Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                        self.ui_author.accepted_projection = Some((key, session, accepted));
                        self.ui_author.error = Some("UI 已接受，等待字段投影".into());
                        return outcome("UI 已接受，等待字段投影");
                    }
                    _ => self.retire_session_blueprint_for_changes(&accepted.changes),
                }
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = Some(UiCreatedSelection {
                        key,
                        applied: Some((
                            accepted.published_revision,
                            added_ui_nodes(&accepted.changes, key.asset),
                        )),
                    });
                }
                match delivery {
                    Some(Ok(mut snapshot)) if snapshot.edit_cursor == Some(accepted.to) => {
                        let revision = self.document_revision.unwrap_or(snapshot.project_revision);
                        if !self.publication_bridge(
                            snapshot.project_revision,
                            revision,
                            accepted.to.session,
                        ) {
                            self.invalidate_ui_snapshot();
                            return outcome("UI 已接受；发布基线变化，等待重新投影");
                        }
                        Arc::make_mut(&mut snapshot).project_revision = revision;
                        let font_receipt = self.session_ui_font_receipt(key, &accepted, &snapshot);
                        self.ui_author.error = None;
                        self.ui_author.refresh_requested = false;
                        self.apply_ui_event(UiTaskEvent::Loaded {
                            key,
                            session: session.clone(),
                            result: Ok(snapshot),
                        });
                        if self.ui_author.snapshot.as_ref().is_some_and(|installed| {
                            installed.edit_cursor == Some(accepted.to)
                                && font_receipt.as_ref().is_some_and(|receipt| {
                                    receipt.after_revision == installed.document_revision
                                        && receipt.project_revision == installed.project_revision
                                })
                        }) {
                            self.ui_author.font_receipt = font_receipt;
                        }
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        self.ui_author.error = Some("UI 已接受，回显等待重新读取".into());
                        self.ui_author.refresh_requested = true;
                        outcome("UI 已接受，回显等待重新读取")
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionSaved {
                key,
                session,
                label,
                result,
            } => self.apply_document_session_publication(key.project, session, label, result),
            UiTaskEvent::Edited { key, label, result } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = match result.as_ref() {
                        Ok(result)
                            if current
                                && matches!(
                                    result.status,
                                    cell_project::ProjectCommandStatus::Applied
                                        | cell_project::ProjectCommandStatus::AcceptedInSession
                                ) =>
                        {
                            let added = added_ui_nodes(&result.diff.changes, key.asset);
                            Some(UiCreatedSelection {
                                key,
                                applied: Some((result.revision, added)),
                            })
                        }
                        _ => None,
                    };
                }
                match result {
                    Ok(result)
                        if self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.manifest().project_id == key.project) =>
                    {
                        let rejected = current
                            && matches!(
                                result.status,
                                cell_project::ProjectCommandStatus::Validated
                                    | cell_project::ProjectCommandStatus::Rejected
                                    | cell_project::ProjectCommandStatus::Conflict
                                    | cell_project::ProjectCommandStatus::Unsupported
                            );
                        let mut outcome = if self.try_apply_ui_local_result(key, &result) {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::preserve_ui_snapshot(),
                            })
                        } else {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::default(),
                            })
                        };
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        outcome
                    }
                    Ok(_) => outcome("原项目 UI 操作已完成"),
                    Err(e) if current => {
                        self.ui_author.select_created = None;
                        self.invalidate_ui_snapshot();
                        self.ui_author.error = Some(e.to_string());
                        let rejected = definitive_ui_edit_rejection(e.code());
                        let mut outcome = scene_port_outcome(e);
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        outcome
                    }
                    Err(_) => outcome(self.ui_status()),
                }
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    fn session_ui_font_receipt(
        &self,
        key: UiRequestKey,
        accepted: &cell_project::ProjectSessionEditResult,
        delivery: &UiAuthorSnapshot,
    ) -> Option<UiFontReceipt> {
        let previous = self.ui_author.snapshot.as_ref()?;
        if previous.project != key.project
            || previous.asset != key.asset
            || delivery.project != key.project
            || delivery.asset != key.asset
            || previous.edit_cursor != Some(accepted.from)
            || delivery.edit_cursor != Some(accepted.to)
        {
            return None;
        }
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset, ..
            },
        ] = accepted.changes.as_slice()
        else {
            return None;
        };
        if *asset != key.asset
            || *dirty_asset != key.asset
            || *before != previous.document_revision
            || before.checked_add(1) != Some(*after)
            || *after != delivery.document_revision
        {
            return None;
        }
        let patch =
            ui_editor::LabelFontPatch::prepare(key.asset, previous.document.as_ref()?, diff)
                .ok()?;
        Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: delivery.project_revision,
            before_revision: *before,
            after_revision: *after,
            patch,
        })
    }

    fn try_apply_ui_local_result(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        self.ui_author.font_receipt = None;
        let document_accepted = result.status
            == cell_project::ProjectCommandStatus::AcceptedInSession
            && self
                .session
                .as_ref()
                .is_some_and(|source| source.document_session().is_some());
        if !(document_accepted || result.status == cell_project::ProjectCommandStatus::Applied)
            || self.ui_request_key() != Some(key)
        {
            return false;
        }
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || result.diff.from_revision != snapshot.project_revision
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let Some(document) = snapshot.document.as_ref() else {
            return false;
        };
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.asset
            || *dirty_asset != key.asset
            || *before != snapshot.document_revision
            || before.checked_add(1) != Some(*after)
        {
            return false;
        }
        let Ok(patch) = ui_editor::LabelFontPatch::prepare(key.asset, document, diff) else {
            return false;
        };
        let snapshot = Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"));
        patch
            .apply(snapshot.document.as_mut().expect("checked document"))
            .expect("validated patch");
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.dirty = *dirty;
        self.ui_author.font_receipt = Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: result.revision,
            before_revision: *before,
            after_revision: *after,
            patch,
        });
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        true
    }

    pub(super) fn try_apply_document_ui_result(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some(key) = self.ui_request_key() else {
            return false;
        };
        let Some(source) = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
        else {
            return false;
        };
        let Ok(author) = source.current_open_document(key.asset) else {
            return false;
        };
        if author.baseline.project_revision() != result.revision {
            return false;
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.try_project_document_property(key, result, author) {
            return true;
        }
        self.try_apply_ui_local_result(key, result)
    }

    #[cfg(feature = "memory-authoring-test")]
    fn try_project_document_property(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
        author: cell_project::ProjectDocumentSnapshot,
    ) -> bool {
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: changed,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.asset
            || *changed != key.asset
            || author.baseline.project() != key.project
            || author.baseline.asset() != key.asset
            || author.baseline.document_revision() != *after
            || author.dirty != *dirty
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let from = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.diff.from_revision.value(),
        };
        let to = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.revision.value(),
        };
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || snapshot.project_revision != result.diff.from_revision
            || snapshot.document_revision != *before
            || snapshot.edit_cursor != Some(from)
        {
            return false;
        }
        let Some(document) = snapshot.document.as_mut() else {
            return false;
        };
        let body = cell_project::ProjectDocumentBytes::from_working_state(author.working);
        let Some(layout) = ui_editor::owning_working::project_working_layout(&body) else {
            return false;
        };
        let Some(patch) = layout.layout_read_patch(document, diff) else {
            return false;
        };
        let Some(nodes) = patch.property_rows().and_then(|rows| {
            rows.map(|row| {
                Some(ui_editor_frontend::UiPropertyNodePatch {
                    before: document.nodes.get(&row.id)?.clone(),
                    after: row.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()
        }) else {
            return false;
        };
        patch.apply(document);
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.edit_cursor = Some(to);
        snapshot.dirty = *dirty;
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: result.revision,
            before_revision: *before,
            after_revision: *after,
            before_cursor: from,
            after_cursor: to,
            nodes,
        });
        self.ui_author.font_receipt = None;
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        true
    }

    pub(super) fn ui_task_failed(&mut self) {
        self.ui_author.select_created = None;
        if self.ui_author.pending.take().is_some() {
            self.invalidate_ui_snapshot();
        }
    }
}

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod deferred_delivery_tests {
    use super::*;
    use crate::project_controller::tests::{
        controller_fixture, create_asset_for_test, drain_scene_tasks, fixture_author_reads,
    };

    fn fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
        let (temporary, mut controller) = controller_fixture(name);
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let saved = controller.save_project();
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        (temporary, controller)
    }

    #[test]
    fn retired_session_loaded_cannot_clear_deferred_or_another_pending_owner_read() {
        let (_temporary, mut controller) = fixture("UiRetiredDelivery");
        let key = controller.ui_request_key().unwrap();
        let source = controller.session.as_ref().unwrap().clone();
        let snapshot = controller.ui_author.snapshot.as_ref().unwrap().clone();
        let before = source.history_state().unwrap();
        fixture_author_reads::install_observed(&mut controller);
        controller.ui_author.pending = Some(key);
        controller.ui_author.deferred_projection =
            Some(UiDeferredProjection::AwaitingActivation(key));
        controller.ui_author.error = Some("Deferred owner".into());
        let result = controller.apply_ui_event(UiTaskEvent::Loaded {
            key,
            session: source.clone(),
            result: Ok(snapshot.clone()),
        });
        assert!(result.error_code.is_none());
        assert_eq!(controller.ui_author.pending, Some(key));
        assert_eq!(
            controller.ui_author.deferred_projection,
            Some(UiDeferredProjection::AwaitingActivation(key))
        );
        assert_eq!(controller.ui_error(), Some("Deferred owner"));
        assert!(Arc::ptr_eq(
            controller.ui_author.snapshot.as_ref().unwrap(),
            &snapshot
        ));
        assert_eq!(source.history_state().unwrap(), before);
    }

    #[test]
    fn same_session_retired_generation_completes_its_read_and_resumes_new_deferred_owner() {
        let (_temporary, mut controller) = fixture("UiRetiredGenerationDelivery");
        let old_key = controller.ui_request_key().unwrap();
        let source = controller.session.as_ref().unwrap().clone();
        let old = controller.ui_author.snapshot.as_ref().unwrap().clone();
        let history = source.history_state().unwrap();
        let cursor = source.author_cursor().unwrap();
        // This real complete image was acquired before the scalar-deferral
        // generation retired its reader; retain the original pending key.
        controller.ui_author.pending = Some(old_key);
        controller.defer_session_ui_projection(old.asset);
        let current_key = controller.ui_request_key().unwrap();
        assert_ne!(old_key, current_key);
        let result = controller.apply_ui_event(UiTaskEvent::Loaded {
            key: old_key,
            session: source.clone(),
            result: Ok(old.clone()),
        });
        assert!(result.error_code.is_none());
        assert!(controller.ui_author.pending.is_none());
        assert_eq!(
            controller.ui_author.deferred_projection,
            Some(UiDeferredProjection::AwaitingActivation(current_key))
        );
        assert!(Arc::ptr_eq(
            controller.ui_author.snapshot.as_ref().unwrap(),
            &old
        ));
        let resumed = controller
            .resume_deferred_ui_projection()
            .expect("retired same-source read must unblock current activation");
        assert!(
            controller.resume_deferred_ui_projection().is_none(),
            "resumption is scheduled once"
        );
        assert!(
            drain_scene_tasks(&mut controller, resumed)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        assert!(controller.ui_author.deferred_projection.is_none());
        assert!(controller.ui_error().is_none());
        assert_eq!(controller.ui_snapshot().unwrap().document, old.document);
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(source.author_cursor().unwrap(), cursor);
    }

    #[test]
    fn old_cursor_loaded_cannot_replace_a_newer_accepted_ui_projection() {
        let (_temporary, mut controller) = fixture("UiOldCursorDelivery");
        let key = controller.ui_request_key().unwrap();
        let source = controller.session.as_ref().unwrap().clone();
        let old = controller.ui_author.snapshot.as_ref().unwrap().clone();
        let edited = controller.ui_create_widget("Label", None);
        assert!(
            drain_scene_tasks(&mut controller, edited)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let current = controller.ui_author.snapshot.as_ref().unwrap().clone();
        assert_ne!(old.edit_cursor, current.edit_cursor);
        assert!(current.document_revision > old.document_revision);
        let history = source.history_state().unwrap();
        let cursor = source.author_cursor().unwrap();
        let result = controller.apply_ui_event(UiTaskEvent::Loaded {
            key,
            session: source.clone(),
            result: Ok(old),
        });
        assert!(result.error_code.is_none());
        assert!(Arc::ptr_eq(
            controller.ui_author.snapshot.as_ref().unwrap(),
            &current
        ));
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(source.author_cursor().unwrap(), cursor);
        assert!(
            drain_scene_tasks(&mut controller, result)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let installed = controller.ui_snapshot().unwrap();
        assert_eq!(installed.document_revision, current.document_revision);
        assert_eq!(installed.edit_cursor, current.edit_cursor);
        assert_eq!(installed.document, current.document);
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(source.author_cursor().unwrap(), cursor);
    }

    #[test]
    fn enabled_ui_consumer_checks_full_ref_old_value_current_lease_and_duplicates() {
        use cell_semantics::SemanticChange;
        fn enabled_change(
            result: &mut cell_project::ProjectSessionEditResult,
        ) -> &mut SemanticChange {
            result
                .changes
                .iter_mut()
                .find_map(|change| match change {
                    cell_project::ProjectChange::Semantic { diff, .. } => diff
                        .changes
                        .iter_mut()
                        .find(|change| matches!(change, SemanticChange::NodeEnabledChanged { .. })),
                    _ => None,
                })
                .expect("真实 UI visible 命令必须携带 enabled 状态差量")
        }
        let (_temporary, mut controller) = fixture("UiEnabledConsumer");
        let key = controller.ui_request_key().unwrap();
        let source = controller.session.as_ref().unwrap().clone();
        // 保留旧的可丢弃投影，但不额外保留其 Arc；成功消费需要唯一可变缓存。
        let baseline = controller
            .ui_author
            .snapshot
            .as_ref()
            .unwrap()
            .as_ref()
            .clone();
        let root = baseline.document.as_ref().unwrap().root;
        assert!(baseline.document.as_ref().unwrap().nodes[&root].visible);
        let command = ProjectCommand::ApplySemanticAction {
            asset: key.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: ui_editor::widget_ref(key.asset, root),
                operation: name("ui.property_set"),
                arguments: BTreeMap::from([
                    (
                        name("ui.property_name"),
                        SemanticValue::Text("visible".into()),
                    ),
                    (name("ui.property_value"), SemanticValue::Bool(false)),
                ]),
                expected_revision: Some(baseline.document_revision),
                dry_run: false,
            },
        };
        let accepted = pollster::block_on(source.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "UI enabled consumer".into(),
            baseline.project_revision,
            baseline.edit_cursor.unwrap(),
        ))
        .unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert!(accepted.changes.iter().any(|change| matches!(change,
            cell_project::ProjectChange::Semantic { diff, .. }
                if matches!(diff.changes.as_slice(), [SemanticChange::NodeEnabledChanged { before: true, after: false, .. }, SemanticChange::PropertyChanged { property, .. }] if property.as_str() == "ui.visible")
        )));
        let history = source.history_state().unwrap();
        // 每个负例仍对照同一份真正已接受的 current root，不能用伪造作者状态兜底。
        for case in [
            "duplicate",
            "wrong_kind",
            "foreign_owner",
            "unknown_widget",
            "wrong_before",
            "same_value",
            "current_lease",
        ] {
            controller.ui_author.snapshot = Some(Arc::new(baseline.clone()));
            controller.ui_author.property_receipt = None;
            let mut forged = accepted.clone();
            if case == "duplicate" {
                let duplicate = enabled_change(&mut forged).clone();
                let cell_project::ProjectChange::Semantic { diff, .. } = forged
                    .changes
                    .iter_mut()
                    .find(|change| matches!(change, cell_project::ProjectChange::Semantic { .. }))
                    .unwrap()
                else {
                    unreachable!()
                };
                diff.changes.push(duplicate);
            } else {
                let SemanticChange::NodeEnabledChanged {
                    target,
                    before,
                    after,
                } = enabled_change(&mut forged)
                else {
                    unreachable!()
                };
                match case {
                    "wrong_kind" => target.kind = name("ui.wrong_kind"),
                    "foreign_owner" => {
                        let cell_semantics::SemanticIdentity::DocumentPath { document, .. } =
                            &mut target.identity
                        else {
                            unreachable!()
                        };
                        *document = cell_id::SystemIdGenerator.generate::<AssetId>().into_raw();
                    }
                    "unknown_widget" => {
                        *target =
                            ui_editor::widget_ref(key.asset, cell_id::SystemIdGenerator.generate())
                    }
                    "wrong_before" => {
                        *before = false;
                        *after = true;
                    }
                    "same_value" => *after = *before,
                    "current_lease" => {
                        // 让旧缓存恰好匹配伪造 before，必须再由 current lease 拒绝错误 after。
                        *before = false;
                        *after = true;
                        Arc::get_mut(controller.ui_author.snapshot.as_mut().unwrap())
                            .unwrap()
                            .document
                            .as_mut()
                            .unwrap()
                            .nodes
                            .get_mut(&root)
                            .unwrap()
                            .visible = false;
                    }
                    _ => unreachable!(),
                }
            }
            let old_document = controller
                .ui_author
                .snapshot
                .as_ref()
                .unwrap()
                .document
                .clone();
            assert!(
                !controller
                    .project_accepted_ui_fields(key, source.as_ref(), &forged)
                    .unwrap(),
                "accepted {case}"
            );
            assert_eq!(
                controller.ui_author.snapshot.as_ref().unwrap().document,
                old_document,
                "partial cache mutation: {case}"
            );
            assert!(controller.ui_author.property_receipt.is_none());
            assert_eq!(source.author_cursor().unwrap(), Some(accepted.to));
            assert_eq!(source.history_state().unwrap(), history);
        }
        controller.ui_author.snapshot = Some(Arc::new(baseline.clone()));
        assert!(
            controller
                .project_accepted_ui_fields(key, source.as_ref(), &accepted)
                .unwrap()
        );
        let projected = controller.ui_author.snapshot.as_ref().unwrap();
        assert!(!projected.document.as_ref().unwrap().nodes[&root].visible);
        assert_eq!(projected.edit_cursor, Some(accepted.to));
        let receipt = controller.ui_author.property_receipt.as_ref().unwrap();
        assert_eq!(receipt.before_cursor, accepted.from);
        assert_eq!(receipt.after_cursor, accepted.to);
        assert_eq!(receipt.nodes.len(), 1);
        assert_eq!(receipt.nodes[0].before.id, root);
        assert!(receipt.nodes[0].before.visible);
        assert!(!receipt.nodes[0].after.visible);
        let lease = controller.ui_author.root_lease.as_ref().unwrap();
        assert_eq!(lease.cursor(), accepted.to);
        assert_eq!(lease.author_revision(), projected.document_revision);
        assert_eq!(source.history_state().unwrap(), history);
    }
}
