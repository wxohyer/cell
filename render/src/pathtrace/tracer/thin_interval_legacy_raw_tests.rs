//! Test-only historical shader baseline. No runtime source selection or profile fallback.
use super::*;
use crate::pathtrace::{input::*, prepare::prepare, shader_sources_for_abi};
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TexturePixels, TextureTransform,
    WrapMode,
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
// Historical semantic records stay at their pinned 80-byte layout.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
const CURRENT_PIXEL_BYTES: usize = PIXELS * ACCUMULATION_PIXEL_BYTES;
const OLD_C4: &str = include_str!("../../../tests/fixtures/ray-interval-v4/compact4.wgsl");
const OLD_EX8: &str = include_str!("../../../tests/fixtures/ray-interval-v4/extended8.wgsl");
const MATERIAL30_V7_C4: &str = include_str!("../../../tests/fixtures/material30-v7/compact4.wgsl");
const MATERIAL30_V7_EX8: &str =
    include_str!("../../../tests/fixtures/material30-v7/extended8.wgsl");
const NEUTRAL32_ROOT: &str =
    "/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/neutral-legacy32";
const ROOT: &str =
    "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/ray-interval-legacy-raw";
const PIXELS: usize = 16 * 16;
const PIXEL_BYTES: usize = PIXELS * std::mem::size_of::<Pixel>();
const LIMIT: usize = 512 * 1024;
const UPLOAD_CAP: usize = 32 * 1024;
thread_local! { static CAPTURE: RefCell<Option<Vec<TraceUniform>>> = const { RefCell::new(None) }; }
/// Root calls this only under cfg(test,notwasm), after the actual upload budget check.
pub(super) fn capture_uniform(value: &TraceUniform) {
    CAPTURE.with(|c| {
        if let Some(values) = &mut *c.borrow_mut() {
            assert!(
                values.len() < 2,
                "this scoped test captures exactly two full sweeps"
            );
            values.push(*value);
        }
    });
}
struct Capture;
impl Capture {
    fn begin() -> Self {
        CAPTURE.with(|c| {
            assert!(c.borrow().is_none());
            *c.borrow_mut() = Some(Vec::with_capacity(2));
        });
        Self
    }
    fn finish(self) -> Vec<TraceUniform> {
        CAPTURE.with(|c| c.borrow_mut().take().unwrap())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        CAPTURE.with(|c| {
            c.borrow_mut().take();
        });
    }
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn old_source(abi: TraceAbi) -> &'static str {
    let (source, expected) = match abi {
        TraceAbi::Compact4 => (
            OLD_C4,
            "33364445dc700e60be0dec1dd34f8a167a6734c739ff427fec307163955afbc1",
        ),
        TraceAbi::Extended8 => (
            OLD_EX8,
            "badfdab36d1c362be1c98495113f348e3ff4bb3635694c6711f8402ea469fac0",
        ),
    };
    assert_eq!(hash(source.as_bytes()), expected);
    source
}
fn current_source(abi: TraceAbi) -> &'static str {
    // Candidate96 identity is archived independently; historical pins below describe
    // the actual Material32-v8 producer, never the changed candidate source.
    shader_sources_for_abi(abi)[0].1
}
fn material32_v8_source(abi: TraceAbi) -> &'static str {
    let source = match abi {
        TraceAbi::Compact4 => include_str!("../../../tests/fixtures/material32-v8/compact4.wgsl"),
        TraceAbi::Extended8 => include_str!("../../../tests/fixtures/material32-v8/extended8.wgsl"),
    };
    let expected = if abi == TraceAbi::Compact4 {
        "2588986c6b68d26d3eff8abb80697f40e3c3daa441442f3f84c8f81691d43b93"
    } else {
        "01b9da547ef29b4c601063dae9c05dfab5ee0571b8fc44bb2c52089f292e5119"
    };
    assert_eq!(
        hash(source.as_bytes()),
        expected,
        "this gate pins the archived Material32 v8 Pixel80 producer"
    );
    source
}
// The archived producer was the formal neutral Job, not the shader defaults.
// Derive and check that same capability before supplying its four declarations.
fn material32_v8_neutral_constants(
    profile: TraceTransportSpecialization,
) -> &'static [(&'static str, f64)] {
    assert!(!profile.is_thin() && !profile.is_coated() && !profile.is_solid());
    assert!(!profile.has_advanced_surface());
    assert_eq!(
        profile.constants(),
        &[
            ("CELL_THIN_TRANSPORT", 0.0),
            ("CELL_COAT_TRANSPORT", 0.0),
            ("CELL_ADVANCED_SURFACE", 0.0)
        ]
    );
    &[
        ("CELL_THIN_TRANSPORT", 0.0),
        ("CELL_COAT_TRANSPORT", 0.0),
        ("CELL_SOLID_TRANSPORT", 0.0),
        ("CELL_ADVANCED_SURFACE", 0.0),
    ]
}
#[test]
fn pinned_v8_replay_uses_formal_neutral_capability_constants_without_gpu() {
    for case in 0..4 {
        let profile = TraceTransportSpecialization::for_prepared(&fixture(case));
        let constants = material32_v8_neutral_constants(profile);
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let source = material32_v8_source(abi);
            let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
            assert_eq!(module.overrides.len(), 4);
            let info = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
            let constants = wgpu::naga::back::PipelineConstants::from_iter(
                constants
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), *value)),
            );
            let (resolved, _) = wgpu::naga::back::pipeline_constants::process_overrides(
                &module,
                &info,
                Some((wgpu::naga::ShaderStage::Compute, "trace_main")),
                &constants,
            )
            .unwrap();
            for name in [
                "CELL_THIN_TRANSPORT",
                "CELL_COAT_TRANSPORT",
                "CELL_SOLID_TRANSPORT",
                "CELL_ADVANCED_SURFACE",
            ] {
                let constant = resolved
                    .constants
                    .iter()
                    .find(|(_, c)| c.name.as_deref() == Some(name))
                    .unwrap()
                    .1;
                assert!(matches!(
                    resolved.global_expressions[constant.init],
                    wgpu::naga::Expression::Literal(wgpu::naga::Literal::Bool(false))
                ));
            }
        }
    }
}
fn material30_v7_source(abi: TraceAbi) -> &'static str {
    let (source, expected) = match abi {
        TraceAbi::Compact4 => (
            MATERIAL30_V7_C4,
            "6cff9defe57ad61d4ba4d323b3b99b5232182d763abcdfb6a0aae0010385b456",
        ),
        TraceAbi::Extended8 => (
            MATERIAL30_V7_EX8,
            "e9f0c245faa5a08ea240934121d72f855b0e31b6636db53cd387d7be26f70edb",
        ),
    };
    assert_eq!(hash(source.as_bytes()), expected);
    assert!(source.contains("const MATERIAL_RECORDS:u32=30u;"));
    assert_eq!(
        source.matches("override CELL_THIN_TRANSPORT:bool;").count(),
        1
    );
    assert!(!source.contains("CELL_COAT_TRANSPORT"));
    source
}
fn opaque_constants(source: &str) -> &'static [(&'static str, f64)] {
    const THIN: &[(&str, f64)] = &[("CELL_THIN_TRANSPORT", 0.0)];
    const BOTH: &[(&str, f64)] = &[("CELL_THIN_TRANSPORT", 0.0), ("CELL_COAT_TRANSPORT", 0.0)];
    if source.contains("override CELL_COAT_TRANSPORT:bool;") {
        assert!(source.contains("override CELL_THIN_TRANSPORT:bool;"));
        BOTH
    } else if source.contains("override CELL_THIN_TRANSPORT:bool;") {
        THIN
    } else {
        &[]
    }
}

fn fixture(case: usize) -> PreparedScene {
    assert!(case < 4);
    let geometry = DecodedPrimitive {
        positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: Some(vec![[0., 0., 1.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        colors: Some(vec![[1., 1., 1., 0.85]; 4]),
        texcoords: vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]],
        joints: None,
        weights: None,
    };
    let mut scene = TraceScene {
        name: format!("legacy opaque fixture {case}"),
        meshes: vec![TraceMesh {
            name: "quad".into(),
            geometry,
        }],
        ..Default::default()
    };
    scene.materials = vec![
        TraceMaterial {
            base_color: [0.6, 0.3, 0.15, 1.],
            roughness: 0.35,
            double_sided: true,
            ..Default::default()
        },
        TraceMaterial {
            base_color: [0.15, 0.6, 0.4, 1.],
            metallic: 0.5,
            roughness: 0.55,
            double_sided: true,
            ..Default::default()
        },
        TraceMaterial {
            base_color: [0.7, 0.5, 0.2, 1.],
            metallic: 1.,
            roughness: 0.2,
            double_sided: true,
            ..Default::default()
        },
        TraceMaterial {
            emissive: [3., 1., 0.4],
            roughness: 0.5,
            double_sided: true,
            ..Default::default()
        },
    ];
    for (material, x, y, z, scale) in [
        (0, -0.65, 0., 0., 0.6),
        (1, 0.65, 0., 0.1, 0.6),
        (2, 0., -0.75, 0.2, 0.4),
        (3, 0., 0.85, 0.4, 0.15),
    ] {
        let mut world = IDENTITY;
        world[0][0] = scale;
        world[1][1] = scale;
        world[3][0] = x;
        world[3][1] = y;
        world[3][2] = z;
        scene.instances.push(TraceInstance {
            mesh: 0,
            material,
            world,
        });
    }
    scene.lights = vec![
        TraceLight::Rectangle {
            corner: [-0.4, 0.5, 1.5],
            u: [0.8, 0., 0.],
            v: [0., -0.3, 0.],
            radiance: [2., 1.5, 1.],
        },
        TraceLight::Point {
            position: [1., 1., 2.],
            intensity: [1., 2., 3.],
            range: Some(8.),
        },
    ];
    scene.environment = TraceEnvironment {
        width: 4,
        height: 2,
        pixels: vec![
            [0.05; 3],
            [2., 0.3, 0.1],
            [0.1, 0.2, 0.5],
            [0.03; 3],
            [0.1; 3],
            [0.2; 3],
            [0.04; 3],
            [0.05; 3],
        ],
        intensity: 1.,
        rotation: 0.17,
    };
    if case == 1 || case == 2 {
        let tex = |base: Vec<u8>, mip: Vec<u8>| TraceTexture::Authored {
            mips: vec![
                DecodedTextureMip {
                    width: 2,
                    height: 2,
                    pixels: TexturePixels::Rgba8Unorm(base),
                },
                DecodedTextureMip {
                    width: 1,
                    height: 1,
                    pixels: TexturePixels::Rgba8Unorm(mip),
                },
            ],
        };
        scene.textures = vec![
            tex(
                vec![
                    255, 128, 64, 255, 64, 255, 128, 0, 128, 64, 255, 0, 255, 255, 255, 255,
                ],
                vec![128, 128, 128, 128],
            ),
            tex(
                vec![
                    128, 180, 230, 255, 150, 128, 240, 255, 100, 130, 240, 255, 128, 120, 250, 255,
                ],
                vec![128, 128, 240, 255],
            ),
            tex(vec![0, 120, 180, 255].repeat(4), vec![0, 180, 100, 255]),
        ];
        let binding = |texture| TraceTextureBinding {
            texture,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.125, -0.0625],
                scale: [4., 4.],
                rotation: 0.17,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::MirroredRepeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: Some(FilterMode::Linear),
            },
        };
        scene.materials[0].alpha_cutoff = Some(0.4);
        scene.materials[0].maps = [Some(binding(0)), Some(binding(2)), Some(binding(1)), None];
        scene.materials[1].alpha_blend = true;
        scene.materials[1].base_color[3] = 0.55;
        scene.materials[1].maps = [Some(binding(0)), None, Some(binding(1)), None];
    }
    if case == 3 {
        scene.environment.pixels.fill([0.; 3]);
        scene.materials[3].emissive = [0.; 3];
        scene.lights.clear();
    }
    prepare(&scene).unwrap()
}
fn case_settings(case: usize) -> TraceSettings {
    let mut settings = TraceSettings {
        seed: 137,
        max_bounces: 6,
        diffuse_bounces: 6,
        glossy_bounces: 6,
        roulette_start: 3,
        ..Default::default()
    };
    if case == 2 {
        settings.sampling = cell_3d::render_recipe::RecipeSampling::Sobol4;
        settings.mask_filter = cell_3d::render_recipe::RecipeMaskFilter::PrimaryBase;
        settings.normal_filter = cell_3d::render_recipe::RecipeNormalFilter::UnitMeanVmfGgx;
    }
    settings
}
fn camera(scene: &PreparedScene) -> TraceCamera {
    let origin = scene.origin();
    TraceCamera {
        position: [
            (-origin[0]) as f32,
            (-origin[1]) as f32,
            (3. - origin[2]) as f32,
        ],
        target: [
            (-origin[0]) as f32,
            (-origin[1]) as f32,
            (-origin[2]) as f32,
        ],
        near: 0.01,
        far: Some(10.),
        ..Default::default()
    }
}
// Historical test adapter only. It never mutates PreparedScene or any shader.
// The old source consumes 30 records, so uploading the current 32-record stride
// would be an invalid comparison even when both new coating records are disabled.
struct Legacy30Pack {
    rows: Vec<[u32; 4]>,
    replacement_scene_slot: usize,
    current_offsets: [u32; 4],
    old_offsets: [u32; 4],
}
impl Legacy30Pack {
    fn new(scene: &PreparedScene, abi: TraceAbi) -> Result<Self, String> {
        if crate::pathtrace::prepare::MATERIAL_RECORDS != 32
            || crate::pathtrace::prepare::MATERIAL_BYTES != 512
            || scene.materials.is_empty()
        {
            return Err("legacy adapter requires the declared nonempty Material32 input".into());
        }
        if scene.has_clearcoat() || scene.materials.iter().any(|m| m.coat_factors[0] != 0.) {
            return Err("active coat cannot be represented by historical Material30".into());
        }
        let material_rows: &[[u32; 4]] = bytemuck::cast_slice(&scene.materials);
        let count = scene.materials.len();
        let start = scene.record_offsets[2] as usize;
        let end = scene.record_offsets[3] as usize;
        if end.checked_sub(start) != count.checked_mul(32)
            || scene.records.get(start..end) != Some(material_rows)
        {
            return Err("typed and packed current material records differ".into());
        }
        let removed = count.checked_mul(2).ok_or("legacy stride overflow")?;
        let old_len = match abi {
            TraceAbi::Compact4 => scene.records.len().checked_sub(removed),
            TraceAbi::Extended8 => count.checked_mul(30),
        }
        .ok_or("legacy record length overflow")?;
        let bytes = old_len
            .checked_mul(16)
            .ok_or("legacy record byte overflow")?;
        if bytes > UPLOAD_CAP {
            return Err("legacy replacement exceeds fixed 32Ki upload cap".into());
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(old_len)
            .map_err(|_| "legacy record allocation failed")?;
        if rows.capacity() != old_len {
            return Err("legacy record capacity differs from admission".into());
        }
        if abi == TraceAbi::Compact4 {
            rows.extend_from_slice(&scene.records[..start]);
        }
        for material in material_rows.chunks_exact(32) {
            rows.extend_from_slice(&material[..30]);
        }
        if abi == TraceAbi::Compact4 {
            rows.extend_from_slice(&scene.records[end..]);
        }
        if rows.len() != old_len {
            return Err("legacy record packing length mismatch".into());
        }
        let mut old_offsets = scene.record_offsets;
        old_offsets[3] = u32::try_from(
            end.checked_sub(removed)
                .ok_or("legacy light offset underflow")?,
        )
        .map_err(|_| "legacy light offset overflow")?;
        Ok(Self {
            rows,
            replacement_scene_slot: if abi == TraceAbi::Compact4 { 1 } else { 3 },
            current_offsets: scene.record_offsets,
            old_offsets,
        })
    }
    fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.rows)
    }
    fn uniform(&self, current: &TraceUniform) -> Result<TraceUniform, String> {
        if current.record_offsets != self.current_offsets || current.sampling[3] != 0 {
            return Err("legacy uniform differs from captured current opaque scene".into());
        }
        let mut old = *current;
        old.record_offsets[3] = self.old_offsets[3];
        let changed = std::mem::offset_of!(TraceUniform, record_offsets) + 12;
        let (a, b) = (bytemuck::bytes_of(current), bytemuck::bytes_of(&old));
        if a[..changed] != b[..changed] || a[changed + 4..] != b[changed + 4..] {
            return Err("legacy adapter changed uniform fields beyond light record start".into());
        }
        Ok(old)
    }
}
fn legacy30_dispatch(
    tracer: &PathTracer,
    uniforms: &[TraceUniform],
    source: &str,
    path: &Path,
    prefix: &str,
) -> Result<Vec<u8>, String> {
    use wgpu::util::DeviceExt;
    let abi = tracer.actual_abi;
    let legacy = Legacy30Pack::new(&tracer.scene, abi)?;
    let device = tracer.domain.device();
    let queue = tracer.domain.queue();
    let resident = tracer
        .scene_buffers
        .iter()
        .map(|b| b.buffer.size() as usize)
        .sum::<usize>();
    let comparison = resident
        .checked_add(legacy.bytes().len())
        .and_then(|n| {
            n.checked_add(6 * CURRENT_PIXEL_BYTES + 2 * std::mem::size_of::<TraceUniform>())
        })
        .ok_or("legacy GPU payload overflow")?;
    let upload = resident
        .checked_add(3 * CURRENT_PIXEL_BYTES + UPLOAD_CAP)
        .ok_or("legacy GPU upload overflow")?;
    if upload.max(comparison) > LIMIT {
        return Err("legacy30 actual payload exceeds fixed512Ki cap".into());
    }
    write(
        path,
        &format!("{prefix}-layout.txt"),
        format!(
            "test_only=true old_material_records=30 current_material_records=32 old_source_sha={} replacement_slot={} replacement_bytes={} current_offsets={:?} old_offsets={:?} changed_uniform_field=record_offsets.w borrowed_other_scene_buffers=true scene_resident={} gpu_upper={} limit={} upload_cap={} driveropaqueexcluded=true",
            hash(source.as_bytes()),
            legacy.replacement_scene_slot,
            legacy.bytes().len(),
            legacy.current_offsets,
            legacy.old_offsets,
            resident,
            upload.max(comparison),
            LIMIT,
            UPLOAD_CAP
        ),
    );
    write(
        path,
        &format!("{prefix}-material30-buffer.bin"),
        legacy.bytes(),
    );
    let replacement = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("test-only historical Material30 replacement"),
        contents: legacy.bytes(),
        usage: wgpu::BufferUsages::STORAGE,
    });
    if replacement.size() as usize != legacy.bytes().len() {
        return Err("legacy GPU replacement size differs from admission".into());
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pinned untouched historical Material30"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&tracer.trace.resource.layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&layout),
        module: &module,
        entry_point: Some("trace_main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: opaque_constants(source),
            ..Default::default()
        },
        cache: None,
    });
    let zeros = vec![0u8; PIXEL_BYTES];
    write(path, &format!("{prefix}-initial-pixels.bin"), &zeros);
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &zeros,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    for (index, captured) in uniforms.iter().enumerate() {
        let uniform = legacy.uniform(captured)?;
        write(
            path,
            &format!("{prefix}-uniform30-{index}.bin"),
            bytemuck::bytes_of(&uniform),
        );
        let u = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut bindings = TraceDispatchBindings::new(abi, &u, &tracer.scene_buffers, &output)?;
        bindings.entries[legacy.replacement_scene_slot + 1].resource =
            replacement.as_entire_binding();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &tracer.trace.resource.layout,
            entries: bindings.as_slice(),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(4, 1, 1);
        }
        queue.submit([encoder.finish()]);
        wait(device)?;
        // Preserve each actual sweep for locating arithmetic versus accumulation
        // differences. This observes the frozen historical program unchanged.
        let _ = raw(
            device,
            queue,
            &output,
            path,
            &format!("{prefix}-after-wave-{index}"),
        )?;
    }
    raw(device, queue, &output, path, prefix)
}

fn payload_upper(scene: &PreparedScene, abi: TraceAbi) -> usize {
    let mut resident = 0usize;
    for (slot, minimum) in scene_minimum_bytes(abi).iter().enumerate() {
        resident = resident
            .checked_add(scene.gpu_scene_bytes(abi, slot).len().max(*minimum))
            .unwrap();
    }
    // Stage uploads are serialized and retired before another upload encoder.
    // Three full Pixel arrays conservatively dominate the real accumulation +
    // initial two 96-byte presentation buffers during this upload-only phase.
    let upload_peak = resident
        .checked_add(3 * CURRENT_PIXEL_BYTES + UPLOAD_CAP)
        .unwrap();
    let legacy_bytes = Legacy30Pack::new(scene, abi).unwrap().bytes().len();
    let comparison_peak = resident
        .checked_add(legacy_bytes)
        .unwrap()
        .checked_add(6 * CURRENT_PIXEL_BYTES + 2 * std::mem::size_of::<TraceUniform>())
        .unwrap();
    let bytes = upload_peak.max(comparison_peak);
    assert!(bytes <= LIMIT);
    bytes
}
fn upload_budget() -> FrameResourceBudget {
    FrameResourceBudget::new(crate::core::frame_resources::FrameResourceLimits {
        cpu_prepare_bytes: UPLOAD_CAP as u64,
        upload_bytes: UPLOAD_CAP as u64,
    })
}
fn raw_pixels(bytes: &[u8]) -> impl Iterator<Item = Pixel> + '_ {
    assert_eq!(bytes.len(), PIXEL_BYTES);
    bytes
        .chunks_exact(std::mem::size_of::<Pixel>())
        .map(bytemuck::pod_read_unaligned::<Pixel>)
}
struct BinaryAfter {
    binary: PathBuf,
    path: PathBuf,
}
impl Drop for BinaryAfter {
    fn drop(&mut self) {
        if let Ok(bytes) = std::fs::read(&self.binary) {
            let _ = std::fs::write(self.path.join("binary-after.sha256"), hash(&bytes));
        }
    }
}

#[test]
fn pinned_historical_producers_and_candidate96_trace_main_validate_both_abis_without_gpu() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        if let Ok(directory) = std::env::var("CELL_ACCUMULATION_SOURCE_PROOF") {
            let directory = Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            for (role, source) in [
                (
                    "historical-material32-v8-pixel80",
                    material32_v8_source(abi),
                ),
                ("candidate-pixel96", current_source(abi)),
            ] {
                write(directory, &format!("{abi:?}-{role}.wgsl"), source);
                write(
                    directory,
                    &format!("{abi:?}-{role}.sha256"),
                    hash(source.as_bytes()),
                );
            }
        }
        for (source, expected_stride) in [
            (old_source(abi), HISTORICAL_PIXEL_BYTES),
            (material30_v7_source(abi), HISTORICAL_PIXEL_BYTES),
            (material32_v8_source(abi), HISTORICAL_PIXEL_BYTES),
            (current_source(abi), ACCUMULATION_PIXEL_BYTES),
        ] {
            let parsed = wgpu::naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&parsed)
            .unwrap();
            assert!(parsed.entry_points.iter().any(|e| e.name == "trace_main"));
            let pixel = parsed
                .types
                .iter()
                .find(|(_, ty)| ty.name.as_deref() == Some("Pixel"))
                .expect("actual source Pixel declaration")
                .1;
            let wgpu::naga::TypeInner::Struct { members, span } = &pixel.inner else {
                panic!("actual source Pixel must remain a struct");
            };
            assert_eq!(*span as usize, expected_stride);
            let offsets: Vec<_> = members.iter().map(|m| m.offset).collect();
            assert_eq!(&offsets[..5], &[0, 16, 32, 48, 64]);
            assert_eq!(members.len(), expected_stride / 16);
            if expected_stride == ACCUMULATION_PIXEL_BYTES {
                assert_eq!(members[5].name.as_deref(), Some("compensation"));
                assert_eq!(members[5].offset, HISTORICAL_PIXEL_BYTES as u32);
            }
        }
    }
}
#[test]
fn four_fixed_opaque_cases_and_disabled_capture_have_bounded_payloads() {
    assert_eq!(std::mem::size_of::<TraceUniform>(), 256);
    assert_eq!(std::mem::size_of::<Pixel>(), 80);
    for case in 0..4 {
        let scene = fixture(case);
        validate_settings(case_settings(case)).unwrap();
        crate::pathtrace::camera::frame(camera(&scene), 16, 16).unwrap();
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            println!(
                "case{case} {abi:?} payload_upper={}",
                payload_upper(&scene, abi)
            );
        }
    }
    assert_eq!(upload_budget().limits().upload_bytes, UPLOAD_CAP as u64);
    let bytes = vec![0u8; PIXEL_BYTES + 1];
    assert_eq!(raw_pixels(&bytes[1..]).count(), PIXELS);
    use std::fmt::Write;
    let mut prefix = FixedMessage::default();
    prefix.write_str(&"a".repeat(511)).unwrap();
    prefix.write_str("中").unwrap();
    prefix.write_str("ignored").unwrap();
    assert_eq!(prefix.len, 511);
    assert!(prefix.truncated);
    CAPTURE.with(|c| assert!(c.borrow().is_none()));
    capture_uniform(&TraceUniform::zeroed());
    CAPTURE.with(|c| assert!(c.borrow().is_none()));
}
#[test]
fn material32_to30_adapter_preserves_prefix_light_tail_and_only_uniform_light_start() {
    for case in 0..4 {
        let scene = fixture(case);
        let compact = Legacy30Pack::new(&scene, TraceAbi::Compact4).unwrap();
        let extended = Legacy30Pack::new(&scene, TraceAbi::Extended8).unwrap();
        let start = scene.record_offsets[2] as usize;
        let old_end = compact.old_offsets[3] as usize;
        let new_end = scene.record_offsets[3] as usize;
        assert_eq!(new_end - old_end, 2 * scene.materials.len());
        assert_eq!(&compact.rows[..start], &scene.records[..start]);
        assert_eq!(&compact.rows[start..old_end], extended.rows.as_slice());
        assert_eq!(&compact.rows[old_end..], &scene.records[new_end..]);
        for (old, current) in extended.rows.chunks_exact(30).zip(scene.materials.iter()) {
            let current: &[[u32; 4]] = bytemuck::cast_slice(std::slice::from_ref(current));
            assert_eq!(old, &current[..30]);
            assert_eq!(f32::from_bits(current[30][0]), 0.);
        }
        let mut uniform = TraceUniform::zeroed();
        uniform.record_offsets = scene.record_offsets;
        uniform.image = [16, 16, 0, 256];
        uniform.settings = [137, 6, 6, 6];
        let old = compact.uniform(&uniform).unwrap();
        assert_eq!(&old.record_offsets[..3], &uniform.record_offsets[..3]);
        assert_eq!(old.record_offsets[3] as usize, old_end);
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            assert!(payload_upper(&scene, abi) <= LIMIT);
        }
    }
    let mut active = fixture(0);
    active.materials[0].coat_factors[0] = 0.25;
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        assert!(Legacy30Pack::new(&active, abi).is_err());
    }
    let mut inconsistent = fixture(0);
    let first = inconsistent.record_offsets[2] as usize;
    inconsistent.records[first][0] ^= 1;
    assert!(Legacy30Pack::new(&inconsistent, TraceAbi::Compact4).is_err());
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        assert_eq!(opaque_constants(old_source(abi)), &[]);
        assert_eq!(
            opaque_constants(material30_v7_source(abi)),
            &[("CELL_THIN_TRANSPORT", 0.)]
        );
        assert_eq!(
            opaque_constants(current_source(abi)),
            &[("CELL_THIN_TRANSPORT", 0.), ("CELL_COAT_TRANSPORT", 0.)]
        );
    }
}

#[derive(Clone)]
struct FixedMessage {
    bytes: [u8; 512],
    len: usize,
    truncated: bool,
}
impl Default for FixedMessage {
    fn default() -> Self {
        Self {
            bytes: [0; 512],
            len: 0,
            truncated: false,
        }
    }
}
impl std::fmt::Write for FixedMessage {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.truncated {
            return Ok(());
        }
        let mut n = text.len().min(512 - self.len);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        self.truncated = n < text.len();
        Ok(())
    }
}
impl FixedMessage {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    fn debug(value: &impl std::fmt::Debug) -> Self {
        let mut out = Self::default();
        std::fmt::write(&mut out, format_args!("{value:?}")).unwrap();
        out
    }
}
#[derive(Clone, Default)]
struct FixedErrors {
    count: u64,
    first: FixedMessage,
}
impl FixedErrors {
    fn record(&mut self, error: &impl std::fmt::Debug) {
        if self.count == 0 {
            self.first = FixedMessage::debug(error);
        }
        self.count = self.count.saturating_add(1);
    }
}
fn write(path: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(path.join(name), bytes).unwrap();
}
fn output_dir() -> PathBuf {
    let label = std::env::var("CELL_INTERVAL_LEGACY_RAW_RUN")
        .expect("fresh explicit run label, e.g. gpu-01");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    std::fs::create_dir_all(ROOT).unwrap();
    let path = Path::new(ROOT).join(label);
    std::fs::create_dir(&path).expect("never overwrite raw evidence");
    path
}
fn wait(device: &wgpu::Device) -> Result<(), String> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .map(|_| ())
        .map_err(|e| FixedMessage::debug(&e).text().to_owned())
}

fn domain(slots: u32, path: &Path) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .unwrap();
        write(
            path,
            &format!("adapter-{slots}.txt"),
            format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
        );
        let mut profile = crate::core::device_profile::for_adapter(
            &adapter,
            crate::core::device_profile::GpuRequirements {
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
fn raw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    path: &Path,
    name: &str,
) -> Result<Vec<u8>, String> {
    let storage_bytes = buffer.size() as usize;
    if storage_bytes != PIXEL_BYTES && storage_bytes != CURRENT_PIXEL_BYTES {
        return Err("raw pixel storage has an unknown stride".into());
    }
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: storage_bytes as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, storage_bytes as u64);
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    staging
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    let poll = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(30)),
    });
    let mapped = receive.recv_timeout(std::time::Duration::from_secs(5));
    write(
        path,
        &format!("{name}-map.txt"),
        format!(
            "poll={} map={}",
            FixedMessage::debug(&poll).text(),
            FixedMessage::debug(&mapped).text()
        ),
    );
    if !poll.is_ok() || !matches!(mapped, Ok(Ok(()))) {
        return Err("raw map stage saved".into());
    }
    let view = match staging.slice(..).get_mapped_range() {
        Ok(view) => view,
        Err(e) => {
            write(
                path,
                &format!("{name}-range-error.txt"),
                FixedMessage::debug(&e).text(),
            );
            return Err("range failure saved".into());
        }
    };
    let out = if storage_bytes == CURRENT_PIXEL_BYTES {
        write(path, &format!("{name}-storage96.bin"), &view);
        let compensation: Vec<u8> = view
            .chunks_exact(ACCUMULATION_PIXEL_BYTES)
            .flat_map(|record| record[HISTORICAL_PIXEL_BYTES..].iter().copied())
            .collect();
        write(path, &format!("{name}-compensation16.bin"), &compensation);
        storage_wire::project_fields(&view, ACCUMULATION_PIXEL_BYTES)
    } else {
        view.to_vec()
    };
    write(path, &format!("{name}.bin"), &out);
    drop(view);
    staging.unmap();
    Ok(out)
}
#[test]
#[ignore = "actual old/current compiled trace_main; Root source freeze and exclusive GPU window required"]
// This frozen compatibility oracle remains unchanged. The 2026-10-18 finite-light
// visibility fix intentionally corrects self-occluded RGB in cases 0..2; this
// original gate still fails there. Run shadow_endpoint_diagnostic separately for
// full Pixel96 replay identity and independent endpoint-event geometry evidence.
// See docs/development/path-tracing-shadow-endpoint-2026-10-18.md.
fn old_v4_and_current_integrated_trace_main_full_raw_pixels_are_bitwise_equal() {
    compare_material30_with_current32(false);
}
#[test]
#[ignore = "pinned Material30 v7 versus actual Material32 Job; Root exclusive GPU and source freeze"]
fn material30_v7_and_neutral_material32_job_full_pixel80_are_bitwise_equal() {
    compare_material30_with_current32(true);
}
fn compare_material30_with_current32(v7: bool) {
    let path = if v7 {
        let label = std::env::var("CELL_CLEARCOAT_NEUTRAL32_RUN")
            .expect("fresh explicit neutral32 run label");
        assert!(
            !label.is_empty()
                && label.len() <= 64
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        );
        std::fs::create_dir_all(NEUTRAL32_ROOT).unwrap();
        let path = Path::new(NEUTRAL32_ROOT).join(label);
        std::fs::create_dir(&path).expect("never overwrite Material30/32 evidence");
        path
    } else {
        output_dir()
    };
    let binary = std::env::current_exe().unwrap();
    let before = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    let _binary_after = BinaryAfter {
        binary: binary.clone(),
        path: path.clone(),
    };
    write(
        &path,
        "test-source.rs",
        include_bytes!("thin_interval_legacy_raw_tests.rs"),
    );
    let mut all = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let domain = domain(slots, &path);
        let device = domain.device();
        let queue = domain.queue();
        let errors = Arc::new(Mutex::new(FixedErrors::default()));
        let cb = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| cb.lock().unwrap().record(&e)));
        for case in 0..4 {
            let prefix = format!("{abi:?}-{case}");
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let scene = Arc::new(fixture(case));
            write(
                &path,
                &format!("{prefix}-case.txt"),
                format!(
                    "case={case} size=16x16 spp=2 seed=137 camera={:?} settings={:?} sourceorigin={:?} payloadupper={} limit={LIMIT}",
                    camera(&scene),
                    case_settings(case),
                    scene.origin(),
                    payload_upper(&scene, abi)
                ),
            );
            for slot in 0..scene_minimum_bytes(abi).len() {
                write(
                    &path,
                    &format!("{prefix}-scene-{slot}.bin"),
                    scene.gpu_scene_bytes(abi, slot),
                );
            }
            let mut stage = "current constructor";
            let attempted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> Result<(Vec<u8>, Vec<u8>, Vec<u8>), String> {
                    let mut job = crate::pathtrace::job::RenderJob::new_with_abi(
                        domain.clone(),
                        scene.clone(),
                        camera(&scene),
                        16,
                        16,
                        2,
                        abi,
                    )?;
                    job.settings = case_settings(case);
                    job.tile_pixels = 256;
                    job.presentation_enabled = false;
                    job.qualify_static_recipe_profile_with_no_wake_frames(
                        upload_budget().limits(),
                    )?;
                    let capture = Capture::begin();
                    let mut first_sweep_saved = false;
                    let start = std::time::Instant::now();
                    while !job.is_complete() {
                        if start.elapsed() >= std::time::Duration::from_secs(30) {
                            return Err("current32 Job timeout".into());
                        }
                        stage = "current32 Job retire";
                        wait(device)?;
                        job.retire_completed()?;
                        if job.completed_spp() == 1 && !first_sweep_saved {
                            let _ = raw(
                                device,
                                queue,
                                job.tracer.accumulation.single_buffer(),
                                &path,
                                &format!("{prefix}-current-after-wave-0"),
                            )?;
                            first_sweep_saved = true;
                        }
                        if !job.needs_encode() {
                            continue;
                        }
                        let mut encoder = device.create_command_encoder(&Default::default());
                        let mut pins = domain.new_frame().map_err(|e| e.to_string())?;
                        let mut budget = job.new_static_recipe_frame()?;
                        stage = "current32 Job encode";
                        if let Some(batch) =
                            job.encode_next(&mut encoder, &mut pins, &mut budget)?
                        {
                            if budget.stats().dynamic_upload_reserved_bytes > UPLOAD_CAP as u64 {
                                return Err("Job upload exceeds fixed32Ki cap".into());
                            }
                            write(
                                &path,
                                &format!(
                                    "{prefix}-upload-{}-{}.txt",
                                    job.completed_spp(),
                                    job.tracer.uploaded
                                ),
                                format!(
                                    "sampling={} dynamicupload={} uploaded={} uploadtotal={} cap={UPLOAD_CAP}",
                                    batch.sampling_tile().is_some(),
                                    budget.stats().dynamic_upload_reserved_bytes,
                                    job.tracer.uploaded,
                                    job.tracer.upload_total
                                ),
                            );
                            domain
                                .submit_tracked(encoder.finish(), pins)
                                .map_err(|e| e.to_string())?;
                            drop(budget.take_readback_signals());
                            domain
                                .queue()
                                .on_submitted_work_done(batch.into_completion());
                        }
                    }
                    job.validate_static_recipe_for_export()?;
                    let tracer = &job.tracer;
                    if tracer.compiled_transport().is_coated()
                        || tracer.compiled_transport().is_thin()
                    {
                        return Err(
                            "neutral current32 Job compiled a non-opaque specialization".into()
                        );
                    }
                    let uniforms = capture.finish();
                    if uniforms.len() != 2 {
                        return Err("capture count differs from actual two samples".into());
                    }
                    for (index, u) in uniforms.iter().enumerate() {
                        if u.image != [16, 16, 0, 256] || u.settings[0] != 137 {
                            return Err(
                                "captured actual uniform differs from fixed workload".into()
                            );
                        }
                        write(
                            &path,
                            &format!("{prefix}-uniform-{index}.bin"),
                            bytemuck::bytes_of(u),
                        );
                    }
                    stage = "current readback";
                    let current = raw(
                        device,
                        queue,
                        tracer.accumulation.single_buffer(),
                        &path,
                        &format!("{prefix}-current"),
                    )?;
                    let historical = if v7 {
                        material30_v7_source(abi)
                    } else {
                        old_source(abi)
                    };
                    write(&path, &format!("{abi:?}-old.wgsl"), historical);
                    write(&path, &format!("{abi:?}-current.wgsl"), current_source(abi));
                    stage = "historical Material30 dispatch with repacked inputs";
                    let old = legacy30_dispatch(
                        tracer,
                        &uniforms,
                        historical,
                        &path,
                        &format!("{prefix}-old"),
                    )?;
                    stage = "pinned Material32 v8 dispatch with unchanged inputs";
                    let v8_source = material32_v8_source(abi);
                    write(&path, &format!("{abi:?}-material32-v8.wgsl"), v8_source);
                    let constants = material32_v8_neutral_constants(tracer.compiled_transport());
                    write(
                        &path,
                        &format!("{prefix}-material32-v8-constants.txt"),
                        format!(
                            "archived formal neutral Job capability={:?} explicit={constants:?}; SOLID=false matches its original false default",
                            tracer.compiled_transport()
                        ),
                    );
                    let v8 = prototype_dispatch(
                        tracer,
                        &uniforms,
                        v8_source,
                        true,
                        Some(constants),
                        &path,
                        &format!("{prefix}-material32-v8"),
                    )?;
                    drop(job);
                    Ok((current, old, v8))
                },
            ));
            let i = pollster::block_on(internal.pop());
            let o = pollster::block_on(oom.pop());
            let v = pollster::block_on(validation.pop());
            let error = errors.lock().unwrap().clone();
            write(
                &path,
                &format!("{prefix}-errors.txt"),
                format!(
                    "validation={} oom={} internal={} count={} first={} truncated={}",
                    FixedMessage::debug(&v).text(),
                    FixedMessage::debug(&o).text(),
                    FixedMessage::debug(&i).text(),
                    error.count,
                    error.first.text(),
                    error.first.truncated
                ),
            );
            let (current, old, v8) = match attempted {
                Ok(Ok(pair)) => pair,
                failure => {
                    let reason = match failure {
                        Ok(Err(message)) => FixedMessage::debug(&message),
                        Err(payload) => {
                            if let Some(message) = payload.downcast_ref::<String>() {
                                FixedMessage::debug(message)
                            } else if let Some(message) = payload.downcast_ref::<&str>() {
                                FixedMessage::debug(message)
                            } else {
                                FixedMessage::debug(&"non-string panic")
                            }
                        }
                        _ => unreachable!(),
                    };
                    write(
                        &path,
                        &format!("{prefix}-stage-error.txt"),
                        format!(
                            "stage={stage} reason={} truncated={}",
                            reason.text(),
                            reason.truncated
                        ),
                    );
                    panic!("bounded stage/scopes captured before raw gate failure");
                }
            };
            let lighting = if case == 3 {
                raw_pixels(&current).all(|p| p.sum[..3].iter().all(|v| *v == 0.))
            } else {
                raw_pixels(&current).any(|p| p.sum[..3].iter().any(|v| *v > 0.))
            };
            let counts = raw_pixels(&current).all(|p| p.count[0] == 2);
            let finite = raw_pixels(&current).all(|p| {
                p.sum
                    .iter()
                    .chain(p.albedo.iter())
                    .chain(p.normal.iter())
                    .chain(p.catcher.iter())
                    .all(|f| f.is_finite())
            });
            let coverage = raw_pixels(&current).any(|p| p.normal[..3].iter().any(|v| *v != 0.));
            let pass = old == current
                && v8 == current
                && counts
                && raw_pixels(&current).all(|p| p.count[2] == 0)
                && lighting
                && finite
                && coverage
                && v.is_none()
                && o.is_none()
                && i.is_none()
                && error.count == 0;
            all &= pass;
            verdict += &format!(
                "{prefix} bytes_equal={} material32_v8_equal={} counts2={counts} finite={finite} lighting={lighting} nonzero_guides={coverage} pass={pass} oldsha={} currentsha={}\n",
                old == current,
                v8 == current,
                hash(&old),
                hash(&current)
            );
            write(&path, "partial-verdict.txt", &verdict);
        }
    }
    let after = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}pass={all} binary_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(all, "all old/current raw saved before assertions");
}

// Test-only prototype: one canonical current source, one immutable override.
// Never registers a production cache key or supplies old sources to a real Job.
fn specialized_opaque_source(abi: TraceAbi) -> String {
    let current = current_source(abi);
    assert_eq!(
        current
            .matches("override CELL_THIN_TRANSPORT:bool;")
            .count(),
        1
    );
    assert_eq!(
        current
            .matches("override CELL_COAT_TRANSPORT:bool;")
            .count(),
        1
    );
    current.to_owned()
}
#[test]
fn test_only_opaque_override_resolves_both_abis_without_gpu() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = specialized_opaque_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
        let info = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        let constants = wgpu::naga::back::PipelineConstants::from_iter(
            opaque_constants(&text)
                .iter()
                .map(|(name, value)| ((*name).to_owned(), *value)),
        );
        let (resolved, _) = wgpu::naga::back::pipeline_constants::process_overrides(
            &module,
            &info,
            Some((wgpu::naga::ShaderStage::Compute, "trace_main")),
            &constants,
        )
        .unwrap();
        // Naga30 keeps override declarations as metadata, despite the helper's
        // doc comment; executable Override expressions become actual constants.
        for (name, _) in opaque_constants(&text) {
            let constant = resolved
                .constants
                .iter()
                .find(|(_, c)| c.name.as_deref() == Some(*name))
                .unwrap()
                .1;
            assert!(matches!(
                resolved.global_expressions[constant.init],
                wgpu::naga::Expression::Literal(wgpu::naga::Literal::Bool(false))
            ));
        }
        assert!(
            resolved
                .global_expressions
                .iter()
                .all(|(_, e)| !matches!(e, wgpu::naga::Expression::Override(_)))
        );
        assert!(resolved.functions.iter().all(|(_, f)| {
            f.expressions
                .iter()
                .all(|(_, e)| !matches!(e, wgpu::naga::Expression::Override(_)))
        }));
        assert!(resolved.entry_points.iter().all(|ep| {
            ep.function
                .expressions
                .iter()
                .all(|(_, e)| !matches!(e, wgpu::naga::Expression::Override(_)))
        }));
        assert_eq!(resolved.entry_points.len(), 1);
        assert_eq!(resolved.entry_points[0].name, "trace_main");
        let scene = fixture(0);
        let resident = scene_minimum_bytes(abi)
            .iter()
            .enumerate()
            .map(|(slot, min)| scene.gpu_scene_bytes(abi, slot).len().max(*min))
            .sum::<usize>();
        let upload_peak = resident + 3 * CURRENT_PIXEL_BYTES + UPLOAD_CAP;
        let compare_peak = resident
            + Legacy30Pack::new(&scene, abi).unwrap().bytes().len()
            + 7 * CURRENT_PIXEL_BYTES
            + 2 * std::mem::size_of::<TraceUniform>();
        assert!(upload_peak.max(compare_peak) <= LIMIT);
        println!(
            "{abi:?} test-only specialization GPU upper={}",
            upload_peak.max(compare_peak)
        );
    }
}
fn prototype_dispatch(
    tracer: &PathTracer,
    uniforms: &[TraceUniform],
    shader_source: &str,
    specialized: bool,
    constants_override: Option<&[(&str, f64)]>,
    path: &Path,
    prefix: &str,
) -> Result<Vec<u8>, String> {
    use wgpu::util::DeviceExt;
    if shader_source.contains("const MATERIAL_RECORDS:u32=30u;") {
        return legacy30_dispatch(tracer, uniforms, shader_source, path, prefix);
    }
    let device = tracer.domain.device();
    let queue = tracer.domain.queue();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("test-only canonical override prototype"),
        source: wgpu::ShaderSource::Wgsl(shader_source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&tracer.trace.resource.layout)],
        immediate_size: 0,
    });
    let constants = constants_override.unwrap_or_else(|| opaque_constants(shader_source));
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("trace_main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: if specialized { constants } else { &[] },
            ..Default::default()
        },
        cache: None,
    });
    let storage_bytes = if shader_source.contains("compensation:vec4<f32>") {
        CURRENT_PIXEL_BYTES
    } else {
        PIXEL_BYTES
    };
    let zeros = vec![0u8; storage_bytes];
    write(path, &format!("{prefix}-initial-pixels.bin"), &zeros);
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &zeros,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    for (index, uniform) in uniforms.iter().enumerate() {
        write(
            path,
            &format!("{prefix}-uniform-{index}.bin"),
            bytemuck::bytes_of(uniform),
        );
        let u = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bindings =
            TraceDispatchBindings::new(tracer.actual_abi, &u, &tracer.scene_buffers, &output)?;
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &tracer.trace.resource.layout,
            entries: bindings.as_slice(),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(4, 1, 1);
        }
        queue.submit([encoder.finish()]);
        wait(device)?;
        // Preserve each actual sweep for locating arithmetic versus accumulation
        // differences. This observes the frozen historical program unchanged.
        let _ = raw(
            device,
            queue,
            &output,
            path,
            &format!("{prefix}-after-wave-{index}"),
        )?;
    }
    raw(device, queue, &output, path, prefix)
}
#[test]
#[ignore = "test-only finite override prototype, Root source freeze and exclusive GPU window"]
fn specialized_opaque_case0_full_raw_actual_gpu() {
    let label =
        std::env::var("CELL_INTERVAL_SPECIALIZATION_RUN").expect("explicit fresh gpu-01 label");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    let root = Path::new(
        "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/transport-specialization",
    );
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(label);
    std::fs::create_dir(&path).expect("never overwrite prototype evidence");
    let binary = std::env::current_exe().unwrap();
    let before = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    let _after = BinaryAfter {
        binary: binary.clone(),
        path: path.clone(),
    };
    write(
        &path,
        "test-source.rs",
        include_bytes!("thin_interval_legacy_raw_tests.rs"),
    );
    let mut all = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let name = format!("{abi:?}-case0");
        let domain = domain(slots, &path);
        let device = domain.device();
        let errors = Arc::new(Mutex::new(FixedErrors::default()));
        let cb = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| cb.lock().unwrap().record(&e)));
        let v = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let o = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let i = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let scene = Arc::new(fixture(0));
        let specialized = specialized_opaque_source(abi);
        write(
            &path,
            &format!("{abi:?}-canonical.wgsl"),
            current_source(abi),
        );
        write(&path, &format!("{abi:?}-specialized.wgsl"), &specialized);
        write(&path, &format!("{abi:?}-old.wgsl"), old_source(abi));
        write(
            &path,
            &format!("{name}-constants.txt"),
            "CELL_THIN_TRANSPORT=false / f64 0.0; same canonical source; case0 size16x16 spp2 seed137",
        );
        for slot in 0..scene_minimum_bytes(abi).len() {
            write(
                &path,
                &format!("{name}-scene-{slot}.bin"),
                scene.gpu_scene_bytes(abi, slot),
            );
        }
        let mut stage = "actual current constructor";
        let attempted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || -> Result<(Vec<u8>, Vec<u8>, Vec<u8>), String> {
                let mut tracer =
                    PathTracer::new_with_abi(domain.clone(), scene.clone(), 16, 16, abi)?;
                let capture = Capture::begin();
                let mut samples = 0;
                let start = std::time::Instant::now();
                while samples < 2 {
                    if start.elapsed() > std::time::Duration::from_secs(30) {
                        return Err("parameter capture timeout".into());
                    }
                    stage = "actual current capture";
                    let mut encoder = device.create_command_encoder(&Default::default());
                    let mut pins = domain
                        .new_frame()
                        .map_err(|e| FixedMessage::debug(&e).text().to_owned())?;
                    let mut budget = upload_budget();
                    let sampled = tracer.encode_batch(
                        &mut encoder,
                        &mut pins,
                        &mut budget,
                        camera(&scene),
                        case_settings(0),
                        TraceTile {
                            start: 0,
                            count: 256,
                        },
                    )?;
                    if budget.stats().dynamic_upload_reserved_bytes > UPLOAD_CAP as u64 {
                        return Err("prototype staging cap exceeded".into());
                    }
                    domain
                        .submit_tracked(encoder.finish(), pins)
                        .map_err(|e| FixedMessage::debug(&e).text().to_owned())?;
                    wait(device)?;
                    samples += u32::from(sampled);
                }
                let uniforms = capture.finish();
                if uniforms.len() != 2
                    || uniforms.iter().any(|u| {
                        u.image != [16, 16, 0, 256] || u.settings[0] != 137 || u.sampling[3] != 0
                    })
                {
                    return Err("captured inputs are not the actual fixed Opaque scene".into());
                }
                let resident = tracer
                    .scene_buffers
                    .iter()
                    .map(|b| b.buffer.size() as usize)
                    .sum::<usize>();
                let upper = (resident + 3 * CURRENT_PIXEL_BYTES + UPLOAD_CAP).max(
                    resident
                        + Legacy30Pack::new(&scene, abi)?.bytes().len()
                        + 7 * CURRENT_PIXEL_BYTES
                        + 2 * std::mem::size_of::<TraceUniform>(),
                );
                if upper > LIMIT {
                    return Err("prototype actual payload exceeds512Ki".into());
                }
                write(
                    &path,
                    &format!("{name}-budget.txt"),
                    format!(
                        "resident={resident} stagecap={UPLOAD_CAP} GPUupper={upper} limit={LIMIT} driveropaqueexcluded=true"
                    ),
                );
                let current = raw(
                    device,
                    domain.queue(),
                    tracer.accumulation.single_buffer(),
                    &path,
                    &format!("{name}-unspecialized"),
                )?;
                stage = "old baseline direct pipeline";
                let old = prototype_dispatch(
                    &tracer,
                    &uniforms,
                    old_source(abi),
                    false,
                    None,
                    &path,
                    &format!("{name}-old"),
                )?;
                stage = "specialized false direct pipeline";
                let new = prototype_dispatch(
                    &tracer,
                    &uniforms,
                    &specialized,
                    true,
                    None,
                    &path,
                    &format!("{name}-specialized"),
                )?;
                Ok((old, new, current))
            },
        ));
        let ir = pollster::block_on(i.pop());
        let or = pollster::block_on(o.pop());
        let vr = pollster::block_on(v.pop());
        let er = errors.lock().unwrap().clone();
        write(
            &path,
            &format!("{name}-errors.txt"),
            format!(
                "stage={stage} validation={} oom={} internal={} count={} first={} truncated={}",
                FixedMessage::debug(&vr).text(),
                FixedMessage::debug(&or).text(),
                FixedMessage::debug(&ir).text(),
                er.count,
                er.first.text(),
                er.first.truncated
            ),
        );
        let numeric = match attempted {
            Ok(Ok((old, new, current))) => {
                let equal = old == new;
                let valid = raw_pixels(&new).all(|p| {
                    p.count[0] == 2
                        && p.count[2] == 0
                        && p.sum
                            .iter()
                            .chain(p.albedo.iter())
                            .chain(p.normal.iter())
                            .chain(p.catcher.iter())
                            .all(|v| v.is_finite())
                }) && raw_pixels(&new).any(|p| p.sum[..3].iter().any(|v| *v > 0.));
                verdict += &format!(
                    "{abi:?} strictwhole80bytes={equal} valid={valid} unspecialized_old_equal={} oldsha={} specializedsha={} unspecializedsha={}\n",
                    old == current,
                    hash(&old),
                    hash(&new),
                    hash(&current)
                );
                equal && valid
            }
            failure => {
                let reason = match failure {
                    Ok(Err(e)) => FixedMessage::debug(&e),
                    Err(p) => {
                        if let Some(e) = p.downcast_ref::<String>() {
                            FixedMessage::debug(e)
                        } else {
                            FixedMessage::debug(&"non-string panic")
                        }
                    }
                    _ => unreachable!(),
                };
                write(&path, &format!("{name}-stage-error.txt"), reason.text());
                false
            }
        };
        all &= numeric && ir.is_none() && or.is_none() && vr.is_none() && er.count == 0;
        write(&path, "partial-verdict.txt", &verdict);
    }
    let after = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}pass={all} binary_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(
        all,
        "prototype raw/inputs/stages saved before strict assertions"
    );
}

mod shadow_endpoint_diagnostic;
