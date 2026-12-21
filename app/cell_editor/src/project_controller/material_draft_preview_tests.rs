use super::*;
use asset_preview::material_overlay::MaterialPreviewLease;
use cell_3d::asset::{AssetData, AssetDocument};
use cell_project::ProjectSessionQueryPort;
fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller, asset) = super::super::tests::material_author_tests::fixture(name);
    controller.bind_material_definition_lease(MaterialPreviewLease {
        session_generation: controller.application_session_generation(),
        view_generation: 1,
    });
    (dir, controller, asset)
}
fn source(controller: &mut ProjectController, asset: AssetId) -> Arc<MaterialPreviewInput> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        controller.request_author_material_preview(asset);
        controller.poll_async();
        if let Some(input) = controller.author_material_preview_input(asset) {
            return input;
        }
        assert!(
            Instant::now() < deadline,
            "source unavailable: {:?}",
            controller.author_material_preview_error(asset)
        );
        std::thread::yield_now();
    }
}
fn candidate(
    controller: &ProjectController,
    asset: AssetId,
    begin: Option<&Arc<MaterialPreviewInput>>,
    generation: u64,
) -> MaterialDefinitionPreviewCandidate {
    let frame = controller.material_definition_frame(asset).unwrap();
    let author = frame.base.author.unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    MaterialDefinitionPreviewCandidate {
        baseline: frame.baseline.unwrap().clone(),
        definition: scene_editor::MaterialDefinitionEdit::from_material(&material).unwrap(),
        source_key: begin.and_then(|i| match &i.source {
            MaterialPreviewSource::Author(p) => Some(p.key().clone()),
            _ => None,
        }),
        options_generation: frame.options_generation,
        generation,
        kind: MaterialPreviewSourceKind::Draft,
    }
}
fn wait(controller: &mut ProjectController, asset: AssetId) -> Arc<MaterialDraftPreviewReady> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        controller.poll_async();
        if let Some(ready) = controller.material_draft_preview_input(asset) {
            return ready;
        }
        assert!(
            Instant::now() < deadline,
            "Draft unavailable: {:?};pending={}",
            controller.material_draft_preview_error(asset),
            controller.previews.material_draft_previews.read_in_flight()
        );
        assert!(
            controller.material_draft_preview_error(asset).is_none(),
            "{:?}",
            controller.material_draft_preview_error(asset)
        );
        std::thread::yield_now();
    }
}
#[test]
fn material_draft_host_some_begin_scalar32_zero_io_same_owners_cancel_author() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostWarm");
    let begin = source(&mut controller, asset);
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let mut c = candidate(&controller, asset, Some(&begin), 1);
    c.definition.base.roughness = 0.25;
    assert!(controller.request_material_draft_preview(c.clone(), Some(begin.clone())));
    let first = wait(&mut controller, asset);
    assert_eq!(first.frozen().statistics().anchor_descriptor_bytes, 0);
    assert_eq!(first.frozen().statistics().payload_bytes_read, 0);
    assert!(first.model().is_none());
    for n in 0..32 {
        c.generation += 1;
        c.definition.base.roughness = (n as f64 + 1.) / 100.;
        assert!(controller.request_material_draft_preview(c.clone(), Some(begin.clone())));
        let next = wait(&mut controller, asset);
        assert!(Arc::ptr_eq(first.frozen().anchor(), next.frozen().anchor()));
        assert!(Arc::ptr_eq(
            first.frozen().dependencies(),
            next.frozen().dependencies()
        ));
        assert!(Arc::ptr_eq(next.begin_input().unwrap(), &begin));
        assert_eq!(next.frozen().statistics().payload_bytes_read, 0);
        assert_eq!(next.frozen().statistics().factory_descriptor_bytes, 0);
        assert!(!controller.previews.material_draft_previews.worker_pending());
        assert_eq!(session.history_state().unwrap(), history);
    }
    controller.clear_material_draft_preview();
    assert!(controller.material_draft_preview_input(asset).is_none());
    assert!(Arc::ptr_eq(&source(&mut controller, asset), &begin));
    assert_eq!(session.history_state().unwrap(), history);
}
#[test]
fn material_draft_host_none_begin_cold_then_derive_does_not_capture_late_author() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostNone");
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let mut c = candidate(&controller, asset, None, 1);
    c.definition.base.roughness = 0.22;
    controller.request_material_draft_preview(c.clone(), None);
    let first = wait(&mut controller, asset);
    assert!(first.begin_input().is_none());
    assert!(first.model().is_none());
    assert!(first.frozen().statistics().anchor_descriptor_bytes > 0);
    let later = source(&mut controller, asset);
    c.generation += 1;
    c.definition.base.roughness = 0.33;
    assert!(controller.request_material_draft_preview(c.clone(), None));
    let next = wait(&mut controller, asset);
    assert!(next.begin_input().is_none());
    assert!(Arc::ptr_eq(first.frozen().anchor(), next.frozen().anchor()));
    assert!(Arc::ptr_eq(
        first.frozen().dependencies(),
        next.frozen().dependencies()
    ));
    c.generation += 1;
    assert!(!controller.request_material_draft_preview(c, Some(later)));
    assert!(controller.material_draft_preview_input(asset).is_none());
    assert!(controller.material_draft_preview_error(asset).is_some());
    assert_eq!(session.history_state().unwrap(), history);
}
#[test]
fn material_draft_host_failed_begin_latches_across_generation_until_explicit_clear() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostLatch");
    let begin = source(&mut controller, asset);
    let mut c = candidate(&controller, asset, Some(&begin), 1);
    assert!(!controller.request_material_draft_preview(c.clone(), None));
    assert!(controller.material_draft_preview_error(asset).is_some());
    c.generation += 1;
    assert!(!controller.request_material_draft_preview(c.clone(), Some(begin.clone())));
    assert!(controller.material_draft_preview_input(asset).is_none());
    controller.clear_material_draft_preview();
    assert!(controller.request_material_draft_preview(c, Some(begin)));
    wait(&mut controller, asset);
}

fn delayed_actual_freeze(
    controller: &mut ProjectController,
    c: MaterialDefinitionPreviewCandidate,
) -> (Arc<std::sync::atomic::AtomicBool>, OperationContext) {
    controller.external_command_pending = true;
    assert!(!controller.request_material_draft_preview(c.clone(), None));
    controller.external_command_pending = false;
    let session = controller.session.clone().unwrap();
    let cache = controller.resource_cache.clone();
    let context = controller
        .previews.material_draft_previews
        .read
        .begin(cell_storage::OperationPriority::Normal)
        .with_budget(256 * 1024 * 1024);
    let test_context = context.clone();
    controller.previews.material_draft_previews.pending = Some(c.clone());
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_release = release.clone();
    controller
        .previews.material_draft_previews
        .tasks
        .dispatch(move || async move {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !worker_release.load(Ordering::Acquire) && !context.cancellation.is_cancelled() {
                assert!(Instant::now() < deadline, "delayed transport gate exceeded");
                std::thread::yield_now();
            }
            let result = freeze_material_draft_input(
                &session,
                MaterialDraftInputRequest {
                    root: root(&c),
                    definition: Arc::new(c.definition.clone()),
                },
                MaterialReadLimits::default(),
                context,
                cache.clone(),
                None,
            )
            .await
            .map(Arc::new);
            Reply {
                candidate: c,
                session,
                cache,
                begin: None,
                result,
            }
        })
        .unwrap();
    (release, test_context)
}
#[test]
fn material_draft_host_scalar_updates_preserve_cold_task_then_derive_latest_generation() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostColdScalar");
    let c = candidate(&controller, asset, None, 1);
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let (release, context) = delayed_actual_freeze(&mut controller, c.clone());
    let mut latest = c;
    for generation in 2..34 {
        latest.generation = generation;
        latest.definition.base.roughness = generation as f64 / 100.;
        assert!(!controller.request_material_draft_preview(latest.clone(), None));
        assert!(
            !context.cancellation.is_cancelled(),
            "same closure metadata must not cancel actual cold read"
        );
        assert_eq!(
            controller
                .previews.material_draft_previews
                .pending
                .as_ref()
                .unwrap()
                .generation,
            1
        );
    }
    release.store(true, Ordering::Release);
    let ready = wait(&mut controller, asset);
    assert_eq!(ready.candidate(), &latest);
    assert_eq!(ready.frozen().definition().base.roughness, 0.33);
    assert_eq!(
        ready.frozen().statistics().anchor_descriptor_bytes,
        0,
        "old cold closure consumed, latest metadata uses derive"
    );
    assert_eq!(session.history_state().unwrap(), history);
}
#[test]
fn material_draft_host_changed_references_cancel_and_drain_old_task_before_new_read() {
    use cell_3d::asset::*;
    use cell_id::IdGeneratorExt;
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostRefCancel");
    let c = candidate(&controller, asset, None, 1);
    let (release, context) = delayed_actual_freeze(&mut controller, c.clone());
    let mut next = c;
    next.generation = 2;
    next.definition
        .textures
        .push(scene_editor::MaterialTextureBindingEdit {
            existing_id: None,
            texture: AssetRef {
                asset: cell_id::SystemIdGenerator.generate(),
                revision: None,
            },
            usage: TextureUsage::BaseColor,
            color_space: ColorSpace::Srgb,
            channels: TextureChannels::Rgba,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0., 0.],
                scale: [1., 1.],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        });
    assert!(!controller.request_material_draft_preview(next, None));
    assert!(context.cancellation.is_cancelled());
    assert_eq!(
        controller
            .previews.material_draft_previews
            .pending
            .as_ref()
            .unwrap()
            .generation,
        1,
        "cancel is not fake task drain"
    );
    release.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.previews.material_draft_previews.read_in_flight()
        || controller.material_draft_preview_error(asset).is_none()
    {
        controller.poll_async();
        assert!(
            Instant::now() < deadline,
            "reference change did not drain/reject unknown Texture"
        );
        std::thread::yield_now();
    }
    assert!(controller.material_draft_preview_input(asset).is_none());
    assert!(!controller.previews.material_draft_previews.worker_pending());
    assert!(
        controller
            .material_draft_preview_error(asset)
            .unwrap()
            .contains("NotFound")
            || controller
                .material_draft_preview_error(asset)
                .unwrap()
                .contains("InvalidTarget")
    );
}

#[test]
fn material_draft_host_completed_tail_busy_drains_before_queued_actual_apply_once() {
    use asset_preview::material_inspector::{
        MaterialDefinitionApplyRequest, MaterialSubmissionResult,
    };
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostDeferredApply");
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let mut c = candidate(&controller, asset, None, 1);
    c.definition.base.roughness = 0.26;
    controller.request_material_draft_preview(c.clone(), None);
    let ready = wait(&mut controller, asset);
    // The cold factory result is real. Inject only its completed tail-authority
    // Busy state; there is no live future to discard and no author fabrication.
    controller.previews.material_draft_previews.ready = None;
    assert!(!controller.previews.material_draft_previews.worker_pending());
    controller.previews.material_draft_previews.read.finish();
    controller.previews.material_draft_previews.pending = Some(c.clone());
    controller.previews.material_draft_previews.deferred_cancel = Default::default();
    controller.previews.material_draft_previews.deferred = Some(Reply {
        candidate: c.clone(),
        session: session.clone(),
        cache: controller.resource_cache.clone(),
        begin: None,
        result: Ok(ready.frozen().clone()),
    });
    controller.wait_material_draft_busy(failure(
        ProjectSessionErrorCode::Busy,
        "controlled completed tail Busy",
    ));
    let initial = controller.apply_material_definition(MaterialDefinitionApplyRequest {
        baseline: c.baseline.clone(),
        target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
        definition: c.definition,
        source_key: None,
        options_generation: c.options_generation,
    });
    assert!(initial.error_code.is_none());
    assert!(controller.material_author_queued());
    assert!(
        controller.previews.material_draft_previews.read_in_flight(),
        "queued writer waits for pure completed receipt retirement"
    );
    let results = super::super::tests::drain_scene_tasks(&mut controller, initial);
    assert!(
        results.iter().all(|r| r.error_code.is_none()),
        "{results:?}"
    );
    assert!(controller.previews.material_draft_previews.deferred.is_none());
    assert!(!controller.previews.material_draft_previews.read_in_flight());
    assert!(!controller.material_author_queued());
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(matches!(
        controller.take_material_definition_receipt().unwrap().1,
        MaterialSubmissionResult::Applied
    ));
    let author = controller.cached_material_author(asset).unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(material.model.base_parameters().unwrap().roughness, 0.26);
}

struct ModeGate {
    inner: ProjectSessionHandle,
    mode: std::sync::atomic::AtomicU8,
}
impl cell_project::ProjectSessionQueryPort for ModeGate {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        match self.mode.load(Ordering::Acquire) {
            1 => Err(failure(
                ProjectSessionErrorCode::Busy,
                "controlled access-mode borrow Busy",
            )),
            2 => Ok(ProjectAccessMode::ReadOnly),
            _ => self.inner.access_mode(),
        }
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if self.mode.load(Ordering::Acquire) == 3 {
            return Err(failure(
                ProjectSessionErrorCode::PermissionDenied,
                "controlled view permission revoke",
            ));
        }
        self.inner.authorize_asset_views(p, a, r)
    }
    fn read_author_document(
        &self,
        r: cell_project::ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.inner.read_author_document(r, c)
    }
    fn read_saved_author_document(
        &self,
        r: cell_project::ProjectSavedAuthorDocumentRequest,
        c: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectSavedAuthorDocument> {
        self.inner.read_saved_author_document(r, c)
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        expected: cell_project::ProjectRevision,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot> {
        self.inner.saved_publication_snapshot(project, expected)
    }
    fn read_saved_publication_blob(
        &self,
        r: cell_project::ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.inner.read_saved_publication_blob(r, c)
    }
    fn read_resource_blob(
        &self,
        r: cell_project::ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.inner.read_resource_blob(r, c)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: cell_project::ProjectRevision,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::AuthorizedAssetEntry> {
        self.inner.read_asset_metadata(p, a, r)
    }
}
impl cell_project::ProjectSessionAdapterPort for ModeGate {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl cell_project::ProjectSessionCommandPort for ModeGate {
    fn execute_command<'a>(
        &'a self,
        c: ProjectCommand,
        l: String,
    ) -> cell_project::ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
}
impl cell_project::ProjectSessionExternalPort for ModeGate {
    fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}
#[test]
fn material_draft_host_typed_access_busy_recovers_same_stamp_revoke_is_terminal() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostTypedMode");
    let gate = Arc::new(ModeGate {
        inner: controller.session.clone().unwrap(),
        mode: std::sync::atomic::AtomicU8::new(1),
    });
    controller.session = Some(gate.clone());
    let c = candidate(&controller, asset, None, 1);
    let history = gate.history_state().unwrap();
    assert!(!controller.request_material_draft_preview(c.clone(), None));
    assert!(
        controller.material_draft_preview_error(asset).is_none(),
        "Busy must not be ReadOnly terminal"
    );
    assert!(
        controller
            .previews.material_draft_previews
            .basis
            .as_ref()
            .unwrap()
            .is_ok()
    );
    assert_eq!(controller.previews.material_draft_previews.retries, 1);
    gate.mode.store(0, Ordering::Release);
    controller.previews.material_draft_previews.retry_at = None;
    controller.request_material_draft_preview(c.clone(), None);
    let ready = wait(&mut controller, asset);
    assert_eq!(ready.candidate(), &c);
    gate.mode.store(1, Ordering::Release);
    assert!(controller.material_draft_preview_input(asset).is_none());
    controller.request_material_draft_preview(c.clone(), None);
    assert!(controller.material_draft_preview_error(asset).is_none());
    gate.mode.store(0, Ordering::Release);
    assert!(
        controller.material_draft_preview_input(asset).is_some(),
        "same stamp can recover only after fresh authority succeeds"
    );
    gate.mode.store(3, Ordering::Release);
    controller.request_material_draft_preview(c.clone(), None);
    assert!(controller.material_draft_preview_error(asset).is_some());
    assert!(controller.material_draft_preview_input(asset).is_none());
    gate.mode.store(0, Ordering::Release);
    let mut new = c;
    new.generation += 1;
    assert!(
        !controller.request_material_draft_preview(new, None),
        "revoke does not release failed Begin basis by scalar generation"
    );
    assert_eq!(gate.history_state().unwrap(), history);
}
#[test]
fn material_draft_host_stale_lease_options_cache_session_and_model_selection_never_install() {
    let (_dir, mut controller, asset) = fixture("MaterialDraftHostStamps");
    let begin = source(&mut controller, asset);
    let c = candidate(&controller, asset, Some(&begin), 1);
    controller.request_material_draft_preview(c.clone(), Some(begin.clone()));
    wait(&mut controller, asset);
    let mut stale = c.clone();
    stale.baseline.lease.view_generation += 1;
    assert!(!controller.request_material_draft_preview(stale, Some(begin.clone())));
    assert!(controller.material_draft_preview_input(asset).is_none());
    controller.clear_material_draft_preview();
    let mut stale = c.clone();
    stale.options_generation += 1;
    assert!(!controller.request_material_draft_preview(stale, Some(begin.clone())));
    controller.clear_material_draft_preview();
    controller.request_material_draft_preview(c.clone(), Some(begin.clone()));
    wait(&mut controller, asset);
    let original_cache = controller.resource_cache.clone();
    controller.resource_cache = Arc::new(ResourceCache::default());
    assert!(controller.material_draft_preview_input(asset).is_none());
    controller.resource_cache = original_cache;
    let old_session = controller.session.clone().unwrap();
    let (_other_dir, other, _other_asset) = fixture("MaterialDraftHostOtherSession");
    controller.session = other.session.clone();
    assert!(controller.material_draft_preview_input(asset).is_none());
    controller.session = Some(old_session);
    let model = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Model)
        .unwrap()
        .id;
    controller.request_material_preview(asset, Some(model));
    assert!(
        controller.material_draft_preview_input(asset).is_none(),
        "model projection generation belongs to Begin"
    );
}
