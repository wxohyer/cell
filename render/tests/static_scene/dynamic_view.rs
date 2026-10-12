use super::*;
use render::core::frame_resources::{FrameResourceBudget, FrameResourceError, FrameResourceLimits};
fn class(ctx: &RenderContext<'_>, kind: ResourceClass) -> u64 {
    ctx.device_resources()
        .budget()
        .stats()
        .by_class
        .get(&kind)
        .copied()
        .unwrap_or(0)
}
async fn drain(ctx: &RenderContext<'_>) {
    let (tx, rx) = flume::bounded(1);
    ctx.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap();
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn view_constants_fail_atomically_and_owner_cannot_bypass_budget() {
    let ctx = context().await;
    let first = StaticSceneRenderer::new(&ctx, Default::default());
    let baseline = first.consumer().stats().working_set_bytes;
    let mut view = StaticSceneView::try_new(&first, Default::default()).unwrap();
    let constants = view.constant_buffer_bytes();
    assert_eq!(
        first.consumer().stats().working_set_bytes,
        baseline + constants
    );
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: baseline + constants - 1,
                ..Default::default()
            },
        )
        .unwrap();
    let tight =
        StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer.clone()).unwrap();
    let before = ctx.device_resources().budget().stats().by_class;
    assert!(matches!(
        StaticSceneView::try_new(&tight, Default::default()),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(consumer.stats().working_set_bytes, baseline);
    assert_eq!(ctx.device_resources().budget().stats().by_class, before);
    assert_eq!(ctx.device_resources().budget().stats().reservations, 0);
    let second = StaticSceneRenderer::new(&ctx, Default::default());
    let output = target(&ctx);
    pixels(&ctx, &first, &mut view, &output, camera()).await;
    let stats = view.stats();
    let charge = first.consumer().stats();
    let mut commands = encoder(&ctx);
    assert!(matches!(
        second.encode(&mut view, &mut commands, &output, camera(), [0.; 4]),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::WrongDomain
        ))
    ));
    assert_eq!(view.stats(), stats);
    assert_eq!(first.consumer().stats(), charge);
    assert!(
        second
            .estimated_dynamic_upload_bytes(&view, None, None)
            .is_err()
    );
    assert!(
        second
            .set_studio_environment(&mut view, Some(StudioEnvironment::default()))
            .is_err()
    );
    let estimate = first
        .estimated_dynamic_upload_bytes(&view, None, None)
        .unwrap();
    assert_eq!(estimate, view.stats().dynamic_upload_bytes);
    let mut frame = FrameResourceBudget::new(FrameResourceLimits {
        upload_bytes: estimate - 1,
        ..Default::default()
    });
    assert_eq!(
        frame.reserve_dynamic_upload(estimate),
        Err(FrameResourceError::UploadBudgetExceeded)
    );
    assert_eq!(view.stats(), stats);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn oversized_dynamic_buffers_preserve_old_view_then_recover() {
    let ctx = context().await;
    let mut f = Fixture::new(1);
    let mut probe = StaticSceneRenderer::new(&ctx, Default::default());
    probe.update(&f.projection, &f.source).unwrap();
    let mut pv = StaticSceneView::new(&probe, Default::default());
    let out = target(&ctx);
    pixels(&ctx, &probe, &mut pv, &out, camera()).await;
    let limit = probe.consumer().stats().working_set_bytes + pv.stats().dynamic_upload_bytes + 128;
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: limit,
                ..Default::default()
            },
        )
        .unwrap();
    let mut renderer =
        StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer.clone()).unwrap();
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let output = target(&ctx);
    let prior = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let stats = view.stats();
    let charge = consumer.stats().working_set_bytes;
    let prototype = f.projection.draws[0].clone();
    for _ in 1..128 {
        let mut d = prototype.clone();
        d.id.component = ProjectedComponentId::Author(f.ids.generate());
        d.entity = ProjectedEntityId::Author(f.ids.generate());
        f.projection.draws.push(d);
    }
    renderer.update(&f.projection, &f.source).unwrap();
    let mut commands = encoder(&ctx);
    assert!(matches!(
        renderer.encode(&mut view, &mut commands, &output, camera(), [0.; 4]),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(view.stats(), stats);
    assert_eq!(consumer.stats().working_set_bytes, charge);
    f.projection.draws.truncate(1);
    renderer.update(&f.projection, &f.source).unwrap();
    let gizmo = GizmoMesh {
        vertices: vec![
            GizmoVertex {
                position: [1., 1.],
                color: [1.; 4]
            };
            300
        ],
    };
    let transforms = BTreeMap::new();
    let overlay = StaticEditorOverlay {
        transforms: &transforms,
        highlights: None,
        gizmo: Some(&gizmo),
    };
    let environment = StaticEnvironment::editor(math::Vec2::new(64., 64.), 1.);
    assert!(matches!(
        renderer.encode_with_editor_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &output,
                camera: camera(),
                clear: [0.; 4]
            },
            &environment,
            &overlay
        ),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(view.stats(), stats);
    assert_eq!(consumer.stats().working_set_bytes, charge);
    assert_eq!(ctx.device_resources().budget().stats().reservations, 0);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        prior
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn view_buffers_and_staging_retire_only_after_both_encoded_frames() {
    let ctx = context().await;
    let f = Fixture::new(1);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    drain(&ctx).await;
    let baseline = class(&ctx, ResourceClass::Instance);
    let upload_baseline = class(&ctx, ResourceClass::Upload);
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let constants = view.constant_buffer_bytes();
    let output = target(&ctx);
    let mut first = encoder(&ctx);
    renderer
        .encode(&mut view, &mut first, &output, camera(), [0.; 4])
        .unwrap();
    let bytes = view.stats().instance_bytes;
    let staging = view.stats().dynamic_upload_bytes;
    let mut pins_a = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins_a).unwrap();
    view.pin_frame(&mut pins_a).unwrap();
    view.release_targets();
    assert_eq!(
        class(&ctx, ResourceClass::Instance),
        baseline + constants + bytes
    );
    let mut second = encoder(&ctx);
    renderer
        .encode(&mut view, &mut second, &output, camera(), [0.; 4])
        .unwrap();
    let mut pins_b = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins_b).unwrap();
    view.pin_frame(&mut pins_b).unwrap();
    assert_eq!(
        class(&ctx, ResourceClass::Instance),
        baseline + constants + bytes * 2
    );
    assert_eq!(
        class(&ctx, ResourceClass::Upload),
        upload_baseline + staging * 2
    );
    let capture = copy(&ctx, &mut second, &output);
    drop(view);
    assert_eq!(
        class(&ctx, ResourceClass::Instance),
        baseline + constants + bytes * 2
    );
    ctx.device_resources()
        .submit_tracked(first.finish(), pins_a)
        .unwrap();
    ctx.device_resources()
        .submit_tracked(second.finish(), pins_b)
        .unwrap();
    near(at(&read(&ctx, capture).await, 32, 32), [255, 0, 0, 255]);
    assert_eq!(class(&ctx, ResourceClass::Instance), baseline);
    assert_eq!(class(&ctx, ResourceClass::Upload), upload_baseline);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn view_constants_fail_atomically_and_owner_cannot_bypass_budget_native() {
    pollster::block_on(view_constants_fail_atomically_and_owner_cannot_bypass_budget());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn oversized_dynamic_buffers_preserve_old_view_then_recover_native() {
    pollster::block_on(oversized_dynamic_buffers_preserve_old_view_then_recover());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn view_buffers_and_staging_retire_only_after_both_encoded_frames_native() {
    pollster::block_on(view_buffers_and_staging_retire_only_after_both_encoded_frames());
}
