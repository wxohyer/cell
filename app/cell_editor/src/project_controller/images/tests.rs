use super::super::tests::{controller_fixture, create_asset_for_test, drain_scene_tasks};
use super::*;
use asset_preview::image_request::CACHE_BYTES;
use cell_project::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionQueryPort,
};
use std::sync::atomic::{AtomicBool, AtomicUsize};

#[test]
fn hdr_texture_display_peak_is_admitted_before_pixel_io_and_limits_are_not_raised() {
    use cell_3d::asset::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(170083);
    let resource = ImageResource {
        asset: ids.generate(),
        revision: ids.generate(),
        name: "Huge.celltexture".into(),
        cell_texture: true,
        blobs: Vec::new(),
    };
    let bytes = 8192_u64 * 4096 * 8;
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels/0".into(),
            blob: db::BlobId::for_bytes(b"metadata only"),
            len: bytes,
        }],
        mips: vec![TextureMip {
            width: 8192,
            height: 4096,
            chunks: vec![BlobSpan {
                role: "pixels/0".into(),
                offset: 0,
                len: bytes,
            }],
        }],
    };
    assert!(admit_hdr_texture_display(&texture, &resource, 1024).is_err());
    assert_eq!(MAX_DECODED_BYTES, 256 * 1024 * 1024);
}

fn import(controller: &mut ProjectController, names: &[&str]) -> Vec<AssetId> {
    let project = controller.current_project_id().unwrap();
    let result = controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: names
                .iter()
                .map(|name| eui_components::ProjectExplorerImportFile {
                    name: (*name).into(),
                    bytes: include_bytes!("../../../fixtures/import-checker.png").to_vec(),
                })
                .collect(),
        },
    );
    assert!(
        drain_scene_tasks(controller, result)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let catalog = controller.current_catalog().unwrap();
    names
        .iter()
        .map(|name| {
            catalog
                .assets
                .values()
                .find(|record| record.path.as_str().ends_with(name))
                .unwrap()
                .id
        })
        .collect()
}

fn wait_image(controller: &mut ProjectController, asset: AssetId) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.image_preview(asset).is_none() {
        controller.poll_async();
        assert!(
            controller.image_preview_error(asset).is_none(),
            "{:?}",
            controller.image_preview_error(asset)
        );
        assert!(std::time::Instant::now() < deadline, "image queue stalled");
        std::thread::yield_now();
    }
}

#[test]
fn only_visible_or_active_images_are_read_and_navigation_does_not_change_authority() {
    let (_dir, mut controller) = controller_fixture("VisibleImages");
    let assets = import(&mut controller, &["a.png", "b.png", "c.png"]);
    assert!(
        controller.image_previews().is_empty(),
        "importing a catalog must not eagerly decode it"
    );
    let before = controller.image_authority_for_test();
    controller.set_visible_images(&assets[..1]);
    wait_image(&mut controller, assets[0]);
    assert!(controller.image_preview(assets[1]).is_none());
    assert!(controller.image_preview(assets[2]).is_none());
    controller.set_visible_images(&assets[1..2]);
    wait_image(&mut controller, assets[1]);
    assert!(controller.image_preview(assets[2]).is_none());
    let opened = controller.handle(
        "project",
        ProjectExplorerAction::OpenPreview {
            key: assets[2].to_string(),
        },
    );
    assert!(opened.error_code.is_none());
    wait_image(&mut controller, assets[2]);
    assert_eq!(controller.image_authority_for_test(), before);
    assert!(controller.images.view.cache_bytes() <= CACHE_BYTES);
}

#[test]
fn unrelated_verified_blueprint_edit_preserves_image_pixels() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let (_dir, mut controller) = controller_fixture("ImageAuthorBridge");
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, blueprint);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: math::Vec2::new(30., 40.),
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == blueprint_editor::NodeTemplate::Float)
        .unwrap()
        .id;
    let image = import(&mut controller, &["Unchanged.png"])[0];
    controller.set_visible_images(&[image]);
    wait_image(&mut controller, image);
    let pixels = controller
        .image_preview(image)
        .unwrap()
        .thumbnail
        .pixels
        .clone();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, blueprint);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: cell_semantics::SemanticValue::Number(42.),
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    controller.refresh_image_cache();
    let after = controller
        .image_preview(image)
        .expect("verified unrelated edit retains the image");
    assert!(Arc::ptr_eq(&pixels, &after.thumbnail.pixels));
    assert!(!controller.images.read_in_flight());
}

#[test]
fn over_budget_image_has_a_failure_state_and_does_not_starve_the_next_visible_image() {
    let (_dir, mut controller) = controller_fixture("RejectedImageQueue");
    let assets = import(&mut controller, &["too-large.png", "valid.png"]);
    // Fault injection in disposable query metadata, without allocating or publishing a giant file.
    controller
        .images
        .resources
        .get_mut(&assets[0])
        .unwrap()
        .blobs[0]
        .len = MAX_SOURCE_BYTES + 1;
    let before = controller.image_authority_for_test();
    controller.set_visible_images(&assets);
    wait_image(&mut controller, assets[1]);
    assert!(controller.image_preview(assets[0]).is_none());
    assert!(
        controller
            .image_preview_error(assets[0])
            .unwrap()
            .contains("上限")
    );
    assert_eq!(controller.image_authority_for_test(), before);
}

#[derive(Default)]
struct ReadGate {
    entered: AtomicBool,
    release: AtomicBool,
    reads: AtomicUsize,
    metadata_reads: AtomicUsize,
    authorizations: AtomicUsize,
    revoke: AtomicBool,
}

struct GatedReadPort {
    inner: ProjectSessionHandle,
    gate: Arc<ReadGate>,
}
impl ProjectSessionQueryPort for GatedReadPort {
    fn document_session(&self) -> Option<&dyn cell_project::ProjectDocumentSessionPort> {
        self.inner.document_session()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.gate.authorizations.fetch_add(1, Ordering::AcqRel);
        if self.gate.revoke.load(Ordering::Acquire) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "authorize asset views",
                "test grant revoked",
            ));
        }
        self.inner.authorize_asset_views(project, assets, revision)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.inner
            .session_author_image(project, asset, revision, cursor, max_bytes)
    }
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.gate.metadata_reads.fetch_add(1, Ordering::AcqRel);
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.gate.metadata_reads.fetch_add(1, Ordering::AcqRel);
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn read_author_document(
        &self,
        request: cell_project::ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.inner.read_author_document(request, context)
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        Box::pin(async move {
            if self.gate.revoke.load(Ordering::Acquire) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "read resource blob",
                    "test grant revoked",
                ));
            }
            let result = self.inner.read_resource_blob(request, context).await;
            if self.gate.reads.fetch_add(1, Ordering::AcqRel) == 0 {
                self.gate.entered.store(true, Ordering::Release);
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                while !self.gate.release.load(Ordering::Acquire) {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "test did not release its read gate"
                    );
                    std::thread::yield_now();
                }
            }
            result
        })
    }
}
impl ProjectSessionAdapterPort for GatedReadPort {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for GatedReadPort {
    #[cfg(feature = "memory-authoring-test")]
    fn accept_session_edit(
        &self,
        id: cell_project::ProjectCommandId,
        command: ProjectCommand,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.inner
            .accept_session_edit(id, command, label, revision, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn save_all_session_edits(
        &self,
        id: cell_project::ProjectCommandId,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner
            .save_all_session_edits(id, label, revision, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for GatedReadPort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

fn block_first_read(
    controller: &mut ProjectController,
    asset: AssetId,
) -> (ProjectSessionHandle, Arc<ReadGate>) {
    let inner = controller.session.clone().unwrap();
    let gate = Arc::new(ReadGate::default());
    controller.session = Some(Arc::new(GatedReadPort {
        inner: inner.clone(),
        gate: gate.clone(),
    }));
    controller.set_visible_images(&[asset]);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    (inner, gate)
}

#[test]
fn author_views_preempt_background_images_and_drain_cancelled_receipts() {
    for (template, kind) in [
        (ProjectAssetTemplate::Scene, EditorKind::Scene),
        (ProjectAssetTemplate::Ui, EditorKind::Ui),
        (ProjectAssetTemplate::Blueprint, EditorKind::Blueprint),
    ] {
        let (_dir, mut controller) = controller_fixture("AuthorReadPriority");
        let asset: AssetId = create_asset_for_test(&mut controller, None, template)
            .parse()
            .unwrap();
        controller.close_document(asset);
        let image = import(&mut controller, &["background.png"])[0];
        // Keep the document resident but its author view closed. A cold
        // document open has its own task, independent of the author read.
        let documents = controller
            .session
            .as_ref()
            .unwrap()
            .document_session()
            .unwrap();
        pollster::block_on(documents.open_document(asset)).unwrap();
        assert_ne!(controller.active_document(), Some((asset, kind)));
        let before = controller.image_authority_for_test();
        let (_inner, gate) = block_first_read(&mut controller, image);
        let token = controller.images.read.token().unwrap();
        let opened = controller.handle(
            "project",
            ProjectExplorerAction::OpenPreview {
                key: asset.to_string(),
            },
        );
        controller.poll_async();
        assert!(token.is_cancelled(), "{kind:?}");
        assert!(controller.background_read_in_flight());
        assert!(
            !controller.tasks.is_pending(),
            "author must wait for the cancelled receipt"
        );
        assert!(controller.needs_background_poll());
        gate.release.store(true, Ordering::Release);
        let results = drain_scene_tasks(&mut controller, opened);
        assert!(
            results.iter().all(|r| r.error_code.is_none()),
            "{results:?}"
        );
        assert_eq!(controller.active_document(), Some((asset, kind)));
        match kind {
            EditorKind::Scene => assert!(controller.scene_snapshot().is_some()),
            EditorKind::Ui => assert!(controller.ui_snapshot().is_some()),
            EditorKind::Blueprint => assert!(controller.blueprint_snapshot().is_some()),
            _ => unreachable!(),
        }
        assert_eq!(controller.image_authority_for_test(), before);
        wait_image(&mut controller, image);
    }
}

#[test]
fn queued_material_obtains_its_key_after_cancelling_a_lower_read() {
    let (_dir, mut controller) = controller_fixture("DeferredMaterialKey");
    let initial = controller.scene_import_glb(
        include_bytes!("../../../fixtures/two-material-cube.glb").to_vec(),
        "Mesh.glb".into(),
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let material = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Material)
        .unwrap()
        .id;
    let image = import(&mut controller, &["background.png"])[0];
    let before = controller.image_authority_for_test();
    let (_inner, gate) = block_first_read(&mut controller, image);
    let token = controller.images.read.token().unwrap();
    controller.request_material_preview(material, None);
    assert!(controller.material_previews.is_pending());
    let queries = gate.metadata_reads.load(Ordering::Acquire);
    controller.refresh_asset_thumbnails();
    assert_eq!(gate.metadata_reads.load(Ordering::Acquire), queries);
    controller.poll_async();
    assert!(token.is_cancelled());
    gate.release.store(true, Ordering::Release);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.material_preview_data(material).is_none() {
        controller.poll_async();
        assert!(controller.material_preview_error(material).is_none());
        assert!(
            std::time::Instant::now() < deadline,
            "keyless material stalled"
        );
        std::thread::yield_now();
    }
    wait_image(&mut controller, image);
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn blocked_image_retry_keeps_cache_and_does_not_query_during_model_read() {
    let (_directory, mut controller) = controller_fixture("ImageRetryDuringModel");
    let initial = controller.scene_import_glb(
        include_bytes!("../../../fixtures/two-material-cube.glb").to_vec(),
        "Mesh.glb".into(),
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let model = controller.material_preview_models()[0].0;
    let image = import(&mut controller, &["Cached.png"])[0];
    controller.set_visible_images(&[image]);
    wait_image(&mut controller, image);
    let scope = controller.images.scope;
    let cached = controller.images.view.cache_len();
    let gate = Arc::new(ReadGate::default());
    controller.session = Some(Arc::new(GatedReadPort {
        inner: controller.session.clone().unwrap(),
        gate: gate.clone(),
    }));
    controller.request_model_preview(model);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let queries = gate.metadata_reads.load(Ordering::Acquire);
    controller.images.scope_error = Some("keep existing feedback until refresh is admitted".into());
    controller.images.retry_pending = true;
    for _ in 0..20 {
        controller.refresh_image_cache();
        controller.poll_images();
        controller.set_visible_asset_thumbnails(&[model]);
        controller.refresh_asset_thumbnails();
    }
    assert_eq!(gate.metadata_reads.load(Ordering::Acquire), queries);
    assert_eq!(controller.images.scope, scope);
    assert_eq!(controller.images.view.cache_len(), cached);
    assert!(controller.images.scope_error.is_some());
    assert!(controller.images.retry_pending);
    gate.release.store(true, Ordering::Release);
    while controller.model_preview_data(model).is_none() {
        controller.poll_async();
        assert!(controller.model_preview_error(model).is_none());
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    controller.poll_images();
    assert!(controller.images.scope_error.is_none());
    assert!(controller.image_preview(image).is_some());
}

#[test]
fn completion_from_an_old_project_is_consumed_and_the_new_queue_resumes() {
    let (dir, mut controller) = controller_fixture("OldImageProject");
    let old_asset = import(&mut controller, &["old.png"])[0];
    let (_old, gate) = block_first_read(&mut controller, old_asset);
    let closed = controller.close_project();
    assert!(closed.error_code.is_none());
    let open = controller.create_project(ProjectSelection::NativePath(
        dir.path()
            .join("NewImageProject.cell")
            .to_string_lossy()
            .into(),
    ));
    gate.release.store(true, Ordering::Release);
    assert!(
        drain_scene_tasks(&mut controller, open)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let new_asset = import(&mut controller, &["new.png"])[0];
    controller.set_visible_images(&[new_asset]);
    wait_image(&mut controller, new_asset);
    assert!(controller.image_preview(old_asset).is_none());
    assert_eq!(controller.images.view.cache_len(), 1);
    assert_eq!(
        controller.images.scope.unwrap().project,
        controller.current_project_id().unwrap()
    );
}

#[test]
fn a_late_read_from_an_older_project_revision_is_not_cached_and_retries_current_revision() {
    let (_dir, mut controller) = controller_fixture("ImageReadRevision");
    let asset = import(&mut controller, &["image.png"])[0];
    // Publish the imported fixture before exercising a separate durable command.
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert!(!controller.has_pending_publication());
    let (inner, gate) = block_first_read(&mut controller, asset);
    let before = controller.image_authority_for_test().0;
    let changed = pollster::block_on(inner.execute_command(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: inner.manifest().project_id,
            },
            name: "unrelated".into(),
        },
        "Other frontend command".into(),
    ));
    // Release even when an assertion fails, so the worker never hangs the test suite.
    gate.release.store(true, Ordering::Release);
    assert_eq!(
        changed.unwrap().status,
        ProjectCommandStatus::AcceptedInSession
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut model_change_reported = false;
    while controller.image_preview(asset).is_none() {
        if let Some(outcome) = controller.poll_async() {
            model_change_reported |= outcome.preview_pixels == Some(PreviewPixelsChange::Images)
                && outcome.model_changed;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "revalidated image must become available"
        );
        std::thread::yield_now();
    }
    assert!(
        model_change_reported,
        "actual external PR refresh must take the full Host model/author projection path"
    );
    assert!(controller.image_authority_for_test().0 > before);
    assert_eq!(
        controller
            .images
            .view
            .cached_key(asset)
            .unwrap()
            .scope
            .revision,
        controller.image_authority_for_test().0
    );
    assert!(
        gate.reads.load(Ordering::Acquire) >= 2,
        "old pixels must be re-authorized"
    );
    assert!(controller.image_preview_error(asset).is_none());
}

#[test]
fn hidden_image_cancels_at_read_gate_without_poisoning_retry() {
    let (_dir, mut controller) = controller_fixture("ImageReadCancellation");
    let asset = import(&mut controller, &["cancel.png"])[0];
    let before = controller.image_authority_for_test();
    let (_inner, gate) = block_first_read(&mut controller, asset);
    let token = controller.images.read.token().unwrap();
    controller.set_visible_images(&[]);
    assert!(token.is_cancelled());
    assert!(controller.images.read_in_flight());
    gate.release.store(true, Ordering::Release);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.images.read_in_flight() {
        controller.poll_async();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(controller.images.view.failures_empty());
    assert!(controller.images.view.retries_empty());
    assert_eq!(gate.reads.load(Ordering::Acquire), 1);
    controller.set_visible_images(&[asset]);
    wait_image(&mut controller, asset);
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn active_unpinned_image_keeps_its_read_when_browser_interest_changes() {
    let (_dir, mut controller) = controller_fixture("ActiveImageReadInterest");
    let asset = import(&mut controller, &["active.png"])[0];
    let gate = Arc::new(ReadGate::default());
    controller.session = Some(Arc::new(GatedReadPort {
        inner: controller.session.clone().unwrap(),
        gate: gate.clone(),
    }));
    let opened = controller.handle(
        "project",
        ProjectExplorerAction::OpenPreview {
            key: asset.to_string(),
        },
    );
    assert!(opened.error_code.is_none());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(!controller.image_document_is_pinned(asset));
    assert!(controller.images.pending.as_ref().unwrap().full);
    let token = controller.images.read.token().unwrap();
    controller.set_visible_images(&[asset]);
    controller.set_visible_images(&[]);
    assert!(
        !token.is_cancelled(),
        "active preview is still a consumer outside Browser visible range"
    );
    gate.release.store(true, Ordering::Release);
    wait_image(&mut controller, asset);
    assert!(!token.is_cancelled());
    assert_eq!(gate.reads.load(Ordering::Acquire), 1);
}

#[test]
fn viewport_interest_reuses_qualified_image_and_material_metadata_without_session_queries() {
    let (_dir, mut controller) = controller_fixture("ScrollInterestMetadata");
    let result = controller.scene_import_glb(
        include_bytes!("../../../fixtures/two-material-cube.glb").to_vec(),
        "ScrollMesh.glb".into(),
    );
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let images = import(&mut controller, &["scroll-a.png", "scroll-b.png"]);
    for image in &images {
        controller.set_visible_images(&[*image]);
        wait_image(&mut controller, *image);
    }
    let materials = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .filter(|record| record.kind == AssetKind::Material)
        .map(|record| record.id)
        .collect::<Vec<_>>();
    assert_eq!(materials.len(), 2);
    let authority = controller.image_authority_for_test();
    let selection = controller.active_document();
    let before = images
        .iter()
        .map(|asset| {
            controller
                .image_preview(*asset)
                .unwrap()
                .thumbnail
                .pixels
                .clone()
        })
        .collect::<Vec<_>>();
    let inner = controller.session.clone().unwrap();
    let gate = Arc::new(ReadGate::default());
    gate.release.store(true, Ordering::Release);
    controller.session = Some(Arc::new(GatedReadPort {
        inner: inner.clone(),
        gate: gate.clone(),
    }));
    for _ in 0..20 {
        for assets in [
            vec![images[0], materials[0]],
            vec![images[1], materials[1]],
            materials.clone(),
            vec![],
        ] {
            controller.set_visible_images(&assets);
            controller.set_visible_asset_thumbnails(&assets);
        }
    }
    assert_eq!(
        gate.metadata_reads.load(Ordering::Acquire),
        0,
        "scrolling qualified interest must not clone Catalog or rebuild Explorer"
    );
    assert_eq!(
        gate.reads.load(Ordering::Acquire),
        0,
        "warm pixels and unsupported image kinds need no new blob read"
    );
    assert!(
        gate.authorizations.load(Ordering::Acquire) > 0,
        "zero metadata cloning must still validate current view authority"
    );
    assert_eq!(controller.active_document(), selection);
    for (asset, pixels) in images.iter().zip(before) {
        assert!(Arc::ptr_eq(
            &controller.image_preview(*asset).unwrap().thumbnail.pixels,
            &pixels
        ));
    }
    controller.session = Some(inner);
    assert_eq!(controller.image_authority_for_test(), authority);
    assert!(controller.set_visible_asset_thumbnails(&[materials[1]]));
    assert!(!controller.set_visible_asset_thumbnails(&[materials[1]]));
}

#[test]
fn warm_image_interest_retires_an_unobserved_external_revision_before_reuse() {
    let (_dir, mut controller) = controller_fixture("WarmImageExternalRevision");
    let asset = import(&mut controller, &["warm.png"])[0];
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    controller.set_visible_images(&[asset]);
    wait_image(&mut controller, asset);
    let old = controller
        .image_preview(asset)
        .unwrap()
        .thumbnail
        .pixels
        .clone();
    let inner = controller.session.clone().unwrap();
    let changed = pollster::block_on(inner.execute_command(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: inner.manifest().project_id,
            },
            name: "external-warm-change".into(),
        },
        "External frontend".into(),
    ))
    .unwrap();
    assert_eq!(changed.status, ProjectCommandStatus::AcceptedInSession);
    controller.set_visible_images(&[]);
    assert!(
        controller.image_preview(asset).is_none(),
        "old warm pixels retire before any asynchronous receipt"
    );
    controller.set_visible_images(&[asset]);
    // A stale scope is unavailable until the queued metadata refresh runs.
    // Other host events may be polled before that refresh.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.images.retry_pending && controller.images.scope_error.is_some() {
        assert!(controller.image_preview(asset).is_none());
        assert!(
            std::time::Instant::now() < deadline,
            "image revalidation stalled"
        );
        controller.poll_async();
        std::thread::yield_now();
    }
    wait_image(&mut controller, asset);
    assert!(!Arc::ptr_eq(
        &old,
        &controller.image_preview(asset).unwrap().thumbnail.pixels
    ));
}

#[test]
fn warm_image_interest_retires_revoked_pixels_and_can_recover_its_original_source() {
    let (_dir, mut controller) = controller_fixture("WarmImageRevocation");
    let asset = import(&mut controller, &["warm.png"])[0];
    controller.set_visible_images(&[asset]);
    wait_image(&mut controller, asset);
    let gate = Arc::new(ReadGate::default());
    gate.release.store(true, Ordering::Release);
    controller.session = Some(Arc::new(GatedReadPort {
        inner: controller.session.clone().unwrap(),
        gate: gate.clone(),
    }));
    gate.revoke.store(true, Ordering::Release);
    controller.set_visible_images(&[]);
    assert!(controller.image_preview(asset).is_none());
    assert_eq!(gate.metadata_reads.load(Ordering::Acquire), 0);
    gate.revoke.store(false, Ordering::Release);
    controller.set_visible_images(&[asset]);
    wait_image(&mut controller, asset);
    assert!(
        gate.reads.load(Ordering::Acquire) > 0,
        "recovery must perform a newly qualified source read"
    );
}

fn warm_material_thumbnail_for_authorization(controller: &mut ProjectController) -> AssetId {
    let imported = controller.scene_import_glb(
        include_bytes!("../../../fixtures/two-material-cube.glb").to_vec(),
        "WarmMaterial.glb".into(),
    );
    assert!(
        drain_scene_tasks(controller, imported)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(controller, saved)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|record| record.kind == AssetKind::Material)
        .unwrap()
        .id;
    controller.set_visible_asset_thumbnails(&[asset]);
    assert!(controller.request_idle_asset_thumbnail());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let key = loop {
        if let Some((key, _)) = controller.take_ready_asset_thumbnail() {
            break key;
        }
        controller.poll_async_without_publication();
        assert!(
            std::time::Instant::now() < deadline,
            "material source qualification stalled"
        );
        std::thread::yield_now();
    };
    // Exercise cache authority, not GPU rendering: the source and GPU job key
    // above are genuinely qualified, with a bounded synthetic completed raster.
    let edge = crate::asset_thumbnail::THUMBNAIL_EDGE;
    assert!(
        controller.accept_asset_thumbnail_result(crate::asset_thumbnail::ThumbnailResult {
            key,
            result: Ok(crate::image_decode::ImageRaster {
                pixels: vec![53; (edge * edge * 4) as usize].into(),
                width: edge,
                height: edge
            })
        })
    );
    assert!(!controller.asset_thumbnail_previews().is_empty());
    asset
}

// Drive the same cold-source idle lane used by the Host. Test builds deliberately
// have no user disk-cache mount, so a cache-only request may correctly be false.
fn recover_visible_material_thumbnail(controller: &mut ProjectController, asset: AssetId) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        controller.poll_async_without_publication();
        controller.request_idle_asset_thumbnail();
        if let Some((key, _)) = controller.take_ready_asset_thumbnail() {
            assert_eq!(key.asset, asset);
            let edge = crate::asset_thumbnail::THUMBNAIL_EDGE;
            assert!(controller.accept_asset_thumbnail_result(
                crate::asset_thumbnail::ThumbnailResult {
                    key,
                    result: Ok(crate::image_decode::ImageRaster {
                        pixels: vec![71; (edge * edge * 4) as usize].into(),
                        width: edge,
                        height: edge,
                    }),
                }
            ));
        }
        if controller
            .asset_thumbnail_previews()
            .iter()
            .any(|(id, pixels)| *id == asset && pixels.pixels.first() == Some(&71))
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "retired material pixels must recover through a newly qualified source and GPU job"
        );
        std::thread::yield_now();
    }
}

#[test]
fn warm_material_interest_retires_unobserved_external_revision_and_remains_schedulable() {
    let (_dir, mut controller) = controller_fixture("WarmMaterialExternalRevision");
    let asset = warm_material_thumbnail_for_authorization(&mut controller);
    let inner = controller.session.clone().unwrap();
    let changed = pollster::block_on(inner.execute_command(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: inner.manifest().project_id,
            },
            name: "external-material-change".into(),
        },
        "External frontend".into(),
    ))
    .unwrap();
    assert_eq!(changed.status, ProjectCommandStatus::AcceptedInSession);
    controller.set_visible_asset_thumbnails(&[]);
    assert!(controller.asset_thumbnail_previews().is_empty());
    controller.set_visible_asset_thumbnails(&[asset]);
    assert!(controller.needs_background_poll());
    recover_visible_material_thumbnail(&mut controller, asset);
}

#[test]
fn warm_material_interest_retires_revoked_pixels_without_metadata_cloning() {
    let (_dir, mut controller) = controller_fixture("WarmMaterialRevocation");
    let asset = warm_material_thumbnail_for_authorization(&mut controller);
    let gate = Arc::new(ReadGate::default());
    gate.release.store(true, Ordering::Release);
    controller.session = Some(Arc::new(GatedReadPort {
        inner: controller.session.clone().unwrap(),
        gate: gate.clone(),
    }));
    gate.revoke.store(true, Ordering::Release);
    controller.set_visible_asset_thumbnails(&[]);
    assert!(controller.asset_thumbnail_previews().is_empty());
    assert_eq!(gate.metadata_reads.load(Ordering::Acquire), 0);
    gate.revoke.store(false, Ordering::Release);
    controller.set_visible_asset_thumbnails(&[asset]);
    assert!(controller.needs_background_poll());
    recover_visible_material_thumbnail(&mut controller, asset);
}
