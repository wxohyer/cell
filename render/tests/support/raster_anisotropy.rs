//! Actual static material preview pixels: direct BRDF and bounded IBL approximation.
use super::*;
#[path = "anisotropy_reference.rs"]
mod reference;
fn material(strength: f64, rotation: f64) -> MaterialAsset {
    let mut m = pbr();
    if let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        extensions,
        ..
    } = &mut m.model
    {
        *base_color = [0.2, 0.2, 0.2, 1.];
        *metallic = 1.;
        *roughness = 0.35;
        extensions.anisotropy = PbrAnisotropy { strength, rotation };
    }
    m.double_sided = true;
    m
}
fn ibl_material(strength: f64, rotation: f64) -> MaterialAsset {
    let mut m = material(strength, rotation);
    if let MaterialModel::Pbr {
        base_color,
        roughness,
        ..
    } = &mut m.model
    {
        *roughness = 0.7;
        *base_color = [0.35, 0.35, 0.35, 1.];
    }
    m
}
fn decode(v: u8) -> f64 {
    let x = f64::from(v) / 255.;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn direct(rotation: f64) -> f64 {
    let l = reference::unit([0.6, 0.2, 0.7745966692414834]);
    let h = reference::unit([l[0], l[1], 1. + l[2]]);
    let (c, s) = (rotation.cos(), rotation.sin());
    let local = |v: [f64; 3]| [c * v[0] + s * v[1], -s * v[0] + c * v[1], v[2]];
    let axes = reference::Axes::new(0.35, 0.75);
    let hl = local(h);
    let ll = local(l);
    let d = reference::distribution(hl, axes);
    let vis =
        0.5 / (l[2] + (l[2] * l[2] + (axes.x * ll[0]).powi(2) + (axes.y * ll[1]).powi(2)).sqrt());
    0.006 + 0.6 * reference::schlick(0.2, h[2]) * d * vis * l[2]
}
async fn acceptance() {
    use cell_3d::light::PunctualLight;
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = StaticSceneRenderer::new(&ctx, StaticSceneLimits::default());
    let mut view = StaticSceneView::new(&renderer, StaticViewLimits::default());
    view.set_shading(ShadingSettings {
        mode: ShadingMode::Scene,
        exposure: 1.,
        tone_mapping: false,
    });
    let l = reference::unit([0.6, 0.2, 0.7745966692414834]);
    let x = reference::unit([l[2], 0., -l[0]]);
    let z = l;
    let y = reference::cross(z, x);
    view.set_preview_lights(Some(
        PreparedPreviewLights::prepare(&[PreviewLight::Punctual {
            light: PunctualLight::Directional {
                color_linear: [1.; 3],
                illuminance_lux: 0.6,
            },
            world: Affine3d::from_columns([x, y, z, [0.; 3]]),
        }])
        .unwrap(),
    ));
    let output = target(&ctx);
    let mut fixture = Fixture::new();
    let root = std::env::var("CELL_ANISOTROPY_RASTER_OUTPUT")
        .ok()
        .map(std::path::PathBuf::from);
    if let Some(p) = &root {
        std::fs::create_dir_all(p).unwrap();
    }
    let save = |name: &str, bytes: &[u8]| {
        if let Some(p) = &root {
            std::fs::write(p.join(format!("{name}.rgba8")), bytes).unwrap();
        }
    };
    let mut images = vec![];
    for (name, r) in [
        ("direct0", 0.),
        ("direct45", std::f64::consts::FRAC_PI_4),
        ("direct90", std::f64::consts::FRAC_PI_2),
    ] {
        fixture.material(material(0.75, r));
        let im = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        let observed = decode(pixel(&im, 32, 32)[0]);
        let expected = direct(r);
        eprintln!(
            "ANISO_RASTER {name} encoded={:?} linear={observed} target={expected}",
            pixel(&im, 32, 32)
        );
        assert!((observed - expected).abs() < 0.007);
        save(name, &im);
        images.push(im);
    }
    assert!((direct(0.) - direct(std::f64::consts::FRAC_PI_2)).abs() > 0.005);
    // A real authored tangent rotated in object space is equivalent to theta=90.
    let (mut doc, mut bytes) = triangle([0., 0., 1.]);
    let tangent = doc.meshes[0].primitives[0]
        .tangents
        .as_ref()
        .unwrap()
        .clone();
    let offset = tangent.chunks[0].offset as usize;
    let t = floats([0., 1., 0., 1.].repeat(3));
    bytes[offset..offset + t.len()].copy_from_slice(&t);
    doc.blocks[0].blob = BlobId::for_bytes(&bytes);
    let key = version(&mut fixture.ids);
    fixture
        .source
        .blocks
        .insert(BlobId::for_bytes(&bytes), bytes);
    fixture.source.models.insert(key, doc);
    fixture.projection.model = key;
    fixture.projection.draws[0].geometry.model = key;
    fixture.material(material(0.75, 0.));
    let authored = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(
        &images[2],
        &authored,
        "authored tangent versus rotation90",
        1,
    );
    save("direct-authored-y", &authored);
    // Restore authored +X before IBL. Constant geometric normal still exposes rotation.
    fixture.normal([0., 0., 1.]);
    view.set_preview_lights(Some(PreparedPreviewLights::prepare(&[]).unwrap()));
    renderer
        .set_studio_environment(
            &mut view,
            Some(StudioEnvironment {
                intensity: 1.,
                ..Default::default()
            }),
        )
        .unwrap();
    let mut ibl = vec![];
    for (name, r) in [("ibl0", 0.), ("ibl90", std::f64::consts::FRAC_PI_2)] {
        fixture.material(ibl_material(0.75, r));
        let im = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
        save(name, &im);
        ibl.push(im);
    }
    different_pixels(
        &ibl[0],
        &ibl[1],
        "anisotropic IBL axis direction must reach actual pixels",
    );
    fixture.material(ibl_material(0., 0.));
    let zero = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    fixture.material(ibl_material(0., 0.7));
    let dormant = capture(&ctx, &mut renderer, &mut view, &output, &fixture).await;
    same_pixels(&zero, &dormant, "zero strength dormant rotation", 0);
    save("ibl-zero", &zero);
    validation(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires actual GPU; run only in allocated queue slot"]
fn raster_anisotropy_direct_and_ibl_native() {
    pollster::block_on(acceptance());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn raster_anisotropy_direct_and_ibl_web() {
    acceptance().await;
}
