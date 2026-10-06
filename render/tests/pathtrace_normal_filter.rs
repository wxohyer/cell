#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Scalar roughness-profile conformance only. This does not establish texture
//! eligibility, gamma handling, normalScale behavior or BSDF energy preservation.
use render::pathtrace::normal_filter::{QUANTIZATION_BOUND, SOURCE, unit_mean_roughness};
use wgpu::util::DeviceExt;

const ROUGHNESS: [f32; 8] = [0., 0.031, 0.032, 0.1, 0.3, 0.6, 0.95, 1.];

fn lengths() -> Vec<f32> {
    let q = QUANTIZATION_BOUND;
    let flat = 1. - q;
    vec![
        -1.,
        0.,
        q * 0.5,
        f32::from_bits(q.to_bits() - 1),
        q,
        f32::from_bits(q.to_bits() + 1),
        0.05,
        0.2,
        0.5,
        0.8,
        0.95,
        f32::from_bits(flat.to_bits() - 1),
        flat,
        f32::from_bits(flat.to_bits() + 1),
        1.,
        1.001,
        2.,
        1e30,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ]
}

/// Independent f64 author-code formula: evaluate the variance directly and
/// take one fourth power, rather than copy f32 saturation/sqrt control flow.
/// The profile's guard and rounded Lsafe boundary are part of its f32 contract:
/// near Lsafe=1 an f64-only sum could invent roughness where f32 retains exactly
/// the original material. All interior variance arithmetic stays in f64.
fn reference(roughness: f32, length: f32) -> f64 {
    if !length.is_finite() || length <= QUANTIZATION_BOUND {
        return roughness as f64;
    }
    let l = (length + QUANTIZATION_BOUND).min(1.) as f64;
    if l == 1. {
        return roughness as f64;
    }
    let variance = (1. - l * l) / (l * (3. - l * l));
    ((roughness as f64).powi(4) + variance).min(1.).powf(0.25)
}

fn unchanged(roughness: f32, length: f32) -> bool {
    !length.is_finite()
        || length <= QUANTIZATION_BOUND
        || (length + QUANTIZATION_BOUND).min(1.) == 1.
        || roughness == 1.
}

#[test]
fn cpu_unit_mean_profile_matches_f64_bounds_monotonicity_and_exact_plateaus() {
    let exact_quantum = 3f64.sqrt() / 255.;
    let q = QUANTIZATION_BOUND as f64;
    let ulp = f32::from_bits(QUANTIZATION_BOUND.to_bits() + 1) as f64 - q;
    assert!(
        (q - exact_quantum).abs() <= 0.5 * ulp,
        "quantization constant must be rounded sqrt(3)/255"
    );
    let lengths = lengths();
    let mut max_error = 0f64;
    for roughness in ROUGHNESS {
        for &length in &lengths {
            let actual = unit_mean_roughness(roughness, length);
            assert!(
                actual.is_finite() && (roughness..=1.).contains(&actual),
                "rho={roughness} L={length}: {actual}"
            );
            let expected = reference(roughness, length);
            let error = (actual as f64 - expected).abs();
            max_error = max_error.max(error);
            assert!(
                error <= 4e-6,
                "rho={roughness} L={length}: f32={actual}, f64={expected}"
            );
            if unchanged(roughness, length) {
                assert_eq!(
                    actual.to_bits(),
                    roughness.to_bits(),
                    "exact fallback/flat plateau: rho={roughness} L={length}"
                );
            }
        }
    }
    // Small/invalid means deliberately fall back, so the jump immediately above
    // q is not part of an overall monotonic-L guarantee. Check the active domain.
    let mut active: Vec<_> = lengths
        .iter()
        .copied()
        .filter(|l| l.is_finite() && *l > QUANTIZATION_BOUND)
        .collect();
    active.sort_by(f32::total_cmp);
    for roughness in ROUGHNESS {
        for pair in active.windows(2) {
            assert!(
                unit_mean_roughness(roughness, pair[0]) >= unit_mean_roughness(roughness, pair[1]),
                "L monotonicity: rho={roughness}, {pair:?}"
            );
        }
    }
    for length in lengths {
        for pair in ROUGHNESS.windows(2) {
            assert!(
                unit_mean_roughness(pair[0], length) <= unit_mean_roughness(pair[1], length),
                "rho monotonicity: L={length}, {pair:?}"
            );
        }
    }
    println!(
        "normal-filter CPU: f64 max error={max_error:.3e}, bounded, monotone active-L/rho, exact fallbacks and flat plateau"
    );
}

const HARNESS: &str = r#"
@group(0) @binding(0) var<storage,read> normal_cases:array<vec4<f32>>;
@group(0) @binding(1) var<storage,read_write> normal_measurements:array<vec4<f32>>;
@compute @workgroup_size(64) fn measure_normal_filter(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&normal_cases) {return;}
    let c=normal_cases[id.x];let result=unit_mean_roughness(c.x,c.y);
    normal_measurements[id.x]=vec4<f32>(result,unit_mean_roughness(c.x,c.y),NORMAL_QUANTIZATION_BOUND,c.x);
}
"#;

#[test]
fn production_normal_filter_wgsl_matches_independent_f64_grid_and_cpu() {
    let (device, queue) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("real normal-filter GPU adapter");
        println!("normal-filter adapter: {:?}", adapter.get_info());
        adapter.request_device(&Default::default()).await.unwrap()
    });
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production unit-mean normal filter"),
        source: wgpu::ShaderSource::Wgsl(format!("{SOURCE}\n{HARNESS}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("production unit-mean normal filter"),
        layout: None,
        module: &shader,
        entry_point: Some("measure_normal_filter"),
        compilation_options: Default::default(),
        cache: None,
    });
    let lengths = lengths();
    let cases: Vec<[f32; 4]> = ROUGHNESS
        .iter()
        .flat_map(|r| lengths.iter().map(move |l| [*r, *l, 0., 0.]))
        .collect();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("normal mean length and roughness boundary grid"),
        contents: bytemuck::cast_slice(&cases),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = cases.len() as u64 * 16;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("normal filter measurements"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("normal filter readback"),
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
        .map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    let mut max_reference_error = 0f64;
    let mut max_cpu_error = 0f32;
    for (c, v) in cases.iter().zip(values) {
        let [roughness, length, _, _] = *c;
        let actual = v[0];
        assert!(
            actual.is_finite() && (roughness..=1.).contains(&actual),
            "GPU rho={roughness} L={length}: {actual}"
        );
        assert_eq!(actual.to_bits(), v[1].to_bits(), "repeated helper address");
        assert_eq!(
            v[2].to_bits(),
            QUANTIZATION_BOUND.to_bits(),
            "shared quantum constant"
        );
        assert_eq!(v[3].to_bits(), roughness.to_bits());
        let reference_error = (actual as f64 - reference(roughness, length)).abs();
        let cpu_error = (actual - unit_mean_roughness(roughness, length)).abs();
        max_reference_error = max_reference_error.max(reference_error);
        max_cpu_error = max_cpu_error.max(cpu_error);
        assert!(
            reference_error <= 4e-6 && cpu_error <= 4e-6,
            "rho={roughness} L={length}: GPU={actual} f64={} CPU={}",
            reference(roughness, length),
            unit_mean_roughness(roughness, length)
        );
        if unchanged(roughness, length) {
            assert_eq!(
                actual.to_bits(),
                roughness.to_bits(),
                "GPU exact fallback/flat plateau: rho={roughness} L={length}"
            );
        }
    }
    let mut active: Vec<_> = lengths
        .iter()
        .enumerate()
        .filter(|(_, l)| l.is_finite() && **l > QUANTIZATION_BOUND)
        .collect();
    active.sort_by(|a, b| a.1.total_cmp(b.1));
    for (r_index, roughness) in ROUGHNESS.iter().enumerate() {
        for pair in active.windows(2) {
            let first = values[r_index * lengths.len() + pair[0].0][0];
            let second = values[r_index * lengths.len() + pair[1].0][0];
            assert!(
                first >= second,
                "GPU L monotonicity: rho={roughness} {:?}",
                (pair[0].1, pair[1].1)
            );
        }
    }
    for (l_index, length) in lengths.iter().enumerate() {
        for r_index in 1..ROUGHNESS.len() {
            let first = values[(r_index - 1) * lengths.len() + l_index][0];
            let second = values[r_index * lengths.len() + l_index][0];
            assert!(
                first <= second,
                "GPU rho monotonicity: L={length}, rho={}..{}",
                ROUGHNESS[r_index - 1],
                ROUGHNESS[r_index]
            );
        }
    }
    println!(
        "normal-filter GPU: {} cases, f64 max error={max_reference_error:.3e}, CPU max error={max_cpu_error:.3e}; no scene or BSDF energy inference",
        cases.len()
    );
    drop(mapped);
    readback.unmap();
    assert!(pollster::block_on(scope.pop()).is_none());
}
