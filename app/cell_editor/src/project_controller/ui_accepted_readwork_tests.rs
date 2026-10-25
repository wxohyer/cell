//! Accepted-delivery lifecycle only. These are immutable, digest-bound result
//! bytes and real receipt/page DTOs; no fake pending flag or author writer.
//! Core authoring remains covered by the unchanged full scoped-save cases.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn unavailable<T>() -> Result<T, ProjectSessionPortError> {
    Err(ProjectSessionPortError::new(
        ProjectSessionErrorCode::Unsupported,
        "readwork test",
        "unused port",
    ))
}
struct ResultPages {
    manifest: db::ProjectManifest,
    result: ProjectSessionEditResult,
    reference: ProjectChangeSetRef,
    bytes: Vec<u8>,
    busy_once: AtomicBool,
    page_reads: AtomicUsize,
    image_reads: AtomicUsize,
    writes: AtomicUsize,
}
impl ProjectSessionQueryPort for ResultPages {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        unavailable()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.result.history)
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        unavailable()
    }
    fn session_author_image(
        &self,
        _: ProjectId,
        _: AssetId,
        _: ProjectRevision,
        _: ProjectEditCursor,
        _: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.image_reads.fetch_add(1, Ordering::SeqCst);
        unavailable()
    }
    fn session_edit_result_byte_page(
        &self,
        reference: &ProjectChangeSetRef,
        offset: usize,
        max_bytes: usize,
        _: usize,
    ) -> Result<ProjectSessionResultBytePage, ProjectSessionPortError> {
        self.page_reads.fetch_add(1, Ordering::SeqCst);
        if self.busy_once.swap(false, Ordering::SeqCst) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "result page",
                "one original read contention",
            ));
        }
        if reference != &self.reference || offset >= self.bytes.len() {
            return unavailable();
        }
        let chunk = self.bytes.len().div_ceil(2).min(max_bytes);
        let next = offset.saturating_add(chunk).min(self.bytes.len());
        Ok(ProjectSessionResultBytePage {
            reference: reference.clone(),
            offset,
            next_offset: next,
            complete: next == self.bytes.len(),
            bytes: self.bytes[offset..next].to_vec(),
        })
    }
}
impl ProjectSessionAdapterPort for ResultPages {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        unavailable()
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        unavailable()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        unavailable()
    }
}
impl ProjectSessionCommandPort for ResultPages {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        panic!("accepted result delivery must not execute another author command")
    }
    fn accept_session_edit_receipt(
        &self,
        _: ProjectCommandId,
        _: ProjectCommand,
        _: String,
        _: ProjectRevision,
        _: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditReceipt> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        panic!("accepted result delivery must not reaccept an original command")
    }
    fn accept_session_edit(
        &self,
        _: ProjectCommandId,
        _: ProjectCommand,
        _: String,
        _: ProjectRevision,
        _: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        panic!("accepted result delivery must not reaccept an original command")
    }
}
impl ProjectSessionExternalPort for ResultPages {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { unavailable() })
    }
}
fn fixture(
    busy: bool,
) -> (
    ProjectController,
    Arc<ResultPages>,
    UiRequestKey,
    ProjectSessionEditReceipt,
    AssetId,
) {
    let mut ids = SequenceIdGenerator::new(9_841_000);
    let project = ids.generate();
    let asset = ids.generate();
    let next_asset = ids.generate();
    let from = ProjectEditCursor {
        session: ids.generate(),
        seq: 10,
    };
    let to = ProjectEditCursor { seq: 11, ..from };
    let result = ProjectSessionEditResult {
        command_id: ids.generate(),
        status: ProjectSessionEditStatus::AcceptedInSession,
        published_revision: ProjectRevision::INITIAL,
        from,
        to,
        changes: vec![ProjectChange::WorkingCopyChanged { asset, dirty: true }],
        history: ProjectHistoryState {
            can_undo: true,
            can_redo: false,
            undo_len: 1,
            redo_len: 0,
        },
        diagnostics: vec![],
    };
    let bytes = serde_json::to_vec(&result).unwrap();
    let reference = ProjectChangeSetRef {
        project,
        command_id: result.command_id,
        from,
        to,
        published_revision: result.published_revision,
        digest: db::BlobId::for_bytes(&serde_json::to_vec(&result.changes).unwrap()),
        total_changes: result.changes.len(),
        root_digest: db::BlobId::for_bytes(b"[]"),
        total_roots: 0,
        result_digest: db::BlobId::for_bytes(&bytes),
        result_bytes: bytes.len(),
        diagnostic_count: 0,
    };
    let receipt = ProjectSessionEditReceipt {
        project,
        command_id: result.command_id,
        status: result.status,
        published_revision: result.published_revision,
        from,
        to,
        roots: vec![],
        changes: ProjectSessionChangeDelivery::Reference {
            reference: reference.clone(),
        },
        history: result.history,
        diagnostics: vec![],
    };
    let port = Arc::new(ResultPages {
        manifest: db::ProjectManifest::new(project, "accepted readwork fixture"),
        result,
        reference,
        bytes,
        busy_once: AtomicBool::new(busy),
        page_reads: AtomicUsize::new(0),
        image_reads: AtomicUsize::new(0),
        writes: AtomicUsize::new(0),
    });
    let mut controller = ProjectController::new();
    controller.session = Some(port.clone());
    controller.document_revision = Some(ProjectRevision::INITIAL);
    controller.active_editor = EditorKind::Ui;
    controller.active_document = Some((asset, EditorKind::Ui));
    controller.ui_author.asset = Some(asset);
    controller.ui_author.session_edits = true;
    controller.scene.session_cursor = Some(from);
    controller
        .scene
        .session_author_cursors
        .insert(next_asset, from);
    let key = controller.ui_request_key().unwrap();
    (controller, port, key, receipt, next_asset)
}
fn install_reference(
    controller: &mut ProjectController,
    port: &Arc<ResultPages>,
    key: UiRequestKey,
    receipt: ProjectSessionEditReceipt,
) {
    let session: ProjectSessionHandle = port.clone();
    let outcome = controller.apply_ui_event(UiTaskEvent::SessionReceipt {
        key,
        session,
        label: "one accepted result".into(),
        result: Ok(receipt),
    });
    assert!(outcome.error_code.is_none());
    assert!(
        controller.ui_author.receipt_delivery.is_some(),
        "real Reference event must own the delivery slot"
    );
    assert!(controller.ui_refresh_needed());
    assert!(controller.author_read_requested());
}
fn switch_view(
    controller: &mut ProjectController,
    project: ProjectId,
    asset: AssetId,
    cursor: ProjectEditCursor,
) {
    controller.active_document = Some((asset, EditorKind::Ui));
    controller.ui_author.asset = Some(asset);
    controller
        .ui_author
        .generation
        .fetch_add(1, Ordering::AcqRel);
    controller.ui_author.snapshot = Some(Arc::new(UiAuthorSnapshot {
        project,
        asset,
        project_revision: ProjectRevision::INITIAL,
        document_revision: 77,
        document: None,
        dirty: false,
        edit_cursor: Some(cursor),
    }));
    controller.ui_author.error = None;
    controller.ui_author.refresh_requested = false;
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn same_session_retired_ui_view_keeps_partial_busy_delivery_until_metadata_is_consumed() {
    let (mut controller, port, key, receipt, next_asset) = fixture(true);
    let original = receipt.clone();
    let from = receipt.from;
    let to = receipt.to;
    install_reference(&mut controller, &port, key, receipt);
    switch_view(&mut controller, key.project, next_asset, from);
    assert!(controller.start_ui_refresh().is_none()); // actual page returns Busy
    assert_eq!(port.page_reads.load(Ordering::SeqCst), 1);
    assert!(controller.ui_refresh_needed());
    assert!(controller.author_read_requested());
    assert!(controller.start_ui_refresh().is_none()); // existing due gate, no retry yet
    assert_eq!(port.page_reads.load(Ordering::SeqCst), 1);
    controller.ui_author.receipt_delivery.as_mut().unwrap().due = web_time::Instant::now();
    assert!(controller.start_ui_refresh().is_none()); // first exact partial page
    assert_eq!(port.page_reads.load(Ordering::SeqCst), 2);
    let pending = controller.ui_author.receipt_delivery.as_ref().unwrap();
    assert!(pending.offset > 0 && pending.offset < port.bytes.len());
    assert_eq!(pending.receipt, original);
    assert_eq!(controller.scene.session_cursor, Some(from));
    assert!(controller.ui_refresh_needed());
    let completed = controller
        .start_ui_refresh()
        .expect("second page completes the original result");
    assert!(completed.error_code.is_none());
    assert_eq!(port.page_reads.load(Ordering::SeqCst), 3);
    assert!(controller.ui_author.receipt_delivery.is_none());
    assert!(!controller.ui_refresh_needed());
    assert!(!controller.author_read_requested());
    assert_eq!(controller.scene.session_cursor, Some(to));
    assert_eq!(controller.scene.session_author_cursors[&next_asset], to);
    assert!(controller.model.can_undo);
    let view = controller.ui_snapshot().unwrap();
    assert_eq!(view.asset, next_asset);
    assert_eq!(view.document_revision, 77);
    assert!(!view.dirty);
    assert!(view.document.is_none());
    assert_eq!(view.edit_cursor, Some(to));
    assert_eq!(
        port.image_reads.load(Ordering::SeqCst),
        0,
        "no retired view payload is projected"
    );
    assert_eq!(
        port.writes.load(Ordering::SeqCst),
        0,
        "paging never reissues the one supplied accepted result"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn different_session_retires_original_ui_reference_without_reads_or_new_view_changes() {
    let (mut controller, original, key, receipt, next_asset) = fixture(false);
    install_reference(&mut controller, &original, key, receipt);
    let (_, replacement, _, _, _) = fixture(false); // deliberately same ProjectId, distinct Session pointer
    controller.session = Some(replacement.clone());
    let mut ids = SequenceIdGenerator::new(9_842_000);
    let newer = ProjectEditCursor {
        session: ids.generate(),
        seq: 99,
    };
    controller.scene.session_cursor = Some(newer);
    controller
        .scene
        .session_author_cursors
        .insert(next_asset, newer);
    switch_view(&mut controller, key.project, next_asset, newer);
    let view = controller.ui_author.snapshot.as_ref().unwrap().clone();
    let outcome = controller
        .start_ui_refresh()
        .expect("old source retires once");
    assert!(outcome.error_code.is_none());
    assert!(controller.ui_author.receipt_delivery.is_none());
    assert!(!controller.ui_refresh_needed());
    assert_eq!(controller.scene.session_cursor, Some(newer));
    assert_eq!(controller.scene.session_author_cursors[&next_asset], newer);
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &view
    ));
    assert_eq!(controller.ui_snapshot().unwrap().edit_cursor, Some(newer));
    assert_eq!(original.page_reads.load(Ordering::SeqCst), 0);
    assert_eq!(replacement.page_reads.load(Ordering::SeqCst), 0);
    assert_eq!(original.writes.load(Ordering::SeqCst), 0);
    assert_eq!(replacement.writes.load(Ordering::SeqCst), 0);
}
