#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Independent integer-free f64 physics + actual production BSDF diagnostics.
//! Hand-constructed Surface tests do not validate material texture addressing,
//! visibility, NEE/MIS, a Job, presentation, or GPU performance.
#[path = "support/ior_specular_numerics.rs"]
mod reference;
mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}
use reference::*;
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
use sha2::{Digest, Sha256};
use wgpu::util::DeviceExt;

#[test]
fn independent_schlick_endpoints_scalar_budget_and_metal_invariance() {
    assert_eq!((ior_f0(1.5) as f32).to_bits(), 0.04f32.to_bits());
    for ior in [0., 1., 1.5, 2.5, f64::MAX] {
        for w in [0., 0.25, 1.] {
            let (d0, d90) = endpoints(ior, w, [0.2, 1., 100.]);
            assert!(d0.into_iter().all(|a| a >= 0. && a <= d90));
            for mu in [1e-12, 1e-6, 0.01, 0.3, 1.] {
                let complement_value = complement(mu);
                assert!(complement_value > 0. && complement_value <= 1.);
                for c in 0..3 {
                    assert!(
                        (schlick(d0[c], d90, mu) + smooth_t(d0[c], d90, mu) - 1.).abs() < 2e-15
                    );
                }
                for metal in [0., 0.25, 0.5, 1.] {
                    let m = Material {
                        base: [0.8, 0.3, 0.05],
                        metal,
                        rough: 0.3,
                        d0,
                        d90,
                    };
                    let s = prepare(m, mu, &coefficients::ENERGY_TABLE, true, true);
                    for c in 0..3 {
                        let r = reflectance(
                            d0[c],
                            d90,
                            multiple(d0[c], d90, s.energy[2]),
                            s.energy[0],
                            s.energy[1],
                        );
                        let rm = reflectance(
                            m.base[c],
                            1.,
                            multiple(m.base[c], 1., s.energy[2]),
                            s.energy[0],
                            s.energy[1],
                        );
                        let budget =
                            (1. - metal) * r + metal * rm + m.base[c] * (1. - metal) * s.to;
                        assert!(
                            (-2e-14..=1. + 2e-14).contains(&budget),
                            "{m:?} {mu}: {budget}"
                        );
                    }
                    if metal == 1. {
                        let default = prepare(
                            Material {
                                d0: [0.04; 3],
                                d90: 1.,
                                ..m
                            },
                            mu,
                            &coefficients::ENERGY_TABLE,
                            true,
                            true,
                        );
                        assert_eq!(s.f0, default.f0);
                        assert_eq!(s.f90, default.f90);
                        assert_eq!(s.ms, default.ms);
                        assert_eq!(s.weights, default.weights);
                    }
                }
            }
        }
    }
}

#[test]
fn independent_projected_ndf_cdf_integral_converges_without_vndf_sampling() {
    // Frozen representative non-delta/grazing points. Increasing resolution
    // estimates numerical convergence; it is not a proven quadrature bound.
    for (rough, mu) in [(0.032, 0.01), (0.3, 0.3), (1., 0.01), (1., 1.)] {
        let a = geometry(rough, mu, 256, 1024);
        let b = geometry(rough, mu, 512, 2048);
        let c = geometry(rough, mu, 1024, 4096);
        let error = (b.e - c.e).abs().max((b.b - c.b).abs());
        assert!(
            error < 0.0001,
            "quadrature unresolved {rough}/{mu}: {a:?} {b:?} {c:?}"
        );
        assert!(c.e >= 0. && c.e <= 1.0001 && c.b >= 0. && c.b <= c.e);
        assert!(c.accepted >= c.e && c.accepted <= 1.0001);
        let lut = lookup(&coefficients::ENERGY_TABLE, rough, mu);
        eprintln!(
            "independent NDF {rough}/{mu}: coarse={a:?} medium={b:?} fine={c:?}; convergence={error}; LUT residual E/B={:?}",
            [c.e - lut[0], c.b - lut[1]]
        );
    }
}
#[test]
fn extremely_grazing_legacy_geometry_diagnostic_preserves_original_failure() {
    for mu in [1e-7, 1e-6] {
        let m = Material {
            base: [1.; 3],
            metal: 1.,
            rough: f64::from(0.032f32),
            d0: [f64::from(0.04f32); 3],
            d90: 1.,
        };
        let state = prepare(m, mu, &coefficients::ENERGY_TABLE, true, true);
        for (polar, azimuth) in [(256, 1024), (512, 2048), (1024, 4096), (2048, 8192)] {
            let g = geometry(m.rough, mu, polar, azimuth);
            let expected = table_furnace(m, state, g, &coefficients::ENERGY_TABLE, true, true);
            eprintln!(
                "LEGACY_GRAZING_GEOMETRY mu={mu} polar={polar} azimuth={azimuth} g={g:?} stored={:?} expected={expected:?} total={:?}",
                state.energy,
                expected.total()
            );
            assert!(g.e.is_finite() && g.b.is_finite() && g.accepted.is_finite());
        }
    }
}

#[test]
fn directional_lut_cosine_mean_is_integrated_independently_from_stored_averages() {
    // Integrate the declared XY interpolant by a second midpoint method. The
    // stored averages ZW are inputs to the model, not the expected XY integral.
    for rough in [0.032, 0.3, 0.6, 1.] {
        let exact = directional_mean(&coefficients::ENERGY_TABLE, rough);
        let mut numerical = [0.; 2];
        let n = 100_000;
        for i in 0..n {
            let mu = (i as f64 + 0.5) / n as f64;
            let e = lookup(&coefficients::ENERGY_TABLE, rough, mu);
            for c in 0..2 {
                numerical[c] += 2. * mu * e[c] / n as f64;
            }
        }
        for c in 0..2 {
            assert!(
                (exact[c] - numerical[c]).abs() < 1e-8,
                "{rough}/{c}: {exact:?} {numerical:?}"
            );
        }
        let stored = lookup(&coefficients::ENERGY_TABLE, rough, 0.3);
        assert_eq!(
            &stored[2..],
            &lookup(&coefficients::ENERGY_TABLE, rough, 0.99)[2..]
        );
        eprintln!(
            "LUT cosine mean rough={rough}: integrated={exact:?}, stored={:?}",
            &stored[2..]
        );
    }
}

#[test]
fn positive_f32_4096_sum_has_independent_ieee_roundoff_budget() {
    let unit_roundoff = f64::from(f32::EPSILON) / 2.;
    let gamma = 4096. * unit_roundoff / (1. - 4096. * unit_roundoff);
    for exact in [0.05f32, 0.3, 0.8, 1.] {
        let mut sum = 0f32;
        for _ in 0..4096 {
            sum += exact;
        }
        let mean = f64::from(sum) / 4096.;
        assert!((mean - f64::from(exact)).abs() <= gamma * f64::from(exact));
        eprintln!(
            "positive IEEE4096 sum channel={exact} mean={mean} absError={} gamma={gamma} bound={}",
            (mean - f64::from(exact)).abs(),
            gamma * f64::from(exact)
        );
    }
}
#[test]
fn independent_ms_proposal_normalization_cdf_and_actual_u24_support() {
    assert_eq!(ms_mix(), f64::from(0.95f32));
    for rough in [0.032, 0.1, 0.3, 0.6, 1.] {
        let total: f64 = gauss(2048)
            .into_iter()
            .map(|(mu, w)| 2. * PI * ms_pdf(rough, mu) * w)
            .sum();
        assert!(
            (total - 1.).abs() < 1e-10,
            "independent normalized MS {rough}: {total}"
        );
        for bin in [
            0,
            1,
            MS_HORIZON_BINS - 1,
            MS_HORIZON_BINS,
            MS_HORIZON_BINS + 1,
            U24_BINS - 2,
            U24_BINS - 1,
        ] {
            let u = f64::from(bin) / f64::from(U24_BINS);
            let mu = ms_inverse(rough, u);
            assert!(mu.is_finite() && (0. ..=1.).contains(&mu));
            if bin > 0 {
                assert!(mu > 0. && ms_pdf(rough, mu) > 0.);
            }
            let recovered = if bin < MS_HORIZON_BINS {
                ms_shape_cdf(rough, mu) * ms_mix()
            } else {
                ms_mix() + (1. - ms_mix()) * (1. - mu * mu)
            };
            assert!(
                (recovered - u).abs() < 3e-15,
                "{rough} bin{bin}: {u}/{mu}/{recovered}"
            );
        }
    }
}

#[test]
fn independent_geometry_averages_qualify_continuous_physical_scalar_budget() {
    for rough in [0.032, 0.3, 1.] {
        let coarse = geometry_mean(rough, 32, 256, 1024);
        let fine = geometry_mean(rough, 64, 512, 2048);
        let error = (fine[0] - coarse[0]).abs().max((fine[1] - coarse[1]).abs());
        assert!(
            error < 0.0001,
            "geometry average convergence unresolved {rough}: {coarse:?} {fine:?}"
        );
        let outgoing = geometry(rough, 0.3, 1024, 4096);
        for (ior, w, color) in [
            (1.5, 1., [1.; 3]),
            (2.5, 0.25, [0.2, 1., 4.]),
            (1., 1., [1.; 3]),
            (0., 1., [1.; 3]),
        ] {
            let (d0, d90) = endpoints(ior, w, color);
            let maximum = max3(d0);
            let kd = multiple(maximum, d90, fine[0]);
            let to = 1. - reflectance(maximum, d90, kd, outgoing.e, outgoing.b);
            for m in [0., 0.25, 0.5, 1.] {
                for base in [[1.; 3], [0.8, 0.3, 0.05]] {
                    for ch in 0..3 {
                        let dielectric = reflectance(
                            d0[ch],
                            d90,
                            multiple(d0[ch], d90, fine[0]),
                            outgoing.e,
                            outgoing.b,
                        );
                        let metal = reflectance(
                            base[ch],
                            1.,
                            multiple(base[ch], 1., fine[0]),
                            outgoing.e,
                            outgoing.b,
                        );
                        let integrated =
                            (1. - m) * dielectric + m * metal + base[ch] * (1. - m) * to;
                        assert!(
                            (-2e-14..=1. + 2e-14).contains(&integrated),
                            "physical scalar budget {rough} {ior} {w} {m}/{ch}: {integrated}"
                        );
                    }
                }
            }
        }
        let stored = lookup(&coefficients::ENERGY_TABLE, rough, 0.3);
        eprintln!(
            "independent physical average rough={rough}: coarse={coarse:?} fine={fine:?} convergence={error} LUT_EaBa_residual={:?}",
            [fine[0] - stored[2], fine[1] - stored[3]]
        );
    }
}

const DIAGNOSTIC: &str = r#"
struct NumericCase {base_metal:vec4<f32>,d0_f90:vec4<f32>,wo_rough:vec4<f32>,wi:vec4<f32>}
@group(1) @binding(0) var<storage,read> numerical_cases:array<NumericCase>;
@group(1) @binding(1) var<storage,read_write> numerical_output:array<vec4<f32>>;
fn numerical_surface(c:NumericCase)->Surface {return Surface(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.0,0.0,1.0),c.base_metal.xyz,vec3<f32>(0.0),c.base_metal.w,c.wo_rough.w,c.d0_f90.xyz,c.d0_f90.w,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.0));}
@compute @workgroup_size(64) fn numerical_terms(@builtin(global_invocation_id) id:vec3<u32>) {
 if id.x>=arrayLength(&numerical_cases) {return;}
 let c=numerical_cases[id.x];let s=numerical_surface(c);let wo=safe_normalize(c.wo_rough.xyz);let wi=safe_normalize(c.wi.xyz);
 let state=prepare_bsdf(s,wo,true,true);var single_state=state;single_state.ms=vec3<f32>(0.0);
 let single=evaluate_prepared_bsdf(s,single_state,wo,wi,false,true);
 var multiple_state=state;multiple_state.f0=vec3<f32>(0.0);multiple_state.f90=0.0;
 let multiple=evaluate_prepared_bsdf(s,multiple_state,wo,wi,false,true);
 let diffuse=evaluate_prepared_bsdf(s,state,wo,wi,true,false);
 let all_lobes=evaluate_prepared_bsdf(s,state,wo,wi,true,true);
 let sampled=sample_prepared_bsdf(s,state,wo,true,true,0.0,vec2<f32>(0.37,0.61));
 let next=sample_prepared_bsdf(s,state,wo,true,true,min(state.probability.x,0.99999994),vec2<f32>(0.37,0.61));
 let base=id.x*19u;
 numerical_output[base]=vec4<f32>(state.f0,state.f90);
 numerical_output[base+1u]=vec4<f32>(state.ms,state.coupling.z);
 numerical_output[base+2u]=state.outgoing;
 numerical_output[base+3u]=state.coupling;
 numerical_output[base+4u]=vec4<f32>(state.probability,select(0.0,1.0,state.is_delta));
 numerical_output[base+5u]=vec4<f32>(single.value,0.0);
 numerical_output[base+6u]=vec4<f32>(multiple.value,0.0);
 numerical_output[base+7u]=vec4<f32>(diffuse.value,0.0);
 numerical_output[base+8u]=vec4<f32>(all_lobes.value,all_lobes.pdf);
 numerical_output[base+9u]=vec4<f32>(sampled.direction,sampled.pdf);
 numerical_output[base+10u]=vec4<f32>(sampled.weight,select(0.0,1.0,sampled.delta));
 numerical_output[base+11u]=vec4<f32>(next.direction,next.pdf);
 numerical_output[base+12u]=vec4<f32>(next.weight,select(0.0,1.0,next.delta));
 var incoming=vec4<f32>(1.0,pow(1.0-wi.z,5.0),1.0,1.0/21.0);
 var incoming_loss=vec4<f32>(0.0,schlick_complement(wi.z),0.0,20.0/21.0);
 if !state.is_delta {let incoming_sample=bsdf_energy_sample(s.roughness,wi.z);incoming=incoming_sample.moments;incoming_loss=incoming_sample.loss;}
 numerical_output[base+13u]=incoming;
 numerical_output[base+14u]=vec4<f32>(1.0-state.outgoing.x,1.0-incoming.x,1.0-state.outgoing.z,1.0-incoming.z);
 let alpha=max(s.roughness*s.roughness,0.001);
 let row=clamp(log2(alpha/0.001)*(128.0/9.965784284662087),0.0,128.0);let r=min(u32(row),127u);
 let coordinate=clamp(log2(max(wi.z,1e-6)/1e-6)*(128.0/19.931568569324174),0.0,128.0);let col=min(u32(coordinate),127u);
 let low=exp2(-19.931568569324174+f32(col)*(19.931568569324174/128.0));let high=exp2(-19.931568569324174+f32(col+1u)*(19.931568569324174/128.0));
 let t=clamp((wi.z-low)/(high-low),0.0,1.0);let offset=p.env.w+r*129u+col;
 numerical_output[base+15u]=vec4<f32>(row,row-f32(r),f32(col),t);
 numerical_output[base+16u]=vec4<f32>(bsdf_table_texel(offset).x,bsdf_table_texel(offset+1u).x,bsdf_table_texel(offset+129u).x,bsdf_table_texel(offset+130u).x);
 numerical_output[base+17u]=vec4<f32>(low,high,wi.z,alpha);
 numerical_output[base+18u]=vec4<f32>(state.outgoing_loss.x,incoming_loss.x,state.outgoing_loss.z,incoming_loss.z);
}
@compute @workgroup_size(64) fn numerical_ms_endpoints(@builtin(global_invocation_id) id:vec3<u32>) {
 let case_id=id.x/7u;let checkpoint=id.x%7u;if case_id>=arrayLength(&numerical_cases) {return;}
 let bins=array<u32,7>(0u,1u,15938354u,15938355u,15938356u,16777214u,16777215u);
 let c=numerical_cases[case_id];let s=numerical_surface(c);let wo=safe_normalize(c.wo_rough.xyz);let state=prepare_bsdf(s,wo,true,true);
 let base=id.x*3u;if state.probability.y<=0.0 {numerical_output[base]=vec4<f32>(0.0);numerical_output[base+1u]=vec4<f32>(0.0);numerical_output[base+2u]=vec4<f32>(0.0);return;}
 let u=vec2<f32>(f32(bins[checkpoint])*(1.0/16777216.0),0.25);
 let sample=sample_prepared_bsdf(s,state,wo,true,true,state.probability.x,u);
 numerical_output[base]=vec4<f32>(sample.direction,sample.pdf);
 numerical_output[base+1u]=vec4<f32>(sample.weight,select(0.0,1.0,sample.glossy));
 numerical_output[base+2u]=vec4<f32>(state.probability,1.0);
}
@compute @workgroup_size(64) fn numerical_furnace(@builtin(global_invocation_id) id:vec3<u32>) {
 let task=id.x;let local=(task/NUMERICAL_CHUNKS)%16u;let chunk=task%NUMERICAL_CHUNKS;let case_id=task/(16u*NUMERICAL_CHUNKS);if case_id>=arrayLength(&numerical_cases) {return;}
 let c=numerical_cases[case_id];let s=numerical_surface(c);let wo=safe_normalize(c.wo_rough.xyz);
 var state=prepare_bsdf(s,wo,true,true);
 if local>=8u && any(state.probability>vec3<f32>(0.0)) {
   if state.is_delta {state.probability=vec3<f32>(0.5,0.0,0.5);} else {state.probability=vec3<f32>(0.5,0.25,0.25);}
 }
 var rng=hash(case_id^hash(local%8u+801u));
 for(var skip=0u;skip<chunk*4096u;skip++) {let discard0=random(&rng);let discard1=random(&rng);let discard2=random(&rng);}
 var sum=vec3<f32>(0.0);var invalid=0.0;
 var counts=vec4<f32>(0.0);var maxima=vec4<f32>(0.0);
 for(var i=0u;i<4096u;i++) {
   let lobe=random(&rng);let u=vec2<f32>(random(&rng),random(&rng));
   let sampled=sample_prepared_bsdf(s,state,wo,true,true,lobe,u);
   if all(sampled.weight>=vec3<f32>(0.0)) && all(sampled.weight<vec3<f32>(1e10)) {sum+=sampled.weight;maxima=vec4<f32>(max(maxima.xyz,sampled.weight),maxima.w);} else {invalid+=1.0;}
   if any(state.probability>vec3<f32>(0.0)) {if lobe<state.probability.x {counts.x+=1.0;} else if lobe<state.probability.x+state.probability.y {counts.y+=1.0;} else {counts.z+=1.0;}}
   if sampled.pdf==0.0 {counts.w+=1.0;}if sampled.delta {maxima.w+=1.0;}
 }
 let base=task*4u;numerical_output[base]=vec4<f32>(sum/4096.0,invalid);
 numerical_output[base+1u]=counts/4096.0;numerical_output[base+2u]=vec4<f32>(state.probability,maxima.w/4096.0);
 numerical_output[base+3u]=vec4<f32>(maxima.xyz,0.0);
}
"#;
fn diagnostic_source(abi: TraceAbi, chunks: usize) -> String {
    assert!(chunks == 1 || chunks == 16);
    let source = shader_sources_for_abi(abi)[0].1;
    let uniform = "@group(0) @binding(0) var<uniform> p:Parameters;";
    assert_eq!(source.matches(uniform).count(), 1);
    format!(
        "{}\nconst NUMERICAL_CHUNKS:u32={chunks}u;\n{DIAGNOSTIC}",
        source.replace(uniform, "var<private> p:Parameters;")
    )
}
#[test]
fn cpu_naga_validates_both_production_abis_and_independent_diagnostic_entries() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = diagnostic_source(abi, 1);
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{abi:?}: {}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{abi:?}: {e:?}"));
    }
}

fn cases() -> Vec<[[f32; 4]; 4]> {
    let mut cases = Vec::new();
    let parameters = [
        (1.5, 1., [1.; 3], [1.; 3], 0.), // neutral dielectric
        (1.5, 1., [1.; 3], [1.; 3], 1.), // neutral metal
        (1.5, 1., [1.; 3], [0.8, 0.3, 0.05], 0.5),
        (1., 1., [1.; 3], [0.8, 0.3, 0.05], 0.),
        (0., 1., [1.; 3], [0.8, 0.3, 0.05], 0.),
        (2.5, 0.25, [0.2, 1., 4.], [0.8, 0.3, 0.05], 0.5),
        (1.5, 0., [100., 1., 0.], [0.8, 0.3, 0.05], 0.),
        (1.5, 0.25, [100., 1., 0.], [0.8, 0.3, 0.05], 0.25),
        (1.5, 1., [0.; 3], [1.; 3], 0.),
        (0., 0.25, [100., 1., 0.], [1.; 3], 1.),
    ];
    let mut push = |ior: f64, w: f64, color: V3, base: V3, metal: f64, rough: f32, mu: f32| {
        let (d0, d90) = endpoints(ior, w, color);
        let d0 = d0.map(|x| x as f32);
        cases.push([
            [base[0] as f32, base[1] as f32, base[2] as f32, metal as f32],
            [d0[0], d0[1], d0[2], d90 as f32],
            [(1. - mu * mu).sqrt(), 0., mu, rough],
            [-0.6, 0., 0.8, 0.],
        ]);
    };
    for (ior, w, color, base, metal) in parameters {
        for (rough, mu) in [
            (0., 0.3),
            (0.031, 1.),
            (0.032, 0.01),
            (0.3, 0.3),
            (1., 0.01),
            (1., 1.),
        ] {
            push(ior, w, color, base, metal, rough, mu);
        }
    }
    let boundary = 0.001f32.sqrt();
    for rough in [
        f32::from_bits(boundary.to_bits() - 1),
        boundary,
        f32::from_bits(boundary.to_bits() + 1),
    ] {
        push(1.5, 1., [1.; 3], [0.8, 0.3, 0.05], 0.5, rough, 0.3);
    }
    for mu in [1e-6, 1e-12] {
        push(1.5, 1., [1.; 3], [0.8, 0.3, 0.05], 0.5, 0., mu);
    }
    // Tiny Ta, zero Ta and all-zero energy use explicit smooth limits. The
    // ordinary matrix above includes the exact rough zero-Ta branch as well.
    push(
        0.,
        f64::from(f32::from_bits(1f32.to_bits() - 1)),
        [1.; 3],
        [1.; 3],
        0.,
        0.,
        0.3,
    );
    push(1.5, 0., [1.; 3], [0.; 3], 0., 0., 0.3);
    assert_eq!(cases.len(), 67);
    cases
}
fn material(c: &[[f32; 4]; 4]) -> Material {
    Material {
        base: [c[0][0] as f64, c[0][1] as f64, c[0][2] as f64],
        metal: c[0][3] as f64,
        rough: c[2][3] as f64,
        d0: [c[1][0] as f64, c[1][1] as f64, c[1][2] as f64],
        d90: c[1][3] as f64,
    }
}
fn vector(v: &[f32; 4]) -> V3 {
    unit([v[0] as f64, v[1] as f64, v[2] as f64])
}
fn near(actual: f32, expected: f64, absolute: f64, relative: f64, context: &str) {
    assert!(actual.is_finite(), "{context}: nonfinite {actual}");
    assert!(
        (f64::from(actual) - expected).abs() <= absolute + relative * expected.abs(),
        "{context}: {actual} vs {expected}"
    );
}
fn compute(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shader: &wgpu::ShaderModule,
    table: &wgpu::Buffer,
    input: &wgpu::Buffer,
    abi: TraceAbi,
    entry: &str,
    tasks: usize,
    rows: usize,
) -> Vec<[f32; 4]> {
    let setup_errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module: shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = (tasks * rows * 16) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(entry),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("independent numerical readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // Extended8 base dispatch reaches anisotropic energy through texels (6)
    // as well as isotropic coefficients (7), even for a neutral Surface.
    let mut probe_bindings = vec![wgpu::BindGroupEntry {
        binding: match abi {
            TraceAbi::Compact4 => 3,
            TraceAbi::Extended8 => 7,
        },
        resource: table.as_entire_binding(),
    }];
    if abi == TraceAbi::Extended8 {
        probe_bindings.push(wgpu::BindGroupEntry {
            binding: 6,
            resource: table.as_entire_binding(),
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
    artifact(
        &format!("{abi:?}/{entry}-setup-validation.txt"),
        format!("{setup_error:?}").as_bytes(),
    );
    assert!(
        setup_error.is_none(),
        "{abi:?} {entry} pipeline/layout/bindings failed validation: {setup_error:?}"
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group0, &[]);
        pass.set_bind_group(1, &group1, &[]);
        pass.dispatch_workgroups((tasks as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    let index = queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .unwrap();
    receive
        .recv_timeout(std::time::Duration::from_secs(60))
        .unwrap()
        .unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let values = bytemuck::cast_slice::<u8, [f32; 4]>(&mapped).to_vec();
    drop(mapped);
    readback.unmap();
    values
}
/// Conservative explicit f32 normalization/dot rounding propagation around the
/// independent density, needed only for sampled near-mirror half vectors. The
/// fixed ordinary-angle density below retains its strict 2e-5 test.
fn sampled_pdf_interval(m: Material, s: State, pmf: V3, wo: V3, wi: V3) -> (f64, f64) {
    if wi[2] <= 0. {
        return (0., 0.);
    }
    let eps = 6. * f64::from(f32::EPSILON);
    let (continuous_lo, continuous_hi) = cosine_ms_pdf_interval(m.rough, pmf, wi[2], eps);
    if s.delta {
        return (continuous_lo, continuous_hi);
    }
    let h = unit(std::array::from_fn(|c| wo[c] + wi[c]));
    let a = (m.rough * m.rough).max(0.001);
    let geom = |noh: f64, mu: f64| distribution(noh, a) * g1(mu, a) / (4. * mu);
    let lo = pmf[0] * geom((h[2] - eps).max(0.), (wo[2] + eps).min(1.)) + continuous_lo;
    let hi = pmf[0] * geom((h[2] + eps).min(1.), (wo[2] - eps).max(1e-30)) + continuous_hi;
    (lo, hi)
}

#[test]
#[ignore = "actual no-window Metal/GPU numerical gate; serialize with other GPU work"]
fn production_f90_terms_pdfs_discrete_mass_and_paired_furnace_match_independent_both_abis() {
    run_numerical_gpu(1);
}
#[test]
#[ignore = "actual independently authorized 8x65536 second-stage numerical budget; serialize GPU"]
fn production_f90_second_stage_uniform_65536_budget_both_abis() {
    run_numerical_gpu(16);
}
fn run_numerical_gpu(chunks: usize) {
    let cases = cases();
    let table = &coefficients::ENERGY_TABLE;
    let mut first = None;
    let mut failures = Vec::new();
    let total_samples = 4096 * chunks;
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let (device, queue, info) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let slots = match abi {
                TraceAbi::Compact4 => 4,
                TraceAbi::Extended8 => 8,
            };
            assert!(adapter.limits().max_storage_buffers_per_shader_stage >= slots);
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits {
                        max_storage_buffers_per_shader_stage: slots,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .await
                .unwrap();
            (device, queue, adapter.get_info())
        });
        eprintln!(
            "independent numerical ABI={abi:?} adapter={info:?} declaredStorageSlots={} activeDiagnosticBuffers={}",
            device.limits().max_storage_buffers_per_shader_stage,
            if abi == TraceAbi::Compact4 { 3 } else { 4 }
        );
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let source = diagnostic_source(abi, chunks);
        let name = format!("{abi:?}");
        eprintln!(
            "COMPILED_NUMERICAL_SHADER ABI={abi:?} sha256={:x} LUTsha256={:x} inputSha256={:x} samplesPerSeed={total_samples}",
            Sha256::digest(source.as_bytes()),
            Sha256::digest(bytemuck::cast_slice(table)),
            Sha256::digest(bytemuck::cast_slice(&cases))
        );
        artifact(&format!("{name}/shader.wgsl"), source.as_bytes());
        artifact(
            &format!("{name}/inputs.f32le"),
            bytemuck::cast_slice(&cases),
        );
        artifact(&format!("{name}/LUT.f32le"), bytemuck::cast_slice(table));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production independent numerical diagnostics"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let lut = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("same physical energy bytes"),
            contents: bytemuck::cast_slice(table),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("same physical case bytes"),
            contents: bytemuck::cast_slice(&cases),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let points = compute(
            &device,
            &queue,
            &shader,
            &lut,
            &input,
            abi,
            "numerical_terms",
            cases.len(),
            19,
        );
        let ms_endpoints = compute(
            &device,
            &queue,
            &shader,
            &lut,
            &input,
            abi,
            "numerical_ms_endpoints",
            cases.len() * 7,
            3,
        );
        let furnace = compute(
            &device,
            &queue,
            &shader,
            &lut,
            &input,
            abi,
            "numerical_furnace",
            cases.len() * 16 * chunks,
            4,
        );
        artifact(
            &format!("{name}/point_rows19.f32le"),
            bytemuck::cast_slice(&points),
        );
        artifact(
            &format!("{name}/ms_endpoints_rows3.f32le"),
            bytemuck::cast_slice(&ms_endpoints),
        );
        artifact(
            &format!("{name}/furnace_case_mode_seed_chunk_rows4.f32le"),
            bytemuck::cast_slice(&furnace),
        );
        let validation_error = pollster::block_on(errors.pop());
        artifact(
            &format!("{name}/validation.txt"),
            format!("{validation_error:?}").as_bytes(),
        );
        assert!(
            validation_error.is_none(),
            "numerical validation scope {abi:?}: {validation_error:?}"
        );
        let mut widest = 0f64;
        for (id, c) in cases.iter().enumerate() {
            let m = material(c);
            let wo = vector(&c[2]);
            let wi = vector(&c[3]);
            let s = prepare(m, wo[2], table, true, true);
            let expected = terms(m, s, wo, wi, table, true, true);
            eprintln!("independent point ABI={abi:?} case={id} raw={c:?} referenceState={s:?}");
            let p = &points[id * 19..(id + 1) * 19];
            let pmf = [p[4][0] as f64, p[4][1] as f64, p[4][2] as f64];
            let positive = s.weights.iter().sum::<f64>() > 0.;
            let point_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut point_widest = 0f64;
                let incoming_ref = if s.delta {
                    [1., (1. - wi[2]).powi(5), 1., 1. / 21.]
                } else {
                    lookup(table, m.rough, wi[2])
                };
                eprintln!(
                    "LUT rounding ABI={abi:?} case={id} outgoingGPU={:?} incomingGPU={:?} lossesGPU={:?} coordinateGPU={:?} tapsGPU={:?} nodesGPU={:?} incomingF64={incoming_ref:?} incomingRounded32={:?} f64Loss={} rounded32Loss={}",
                    p[2],
                    p[13],
                    p[14],
                    p[15],
                    p[16],
                    p[17],
                    incoming_ref.map(|v| v as f32),
                    1. - incoming_ref[0],
                    1f32 - incoming_ref[0] as f32
                );
                let row = ((m.rough * m.rough).max(0.001) / 0.001).log2() / 1000f64.log2() * 128.;
                let r = (row.clamp(0., 128.).floor() as usize).min(127);
                let col = (wi[2].max(1e-6) / 1e-6).log2() / 1e6f64.log2() * 128.;
                let col = (col.clamp(0., 128.).floor() as usize).min(127);
                near(p[15][0], row, 1e-5, 2e-5, "independent LUT row coordinate");
                assert_eq!(p[15][2] as usize, col, "independent LUT cosine index");
                for (lane, index) in [
                    (0, r * 129 + col),
                    (1, r * 129 + col + 1),
                    (2, (r + 1) * 129 + col),
                    (3, (r + 1) * 129 + col + 1),
                ] {
                    assert_eq!(
                        p[16][lane].to_bits(),
                        table[index][0].to_bits(),
                        "independent raw LUT tap case{id}/{lane}"
                    );
                }
                eprintln!(
                    "stable loss ABI={abi:?} case={id}: actual={:?} independentlyExpected={:?}",
                    p[18],
                    [
                        1. - s.energy[0],
                        1. - incoming_ref[0],
                        1. - s.energy[2],
                        1. - incoming_ref[2]
                    ]
                );
                for (actual, expected) in p[18].into_iter().zip([
                    1. - s.energy[0],
                    1. - incoming_ref[0],
                    1. - s.energy[2],
                    1. - incoming_ref[2],
                ]) {
                    near(
                        actual,
                        expected,
                        1e-12,
                        2e-5,
                        "independent interpolated node-loss",
                    );
                }
                assert!(
                    p.iter().flatten().all(|v| v.is_finite()),
                    "{abi:?} case{id}"
                );
                for ch in 0..3 {
                    near(p[0][ch], s.f0[ch], 1e-7, 2e-5, "mixed f0");
                    near(
                        p[1][ch],
                        s.ms[ch],
                        1e-7,
                        2e-5,
                        "separate material MS mixture",
                    );
                    near(
                        p[5][ch],
                        expected.single[ch],
                        1e-12,
                        2e-5,
                        "single scattering f",
                    );
                    near(
                        p[6][ch],
                        expected.multiple[ch],
                        1e-12,
                        2e-5,
                        "multiple scattering f",
                    );
                    near(
                        p[7][ch],
                        expected.diffuse[ch],
                        1e-12,
                        2e-5,
                        "scalar-coupled diffuse f",
                    );
                }
                near(p[0][3], s.f90, 1e-7, 2e-5, "mixed f90");
                for ch in 0..4 {
                    near(
                        p[2][ch],
                        s.energy[ch],
                        1e-7,
                        2e-5,
                        "independent stored LUT interpolation",
                    );
                }
                near(p[3][0], s.to, 1e-12, 2e-5, "To");
                near(p[3][1], s.ta, 1e-12, 2e-5, "Ta");
                let pmf = [p[4][0] as f64, p[4][1] as f64, p[4][2] as f64];
                let sum = pmf.iter().sum::<f64>();
                assert_eq!(p[4][3], if s.delta { 1. } else { 0. });
                let positive = s.weights.iter().sum::<f64>() > 0.;
                assert_eq!(sum, if positive { 1. } else { 0. });
                for ch in 0..3 {
                    assert_eq!((pmf[ch] * 16777216.).fract(), 0.);
                    assert_eq!(pmf[ch] > 0., s.weights[ch] > 0., "support case{id} {m:?}");
                }
                near(
                    p[8][3],
                    pdf(m.rough, s.delta, pmf, wo, wi),
                    1e-12,
                    2e-5,
                    "ordinary-angle independent mixture PDF",
                );
                for (row, weight) in [(9, 10), (11, 12)] {
                    let sampled = [p[row][0] as f64, p[row][1] as f64, p[row][2] as f64];
                    let actual = f64::from(p[row][3]);
                    if p[weight][3] == 1. && sampled[2] > 0. {
                        assert!(s.delta);
                        assert_eq!(actual, pmf[0]);
                        for ch in 0..3 {
                            near(
                                p[weight][ch],
                                schlick(s.f0[ch], s.f90, wo[2]) / pmf[0],
                                1e-12,
                                2e-5,
                                "delta Fmix/discrete PMF",
                            );
                        }
                    } else {
                        let (lo, hi) = sampled_pdf_interval(m, s, pmf, wo, sampled);
                        point_widest = point_widest.max((hi - lo) / hi.max(1e-30));
                        assert!(
                            actual >= lo * (1. - 2e-5) - 1e-12
                                && actual <= hi * (1. + 2e-5) + 1e-12,
                            "sampled PDF interval case{id} {m:?}: {actual} vs [{lo},{hi}]"
                        );
                        if hi - lo > 2e-5 * hi.max(1e-30) {
                            eprintln!(
                                "f32 PDF interval ABI={abi:?} case={id} row={row} actual={actual} lo={lo} hi={hi} relativeWidth={}",
                                (hi - lo) / hi.max(1e-30)
                            );
                        }
                    }
                }
                point_widest
            }));
            match point_result {
                Ok(width) => widest = widest.max(width),
                Err(error) => {
                    let message = error
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| error.downcast_ref::<&str>().copied())
                        .unwrap_or("point assertion failed");
                    failures.push(format!("ordinary math ABI={abi:?} case={id}: {message}"));
                }
            }
            for (checkpoint, bin) in [
                0,
                1,
                MS_HORIZON_BINS - 1,
                MS_HORIZON_BINS,
                MS_HORIZON_BINS + 1,
                U24_BINS - 2,
                U24_BINS - 1,
            ]
            .into_iter()
            .enumerate()
            {
                let sample =
                    &ms_endpoints[(id * 7 + checkpoint) * 3..(id * 7 + checkpoint + 1) * 3];
                if sample[2][3] == 0. {
                    continue;
                }
                assert_eq!(sample[1][3], 1., "MS family must keep glossy tag");
                let u = f64::from(bin) / f64::from(U24_BINS);
                let expected_mu = ms_inverse(m.rough, u);
                near(
                    sample[0][2],
                    expected_mu,
                    1e-12,
                    2e-5,
                    "independent MS u24 inverse-CDF endpoint",
                );
                if bin == 0 {
                    assert_eq!(sample[0][3], 0.);
                    assert_eq!(sample[1][..3], [0.; 3]);
                } else {
                    assert!(
                        sample[0][2] > 0. && sample[0][3] > 0.,
                        "positive u24 MS support bin{bin} case{id}"
                    );
                }
            }
            let g = if s.delta {
                Geometry {
                    e: 1.,
                    b: (1. - wo[2]).powi(5),
                    accepted: 1.,
                }
            } else {
                geometry(m.rough, wo[2], 1024, 4096)
            };
            let coarse = if s.delta {
                g
            } else {
                geometry(m.rough, wo[2], 512, 2048)
            };
            let oracle = table_furnace(m, s, g, table, true, true);
            let target = oracle.total();
            let qerror = (g.e - coarse.e).abs().max((g.b - coarse.b).abs());
            assert!(
                qerror < 0.00025,
                "unqualified quadrature case{id}: {qerror}"
            );
            let mut seeds = [[[0.; 8]; 3]; 2];
            let mut counts = [[0.; 4]; 2];
            for mode in 0..2 {
                for seed in 0..8 {
                    for chunk in 0..chunks {
                        let task = ((id * 16 + mode * 8 + seed) * chunks + chunk) * 4;
                        let data = &furnace[task..task + 4];
                        assert!(data.iter().flatten().all(|v| v.is_finite()));
                        assert_eq!(data[0][3], 0., "nonfinite/negative sample case{id}");
                        for ch in 0..3 {
                            seeds[mode][ch][seed] += data[0][ch] as f64 / chunks as f64;
                        }
                        for ch in 0..4 {
                            counts[mode][ch] += data[1][ch] as f64 / (8. * chunks as f64);
                        }
                        let expected_delta = if s.delta { data[2][0] } else { 0. };
                        if (data[2][3] - expected_delta).abs() >= 0.06 {
                            failures.push(format!(
                                "discrete frequency ABI={abi:?} case{id} seed{seed} chunk{chunk}"
                            ));
                        }
                    }
                }
            }
            for mode in 0..2 {
                let proposal = if !positive {
                    [0.; 3]
                } else if mode == 0 {
                    pmf
                } else if s.delta {
                    [0.5, 0., 0.5]
                } else {
                    [0.5, 0.25, 0.25]
                };
                for ch in 0..3 {
                    let frequency_tolerance = 6.
                        * (proposal[ch] * (1. - proposal[ch]) / (8 * total_samples) as f64).sqrt()
                        + 1. / (8 * total_samples) as f64;
                    if (counts[mode][ch] - proposal[ch]).abs() > frequency_tolerance {
                        failures.push(format!("PMF frequency ABI={abi:?} case{id} mode{mode} channel{ch}: {counts:?} {proposal:?}"));
                    }
                }
                // Clipped SS density has null mass; cosine families are wholly
                // supported for aligned ns/ng. No conditional PDF is allowed.
                let expected_null = if positive {
                    proposal[0] * (1. - g.accepted)
                } else {
                    1.
                };
                let null_error = 6.
                    * (expected_null * (1. - expected_null) / (8 * total_samples) as f64).sqrt()
                    + 0.002;
                if (counts[mode][3] - expected_null).abs() > null_error {
                    failures.push(format!(
                        "null mass ABI={abi:?} case{id} mode{mode}: {} vs {expected_null}",
                        counts[mode][3]
                    ));
                }
            }
            for ch in 0..3 {
                let mut summary = [(0., 0.); 2];
                for mode in 0..2 {
                    summary[mode] = mean_sem(&seeds[mode][ch]);
                    if summary[mode].1 > 0.01 {
                        failures.push(format!("pre-frozen SEM cap ABI={abi:?} samplesPerSeed={total_samples} case{id} mode{mode} channel{ch}: {:?}",summary[mode]));
                    }
                    // Keep the old 0.003 ceiling. Named deterministic budget uses
                    // observed quadrature convergence + f32 MS-denominator rounding.
                    let float_budget = 2e-6
                        + 12. * f64::from(f32::EPSILON) * oracle.multiple[ch].abs()
                            / (1. - s.energy[2]).max(1e-8);
                    let unit_roundoff = f64::from(f32::EPSILON) / 2.;
                    let gamma = 4096. * unit_roundoff / (1. - 4096. * unit_roundoff);
                    // Positive-addition forward error, with the unknown exact
                    // sum bounded by observed sum/(1-gamma). Keep all 4096 terms.
                    let sum_roundoff = gamma / (1. - gamma) * summary[mode].0.abs();
                    let deterministic = 2. * qerror + float_budget + sum_roundoff;
                    if deterministic > 0.003 {
                        failures.push(format!(
                            "precision budget unresolved ABI={abi:?} case{id}: {deterministic}"
                        ));
                    }
                    if (summary[mode].0 - target[ch]).abs() > deterministic + 6. * summary[mode].1 {
                        failures.push(format!("furnace ABI={abi:?} samplesPerSeed={total_samples} case{id} channel{ch} mode{mode}: {:?} target={} SS/MS/D={oracle:?} quadrature={qerror} float={float_budget}",summary[mode],target[ch]));
                    }
                }
                let differences: [f64; 8] =
                    std::array::from_fn(|i| seeds[0][ch][i] - seeds[1][ch][i]);
                let pair = mean_sem(&differences);
                if pair.0.abs() > 0.006 + 6. * pair.1 {
                    failures.push(format!("paired proposal ABI={abi:?} samplesPerSeed={total_samples} case{id} channel{ch}: {pair:?}"));
                }
                eprintln!(
                    "numerical furnace ABI={abi:?} case={id} channel={ch} material={m:?} target={} SS={} MS={} D={} seedMeanSEM={summary:?} pairedMeanSEM={pair:?} quadrature={qerror}",
                    target[ch], oracle.single[ch], oracle.multiple[ch], oracle.diffuse[ch]
                );
            }
        }
        eprintln!(
            "independent numerical ABI={abi:?} cases={} widestSamplePdfIntervalRelative={widest}; wide intervals are rounding bounds, not precise PDF equality",
            cases.len()
        );
        if let Some((old_points, old_furnace)) = &first {
            assert_eq!(
                &points, old_points,
                "same physical bytes point diagnostics across ABI"
            );
            assert_eq!(
                &furnace, old_furnace,
                "same physical bytes furnace across ABI"
            );
        } else {
            first = Some((points, furnace));
        }
    }
    for failure in &failures {
        eprintln!("NUMERICAL_FAILURE {failure}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
