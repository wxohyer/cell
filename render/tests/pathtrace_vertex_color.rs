//! Actual production WGSL vertex-color arithmetic on a real compute device.
//! The production Triangle declaration and vertex_color function are extracted
//! verbatim. This numerical harness does not validate the scene-buffer ABI,
//! triangle intersection, radiometry, or end-to-end render behavior.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use wgpu::util::DeviceExt;

const HARNESS: &str = r#"
struct ColorCase { colors:array<vec4<f32>,3>, bary:vec4<f32> }
@group(0) @binding(0) var<storage,read> color_cases:array<ColorCase>;
@group(0) @binding(1) var<storage,read_write> color_values:array<vec4<f32>>;
@compute @workgroup_size(64) fn measure_vertex_color(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&color_cases) {return;}
    let c=color_cases[id.x];
    var triangle:Triangle;
    triangle.colors=c.colors;
    color_values[id.x]=vertex_color(triangle,c.bary.xy);
}
"#;

struct Case {
    data: [[f32; 4]; 4],
    label: String,
}

fn push(cases: &mut Vec<Case>, colors: [[f32; 4]; 3], bary: [f32; 2], label: String) {
    assert!(bary[0] >= 0. && bary[1] >= 0. && bary[0] + bary[1] <= 1.);
    assert!(colors.iter().flatten().all(|v| (0. ..=1.).contains(v)));
    cases.push(Case {
        data: [colors[0], colors[1], colors[2], [bary[0], bary[1], 0., 0.]],
        label,
    });
}

fn next(state: &mut u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state
}

fn cases() -> Vec<Case> {
    let mut cases = vec![];
    let palettes = [
        [[1.; 4]; 3],
        [[0.37; 4]; 3],
        [[0., 0.37, 1., 1e-8]; 3],
        [
            [0.01, 1., 0.37, 1.],
            [0., 1e-8, 0.37, 1e-8],
            [0., 1e-8, 0.37, 1e-8],
        ],
        [
            [0., 1., 0.5, 0.25],
            [1., 0., 1e-8, 0.75],
            [1e-8, 0.37, 1., 0.],
        ],
    ];
    for (palette, colors) in palettes.into_iter().enumerate() {
        // Dyadic 2D grid: every represented point is an exact convex coordinate.
        // It includes all three vertices and every edge, not just interior rays.
        for x in 0..=32 {
            for y in 0..=32 - x {
                push(
                    &mut cases,
                    colors,
                    [x as f32 / 32., y as f32 / 32.],
                    format!("palette {palette}, grid ({x}, {y})"),
                );
            }
        }
        // Valid under the production f32 u+v<=1 intersection check. The real
        // sum of these two f32 values can exceed one by a rounding residue.
        push(
            &mut cases,
            colors,
            [0.006, 0.994],
            format!("palette {palette}, former negative-difference boundary"),
        );
    }
    let mut state = 0x9e37_79b9;
    for index in 0..4096 {
        let colors = std::array::from_fn(|_| {
            std::array::from_fn(|_| (next(&mut state) >> 8) as f32 / 16_777_215.)
        });
        const DEN: u32 = 1 << 20;
        let mut u = next(&mut state) & (DEN - 1);
        let mut v = next(&mut state) & (DEN - 1);
        if u + v > DEN {
            u = DEN - u;
            v = DEN - v;
        }
        push(
            &mut cases,
            colors,
            [u as f32 / DEN as f32, v as f32 / DEN as f32],
            format!("deterministic random convex case {index}"),
        );
        // Every random palette also checks all three exact vertex endpoints.
        for (vertex, bary) in [[0., 0.], [1., 0.], [0., 1.]].into_iter().enumerate() {
            push(
                &mut cases,
                colors,
                bary,
                format!("random palette {index}, vertex {vertex}"),
            );
        }
    }
    cases
}

fn production_source() -> String {
    let (_, source) = render::pathtrace::shader_sources()
        .into_iter()
        .find(|(name, _)| *name == "render.pathtrace.integrator")
        .expect("production integrator source");
    let triangle_start = source
        .find("struct Triangle {")
        .expect("production Triangle");
    let triangle_end = source[triangle_start..]
        .find("\nstruct BvhNode")
        .map(|offset| triangle_start + offset)
        .expect("end of production Triangle");
    let helper_start = source
        .find("fn vertex_color(")
        .expect("production vertex_color");
    let helper_end = source[helper_start..]
        .find("\nfn opacity(")
        .map(|offset| helper_start + offset)
        .expect("end of production vertex_color");
    format!(
        "{}\n{}\n{HARNESS}",
        &source[triangle_start..triangle_end],
        &source[helper_start..helper_end]
    )
}

#[test]
fn production_vertex_color_preserves_constants_endpoints_and_convex_bounds() {
    let cases = cases();
    let inputs: Vec<_> = cases.iter().map(|case| case.data).collect();
    let (device, queue) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("vertex-color regression requires an actual GPU");
        eprintln!("vertex-color adapter: {:?}", adapter.get_info());
        adapter.request_device(&Default::default()).await.unwrap()
    });
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production vertex-color arithmetic"),
        source: wgpu::ShaderSource::Wgsl(production_source().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("production vertex-color arithmetic"),
        layout: None,
        module: &shader,
        entry_point: Some("measure_vertex_color"),
        compilation_options: Default::default(),
        cache: None,
    });
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vertex colors and barycentric cases"),
        contents: bytemuck::cast_slice(&inputs),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = cases.len() as u64 * 16;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vertex-color results"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vertex-color readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups((cases.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    assert_eq!(values.len(), cases.len());
    let mut maximum_error = 0f64;
    for (case, actual) in cases.iter().zip(values) {
        let [a, b, c, bary] = case.data;
        let u = f64::from(bary[0]);
        let v = f64::from(bary[1]);
        // Independent f64 convex reference. For f32-accepted edge points only,
        // remove a tiny negative weight and normalize the remaining weights.
        let weights = [(1. - u - v).max(0.), u, v];
        let weight_sum = weights.iter().sum::<f64>();
        let endpoint = match [bary[0], bary[1]] {
            [0., 0.] => Some(a),
            [1., 0.] => Some(b),
            [0., 1.] => Some(c),
            _ => None,
        };
        for channel in 0..4 {
            let lower = a[channel].min(b[channel]).min(c[channel]);
            let upper = a[channel].max(b[channel]).max(c[channel]);
            let value = actual[channel];
            assert!(
                value.is_finite() && value >= lower && value <= upper,
                "{} channel {channel}: {value} outside [{lower}, {upper}]",
                case.label
            );
            let expected = (f64::from(a[channel]) * weights[0]
                + f64::from(b[channel]) * weights[1]
                + f64::from(c[channel]) * weights[2])
                / weight_sum;
            let error = (f64::from(value) - expected).abs();
            maximum_error = maximum_error.max(error);
            assert!(
                error <= 4. * f64::from(f32::EPSILON),
                "{} channel {channel}: {value} != f64 convex {expected}",
                case.label
            );
            if lower.to_bits() == upper.to_bits() {
                assert_eq!(
                    value.to_bits(),
                    lower.to_bits(),
                    "{} constant channel {channel}",
                    case.label
                );
            }
            if let Some(endpoint) = endpoint {
                assert_eq!(
                    value.to_bits(),
                    endpoint[channel].to_bits(),
                    "{} endpoint channel {channel}",
                    case.label
                );
            }
        }
    }
    eprintln!(
        "vertex-color: {} cases, maximum f64 error {maximum_error:.3e}; constants/endpoints exact, every component within its convex bounds",
        cases.len()
    );
    drop(mapped);
    readback.unmap();
    assert!(pollster::block_on(errors.pop()).is_none());
}
