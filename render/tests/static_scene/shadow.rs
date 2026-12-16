use super::*;
fn fixture() -> Fixture {
    let mut f = Fixture::new(2);
    let material = f.add_material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.8, 0.8, 0.8, 1.],
            metallic: 0.,
            roughness: 1.,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: true,
        textures: vec![],
    });
    f.projection.draws[0].material = Some(reference(material));
    f.projection.draws[0].receive_shadows = true;
    f.projection.draws[1].material = Some(reference(material));
    f.projection.draws[1].cast_shadows = true;
    f.projection.draws[1].world = world([0.3; 3], [-0.25, 0., 0.75]);
    f.projection.lights.push(ProjectedLight {
        id: ProjectedLightId::Author(f.projection.draws[0].id.component),
        light: cell_3d::light::PunctualLight::Directional {
            color_linear: [1.; 3],
            illuminance_lux: 3.,
        },
        world: Affine3d::from_scale_rotation_translation(
            [1.; 3],
            [0., -0.31622776601683794, 0., 0.9486832980505138],
            [0.; 3],
        ),
    });
    f
}
fn shadow_settings() -> DirectionalShadowSettings {
    DirectionalShadowSettings {
        resolution: 256,
        ..Default::default()
    }
}
fn lit(view: &mut StaticSceneView) {
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 1.,
        tone_mapping: false,
    });
}
fn darkened(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a[3] > 200 && a[0] > b[0].saturating_add(20))
        .count()
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn spot_cone_faces_receiver_and_turns_off_when_reversed() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    f.projection.lights.clear();
    f.projection.lights.push(ProjectedLight {
        id: ProjectedLightId::Author(f.projection.draws[0].id.component),
        light: cell_3d::light::PunctualLight::Spot {
            color_linear: [1.; 3],
            intensity_candela: 8.,
            range_meters: Some(4.),
            inner_cone_angle_rad: 15.0_f64.to_radians(),
            outer_cone_angle_rad: 25.0_f64.to_radians(),
        },
        world: world([1.; 3], [0., 0., 0.9]),
    });
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    lit(&mut view);
    let output = target(&ctx);
    let facing = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    f.projection.lights[0].world =
        Affine3d::from_scale_rotation_translation([1.; 3], [0., 1., 0., 0.], [0., 0., 0.9]);
    renderer.update(&f.projection, &f.source).unwrap();
    let reversed = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let difference = darkened(&facing, &reversed);
    assert!(difference > 10, "Spot must illuminate only inside the cone");
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn spot_cone_faces_receiver_and_turns_off_when_reversed_native() {
    pollster::block_on(spot_cone_faces_receiver_and_turns_off_when_reversed());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn area_emitter_is_one_sided_and_changes_actual_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    f.projection.lights.clear();
    f.projection.area_lights.push(ProjectedAreaLight {
        component: f.projection.draws[0].id.component,
        entity: f.projection.draws[0].entity,
        light: cell_3d::light::AreaLight {
            color_linear: [1.; 3],
            luminous_flux_lm: 24.,
            width_meters: 1.,
            height_meters: 1.,
        },
        world: world([1.; 3], [0., 0., 0.9]),
    });
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    lit(&mut view);
    let output = target(&ctx);
    let facing = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    f.projection.area_lights[0].world =
        Affine3d::from_scale_rotation_translation([1.; 3], [0., 1., 0., 0.], [0., 0., 0.9]);
    renderer.update(&f.projection, &f.source).unwrap();
    let reversed = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert!(
        darkened(&facing, &reversed) > 10,
        "Area must illuminate only its front hemisphere"
    );
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn area_emitter_is_one_sided_and_changes_actual_pixels_native() {
    pollster::block_on(area_emitter_is_one_sided_and_changes_actual_pixels());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn transient_light_candidate_changes_pixels_without_replacing_scene_resources() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let f = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let generation = renderer.stats().update_generation;
    let mut view = StaticSceneView::new(&renderer, Default::default());
    lit(&mut view);
    let output = target(&ctx);
    let accepted = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let mut candidate = f.projection.lights.clone();
    candidate[0].light = cell_3d::light::PunctualLight::Directional {
        color_linear: [1.; 3],
        illuminance_lux: 0.,
    };
    view.set_transient_lights(Some(candidate)).unwrap();
    let draft = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert!(darkened(&accepted, &draft) > 10);
    assert_eq!(renderer.stats().update_generation, generation);
    view.set_transient_lights(None).unwrap();
    let restored = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(restored, accepted);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn transient_light_candidate_changes_pixels_without_replacing_scene_resources_native() {
    pollster::block_on(
        transient_light_candidate_changes_pixels_without_replacing_scene_resources(),
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn directional_shadow_visible_cast_receive_and_budget_switch() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    lit(&mut view);
    let output = target(&ctx);
    let plain = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    view.set_directional_shadows(Some(shadow_settings()))
        .unwrap();
    let shadow = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(
        view.shadow_status(),
        DirectionalShadowStatus::Active { resolution: 256 }
    );
    assert!(view.graph_pass_names().contains(&"ShadowDepth"));
    assert!(
        darkened(&plain, &shadow) > 25,
        "visible shaded receiver pixels: {}",
        darkened(&plain, &shadow)
    );
    f.projection.draws[1].cast_shadows = false;
    renderer.update(&f.projection, &f.source).unwrap();
    let no_cast = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(no_cast, plain);
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::NoCasters);
    f.projection.draws[1].cast_shadows = true;
    f.projection.draws[0].receive_shadows = false;
    renderer.update(&f.projection, &f.source).unwrap();
    let no_receive = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(no_receive, plain);
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::NoReceivers);
    f.projection.draws[0].receive_shadows = true;
    renderer.update(&f.projection, &f.source).unwrap();
    view.set_directional_shadows(Some(DirectionalShadowSettings {
        max_map_bytes: 1,
        ..shadow_settings()
    }))
    .unwrap();
    let rejected = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(rejected, plain);
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::Budget);
    assert!(!view.graph_pass_names().contains(&"ShadowDepth"));
    view.set_directional_shadows(Some(DirectionalShadowSettings {
        max_bounds_work: 1,
        ..shadow_settings()
    }))
    .unwrap();
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        plain
    );
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::BoundsBudget);
    view.set_directional_shadows(Some(shadow_settings()))
        .unwrap();
    let again = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(again, shadow);
    let enabled = ctx.device_resources().budget().stats().by_class[&ResourceClass::ViewTarget];
    view.set_directional_shadows(None).unwrap();
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        plain
    );
    let disabled = ctx.device_resources().budget().stats().by_class[&ResourceClass::ViewTarget];
    assert!(enabled - disabled >= 256 * 256 * 4);
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::Disabled);
    validation(scope).await;
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn shadow_mask_skin_and_two_views_keep_independent_results() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut a = StaticSceneView::new(&renderer, Default::default());
    let mut b = StaticSceneView::new(&renderer, Default::default());
    lit(&mut a);
    lit(&mut b);
    a.set_directional_shadows(Some(shadow_settings())).unwrap();
    let ta = target(&ctx);
    let tb = target(&ctx);
    let shadow = pixels(&ctx, &renderer, &mut a, &ta, camera()).await;
    let plain = pixels(&ctx, &renderer, &mut b, &tb, camera()).await;
    let mut rebased = camera();
    rebased.origin[0] = 0.25;
    rebased.view_projection[3][0] = 0.25;
    let equivalent = pixels(&ctx, &renderer, &mut a, &ta, rebased).await;
    let changed = equivalent
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadow.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 4))
        .count();
    assert!(
        changed <= 2,
        "camera-origin rebasing moved the world-anchored shadow across {changed} pixels"
    );

    assert!(darkened(&plain, &shadow) > 25);
    assert_eq!(pixels(&ctx, &renderer, &mut a, &ta, camera()).await, shadow);
    b.set_directional_shadows(Some(DirectionalShadowSettings {
        resolution: 128,
        ..shadow_settings()
    }))
    .unwrap();
    let mut other_camera = camera();
    other_camera.origin[0] = 0.25;
    let other = pixels(&ctx, &renderer, &mut b, &tb, other_camera).await;
    assert_ne!(other, shadow);
    assert_eq!(pixels(&ctx, &renderer, &mut a, &ta, camera()).await, shadow);
    let mut cutout = unlit([1.; 4], AlphaMode::Mask { cutoff: 0.5 });
    cutout.textures.push(binding(f.texture));
    f.replace_texture([255, 255, 255, 0].repeat(4).try_into().unwrap());
    let masked = f.add_material(cutout);
    f.projection.draws[1].material = Some(reference(masked));
    renderer.update(&f.projection, &f.source).unwrap();
    let hole = pixels(&ctx, &renderer, &mut a, &ta, camera()).await;
    assert_eq!(hole, plain, "alpha-cutout caster must leave no shadow");
    // Use the existing two-joint fixture: shifting both mesh-local joints moves its shadow.
    let (model, bytes, mut pose) = skinned_triangle();
    let mv = version(&mut f.ids);
    f.source.models.insert(mv, model);
    f.source.blocks.insert(BlobId::for_bytes(&bytes), bytes);
    f.projection.draws[1].geometry.model_mut().unwrap().model = mv;
    f.projection.draws[1].material = f.projection.draws[0].material;
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    f.projection.draws[1].skin_palette = Some(vec![identity, identity]);
    renderer.update(&f.projection, &f.source).unwrap();
    let rest = pixels(&ctx, &renderer, &mut a, &ta, camera()).await;
    pose[3] = [1., 0., 0., 1.];
    f.projection.draws[1].skin_palette = Some(vec![pose, pose]);
    renderer.update(&f.projection, &f.source).unwrap();
    let moved = pixels(&ctx, &renderer, &mut a, &ta, camera()).await;
    assert_ne!(rest, moved, "skin deformation must also move the shadow");
    assert!(darkened(&plain, &rest) > 10);
    assert!(darkened(&plain, &moved) > 10);
    f.projection.lights[0].light = cell_3d::light::PunctualLight::Point {
        color_linear: [1.; 3],
        intensity_candela: 1.,
        range_meters: None,
    };
    renderer.update(&f.projection, &f.source).unwrap();
    pixels(&ctx, &renderer, &mut a, &ta, camera()).await;
    assert_eq!(
        a.shadow_status(),
        DirectionalShadowStatus::NoDirectionalLight
    );
    assert!(!a.graph_pass_names().contains(&"ShadowDepth"));
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn directional_shadow_visible_cast_receive_and_budget_switch_native() {
    pollster::block_on(directional_shadow_visible_cast_receive_and_budget_switch());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shadow_mask_skin_and_two_views_keep_independent_results_native() {
    pollster::block_on(shadow_mask_skin_and_two_views_keep_independent_results());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn shadow_upload_budget_failure_preserves_base_frame_and_rolls_back_map() {
    let ctx = context().await;
    let f = fixture();
    let output = target(&ctx);
    let mut probe = StaticSceneRenderer::new(&ctx, Default::default());
    probe.update(&f.projection, &f.source).unwrap();
    let mut pv = StaticSceneView::new(&probe, Default::default());
    lit(&mut pv);
    let plain = pixels(&ctx, &probe, &mut pv, &output, camera()).await;
    let base = probe.consumer().stats().working_set_bytes;
    pv.set_directional_shadows(Some(shadow_settings())).unwrap();
    pixels(&ctx, &probe, &mut pv, &output, camera()).await;
    let map_and_uniforms = pv.stats().shadow_bytes;
    assert!(map_and_uniforms > 256 * 256 * 4);
    assert!(pv.stats().shadow_upload_bytes > 0);
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: base + map_and_uniforms + pv.stats().dynamic_upload_bytes,
                ..Default::default()
            },
        )
        .unwrap();
    let mut renderer =
        StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer.clone()).unwrap();
    renderer.update(&f.projection, &f.source).unwrap();
    let mut v = StaticSceneView::new(&renderer, Default::default());
    lit(&mut v);
    pixels(&ctx, &renderer, &mut v, &output, camera()).await;
    let before = ctx.device_resources().budget().stats().by_class;
    let logical = consumer.stats().working_set_bytes;
    v.set_directional_shadows(Some(shadow_settings())).unwrap();
    assert_eq!(
        pixels(&ctx, &renderer, &mut v, &output, camera()).await,
        plain
    );
    assert_eq!(v.shadow_status(), DirectionalShadowStatus::Budget);
    assert_eq!(v.stats().shadow_bytes, 0);
    assert_eq!(consumer.stats().working_set_bytes, logical);
    assert_eq!(
        ctx.device_resources().budget().stats().by_class[&ResourceClass::ViewTarget],
        before[&ResourceClass::ViewTarget]
    );
    assert_eq!(ctx.device_resources().budget().stats().reservations, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shadow_upload_budget_failure_preserves_base_frame_and_rolls_back_map_native() {
    pollster::block_on(shadow_upload_budget_failure_preserves_base_frame_and_rolls_back_map());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn section_clipped_caster_leaves_no_shadow() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    lit(&mut view);
    let output = target(&ctx);
    let unshadowed = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    view.set_directional_shadows(Some(shadow_settings()))
        .unwrap();
    let original = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert!(darkened(&unshadowed, &original) > 25);
    let caster = &mut f.projection.draws[1];
    caster.section_plane = Some(cell_3d::projection::ProjectedSectionPlane {
        owner: caster.entity,
        plane: [1., 0., 0., -10.],
    });
    renderer.update(&f.projection, &f.source).unwrap();
    let cut = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(
        view.shadow_status(),
        DirectionalShadowStatus::Active { resolution: 256 }
    );
    assert!(
        view.stats().shadow_draw_calls > 0,
        "the actual shadow pipeline must execute section clipping"
    );
    f.projection.draws.remove(1);
    renderer.update(&f.projection, &f.source).unwrap();
    let absent = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(
        cut, absent,
        "a fully section-clipped caster must leave neither color, depth nor shadow"
    );
    assert_ne!(original, absent);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn section_clipped_caster_leaves_no_shadow_native() {
    pollster::block_on(section_clipped_caster_leaves_no_shadow());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn mapped_upload_reuses_capacity_across_instance_changes_and_grows_safely() {
    use render::core::frame_resources::FrameResourceBudget;
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut f = Fixture::new(32);
        let draws = f.projection.draws.clone();
        let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
        let mut view = StaticSceneView::new(&renderer, Default::default());
        let output = target(&ctx);
        // The current camera and two instances fit 8 KiB. 32 require 16 KiB.
        for (count, reused) in [(1, false), (2, true), (1, true), (32, false), (2, true)] {
            f.projection.draws = draws[..count].to_vec();
            renderer.update(&f.projection, &f.source).unwrap();
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let mut commands = encoder(&ctx);
            let mut budget = FrameResourceBudget::new(Default::default());
            renderer
                .encode_batched_model(
                    &mut view,
                    &mut commands,
                    StaticSceneFrame {
                        target: &output,
                        camera: camera(),
                        clear: [0.; 4],
                    },
                    &f.source,
                    &mut budget,
                    &mut pins,
                )
                .unwrap();
            let stats = view.stats();
            assert_eq!(stats.reused_frame_upload, reused, "count {count}");
            assert_eq!(
                stats.dynamic_upload_bytes,
                stats.camera_upload_bytes + 112 * count as u64
            );
            let buffer = copy(&ctx, &mut commands, &output);
            ctx.device_resources()
                .submit_tracked(commands.finish(), pins)
                .unwrap();
            let result = read(&ctx, buffer).await;
            assert_eq!(at(&result, 32, 32), [255, 0, 0, 255]);
        }
        validation(scope).await;
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn rigid_model_pages_preserve_pixels_and_reuse_geometry_across_poses() {
    use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut f = fixture();
    // Distinct primitive keys force separate conventional draws, even with identical content.
    let second = version(&mut f.ids);
    f.source
        .models
        .insert(second, f.source.models[&f.model].clone());
    f.projection.draws[1].geometry.model_mut().unwrap().model = second;
    f.projection.unique_primitives = 2;
    f.projection.draws[0].cast_shadows = true;
    let (geometry, _) = f.verified_inputs();
    for draw in &f.projection.draws {
        let key = draw.geometry.model().unwrap().clone();
        f.source.verified_primitives.insert(key, geometry.clone());
    }
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let mut reference_view = StaticSceneView::new(&renderer, Default::default());
    let mut view = StaticSceneView::new(&renderer, Default::default());
    for v in [&mut reference_view, &mut view] {
        lit(v);
        v.set_directional_shadows(Some(shadow_settings())).unwrap();
    }
    let output = target(&ctx);
    let other = f.add_material(MaterialAsset {
        double_sided: true,
        ..unlit([0., 1., 0., 1.], AlphaMode::Opaque)
    });
    let cutout = f.add_material(unlit([1., 0., 0., 0.], AlphaMode::Mask { cutoff: 0.5 }));
    let tinted = f.add_material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.1, 0.7, 0.2, 1.],
            metallic: 0.6,
            roughness: 0.3,
            emissive: [0.15, 0., 0.],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: true,
        textures: vec![],
    });
    let mut before_tint = None;
    for step in 0..8 {
        if step == 2 {
            f.projection.draws[1].world = world([0.4; 3], [0.2, 0., 0.75]);
        }
        if step == 3 || step == 4 {
            for v in [&mut reference_view, &mut view] {
                v.set_directional_shadows((step == 4).then(shadow_settings))
                    .unwrap();
            }
        }
        if step == 5 {
            f.projection.draws[0].material = Some(reference(tinted));
        }
        if step == 6 {
            f.projection.draws[1].material = Some(reference(other));
        }
        if step == 7 {
            f.projection.draws[1].material = Some(reference(cutout));
        }
        renderer.update(&f.projection, &f.source).unwrap();
        let expected = pixels(&ctx, &renderer, &mut reference_view, &output, camera()).await;
        assert_eq!(reference_view.stats().draw_calls, 2);
        let mut budget = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: if matches!(step, 1 | 5 | 6) { 32768 } else { 0 },
            ..Default::default()
        });
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut commands = encoder(&ctx);
        renderer
            .encode_batched_model(
                &mut view,
                &mut commands,
                StaticSceneFrame {
                    target: &output,
                    camera: camera(),
                    clear: [0.; 4],
                },
                &f.source,
                &mut budget,
                &mut pins,
            )
            .unwrap();
        // The preceding readback drains submitted work. Only a completed
        // mapping, never an in-flight encoder, can supply the next upload.
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(view.stats().reused_frame_upload, step > 0, "step {step}");
        let stats = view.stats();
        assert_eq!(
            stats.rigid_bundle_hits,
            usize::from(step == 2),
            "step {step}"
        );
        assert_eq!(
            stats.rigid_bundle_builds,
            usize::from(matches!(step, 1 | 3..=6)),
            "step {step}"
        );
        assert_eq!(view.stats().rigid_geometry_bytes > 0, matches!(step, 1..=6));
        assert_eq!(
            view.stats().rigid_upload_bytes,
            budget.stats().cpu_prepared_bytes
        );
        let buffer = copy(&ctx, &mut commands, &output);
        ctx.device_resources()
            .submit_tracked(commands.finish(), pins)
            .unwrap();
        let actual = read(&ctx, buffer).await;
        assert!(actual == expected, "pixel mismatch at step {step}");
        if step == 4 {
            before_tint = Some(actual);
        } else if step == 5 {
            assert!(
                before_tint.as_ref().unwrap() != &actual,
                "tint must be visible"
            );
        }
        assert_eq!(view.stats().triangles, reference_view.stats().triangles);
        assert_eq!(
            view.stats().draw_calls,
            if matches!(step, 1..=4) { 1 } else { 2 }
        );
        assert_eq!(
            view.stats().shadow_draw_calls,
            match step {
                3 => 0,
                1..=6 => 1,
                _ => 2,
            }
        );
        assert_eq!(
            budget.stats().cpu_prepared_bytes > 0,
            matches!(step, 1 | 5 | 6)
        );
    }
    // An abandoned command buffer never delivers its map callback. Its
    // slot must not be published as writable on the next encode.
    #[cfg(not(target_arch = "wasm32"))]
    for expected_reuse in [true, false] {
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut commands = encoder(&ctx);
        let mut budget = FrameResourceBudget::new(Default::default());
        renderer
            .encode_batched_model(
                &mut view,
                &mut commands,
                StaticSceneFrame {
                    target: &output,
                    camera: camera(),
                    clear: [0.; 4],
                },
                &f.source,
                &mut budget,
                &mut pins,
            )
            .unwrap();
        assert_eq!(view.stats().reused_frame_upload, expected_reuse);
        drop(commands.finish());
    }
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn rigid_model_pages_preserve_pixels_and_reuse_geometry_across_poses_native() {
    pollster::block_on(rigid_model_pages_preserve_pixels_and_reuse_geometry_across_poses());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn rigid_pose_changes_only_accepted_transforms_and_rejects_partial_updates() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let f = Fixture::new(2);
    let mut model = ModelProjection {
        model: f.model,
        model_nodes: 2,
        bounds: None,
        draws: f
            .projection
            .draws
            .iter()
            .enumerate()
            .map(|(i, d)| ProjectedModelPrimitive {
                node: local(if i == 0 { "first" } else { "second" }),
                geometry: d.geometry.model().unwrap().clone(),
                material: d.material,
                skin_palette: None,
                world: world([0.4; 3], [i as f64 - 0.5, 0., 0.5]),
            })
            .collect(),
    };
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update_model(&model, &f.source).unwrap();
    let generation = renderer.stats().update_generation;
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let output = target(&ctx);
    let original = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    model.draws[0].world = world([0.35; 3], [0., 0., 0.5]);
    let apply = |renderer: &mut StaticSceneRenderer, model: &ModelProjection| {
        renderer
            .try_update_rigid_model_transforms(std::slice::from_ref(model))
            .unwrap()
    };
    for case in 0..4 {
        let mut invalid = model.clone();
        let last = &mut invalid.draws[1];
        match case {
            0 => last.world = world([0.; 3], [0.; 3]),
            1 => last.material = None,
            2 => last.node = local("replacement"),
            _ => last.skin_palette = Some(Vec::new()),
        }
        assert!(!apply(&mut renderer, &invalid));
        assert!(
            original == pixels(&ctx, &renderer, &mut view, &output, camera()).await,
            "partial mutation in case {case}"
        );
    }
    assert!(apply(&mut renderer, &model));
    assert_eq!(renderer.stats().update_generation, generation);
    let moved = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert!(original != moved);
    renderer.update_model(&model, &f.source).unwrap();
    assert!(moved == pixels(&ctx, &renderer, &mut view, &output, camera()).await);
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn rigid_pose_changes_only_accepted_transforms_and_rejects_partial_updates_native() {
    pollster::block_on(rigid_pose_changes_only_accepted_transforms_and_rejects_partial_updates());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn studio_floor_shadow() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let output = target(&ctx);
    let mut f = fixture();
    f.projection.lights.clear();
    f.projection.draws.remove(0);
    // A floating horizontal triangle viewed from above. Its projection lies
    // beyond the fitted shadow far plane. No floor geometry or scene light.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    f.projection.draws[0].world = Affine3d::from_scale_rotation_translation(
        [0.5; 3],
        [-half, 0., 0., half],
        [0.35, 0.95, 0.2],
    );
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&f.projection, &f.source).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let camera = StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 0., -0.2, 0.],
            [0., -1., 0., 0.],
            [0., 0., 0.25, 1.],
        ],
        origin: [0.; 3],
        forward: [0., -1., 0.],
    };
    let env = StaticEnvironment {
        grid: false,
        sky: false,
        studio_shadows: true,
        ..StaticEnvironment::editor(math::Vec2::new(WIDTH as f32, HEIGHT as f32), 2.)
    };
    let estimate = renderer
        .estimated_dynamic_upload_bytes(&view, Some(&env), None)
        .unwrap();
    let encode = |renderer: &StaticSceneRenderer, view: &mut StaticSceneView, enabled| {
        let mut commands = encoder(&ctx);
        let settings = StaticEnvironment {
            studio_shadows: enabled,
            ..env
        };
        renderer
            .encode_with_environment(view, &mut commands, &output, camera, [0.; 4], &settings)
            .unwrap();
        let buffer = copy(&ctx, &mut commands, &output);
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        view.pin_frame(&mut pins).unwrap();
        ctx.device_resources()
            .submit_tracked(commands.finish(), pins)
            .unwrap();
        buffer
    };
    let plain = read(&ctx, encode(&renderer, &mut view, false)).await;
    let shadow = read(&ctx, encode(&renderer, &mut view, true)).await;
    assert_eq!(view.stats().shadow_draw_calls, 1);
    assert!(view.stats().shadow_upload_bytes > 0);
    assert!(estimate >= view.stats().shadow_upload_bytes + view.stats().dynamic_upload_bytes);
    assert_eq!(view.shadow_status(), DirectionalShadowStatus::Disabled);
    assert_eq!(at(&plain, 28, 33)[3], 0);
    assert!((120..=160).contains(&at(&shadow, 28, 33)[3]));
    let mut opaque = 0;
    for (before, after) in plain.chunks_exact(4).zip(shadow.chunks_exact(4)) {
        if before[3] == 255 {
            assert_eq!(before, after, "the reference model must retain its shading");
            opaque += 1;
        }
    }
    assert!(opaque > 250);
    assert_eq!(at(&shadow, 1, 1)[3], 0);
    assert!(
        shadow.chunks_exact(4).any(|p| (2..120).contains(&p[3])),
        "soft edge"
    );
    assert_eq!(read(&ctx, encode(&renderer, &mut view, false)).await, plain);
    assert_eq!(view.stats().shadow_bytes, 0);
    f.projection.draws[0].cast_shadows = false;
    renderer.update(&f.projection, &f.source).unwrap();
    assert_eq!(read(&ctx, encode(&renderer, &mut view, true)).await, plain);
    assert!(!view.graph_pass_names().contains(&"ShadowDepth"));
    validation(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn studio_floor_shadow_native() {
    pollster::block_on(studio_floor_shadow());
}
