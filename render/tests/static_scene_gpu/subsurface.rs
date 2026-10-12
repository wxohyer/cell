use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "actual raster SSS material readback; coordinate the GPU queue"]
fn subsurface_raster_material_changes_angular_diffuse_and_restores_neutral() {
    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut fixture = Fixture::new(1);
        let material = |weight| MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.9, 0.6, 0.3, 1.],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: PbrExtensions {
                    subsurface: PbrSubsurface {
                        weight,
                        radius: [2., 0.5, 0.1],
                        scale: 1.,
                        anisotropy: 0.2,
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
        let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        let output = target(&ctx);
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            tone_mapping: false,
            ..Default::default()
        });
        let mut captures = vec![];
        for weight in [0., 1., 0.] {
            let key = fixture.add_material(material(weight));
            fixture.projection.draws[0].material = Some(reference(key));
            renderer
                .update(&fixture.projection, &fixture.source)
                .unwrap();
            captures.push(pixels(&ctx, &renderer, &mut view, &output, camera()).await);
        }
        assert_eq!(
            captures[0], captures[2],
            "turning SSS off restores the same physical base"
        );
        let changed = captures[0]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(captures[1].as_chunks::<4>().0.iter())
            .filter(|(a, b)| a[3] == 255 && b[3] == 255 && (0..3).any(|i| a[i].abs_diff(b[i]) > 3))
            .count();
        assert!(
            changed > 100,
            "SSS must execute in the actual raster material path: {changed}"
        );
        let out =
            std::path::PathBuf::from(std::env::var_os("CELL_SUBSURFACE_RASTER_OUTPUT").unwrap());
        assert!(out.starts_with("/Volumes/App/codex"));
        std::fs::create_dir(&out).unwrap();
        for (name, data) in ["neutral", "subsurface", "restored"]
            .into_iter()
            .zip(captures)
        {
            image::save_buffer(
                out.join(format!("{name}.png")),
                &data,
                WIDTH,
                HEIGHT,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        std::fs::write(out.join("summary.txt"),format!("actual raster material path; changed pixels={changed}; restored bytes identical; local wrapped diffuse approximation, no geometric thickness\n")).unwrap();
        validation(scope).await;
    });
}
