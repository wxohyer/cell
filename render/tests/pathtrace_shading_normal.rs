//! Fixed shading-normal BSDF contract on the actual production WGSL and LUT.
//! This excludes surface()'s view-dependent normal fallback. Symmetry here is
//! plain f for one fixed Surface and solid-angle PDFs, not a claim of reciprocal
//! transport under geometric-area measure or general energy conservation.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use wgpu::util::DeviceExt;

mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}

const RESULT_ROWS: usize = 7;

const HARNESS: &str = r#"
struct NormalCase { ns_rough:vec4<f32>, wo_metal:vec4<f32>, wi:vec4<f32> }
@group(1) @binding(0) var<storage,read> normal_cases:array<NormalCase>;
@group(1) @binding(1) var<storage,read_write> normal_results:array<vec4<f32>>;
fn contract_finite(v:vec3<f32>)->bool {return all(v>=vec3<f32>(0.0)) && all(v<vec3<f32>(1e30));}
fn contract_error(a:vec3<f32>,b:vec3<f32>)->f32 {
    let e=abs(a-b)/max(vec3<f32>(1e-8),max(abs(a),abs(b)));
    return max(e.x,max(e.y,e.z));
}
fn contract_scalar_error(a:f32,b:f32)->f32 {return abs(a-b)/max(1e-8,max(abs(a),abs(b)));}
// Unconditioned solid-angle proposal density. No division by the probability
// of surviving either hemisphere clip belongs in this mixture.
fn contract_mixture_pdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>)->f32 {
    let nov=dot(s.normal,wo);let nol=dot(s.normal,wi);
    if nov<=0.0 || nol<=0.0 || dot(s.geometric,wi)<=0.0 {return 0.0;}
    var single=0.0;
    if !state.is_delta {
        let h=safe_normalize(wo+wi);
        let alpha=max(s.roughness*s.roughness,0.001);
        single=ggx_d(max(dot(s.normal,h),0.0),alpha)*smith_g1(nov,alpha)/(4.0*nov);
    }
    return state.probability.x*single+(state.probability.y+state.probability.z)*nol/PI;
}
@compute @workgroup_size(64) fn fixed_shading_normal_contract(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&normal_cases) {return;}
    let c=normal_cases[id.x];
    let ng=vec3<f32>(0.0,0.0,1.0);let ns=safe_normalize(c.ns_rough.xyz);
    let wo=safe_normalize(c.wo_metal.xyz);let wi=safe_normalize(c.wi.xyz);
    let s=Surface(vec3<f32>(0.0),ng,ns,vec3<f32>(0.8,0.3,0.05),vec3<f32>(0.0),c.wo_metal.w,c.ns_rough.w);
    let state=prepare_bsdf(s,wo,true,true);
    var invalid=vec4<f32>(0.0);var errors=vec4<f32>(0.0);
    var delta_errors=vec4<f32>(0.0);var counts=vec4<f32>(0.0);
    var cosine=vec4<f32>(0.0);
    if state.is_delta {
        let bins=state.probability.x*16777216.0;
        if bins!=round(bins) || state.probability.z!=1.0-state.probability.x {invalid.w+=1.0;}
        // Every mathematically positive smooth diffuse lobe must own an actual
        // interval of the u24 selector, even when grazing residuals are tiny.
        if any(s.base*(1.0-s.metallic)*(vec3<f32>(1.0)-state.f0)>vec3<f32>(0.0))
            && dot(ns,wo)>0.0 && !(state.probability.x<1.0 && state.probability.z>0.0) {invalid.w+=1.0;}
    }
    if !(dot(ns,wo)>0.0 && dot(ng,wo)>0.0 && dot(ns,wi)>0.0 && dot(ng,wi)>0.0) {invalid.x+=1.0;}
    let forward=evaluate_prepared_bsdf(s,state,wo,wi,true,true);
    // The reverse PMF changes with direction, but physical f uses the same Surface.
    let reverse=evaluate_bsdf(s,wi,wo,true,true);
    if !contract_finite(forward.value) || !contract_finite(reverse.value)
        || !(forward.pdf>=0.0 && forward.pdf<1e30 && reverse.pdf>=0.0 && reverse.pdf<1e30) {invalid.y+=1.0;}
    errors.x=contract_error(forward.value,reverse.value);
    errors.w=contract_scalar_error(forward.pdf,contract_mixture_pdf(s,state,wo,wi));
    // For every tilted ns this direction is in the shading front hemisphere
    // but below the geometric surface. At zero tilt both normals reject it.
    let back=safe_normalize(vec3<f32>(1.0,0.0,-0.01));
    let rejected=evaluate_bsdf(s,wo,back,true,true);
    if any(rejected.value!=vec3<f32>(0.0)) || rejected.pdf!=0.0 {invalid.z+=1.0;}
    let frame=basis(ns);var rng=hash(id.x^0x81cf21abu);
    for(var i=0u;i<512u;i++) {
        var lobe=random(&rng);var u=vec2<f32>(random(&rng),random(&rng));
        // Guarantee both available proposal families are exercised, including
        // near-boundary u values; never modify or renormalize their actual PMF.
        if i%4u==0u {lobe=0.0;}
        if i%4u==1u && state.probability.x<1.0 {lobe=state.probability.x;}
        if i==0u {u=vec2<f32>(0.0);}
        if i==1u {u=vec2<f32>(0.99999994,0.99999994);}
        let sampled=sample_prepared_bsdf(s,state,wo,true,true,lobe,u);
        if !contract_finite(sampled.weight) || !(sampled.pdf>=0.0 && sampled.pdf<1e30)
            || !all(abs(sampled.direction)<vec3<f32>(1.001)) {invalid.y+=1.0;}
        let expected_delta=state.is_delta && lobe<state.probability.x;
        if sampled.delta!=expected_delta {delta_errors.w+=1.0;}
        if dot(ng,sampled.direction)<=0.0 {
            if any(sampled.weight!=vec3<f32>(0.0)) || sampled.pdf!=0.0 {invalid.z+=1.0;}
        }
        if sampled.delta {
            let mirror=reflect(-wo,ns);
            delta_errors.z=max(delta_errors.z,length(sampled.direction-mirror));
            if dot(ng,mirror)<=0.0 {
                counts.y+=1.0;
                if sampled.pdf!=0.0 || any(sampled.weight!=vec3<f32>(0.0)) {invalid.w+=1.0;}
            } else {
                counts.x+=1.0;
                delta_errors.x=max(delta_errors.x,contract_scalar_error(sampled.pdf,state.probability.x));
                delta_errors.y=max(delta_errors.y,contract_error(sampled.weight,fresnel(state.f0,dot(ns,wo))/state.probability.x));
            }
        } else {
            let evaluated=evaluate_prepared_bsdf(s,state,wo,sampled.direction,true,true);
            if !contract_finite(evaluated.value) || !(evaluated.pdf>=0.0 && evaluated.pdf<1e30) {invalid.y+=1.0;}
            errors.y=max(errors.y,contract_scalar_error(sampled.pdf,evaluated.pdf));
            errors.w=max(errors.w,contract_scalar_error(sampled.pdf,contract_mixture_pdf(s,state,wo,sampled.direction)));
            if evaluated.pdf>0.0 {
                counts.z+=1.0;
                let expected=evaluated.value*(max(dot(ns,sampled.direction),0.0)/evaluated.pdf);
                errors.z=max(errors.z,contract_error(sampled.weight,expected));
            } else {
                counts.w+=1.0;
                if sampled.pdf!=0.0 || any(sampled.weight!=vec3<f32>(0.0)) {invalid.w+=1.0;}
            }
        }
        if lobe>=state.probability.x {
            let r=sqrt(u.x);let phi=2.0*PI*u.y;
            let raw_direction=frame*vec3<f32>(r*cos(phi),r*sin(phi),sqrt(max(0.0,1.0-u.x)));
            cosine.z=max(cosine.z,length(sampled.direction-raw_direction));
            // Exclude deliberately forced boundary variates from the independent
            // cosine-hemisphere null-rate estimate; they still check the contract.
            if i>1u {
                cosine.x+=1.0;
                if dot(ng,raw_direction)<=0.0 {cosine.y+=1.0;}
            }
        }
    }
    cosine.w=abs(state.probability.x+state.probability.y+state.probability.z-1.0);
    normal_results[id.x*7u]=invalid;
    normal_results[id.x*7u+1u]=errors;
    normal_results[id.x*7u+2u]=delta_errors;
    normal_results[id.x*7u+3u]=counts;
    normal_results[id.x*7u+4u]=cosine;
    // Preserve raw quantities for diagnosing near-zero relative errors. The two
    // PDFs may legitimately differ: the proposal PMF depends on outgoing view.
    normal_results[id.x*7u+5u]=vec4<f32>(forward.value,forward.pdf);
    normal_results[id.x*7u+6u]=vec4<f32>(reverse.value,reverse.pdf);
}
"#;

fn direction(angle: f64) -> [f32; 3] {
    [angle.sin() as f32, 0., angle.cos() as f32]
}

/// Independent smooth-limit reference. For roughness zero, the continuous
/// component is diffuse only: tau(mu)=(1-f0)*(1-(1-mu)^5), with average
/// tau=(1-f0)*20/21. Evaluate the Schlick complement as a polynomial in f64
/// to avoid subtracting two nearly equal reflectances. This diagnostic uses
/// normalized f64 input directions, not a claim about exact GPU dot rounding.
fn smooth_f64_reference(case: &[[f32; 4]; 3]) -> Option<[f64; 3]> {
    if case[0][3] != 0. {
        return None;
    }
    let cosine = |a: &[f32; 4], b: &[f32; 4]| {
        let dot = (0..3)
            .map(|k| f64::from(a[k]) * f64::from(b[k]))
            .sum::<f64>();
        let la = (0..3).map(|k| f64::from(a[k]).powi(2)).sum::<f64>();
        let lb = (0..3).map(|k| f64::from(b[k]).powi(2)).sum::<f64>();
        (dot / (la * lb).sqrt()).clamp(0., 1.)
    };
    let complement = |mu: f64| mu * (5. + mu * (-10. + mu * (10. + mu * (-5. + mu))));
    let angular = complement(cosine(&case[0], &case[1])) * complement(cosine(&case[0], &case[2]));
    let metallic = f64::from(case[1][3]);
    Some([0.8f32, 0.3, 0.05].map(|base| {
        let base = f64::from(base);
        let f0 = f64::from(0.04f32) * (1. - metallic) + base * metallic;
        base * (1. - metallic) * (1. - f0) * (21. / 20.) * angular / std::f64::consts::PI
    }))
}

#[test]
fn production_fixed_shading_normal_bsdf_preserves_pdf_weight_and_null_event_contracts() {
    let mut cases: Vec<[[f32; 4]; 3]> = vec![];
    let mut tilts = vec![];
    for degrees in [0f64, 15., 45., 75.] {
        let angle = degrees.to_radians();
        let ns = direction(angle);
        let mut views = vec![
            direction(0.),
            direction(angle * 0.5),
            direction(angle),
            direction(angle - std::f64::consts::FRAC_PI_2 + 1e-6),
            direction(angle - std::f64::consts::FRAC_PI_2 + 1e-7),
            direction(std::f64::consts::FRAC_PI_2 - 1e-7),
        ];
        if degrees == 0. {
            views.push(direction(std::f64::consts::FRAC_PI_2 - 1e-8));
            views.push(direction(std::f64::consts::FRAC_PI_2 - 1e-12));
        }
        for metallic in [0., 1., 0.5] {
            for roughness in [0., 0.032, 0.3, 1.] {
                for (index, wo) in views.iter().enumerate() {
                    // Keep the original grazing-to-normal pair; additional
                    // extreme views also pair with the normal-incidence direction.
                    let wi = views[if index >= 5 { 0 } else { index + 1 }];
                    cases.push([
                        [ns[0], ns[1], ns[2], roughness],
                        [wo[0], wo[1], wo[2], metallic],
                        [wi[0], wi[1], wi[2], 0.],
                    ]);
                    tilts.push(degrees);
                }
            }
        }
    }
    let (device, queue) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("fixed shading-normal regression requires a real GPU");
        eprintln!("fixed shading-normal adapter: {:?}", adapter.get_info());
        adapter.request_device(&Default::default()).await.unwrap()
    });
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let production = render::pathtrace::shader_sources()[0].1;
    let uniform = "@group(0) @binding(0) var<uniform> p:Parameters;";
    assert_eq!(production.matches(uniform).count(), 1);
    let source = format!(
        "{}\n{HARNESS}",
        production.replace(uniform, "var<private> p:Parameters;")
    );
    // Private p starts at zero, placing the actual production albedo LUT at
    // texel offset zero. Unused production bindings are not in this entry point.
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("fixed shading-normal production BSDF"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("fixed shading-normal production BSDF"),
        layout: None,
        module: &shader,
        entry_point: Some("fixed_shading_normal_contract"),
        compilation_options: Default::default(),
        cache: None,
    });
    let lut = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("production BSDF energy LUT"),
        contents: bytemuck::cast_slice(&coefficients::ENERGY_TABLE),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fixed shading-normal cases"),
        contents: bytemuck::cast_slice(&cases),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = cases.len() as u64 * RESULT_ROWS as u64 * 16;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fixed shading-normal results"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fixed shading-normal readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 3,
            resource: lut.as_entire_binding(),
        }],
    });
    let group1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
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
        pass.set_bind_group(0, &group0, &[]);
        pass.set_bind_group(1, &group1, &[]);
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
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    assert_eq!(values.len(), cases.len() * RESULT_ROWS);
    let mut counts = [0f64; 4];
    let mut cosine_counts = [[0f64; 2]; 4];
    let mut maxima = [0f32; 4];
    let mut smooth_reference_max_error = 0f64;
    for (index, case) in cases.iter().enumerate() {
        let result = &values[index * RESULT_ROWS..(index + 1) * RESULT_ROWS];
        assert!(
            result.iter().flatten().all(|v| v.is_finite()),
            "nonfinite report case {index}: {case:?}"
        );
        assert_eq!(
            result[0], [0.; 4],
            "invalid domain/value/backface/null, case {index}: {case:?}"
        );
        // At ns==ng==z the grazing cosine itself has no tilted-dot cancellation.
        // Check both physical f values against an independent smooth-limit
        // formula, including values around 1e-9; symmetry alone is insufficient.
        if case[0][..3] == [0., 0., 1.] {
            if let Some(reference) = smooth_f64_reference(case) {
                for channel in 0..3 {
                    for row in [5, 6] {
                        let actual = f64::from(result[row][channel]);
                        let error = (actual - reference[channel]).abs();
                        smooth_reference_max_error = smooth_reference_max_error.max(error);
                        assert!(
                            error <= 1e-12 + 2e-5 * reference[channel].abs(),
                            "independent smooth f64, case {index}, row {row}, channel {channel}: {actual} vs {}",
                            reference[channel]
                        );
                    }
                }
            }
        }
        if result[1][0] > 1e-3 {
            let absolute: [f64; 3] = std::array::from_fn(|channel| {
                (f64::from(result[5][channel]) - f64::from(result[6][channel])).abs()
            });
            eprintln!(
                "reciprocity diagnostic case {index}: forward f/pdf={:?}, reverse f/pdf={:?}, absolute RGB difference={absolute:?}, independent smooth f64={:?}",
                result[5],
                result[6],
                smooth_f64_reference(case)
            );
        }
        for (channel, tolerance) in [1e-3, 2e-5, 2e-5, 2e-5].into_iter().enumerate() {
            maxima[channel] = maxima[channel].max(result[1][channel]);
            assert!(
                result[1][channel] <= tolerance,
                "case {index} {case:?}: reciprocity/pdf/weight/unconditioned-pdf channel {channel} = {}; forward f/pdf={:?}, reverse f/pdf={:?}",
                result[1][channel],
                result[5],
                result[6]
            );
        }
        assert!(
            result[2][0] <= 2e-5
                && result[2][1] <= 2e-5
                && result[2][2] <= 2e-5
                && result[2][3] == 0.,
            "delta probability/weight/direction/classification, case {index}: {:?}",
            result[2]
        );
        assert!(
            result[4][2] <= 2e-5,
            "cosine null event was resampled, case {index}"
        );
        assert!(result[4][3] <= 2e-6, "unconditioned PMF sum, case {index}");
        assert_eq!(
            result[3].iter().sum::<f32>(),
            512.,
            "every attempt, including null, remains counted"
        );
        for channel in 0..4 {
            counts[channel] += f64::from(result[3][channel]);
        }
        let tilt_index = [0., 15., 45., 75.]
            .iter()
            .position(|angle| *angle == tilts[index])
            .unwrap();
        cosine_counts[tilt_index][0] += f64::from(result[4][0]);
        cosine_counts[tilt_index][1] += f64::from(result[4][1]);
    }
    assert!(
        counts.iter().all(|count| *count > 0.),
        "must exercise accepted/rejected delta and continuous events: {counts:?}"
    );
    eprintln!(
        "smooth-limit independent f64 maximum absolute error: {smooth_reference_max_error:.9e}"
    );
    for (index, degrees) in [0f64, 15., 45., 75.].into_iter().enumerate() {
        let [attempts, nulls] = cosine_counts[index];
        assert!(attempts > 1000.);
        // For cosine sampling around ns, geometric-backside probability is
        // (1-cos(theta))/2. Missing mass is null, never a conditioned proposal.
        let expected = (1. - degrees.to_radians().cos()) * 0.5;
        let measured = nulls / attempts;
        let tolerance = 0.01 + 6. * (expected * (1. - expected) / attempts).sqrt();
        assert!(
            (measured - expected).abs() <= tolerance,
            "tilt={degrees}: null fraction {measured}, expected={expected}, attempts={attempts}"
        );
        eprintln!("fixed ns tilt={degrees}: cosine nulls={nulls}/{attempts}, expected={expected}");
    }
    eprintln!(
        "fixed ns {} cases: max reciprocity/pdf/weight/proposal errors={maxima:?}; delta-valid/delta-null/continuous-valid/continuous-null={counts:?}",
        cases.len()
    );
    drop(mapped);
    readback.unmap();
    assert!(pollster::block_on(errors.pop()).is_none());
}
