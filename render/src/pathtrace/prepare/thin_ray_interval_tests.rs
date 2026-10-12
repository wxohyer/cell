//! Private real packed-query diagnostic, not optical/transmission capability.
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
const STORAGE_STRIDE: usize = crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::DecodedPrimitive;
#[path = "thin_ray_interval_reference.rs"]
mod reference;

const CASES: usize = 14;
const HARNESS: &str = r#"
fn query_finite(v:f32)->bool {return (bitcast<u32>(v)&0x7f800000u)!=0x7f800000u;}
fn interval_valid(minimum:f32,maximum:f32)->bool {
    return query_finite(minimum) && query_finite(maximum) && minimum>=0.0 && minimum<=maximum;
}
@compute @workgroup_size(1)
fn ray_interval_probe() {
    let input=pixels[0];let ray=point_ray(input.sum.xyz,input.catcher.xyz,0u);
    let maximum=input.sum.w;let includes=input.count.y!=0u;
    let old=trace_scene(ray,maximum,includes);
    let base=trace_scene_interval(ray,maximum,includes,ray_interval_none());
    var window=RayInterval(input.albedo.x,NONE,NONE,0.0);
    if input.count.x==1u && old.kind==1u {window=RayInterval(old.distance,old.instance,old.triangle,old.distance);}
    var queried=miss(maximum);var failure=0u;
    if interval_valid(window.minimum_t,maximum) {queried=trace_scene_interval(ray,maximum,includes,window);}
    else {failure=1u;}
    var a:Pixel;var b:Pixel;
    a.sum=vec4<f32>(old.distance,old.bary,f32(old.kind));
    a.count=vec4<u32>(old.triangle,old.instance,old.light,old.kind);
    a.catcher=vec4<f32>(base.distance,base.bary,f32(base.kind));
    let base_ids=vec4<u32>(base.triangle,base.instance,base.light,base.kind);
    // Split integers into exact 16-bit float halves, never store NONE as NaN.
    a.albedo=vec4<f32>(base_ids&vec4<u32>(65535u));
    a.normal=vec4<f32>(base_ids>>vec4<u32>(16u));
    b.sum=vec4<f32>(queried.distance,queried.bary,f32(queried.kind));
    b.count=vec4<u32>(queried.triangle,queried.instance,queried.light,queried.kind);
    b.catcher=vec4<f32>(window.minimum_t,window.excluded_t,f32(failure),0.0);
    // Internal class marker only: distinct coincident next is not silently skipped.
    if queried.kind==1u && old.kind==1u && input.count.x==1u {
        b.normal.x=select(0.0,1.0,queried.distance==old.distance
            && (queried.instance!=old.instance || queried.triangle!=old.triangle));
    }
    pixels[0]=a;pixels[1]=b;
}
"#;
fn source(abi: TraceAbi) -> String {
    format!(
        "{}\n{HARNESS}",
        crate::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
struct Case {
    name: &'static str,
    prepared: PreparedScene,
    origin: [f32; 3],
    direction: [f32; 3],
    minimum: f32,
    maximum: f32,
    exclude_previous: bool,
    include_lights: bool,
    expected_kind: u32,
    expected_distance: f32,
    invalid: bool,
    coincident: bool,
}
fn fixture(
    name: &'static str,
    z: &[f64],
    scale: [f64; 3],
    rectangle: bool,
    exclude_previous: bool,
    minimum: f32,
    maximum: f32,
    expected_kind: u32,
    expected_distance: f32,
    invalid: bool,
    coincident: bool,
) -> Case {
    let geometry = DecodedPrimitive {
        positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        indices: vec![0, 1, 2],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    };
    let mut scene = TraceScene {
        meshes: vec![TraceMesh {
            name: name.into(),
            geometry,
        }],
        materials: vec![TraceMaterial {
            double_sided: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    for z in z {
        let mut world = IDENTITY;
        for i in 0..3 {
            world[i][i] = scale[i];
        }
        world[3][2] = *z;
        scene.instances.push(TraceInstance {
            mesh: 0,
            material: 0,
            world,
        });
    }
    if rectangle {
        scene.lights.push(TraceLight::Rectangle {
            corner: [0., 0., 1.],
            u: [1., 0., 0.],
            v: [0., 1., 0.],
            radiance: [1.; 3],
        });
    }
    let prepared = prepare(&scene).unwrap();
    let world_origin = if name == "old-miss" {
        [2., 2., 2.]
    } else {
        [0.25 * scale[0], 0.25 * scale[1], 2.]
    };
    let origin = std::array::from_fn(|i| (world_origin[i] - prepared.origin[i]) as f32);
    // The one-ULP source scene rebases its uploaded ray at a ties-even midpoint.
    // Its exact GPU expectation belongs to the packed ray, not the ideal author
    // world ray. Retain all original geometry/ray bytes and exact-bit gates.
    let expected_distance = if name == "one-ulp" {
        let instance = prepared.instances.iter().find(|i| i.meta[3] == 1).unwrap();
        assert_eq!(&instance.inverse[2][..3], &[0., 0., 1.]);
        reference::packed_axis_plane_distance(
            origin[2],
            -1.,
            instance.inverse[2][2],
            instance.inverse[2][3],
            prepared.triangles[0].positions[0][2],
        )
    } else {
        expected_distance
    };
    Case {
        name,
        prepared,
        origin,
        direction: [0., 0., -1.],
        minimum,
        maximum,
        exclude_previous,
        include_lights: rectangle,
        expected_kind,
        expected_distance,
        invalid,
        coincident,
    }
}
fn cases() -> Vec<Case> {
    let ulp = f64::from(f32::from_bits(1f32.to_bits() + 1)) - 1.;
    let cases = vec![
        fixture(
            "old-mesh",
            &[1.],
            [1.; 3],
            false,
            false,
            0.,
            10.,
            1,
            1.,
            false,
            false,
        ),
        fixture(
            "old-rectangle",
            &[0.],
            [1.; 3],
            true,
            false,
            0.,
            10.,
            2,
            1.,
            false,
            false,
        ),
        fixture(
            "old-miss",
            &[1.],
            [1.; 3],
            false,
            false,
            0.,
            10.,
            0,
            10.,
            false,
            false,
        ),
        fixture(
            "one-ulp",
            &[1., 1. - ulp],
            [1.; 3],
            false,
            true,
            0.,
            10.,
            1,
            f32::from_bits(1f32.to_bits() + 1),
            false,
            false,
        ),
        fixture(
            "two-ulp",
            &[1., 1. - 2. * ulp],
            [1.; 3],
            false,
            true,
            0.,
            10.,
            1,
            f32::from_bits(1f32.to_bits() + 2),
            false,
            false,
        ),
        fixture(
            "coincident-distinct",
            &[1., 1.],
            [1.; 3],
            false,
            true,
            0.,
            10.,
            1,
            1.,
            false,
            true,
        ),
        fixture(
            "previous-only",
            &[1.],
            [1.; 3],
            false,
            true,
            0.,
            10.,
            0,
            10.,
            false,
            false,
        ),
        fixture(
            "minimum-skips-earlier",
            &[1., 0.],
            [1.; 3],
            false,
            false,
            1.5,
            10.,
            1,
            2.,
            false,
            false,
        ),
        fixture(
            "maximum-exclusive",
            &[1.],
            [1.; 3],
            false,
            false,
            0.,
            1.,
            0,
            1.,
            false,
            false,
        ),
        fixture(
            "signed-nonuniform",
            &[1.],
            [-2., 0.5, 3.],
            false,
            false,
            0.,
            10.,
            1,
            1.,
            false,
            false,
        ),
        fixture(
            "nonuniform-min-inclusive",
            &[1.],
            [2., 4., 0.5],
            false,
            false,
            1.,
            10.,
            1,
            1.,
            false,
            false,
        ),
        fixture(
            "invalid-window",
            &[1.],
            [1.; 3],
            false,
            false,
            f32::NAN,
            10.,
            0,
            10.,
            true,
            false,
        ),
    ];
    let mut cases = cases;
    for (name, x, y) in [("shared-edge", 0.5, 0.5), ("shared-vertex", 1., 0.)] {
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: name.into(),
                geometry: DecodedPrimitive {
                    positions: vec![[0., 0., 1.], [1., 0., 1.], [0., 1., 1.], [1., 1., 1.]],
                    indices: vec![0, 1, 2, 1, 3, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                double_sided: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let prepared = prepare(&scene).unwrap();
        let origin = [
            (x - prepared.origin[0]) as f32,
            (y - prepared.origin[1]) as f32,
            (2. - prepared.origin[2]) as f32,
        ];
        cases.push(Case {
            name,
            prepared,
            origin,
            direction: [0., 0., -1.],
            minimum: 0.,
            maximum: 10.,
            exclude_previous: true,
            include_lights: false,
            expected_kind: 1,
            expected_distance: 1.,
            invalid: false,
            coincident: true,
        });
    }
    assert_eq!(cases.len(), CASES);
    cases
}
#[test]
fn interval_query_planar_reference_preserves_inclusive_minimum_and_single_exact_exclusion() {
    use reference::*;
    let first = Plane {
        distance: 1.,
        instance: 4,
        triangle: 7,
    };
    let one = Plane {
        distance: f64::from(f32::from_bits(1f32.to_bits() + 1)),
        instance: 2,
        triangle: 7,
    };
    assert_eq!(
        closest(&[first, one], 1., 10., Some(first))
            .unwrap()
            .distance,
        one.distance
    );
    let tied = Plane {
        instance: 3,
        ..first
    };
    assert_eq!(
        classify_next(first, closest(&[first, tied], 1., 10., Some(first))),
        "coincident-distinct"
    );
    assert_eq!(
        classify_next(first, closest(&[first], 1., 10., Some(first))),
        "miss"
    );
    assert!(closest(&[first], 0., 1., None).is_none());
    // Local direction is deliberately not normalized. z_world=3*z_local+1,
    // world ray z=2-t becomes local z=(1-t)/3 and its plane is reached at t=1.
    assert_eq!((1. / 3.) / (1. / 3.), 1.);
    let all = cases();
    // Ideal author-space ray remains z=2 and planes 1 / (1-2^-23).
    let gap = 2f64.powi(-23);
    assert_eq!(
        2. - (1. - gap),
        f64::from(f32::from_bits(1f32.to_bits() + 1))
    );
    let c = &all[3];
    assert_eq!(c.prepared.origin[2], 1. - gap / 2.);
    let ideal_rebased = 2. - c.prepared.origin[2];
    assert_eq!(ideal_rebased, 1. + gap / 2.);
    assert_eq!((ideal_rebased as f32).to_bits(), 1f32.to_bits());
    assert_eq!(c.origin[2].to_bits(), 1f32.to_bits());
    let distance_for_source = |ordinal| {
        let instance = c
            .prepared
            .instances
            .iter()
            .find(|i| i.meta[3] == ordinal)
            .unwrap();
        assert_eq!(&instance.inverse[2][..3], &[0., 0., 1.]);
        reference::packed_axis_plane_distance(
            c.origin[2],
            c.direction[2],
            instance.inverse[2][2],
            instance.inverse[2][3],
            c.prepared.triangles[0].positions[0][2],
        )
    };
    let packed_first = distance_for_source(0);
    let packed_next = distance_for_source(1);
    assert_eq!(packed_first.to_bits(), 0x3f7fffff);
    assert_eq!(packed_next.to_bits(), 0x3f800000);
    assert_eq!(packed_next.to_bits(), packed_first.to_bits() + 1);
    assert_eq!(c.expected_distance.to_bits(), packed_next.to_bits());
    assert_eq!(all[5].coincident, true);
    assert_eq!(all[11].invalid, true);
}
#[test]
fn interval_query_sources_validate_both_abis_without_gpu() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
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
                .any(|e| e.name == "ray_interval_probe")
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

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct QueryPixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<QueryPixel>() == 80);
const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/ray-interval-query";
const BYTE_LIMIT: usize = 512 * 1024;
fn data_bytes(case: &Case, abi: TraceAbi) -> usize {
    let mut bytes = 256usize + 2 * STORAGE_STRIDE * 2;
    for i in 0..if abi == TraceAbi::Compact4 { 3 } else { 7 } {
        let n = case.prepared.gpu_scene_bytes(abi, i).len().max(
            if abi == TraceAbi::Extended8 && i == 4 {
                80
            } else {
                16
            },
        );
        bytes = bytes.checked_add(n).unwrap();
    }
    assert!(bytes <= BYTE_LIMIT);
    bytes
}
#[test]
fn ray_interval_cases_keep_fixed_rayline_real_packing_and_bounded_diagnostic_buffers() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let mut peak = 0;
        for c in cases() {
            peak = peak.max(data_bytes(&c, abi));
        }
        println!("{abi:?}: {CASES} cases, peak GPU buffer bytes={peak}, limit={BYTE_LIMIT}");
    }
    use std::fmt::Write;
    let mut message = FixedMessage::default();
    message.write_str(&"a".repeat(511)).unwrap();
    message.write_str("中").unwrap();
    message.write_str("ignored suffix").unwrap();
    assert_eq!(message.len, 511);
    assert!(message.truncated);
    assert_eq!(message.text(), "a".repeat(511));
    let mut errors = FixedErrors::default();
    errors.record(&"first");
    let first = errors.first.text().to_owned();
    errors.record(&"second");
    assert_eq!(errors.count, 2);
    assert_eq!(errors.first.text(), first);
    let c = cases();
    assert_eq!(c[12].name, "shared-edge");
    assert_eq!(c[13].name, "shared-vertex");
    assert_eq!(std::mem::size_of::<QueryPixel>(), 80);
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn write(p: &std::path::Path, name: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(p.join(name), bytes).unwrap();
}
fn directory() -> std::path::PathBuf {
    let label =
        std::env::var("CELL_RAY_INTERVAL_RUN").expect("fresh explicit run label e.g. gpu-01");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    let root = std::path::Path::new(ROOT);
    std::fs::create_dir_all(root).unwrap();
    let p = root.join(label);
    std::fs::create_dir(&p).expect("never overwrite raw query evidence");
    p
}
fn entry(binding: u32, pixel: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: if binding == 0 {
                wgpu::BufferBindingType::Uniform
            } else {
                wgpu::BufferBindingType::Storage {
                    read_only: binding != pixel,
                }
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
#[test]
#[ignore = "actual GPU ray query, requires Root frozen-profile/window authorization"]
fn world_parameter_interval_and_exact_previous_exclusion_actual_gpu() {
    use wgpu::util::DeviceExt;
    let path = directory();
    let binary = std::env::current_exe().unwrap();
    let before = sha(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    write(
        &path,
        "test-source.rs",
        include_bytes!("thin_ray_interval_tests.rs"),
    );
    write(
        &path,
        "reference-source.rs",
        include_bytes!("thin_ray_interval_reference.rs"),
    );
    let cases = cases();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    write(
        &path,
        "adapter.txt",
        format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
    );
    let mut all = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .unwrap();
        let errors = std::sync::Arc::new(std::sync::Mutex::new(FixedErrors::default()));
        let captured = errors.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |e| {
            captured.lock().unwrap().record(&e)
        }));
        let pipeline_validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline_oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let pipeline_internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let layout_entries: Vec<_> = (0..=slots).map(|b| entry(b, slots)).collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &layout_entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let text = source(abi);
        write(&path, &format!("{abi:?}-source.wgsl"), &text);
        write(
            &path,
            &format!("{abi:?}-production.wgsl"),
            crate::pathtrace::shader_sources_for_abi(abi)[0].1,
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("ray_interval_probe"),
            compilation_options: Default::default(),
            cache: None,
        });
        let pipeline_ir = pollster::block_on(pipeline_internal.pop());
        let pipeline_or = pollster::block_on(pipeline_oom.pop());
        let pipeline_vr = pollster::block_on(pipeline_validation.pop());
        let pipeline_er = errors.lock().unwrap().clone();
        write(
            &path,
            &format!("{abi:?}-pipeline-errors.txt"),
            format!(
                "validation={} oom={} internal={} count={} first={} truncated={}\n",
                FixedMessage::debug(&pipeline_vr).text(),
                FixedMessage::debug(&pipeline_or).text(),
                FixedMessage::debug(&pipeline_ir).text(),
                pipeline_er.count,
                pipeline_er.first.text(),
                pipeline_er.first.truncated
            ),
        );
        if pipeline_ir.is_some()
            || pipeline_or.is_some()
            || pipeline_vr.is_some()
            || pipeline_er.count != 0
        {
            write(
                &path,
                "binary-after.sha256",
                sha(&std::fs::read(&binary).unwrap()),
            );
            panic!("pipeline stage error captured");
        }
        for (index, c) in cases.iter().enumerate() {
            let prefix = format!("{abi:?}-{index:02}");
            let total = data_bytes(c, abi);
            write(
                &path,
                &format!("{prefix}-case.txt"),
                format!(
                    "{} origin={:?} direction={:?} minimum={:?} maximum={} exclusion={} include_lights={} expectedkind={} expectedtbits={:08x} invalid={} coincident={} allocatedbytes={} limit={}\n",
                    c.name,
                    c.origin,
                    c.direction,
                    c.minimum,
                    c.maximum,
                    c.exclude_previous,
                    c.include_lights,
                    c.expected_kind,
                    c.expected_distance.to_bits(),
                    c.invalid,
                    c.coincident,
                    total,
                    BYTE_LIMIT
                ),
            );
            let v = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let o = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let mut params = [[0u32; 4]; 16];
            params[6] = [
                0,
                c.prepared.tlas_root,
                c.prepared.lights.len() as u32,
                c.prepared.instances.len() as u32,
            ];
            params[9][1] = u32::from(c.include_lights);
            params[10] = c.prepared.record_offsets;
            write(
                &path,
                &format!("{prefix}-params.bin"),
                bytemuck::cast_slice(&params),
            );
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let mut buffers = Vec::new();
            for b in 0..if abi == TraceAbi::Compact4 { 3 } else { 7 } {
                let raw = c.prepared.gpu_scene_bytes(abi, b);
                write(&path, &format!("{prefix}-input-{b}.bin"), raw);
                let padded;
                let bytes = if raw.is_empty() {
                    padded = vec![
                        0;
                        if abi == TraceAbi::Extended8 && b == 4 {
                            80
                        } else {
                            16
                        }
                    ];
                    padded.as_slice()
                } else {
                    raw
                };
                write(&path, &format!("{prefix}-upload-{b}.bin"), bytes);
                buffers.push(
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: None,
                        contents: bytes,
                        usage: wgpu::BufferUsages::STORAGE,
                    }),
                );
            }
            let input = [
                QueryPixel {
                    sum: [c.origin[0], c.origin[1], c.origin[2], c.maximum],
                    count: [
                        u32::from(c.exclude_previous),
                        u32::from(c.include_lights),
                        0,
                        0,
                    ],
                    catcher: [c.direction[0], c.direction[1], c.direction[2], 0.],
                    albedo: [c.minimum, 0., 0., 0.],
                    normal: [0.; 4],
                },
                QueryPixel::zeroed(),
            ];
            write(
                &path,
                &format!("{prefix}-pixels-input.bin"),
                bytemuck::cast_slice(&input),
            );
            let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &storage_wire::pad_fields(bytemuck::cast_slice(&input), STORAGE_STRIDE),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (2 * STORAGE_STRIDE) as u64,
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
                    .map(|(n, b)| wgpu::BindGroupEntry {
                        binding: n as u32 + 1,
                        resource: b.as_entire_binding(),
                    }),
            );
            entries.push(wgpu::BindGroupEntry {
                binding: slots,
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
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, (2 * STORAGE_STRIDE) as u64);
            queue.submit([encoder.finish()]);
            let (send, receive) = std::sync::mpsc::channel();
            readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = send.send(r);
            });
            let poll = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            });
            let mapped = receive.recv_timeout(std::time::Duration::from_secs(5));
            let ir = pollster::block_on(i.pop());
            let or = pollster::block_on(o.pop());
            let vr = pollster::block_on(v.pop());
            let er = errors.lock().unwrap().clone();
            write(
                &path,
                &format!("{prefix}-errors.txt"),
                format!(
                    "poll={poll:?} map={mapped:?} validation={} oom={} internal={} count={} first={} truncated={}\n",
                    FixedMessage::debug(&vr).text(),
                    FixedMessage::debug(&or).text(),
                    FixedMessage::debug(&ir).text(),
                    er.count,
                    er.first.text(),
                    er.first.truncated
                ),
            );
            if !poll.is_ok() || !matches!(mapped, Ok(Ok(()))) {
                write(
                    &path,
                    "binary-after.sha256",
                    sha(&std::fs::read(&binary).unwrap()),
                );
                panic!("stage error captured");
            }
            let map = match readback.slice(..).get_mapped_range() {
                Ok(map) => map,
                Err(error) => {
                    write(
                        &path,
                        &format!("{prefix}-map-range-error.txt"),
                        FixedMessage::debug(&error).text(),
                    );
                    write(
                        &path,
                        "binary-after.sha256",
                        sha(&std::fs::read(&binary).unwrap()),
                    );
                    panic!("map range stage error captured");
                }
            };
            write(&path, &format!("{prefix}-storage96.bin"), &map);
            let fields = storage_wire::project_fields(&map, STORAGE_STRIDE);
            write(&path, &format!("{prefix}-output.bin"), &fields);
            let rows: &[QueryPixel] = bytemuck::cast_slice(&fields);
            let old = rows[0];
            let next = rows[1];
            let baseline = old.sum.map(f32::to_bits) == old.catcher.map(f32::to_bits)
                && old.count
                    == std::array::from_fn(|n| {
                        (old.albedo[n] as u32) | ((old.normal[n] as u32) << 16)
                    });
            let neighbor = if c.name == "one-ulp" {
                let (first_index, first) = c
                    .prepared
                    .instances
                    .iter()
                    .enumerate()
                    .find(|(_, instance)| instance.meta[3] == 0)
                    .unwrap();
                let (next_index, _) = c
                    .prepared
                    .instances
                    .iter()
                    .enumerate()
                    .find(|(_, instance)| instance.meta[3] == 1)
                    .unwrap();
                let first_expected = reference::packed_axis_plane_distance(
                    c.origin[2],
                    c.direction[2],
                    first.inverse[2][2],
                    first.inverse[2][3],
                    c.prepared.triangles[0].positions[0][2],
                );
                old.count[3] == 1
                    && old.count[1] == first_index as u32
                    && next.count[1] == next_index as u32
                    && old.sum[0].to_bits() == first_expected.to_bits()
                    && old.sum[0].to_bits().checked_add(1) == Some(next.sum[0].to_bits())
            } else {
                true
            };
            let expected = neighbor
                && next.count[3] == c.expected_kind
                && next.sum[0].to_bits() == c.expected_distance.to_bits()
                && next.catcher[2] == u32::from(c.invalid) as f32
                && next.normal[0] == u32::from(c.coincident) as f32;
            let scopes = ir.is_none() && or.is_none() && vr.is_none() && er.count == 0;
            let pass = baseline && expected && scopes;
            all &= pass;
            verdict += &format!(
                "{prefix} {} old={old:?} next={next:?} baseline_pair={baseline} neighbor={neighbor} expected={expected} scopes={scopes} pass={pass}\n",
                c.name
            );
            write(&path, "partial-verdict.txt", &verdict);
            drop(map);
            readback.unmap();
        }
    }
    let after = sha(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}\npass={all} bin_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(all, "all original query raw saved: {}", path.display());
}
