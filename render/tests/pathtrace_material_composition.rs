#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Independent-scene closure composition through the public Domain mapper,
//! bounded preparation and actual RenderJob. Fixed gates predate GPU captures.
//! Raster's private CPU mapper has separate real-entry tests in scene.rs.
#[allow(dead_code)]
#[path = "support/sheen_reference.rs"]
mod independent_sheen;
use cell_3d::{asset::*, render_recipe::RecipeSampling};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        material_input::map_material,
        prepare::{
            self, COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE, COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE,
        },
        tracer::{TraceImage, TraceSettings, TraceTransportSpecialization},
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const WIDTH: u32 = 64;
const SPP: u32 = 64;
const METAL: [u32; 4] = [9, 9, 24, 24];
const SHEEN: [u32; 4] = [40, 9, 55, 24];
const CLOSED: [u32; 4] = [27, 43, 37, 53];
const GATES: &str = include_str!("fixtures/material-composition-v1/cases-and-gates.json");
const AUTHOR_PAIRS: [(&str, &[u8]); 3] = [
    (
        "anisotropy-sheen",
        include_bytes!("fixtures/material-composition-v1/anisotropy-sheen.json"),
    ),
    (
        "anisotropy-subsurface",
        include_bytes!("fixtures/material-composition-v1/anisotropy-subsurface.json"),
    ),
    (
        "sheen-subsurface",
        include_bytes!("fixtures/material-composition-v1/sheen-subsurface.json"),
    ),
];

fn extension(material: &MaterialAsset) -> PbrExtensions {
    let MaterialModel::Pbr { extensions, .. } = material.model else {
        panic!("fixture must be PBR")
    };
    extensions
}
fn author_material(bytes: &[u8]) -> MaterialAsset {
    let document = AssetDocument::decode(bytes).unwrap();
    let reopened = AssetDocument::decode(&document.encode().unwrap()).unwrap();
    assert_eq!(document, reopened);
    let AssetData::Material(material) = reopened.data else {
        panic!("material fixture")
    };
    material
}
fn bound_texture() -> TextureBinding {
    let mut ids = SequenceIdGenerator::new(993_612);
    TextureBinding {
        id: LocalId::new("composition-base").unwrap(),
        texture: AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        },
        usage: TextureUsage::BaseColor,
        color_space: ColorSpace::Srgb,
        channels: TextureChannels::Rgba,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::ClampToEdge,
            wrap_v: WrapMode::ClampToEdge,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: None,
        },
    }
}
fn mapped(material: &MaterialAsset) -> TraceMaterial {
    map_material(material, |_| panic!("scalar scene cannot resolve textures")).unwrap()
}

#[test]
fn authored_closure_pairs_save_roundtrip_but_trace_rejects_before_texture_resolution() {
    for (name, bytes) in AUTHOR_PAIRS {
        let document = AssetDocument::decode(bytes).unwrap();
        let saved = document.encode().unwrap();
        let reopened = AssetDocument::decode(&saved).unwrap();
        assert_eq!(
            document, reopened,
            "{name} independent author identity survives save"
        );
        let AssetData::Material(authored) = reopened.data else {
            panic!()
        };
        let e = extension(&authored);
        assert_eq!(e.anisotropy.rotation, 0.123456789012345);
        assert_eq!(e.sheen.tint, [0.2, 0.4, 0.8]);
        assert_eq!(e.subsurface.radius, [0.6, 1.2, 2.4]);
        assert_eq!(e.subsurface.anisotropy, 0.7);
        for textured in [false, true] {
            let mut material = authored.clone();
            if textured {
                material.textures.push(bound_texture());
            }
            material.validate().unwrap();
            let frozen = material.clone();
            let mut reads = 0;
            let error = map_material(&material, |_| {
                reads += 1;
                Err("unexpected texture read".into())
            })
            .unwrap_err();
            assert!(
                error.starts_with("Unsupported pathtrace material"),
                "{name}: {error}"
            );
            assert!(
                error.contains("cannot share one material"),
                "{name}: {error}"
            );
            assert_eq!(reads, 0, "{name}: rejected before any source read");
            assert_eq!(
                material, frozen,
                "{name}: rejection cannot erase author factors"
            );
        }
        let mut raw = scene(SceneKind::Surface);
        raw.materials[0].extensions = e;
        let frozen = format!("{raw:?}");
        assert!(
            prepare::estimate_preparation(&raw)
                .unwrap_err()
                .contains("cannot share one material")
        );
        assert!(
            prepare::prepare(&raw)
                .unwrap_err()
                .contains("cannot share one material")
        );
        assert_eq!(format!("{raw:?}"), frozen);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SceneKind {
    Surface,
    Solid,
    Subsurface,
}
impl SceneKind {
    fn name(self) -> &'static str {
        match self {
            Self::Surface => "surface-directional",
            Self::Solid => "solid-white",
            Self::Subsurface => "subsurface-white",
        }
    }
}
fn quad() -> DecodedPrimitive {
    DecodedPrimitive {
        positions: vec![
            [-1.25, -1.25, 0.],
            [1.25, -1.25, 0.],
            [1.25, 1.25, 0.],
            [-1.25, 1.25, 0.],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: Some(vec![[0., 0., 1.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    }
}
fn cube() -> DecodedPrimitive {
    DecodedPrimitive {
        positions: vec![
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5,
            4, 3, 7, 6, 3, 6, 2,
        ],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    }
}
fn transform(scale: f64, translation: [f64; 3]) -> Matrix4 {
    let mut m = IDENTITY;
    for i in 0..3 {
        m[i][i] = scale;
        m[3][i] = translation[i];
    }
    m
}
fn scene(kind: SceneKind) -> TraceScene {
    let metal = author_material(include_bytes!(
        "fixtures/material-composition-v1/anisotropic-metal.json"
    ));
    let cloth = author_material(include_bytes!(
        "fixtures/material-composition-v1/sheen.json"
    ));
    let mut source = TraceScene {
        name: format!("fixed material composition {}", kind.name()),
        meshes: vec![TraceMesh {
            name: "authored tangent quads".into(),
            geometry: quad(),
        }],
        materials: vec![mapped(&metal), mapped(&cloth)],
        instances: vec![
            TraceInstance {
                mesh: 0,
                material: 0,
                world: transform(1., [-1.55, 1.45, 0.]),
            },
            TraceInstance {
                mesh: 0,
                material: 1,
                world: transform(1., [1.55, 1.45, 0.]),
            },
        ],
        environment: TraceEnvironment {
            pixels: vec![if kind == SceneKind::Surface {
                [0.; 3]
            } else {
                [1.; 3]
            }],
            ..Default::default()
        },
        default_camera: TraceCamera {
            position: [0., 0., 6.],
            target: [0.; 3],
            near: 0.01,
            projection: TraceProjection::Orthographic { half_height: 3.2 },
            ..Default::default()
        },
        ..Default::default()
    };
    // The analytic emitter is never a geometric background occluder. With
    // IOR1 and zero scattering albedo, closed primary rays still measure Beer
    // absorption of the uniform exterior while the panels receive this light.
    source.lights.push(TraceLight::Rectangle {
        corner: [-1.0, 1.4, 2.],
        u: [0., 1., 0.],
        v: [0.6, 0., 0.],
        radiance: [5.; 3],
    });
    if kind == SceneKind::Surface {
        // The original metal-side emitter gives only 0.000329 mean sheen
        // support at the fixed ROI. Independent area integration predicts
        // 0.005477 with this second emitter, exceeding the unchanged 0.001
        // pixel gate with a useful margin. Closed-source fixtures stay fixed.
        source.lights.push(TraceLight::Rectangle {
            corner: [0.6, 0.6, 1.5],
            u: [0., 1.8, 0.],
            v: [1.8, 0., 0.],
            radiance: [5.; 3],
        });
    }
    if kind != SceneKind::Surface {
        let authored = author_material(if kind == SceneKind::Solid {
            include_bytes!("fixtures/material-composition-v1/solid.json")
        } else {
            include_bytes!("fixtures/material-composition-v1/subsurface.json")
        });
        let body = mapped(&authored);
        source.materials.push(body);
        source.meshes.push(TraceMesh {
            name: "closed outward cube, 1.5-unit thickness".into(),
            geometry: cube(),
        });
        source.instances.push(TraceInstance {
            mesh: 1,
            material: 2,
            world: transform(0.75, [0., -1.5, 0.]),
        });
    }
    source
}

// Independent quadrature uses the published-coefficient inverse-transform PDF
// from support/sheen_reference.rs. The production WGSL uses the distinct
// squared-denominator expression. At this normal orthographic view the local
// frame is xyz; diffuse/specular base and black environment contribute zero.
fn independent_sheen_area_mean(source: &TraceScene, nodes: u32) -> f64 {
    let table = independent_sheen::table();
    let e = source.materials[1].extensions.sheen;
    let c = independent_sheen::coefficients(&table, 1., e.roughness);
    let tint_mean = e.tint.iter().sum::<f64>() / 3. * e.weight;
    let [x0, y0, x1, y1] = SHEEN;
    let mut total = 0.;
    for y in y0..y1 {
        for x in x0..x1 {
            let receiver = [
                -3.2 + (f64::from(x) + 0.5) * 0.1,
                3.2 - (f64::from(y) + 0.5) * 0.1,
                0.,
            ];
            for light in &source.lights {
                let TraceLight::Rectangle {
                    corner,
                    u,
                    v,
                    radiance,
                } = light
                else {
                    panic!("area fixture")
                };
                let u = u.map(f64::from);
                let v = v.map(f64::from);
                let cross = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let area = cross.iter().map(|x| x * x).sum::<f64>().sqrt();
                let light_normal = cross.map(|x| x / area);
                let illumination = radiance.iter().map(|v| f64::from(*v)).sum::<f64>() / 3.;
                for a in 0..nodes {
                    for b in 0..nodes {
                        let d = std::array::from_fn::<_, 3, _>(|k| {
                            f64::from(corner[k])
                                + u[k] * (f64::from(a) + 0.5) / f64::from(nodes)
                                + v[k] * (f64::from(b) + 0.5) / f64::from(nodes)
                                - receiver[k]
                        });
                        let r2 = d.iter().map(|x| x * x).sum::<f64>();
                        let wi = d.map(|x| x / r2.sqrt());
                        let light_cosine = -(0..3).map(|k| light_normal[k] * wi[k]).sum::<f64>();
                        assert!(wi[2] > 0. && light_cosine > 0., "fixture faces receiver");
                        total += illumination
                            * tint_mean
                            * c[2]
                            * independent_sheen::pdf(wi, c)
                            * light_cosine
                            / r2
                            * area
                            / f64::from(nodes * nodes);
                    }
                }
            }
        }
    }
    total / f64::from((x1 - x0) * (y1 - y0))
}
#[test]
fn surface_sheen_area_fixture_has_converged_independent_support_above_fixed_gate() {
    let source = scene(SceneKind::Surface);
    assert_eq!(source.lights.len(), 2);
    let coarse = independent_sheen_area_mean(&source, 32);
    let fine = independent_sheen_area_mean(&source, 64);
    assert!(
        (coarse - fine).abs() < 1e-6,
        "independent quadrature convergence {coarse}/{fine}"
    );
    assert!(
        (fine - 0.005477399308).abs() < 1e-7,
        "fixed independent source prediction {fine}"
    );
    assert!(
        fine > 4. * 0.001,
        "fixture must produce clear support above unchanged pixel gate"
    );
    let mut original = source.clone();
    original.lights.truncate(1);
    let original_expected = independent_sheen_area_mean(&original, 64);
    assert!((original_expected - 0.000328927011).abs() < 1e-7);
    assert!(
        original_expected < 0.001,
        "original fixture diagnosis remains reproducible"
    );
    eprintln!(
        "COMPOSITE_SHEEN_AREA original={original_expected:.12} new={fine:.12} convergence={:.12} unchanged_pixel_gate=0.001",
        (coarse - fine).abs()
    );
}

#[test]
fn independent_object_closures_admit_composite_profiles_and_preserve_source() {
    for kind in [SceneKind::Surface, SceneKind::Solid, SceneKind::Subsurface] {
        let source = scene(kind);
        let frozen = format!("{source:?}");
        prepare::estimate_preparation(&source).unwrap();
        let prepared = prepare::prepare(&source).unwrap();
        assert_eq!(
            prepared.input_profile(),
            if kind == SceneKind::Surface {
                COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE
            } else {
                COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
            }
        );
        assert!(!TraceTransportSpecialization::for_prepared(&prepared).is_coated());
        assert_eq!(
            TraceTransportSpecialization::for_prepared(&prepared).is_solid(),
            kind != SceneKind::Surface
        );
        assert_eq!(
            prepared.instance_count(),
            if kind == SceneKind::Surface { 2 } else { 3 }
        );
        assert_eq!(
            prepared.triangle_count(),
            if kind == SceneKind::Surface { 2 } else { 14 }
        );
        assert_eq!(
            source.meshes[0].geometry.tangents,
            Some(vec![[1., 0., 0., 1.]; 4])
        );
        assert_eq!(format!("{source:?}"), frozen);
        assert_eq!(
            prepared.render_input_digest(),
            prepare::prepare(&source).unwrap().render_input_digest()
        );
    }
    // HG directionality must not masquerade as Coat in the aliased material tail.
    for g in [-0.7, 0., 0.7] {
        let mut source = scene(SceneKind::Subsurface);
        source.materials[2].extensions.subsurface.anisotropy = g;
        assert_eq!(
            prepare::prepare(&source).unwrap().input_profile(),
            COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
        );
    }
}

#[test]
fn closed_composite_rejects_independent_coat_or_thin_during_preflight() {
    for kind in [SceneKind::Solid, SceneKind::Subsurface] {
        for coat in [false, true] {
            let mut source = scene(kind);
            let mut material = TraceMaterial {
                base_color: [1.; 4],
                double_sided: true,
                ..Default::default()
            };
            if coat {
                material.extensions.clearcoat.weight = 0.5;
            } else {
                material.extensions.transmission.factor = 1.;
            }
            let index = source.materials.len();
            source.materials.push(material);
            source.instances.push(TraceInstance {
                mesh: 0,
                material: index,
                world: transform(1., [8., 0., 0.]),
            });
            let frozen = format!("{source:?}");
            for error in [
                prepare::estimate_preparation(&source).unwrap_err(),
                prepare::prepare(&source).unwrap_err(),
            ] {
                assert!(
                    error.contains("closed medium") && error.contains("Thin or Coat"),
                    "{kind:?}, coat={coat}: {error}"
                );
            }
            assert_eq!(format!("{source:?}"), frozen);
        }
    }
}

fn output() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("CELL_MATERIAL_COMPOSITION_OUTPUT")
            .expect("fresh explicit /Volumes/App/codex output directory"),
    );
    assert!(path.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&path).expect("a fresh directory preserves the original failing capture");
    std::fs::write(path.join("cases-and-gates.json"), GATES).unwrap();
    path
}
fn domain(abi: TraceAbi, out: &Path) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("composition test requires an actual GPU");
        let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
        std::fs::write(
            out.join("adapter.txt"),
            format!(
                "{abi:?}\n{:?}\n{:?}\n",
                adapter.get_info(),
                adapter.limits()
            ),
        )
        .unwrap();
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    })
}
fn render_scene(
    domain: &Arc<DeviceResources>,
    abi: TraceAbi,
    source: &TraceScene,
    out: &Path,
    name: &str,
) -> Result<Arc<TraceImage>, String> {
    std::fs::write(
        out.join(format!("{name}-source.txt")),
        format!("{source:#?}"),
    )
    .map_err(|e| e.to_string())?;
    let prepared = Arc::new(prepare::prepare(source)?);
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        prepared.clone(),
        prepared.default_camera(),
        WIDTH,
        WIDTH,
        SPP,
        abi,
    )?;
    if job.actual_abi() != abi {
        return Err("actual ABI mismatch".into());
    }
    job.settings = TraceSettings {
        seed: 721,
        sampling: RecipeSampling::Sobol4,
        max_bounces: 32,
        diffuse_bounces: 32,
        glossy_bounces: 32,
        roulette_start: 32,
        ..Default::default()
    };
    job.tile_pixels = WIDTH * WIDTH;
    let start = Instant::now();
    let mut submissions = 0;
    let mut log = format!(
        "profile={} digest={:x?} transport={:?}\n",
        prepared.input_profile(),
        prepared.render_input_digest(),
        job.tracer.compiled_transport()
    );
    while !job.is_complete() {
        if start.elapsed() > Duration::from_secs(180) {
            return Err("composition RenderJob watchdog".into());
        }
        domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| format!("{e:?}"))?;
        job.retire_completed()?;
        if job.is_complete() {
            break;
        }
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().map_err(|e| format!("{e:?}"))?;
        let mut budget = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 1024 * 1024,
            upload_bytes: 1024 * 1024,
        });
        if let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut budget)? {
            domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| format!("{e:?}"))?;
            domain
                .queue()
                .on_submitted_work_done(batch.into_completion());
            submissions += 1;
            domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(30)),
                })
                .map_err(|e| format!("{e:?}"))?;
        }
        log += &format!(
            "submissions={submissions} completed_spp={} image_spp={:?} pending={}\n",
            job.completed_spp(),
            job.image.as_ref().map(|i| i.min_spp()),
            job.pending()
        );
        std::fs::write(out.join(format!("{name}-pump.txt")), &log).map_err(|e| e.to_string())?;
    }
    let image = job
        .image
        .as_ref()
        .ok_or("completed Job without image")?
        .clone();
    std::fs::write(
        out.join(format!("{name}.rgba32le")),
        bytemuck::cast_slice(&image.pixels),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        out.join(format!("{name}-diagnostics.txt")),
        format!(
            "invalid={} completed_spp={} sample_min={:?} sample_max={:?}\n",
            image.invalid_samples,
            job.completed_spp(),
            image.samples.iter().min(),
            image.samples.iter().max()
        ),
    )
    .map_err(|e| e.to_string())?;
    image.validate_diagnostics()?;
    if image.invalid_samples != 0
        || job.completed_spp() != SPP
        || image.samples.iter().any(|n| *n != SPP)
    {
        return Err("fixed sample/invalid gate".into());
    }
    if image
        .pixels
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || *v < 0.)
    {
        return Err("nonfinite or negative actual scene image".into());
    }
    let preview: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| {
            p[..3]
                .iter()
                .map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8)
        })
        .collect();
    image::save_buffer(
        out.join(format!("{name}.png")),
        &preview,
        WIDTH,
        WIDTH,
        image::ColorType::Rgb8,
    )
    .map_err(|e| e.to_string())?;
    job.cancel();
    Ok(image)
}
fn mean(image: &TraceImage, region: [u32; 4]) -> [f64; 3] {
    let [x0, y0, x1, y1] = region;
    let mut sum = [0.; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            for c in 0..3 {
                sum[c] += f64::from(image.pixels[(y * WIDTH + x) as usize][c]);
            }
        }
    }
    sum.map(|v| v / f64::from((x1 - x0) * (y1 - y0)))
}
fn difference(a: &TraceImage, b: &TraceImage, region: [u32; 4]) -> f64 {
    let [x0, y0, x1, y1] = region;
    let mut sum = 0.;
    for y in y0..y1 {
        for x in x0..x1 {
            let index = (y * WIDTH + x) as usize;
            for c in 0..3 {
                sum += f64::from((a.pixels[index][c] - b.pixels[index][c]).abs());
            }
        }
    }
    sum / f64::from(3 * (x1 - x0) * (y1 - y0))
}

#[test]
#[ignore = "actual GPU composite RenderJobs; root schedules exclusive queue; fresh CELL_MATERIAL_COMPOSITION_OUTPUT"]
fn composite_actual_jobs_execute_independent_closures_and_closed_physics_two_abis() {
    let out = output();
    let mut captures = BTreeMap::<String, Arc<TraceImage>>::new();
    let mut report = String::from("abi,scene,variant,metal_rgb,sheen_rgb,closed_rgb\n");
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(abi, &path);
        let errors = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured = errors.clone();
        d.device().on_uncaptured_error(Arc::new(move |e| {
            captured.lock().unwrap().push(e.to_string())
        }));
        let validation = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
        for kind in [SceneKind::Surface, SceneKind::Solid, SceneKind::Subsurface] {
            for variant in ["all", "primary-off", "sheen-off", "anisotropy-off"] {
                if kind == SceneKind::Surface && variant == "anisotropy-off" {
                    continue;
                }
                let mut source = scene(kind);
                if variant == "anisotropy-off" {
                    source.materials[0].extensions.anisotropy.strength = 0.;
                }
                if variant == "sheen-off" {
                    source.materials[1].extensions.sheen.weight = 0.;
                }
                if variant == "primary-off" {
                    match kind {
                        SceneKind::Surface => {
                            source.materials[0].extensions.anisotropy.strength = 0.
                        }
                        SceneKind::Solid => source.materials[2].extensions.transmission.factor = 0.,
                        SceneKind::Subsurface => {
                            source.materials[2].extensions.subsurface.weight = 0.
                        }
                    }
                }
                let name = format!("{}-{variant}", kind.name());
                match render_scene(&d, abi, &source, &path, &name) {
                    Ok(image) => {
                        report += &format!(
                            "{abi:?},{},{variant},{:?},{:?},{:?}\n",
                            kind.name(),
                            mean(&image, METAL),
                            mean(&image, SHEEN),
                            mean(&image, CLOSED)
                        );
                        if abi == TraceAbi::Compact4 {
                            captures.insert(name, image);
                        } else if let Some(compact) = captures.get(&name) {
                            if bytemuck::cast_slice::<_, u8>(&compact.pixels)
                                != bytemuck::cast_slice::<_, u8>(&image.pixels)
                            {
                                failures.push(format!("two ABI raw image mismatch {name}"));
                            }
                        } else {
                            failures
                                .push(format!("missing Compact4 image for ABI equality: {name}"));
                        }
                    }
                    Err(error) => {
                        std::fs::write(path.join(format!("{name}-original-failure.txt")), &error)
                            .unwrap();
                        failures.push(format!("{abi:?} {name}: {error}"));
                    }
                }
            }
        }
        let scopes = pollster::block_on(async {
            (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            )
        });
        std::fs::write(
            path.join("scopes.txt"),
            format!("{scopes:?}\nuncaptured={:?}\n", errors.lock().unwrap()),
        )
        .unwrap();
        if scopes.0.is_some()
            || scopes.1.is_some()
            || scopes.2.is_some()
            || !errors.lock().unwrap().is_empty()
        {
            failures.push(format!("{abi:?}: GPU error scope failure {scopes:?}"));
        }
    }
    std::fs::write(out.join("summary.csv"), report).unwrap();
    std::fs::write(out.join("original-failures.txt"), failures.join("\n")).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
    let mut physics = String::new();
    for kind in [SceneKind::Surface, SceneKind::Solid, SceneKind::Subsurface] {
        let all = &captures[&format!("{}-all", kind.name())];
        let primary_off = &captures[&format!("{}-primary-off", kind.name())];
        let sheen_off = &captures[&format!("{}-sheen-off", kind.name())];
        let primary_region = if kind == SceneKind::Surface {
            METAL
        } else {
            CLOSED
        };
        let primary_delta = difference(all, primary_off, primary_region);
        let sheen_delta = difference(all, sheen_off, SHEEN);
        physics += &format!(
            "{} primary_delta={primary_delta} sheen_delta={sheen_delta}\n",
            kind.name()
        );
        std::fs::write(out.join("physics.txt"), &physics).unwrap();
        if primary_delta
            <= if kind == SceneKind::Surface {
                0.002
            } else {
                0.03
            }
        {
            failures.push(format!(
                "{} primary closure pixel delta {primary_delta}",
                kind.name()
            ));
        }
        if sheen_delta <= 0.001 {
            failures.push(format!(
                "{} sheen closure pixel delta {sheen_delta}",
                kind.name()
            ));
        }
        if kind != SceneKind::Surface {
            let off = &captures[&format!("{}-anisotropy-off", kind.name())];
            let delta = difference(all, off, METAL);
            physics += &format!("{} closed-dispatch anisotropy delta={delta}\n", kind.name());
            if delta <= 0.002 {
                failures.push(format!(
                    "{} closed-dispatch anisotropy delta {delta}",
                    kind.name()
                ));
            }
        }
        if kind != SceneKind::Surface {
            let rgb = mean(all, CLOSED);
            let expected = if kind == SceneKind::Solid {
                [0.2_f64, 0.5, 0.8].map(|v| v.powf(1.5))
            } else {
                [0.6_f64, 1.2, 2.4].map(|r| (-1.5 / r).exp())
            };
            physics += &format!(
                "{} closed_rgb={rgb:?} Beer_expected={expected:?}\n",
                kind.name()
            );
            std::fs::write(out.join("physics.txt"), &physics).unwrap();
            let tolerance = if kind == SceneKind::Solid {
                0.02
            } else {
                0.035
            };
            for c in 0..3 {
                if (rgb[c] - expected[c]).abs() >= tolerance {
                    failures.push(format!(
                        "{} Beer channel {c}: {} vs {}",
                        kind.name(),
                        rgb[c],
                        expected[c]
                    ));
                }
            }
            if rgb[1] - rgb[0] <= 0.05 || rgb[2] - rgb[1] <= 0.05 {
                failures.push(format!(
                    "{} radius/absorption ordering {rgb:?}",
                    kind.name()
                ));
            }
        }
    }
    std::fs::write(out.join("physics.txt"), &physics).unwrap();
    std::fs::write(out.join("original-failures.txt"), failures.join("\n")).unwrap();
    assert!(failures.is_empty(), "fixed physical gates: {failures:?}");
}
