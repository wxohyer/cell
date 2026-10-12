#![cfg(feature = "pathtrace")]
//! T2a standalone helper. CPU tests validate Naga structure and diagnostic
//! fixtures, not GPU arithmetic. The explicit ignored test evaluates coefficients
//! and selector boundaries; no material ABI, BSDF, visibility or Job is exercised.

const HELPER: &str = include_str!("../src/pathtrace/shaders/thin_transmission.wgsl");
const BINS: u32 = 1 << 24;
const NONE: u32 = u32::MAX;
const HARNESS: &str = r#"
struct ThinCase { optics:vec4<f32>, weights:vec4<f32>, selectors:vec4<u32> }
struct ThinOutput { fresnel:vec4<f32>, sheet:vec4<f32>, bins:vec4<u32>, selected:vec4<u32> }
@group(0) @binding(0) var<storage,read> thin_cases:array<ThinCase>;
@group(0) @binding(1) var<storage,read_write> thin_output:array<ThinOutput>;
@compute @workgroup_size(64) fn thin_diagnostic(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&thin_cases) {return;}
    let c=thin_cases[id.x];
    let f=thin_scalar_fresnel(c.optics.x,c.optics.y);
    let s=thin_sheet_coefficients(c.optics.x,c.optics.y);
    let pmf=thin_four_pmf(c.weights);
    thin_output[id.x]=ThinOutput(vec4<f32>(f.reflection,f.transmission,f32(f.valid),f32(pmf.valid)),
        vec4<f32>(s.reflection,s.transmission,f32(s.valid),0.0),pmf.bins,
        vec4<u32>(thin_four_select(pmf,c.selectors.x),thin_four_select(pmf,c.selectors.y),
            thin_four_select(pmf,c.selectors.z),thin_four_select(pmf,c.selectors.w)));
}
"#;

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Case {
    optics: [f32; 4],
    weights: [f32; 4],
    selectors: [u32; 4],
}
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Output {
    fresnel: [f32; 4],
    sheet: [f32; 4],
    bins: [u32; 4],
    selected: [u32; 4],
}

fn source() -> String {
    format!("{HELPER}\n{HARNESS}")
}

// Independent f64 equations from the approved T0 contract, using conventional
// unscaled s/p amplitudes. No production helper or LUT is used as the answer.
fn golden(ior: f32, cosine: f32) -> Option<([f64; 2], [f64; 2])> {
    if !ior.is_finite()
        || !(ior == 0. || (1. ..=4.).contains(&ior))
        || !cosine.is_finite()
        || cosine.abs() > 1.
    {
        return None;
    }
    let (f, u) = if ior == 0. {
        (1., 0.)
    } else if ior == 1. {
        (0., 1.)
    } else {
        let eta = f64::from(ior);
        let c = f64::from(cosine.abs());
        // Stable Snell radicand; 1 - nearly-one loses double precision for
        // etaNext1/c=1e-4 and cannot serve as the independent high-precision answer.
        let ct = (((eta - 1.) * (eta + 1.) + c * c) / (eta * eta)).sqrt();
        let rs = (c - eta * ct) / (c + eta * ct);
        let rp = (eta * c - ct) / (eta * c + ct);
        let f = 0.5 * (rs * rs + rp * rp);
        let u = 0.5
            * (4. * c * eta * ct / (c + eta * ct).powi(2)
                + 4. * eta * c * ct / (eta * c + ct).powi(2));
        (f, u)
    };
    Some(([f, u], [2. * f / (1. + f), u / (1. + f)]))
}

#[test]
fn rationalized_amplitudes_match_independent_traditional_f64_grid() {
    for case in cases() {
        let eta = f64::from(case.optics[0]);
        let c = f64::from(case.optics[1].abs());
        if !(eta > 1. && eta <= 4. && c > 0. && c <= 1.) {
            continue;
        }
        let (traditional, _) = golden(case.optics[0], case.optics[1]).unwrap();
        let inverse = 1. / eta;
        // Algebraic reference from eta directly. Do not amplify the separately
        // rounded f64 reciprocal by subtracting it from one near index matching.
        let difference = (eta - 1.) * (eta + 1.) / (eta * eta);
        let ct = (difference + (c * inverse).powi(2)).sqrt();
        let rs = -difference / (c * inverse + ct).powi(2);
        let rp = difference * (c * c * (1. + inverse * inverse) - inverse * inverse)
            / (c + ct * inverse).powi(2);
        let reflection = 0.5 * (rs * rs + rp * rp);
        assert!(reflection > 0.);
        assert!(
            (reflection - traditional[0]).abs() <= 1e-12,
            "eta={eta} cos={c}: {reflection} vs {}",
            traditional[0]
        );
        if traditional[0] < 1e-4 {
            assert!((reflection - traditional[0]).abs() <= 1e-7 * traditional[0]);
        }
        assert!((reflection + traditional[1] - 1.).abs() < 1e-12);
        let u_pol = |a: f64, b: f64, r: f64| {
            if r <= 0.5 {
                1. - r
            } else {
                4. * a * b / (a + b).powi(2)
            }
        };
        let u = 0.5 * (u_pol(c * inverse, ct, rs * rs) + u_pol(c, ct * inverse, rp * rp));
        assert!(u > 0. && u <= 1.);
        assert!((reflection + u - 1.).abs() < 1e-12);
        assert!((u - traditional[1]).abs() <= 1e-12);
    }
}

// Integer-layout proof for the proposal-only common scaling. The f64 exact
// power product below is the independent answer, not a GPU numeric result.
fn scaled_weight_reference(value: f32, shift: i32) -> f32 {
    assert!((-127..=126).contains(&shift));
    let bits = value.to_bits() & 0x7fff_ffff;
    if bits == 0 {
        return 0.;
    }
    let exponent = ((bits >> 23) & 255) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent > 0 {
        let target = exponent + shift;
        assert!(target <= 127);
        return if target <= 0 {
            0.
        } else {
            f32::from_bits((target as u32) << 23 | mantissa)
        };
    }
    let power = shift - 149;
    if power < -126 {
        return 0.;
    }
    mantissa as f32 * f32::from_bits(((power + 127) as u32) << 23)
}

#[test]
fn common_exponent_scaling_exactness_range_and_discarded_mass_bound() {
    for maximum_exponent in 1..=254 {
        let shift = 127 - maximum_exponent;
        let maximum = f32::from_bits((maximum_exponent as u32) << 23 | 0x7f_ffff);
        let normalized_maximum = scaled_weight_reference(maximum, shift);
        assert!((1. ..2.).contains(&normalized_maximum));
        assert!(4. * f64::from(normalized_maximum) < 8.);
        for exponent in [1, maximum_exponent / 2 + 1, maximum_exponent] {
            for mantissa in [0, 1, 0x123456, 0x7f_ffff] {
                let value = f32::from_bits((exponent as u32) << 23 | mantissa);
                let got = scaled_weight_reference(value, shift);
                let exact = f64::from(value) * 2f64.powi(shift);
                if got > 0. {
                    assert_eq!(f64::from(got), exact);
                } else {
                    assert!(exact < f64::from(f32::MIN_POSITIVE));
                }
            }
        }
        for mantissa in [1, 2, 3, 0x3f_ffff, 0x40_0000, 0x7f_fffe, 0x7f_ffff] {
            let value = f32::from_bits(mantissa);
            let got = scaled_weight_reference(value, shift);
            let exact = f64::from(value) * 2f64.powi(shift);
            if got > 0. {
                assert_eq!(f64::from(got), exact);
            } else {
                assert!(exact < 2f64.powi(-104));
            }
        }
        assert_eq!(scaled_weight_reference(0., shift), 0.);
        assert_eq!(scaled_weight_reference(-0., shift), 0.);
    }
    // Every discarded subnormal class has mantissa<2^23 and power<-126.
    // At most four discarded scaled weights, total scaled mass<2^-102,
    // denominator>=1: total expected selector mass<2^-78 bins. Normal-derived
    // underflows are even smaller. This is vastly below half a bin, without
    // deleting ORIGINAL nonzero support or modifying any physical coefficient.
    assert!(4. * 2f64.powi(-104) * f64::from(BINS) < 0.5);
    for weights in [
        [f32::MAX; 4],
        [1., 0., 0., 1e-30],
        [0., 0., f32::from_bits(1), 1.],
    ] {
        let bins = mass_reference(weights).unwrap();
        for (value, count) in weights.into_iter().zip(bins) {
            assert_eq!(value > 0., count > 0);
        }
    }
    assert!(mass_reference([f32::from_bits(1); 4]).is_none());
}

#[cfg(not(target_arch = "wasm32"))]
fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch <= '\u{1f}' => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn capture_raw(
    cases: &[Case],
    output: &[Output],
    adapter: &wgpu::AdapterInfo,
    validation: &str,
) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-helper";
    let run =
        std::env::var("CELL_THIN_DIAGNOSTIC_RUN").expect("explicit unique raw capture run label");
    assert!(
        !run.is_empty()
            && run.len() <= 64
            && run
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    );
    let root = std::path::Path::new(ROOT).canonicalize().unwrap();
    let directory = root.join(format!("raw-{run}"));
    // Create a fresh single child, never follow/reuse a pre-existing symlink or
    // overwrite an earlier successful/failed diagnostic's raw buffer evidence.
    std::fs::create_dir(&directory).expect("fresh capture directory, choose a new run label");
    assert_eq!(
        directory.canonicalize().unwrap().parent(),
        Some(root.as_path())
    );
    assert!(cfg!(target_endian = "little"));
    std::fs::write(directory.join("cases.bin"), bytemuck::cast_slice(cases)).unwrap();
    std::fs::write(
        directory.join("gpu-output.bin"),
        bytemuck::cast_slice(output),
    )
    .unwrap();
    let positive_coefficients = output
        .iter()
        .flat_map(|row| [row.fresnel[0], row.fresnel[1], row.sheet[0], row.sheet[1]])
        .filter(|value| value.is_finite() && *value > 0.)
        .count();
    let valid_optics = output
        .iter()
        .filter(|row| row.fresnel[2] == 1. && row.sheet[2] == 1.)
        .count();
    let valid_pmf = output.iter().filter(|row| row.fresnel[3] == 1.).count();
    let probe = format!(
        "{{\n\"adapter\":{},\n\"backend\":{},\n\"validation\":{},\n\"rows\":{},\n\"case_bytes\":48,\n\"output_bytes\":64,\n\"endianness\":\"little\",\n\"case_layout\":[\"optics:f32x4:offset0\",\"weights:f32x4:offset16\",\"selectors:u32x4:offset32\"],\n\"output_layout\":[\"fresnel:f32x4:offset0\",\"sheet:f32x4:offset16\",\"bins:u32x4:offset32\",\"selected:u32x4:offset48\"],\n\"valid_optics_rows\":{},\n\"valid_pmf_rows\":{},\n\"positive_coefficient_values\":{},\n\"helper_sha256\":\"{:x}\",\n\"test_sha256\":\"{:x}\",\n\"status\":\"raw_captured_before_numeric_assertions\",\n\"storage_buffers\":2,\n\"material_abi_or_job\":false\n}}\n",
        json_string(&format!("{adapter:?}")),
        json_string(&format!("{:?}", adapter.backend)),
        json_string(validation),
        cases.len(),
        valid_optics,
        valid_pmf,
        positive_coefficients,
        Sha256::digest(HELPER.as_bytes()),
        Sha256::digest(include_bytes!("pathtrace_thin_transmission_shader.rs")),
    );
    std::fs::write(directory.join("probe.json"), probe).unwrap();
    directory
}

// An integer-bin expectation for the diagnostic fixtures. Ordinary multi-family
// values are evaluated in f64 from the actual f32 inputs. GPU division rounding
// is separately bounded (two bins); exact power-of-two/tiny floor fixtures must
// reproduce every bin exactly.
fn mass_reference(weights: [f32; 4]) -> Option<[u32; 4]> {
    if weights.iter().any(|v| !v.is_finite() || *v < 0.) {
        return None;
    }
    let mut active = weights.iter().filter(|v| **v > 0.).count() as u32;
    if active == 0 {
        return Some([0; 4]);
    }
    if active > 1 && weights.iter().copied().fold(0f32, f32::max).is_subnormal() {
        return None;
    }
    let total: f64 = weights.iter().map(|v| f64::from(*v)).sum();
    let mut remaining = BINS;
    let mut out = [0; 4];
    for (i, value) in weights.into_iter().enumerate() {
        if value <= 0. {
            continue;
        }
        active -= 1;
        let count = if active == 0 {
            remaining
        } else {
            (f64::from(value) / total * f64::from(BINS)).round() as u32
        };
        out[i] = count.clamp(1, remaining - active);
        remaining -= out[i];
    }
    Some(out)
}

fn select_reference(bins: [u32; 4], selector: u32) -> u32 {
    if selector >= BINS {
        return NONE;
    }
    let mut end = 0;
    for (i, count) in bins.into_iter().enumerate() {
        end += count;
        if selector < end {
            return i as u32;
        }
    }
    NONE
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for ior in [
        0.,
        1.,
        f32::from_bits(1f32.to_bits() + 1),
        1.33,
        1.5,
        2.42,
        4.,
    ] {
        for cosine in [0., -0., 1e-6, 1e-4, 0.01, 0.1, 0.5, 0.8, 1., -0.5] {
            cases.push(Case {
                optics: [ior, cosine, 0., 0.],
                weights: [1.; 4],
                selectors: [0, BINS / 4 - 1, BINS / 4, BINS - 1],
            });
        }
    }
    let minimum = f32::from_bits(1);
    for weights in [
        [0.; 4],
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
        [1., 1., 0., 0.],
        [1., 0., 0., 1e-30],
        [0., 0., minimum, 1.],
        [1., 2., 3., 4.],
        [f32::MAX; 4],
        [minimum, 0., 0., 0.],
        [minimum; 4],
        [-0.; 4],
        [-minimum, 0., 0., 1.],
        [f32::NAN, 1., 0., 0.],
        [f32::INFINITY, 1., 0., 0.],
    ] {
        let bins = mass_reference(weights).unwrap_or([0; 4]);
        let boundaries = if bins.iter().sum::<u32>() == 0 {
            [0, 1, BINS - 1, BINS]
        } else {
            [0, bins[0].saturating_sub(1), bins[0], BINS - 1]
        };
        cases.push(Case {
            optics: [1.5, 1., 0., 0.],
            weights,
            selectors: boundaries,
        });
        if bins.iter().sum::<u32>() == BINS {
            let mut begin = 0;
            for count in bins {
                if count > 0 {
                    cases.push(Case {
                        optics: [1.5, 1., 0., 0.],
                        weights,
                        selectors: [begin, begin + count - 1, begin + count, BINS],
                    });
                }
                begin += count;
            }
        }
    }
    for optics in [
        [f32::NAN, 0.5, 0., 0.],
        [f32::INFINITY, 0.5, 0., 0.],
        [0.5, 0.5, 0., 0.],
        [-1., 0.5, 0., 0.],
        [f32::from_bits(4f32.to_bits() + 1), 0.5, 0., 0.],
        [1.5, f32::NAN, 0., 0.],
        [1.5, f32::INFINITY, 0., 0.],
        [1.5, f32::from_bits(1f32.to_bits() + 1), 0., 0.],
    ] {
        cases.push(Case {
            optics,
            weights: [1., 0., 0., 0.],
            selectors: [0, 1, BINS - 1, BINS],
        });
    }
    cases
}

#[test]
fn standalone_helper_and_diagnostic_parse_validate_in_naga() {
    let module = wgpu::naga::front::wgsl::parse_str(&source()).unwrap();
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
    assert_eq!(module.entry_points.len(), 1);
    assert_eq!(module.entry_points[0].name, "thin_diagnostic");
    assert_eq!(std::mem::size_of::<Case>(), 48);
    assert_eq!(std::mem::size_of::<Output>(), 64);
}

#[test]
fn diagnostic_uses_t0_independent_limits_and_complete_probability_fixtures() {
    let (single, sheet) = golden(1.5, 1.).unwrap();
    assert!((single[0] - 1. / 25.).abs() < 1e-15);
    assert!((sheet[0] - 1. / 13.).abs() < 1e-15);
    assert!((sheet[1] - 12. / 13.).abs() < 1e-15);
    for case in cases() {
        if let Some((single, sheet)) = golden(case.optics[0], case.optics[1]) {
            for pair in [single, sheet] {
                assert!((pair[0] + pair[1] - 1.).abs() < 1e-12);
            }
        }
        if let Some(bins) = mass_reference(case.weights) {
            let sum = bins.iter().sum::<u32>();
            assert!(sum == 0 || sum == BINS);
            for (weight, count) in case.weights.into_iter().zip(bins) {
                assert_eq!(weight > 0., count > 0);
            }
            for selector in case.selectors {
                let selected = select_reference(bins, selector);
                assert!(selected < 4 || selected == NONE);
            }
        }
    }
}

#[test]
fn reference_mass_floor_single_family_and_all_cdf_edges_are_exact() {
    assert_eq!(mass_reference([1.; 4]).unwrap(), [BINS / 4; 4]);
    assert_eq!(
        mass_reference([1., 0., 0., 1e-30]).unwrap(),
        [BINS - 1, 0, 0, 1]
    );
    let bins = mass_reference([1., 2., 3., 4.]).unwrap();
    let mut begin = 0;
    for (i, count) in bins.into_iter().enumerate() {
        assert_eq!(select_reference(bins, begin), i as u32);
        assert_eq!(select_reference(bins, begin + count - 1), i as u32);
        begin += count;
    }
    assert_eq!(select_reference(bins, BINS), NONE);
    assert!(mass_reference([f32::from_bits(1); 4]).is_none());
}

#[test]
fn production_integrator_includes_helpers_once_and_keeps_material30() {
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        let source = render::pathtrace::shader_sources_for_abi(abi)[0].1;
        assert_eq!(source.matches("fn thin_scalar_fresnel").count(), 1);
        assert_eq!(source.matches("fn thin_four_pmf").count(), 1);
    }
    assert_eq!(render::pathtrace::prepare::MATERIAL_RECORDS, 32);
    assert_eq!(render::pathtrace::prepare::MATERIAL_BYTES, 512);
    assert!(!render::pathtrace::prepare::PREPARED_INPUT_PROFILE.contains("thin"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "standalone real GPU coefficients only; serialize device work with Root"]
fn standalone_thin_coefficients_and_selector_actual_gpu() {
    use wgpu::util::DeviceExt;
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!(
            "thin helper only adapter={:?}, activeStorageBuffers=2, no material ABI/Job",
            adapter.get_info()
        );
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("standalone thin diagnostic"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("thin diagnostic"),
            layout: None,
            module: &shader,
            entry_point: Some("thin_diagnostic"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cases = cases();
        let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("thin test inputs"),
            contents: bytemuck::cast_slice(&cases),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let bytes = (cases.len() * std::mem::size_of::<Output>()) as u64;
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thin test outputs"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thin test readback"),
            size: bytes,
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
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
        let submission = queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap();
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap()
            .unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let actual: &[Output] = bytemuck::cast_slice(&mapped);
        let validation = scope.pop().await;
        let capture = capture_raw(
            &cases,
            actual,
            &adapter.get_info(),
            &format!("{validation:?}"),
        );
        assert_eq!(actual.len(), cases.len());
        let checked = std::panic::catch_unwind(|| {
            for (index, (case, actual)) in cases.iter().zip(actual).enumerate() {
                if let Some((single, sheet)) = golden(case.optics[0], case.optics[1]) {
                    assert_eq!(actual.fresnel[2], 1., "case {index}: {case:?}");
                    assert_eq!(actual.sheet[2], 1., "case {index}: {case:?}");
                    for (got, expected) in [
                        (actual.fresnel[0], single[0]),
                        (actual.fresnel[1], single[1]),
                        (actual.sheet[0], sheet[0]),
                        (actual.sheet[1], sheet[1]),
                    ] {
                        if expected > 0. {
                            assert!(got > 0., "case {index}: positive coefficient lost support");
                        }
                        assert!(
                            got.is_finite()
                                && (f64::from(got) - expected).abs()
                                    <= 3e-6 + 3e-5 * expected.abs(),
                            "case {index}: {case:?}: {got} vs {expected}"
                        );
                        if expected > 0. && expected < 1e-4 {
                            assert!(
                                (f64::from(got) - expected).abs() <= 5e-5 * expected,
                                "case {index}: small coefficient relative error {got} vs {expected}"
                            );
                        }
                    }
                } else {
                    assert_eq!(
                        actual.fresnel[2], 0.,
                        "case {index}: invalid optics accepted"
                    );
                    assert_eq!(actual.sheet[2], 0.);
                }
                if let Some(expected) = mass_reference(case.weights) {
                    assert_eq!(actual.fresnel[3], 1., "case {index}: {case:?}");
                    for (got, expected) in actual.bins.into_iter().zip(expected) {
                        let exact_fixture = case.weights != [1., 2., 3., 4.];
                        assert!(
                            got.abs_diff(expected) <= if exact_fixture { 0 } else { 2 },
                            "case {index}: mass {got} vs {expected}"
                        );
                    }
                    let sum = actual.bins.iter().sum::<u32>();
                    assert!(sum == 0 || sum == BINS);
                    for (weight, count) in case.weights.into_iter().zip(actual.bins) {
                        assert_eq!(weight > 0., count > 0);
                    }
                    for (selector, selected) in case.selectors.into_iter().zip(actual.selected) {
                        assert_eq!(
                            selected,
                            select_reference(actual.bins, selector),
                            "case {index}: selector {selector}"
                        );
                    }
                } else {
                    assert_eq!(actual.fresnel[3], 0., "case {index}: invalid mass accepted");
                    assert_eq!(actual.bins, [0; 4]);
                    assert_eq!(actual.selected, [NONE; 4]);
                }
            }
        });
        let passed = checked.is_ok() && validation.is_none();
        std::fs::write(
            capture.join("verdict.json"),
            format!(
                "{{\"numeric_checks_passed\":{},\"validation_clean\":{},\"accepted\":{}}}\n",
                checked.is_ok(),
                validation.is_none(),
                passed
            ),
        )
        .unwrap();
        drop(mapped);
        readback.unmap();
        if let Err(error) = checked {
            std::panic::resume_unwind(error);
        }
        assert!(validation.is_none(), "{validation:?}");
        eprintln!(
            "thin standalone rows={} only: no ABI load, MIS, visibility, thin rendering or GPU FTZ-wide qualification",
            cases.len()
        );
    });
}
