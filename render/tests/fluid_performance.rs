//! Opt-in end-to-end measurements. Run serially, outside of other GPU tests.
//! Each frame waits for completion. The total is wall time, not a GPU timestamp.
#![cfg(not(target_arch = "wasm32"))]

use cell_3d::{
    asset::LocalId,
    display::QualityProfile,
    effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset},
};
use cell_graphics::paint_image::ExternalImageId;
use render::{
    RenderContext, UiMeshRenderer,
    core::{frame_resources::FrameResourceBudget, resource_budget::ResourceClass},
    effects::{EffectRenderInput, EffectRenderResources},
    fluid_scene::SceneFluidRenderer,
    three_d::*,
};
use std::{sync::Arc, time::Instant};

#[test]
#[ignore = "requires a dedicated GPU run; 600 timed frames per profile"]
fn water_frame_cost_and_retirement() {
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        println!("water GPU {:?}", adapter.get_info());
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        RenderContext::new(instance, device, queue, None, None)
    });
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut ui = UiMeshRenderer::new_with_format(&ctx, format);
    let target = ui
        .external_images_mut()
        .create_target(ExternalImageId::new(), 640, 360, format)
        .unwrap();
    let budget = ctx.device_resources().budget();
    let effect_bytes = || {
        budget
            .stats()
            .by_class
            .get(&ResourceClass::Effect)
            .copied()
            .unwrap_or(0)
    };
    let start_bytes = effect_bytes();
    let id = LocalId::new("water").unwrap();
    let camera = StaticCamera {
        view_projection: [
            [0.124, 0., 0., 0.],
            [0., 0., -0.1, 0.],
            [0., -0.22, 0., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0., 8., 0.],
        forward: [0., -1., 0.],
    };
    for profile in [
        QualityProfile::Low,
        QualityProfile::Balanced,
        QualityProfile::High,
    ] {
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_raster_quality(profile);
        let mut fluid = SceneFluidRenderer::default();
        let mut def = FluidPreset::Baffle.build();
        def.resolution = 256;
        def.tracer_count = 1024;
        let mut frame = EffectFrame::default();
        frame.fluid.push(FluidDraw {
            system: id.clone(),
            definition: Arc::new(def),
            local_to_world: EffectTransform::default().matrix(),
            local_wind: Default::default(),
            seed: 1,
            tint: [1.; 4],
            phase_ticks: 0.,
            cycle: 0,
        });
        let resources = EffectRenderResources::default();
        let mut total = Vec::new();
        let mut prep = Vec::new();
        let mut peak = 0;
        let mut upload = 0;
        for step in 1..=660 {
            frame.fluid[0].phase_ticks = (step * 2) as f64;
            let inputs = [EffectRenderInput {
                instance_id: 1,
                frame: &frame,
                resources: &resources,
            }];
            let mut allowance = FrameResourceBudget::default();
            let clock = Instant::now();
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            let before = allowance.upload_remaining();
            assert_eq!(
                fluid
                    .prepare(
                        &ctx,
                        &inputs,
                        camera,
                        &mut view,
                        &mut allowance,
                        &mut pins,
                        renderer.consumer()
                    )
                    .unwrap(),
                Some(true)
            );
            let prepared = clock.elapsed();
            upload = upload.max(before - allowance.upload_remaining());
            renderer
                .encode(
                    &mut view,
                    &mut encoder,
                    &target,
                    camera,
                    [0.03, 0.05, 0.07, 1.],
                )
                .unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            view.pin_frame(&mut pins).unwrap();
            fluid.mark_encoded(true);
            peak = peak.max(renderer.consumer().stats().working_set_bytes);
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            ctx.device()
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            fluid.presented();
            let elapsed = clock.elapsed();
            assert_eq!(fluid.field(1, &id).unwrap().stamp().step as usize, step);
            if step > 60 {
                total.push(elapsed.as_secs_f64() * 1000.);
                prep.push(prepared.as_secs_f64() * 1000.);
            }
        }
        prep.sort_unstable_by(f64::total_cmp);
        total.sort_unstable_by(f64::total_cmp);
        println!(
            "{profile:?} 640x360 600 frames prep_p50_ms={:.3} prep_p95_ms={:.3} total_p50_ms={:.3} total_p95_ms={:.3} upload_B={upload} consumer_peak_B={peak} {}",
            prep[299],
            prep[569],
            total[299],
            total[569],
            fluid.diagnostics(1, &id).unwrap()
        );
        drop(fluid);
        drop(view);
        assert_eq!(effect_bytes(), start_bytes);
        assert!(!ctx.device_resources().has_pending_frames());
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
