//! Real-device sampling checks against the production shader and prepared buffers.
//! This measures proposals and PDF pairing, not a beauty image or platform parity.
use super::*;
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode,
};
use std::{sync::mpsc, time::Duration};
use wgpu::util::DeviceExt;

const SEEDS: u32 = 8;
const SAMPLES: u32 = 8192;
const ROWS: usize = 3;
const READBACK_TIMEOUT: Duration = Duration::from_secs(30);
const HARNESS: &str = r#"
@group(1) @binding(0) var<storage,read_write> measurements:array<vec4<f32>>;
@compute @workgroup_size(64) fn measure_lights(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=p.state.z {return;}
    var rng=hash(id.x+hash(p.state.w+719u));
    var env_count=0.0;var local_count=0.0;var zero_count=0.0;var invalid=0.0;
    var pair_error=0.0;var area_error=0.0;var max_radiance=0.0;
    let probability=environment_probability();let light=load_light(0u);
    for(var i=0u;i<p.image.x;i++) {
        let sample=sample_light(p.origin.xyz,vec4<f32>(random(&rng),random(&rng),random(&rng),random(&rng)));var paired=0.0;
        if sample.distance>FAR*0.5 {
            env_count+=1.0;
            paired=probability*environment_pdf(sample.direction);
        } else {
            local_count+=1.0;
            if all(sample.radiance==vec3<f32>(0.0)) {zero_count+=1.0;}
            var kind=2u;var normal=safe_normalize(cross(light.p1.xyz,light.p2.xyz));
            var double_sided=false;
            if light.header.x==4u {
                kind=1u;let tri=triangles[light.header.z];let inst=load_instance(light.header.y);
                normal=safe_normalize(vector(inst.normal,cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz)));
                double_sided=load_material(inst.header.y).flags.x!=0u;
            }
            // Synthetic hit tests the PDF even when Mask/Blend rejects radiance.
            let hit=Hit(sample.distance,vec2<f32>(0.0),light.header.z,light.header.y,0u,kind);
            paired=emissive_pdf(hit,point_ray(p.origin.xyz,sample.direction,0u));
            var cosine=dot(normal,-sample.direction);if double_sided {cosine=abs(cosine);}
            // Single emitter: full geometric area, independent of texture/coverage.
            let expected=(1.0-probability)*sample.distance*sample.distance/(light.emission.w*cosine);
            area_error=max(area_error,abs(sample.pdf-expected)/max(expected,1e-20));
        }
        pair_error=max(pair_error,abs(sample.pdf-paired)/max(sample.pdf,1e-20));
        if !(sample.pdf>0.0 && sample.pdf<1e20) || !all(sample.radiance>=vec3<f32>(0.0)) || !all(sample.radiance<vec3<f32>(1e20)) {invalid+=1.0;}
        max_radiance=max(max_radiance,max(max(sample.radiance.x,sample.radiance.y),sample.radiance.z));
    }
    var probe=0.0;
    if light.header.x==4u {
        let tri=triangles[light.header.z];let inst=load_instance(light.header.y);let m=load_material(inst.header.y);
        // The sparse emitter has a real bright texel near UV(1.5/64,1.5/64).
        probe=luminance(m.emission.xyz*texture_sample(m.maps[3],tri,vec2<f32>(1.5/64.0),TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false)).xyz);
    }
    measurements[id.x*3u]=vec4<f32>(env_count,local_count,zero_count,invalid);
    measurements[id.x*3u+1u]=vec4<f32>(pair_error,area_error,probability,max_radiance);
    measurements[id.x*3u+2u]=vec4<f32>(probe,f32(p.state.y),f32(p.record_offsets.w),f32(p.env.w));
}
"#;

fn input() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "PDF triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: None,
                tangents: None,
                colors: None,
                joints: None,
                weights: None,
                texcoords: vec![
                    vec![[0., 0.], [1., 0.], [0., 1.]],
                    vec![[0., 0.5], [1., 0.5], [0.5, 0.5]],
                ],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        environment: TraceEnvironment {
            width: 4,
            height: 2,
            pixels: vec![
                [0.01; 3],
                [0.1, 0.2, 0.3],
                [8., 2., 1.],
                [0.1; 3],
                [0.3; 3],
                [0.1; 3],
                [0.2; 3],
                [0.01; 3],
            ],
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    }
}

fn binding(uv_set: u8, transformed: bool) -> TraceTextureBinding {
    TraceTextureBinding {
        texture: 0,
        uv_set,
        transform: TextureTransform {
            offset: [if transformed { 0.125 } else { 0. }, 0.],
            scale: [if transformed { 0.5 } else { 1. }, 1.],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::ClampToEdge,
            wrap_v: WrapMode::ClampToEdge,
            min: FilterMode::Nearest,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}

fn textured_emitter(mode: &str) -> TraceScene {
    let mut s = input();
    s.textures.push(TraceTexture::Authored {
        mips: vec![DecodedTextureMip {
            width: 2,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                64, 32, 16, 64, 255, 128, 64, 192,
            ]),
        }],
    });
    let m = &mut s.materials[0];
    m.emissive = [4.; 3];
    m.maps[0] = Some(binding(1, true));
    m.maps[3] = Some(binding(1, true));
    m.alpha_cutoff = (mode == "Mask").then_some(0.5);
    m.alpha_blend = mode == "Blend";
    m.double_sided = mode == "doubleSide";
    s
}

type MapResult = Result<(), wgpu::BufferAsyncError>;

fn readback_completion(sender: mpsc::Sender<MapResult>) -> impl FnOnce(MapResult) {
    move |result| {
        // 超时退出后回调仍可能到达；接收端已关闭不应引发二次 panic。
        let _ = sender.send(result);
    }
}

fn finish_readback(
    poll_result: Result<(), String>,
    receiver: mpsc::Receiver<MapResult>,
) -> Result<(), String> {
    poll_result?;
    // Wait 已驱动映射回调；缺回执直接报错，避免再做无界 recv。
    receiver
        .try_recv()
        .map_err(|error| format!("light readback callback after poll: {error}"))?
        .map_err(|error| format!("light readback mapping: {error}"))
}

#[test]
fn readback_poll_failure_preserves_error_and_allows_late_callback() {
    let (sender, receiver) = mpsc::channel();
    let completion = readback_completion(sender);
    let error = "light readback poll: injected timeout".to_owned();
    assert_eq!(finish_readback(Err(error.clone()), receiver), Err(error));
    completion(Ok(()));
}

#[test]
fn readback_completion_requires_a_successful_mapping() {
    let (sender, receiver) = mpsc::channel();
    readback_completion(sender)(Ok(()));
    assert_eq!(finish_readback(Ok(()), receiver), Ok(()));

    let (sender, receiver) = mpsc::channel();
    readback_completion(sender)(Err(wgpu::BufferAsyncError));
    let error = finish_readback(Ok(()), receiver).unwrap_err();
    assert!(error.starts_with("light readback mapping:"), "{error}");

    let (sender, receiver) = mpsc::channel();
    let error = finish_readback(Ok(()), receiver).unwrap_err();
    assert!(
        error.starts_with("light readback callback after poll:"),
        "{error}"
    );
    readback_completion(sender)(Err(wgpu::BufferAsyncError));
}

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    adapter_info: wgpu::AdapterInfo,
}
impl Harness {
    fn new() -> Self {
        let (device, queue, adapter_info) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("real GPU adapter");
            let adapter_info = adapter.get_info();
            println!("light proposals adapter: {adapter_info:?}");
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            (device, queue, adapter_info)
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production light PDF harness"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{HARNESS}", crate::pathtrace::shader_sources()[0].1).into(),
            ),
        });
        // The production pixels binding is unreachable from this entry, so only
        // triangles/records/texels plus measurements consume the four storage slots.
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("production light PDF harness"),
            layout: None,
            module: &shader,
            entry_point: Some("measure_lights"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            device,
            queue,
            pipeline,
            adapter_info,
        }
    }

    fn run(
        &self,
        scene: &PreparedScene,
        scale: f32,
        rotation: f32,
        back: bool,
        seed: u32,
    ) -> Result<Vec<[f32; 4]>, String> {
        // Sixteen actual vec4 ABI blocks; no synthetic record/material/texel table.
        let mut parameters = [[0u32; 4]; 16];
        parameters[0] = [0., 0., if back { -2f32 } else { 2f32 }, 0.].map(f32::to_bits);
        parameters[4] = [SAMPLES, 0, 0, 0];
        parameters[6] = [
            0,
            scene.tlas_root,
            scene.lights.len() as u32,
            scene.instances.len() as u32,
        ];
        parameters[7] = [
            scene.env_offset,
            scene.env_width,
            scene.env_height,
            scene.env_offset + scene.env_width * scene.env_height,
        ];
        parameters[8] = [
            rotation.cos(),
            rotation.sin(),
            scene.env_intensity * scale,
            0.,
        ]
        .map(f32::to_bits);
        let prefix = scene
            .lights
            .iter()
            .position(|l| l.meta[0] == 4)
            .unwrap_or(scene.lights.len()) as u32;
        parameters[9] = [0, prefix, SEEDS, seed];
        parameters[10] = scene.record_offsets;
        parameters[14] = [scene.light_power[0], scene.light_power[1], scale, 0.].map(f32::to_bits);
        assert_eq!(std::mem::size_of_val(&parameters), 256);
        let make = |label, contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let uniform = make(
            "real parameters",
            bytemuck::cast_slice(&parameters),
            wgpu::BufferUsages::UNIFORM,
        );
        let triangles = make(
            "real triangles",
            bytemuck::cast_slice(&scene.triangles),
            wgpu::BufferUsages::STORAGE,
        );
        let records = make(
            "real packed records",
            bytemuck::cast_slice(&scene.records),
            wgpu::BufferUsages::STORAGE,
        );
        let texels = make(
            "real texture/HDR/LUT texels",
            bytemuck::cast_slice(&scene.texels),
            wgpu::BufferUsages::STORAGE,
        );
        let size = SEEDS as u64 * ROWS as u64 * 16;
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light measurements"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group0 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: triangles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: records.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: texels.as_entire_binding(),
                },
            ],
        });
        let group1 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: output.as_entire_binding(),
            }],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group0, &[]);
            pass.set_bind_group(1, &group1, &[]);
            pass.dispatch_workgroups(SEEDS.div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
        let submission = self.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, readback_completion(sender));
        let poll_result = self
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(READBACK_TIMEOUT),
            })
            .map(|_| ())
            .map_err(|error| format!("light readback poll ({READBACK_TIMEOUT:?}): {error}"));
        finish_readback(poll_result, receiver)?;
        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| format!("light readback mapped range: {error}"))?;
        let values = bytemuck::cast_slice::<u8, [f32; 4]>(&mapped).to_vec();
        drop(mapped);
        readback.unmap();
        Ok(values)
    }
}

fn check(
    h: &Harness,
    label: &str,
    scene: &PreparedScene,
    scale: f32,
    rotation: f32,
    back: bool,
    seed: u32,
) -> Vec<[f32; 4]> {
    let values = h
        .run(scene, scale, rotation, back, seed)
        .unwrap_or_else(|error| {
            panic!(
                "{label}: adapter={:?} scale={scale} rotation={rotation} back={back} seed={seed}: {error}",
                h.adapter_info
            )
        });
    let expected = if scale == 0. || scene.env_intensity == 0. {
        0f64
    } else {
        let env = scene.light_power[0] as f64 * scale as f64;
        (env / (env + scene.light_power[1] as f64).max(1e-30)).clamp(0.02, 0.98)
    };
    let mut env_count = 0.;
    let mut zero_count = 0.;
    let mut pair = 0f32;
    let mut area = 0f32;
    for rows in values.chunks_exact(ROWS) {
        assert_eq!(rows[0][0] + rows[0][1], SAMPLES as f32, "{label}");
        assert_eq!(rows[0][3], 0., "{label}: invalid sample");
        assert!(
            (rows[1][2] as f64 - expected).abs() < 2e-6,
            "{label}: probability {:?} expected {expected}",
            rows[1]
        );
        assert!(
            rows[1][0] < 3e-4,
            "{label}: sample/hit PDF mismatch {:?}",
            rows[1]
        );
        assert!(
            rows[1][1] < 3e-5,
            "{label}: coverage entered PDF {:?}",
            rows[1]
        );
        assert_eq!(rows[2][2], scene.record_offsets[3] as f32);
        assert_eq!(
            rows[2][3],
            (scene.env_offset + scene.env_width * scene.env_height) as f32
        );
        env_count += rows[0][0] as f64;
        zero_count += rows[0][2] as f64;
        pair = pair.max(rows[1][0]);
        area = area.max(rows[1][1]);
    }
    let n = (SEEDS * SAMPLES) as f64;
    let observed = env_count / n;
    // Six binomial standard errors plus one count: fixed seeds, bounded failure rate.
    let tolerance = 6. * (expected * (1. - expected) / n).sqrt() + 1. / n;
    assert!(
        (observed - expected).abs() <= tolerance,
        "{label}: frequency {observed} expected {expected} tolerance {tolerance}"
    );
    println!(
        "{label}: scale={scale} rotation={rotation} p_env={expected:.6} frequency={observed:.6} CI6sigma={tolerance:.6} pair_max={pair:.3e} area_max={area:.3e} zero_emit={zero_count}"
    );
    values
}

#[test]
fn production_light_pdf_pairing_runtime_power_and_sparse_emitter_floor() {
    let h = Harness::new();
    let mut rectangle = input();
    rectangle.lights.push(TraceLight::Rectangle {
        corner: [-1., -1., 0.],
        u: [2., 0., 0.],
        v: [0., 2., 0.],
        radiance: [3.; 3],
    });
    let prepared = prepare(&rectangle).unwrap();
    assert_eq!(prepared.lights.len(), 1);
    assert_eq!(prepared.lights[0].meta[0], 3);
    assert!(prepared.env_offset > 0 || prepared.record_offsets[3] > 0);
    // This fixture has radius²=2, eight equal-solid-angle HDR cells and
    // a 4-unit² rectangle emitting radiance 3: independently check CPU units.
    let pi = std::f64::consts::PI;
    let env_power = rectangle
        .environment
        .pixels
        .iter()
        .map(|rgb| {
            (rgb[0] as f64 * 0.2126 + rgb[1] as f64 * 0.7152 + rgb[2] as f64 * 0.0722) * (pi / 2.)
        })
        .sum::<f64>()
        * (2. * pi);
    let local_power = pi * 4. * 3.;
    assert!((prepared.light_power[0] as f64 - env_power / (env_power + local_power)).abs() < 1e-6);
    for (i, scale) in [0., 0.01, 1., 100.].into_iter().enumerate() {
        for rotation in [0., 1.17] {
            let values = check(
                &h,
                "rectangle+HDR",
                &prepared,
                scale,
                rotation,
                false,
                i as u32,
            );
            if scale == 0.01 || scale == 100. {
                let floor = if scale == 0.01 { 0.02 } else { 0.98 };
                assert!(
                    (values[1][2] - floor).abs() < 1e-6,
                    "rectangle must exercise both categorical floors"
                );
            }
        }
    }
    for (i, mode) in ["Opaque", "Mask", "Blend", "doubleSide"]
        .into_iter()
        .enumerate()
    {
        let prepared = prepare(&textured_emitter(mode)).unwrap();
        assert_eq!(prepared.lights.len(), 1);
        assert_eq!(prepared.lights[0].meta[0], 4);
        assert!(
            prepared.env_offset > 0,
            "HDR must follow actual texture data"
        );
        for (j, scale) in [0., 0.01, 1., 100.].into_iter().enumerate() {
            let values = check(
                &h,
                mode,
                &prepared,
                scale,
                1.17,
                mode == "doubleSide",
                (i * 4 + j) as u32,
            );
            if mode == "Mask" {
                let zero: f32 = values.chunks_exact(ROWS).map(|r| r[0][2]).sum();
                let local: f32 = values.chunks_exact(ROWS).map(|r| r[0][1]).sum();
                assert!(
                    zero > 0. && zero < local,
                    "Mask must exercise accepted and rejected samples"
                );
            }
        }
    }
    let mut sparse = input();
    let mut pixels = vec![0u8; 64 * 64 * 4];
    pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    pixels[(64 + 1) * 4..(64 + 1) * 4 + 3].fill(255);
    sparse.textures.push(TraceTexture::Authored {
        mips: vec![DecodedTextureMip {
            width: 64,
            height: 64,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(pixels),
        }],
    });
    sparse.materials[0].emissive = [20.; 3];
    sparse.materials[0].maps[3] = Some(binding(0, false));
    let prepared = prepare(&sparse).unwrap();
    assert_eq!(
        prepared.light_power[1], 0.,
        "all sixteen estimator samples must miss sparse emission"
    );
    let values = check(&h, "sparse-emitter+HDR", &prepared, 100., 1.17, false, 91);
    for rows in values.chunks_exact(ROWS) {
        assert!((rows[1][2] - 0.98).abs() < 1e-6);
        assert!(
            rows[2][0] > 19.9,
            "production UV sampler must find real emission missed by CPU strata"
        );
        assert_eq!(
            rows[2][1], 0.,
            "emissive prefix must use real prepared layout"
        );
    }
}
