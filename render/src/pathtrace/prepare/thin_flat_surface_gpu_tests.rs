//! Standalone diagnostic of the *existing* production Surface on actual prepared bytes.
//! No thin capability, certificate, shader/profile change or triangle-hit claim.
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
const STORAGE_STRIDE: usize = crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
use super::*;
use crate::pathtrace::{TraceAbi, input_layout};
use cell_3d::asset::{
    BlobSpan, CoordinateSystem, DataBlock, ElementFormat, LocalId, MeshPrimitive, ModelAsset,
    ModelMesh, ModelNode, Transform, TypedStream, VerifiedPrimitive,
};
use std::path::{Path, PathBuf};
use wgpu::util::DeviceExt;

const ROWS: usize = 54;
const AXIS_GATE: f32 = 1. / 1_048_576.; // Frozen 2^-20, not a universal error proof.
const GPU_BYTES_LIMIT: usize = 512 * 1024;
const ARTIFACT_ROOT: &str =
    "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-flat/surface-probe";
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ProbePixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<ProbePixel>() == 80);
// Exact production Pixel slots. Read the complete input before writing any output.
const HARNESS: &str = r#"
@compute @workgroup_size(1)
fn thin_flat_old_surface_diagnostic(@builtin(global_invocation_id) gid:vec3<u32>) {
    let index=gid.x;if index>=54u {return;}
    let input=pixels[index];
    let hit=Hit(1.0,bitcast<vec2<f32>>(input.count.zw),input.count.x,input.count.y,NONE,1u);
    let s=surface(hit,point_ray(vec3<f32>(0.0),input.catcher.xyz,0u));
    let n_finite=all(abs(s.normal)<=vec3<f32>(3.4028234663852886e38));
    let g_finite=all(abs(s.geometric)<=vec3<f32>(3.4028234663852886e38));
    var output=input;
    output.sum=vec4<f32>(s.geometric,0.0);
    output.normal=vec4<f32>(s.normal,0.0);
    output.count=vec4<u32>(input.count.xy,select(0u,1u,n_finite)+select(0u,2u,g_finite),index);
    pixels[index]=output;
}
"#;
fn source(abi: TraceAbi) -> String {
    format!(
        "{}\n{HARNESS}",
        crate::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn sealed_geometry(
    positions: &[[f32; 3]],
    normals: Option<&[[f32; 3]]>,
    indices: &[u32],
) -> VerifiedPrimitive {
    let mut bytes = Vec::new();
    for value in positions.iter().flatten() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let normals_offset = bytes.len() as u64;
    if let Some(normals) = normals {
        for value in normals.iter().flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let indices_offset = bytes.len() as u64;
    for value in indices {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let stream = |format: ElementFormat, count: usize, offset: u64, len: usize| TypedStream {
        format,
        count: count as u64,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len: len as u64,
        }],
    };
    let bounds = cell_3d::asset::Bounds {
        min: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::INFINITY, f64::min)
        }),
        max: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::NEG_INFINITY, f64::max)
        }),
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("node"),
            name: "flat qualification".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("primitive"),
                positions: stream(
                    ElementFormat::F32x3,
                    positions.len(),
                    0,
                    positions.len() * 12,
                ),
                indices: stream(
                    ElementFormat::U32,
                    indices.len(),
                    indices_offset,
                    indices.len() * 4,
                ),
                normals: normals.map(|values| {
                    stream(
                        ElementFormat::F32x3,
                        values.len(),
                        normals_offset,
                        values.len() * 12,
                    )
                }),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds,
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
    };
    model
        .decode_verified_primitive(&id("primitive"), 1024 * 1024, |_| Some(bytes.as_slice()))
        .unwrap()
}

fn axis_triangle(axis: usize) -> [[f32; 3]; 3] {
    let mut p = [[0.; 3]; 3];
    p[1][(axis + 1) % 3] = 1.;
    p[2][(axis + 2) % 3] = 1.;
    p
}
fn scale(exponent: i32, bits: usize) -> Matrix4 {
    let mut world = IDENTITY;
    for axis in 0..3 {
        world[axis][axis] = if bits & (1 << axis) == 0 { 1. } else { -1. } * 2f64.powi(exponent);
    }
    world
}
#[derive(Clone, Debug)]
struct Case {
    category: &'static str,
    source_instance: usize,
    source_mesh: usize,
    source_world_diagonal: [f64; 3],
    original_triangle: usize,
    bary: [f32; 2],
    direction: [f32; 3],
    expected_geometric: [f32; 3],
    expected_normal: [f32; 3],
    risk: bool,
    packed_triangle: usize,
    packed_instance: usize,
}
struct Fixture {
    prepared: PreparedScene,
    cases: Vec<Case>,
    inputs: Vec<ProbePixel>,
}
// Only the fixture descriptor/byte builder is shared in shape with the frozen CPU
// cases. The real canonical decoder, copy helper and prepare do all decoding/packing.
fn fixture() -> Fixture {
    let authored = [[0., 1., 0.]; 3];
    let cancellation = [
        [0., 0., 0.],
        [1. + f32::EPSILON, 1., 0.],
        [1., 1. - f32::EPSILON, 0.],
    ];
    let tiny = [
        [0., 0., 0.],
        [2f32.powi(-70), 0., 0.],
        [0., 2f32.powi(-70), 0.],
    ];
    let proofs = [
        sealed_geometry(&axis_triangle(0), None, &[0, 1, 2]),
        sealed_geometry(&axis_triangle(1), None, &[0, 1, 2]),
        sealed_geometry(&axis_triangle(2), None, &[0, 1, 2]),
        sealed_geometry(&cancellation, None, &[0, 1, 2]),
        sealed_geometry(&tiny, None, &[0, 1, 2]),
        sealed_geometry(&axis_triangle(2), Some(&authored), &[0, 1, 2]),
    ];
    let mut scene = TraceScene {
        name: "sealed old Surface diagnostic".into(),
        meshes: proofs
            .iter()
            .enumerate()
            .map(|(i, proof)| TraceMesh {
                name: format!("sealed fixture {i}"),
                geometry: input_layout::copy_geometry(proof, &|| false).unwrap(),
            })
            .collect(),
        materials: vec![
            TraceMaterial::default(),
            TraceMaterial {
                roughness: 0.,
                ..Default::default()
            },
        ],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        ..Default::default()
    };
    for mesh in 0..3 {
        scene.instances.push(TraceInstance {
            mesh,
            material: mesh % 2,
            world: IDENTITY,
        });
    }
    for bits in 0..8 {
        scene.instances.push(TraceInstance {
            mesh: 2,
            material: bits % 2,
            world: scale(0, bits),
        });
    }
    for exponent in [-10, 10] {
        scene.instances.push(TraceInstance {
            mesh: 2,
            material: 1,
            world: scale(exponent, 0),
        });
    }
    for mesh in 3..6 {
        scene.instances.push(TraceInstance {
            mesh,
            material: 1,
            world: IDENTITY,
        });
    }
    assert_eq!(scene.instances.len(), 16);
    let prepared = prepare(&scene).unwrap();
    let mut cases = Vec::with_capacity(ROWS);
    let mut add = |category, source_instance: usize, bary, side: usize, mu: Option<f32>, risk| {
        let source = &scene.instances[source_instance];
        let mesh = source.mesh;
        let axis = if mesh < 3 { mesh } else { 2 };
        let mut geometric = [0.; 3];
        geometric[axis] = if source.world[axis][axis] < 0. {
            -1.
        } else {
            1.
        };
        if mesh == 3 {
            geometric[axis] *= -1.;
        } // Independent exact source face sign.
        let mut normal = geometric;
        if mesh == 5 {
            normal = [0., 1., 0.];
        }
        let mut direction = geometric.map(|c| c * if side == 0 { -1. } else { 1. });
        if let Some(mu) = mu {
            direction[axis] *= mu;
            direction[(axis + 1) % 3] = 1.;
        }
        if mesh == 5 {
            direction = if side == 0 {
                [0., -0.6, -0.8]
            } else {
                [0., 0.6, 0.8]
            };
        }
        // Independent facing rule from source axis + source world sign + input ray.
        // Never derive expected vectors from the Surface return value.
        if (0..3).map(|i| geometric[i] * direction[i]).sum::<f32>() > 0. {
            geometric = geometric.map(|v| -v);
            normal = normal.map(|v| -v);
        }
        let packed_instance = prepared
            .instances
            .iter()
            .position(|i| i.meta[3] as usize == source_instance)
            .unwrap();
        let inst = prepared.instances[packed_instance];
        let root = prepared.nodes[inst.meta[0] as usize];
        assert_eq!(root.links[3], 1, "one original triangle in each real BLAS");
        let packed_triangle = root.links[2] as usize;
        assert_eq!(prepared.triangles[packed_triangle].normals[0][3], 0.);
        assert_eq!(inst.meta[1] as usize, source.material);
        assert_eq!(
            prepared.triangles[packed_triangle]
                .positions
                .map(|p| [p[0], p[1], p[2]]),
            scene.meshes[mesh].geometry.positions.as_slice()
        );
        cases.push(Case {
            category,
            source_instance,
            source_mesh: mesh,
            source_world_diagonal: std::array::from_fn(|i| source.world[i][i]),
            original_triangle: 0,
            bary,
            direction,
            expected_geometric: geometric,
            expected_normal: normal,
            risk,
            packed_instance,
            packed_triangle,
        });
    };
    for instance in 0..3 {
        for bary in [[0., 0.], [1., 0.], [0., 1.], [0.25, 0.25]] {
            for side in 0..2 {
                add("axis-bary", instance, bary, side, None, false);
            }
        }
    }
    for instance in 3..11 {
        for side in 0..2 {
            add("signed-axis", instance, [0.25; 2], side, None, false);
        }
    }
    for instance in 11..13 {
        for side in 0..2 {
            add("dyadic-scale", instance, [0.25; 2], side, None, false);
        }
    }
    for mu in [1e-6, 1e-7] {
        for side in 0..2 {
            add(
                "constructed-near-parallel",
                2,
                [0.25; 2],
                side,
                Some(mu),
                false,
            );
        }
    }
    for instance in 13..15 {
        for side in 0..2 {
            add("risk-only", instance, [0.25; 2], side, None, true);
        }
    }
    for side in 0..2 {
        add("authored-Y", 15, [0.25; 2], side, None, false);
    }
    assert_eq!(cases.len(), ROWS);
    let inputs = cases
        .iter()
        .map(|c| ProbePixel {
            count: [
                c.packed_triangle as u32,
                c.packed_instance as u32,
                c.bary[0].to_bits(),
                c.bary[1].to_bits(),
            ],
            catcher: [c.direction[0], c.direction[1], c.direction[2], 0.],
            ..ProbePixel::zeroed()
        })
        .collect();
    Fixture {
        prepared,
        cases,
        inputs,
    }
}
fn scene_buffer_count(abi: TraceAbi) -> usize {
    if abi == TraceAbi::Compact4 { 3 } else { 7 }
}
fn allocation_len(prepared: &PreparedScene, abi: TraceAbi, index: usize) -> usize {
    // Empty canonical light array still needs a real bindable placeholder allocation;
    // no source light is introduced and the diagnostic never calls load_light.
    let minimum = if abi == TraceAbi::Extended8 && index == 4 {
        std::mem::size_of::<GpuLight>()
    } else {
        16
    };
    prepared.gpu_scene_bytes(abi, index).len().max(minimum)
}
fn gpu_bytes(prepared: &PreparedScene, abi: TraceAbi) -> usize {
    let mut total = 256usize.checked_add(ROWS * STORAGE_STRIDE * 2).unwrap();
    for i in 0..scene_buffer_count(abi) {
        total = total.checked_add(allocation_len(prepared, abi, i)).unwrap();
    }
    assert!(
        total <= GPU_BYTES_LIMIT,
        "fixed diagnostic GPU budget: {abi:?} {total}"
    );
    total
}
#[test]
fn old_surface_diagnostic_sources_validate_both_abis() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{abi:?}: {}", e.emit_to_string(&text)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        assert!(module.entry_points.iter().any(|e| e.name == "trace_main"));
        assert!(
            module
                .entry_points
                .iter()
                .any(|e| e.name == "thin_flat_old_surface_diagnostic")
        );
    }
}
#[test]
fn old_surface_fixture_addresses_cases_and_fixed_budget_are_actual() {
    struct UnicodeDiagnostic;
    impl std::fmt::Debug for UnicodeDiagnostic {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("🙂")?;
            for _ in 0..180 {
                f.write_str("汉")?;
            }
            Ok(())
        }
    }
    let mut errors = FixedErrors::default();
    errors.record(&UnicodeDiagnostic);
    assert_eq!(errors.first.len, 511);
    assert!(errors.first.truncated);
    assert!(errors.first.text().starts_with("🙂"));
    let truncated_prefix = errors.first.bytes;
    std::fmt::Write::write_str(&mut errors.first, "A later ASCII segment").unwrap();
    assert_eq!(errors.first.len, 511);
    assert_eq!(errors.first.bytes, truncated_prefix);
    let first = errors.first.clone();
    errors.record(&"later error must not replace first");
    assert_eq!(errors.count, 2);
    assert_eq!(errors.first.bytes, first.bytes);
    assert_eq!(errors.first.len, first.len);
    errors.count = u64::MAX;
    errors.record(&"saturate");
    assert_eq!(errors.count, u64::MAX);
    let f = fixture();
    assert_eq!(f.cases.iter().filter(|c| c.risk).count(), 4);
    assert_eq!(
        f.cases
            .iter()
            .filter(|c| c.category == "authored-Y")
            .count(),
        2
    );
    assert_eq!(f.inputs.len() * std::mem::size_of::<ProbePixel>(), 4320);
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        eprintln!(
            "old Surface {abi:?} checked GPU bytes={}",
            gpu_bytes(&f.prepared, abi)
        );
    }
    assert_eq!(
        f.prepared.gpu_scene_bytes(TraceAbi::Compact4, 0),
        f.prepared.gpu_scene_bytes(TraceAbi::Extended8, 0)
    );
    assert!(
        f.cases
            .iter()
            .any(|c| c.packed_instance != c.source_instance),
        "fixture exercises actual prepare reorder"
    );
    for (c, input) in f.cases.iter().zip(&f.inputs) {
        assert_eq!(
            f.prepared.instances[c.packed_instance].meta[3] as usize,
            c.source_instance
        );
        assert_eq!(
            f.prepared.triangles[c.packed_triangle].normals[0][3] as usize,
            c.original_triangle
        );
        assert_eq!(
            input.count,
            [
                c.packed_triangle as u32,
                c.packed_instance as u32,
                c.bary[0].to_bits(),
                c.bary[1].to_bits()
            ]
        );
    }
}
fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn write(path: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(path.join(name), bytes).unwrap();
}
fn run_directory() -> PathBuf {
    let label =
        std::env::var("CELL_THIN_SURFACE_RUN").expect("explicit fresh run label, e.g. gpu-01");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    let root = Path::new(ARTIFACT_ROOT);
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(label);
    std::fs::create_dir(&path).expect("fresh run directory; never overwrite raw capture");
    path
}
fn describe_cases(f: &Fixture) -> String {
    f.cases.iter().enumerate().map(|(row, c)| format!("row={row} category={} original_instance={} original_mesh={} source_world_diagonal={:?} original_triangle={} prepared_instance={} prepared_triangle={} bary={:?} direction={:?} expected_geometric={:?} expected_normal={:?} risk={}\n", c.category,c.source_instance,c.source_mesh,c.source_world_diagonal,c.original_triangle,c.packed_instance,c.packed_triangle,c.bary,c.direction,c.expected_geometric,c.expected_normal,c.risk)).collect()
}
fn vector_gate(actual: [f32; 4], expected: [f32; 3]) -> bool {
    actual[..3].iter().all(|v| v.is_finite())
        && (0..3).all(|i| (actual[i] - expected[i]).abs() <= AXIS_GATE)
        && ((actual[..3]
            .iter()
            .map(|v| f64::from(*v).powi(2))
            .sum::<f64>())
        .sqrt()
            - 1.)
            .abs()
            <= f64::from(AXIS_GATE)
}
// Fixed callback storage. Formatting writes directly into the UTF-8 bounded
// array; never allocate a full Debug String before truncating it.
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
        let mut n = text.len().min(self.bytes.len() - self.len);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        self.truncated |= n < text.len();
        Ok(())
    }
}
impl FixedMessage {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    fn debug(value: &impl std::fmt::Debug) -> Self {
        let mut message = Self::default();
        std::fmt::write(&mut message, format_args!("{value:?}")).unwrap();
        message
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
fn capture_binary_after(path: &Path, binary: &Path) {
    write(
        path,
        "binary-after.sha256",
        hex(&std::fs::read(binary).unwrap()),
    );
}
fn buffer_layout(binding: u32, pixel_binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: if binding == 0 {
                wgpu::BufferBindingType::Uniform
            } else {
                wgpu::BufferBindingType::Storage {
                    read_only: binding != pixel_binding,
                }
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
#[test]
#[ignore = "actual GPU diagnostic; Root schedules exclusive window after source freeze"]
fn old_surface_controlled_axis_and_risk_cases_actual_gpu() {
    let path = run_directory();
    let binary = std::env::current_exe().unwrap();
    let before = hex(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    write(
        &path,
        "test-source.rs",
        include_bytes!("thin_flat_surface_gpu_tests.rs"),
    );
    write(
        &path,
        "test-source.sha256",
        hex(include_bytes!("thin_flat_surface_gpu_tests.rs")),
    );
    let f = fixture(); // One shared dataset for both ABIs; never separately regenerate.
    write(&path, "cases.txt", describe_cases(&f));
    write(&path, "pixel-input.bin", bytemuck::cast_slice(&f.inputs));
    write(
        &path,
        "layouts.txt",
        "Actual storage stride96; storage96 raw retained independently; projected little-endian historical fields80: geometric=sum@0; address/flags=count@16; ray=catcher@32; untouched=albedo@48; shading=normal@64. 54 rows,4320 bytes per ABI. 48 controlled+4 risk+2 authored. Component/length gate 2^-20. Constructed Hit; no hit-acceptance/certificate.\n",
    );
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    write(
        &path,
        "adapter.txt",
        format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
    );
    let mut results = Vec::new();
    let mut verdict = String::new();
    let mut all_good = true;
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let prefix = format!("{abi:?}");
        let total = gpu_bytes(&f.prepared, abi);
        write(
            &path,
            &format!("{prefix}-budget.txt"),
            format!(
                "checked bytes={total} limit={GPU_BYTES_LIMIT} storage={slots} ABI sequential\n"
            ),
        );
        let text = source(abi);
        write(&path, &format!("{prefix}-source.wgsl"), &text);
        write(
            &path,
            &format!("{prefix}-source.sha256"),
            hex(text.as_bytes()),
        );
        write(
            &path,
            &format!("{prefix}-production.wgsl"),
            crate::pathtrace::shader_sources_for_abi(abi)[0].1,
        );
        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .unwrap();
        let errors = std::sync::Arc::new(std::sync::Mutex::new(FixedErrors::default()));
        let captured = errors.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |error| {
            captured.lock().unwrap().record(&error)
        }));
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let pixel_binding = slots;
        let layout_entries: Vec<_> = (0..=pixel_binding)
            .map(|b| buffer_layout(b, pixel_binding))
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("canonical 4/8 storage diagnostic"),
            entries: &layout_entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("unchanged production Surface + diagnostic entry"),
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("thin_flat_old_surface_diagnostic"),
            compilation_options: Default::default(),
            cache: None,
        });
        let mut params = [[0u32; 4]; 16];
        params[10] = f.prepared.record_offsets;
        write(
            &path,
            &format!("{prefix}-parameters.bin"),
            bytemuck::cast_slice(&params),
        );
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut buffers = Vec::new();
        for i in 0..scene_buffer_count(abi) {
            let raw = f.prepared.gpu_scene_bytes(abi, i);
            write(&path, &format!("{prefix}-input-{i}.bin"), raw);
            let padded;
            let payload = if raw.is_empty() {
                padded = vec![0; allocation_len(&f.prepared, abi, i)];
                padded.as_slice()
            } else {
                raw
            };
            write(&path, &format!("{prefix}-upload-{i}.bin"), payload);
            buffers.push(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: payload,
                    usage: wgpu::BufferUsages::STORAGE,
                }),
            );
        }
        let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &storage_wire::pad_fields(bytemuck::cast_slice(&f.inputs), STORAGE_STRIDE),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (ROWS * STORAGE_STRIDE) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        entries.extend(
            buffers
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: (i + 1) as u32,
                    resource: b.as_entire_binding(),
                }),
        );
        entries.push(wgpu::BindGroupEntry {
            binding: pixel_binding,
            resource: output.as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &entries,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(ROWS as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, (ROWS * STORAGE_STRIDE) as u64);
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        let poll = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        });
        let map = receive.recv_timeout(std::time::Duration::from_secs(5));
        write(
            &path,
            &format!("{prefix}-poll-map.txt"),
            format!("poll={poll:?} map={map:?}"),
        );
        let internal_result = pollster::block_on(internal.pop());
        let oom_result = pollster::block_on(oom.pop());
        let validation_result = pollster::block_on(validation.pop());
        let uncaptured = errors.lock().unwrap().clone();
        write(
            &path,
            &format!("{prefix}-errors.txt"),
            format!(
                "validation={} oom={} internal={} uncaptured_count={} first={} truncated={}",
                FixedMessage::debug(&validation_result).text(),
                FixedMessage::debug(&oom_result).text(),
                FixedMessage::debug(&internal_result).text(),
                uncaptured.count,
                uncaptured.first.text(),
                uncaptured.first.truncated
            ),
        );
        if !(poll.is_ok() && matches!(map, Ok(Ok(())))) {
            capture_binary_after(&path, &binary);
            write(
                &path,
                "failed-stage.txt",
                "poll/map failed; no numeric claim",
            );
            panic!("raw poll/map/scopes saved at {}", path.display());
        }
        let range = readback.slice(..).get_mapped_range();
        let mapped = match range {
            Ok(mapped) => mapped,
            Err(error) => {
                write(
                    &path,
                    &format!("{prefix}-mapped-range-error.txt"),
                    FixedMessage::debug(&error).text(),
                );
                capture_binary_after(&path, &binary);
                write(
                    &path,
                    "failed-stage.txt",
                    "mapped range failed; no numeric claim",
                );
                panic!("map range error captured at {}", path.display());
            }
        };
        write(&path, &format!("{prefix}-storage96.bin"), &mapped);
        let fields = storage_wire::project_fields(&mapped, STORAGE_STRIDE);
        write(&path, &format!("{prefix}-output.bin"), &fields);
        let pixels: Vec<ProbePixel> = bytemuck::cast_slice(&fields).to_vec();
        drop(mapped);
        readback.unmap();
        all_good &= validation_result.is_none()
            && oom_result.is_none()
            && internal_result.is_none()
            && uncaptured.count == 0;
        for (row, (c, pixel)) in f.cases.iter().zip(&pixels).enumerate() {
            let address_ok = pixel.count[0] == c.packed_triangle as u32
                && pixel.count[1] == c.packed_instance as u32
                && pixel.count[3] == row as u32;
            let gate = vector_gate(pixel.sum, c.expected_geometric)
                && vector_gate(pixel.normal, c.expected_normal);
            let match_gate = c.category == "authored-Y"
                || (0..3).all(|i| (pixel.sum[i] - pixel.normal[i]).abs() <= AXIS_GATE);
            let good = address_ok && (c.risk || (pixel.count[2] == 3 && gate && match_gate));
            all_good &= good;
            verdict.push_str(&format!("{prefix} row={row} category={} risk={} address_ok={address_ok} gate={gate} ng={:?} n={:?} ng_bits={:?} n_bits={:?} flags={} pass={good}\n",c.category,c.risk,pixel.sum,pixel.normal,pixel.sum.map(f32::to_bits),pixel.normal.map(f32::to_bits),pixel.count[2]));
        }
        // Device/resources fall out of this ABI scope before next allocation/device.
        write(&path, "partial-verdict.txt", &verdict);
        results.push(pixels);
    }
    for row in 0..ROWS {
        let same = results[0][row].sum.map(f32::to_bits) == results[1][row].sum.map(f32::to_bits)
            && results[0][row].normal.map(f32::to_bits) == results[1][row].normal.map(f32::to_bits);
        verdict.push_str(&format!(
            "cross-ABI row={row} same_normal_bits={same} risk={}\n",
            f.cases[row].risk
        ));
        if !f.cases[row].risk {
            all_good &= same;
        }
    }
    let after = hex(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!(
            "{verdict}\nall_good={all_good} binary_same={}\n",
            before == after
        ),
    );
    assert_eq!(before, after);
    assert!(
        all_good,
        "all raw rows/source/errors captured before numeric assert; see {}",
        path.display()
    );
}
