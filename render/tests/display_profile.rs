//! Real-device checks of the shared display helper only: no path integration,
//! alpha, receiver, texture encoding or scene rendering is inferred from these.
#![cfg(not(target_arch = "wasm32"))]
use cell_3d::render_recipe::RecipeDisplayProfile;
use render::display::{DISPLAY_WGSL, exposure_gain, map_channel};
use wgpu::util::DeviceExt;

const PROFILES: [RecipeDisplayProfile; 2] = [
    RecipeDisplayProfile::NarkowiczFit,
    RecipeDisplayProfile::LinearClamp,
];
const LADDER: [f32; 16] = [
    -1.,
    -0.,
    0.,
    1e-8,
    0.003,
    0.18,
    1.,
    2.,
    16.,
    1e10,
    1e18,
    1e20,
    f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
];
const EXPOSURES: [f32; 9] = [-100., -20., -19.5, -1., 0., 0.5, 19.5, 20., 100.];

fn legacy(x: f32) -> f32 {
    let x = x.max(0.);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0., 1.)
}
fn profile_index(profile: RecipeDisplayProfile) -> u32 {
    match profile {
        RecipeDisplayProfile::NarkowiczFit => 0,
        RecipeDisplayProfile::LinearClamp => 1,
    }
}

#[test]
fn cpu_display_profiles_preserve_normal_fit_and_bound_extreme_hdr_and_ev() {
    for profile in PROFILES {
        for x in LADDER {
            let actual = map_channel(x, profile);
            assert!(actual.is_finite() && (0. ..=1.).contains(&actual));
            if x.is_nan() || x <= 0. {
                assert_eq!(actual, 0.);
            }
            if x > 1e18 {
                assert_eq!(actual, 1.);
            }
            if profile == RecipeDisplayProfile::LinearClamp && x.is_finite() {
                assert_eq!(actual, x.clamp(0., 1.));
            }
            if profile == RecipeDisplayProfile::NarkowiczFit && x.is_finite() && x > 0. && x <= 1e18
            {
                assert_eq!(
                    actual.to_bits(),
                    legacy(x).to_bits(),
                    "normal fit changed at {x}"
                );
            }
        }
    }
    for ev in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(exposure_gain(ev).is_err());
    }
    for ev in EXPOSURES {
        let gain = exposure_gain(ev).unwrap();
        assert!(gain.is_finite() && gain > 0.);
        assert_eq!(gain, 2f32.powf(ev.clamp(-20., 20.)));
    }
    assert_eq!(exposure_gain(-100.).unwrap(), exposure_gain(-20.).unwrap());
    assert_eq!(exposure_gain(100.).unwrap(), exposure_gain(20.).unwrap());
}

const HARNESS: &str = r#"
struct DisplayCase { rgb_ev:vec4<f32>, mode:vec4<u32> }
@group(0) @binding(0) var<storage,read> display_cases:array<DisplayCase>;
@group(0) @binding(1) var<storage,read_write> measurements:array<vec4<f32>>;
fn old_fit(x:f32)->f32 {
    // Only evaluate the old formula where its intermediates remain finite.
    if !(x>=0.0 && x<=1e18) {return 0.0;}
    return clamp((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14),0.0,1.0);
}
@compute @workgroup_size(64) fn measure_display(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&display_cases) {return;}
    let c=display_cases[id.x];let gain=exp2(clamp(c.rgb_ev.w,-20.0,20.0));
    let rgb=c.rgb_ev.xyz*gain;
    measurements[id.x*2u]=vec4<f32>(display_map(rgb,c.mode.x),gain);
    measurements[id.x*2u+1u]=vec4<f32>(old_fit(rgb.x),old_fit(rgb.y),old_fit(rgb.z),display_channel(rgb.x,c.mode.x));
}
"#;

#[test]
fn production_display_wgsl_matches_cpu_for_hdr_rgb_profiles_and_exposure_boundaries() {
    let (device, queue) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("real display GPU adapter");
        println!("display profile adapter: {:?}", adapter.get_info());
        adapter.request_device(&Default::default()).await.unwrap()
    });
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shared production display profile"),
        source: wgpu::ShaderSource::Wgsl(format!("{DISPLAY_WGSL}\n{HARNESS}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("shared production display profile"),
        layout: None,
        module: &shader,
        entry_point: Some("measure_display"),
        compilation_options: Default::default(),
        cache: None,
    });
    // Wire representation is two vec4 blocks; the first uses f32 bit patterns.
    let mut cases: Vec<[[u32; 4]; 2]> = Vec::new();
    for profile in PROFILES {
        for ev in EXPOSURES {
            for (index, &r) in LADDER.iter().enumerate() {
                let rgb = [
                    r,
                    LADDER[(index + 5) % LADDER.len()],
                    LADDER[(index + 9) % LADDER.len()],
                ];
                cases.push([
                    [rgb[0], rgb[1], rgb[2], ev].map(f32::to_bits),
                    [profile_index(profile), 0, 0, 0],
                ]);
            }
        }
    }
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("HDR profile RGB and EV ladder"),
        contents: bytemuck::cast_slice(&cases),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = cases.len() as u64 * 32;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("display measurements"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("display readback"),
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
    let actual: &[[f32; 8]] = bytemuck::cast_slice(&mapped);
    let mut max_error = 0f32;
    for (index, (c, actual)) in cases.iter().zip(actual).enumerate() {
        let ev = f32::from_bits(c[0][3]);
        let gain = exposure_gain(ev).unwrap();
        let profile = PROFILES[c[1][0] as usize];
        assert!(
            (actual[3] - gain).abs() <= gain * 2e-6,
            "EV={ev}: GPU gain {} CPU {gain}",
            actual[3]
        );
        for channel in 0..3 {
            let x = f32::from_bits(c[0][channel]) * gain;
            let expected = map_channel(x, profile);
            let value = actual[channel];
            assert!(
                value.is_finite() && (0. ..=1.).contains(&value),
                "case={index} channel={channel} {value}"
            );
            let error = (value - expected).abs();
            max_error = max_error.max(error);
            assert!(
                error < 2e-6,
                "case={index} channel={channel} x={x} profile={profile:?}: GPU={value} CPU={expected}"
            );
            if profile == RecipeDisplayProfile::NarkowiczFit && x.is_finite() && x > 0. && x <= 1e18
            {
                assert_eq!(
                    value.to_bits(),
                    actual[4 + channel].to_bits(),
                    "normal GPU fit changed at {x}"
                );
            }
            if x > 1e18 {
                assert_eq!(value, 1., "huge HDR must saturate, case={index}");
            }
        }
        assert_eq!(
            actual[0].to_bits(),
            actual[7].to_bits(),
            "vector/scalar helper disagreement"
        );
    }
    println!(
        "display profile RGB cases={} max CPU/GPU error={max_error:.3e}; finite bounded outputs, normal fitted arithmetic and extreme HDR saturation",
        cases.len()
    );
    drop(mapped);
    readback.unmap();
    assert!(pollster::block_on(scope.pop()).is_none());
}
