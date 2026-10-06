#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Integer/reference and digital-net checks on the actual production WGSL.
//! No scene, beauty pixels, PDFs, denoiser or physical mean is exercised here.
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

// Mathematical data read independently from Burley 2020's supplemental
// sobol.cpp (first four dimensions), not extracted from production WGSL.
// https://jcgt.org/published/0009/04/01/suppl.zip
// Archive SHA256: d5e80d69bfce311d7be7451b5f3cf4df9be018a174e80858aa528ebf7807c81a
// Dimension-major CPU layout intentionally differs from the shader's bit-major table.
const DIRECTIONS: [[u32; 32]; 4] = [
    [
        0x80000000, 0x40000000, 0x20000000, 0x10000000, 0x08000000, 0x04000000, 0x02000000,
        0x01000000, 0x00800000, 0x00400000, 0x00200000, 0x00100000, 0x00080000, 0x00040000,
        0x00020000, 0x00010000, 0x00008000, 0x00004000, 0x00002000, 0x00001000, 0x00000800,
        0x00000400, 0x00000200, 0x00000100, 0x00000080, 0x00000040, 0x00000020, 0x00000010,
        0x00000008, 0x00000004, 0x00000002, 0x00000001,
    ],
    [
        0x80000000, 0xc0000000, 0xa0000000, 0xf0000000, 0x88000000, 0xcc000000, 0xaa000000,
        0xff000000, 0x80800000, 0xc0c00000, 0xa0a00000, 0xf0f00000, 0x88880000, 0xcccc0000,
        0xaaaa0000, 0xffff0000, 0x80008000, 0xc000c000, 0xa000a000, 0xf000f000, 0x88008800,
        0xcc00cc00, 0xaa00aa00, 0xff00ff00, 0x80808080, 0xc0c0c0c0, 0xa0a0a0a0, 0xf0f0f0f0,
        0x88888888, 0xcccccccc, 0xaaaaaaaa, 0xffffffff,
    ],
    [
        0x80000000, 0xc0000000, 0x60000000, 0x90000000, 0xe8000000, 0x5c000000, 0x8e000000,
        0xc5000000, 0x68800000, 0x9cc00000, 0xee600000, 0x55900000, 0x80680000, 0xc09c0000,
        0x60ee0000, 0x90550000, 0xe8808000, 0x5cc0c000, 0x8e606000, 0xc5909000, 0x6868e800,
        0x9c9c5c00, 0xeeee8e00, 0x5555c500, 0x8000e880, 0xc0005cc0, 0x60008e60, 0x9000c590,
        0xe8006868, 0x5c009c9c, 0x8e00eeee, 0xc5005555,
    ],
    [
        0x80000000, 0xc0000000, 0x20000000, 0x50000000, 0xf8000000, 0x74000000, 0xa2000000,
        0x93000000, 0xd8800000, 0x25400000, 0x59e00000, 0xe6d00000, 0x78080000, 0xb40c0000,
        0x82020000, 0xc3050000, 0x208f8000, 0x51474000, 0xfbea2000, 0x75d93000, 0xa0858800,
        0x914e5400, 0xdbe79e00, 0x25db6d00, 0x58800080, 0xe54000c0, 0x79e00020, 0xb6d00050,
        0x800800f8, 0xc00c0074, 0x200200a2, 0x50050093,
    ],
];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
struct Case {
    // pixel x/y, sample index, seed
    key: [u32; 4],
    // domain, dimension, profile, unused
    address: [u32; 4],
}
impl Case {
    fn new(key: [u32; 4], domain: u32, dimension: u32, profile: u32) -> Self {
        Self {
            key,
            address: [domain, dimension, profile, 0],
        }
    }
}

// This host address hash is independent of the digital-net implementation.
// Every integer operation explicitly wraps, including boundary addresses.
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^ (x >> 16)
}
fn base(key: [u32; 4], domain: u32) -> u32 {
    let first = mix(key[3] ^ 0x51633e2d);
    let x = mix(first ^ mix(key[0].wrapping_add(0x68bc21eb)));
    let y = mix(x ^ mix(key[1].wrapping_add(0x02e5be93)));
    mix(y ^ mix(domain.wrapping_add(0x967a889b)))
}
fn counter(key: [u32; 4], domain: u32, dimension: u32) -> u32 {
    mix(base(key, domain)
        ^ mix(key[2].wrapping_add(0x9e3779b9))
        ^ mix(dimension.wrapping_add(0x7f4a7c15)))
}

// Independent scalar Rust translation of the author's LK/nested construction.
// We do not invoke or compile the downloaded C++ implementation.
fn nested(value: u32, seed: u32) -> u32 {
    let mut reversed = value.reverse_bits().wrapping_add(seed);
    for multiplier in [0x6c50b47c, 0xb82f1e52, 0xc7afe638, 0x8d22f6e6] {
        reversed ^= reversed.wrapping_mul(multiplier);
    }
    reversed.reverse_bits()
}
fn reference_group(c: Case) -> [u32; 4] {
    let [domain, dimension, profile, _] = c.address;
    let group = dimension / 4;
    if profile == 0 {
        return std::array::from_fn(|lane| counter(c.key, domain, group * 4 + lane as u32));
    }
    let seed = mix(base(c.key, domain) ^ mix(group.wrapping_add(0x7f4a7c15)));
    let index = nested(c.key[2], seed);
    std::array::from_fn(|lane| {
        // Fixed 32-term scalar XOR; production uses a vector loop terminating at
        // the highest bit, so the implementations have different control/layout.
        let mut value = 0;
        for bit in 0..32 {
            if index & (1u32 << bit) != 0 {
                value ^= DIRECTIONS[lane][bit];
            }
        }
        let scramble = seed
            ^ (lane as u32)
                .wrapping_add(seed << 6)
                .wrapping_add(seed >> 2);
        nested(value, scramble)
    })
}
fn unit(bits: u32) -> f32 {
    (bits >> 8) as f32 * (1. / 16_777_216.)
}

// Invert the two bijective hash multiplications to force real counter-profile
// outputs exactly at 0 and u32::MAX. This avoids hoping a finite seed set hits
// either float endpoint and does not patch the production sampling function.
fn inverse_odd(x: u32) -> u32 {
    let mut inverse = x;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u32.wrapping_sub(x.wrapping_mul(inverse)));
    }
    inverse
}
fn unmix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(inverse_odd(0x846ca68b));
    x ^= (x >> 15) ^ (x >> 30);
    x = x.wrapping_mul(inverse_odd(0x7feb352d));
    x ^ (x >> 16)
}
fn endpoint_case(bits: u32) -> Case {
    let pixel = [u32::MAX, 0x80000000];
    let index: u32 = u32::MAX;
    let domain: u32 = 5;
    let dimension: u32 = 519;
    let required_base =
        unmix(bits) ^ mix(index.wrapping_add(0x9e3779b9)) ^ mix(dimension.wrapping_add(0x7f4a7c15));
    let y = unmix(required_base) ^ mix(domain.wrapping_add(0x967a889b));
    let x = unmix(y) ^ mix(pixel[1].wrapping_add(0x02e5be93));
    let first = unmix(x) ^ mix(pixel[0].wrapping_add(0x68bc21eb));
    let seed = unmix(first) ^ 0x51633e2d;
    let c = Case::new([pixel[0], pixel[1], index, seed], domain, dimension, 0);
    assert_eq!(counter(c.key, domain, dimension), bits);
    c
}

const HARNESS: &str = r#"
struct SamplingCase { key:vec4<u32>, address:vec4<u32> }
@group(0) @binding(10) var<storage,read> sampling_cases:array<SamplingCase>;
@group(0) @binding(11) var<storage,read_write> sampling_measurements:array<vec4<u32>>;
@compute @workgroup_size(64) fn measure_sampling(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&sampling_cases) {return;}
    let c=sampling_cases[id.x];let key=SampleKey(c.key.xy,c.key.z,c.key.w);
    let domain=c.address.x;let dimension=c.address.y;let profile=c.address.z;
    let bits=sample_bits(key,domain,dimension,profile);
    let value=sample_1d(key,domain,dimension,profile);
    let alpha_seed=sample_seed(key,domain,dimension);
    let group=sample_group(key,domain,dimension/4u,profile);
    sampling_measurements[id.x*2u]=vec4<u32>(bits,bitcast<u32>(value),alpha_seed,sample_bits(key,domain,dimension,profile));
    sampling_measurements[id.x*2u+1u]=bitcast<vec4<u32>>(group);
}
"#;

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
}
impl Harness {
    fn new() -> Self {
        let (device, queue) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("real GPU adapter");
            println!("sampling adapter: {:?}", adapter.get_info());
            adapter.request_device(&Default::default()).await.unwrap()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production fixed-address sampling"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{HARNESS}", render::pathtrace::shader_sources()[0].1).into(),
            ),
        });
        // Existing production scene bindings are unreachable from this entry.
        // Only two storage buffers are used, without a synthetic scene or uniform.
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("production fixed-address sampling"),
            layout: None,
            module: &shader,
            entry_point: Some("measure_sampling"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            device,
            queue,
            pipeline,
        }
    }
    fn run(&self, cases: &[Case]) -> Vec<[u32; 8]> {
        assert!(!cases.is_empty());
        let input = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sampling addresses"),
                contents: bytemuck::cast_slice(cases),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let size = cases.len() as u64 * 32;
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sampling measurements"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sampling readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((cases.len() as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        receiver.recv().unwrap().unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let result = bytemuck::cast_slice::<u8, [u32; 8]>(&mapped).to_vec();
        drop(mapped);
        readback.unmap();
        result
    }
}

fn check_reference(cases: &[Case], measurements: &[[u32; 8]]) {
    assert_eq!(cases.len(), measurements.len());
    for (&c, actual) in cases.iter().zip(measurements) {
        let expected_group = reference_group(c);
        let lane = c.address[1] as usize % 4;
        let bits = expected_group[lane];
        assert_eq!(actual[0], bits, "integer mismatch for {c:?}");
        assert_eq!(
            actual[1],
            unit(bits).to_bits(),
            "float conversion for {c:?}"
        );
        assert_eq!(
            actual[2],
            counter(c.key, c.address[0], c.address[1]),
            "alpha counter for {c:?}"
        );
        assert_eq!(actual[3], bits, "repeated address for {c:?}");
        for component in 0..4 {
            assert_eq!(
                actual[4 + component],
                unit(expected_group[component]).to_bits(),
                "group lane {component} for {c:?}"
            );
            let value = f32::from_bits(actual[4 + component]);
            assert!(
                value.is_finite() && (0. ..1.).contains(&value),
                "group endpoint for {c:?}: {value}"
            );
        }
        let value = f32::from_bits(actual[1]);
        assert!(
            value.is_finite() && (0. ..1.).contains(&value),
            "scalar endpoint for {c:?}: {value}"
        );
    }
}

fn boundary_cases() -> Vec<Case> {
    let keys = [
        [0, 0, 0],
        [1, 1, 1],
        [u32::MAX, u32::MAX, u32::MAX],
        [u32::MAX, 0, 0x80000000],
        [0, u32::MAX, 0x12345678],
        [3840, 2160, 0xdeadbeef],
    ];
    let mut cases = Vec::new();
    for [x, y, seed] in keys {
        for index in [0, 1, 16, 65535, (1 << 24) - 1, u32::MAX] {
            for domain in [0, 1, 2, 3, 4, 5, u32::MAX] {
                for dimension in 0..520 {
                    for profile in [0, 1] {
                        cases.push(Case::new([x, y, index, seed], domain, dimension, profile));
                    }
                }
            }
        }
    }
    for bits in [0, 255, 0xffffff00, u32::MAX] {
        cases.push(endpoint_case(bits));
    }
    cases
}

fn check_digital_prefixes(h: &Harness) {
    const MAX_PREFIX: usize = 1024;
    let mut cases = Vec::new();
    let keys = [
        [0, 0, 0, 0],
        [u32::MAX, 0x80000000, 0, u32::MAX],
        [3840, 2160, 0, 719],
    ];
    // Later groups repeat the same 4D construction with a new stable group seed.
    let configs: Vec<_> = keys
        .into_iter()
        .flat_map(|k| {
            [0, 4]
                .into_iter()
                .flat_map(move |d| [0, 1, 129].into_iter().map(move |g| (k, d, g)))
        })
        .collect();
    for &(mut key, domain, group) in &configs {
        for index in 0..MAX_PREFIX {
            key[2] = index as u32;
            for lane in 0..4 {
                cases.push(Case::new(key, domain, group * 4 + lane, 1));
            }
        }
    }
    let values = h.run(&cases);
    check_reference(&cases, &values);
    for (configuration, &(key, domain, group)) in configs.iter().enumerate() {
        let offset = configuration * MAX_PREFIX * 4;
        for exponent in 1..=10 {
            let n = 1usize << exponent;
            for lane in 0..4 {
                let mut bins = vec![0u32; n];
                for index in 0..n {
                    let bits = values[offset + index * 4 + lane][0];
                    bins[(bits >> (32 - exponent)) as usize] += 1;
                }
                assert!(
                    bins.iter().all(|count| *count == 1),
                    "1D prefix key={key:?} domain={domain} group={group} lane={lane} 2^{exponent}"
                );
            }
            // First two Sobol dimensions form a (0,m,2) net. Exercise every
            // binary rectangular grid of area 1/N, including nonsquare grids.
            for x_bits in 1..exponent {
                let y_bits = exponent - x_bits;
                let mut cells = vec![0u32; n];
                for index in 0..n {
                    let x = values[offset + index * 4][0] >> (32 - x_bits);
                    let y = values[offset + index * 4 + 1][0] >> (32 - y_bits);
                    cells[(x | (y << x_bits)) as usize] += 1;
                }
                assert!(
                    cells.iter().all(|count| *count == 1),
                    "2D prefix key={key:?} domain={domain} group={group} grid=2^{x_bits}x2^{y_bits}"
                );
            }
        }
    }
    println!(
        "Sobol prefixes: {} configurations, 2^1..2^10, four 1D marginals and all first-pair binary grids",
        configs.len()
    );
}

#[test]
fn production_sampling_matches_independent_integer_reference_and_prefix_nets() {
    let h = Harness::new();
    let cases = boundary_cases();
    let actual = h.run(&cases);
    check_reference(&cases, &actual);
    let endpoint = actual.len() - 4;
    assert_eq!(actual[endpoint][0], 0);
    assert_eq!(f32::from_bits(actual[endpoint][1]), 0.);
    assert_eq!(actual[endpoint + 3][0], u32::MAX);
    assert_eq!(
        f32::from_bits(actual[endpoint + 3][1]),
        1. - 1. / 16_777_216.
    );
    println!(
        "Integer reference: {} addresses, profiles 0/1, dimensions 0..519, domains 0..5/MAX, exact float endpoints 0 and 1-2^-24",
        cases.len()
    );

    // Reorder addresses across a separate dispatch and interleave another
    // domain/index/seed. Existing answers must not depend on invocation history.
    let selected: Vec<_> = (0..cases.len()).step_by(257).take(512).collect();
    let mut interleaved = Vec::new();
    for &index in selected.iter().rev() {
        let original = cases[index];
        let mut foreign = original;
        foreign.address[0] ^= 0xffffffff;
        foreign.address[1] = 519 - foreign.address[1];
        foreign.key[2] = foreign.key[2].wrapping_add(33);
        foreign.key[3] ^= 0x81012ace;
        interleaved.extend_from_slice(&[original, foreign, original]);
    }
    let reordered = h.run(&interleaved);
    check_reference(&interleaved, &reordered);
    for (row, &index) in selected.iter().rev().enumerate() {
        assert_eq!(
            reordered[row * 3],
            actual[index],
            "reordered address {index}"
        );
        assert_eq!(
            reordered[row * 3 + 2],
            actual[index],
            "foreign domain polluted address {index}"
        );
    }
    println!(
        "Address independence: {} originals, reversed and repeated around foreign domains",
        selected.len()
    );
    check_digital_prefixes(&h);
}
