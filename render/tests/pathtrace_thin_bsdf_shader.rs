#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Standalone appended function diagnostics. No material load, Job or thin render.
#[path = "support/thin_bsdf_reference.rs"]
mod reference;
#[path = "support/pixel_storage.rs"]
mod storage_wire;
const STORAGE_BYTES: usize = CASES * 2 * render::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
const SCALAR: &str = include_str!("../src/pathtrace/shaders/thin_transmission.wgsl");
const HELPER: &str = include_str!("../src/pathtrace/shaders/thin_bsdf.wgsl");
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use wgpu::util::DeviceExt;

const CASES: usize = 313;
const OUTPUT_BYTES: usize = CASES * 160;
const LIMIT: usize = 512 * 1024;
const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/thin-bsdf-helper";
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Pixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<Pixel>() == 80);
const HARNESS: &str = r#"
@compute @workgroup_size(1)
fn thin_bsdf_probe(@builtin(global_invocation_id) gid:vec3<u32>) {
    let index=gid.x;if index>=313u {return;}
    let a=pixels[index*2u];let b=pixels[index*2u+1u];
    let t=a.sum.x;let eta=a.sum.y;let mu=a.sum.z;
    let wo=vec3<f32>(sqrt(max(1.0-mu*mu,0.0)),0.0,mu);
    let eval_mu=a.albedo.z;let wi=vec3<f32>(sqrt(max(1.0-eval_mu*eval_mu,0.0)),0.0,eval_mu);
    let s=Surface(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.0,0.0,1.0),
        vec3<f32>(a.sum.w,a.catcher.xy),vec3<f32>(0.0),a.albedo.x,a.catcher.w,
        vec3<f32>(a.catcher.z),a.albedo.y,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.0));
    let state=prepare_thin_bsdf(s,wo,t,eta,a.count.z!=0u,a.count.w!=0u);
    let sample=sample_prepared_thin_bsdf(s,state,wo,a.count.x,b.sum.xy);
    let eval=evaluate_prepared_thin_bsdf(s,state,wo,wi);
    var injection=0u;
    if a.count.y==10u || a.count.y==11u {injection=thin_bsdf_checked_product(b.sum.z,b.sum.w).fault_mask;}
    var first:Pixel;var second:Pixel;
    if t==0.0 {
        let old=prepare_bsdf(s,wo,a.count.z!=0u,a.count.w!=0u);
        let old_sample=sample_prepared_bsdf(s,old,wo,a.count.z!=0u,a.count.w!=0u,
            f32(a.count.x)*(1.0/16777216.0),b.sum.xy);
        let old_eval=evaluate_prepared_bsdf(s,old,wo,wi,a.count.z!=0u,a.count.w!=0u);
        first.sum=vec4<f32>(old_sample.direction,old_sample.pdf);
        first.catcher=vec4<f32>(old_sample.weight,0.0);
        first.count=vec4<u32>(select(0u,1u,old_sample.delta),select(0u,1u,old_sample.glossy),4u,0u);
        first.albedo=vec4<f32>(old_eval.value,old_eval.pdf);
        first.normal=vec4<f32>(old.probability,0.0);
    } else {
        first.sum=vec4<f32>(state.reflection,0.0);
        first.catcher=vec4<f32>(state.transmission,0.0);
        first.normal=vec4<f32>(state.diffuse_albedo,0.0);
        first.count=state.bins;first.albedo=state.probability;
    }
    second.sum=vec4<f32>(sample.sample.direction,sample.sample.pdf);
    second.catcher=vec4<f32>(sample.sample.weight,0.0);
    second.albedo=vec4<f32>(eval.bsdf.value,eval.bsdf.pdf);
    second.count=vec4<u32>(select(0u,1u,sample.sample.delta),select(0u,1u,sample.sample.glossy),
        sample.family,state.fault_mask|sample.fault_mask|eval.fault_mask|injection);
    second.normal=vec4<f32>(f32(state.fault_mask),f32(sample.fault_mask),f32(eval.fault_mask),f32(injection));
    if a.count.y==12u {
        let below=evaluate_prepared_thin_bsdf(s,state,wo,vec3<f32>(1.0,0.0,THIN_BSDF_MIN_MU*0.5));
        let back=evaluate_prepared_thin_bsdf(s,state,wo,vec3<f32>(sqrt(1.0-0.3*0.3),0.0,-0.3));
        second.normal=vec4<f32>(f32(eval.fault_mask),f32(below.fault_mask),f32(back.fault_mask),0.0);
        second.count.w|=below.fault_mask|back.fault_mask;
    }
    pixels[index*2u]=first;pixels[index*2u+1u]=second;
}
"#;
fn source(abi: TraceAbi) -> String {
    format!("{}\n{HARNESS}", shader_sources_for_abi(abi)[0].1)
}
#[derive(Clone, Debug)]
struct Case {
    t: f32,
    eta: f32,
    mu: f32,
    tint: [f32; 3],
    f0: f32,
    rough: f32,
    metal: f32,
    f90: f32,
    eval_mu: f32,
    selector: u32,
    kind: u32,
    expected_diag: u32,
    product: [f32; 2],
}
impl Case {
    fn atoms(&self) -> reference::Atoms {
        reference::atoms(
            f64::from(self.t),
            f64::from(self.eta),
            f64::from(self.mu),
            self.tint.map(f64::from),
            f64::from(self.f0),
        )
    }
    fn pixels(&self) -> [Pixel; 2] {
        use bytemuck::Zeroable;
        [
            Pixel {
                sum: [self.t, self.eta, self.mu, self.tint[0]],
                count: [self.selector, self.kind, 1, 1],
                catcher: [self.tint[1], self.tint[2], self.f0, self.rough],
                albedo: [self.metal, self.f90, self.eval_mu, 0.],
                ..Pixel::zeroed()
            },
            Pixel {
                sum: [0.25, 0.75, self.product[0], self.product[1]],
                ..Pixel::zeroed()
            },
        ]
    }
}
fn fixture() -> Vec<Case> {
    let mut cases = Vec::with_capacity(CASES);
    for t in [0., 1. / 65536., 0.5, 1. - 1. / 65536., 1.] {
        for authored_eta in [0., 1., 1.01, 1.5, 4.] {
            for mu in [1. / 1048576., 0.01, 0.5, 1.] {
                for tint in [[0.; 3], [1.; 3], [0., 1. / 65536., 0.8]] {
                    let row = cases.len();
                    cases.push(Case {
                        t,
                        eta: authored_eta as f32,
                        mu,
                        tint,
                        // Same formal quantization order: authored f64 IOR->F0->f32.
                        // Thin eta is separately narrowed; oracle uses actual Surface f32 F0.
                        f0: reference::authored_f0(authored_eta) as f32,
                        rough: 0.,
                        metal: 0.,
                        f90: 1.,
                        eval_mu: 0.3,
                        selector: ([
                            0,
                            reference::BINS / 4,
                            reference::BINS / 2,
                            reference::BINS - 1,
                        ][row % 4]),
                        kind: 0,
                        expected_diag: 0,
                        product: [1., 1.],
                    });
                }
            }
        }
    }
    assert_eq!(cases.len(), 300);
    for kind in 0..12 {
        let mut c = Case {
            t: 0.5,
            eta: 1.5,
            mu: 0.5,
            tint: [0.8; 3],
            f0: 0.04,
            rough: 0.,
            metal: 0.,
            f90: 1.,
            eval_mu: 0.3,
            selector: 0,
            kind,
            expected_diag: 0,
            product: [1., 1.],
        };
        c.expected_diag = match kind {
            0 => {
                c.rough = 0.2;
                2
            }
            1 => {
                c.f90 = 0.5;
                2
            }
            2 => {
                c.mu = 1. / 2097152.;
                4
            }
            3 => {
                c.mu = f32::NAN;
                4
            }
            4 => {
                c.tint[0] = 1e-30;
                8
            }
            5 => {
                c.tint[1] = -0.1;
                8
            }
            6 => {
                c.tint[2] = f32::INFINITY;
                8
            }
            7 => {
                c.t = 1e-30;
                1
            }
            8 => {
                c.t = f32::from_bits(1f32.to_bits() - 1);
                1
            }
            9 => {
                c.eta = f32::from_bits(1f32.to_bits() + 1);
                1
            }
            10 => {
                c.product = [f32::MIN_POSITIVE, 0.5];
                32
            }
            _ => {
                c.product = [-1., 2.];
                16
            }
        };
        cases.push(c);
    }
    assert_eq!(cases.len(), 312); // All original grid and negatives stay intact.
    cases.push(Case {
        t: 0.5,
        eta: 1.5,
        mu: 0.5,
        tint: [0.8; 3],
        f0: 0.04,
        rough: 0.,
        metal: 0.,
        f90: 1.,
        eval_mu: f32::MIN_POSITIVE,
        selector: 0,
        kind: 12,
        expected_diag: 4,
        product: [1., 1.],
    });
    assert_eq!(cases.len(), CASES);
    cases
}
fn inputs(cases: &[Case]) -> Vec<Pixel> {
    cases.iter().flat_map(Case::pixels).collect()
}
fn coefficient_near(actual: f32, expected: f64) -> bool {
    if !actual.is_finite() {
        return false;
    }
    if expected == 0. {
        return actual == 0.;
    }
    if expected > 0. && expected < 1e-5 {
        return actual > 0. && ((f64::from(actual) - expected) / expected).abs() <= 5e-5;
    }
    (f64::from(actual) - expected).abs() <= 3e-6 + 3e-5 * expected.abs()
}
fn interval(expected: f64) -> [f64; 2] {
    if expected == 0. {
        return [0., 0.];
    }
    let e = if expected < 1e-5 {
        expected * 5e-5
    } else {
        3e-6 + 3e-5 * expected
    };
    [(expected - e).max(0.), expected + e]
}
/// Coefficient intervals plus gamma(6) for positive f32 sum/divide normalization;
/// scale by 2^24 is exact, integer round contributes half a bin (ties included).
/// This bounds bins BEFORE reading them. No shader-bin answer is used as oracle.
fn bin_intervals(a: reference::Atoms) -> [[u32; 2]; 4] {
    let max_bounds = |v: [f64; 3]| {
        let pairs = v.map(interval);
        [
            pairs.map(|p| p[0]).into_iter().fold(0., f64::max),
            pairs.map(|p| p[1]).into_iter().fold(0., f64::max),
        ]
    };
    let bounds = [
        max_bounds(a.reflection),
        [0., 0.],
        max_bounds(a.diffuse_albedo),
        max_bounds(a.transmission),
    ];
    let mut result = [[0; 2]; 4];
    let mut remaining = [reference::BINS; 2];
    let mut live = bounds.iter().filter(|b| b[1] > 0.).count() as u32;
    if live == 0 {
        return result;
    }
    let u = 2f64.powi(-24);
    let gamma = 6. * u / (1. - 6. * u);
    for i in 0..4 {
        if bounds[i][1] == 0. {
            continue;
        }
        live -= 1;
        if live == 0 {
            result[i] = remaining;
            break;
        }
        let other_lo: f64 = (0..4).filter(|j| *j != i).map(|j| bounds[j][0]).sum();
        let other_hi: f64 = (0..4).filter(|j| *j != i).map(|j| bounds[j][1]).sum();
        let plo = bounds[i][0] / (bounds[i][0] + other_hi);
        let phi = bounds[i][1] / (bounds[i][1] + other_lo);
        let raw_lo = (plo * (1. - gamma) * f64::from(reference::BINS) - 0.5)
            .floor()
            .max(0.) as u32;
        let raw_hi = (phi * (1. + gamma) * f64::from(reference::BINS) + 0.5)
            .ceil()
            .min(f64::from(reference::BINS)) as u32;
        result[i] = [
            raw_lo.clamp(1, remaining[0] - live),
            raw_hi.clamp(1, remaining[1] - live),
        ];
        remaining = [
            remaining[0].saturating_sub(result[i][1]).max(live),
            remaining[1] - result[i][0],
        ];
    }
    result
}
#[test]
fn production_helpers_validate_both_abis_and_diagnostic_extends_same_core() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let production = shader_sources_for_abi(abi)[0].1;
        let buffers = buffer_data(abi);
        assert_eq!(buffers.len(), if abi == TraceAbi::Compact4 { 3 } else { 7 });
        if abi == TraceAbi::Extended8 {
            assert_eq!(
                buffers[5].len(),
                16,
                "binding 6 supplies the neutral texel record"
            );
            assert_eq!(
                buffers[6],
                bytemuck::cast_slice::<_, u8>(&coefficients::ENERGY_TABLE),
                "binding 7 supplies the actual isotropic energy coefficients"
            );
        }
        assert!(production.contains("prepare_thin_bsdf"));
        assert!(production.contains("thin_sheet_coefficients"));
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
                .any(|e| e.name == "thin_bsdf_probe")
        );
    }
}
#[test]
fn independent_f64_convex_atoms_diffuse_reciprocity_and_legal_zero_support() {
    let cases = fixture();
    let mut positive = 0;
    for c in &cases[..300] {
        let a = c.atoms();
        for channel in 0..3 {
            let energy =
                a.reflection[channel] + a.transmission[channel] + a.diffuse_albedo[channel];
            assert!((0. ..=1. + 1e-12).contains(&energy), "{c:?}: {energy}");
            assert!(
                a.reflection[channel] >= 0.
                    && a.transmission[channel] >= 0.
                    && a.diffuse_albedo[channel] >= 0.
            );
            positive += usize::from(a.transmission[channel] > 0.);
        }
        let f0 = f64::from(c.f0);
        let tint = c.tint.map(f64::from);
        let ab = reference::diffuse_value(f64::from(c.t), f64::from(c.mu), 0.3, tint, f0);
        let ba = reference::diffuse_value(f64::from(c.t), 0.3, f64::from(c.mu), tint, f0);
        assert!((0..3).all(|i| (ab[i] - ba[i]).abs() <= 2e-14));
        if c.eta == 0. {
            assert_eq!(a.transmission, [0.; 3]);
        }
        if c.t == 1. {
            assert_eq!(a.diffuse_albedo, [0.; 3]);
        }
        if c.tint == [0.; 3] {
            assert_eq!(a.transmission, [0.; 3]);
            assert_eq!(a.diffuse_albedo, [0.; 3]);
        }
    }
    assert!(positive > 0);
    assert_eq!(inputs(&cases).len() * 80, OUTPUT_BYTES);
}
#[test]
fn independent_proposal_intervals_u24_support_and_every_selector_boundary() {
    for c in &fixture()[60..300] {
        let a = c.atoms();
        let counts = reference::bins(reference::masses(a));
        let bound = bin_intervals(a);
        let masses = reference::masses(a);
        assert_eq!(
            counts.iter().sum::<u32>(),
            if masses.iter().any(|m| *m > 0.) {
                reference::BINS
            } else {
                0
            }
        );
        let mut start = 0;
        for i in 0..4 {
            assert_eq!(counts[i] > 0, masses[i] > 0.);
            assert!((bound[i][0]..=bound[i][1]).contains(&counts[i]));
            if counts[i] > 0 {
                assert_eq!(reference::select(counts, start), Some(i));
                assert_eq!(reference::select(counts, start + counts[i] - 1), Some(i));
                start += counts[i];
            }
        }
        assert_eq!(reference::select(counts, reference::BINS), None);
    }
    for mu in [0., 0.1, 0.5, 1.] {
        assert_eq!(reference::cosine_cdf(mu), mu * mu);
    }
    assert!((reference::cosine_density(0.5, 0.25) - 0.125 / std::f64::consts::PI).abs() < 1e-15);
}

// Independent f32 arithmetic test of the PMF stage, not a physics oracle. Inputs
// are frozen coefficient windows; this never reads the production WGSL answers.
fn rounded_proposal(weights: [f32; 4]) -> [u32; 4] {
    let max = weights.into_iter().fold(0f32, f32::max);
    if max == 0. {
        return [0; 4];
    }
    let scale = 2f32.powi(-((max.to_bits() >> 23) as i32 - 127));
    let w = weights.map(|v| v * scale);
    let total = ((w[0] + w[1]) + w[2]) + w[3];
    let mut counts = [0; 4];
    let mut remaining = reference::BINS;
    let mut live = weights.iter().filter(|v| **v > 0.).count() as u32;
    for i in 0..4 {
        if weights[i] == 0. {
            continue;
        }
        live -= 1;
        let n = if live == 0 {
            remaining
        } else {
            ((w[i] / total * reference::BINS as f32).round() as u32).clamp(1, remaining - live)
        };
        counts[i] = n;
        remaining -= n;
    }
    counts
}
#[test]
fn fixed_matrix_and_incoming_tiny_probe_and_rounded_bin_windows_are_explicit() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let data = buffer_data(abi);
        eprintln!("{abi:?} diagnostic GPU bytes={}", admitted_gpu_bytes(&data));
    }
    let mut fixed = FixedMessage::default();
    std::fmt::Write::write_str(&mut fixed, "🙂").unwrap();
    for _ in 0..180 {
        std::fmt::Write::write_str(&mut fixed, "汉").unwrap();
    }
    assert_eq!(fixed.len, 511);
    assert!(fixed.truncated);
    let prefix = fixed.bytes;
    std::fmt::Write::write_str(&mut fixed, "later ASCII").unwrap();
    assert_eq!(fixed.bytes, prefix);
    assert!(fixed.text().starts_with("🙂"));
    let cases = fixture();
    assert_eq!(cases.len(), 313);
    assert_eq!(cases[312].kind, 12);
    assert_eq!(cases[312].mu, 0.5);
    assert_eq!(cases[312].eval_mu.to_bits(), 0x00800000);
    assert!(cases[312].eval_mu > 0. && cases[312].eval_mu < 1. / 1048576.);
    for c in &cases[60..300] {
        let atoms = c.atoms();
        let bounds = bin_intervals(atoms);
        let masses = reference::masses(atoms);
        for corner in 0..8 {
            let mut w = [0f32; 4];
            for (index, bit) in [(0, 0), (2, 1), (3, 2)] {
                let window = interval(masses[index]);
                w[index] = window[usize::from(corner & (1 << bit) != 0)] as f32;
            }
            let counts = rounded_proposal(w);
            for i in 0..4 {
                assert!(
                    (bounds[i][0]..=bounds[i][1]).contains(&counts[i]),
                    "{c:?} corner{corner} i{i} counts{counts:?} intervals{bounds:?}"
                );
            }
        }
    }
    // Dense round-nearest boundaries are not assumed exact between f32/f64.
    for n in [
        1u32,
        2,
        127,
        65535,
        reference::BINS / 2,
        reference::BINS - 2,
    ] {
        for step in -8..=8 {
            let p = (f64::from(n) + 0.5 + f64::from(step) * 1e-3) / f64::from(reference::BINS);
            let a = reference::Atoms {
                reflection: [p; 3],
                transmission: [1. - p; 3],
                diffuse_albedo: [0.; 3],
            };
            let range = bin_intervals(a);
            let bins = rounded_proposal([p as f32, 0., 0., (1. - p) as f32]);
            assert!((range[0][0]..=range[0][1]).contains(&bins[0]));
            assert!((range[3][0]..=range[3][1]).contains(&bins[3]));
        }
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
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn write(path: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(path.join(name), bytes).unwrap();
}
fn run_directory() -> PathBuf {
    let label = std::env::var("CELL_THIN_BSDF_RUN").expect("fresh explicit run label, e.g. gpu-01");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    let root = Path::new(ROOT);
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(label);
    std::fs::create_dir(&path).expect("never overwrite original capture");
    path
}
fn buffer_data(abi: TraceAbi) -> Vec<Vec<u8>> {
    let energy = bytemuck::cast_slice::<_, u8>(&coefficients::ENERGY_TABLE).to_vec();
    match abi {
        TraceAbi::Compact4 => vec![vec![0; 288], vec![0; 16], energy],
        TraceAbi::Extended8 => vec![
            vec![0; 288],
            vec![0; 48],
            vec![0; 160],
            vec![0; 480],
            vec![0; 80],
            vec![0; 16],
            energy,
        ],
    }
}
fn admitted_gpu_bytes(data: &[Vec<u8>]) -> usize {
    let total = data
        .iter()
        .try_fold(256usize + STORAGE_BYTES * 2, |a, b| a.checked_add(b.len()))
        .unwrap();
    assert!(
        total <= LIMIT,
        "fixed GPU diagnostic budget {total}>{LIMIT}"
    );
    total
}
fn layout_entry(binding: u32, pixel: u32) -> wgpu::BindGroupLayoutEntry {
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
fn check_rows(cases: &[Case], pixels: &[Pixel], abi: TraceAbi) -> (bool, String) {
    let mut good = true;
    let mut text = String::new();
    for (row, c) in cases.iter().enumerate() {
        let first = pixels[row * 2];
        let sample = pixels[row * 2 + 1];
        let mut pass = true;
        if row >= 300 {
            pass &= sample.count[3] == c.expected_diag;
            if row == 312 {
                pass &= sample.normal[..3] == [4., 4., 0.] && sample.albedo == [0.; 4];
            }
        } else if c.t == 0. {
            // Capture both independent calls' actual raw fields, not a shader
            // "comparison passed" flag. Normal slots differ by documented layout.
            pass &= first.sum.map(f32::to_bits) == sample.sum.map(f32::to_bits);
            pass &= first.catcher.map(f32::to_bits) == sample.catcher.map(f32::to_bits);
            pass &= first.albedo.map(f32::to_bits) == sample.albedo.map(f32::to_bits);
            pass &= first.count == sample.count;
        } else {
            let a = c.atoms();
            for i in 0..3 {
                pass &= coefficient_near(first.sum[i], a.reflection[i]);
                pass &= coefficient_near(first.catcher[i], a.transmission[i]);
                pass &= coefficient_near(first.normal[i], a.diffuse_albedo[i]);
            }
            let bound = bin_intervals(a);
            let masses = reference::masses(a);
            let bins = first.count;
            pass &= bins.iter().sum::<u32>()
                == if masses.iter().any(|v| *v > 0.) {
                    reference::BINS
                } else {
                    0
                };
            for i in 0..4 {
                pass &= (bound[i][0]..=bound[i][1]).contains(&bins[i]);
                pass &= (bins[i] > 0) == (masses[i] > 0.);
                pass &= first.albedo[i].to_bits()
                    == (bins[i] as f32 / reference::BINS as f32).to_bits();
            }
            // Conditional probability-stage checks use the already qualified
            // bins, not their rounded values as an independent physics answer.
            let chosen = reference::select(bins, c.selector);
            pass &= sample.count[2] == chosen.map_or(u32::MAX, |i| i as u32);
            pass &= sample.count[3] == 0;
            let weights = sample.catcher;
            let density = sample.sum[3];
            if let Some(family) = chosen {
                let q = f64::from(bins[family]) / f64::from(reference::BINS);
                match family {
                    0 | 3 => {
                        pass &= sample.count[0] == 1 && sample.count[1] == 1;
                        pass &= coefficient_near(density, q);
                        let atom = if family == 0 {
                            a.reflection
                        } else {
                            a.transmission
                        };
                        for i in 0..3 {
                            pass &= coefficient_near(weights[i], atom[i] / q);
                        }
                        pass &=
                            coefficient_near(sample.sum[0], -(1. - f64::from(c.mu).powi(2)).sqrt());
                        pass &= sample.sum[1] == 0.;
                        pass &= coefficient_near(
                            sample.sum[2],
                            f64::from(c.mu) * if family == 0 { 1. } else { -1. },
                        );
                    }
                    2 => {
                        pass &= sample.count[0] == 0 && sample.count[1] == 0;
                        let mu_i = 0.75f64.sqrt();
                        pass &= coefficient_near(sample.sum[2], mu_i);
                        let length = (sample.sum[..3]
                            .iter()
                            .map(|v| f64::from(*v).powi(2))
                            .sum::<f64>())
                        .sqrt();
                        pass &= (length - 1.).abs() <= 3e-6;
                        pass &= coefficient_near(density, reference::cosine_density(mu_i, q));
                        let d = reference::diffuse_value(
                            f64::from(c.t),
                            f64::from(c.mu),
                            mu_i,
                            c.tint.map(f64::from),
                            f64::from(c.f0),
                        );
                        for i in 0..3 {
                            pass &= coefficient_near(
                                weights[i],
                                d[i] * mu_i / reference::cosine_density(mu_i, q),
                            );
                        }
                    }
                    _ => pass = false,
                }
            } else {
                pass &= sample.sum == [0.; 4]
                    && sample.catcher == [0.; 4]
                    && sample.count[..2] == [0, 0];
            }
            let d = reference::diffuse_value(
                f64::from(c.t),
                f64::from(c.mu),
                0.3,
                c.tint.map(f64::from),
                f64::from(c.f0),
            );
            let qd = f64::from(bins[2]) / f64::from(reference::BINS);
            for i in 0..3 {
                pass &= coefficient_near(sample.albedo[i], d[i]);
            }
            pass &= coefficient_near(sample.albedo[3], reference::cosine_density(0.3, qd));
            text.push_str(&format!("{abi:?} row={row} physical={a:?} bin_intervals={bound:?} actualbins={bins:?} selected={chosen:?}\n"));
        }
        good &= pass;
        text.push_str(&format!("{abi:?} row={row} kind={} expected_diag={} first={first:?} second={sample:?} pass={pass}\n",c.kind,c.expected_diag));
    }
    (good, text)
}
#[test]
#[ignore = "actual GPU function diagnostic; Root schedules exclusive frozen-source window"]
fn standalone_thin_four_family_bsdf_actual_gpu() {
    let path = run_directory();
    let binary = std::env::current_exe().unwrap();
    let before = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    write(
        &path,
        "test-source.rs",
        include_bytes!("pathtrace_thin_bsdf_shader.rs"),
    );
    write(
        &path,
        "reference-source.rs",
        include_bytes!("support/thin_bsdf_reference.rs"),
    );
    write(&path, "helper.wgsl", HELPER);
    write(&path, "scalar.wgsl", SCALAR);
    let cases = fixture();
    let input = inputs(&cases);
    write(
        &path,
        "cases.txt",
        cases
            .iter()
            .enumerate()
            .map(|(i, c)| format!("row={i} {c:?}\n"))
            .collect::<String>(),
    );
    write(&path, "pixel-input.bin", bytemuck::cast_slice(&input));
    write(
        &path,
        "layout.txt",
        "313 cases x2 historical fields80 =50080 bytes/ABI; actual storage stride96, raw storage96 archived independently. Original300grid+12negatives intact; row312 prepared-valid incoming2^-126/minMuHalf/back probes. First positive: R=sum,T=catcher,Dalbedo=normal,bins=count,P=albedo. First t0: legacy sample sum(dir/pdf)/catcher(weight)/count(flags,event4,0)/albedo(eval f/pdf),normal legacy PMF. Second: sample sum(dir/pdf)/catcher(weight)/count(delta,glossy,family,fault),albedo(eval f/pdf),normal(state,sample,eval,injection faults); special312 normal(tiny/below/back/0). Little endian; original source Scalar/BSDF unchanged. Fixed gates3e-6+3e-5; smallpositive5e-5; t0bitwise. No ABI material load/Job/render.\n",
    );
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    write(
        &path,
        "adapter.txt",
        format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
    );
    let mut pass = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let data = buffer_data(abi);
        let total = admitted_gpu_bytes(&data);
        let prefix = format!("{abi:?}");
        write(
            &path,
            &format!("{prefix}-budget.txt"),
            format!(
                "actual bytes={total} limit={LIMIT} storage={slots} rows={CASES} output={OUTPUT_BYTES}\n"
            ),
        );
        let text = source(abi);
        write(&path, &format!("{prefix}-source.wgsl"), &text);
        write(
            &path,
            &format!("{prefix}-source.sha256"),
            hash(text.as_bytes()),
        );
        write(
            &path,
            &format!("{prefix}-production.wgsl"),
            shader_sources_for_abi(abi)[0].1,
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
        let entries: Vec<_> = (0..=slots).map(|b| layout_entry(b, slots)).collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("standalone original opaque + thin helpers"),
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("thin_bsdf_probe"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = [[0u32; 4]; 16];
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
        let buffers: Vec<_> = data
            .iter()
            .enumerate()
            .map(|(i, d)| {
                write(&path, &format!("{prefix}-input-{i}.bin"), d);
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: d,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            })
            .collect();
        let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &storage_wire::pad_fields(
                bytemuck::cast_slice(&input),
                render::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES,
            ),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: STORAGE_BYTES as u64,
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
                    binding: i as u32 + 1,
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
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(&pipeline);
            compute.set_bind_group(0, &group, &[]);
            compute.dispatch_workgroups(CASES as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, STORAGE_BYTES as u64);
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
        let i = pollster::block_on(internal.pop());
        let o = pollster::block_on(oom.pop());
        let v = pollster::block_on(validation.pop());
        let e = errors.lock().unwrap().clone();
        write(
            &path,
            &format!("{prefix}-errors.txt"),
            format!(
                "poll={poll:?} map={mapped:?} validation={} oom={} internal={} uncaptured_count={} first={} truncated={}\n",
                FixedMessage::debug(&v).text(),
                FixedMessage::debug(&o).text(),
                FixedMessage::debug(&i).text(),
                e.count,
                e.first.text(),
                e.first.truncated
            ),
        );
        if !(poll.is_ok() && matches!(mapped, Ok(Ok(())))) {
            write(
                &path,
                "binary-after.sha256",
                hash(&std::fs::read(&binary).unwrap()),
            );
            panic!("map/poll stage saved at {}", path.display());
        }
        let mapping = match readback.slice(..).get_mapped_range() {
            Ok(m) => m,
            Err(error) => {
                write(
                    &path,
                    &format!("{prefix}-range-error.txt"),
                    FixedMessage::debug(&error).text(),
                );
                write(
                    &path,
                    "binary-after.sha256",
                    hash(&std::fs::read(&binary).unwrap()),
                );
                panic!("mapped range stage saved");
            }
        };
        write(&path, &format!("{prefix}-storage96.bin"), &mapping);
        let fields = storage_wire::project_fields(
            &mapping,
            render::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES,
        );
        write(&path, &format!("{prefix}-output.bin"), &fields);
        let pixels: Vec<Pixel> = bytemuck::cast_slice(&fields).to_vec();
        drop(mapping);
        readback.unmap();
        let (numeric, rows) = check_rows(&cases, &pixels, abi);
        verdict += &rows;
        pass &= numeric && i.is_none() && o.is_none() && v.is_none() && e.count == 0;
        write(&path, "partial-verdict.txt", &verdict);
        // Device scope ends before the next ABI, not concurrent allocation.
    }
    let after = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}\npass={pass} binary_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(
        pass,
        "raw capture before numeric asserts: {}",
        path.display()
    );
}
