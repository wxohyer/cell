use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "actual raster geometry and HDR IBL; exclusive queue and fresh CELL_SHEEN_RASTER_DRAW_OUTPUT"]
fn cloth_direct_and_studio_draws_preserve_geometry_and_restore_disabled_pixels() {
    pollster::block_on(async {
        let out =
            std::path::PathBuf::from(std::env::var_os("CELL_SHEEN_RASTER_DRAW_OUTPUT").unwrap());
        assert!(out.starts_with("/Volumes/App/codex"));
        std::fs::create_dir(&out).unwrap();
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut f = Fixture::new(1);
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let output = target(&ctx);
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            exposure: 1.,
            tone_mapping: false,
        });
        let mut camera = camera();
        camera.forward = [0., 0., -1.];
        let material = |weight| MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0., 0., 0., 1.],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: PbrExtensions {
                    ior: 1.,
                    specular_weight: 0.,
                    sheen: PbrSheen {
                        weight,
                        roughness: 0.6,
                        tint: [0.2, 0.4, 0.8],
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let inactive = f.add_material(material(0.));
        let active = f.add_material(material(1.));
        for studio in [false, true] {
            renderer
                .set_studio_environment(
                    &mut view,
                    if studio {
                        Some(StudioEnvironment::default())
                    } else {
                        None
                    },
                )
                .unwrap();
            f.projection.draws[0].material = Some(reference(inactive));
            renderer.update(&f.projection, &f.source).unwrap();
            let before = pixels(&ctx, &renderer, &mut view, &output, camera).await;
            assert_eq!(at(&before, 32, 32), [0, 0, 0, 255]);
            f.projection.draws[0].material = Some(reference(active));
            renderer.update(&f.projection, &f.source).unwrap();
            assert_eq!(renderer.stats().geometry_upload_bytes, 0);
            let after = pixels(&ctx, &renderer, &mut view, &output, camera).await;
            let center = at(&after, 32, 32);
            image::save_buffer(
                out.join(format!("studio-{studio}.png")),
                &after,
                WIDTH,
                HEIGHT,
                image::ColorType::Rgba8,
            )
            .unwrap();
            std::fs::write(
                out.join(format!("studio-{studio}.txt")),
                format!("center={center:?}\ngeometry_upload_bytes=0\n"),
            )
            .unwrap();
            assert!(
                center[0] > 0 && center[1] > center[0] && center[2] > center[1],
                "studio={studio} center={center:?}"
            );
            f.projection.draws[0].material = Some(reference(inactive));
            renderer.update(&f.projection, &f.source).unwrap();
            let restored = pixels(&ctx, &renderer, &mut view, &output, camera).await;
            assert_eq!(restored, before);
        }
        validation(scope).await;
    });
}
