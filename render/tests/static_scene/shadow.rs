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
        id: ProjectedLightId::Author(f.projection.draws[0].id.component.clone()),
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
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a[3] > 200 && a[0] > b[0].saturating_add(20))
        .count()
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
        .chunks_exact(4)
        .zip(shadow.chunks_exact(4))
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
    f.projection.draws[1].geometry.model = mv;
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
