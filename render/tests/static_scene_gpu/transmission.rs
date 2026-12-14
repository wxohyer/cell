use super::*;

fn glass(roughness: f64, color: [f64; 3], profile: PbrTransmissionProfile) -> MaterialAsset {
    let mut extensions = PbrExtensions::NEUTRAL;
    extensions.ior = 1.;
    extensions.transmission.factor = 1.;
    extensions.transmission.profile = profile;
    extensions.volume = PbrVolume {
        attenuation_color: color,
        attenuation_distance: 1.,
    };
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [1.; 4],
            metallic: 0.,
            roughness,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions,
        },
        alpha: AlphaMode::Opaque,
        double_sided: true,
        textures: vec![],
    }
}
fn slab() -> (ModelAsset, Vec<u8>) {
    let (mut model, _) = triangle();
    let mut bytes = vec![];
    let mut positions = append(
        &mut bytes,
        ElementFormat::F32x3,
        [
            -0.8_f32, -0.8, 0., 0.8, -0.8, 0., 0., 0.8, 0., -0.8, -0.8, -0.4, 0.8, -0.8, -0.4, 0.,
            0.8, -0.4,
        ]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect(),
    );
    positions.count = 6;
    // Bounds describe the actual serialized f32 positions, including .8/.4 rounding.
    let mut bounds = Bounds {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };
    for encoded in bytes.as_chunks::<12>().0 {
        for axis in 0..3 {
            let value = f64::from(f32::from_le_bytes(
                encoded[axis * 4..axis * 4 + 4].try_into().unwrap(),
            ));
            bounds.min[axis] = bounds.min[axis].min(value);
            bounds.max[axis] = bounds.max[axis].max(value);
        }
    }
    let mut indices = append(
        &mut bytes,
        ElementFormat::U32,
        [0_u32, 1, 2, 3, 5, 4]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect(),
    );
    indices.count = 6;
    let primitive = &mut model.meshes[0].primitives[0];
    primitive.positions = positions;
    primitive.indices = indices;
    primitive.texcoords.clear();
    primitive.bounds = bounds;
    model.blocks = vec![DataBlock {
        role: "geometry".into(),
        blob: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
    }];
    (model, bytes)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn glass_screen_snapshot_absorption_and_restore() {
    let ctx = context().await;
    let camera = || StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., -1., 0.],
            [0., 0., 1., 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., -1.],
    };
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(2);
    let (model, bytes) = slab();
    fixture.source.models.insert(fixture.model, model);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    let background = version(&mut fixture.ids);
    let (model, bytes) = triangle();
    fixture.source.models.insert(background, model);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.8]);
    fixture.projection.draws[1].geometry = PrimitiveKey {
        model: background,
        primitive: local("primitive"),
    }
    .into();
    fixture.projection.draws[1].world = world([2.; 3], [0., 0., 0.1]);
    let white = fixture.add_material(unlit([1.; 4], AlphaMode::Opaque));
    fixture.projection.draws[1].material = Some(reference(white));
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        tone_mapping: false,
        ..Default::default()
    });
    let mut observations: Vec<[u8; 4]> = vec![];
    let mut index_matched_sharp = None;
    for (profile, color) in [
        (PbrTransmissionProfile::ThinSheet, [0.5; 3]),
        (PbrTransmissionProfile::Solid, [1.; 3]),
        (PbrTransmissionProfile::Solid, [0.5; 3]),
    ] {
        let key = fixture.add_material(glass(0., color, profile));
        fixture.projection.draws[0].material = Some(reference(key));
        renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap();
        let image = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
        observations.push(at(&image, 32, 32).try_into().unwrap());
        if profile == PbrTransmissionProfile::Solid && color == [1.; 3] {
            index_matched_sharp = Some(image);
        }
        assert!(view.graph_pass_names().contains(&"OpaqueSnapshot"));
        assert_eq!(view.stats().transmission_draw_calls, 2);
        assert_eq!(view.stats().transmission_mip_draw_calls, 6);
        assert!(view.stats().transmission_bytes > WIDTH as u64 * HEIGHT as u64 * 16);
    }
    near(&observations[0], [255, 255, 255, 255]);
    near(&observations[1], [255, 255, 255, 255]);
    assert!(
        (222..=228).contains(&observations[2][0]),
        "Beer thickness 0.4 at color .5: {observations:?}"
    );
    assert_eq!(
        observations[2][3], 255,
        "transmission retains opaque coverage"
    );
    for transform in [
        world([-1., 1., 1.], [0., 0., 0.8]),
        world([1., 1., -1.], [0., 0., 0.4]),
    ] {
        fixture.projection.draws[0].world = transform;
        renderer
            .update(&fixture.projection, &fixture.source)
            .unwrap();
        let mirrored = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
        near(at(&mirrored, 32, 32), observations[2]);
    }
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.8]);
    let matched_rough = fixture.add_material(glass(1., [1.; 3], PbrTransmissionProfile::Solid));
    fixture.projection.draws[0].material = Some(reference(matched_rough));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let matched_rough_image = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(
        matched_rough_image,
        index_matched_sharp.unwrap(),
        "IOR=1 must preserve the entire background at both roughness 0 and 1"
    );
    let mut refracting = glass(0., [1.; 3], PbrTransmissionProfile::Solid);
    if let MaterialModel::Pbr { extensions, .. } = &mut refracting.model {
        extensions.ior = 1.5;
    }
    let smooth = fixture.add_material(refracting.clone());
    fixture.projection.draws[0].material = Some(reference(smooth));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let smooth_image = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let smooth_center = at(&smooth_image, 32, 32);
    if let MaterialModel::Pbr { roughness, .. } = &mut refracting.model {
        *roughness = 1.;
    }
    let rough = fixture.add_material(refracting);
    fixture.projection.draws[0].material = Some(reference(rough));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let rough_image = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let rough_center = at(&rough_image, 32, 32);
    assert!(
        u16::from(rough_center[0]) + 5 < u16::from(smooth_center[0]),
        "roughness must actually blur the finite white background into its surrounding black at IOR=1.5: smooth={smooth_center:?} rough={rough_center:?}",
    );
    let mut limit_glass = glass(0., [0., 1., 0.5], PbrTransmissionProfile::Solid);
    if let MaterialModel::Pbr { extensions, .. } = &mut limit_glass.model {
        extensions.volume.attenuation_distance = f64::MAX;
    }
    let key = fixture.add_material(limit_glass);
    fixture.projection.draws[0].material = Some(reference(key));
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let limit_image = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    near(at(&limit_image, 32, 32), [0, 255, 255, 255]);
    view.set_shading(ShadingSettings::default());
    let _ = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_eq!(view.stats().transmission_bytes, 0);
    assert!(!view.graph_pass_names().contains(&"OpaqueSnapshot"));
    let mut limited = StaticSceneView::new(
        &renderer,
        StaticViewLimits {
            max_hdr_bytes: u64::from(WIDTH) * u64::from(HEIGHT) * 16,
            ..Default::default()
        },
    );
    // BaseColor succeeds in the same budget; enabling the extra graph must reject atomically.
    let before = pixels(&ctx, &renderer, &mut limited, &output, camera()).await;
    let stats = limited.stats();
    limited.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        tone_mapping: false,
        ..Default::default()
    });
    let mut commands = encoder(&ctx);
    assert!(matches!(
        renderer.encode(&mut limited, &mut commands, &output, camera(), [0.; 4]),
        Err(StaticRenderError::Budget("view transmission targets"))
    ));
    assert_eq!(limited.stats(), stats);
    assert_eq!(existing_pixels(&ctx, &output).await, before);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires an actual GPU; serialized with renderer acceptance"]
fn glass_screen_snapshot_absorption_and_restore_native() {
    pollster::block_on(glass_screen_snapshot_absorption_and_restore());
}

/// Exercise the same bounded limit constructor used by MaterialPreview, ModelPreview and
/// thumbnails at their real target sizes. Device leases/submission retention remain active.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn glass_preview_host_sizes_fit_complete_targets() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(2);
    let (model, bytes) = slab();
    fixture.source.models.insert(fixture.model, model);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    let background = version(&mut fixture.ids);
    let (model, bytes) = triangle();
    fixture.source.models.insert(background, model);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.projection.draws[0].world = world([1.; 3], [0., 0., 0.8]);
    fixture.projection.draws[1].geometry = PrimitiveKey {
        model: background,
        primitive: local("primitive"),
    }
    .into();
    fixture.projection.draws[1].world = world([2.; 3], [0., 0., 0.1]);
    let white = fixture.add_material(unlit([1.; 4], AlphaMode::Opaque));
    let glass = fixture.add_material(glass(0., [0.5; 3], PbrTransmissionProfile::Solid));
    fixture.projection.draws[0].material = Some(reference(glass));
    fixture.projection.draws[1].material = Some(reference(white));
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let camera = StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., -1., 0.],
            [0., 0., 1., 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., -1.],
    };
    let mut registry = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    for edge in [192, 512, 2048] {
        let output = registry
            .external_images_mut()
            .create_target(ExternalImageId::new(), edge, edge, FORMAT)
            .unwrap();
        let limits = StaticViewLimits::for_preview(edge, 1024 * 1024).unwrap();
        let mut view = StaticSceneView::try_new(&renderer, limits).unwrap();
        view.set_shading(ShadingSettings {
            mode: ShadingMode::Scene,
            tone_mapping: false,
            ..Default::default()
        });
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        let mut commands = encoder(&ctx);
        renderer
            .encode(&mut view, &mut commands, &output, camera, [0.; 4])
            .unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        view.pin_frame(&mut pins).unwrap();
        let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass-preview-center"),
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        commands.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: output.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: edge / 2,
                    y: edge / 2,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        ctx.device_resources()
            .submit_tracked(commands.finish(), pins)
            .unwrap();
        let observed = read(&ctx, readback).await;
        near(&observed[..4], [226, 226, 226, 255]);
        assert_eq!(view.stats().transmission_draw_calls, 2);
        assert!(view.stats().transmission_bytes > u64::from(edge) * u64::from(edge) * 16);
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!(
            "glass preview {edge}x{edge}: center={:?}, transmission bytes={}, depth cap={}, HDR cap={}",
            &observed[..4],
            view.stats().transmission_bytes,
            limits.max_depth_bytes,
            limits.max_hdr_bytes
        );
        let accepted = view.stats();
        let bigger = registry
            .external_images_mut()
            .create_target(ExternalImageId::new(), edge + 1, edge + 1, FORMAT)
            .unwrap();
        let mut rejected = encoder(&ctx);
        assert!(matches!(
            renderer.encode(&mut view, &mut rejected, &bigger, camera, [0.; 4]),
            Err(StaticRenderError::Budget("view depth"))
        ));
        assert_eq!(view.stats(), accepted);
        let mut insufficient = StaticSceneView::try_new(
            &renderer,
            StaticViewLimits {
                max_hdr_bytes: u64::from(edge) * u64::from(edge) * 8,
                ..limits
            },
        )
        .unwrap();
        insufficient.set_shading(ShadingSettings {
            mode: ShadingMode::Scene,
            tone_mapping: false,
            ..Default::default()
        });
        assert!(matches!(
            renderer.encode(&mut insufficient, &mut rejected, &output, camera, [0.; 4]),
            Err(StaticRenderError::Budget("view transmission targets"))
        ));
        assert_eq!(insufficient.stats(), StaticViewStats::default());
    }
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires an actual GPU; serialized with native preview acceptance"]
fn glass_preview_host_sizes_fit_complete_targets_native() {
    pollster::block_on(glass_preview_host_sizes_fit_complete_targets());
}

// A single shared background allocation must not cause Balanced water to
// generate or read the glass pass's extra mip levels, even after a tier switch.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn water_and_glass_use_independent_snapshot_quality() {
    use cell_3d::{
        display::QualityProfile::{Balanced, High, Low},
        effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset},
    };
    use render::{
        core::frame_resources::FrameResourceBudget,
        effects::{EffectRenderInput, EffectRenderResources},
        fluid_scene::SceneFluidRenderer,
    };
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut fixture = Fixture::new(1);
    let material = fixture.add_material(glass(0.3, [1.; 3], PbrTransmissionProfile::ThinSheet));
    fixture.projection.draws[0].material = Some(reference(material));
    fixture.projection.draws[0].world = Affine3d::from_scale_rotation_translation(
        [3.; 3],
        [
            -std::f64::consts::FRAC_1_SQRT_2,
            0.,
            0.,
            std::f64::consts::FRAC_1_SQRT_2,
        ],
        [0., 1.2, 0.],
    );
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    renderer
        .update(&fixture.projection, &fixture.source)
        .unwrap();
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        tone_mapping: false,
        ..Default::default()
    });
    let camera = StaticCamera {
        view_projection: [
            [0.2, 0., 0., 0.],
            [0., 0., -0.1, 0.],
            [0., -0.2, 0., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0., 8., 0.],
        forward: [0., -1., 0.],
    };
    let mut fluid = SceneFluidRenderer::default();
    let mut frame = EffectFrame::default();
    frame.fluid.push(FluidDraw {
        system: local("water"),
        definition: Arc::new(FluidPreset::Still.build()),
        local_to_world: EffectTransform::default().matrix(),
        local_wind: Default::default(),
        seed: 0,
        tint: [1.; 4],
        phase_ticks: 0.,
        cycle: 0,
    });
    let resources = EffectRenderResources::default();
    for (profile, mips) in [(High, 12), (Balanced, 6), (Low, 6), (Balanced, 6)] {
        view.set_raster_quality(profile);
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let inputs = [EffectRenderInput {
            instance_id: 1,
            frame: &frame,
            resources: &resources,
        }];
        assert_eq!(
            fluid
                .prepare(
                    &ctx,
                    &inputs,
                    camera,
                    &mut view,
                    &mut FrameResourceBudget::default(),
                    &mut pins,
                    renderer.consumer()
                )
                .unwrap(),
            Some(true)
        );
        let mut commands = encoder(&ctx);
        renderer
            .encode(&mut view, &mut commands, &output, camera, [0.; 4])
            .unwrap();
        assert_eq!(view.stats().transmission_draw_calls, 2);
        assert_eq!(
            view.stats().transmission_mip_draw_calls,
            mips,
            "{profile:?}"
        );
        renderer.pin_frame(&mut pins).unwrap();
        view.pin_frame(&mut pins).unwrap();
        let image = copy(&ctx, &mut commands, &output);
        ctx.device_resources()
            .submit_tracked(commands.finish(), pins)
            .unwrap();
        let bytes = read(&ctx, image).await;
        assert!(at(&bytes, 16, 32)[2] > 0);
    }
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires an actual GPU; serialized with renderer acceptance"]
fn water_and_glass_use_independent_snapshot_quality_native() {
    pollster::block_on(water_and_glass_use_independent_snapshot_quality());
}
