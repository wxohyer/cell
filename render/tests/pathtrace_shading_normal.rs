//! Fixed shading-normal BSDF contract on the actual production WGSL and LUT.
//! This excludes surface()'s view-dependent normal fallback. Symmetry here is
//! plain f for one fixed Surface and solid-angle PDFs, not a claim of reciprocal
//! transport under geometric-area measure or general energy conservation.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use sha2::{Digest, Sha256};
use wgpu::util::DeviceExt;

mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}

#[path = "support/ior_specular_numerics.rs"]
mod independent;
const RESULT_ROWS: usize = 9;

const HARNESS: &str = r#"
struct NormalCase { ns_rough:vec4<f32>, wo_metal:vec4<f32>, wi:vec4<f32>, d0_f90:vec4<f32> }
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
fn contract_ms_density(rough:f32,mu:f32)->f32 {
 let a=max(rough*rough,0.001);let l=log(1.0+1.0/(a*a));let eta=15938355.0/16777216.0;
 return eta*mu/(PI*(a*a+mu*mu)*l)+(1.0-eta)*mu/PI;
}
fn contract_mixture_pdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>)->f32 {
    let nov=dot(s.normal,wo);let nol=dot(s.normal,wi);
    if nov<=0.0 || nol<=0.0 || dot(s.geometric,wi)<=0.0 {return 0.0;}
    var single=0.0;
    if !state.is_delta {
        let h=safe_normalize(wo+wi);
        let alpha=max(s.roughness*s.roughness,0.001);
        single=ggx_d(max(dot(s.normal,h),0.0),alpha)*smith_g1(nov,alpha)/(4.0*nov);
    }
    return state.probability.x*single+state.probability.y*contract_ms_density(s.roughness,nol)+state.probability.z*nol/PI;
}
@compute @workgroup_size(64) fn fixed_shading_normal_contract(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&normal_cases) {return;}
    let c=normal_cases[id.x];
    let ng=vec3<f32>(0.0,0.0,1.0);let ns=safe_normalize(c.ns_rough.xyz);
    let wo=safe_normalize(c.wo_metal.xyz);let wi=safe_normalize(c.wi.xyz);
    let s=Surface(vec3<f32>(0.0),ng,ns,vec3<f32>(0.8,0.3,0.05),vec3<f32>(0.0),c.wo_metal.w,c.ns_rough.w,c.d0_f90.xyz,c.d0_f90.w,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.0));
    let state=prepare_bsdf(s,wo,true,true);
    var invalid=vec4<f32>(0.0);var errors=vec4<f32>(0.0);
    var delta_errors=vec4<f32>(0.0);var counts=vec4<f32>(0.0);
    var cosine=vec4<f32>(0.0);var ms_counts=vec4<f32>(0.0);
    if state.is_delta {
        let bins=state.probability.x*16777216.0;
        if bins!=round(bins) || state.probability.z!=1.0-state.probability.x {invalid.w+=1.0;}
        // Every mathematically positive smooth diffuse lobe must own an actual
        // interval of the u24 selector, even when grazing residuals are tiny.
        if any(s.base*(1.0-s.metallic)*(vec3<f32>(1.0)-s.dielectric_f0)>vec3<f32>(0.0))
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
        if i%4u==1u && state.probability.x<1.0 {lobe=min(state.probability.x,0.99999994);}
        if i%4u==2u && state.probability.z>0.0 {lobe=min(state.probability.x+state.probability.y,0.99999994);}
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
                delta_errors.y=max(delta_errors.y,contract_error(sampled.weight,fresnel(state.f0,vec3<f32>(state.f90),dot(ns,wo))/state.probability.x));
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
        if i>2u && lobe>=state.probability.x && lobe<state.probability.x+state.probability.y {ms_counts.x+=1.0;if dot(ng,sampled.direction)<=0.0 {ms_counts.y+=1.0;}}
        if lobe>=state.probability.x+state.probability.y {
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
    normal_results[id.x*9u]=invalid;
    normal_results[id.x*9u+1u]=errors;
    normal_results[id.x*9u+2u]=delta_errors;
    normal_results[id.x*9u+3u]=counts;
    normal_results[id.x*9u+4u]=cosine;
    // Preserve raw quantities for diagnosing near-zero relative errors. The two
    // PDFs may legitimately differ: the proposal PMF depends on outgoing view.
    normal_results[id.x*9u+5u]=vec4<f32>(forward.value,forward.pdf);
    normal_results[id.x*9u+6u]=vec4<f32>(reverse.value,reverse.pdf);
    normal_results[id.x*9u+7u]=vec4<f32>(state.probability,select(0.0,1.0,state.is_delta));
    normal_results[id.x*9u+8u]=ms_counts;
}
"#;

#[test]
fn cpu_fixed_shading_normal_contract_validates_both_abis() {
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        let production = render::pathtrace::shader_sources_for_abi(abi)[0].1;
        let uniform = "@group(0) @binding(0) var<uniform> p:Parameters;";
        assert_eq!(production.matches(uniform).count(), 1);
        let source = format!(
            "{}\n{HARNESS}",
            production.replace(uniform, "var<private> p:Parameters;")
        );
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{abi:?}: {}", error.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("normal probe {abi:?}: {error:?}"));
    }
}

fn direction(angle: f64) -> [f32; 3] {
    [angle.sin() as f32, 0., angle.cos() as f32]
}

/// Independent smooth-limit reference. For roughness zero, the continuous
/// component is diffuse only: tau(mu)=(1-f0)*(1-(1-mu)^5), with average
/// tau=(1-f0)*20/21. Evaluate the Schlick complement as a polynomial in f64
/// to avoid subtracting two nearly equal reflectances. This diagnostic uses
/// normalized f64 input directions, not a claim about exact GPU dot rounding.
fn smooth_f64_reference(case: &[[f32; 4]; 4]) -> Option<[f64; 3]> {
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
    let f0 = case[3][..3]
        .iter()
        .map(|x| f64::from(*x))
        .fold(0., f64::max);
    let f90 = f64::from(case[3][3]);
    let tau = |mu: f64| (1. - f90) + (f90 - f0) * complement(mu);
    let ta = (1. - f90) + (f90 - f0) * (20. / 21.);
    if ta == 0. {
        return Some([0.; 3]);
    }
    let angular = tau(cosine(&case[0], &case[1])) * tau(cosine(&case[0], &case[2])) / ta;
    let metallic = f64::from(case[1][3]);
    Some([0.8f32, 0.3, 0.05].map(|base| {
        let base = f64::from(base);
        // The smooth continuous component uses the dominant dielectric
        // transmittance budget, before metallic mixing. Colored semimetals no
        // longer use their mixed specular endpoint as a diffuse budget.
        base * (1. - metallic) * angular / std::f64::consts::PI
    }))
}

#[test]
fn production_fixed_shading_normal_bsdf_preserves_pdf_weight_and_null_event_contracts() {
    let mut cases: Vec<[[f32; 4]; 4]> = vec![];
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
                        [0.04, 0.04, 0.04, 1.],
                    ]);
                    tilts.push(degrees);
                }
            }
        }
    }
    for degrees in [0f64, 15., 45., 75.] {
        let angle = degrees.to_radians();
        let ns = direction(angle);
        let wo = direction(angle * 0.5);
        let wi = direction(angle);
        for d0_f90 in [
            [0., 0., 0., 0.],
            [0.002, 0.02, 0.07, 0.25],
            [1., 1., 1., 1.],
        ] {
            for metallic in [0., 0.5, 1.] {
                for roughness in [0., 0.032, 0.6] {
                    cases.push([
                        [ns[0], ns[1], ns[2], roughness],
                        [wo[0], wo[1], wo[2], metallic],
                        [wi[0], wi[1], wi[2], 0.],
                        d0_f90,
                    ]);
                    tilts.push(degrees);
                }
            }
        }
    }
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        let (device, queue) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("fixed shading-normal regression requires a real GPU");
            eprintln!("fixed shading-normal adapter: {:?}", adapter.get_info());
            let slots = match abi {
                render::pathtrace::TraceAbi::Compact4 => 4,
                render::pathtrace::TraceAbi::Extended8 => 8,
            };
            assert!(adapter.limits().max_storage_buffers_per_shader_stage >= slots);
            adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits {
                        max_storage_buffers_per_shader_stage: slots,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .await
                .unwrap()
        });
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let production = render::pathtrace::shader_sources_for_abi(abi)[0].1;
        let uniform = "@group(0) @binding(0) var<uniform> p:Parameters;";
        assert_eq!(production.matches(uniform).count(), 1);
        let source = format!(
            "{}\n{HARNESS}",
            production.replace(uniform, "var<private> p:Parameters;")
        );
        eprintln!(
            "COMPILED_NORMAL_SHADER ABI={abi:?} sha256={:x} LUTsha256={:x} inputSha256={:x}",
            Sha256::digest(source.as_bytes()),
            Sha256::digest(bytemuck::cast_slice(&coefficients::ENERGY_TABLE)),
            Sha256::digest(bytemuck::cast_slice(&cases))
        );
        independent::artifact(&format!("normal/{abi:?}/shader.wgsl"), source.as_bytes());
        independent::artifact(
            &format!("normal/{abi:?}/inputs.f32le"),
            bytemuck::cast_slice(&cases),
        );
        // Private p starts at zero, placing the actual production albedo LUT at
        // texel offset zero. Unused production bindings are not in this entry point.
        let setup_errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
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
        // Extended8 base dispatch reaches anisotropic energy through texels (6)
        // as well as isotropic coefficients (7), even for a neutral Surface.
        let mut probe_bindings = vec![wgpu::BindGroupEntry {
            binding: match abi {
                render::pathtrace::TraceAbi::Compact4 => 3,
                render::pathtrace::TraceAbi::Extended8 => 7,
            },
            resource: lut.as_entire_binding(),
        }];
        if abi == render::pathtrace::TraceAbi::Extended8 {
            probe_bindings.push(wgpu::BindGroupEntry {
                binding: 6,
                resource: lut.as_entire_binding(),
            });
        }
        let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &probe_bindings,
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
        let setup_error = pollster::block_on(setup_errors.pop());
        independent::artifact(
            &format!("normal/{abi:?}/setup-validation.txt"),
            format!("{setup_error:?}").as_bytes(),
        );
        assert!(
            setup_error.is_none(),
            "normal probe {abi:?} pipeline/layout/bindings failed validation: {setup_error:?}"
        );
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
        independent::artifact(
            &format!("normal/{abi:?}/rows9.f32le"),
            bytemuck::cast_slice(values),
        );
        let mut counts = [0f64; 4];
        let mut cosine_counts = [[0f64; 2]; 4];
        let mut ms_null_counts = std::collections::BTreeMap::<(usize, u32), [f64; 2]>::new();
        let mut maxima = [0f32; 4];
        let mut smooth_reference_max_error = 0f64;
        let mut strict_pdf_cases = 0usize;
        let mut precision_unqualified = 0usize;
        let mut max_pdf_interval_width = 0f64;
        for (index, case) in cases.iter().enumerate() {
            let result = &values[index * RESULT_ROWS..(index + 1) * RESULT_ROWS];
            assert!(
                result.iter().flatten().all(|v| v.is_finite()),
                "nonfinite report case {index}: {case:?}"
            );
            assert_eq!(
                result[0], [0.; 4],
                "invalid domain/value/backface/null, case {index}: {case:?}; PMF/delta={:?}; counts={:?}",
                result[7], result[3]
            );
            let ns = independent::unit([case[0][0] as f64, case[0][1] as f64, case[0][2] as f64]);
            let wo = independent::unit([case[1][0] as f64, case[1][1] as f64, case[1][2] as f64]);
            let wi = independent::unit([case[2][0] as f64, case[2][1] as f64, case[2][2] as f64]);
            let nov = independent::dot(ns, wo);
            let nol = independent::dot(ns, wi);
            // Independently test ordinary-angle geometric PDF. The existing
            // extreme tilted-dot cancellation diagnostics remain separate.
            if nov >= 0.01 && nol >= 0.01 && wi[2] > 0. {
                let rough = case[0][3] as f64;
                let delta = independent::delta(rough);
                assert_eq!(result[7][3], if delta { 1. } else { 0. });
                let single = if delta {
                    0.
                } else {
                    let h = independent::unit(std::array::from_fn(|c| wo[c] + wi[c]));
                    let a = (rough * rough).max(0.001);
                    independent::distribution(independent::dot(ns, h), a) * independent::g1(nov, a)
                        / (4. * nov)
                };
                let expected = result[7][0] as f64 * single
                    + result[7][1] as f64 * independent::ms_pdf(rough, nol)
                    + result[7][2] as f64 * nol / independent::PI;
                let epsilon = 6. * f64::from(f32::EPSILON);
                let pmf = [
                    result[7][0] as f64,
                    result[7][1] as f64,
                    result[7][2] as f64,
                ];
                let (mut lo, mut hi) =
                    independent::cosine_ms_pdf_interval(rough, pmf, nol, epsilon);
                if !delta {
                    let h = independent::unit(std::array::from_fn(|c| wo[c] + wi[c]));
                    let noh = independent::dot(ns, h);
                    let a = (rough * rough).max(0.001);
                    let geometric = |noh: f64, mu: f64| {
                        independent::distribution(noh, a) * independent::g1(mu, a) / (4. * mu)
                    };
                    lo += result[7][0] as f64
                        * geometric((noh - epsilon).max(0.), (nov + epsilon).min(1.));
                    hi += result[7][0] as f64
                        * geometric((noh + epsilon).min(1.), (nov - epsilon).max(1e-30));
                }
                let width = (hi - lo) / hi.max(1e-30);
                max_pdf_interval_width = max_pdf_interval_width.max(width);
                if width <= 2e-5 {
                    strict_pdf_cases += 1;
                    assert!(
                        (result[5][3] as f64 - expected).abs() <= 1e-12 + 2e-5 * expected.abs(),
                        "independent tilted ordinary PDF case{index} ABI={abi:?}: {} vs {expected}",
                        result[5][3]
                    );
                } else {
                    precision_unqualified += 1;
                    eprintln!(
                        "NORMAL_PDF_PRECISION_UNQUALIFIED ABI={abi:?} case={index} actual={} independent={expected} interval=[{lo},{hi}] relativeWidth={width}",
                        result[5][3]
                    );
                    assert!(
                        result[5][3] as f64 >= lo * (1. - 2e-5) - 1e-12
                            && result[5][3] as f64 <= hi * (1. + 2e-5) + 1e-12,
                        "near-mirror PDF outside explicit rounding bound case{index} ABI={abi:?}"
                    );
                }
            }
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
            let ms = ms_null_counts
                .entry((tilt_index, case[0][3].to_bits()))
                .or_default();
            ms[0] += f64::from(result[8][0]);
            ms[1] += f64::from(result[8][1]);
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
            eprintln!(
                "fixed ns tilt={degrees}: cosine nulls={nulls}/{attempts}, expected={expected}"
            );
        }
        for ((tilt_index, rough), [attempts, nulls]) in ms_null_counts {
            if attempts == 0. {
                continue;
            }
            let degrees = [0f64, 15., 45., 75.][tilt_index];
            let expected = independent::ms_null_probability(
                f64::from(f32::from_bits(rough)),
                degrees.to_radians(),
            );
            let measured = nulls / attempts;
            let tolerance = 0.01 + 6. * (expected * (1. - expected) / attempts).sqrt();
            assert!(
                (measured - expected).abs() <= tolerance,
                "MS ng-clipped missing mass ABI={abi:?} tilt{degrees} rough{}: {measured} vs {expected}",
                f32::from_bits(rough)
            );
            eprintln!(
                "MS_NG_NULL ABI={abi:?} tilt={degrees} rough={} attempts={attempts} measured={measured} expected={expected}",
                f32::from_bits(rough)
            );
        }
        eprintln!(
            "fixed ns {} cases: max reciprocity/pdf/weight/proposal errors={maxima:?}; delta-valid/delta-null/continuous-valid/continuous-null={counts:?}",
            cases.len()
        );
        eprintln!(
            "NORMAL_INDEPENDENT_PDF ABI={abi:?} strictCases={strict_pdf_cases} precisionUnqualified={precision_unqualified} maxIntervalRelativeWidth={max_pdf_interval_width}; wide intervals do not establish strict PDF equality"
        );
        drop(mapped);
        readback.unmap();
        let validation_error = pollster::block_on(errors.pop());
        independent::artifact(
            &format!("normal/{abi:?}/validation.txt"),
            format!("{validation_error:?}").as_bytes(),
        );
        assert!(
            validation_error.is_none(),
            "normal validation scope {abi:?}: {validation_error:?}"
        );
    }
}
