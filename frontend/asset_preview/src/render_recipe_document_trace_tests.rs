fn trace_document_fixture() -> (DeclarativeUi, RenderRecipeDocument, Port) {
    trace_document_fixture_with_output([32, 32], 2, 512)
}
fn trace_document_fixture_with_output(
    size: [u32; 2],
    spp: u32,
    batch: u32,
) -> (DeclarativeUi, RenderRecipeDocument, Port) {
    let mut input = crate::trace_recipe_preview::tests::fixture();
    let definition = Arc::make_mut(&mut input.definition);
    definition.settings.output.size = size;
    definition.settings.output.samples_per_pixel = spp;
    definition.settings.output.batch_pixels = batch;
    let parameters = definition.settings.parameters();
    input.output = parameters.output.clone();
    input.camera = render::pathtrace::recipe_input::camera_at(
        &parameters,
        input.source_origin,
        input.prepared_origin,
    )
    .unwrap();
    input.settings = render::pathtrace::recipe_input::trace_settings_at(
        &parameters,
        input.source_origin,
        input.prepared_origin,
    )
    .unwrap();
    let mut asset = RenderRecipeAsset::new();
    asset.source = input.definition.source.clone();
    asset.environment = input.definition.environment.clone();
    asset.settings = input.definition.settings.clone();
    let mut port = Port {
        author: ProjectAuthorDocument {
            project: input.key.version.project,
            asset: input.key.version.asset,
            project_revision: input.key.version.project_revision,
            saved_revision: input.key.baseline.saved_revision,
            document: ProjectWorkingCopy {
                domain: RENDER_RECIPE_SCHEMA.into(),
                revision: input.key.version.author_revision,
                bytes: Arc::new(asset.encode().unwrap()).into(),
                dirty: false,
            },
            references: vec![],
        },
        lease: input.key.lease,
        error: false,
        requests: 0,
        retries: 0,
        busy: false,
        unavailable: false,
        trace_data: None,
        trace_requests: 0,
        trace_clears: 0,
        trace_wanted: None,
        external_cpu: vec![],
    };
    input.key.baseline = port
        .render_recipe_preview_baseline(port.author.asset)
        .unwrap();
    port.trace_data = Some(Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(input, Arc::new(()))
            .unwrap(),
    ));
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox id=\"mount\"/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (root, view) = RenderRecipeDocument::new();
    let id = ui.runtime().scene().root().id();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::FrameContainer>()
                .unwrap()
                .set_content(root)
        })
        .unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(900., 650.), eui::UiInput::default());
    (ui, view, port)
}
fn activate_trace_widget(
    ui: &mut DeclarativeUi,
    view: &mut RenderRecipeDocument,
    port: &mut Port,
    button: WidgetId,
) {
    let frame = ui.runtime_mut().scene_mut().update_with_semantics_action(
        Vec2::new(900., 650.),
        eui::UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
        eui::SemanticsActionRequest {
            target: button,
            action: eui::SemanticsAction::Activate,
        },
    );
    let action = frame
        .actions
        .iter()
        .find(|a| a.source == button && a.kind == UiActionKind::Activated)
        .expect("mounted real toolbar button emits Activated");
    assert!(view.action(ui, port, port.author.asset, action));
}
#[test]
fn trace_toolbar_real_widget_actions_are_view_only_and_busy_preserves_interest() {
    let (mut ui, mut view, mut port) = trace_document_fixture();
    let asset = port.author.asset;
    let original = port.author.clone();
    view.sync(&mut ui, &mut port, asset, true);
    assert!(!view.trace.enabled);
    assert_eq!(port.trace_requests, 0);
    let [raster, trace, pause, cancel] = view.trace.buttons;
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    assert!(view.trace.enabled && view.trace.qualified);
    assert!(view.trace_external_cpu_upper_bytes() > 16 * 1024 * 1024);
    assert!(view.trace_external_cpu_upper_bytes() <= TRACE_CPU_CAP);
    assert!(view.gpu_frame_demand().cpu_preparation_pending);
    let own_cpu = view.trace_external_cpu_upper_bytes();
    view.set_trace_other_document_cpu_upper_bytes(TRACE_CPU_CAP);
    assert_eq!(
        view.trace_external_cpu_upper_bytes(),
        own_cpu,
        "peer budgets never enter the own getter"
    );
    assert!(
        !view
            .trace
            .cpu_snapshot()
            .unwrap()
            .with_other_documents(view.trace.other_document_cpu)
            .unwrap()
            .can_start_or_encode()
    );
    view.set_trace_other_document_cpu_upper_bytes(0);
    let held = view.trace.producer.retained_inputs()[0].clone();
    activate_trace_widget(&mut ui, &mut view, &mut port, pause);
    assert!(view.trace.paused);
    assert!(view.status_text().contains("已暂停"));
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(pause, |w| w
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .label()
                .to_string())
            .as_deref(),
        Some("恢复")
    );
    activate_trace_widget(&mut ui, &mut view, &mut port, pause);
    assert!(!view.trace.paused);
    port.busy = true;
    let requests = port.trace_requests;
    view.sync(&mut ui, &mut port, asset, true);
    assert!(!view.trace.qualified && view.identity.is_none() && view.baseline.is_none());
    assert!(Arc::ptr_eq(&held, view.trace.producer.retained_inputs()[0]));
    assert_eq!(
        port.trace_requests, requests,
        "Busy cannot use comparison baseline for a new request"
    );
    assert!(view.rendered_key().is_none());
    port.busy = false;
    view.sync(&mut ui, &mut port, asset, true);
    assert!(view.trace.qualified);
    activate_trace_widget(&mut ui, &mut view, &mut port, cancel);
    assert!(view.trace.cancelled && !view.trace.qualified);
    assert!(port.trace_clears > 0);
    let requests = port.trace_requests;
    view.sync(&mut ui, &mut port, asset, true);
    assert_eq!(
        port.trace_requests, requests,
        "cancel stays cancelled across sync"
    );
    activate_trace_widget(&mut ui, &mut view, &mut port, raster);
    assert!(!view.trace.enabled);
    assert_eq!(view.trace_external_cpu_upper_bytes(), 0);
    assert_eq!(port.author.document.bytes, original.document.bytes);
    assert_eq!(port.author.document.revision, original.document.revision);
    assert_eq!(port.author.document.dirty, original.document.dirty);
    assert_eq!(port.author.saved_revision, original.saved_revision);
    assert_eq!(port.author.project_revision, original.project_revision);
    assert_eq!(port.retries, 0);
    assert!(
        port.external_cpu.is_empty(),
        "only the Host aggregate may write external O"
    );
}
#[test]
fn trace_document_full_key_guards_unavailable_and_oidn_are_explicit() {
    let (mut ui, mut view, mut port) = trace_document_fixture();
    let asset = port.author.asset;
    view.sync(&mut ui, &mut port, asset, true);
    let trace = view.trace.buttons[1];
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    let data = port.trace_data.as_ref().unwrap().clone();
    let key = data.key().clone();
    assert!(view.preview_key_matches(&key));
    for field in 0..6 {
        let mut wrong = key.clone();
        match field {
            0 => wrong.baseline.content_hash = db::BlobId::for_bytes(b"changed actual baseline"),
            1 => wrong.baseline.dirty = !wrong.baseline.dirty,
            2 => wrong.version.author_revision += 1,
            3 => wrong.lease.view_generation += 1,
            4 => wrong.version.project = SequenceIdGenerator::new(51341).generate(),
            _ => wrong.kind = RecipeCandidateKind::Draft,
        }
        assert!(!view.preview_key_matches(&wrong));
    }
    view.expected_candidate = Some((key.version, key.lease, key.candidate_generation, key.kind));
    let mut wrong = key.clone();
    wrong.candidate_generation += 1;
    assert!(!view.preview_key_matches(&wrong));
    port.unavailable = true;
    view.sync(&mut ui, &mut port, asset, true);
    assert!(view.trace.producer.retained_inputs().is_empty());
    assert!(!view.trace.qualified && view.expected_candidate.is_none());
    port.unavailable = false;
    let input = crate::trace_recipe_preview::tests::changed(&data, |d| {
        d.settings.output.denoise = RecipeDenoise::Oidn
    });
    port.trace_data = Some(Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(input, Arc::new(()))
            .unwrap(),
    ));
    view.sync(&mut ui, &mut port, asset, true);
    assert!(!view.trace.qualified);
    assert!(view.status_text().contains("OIDN"));
    view.sync(&mut ui, &mut port, asset, false);
    assert!(!view.trace.qualified && view.identity.is_none());
    assert!(view.trace.producer.retained_inputs().is_empty());
}
#[test]
fn trace_cpu_budget_counts_old_images_next_image_and_never_reuses_borrowed_old_as_own() {
    let one = TraceCpuSnapshot::new([100], 200, 1, 300).unwrap();
    assert!(one.peak > one.retained + 300);
    assert!(one.can_start_or_encode());
    assert!(
        !one.with_other_documents(TRACE_CPU_CAP)
            .unwrap()
            .can_start_or_encode()
    );
    assert!(one.with_other_documents(u64::MAX).is_err());
    assert!(one.admit_image(301).is_err());
    let overflow = TraceCpuSnapshot::new([u64::MAX, 1], 0, 0, 1);
    assert!(overflow.is_err());
    let full = TraceCpuSnapshot::new([TRACE_CPU_CAP - 1], 0, 0, 1).unwrap();
    assert!(!full.can_start_or_encode());
    assert!(full.admit_image(1).is_err());
    assert!(TraceCpuSnapshot::new([1], 0, 3, 1).is_err());
    let mut input = crate::trace_recipe_preview::tests::fixture();
    input.additional_old_trace_cpu_bytes = 4 * 1024 * 1024;
    let data = crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(input, Arc::new(()))
        .unwrap();
    assert_eq!(data.retained_owned_cpu_upper_bytes(), 12 * 1024 * 1024);
    let budget = TraceCpuSnapshot::new([data.retained_owned_cpu_upper_bytes()], 0, 0, 100).unwrap();
    assert_eq!(budget.retained, 12 * 1024 * 1024);
    let mut wrong = crate::trace_recipe_preview::tests::fixture();
    wrong.additional_old_trace_cpu_bytes = wrong.retained_cpu_upper_bytes + 1;
    assert!(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(wrong, Arc::new(()))
            .is_err()
    );
}
#[test]
fn trace_interactive_permit_keeps_competitor_blocked_until_actual_receipt_drop() {
    use render::core::gpu_work::{GpuWorkPriority, GpuWorkScheduler};
    let scheduler = Arc::new(GpuWorkScheduler::default());
    let document = scheduler.register(GpuWorkPriority::Interactive);
    let sibling = scheduler.register(GpuWorkPriority::Thumbnail);
    assert!(trace_batch_permission(&document, true, false).is_none());
    let no_batch = trace_batch_permission(&document, true, true);
    hold_trace_batch_permit(no_batch, false, |_| {
        panic!("no encoded batch cannot retain a permit")
    });
    let permit = trace_batch_permission(&document, true, true).unwrap();
    assert!(sibling.try_acquire().is_none());
    document.withdraw();
    assert!(
        sibling.try_acquire().is_none(),
        "withdraw cannot release a submitted permit"
    );
    let mut callback = None;
    hold_trace_batch_permit(Some(permit), true, |permit| {
        callback = Some(move || drop(permit))
    });
    assert!(sibling.try_acquire().is_none());
    callback.take().unwrap()();
    assert!(sibling.try_acquire().is_some());
    assert_eq!(GpuWorkPriority::Interactive.pixel_quantum(), 262144);
    assert_eq!(
        1_048_576u32.min(GpuWorkPriority::Interactive.pixel_quantum()),
        262144
    );
}

#[cfg(target_os = "macos")]
include!("render_recipe_document_gpu_tests.rs");
#[test]
fn trace_feedback_message_changes_once_then_real_document_flush_is_idle() {
    let (mut ui, mut view, _port) = trace_document_fixture();
    // CPU projection regression for the exact feedback reducer used by encode.
    // Actual Core Complete/Paused/Cancelled encode cycles are covered by Metal.
    for message in ["光追 · 采样完成", "光追 · 已暂停", "光追已取消"] {
        view.set_feedback_message(message.into());
        assert!(view.feedback_pending());
        view.flush_feedback(&mut ui);
        assert!(!view.feedback_pending());
        for _ in 0..4 {
            view.set_feedback_message(message.into());
            assert!(!view.feedback_pending());
            view.flush_feedback(&mut ui);
            assert!(!view.gpu_frame_demand().cpu_preparation_pending);
            assert!(!view.gpu_frame_demand().budget_deferred);
        }
    }
}
#[test]
fn two_mounted_recipe_documents_cannot_clear_another_assets_trace_request() {
    let (mut ui_a, mut a, mut port) = trace_document_fixture();
    let (mut ui_b, mut b, mut b_port) = trace_document_fixture();
    let asset_a = port.author.asset;
    let source_a = port.trace_data.as_ref().unwrap().clone();
    let author_a = port.author.clone();
    let lease_a = port.lease;
    let asset_b: AssetId = SequenceIdGenerator::new(852_061).generate();
    b_port.author.asset = asset_b;
    b_port.lease.view_generation += 20;
    let mut b_input =
        crate::trace_recipe_preview::tests::changed(b_port.trace_data.as_ref().unwrap(), |_| {});
    b_input.key.version.asset = asset_b;
    b_input.key.lease = b_port.lease;
    b_input.key.baseline = b_port.render_recipe_preview_baseline(asset_b).unwrap();
    let source_b = Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(b_input, Arc::new(()))
            .unwrap(),
    );
    a.sync(&mut ui_a, &mut port, asset_a, true);
    let a_trace = a.trace.buttons[1];
    assert_eq!(
        ui_a.runtime()
            .scene()
            .with_widget(a_trace, |w| w
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .label()
                .to_string())
            .as_deref(),
        Some("光追")
    );
    activate_trace_widget(&mut ui_a, &mut a, &mut port, a_trace);
    assert_eq!(port.trace_wanted, Some(asset_a));
    let cleared = port.trace_clears;
    for hidden_first in [true, false] {
        if hidden_first {
            b.sync(&mut ui_b, &mut port, asset_b, false);
        }
        a.sync(&mut ui_a, &mut port, asset_a, true);
        if !hidden_first {
            b.sync(&mut ui_b, &mut port, asset_b, false);
        }
        assert_eq!(port.trace_wanted, Some(asset_a));
        assert_eq!(port.trace_clears, cleared);
        assert!(Arc::ptr_eq(port.trace_data.as_ref().unwrap(), &source_a));
        assert!(a.trace.qualified);
    }
    // New B request first, old A hidden sync later: only the matching owner can clear.
    port.author = b_port.author.clone();
    port.lease = b_port.lease;
    port.trace_data = Some(source_b.clone());
    b.sync(&mut ui_b, &mut port, asset_b, true);
    let b_trace = b.trace.buttons[1];
    activate_trace_widget(&mut ui_b, &mut b, &mut port, b_trace);
    a.sync(&mut ui_a, &mut port, asset_a, false);
    assert_eq!(port.trace_wanted, Some(asset_b));
    assert!(Arc::ptr_eq(port.trace_data.as_ref().unwrap(), &source_b));
    assert!(b.trace.qualified);
    // Clear B while it is still wanted, then request A: the reverse traversal is stable too.
    b.sync(&mut ui_b, &mut port, asset_b, false);
    assert_eq!(port.trace_wanted, None);
    assert_eq!(port.trace_clears, cleared + 1);
    port.author = author_a;
    port.lease = lease_a;
    port.trace_data = Some(source_a.clone());
    a.sync(&mut ui_a, &mut port, asset_a, true);
    b.sync(&mut ui_b, &mut port, asset_b, false);
    assert_eq!(port.trace_wanted, Some(asset_a));
    assert!(Arc::ptr_eq(port.trace_data.as_ref().unwrap(), &source_a));
    assert!(a.trace.qualified);
}
