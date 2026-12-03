//! Standalone Optical/MIS diagnostics. Never installs a positive author scene.
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
const STORAGE_STRIDE: usize = crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::*;
#[path = "thin_optical_reference.rs"]
mod reference;
const COUNT: usize = 16;
const ROOT: &str = "/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/optical-paths";
const LIMIT: usize = 512 * 1024;
const HARNESS: &str = r#"
fn optical_bit(condition:bool,bit:u32)->u32 {return select(0u,1u<<bit,condition);}
fn optical_anchor(ray:Ray,first:Hit,depth:u32)->ThinMisAnchor {
    var absent=thin_empty_anchor();absent.position=ray.origin;absent.depth=depth;
    if first.kind!=1u {absent.failure_mask=THIN_PATH_INPUT;return absent;}
    // Explicit diagnostic preceding continuous frame. Material properties are
    // real resolved sheet values; its normal/frame faces this connection ray.
    var s=surface(first,ray);s.position=ray.origin;s.normal=-s.normal;s.geometric=-s.geometric;
    s.roughness=0.0;s.metallic=0.0;
    let state=prepare_bsdf(s,ray.direction,true,true);
    let pdf=evaluate_prepared_bsdf(s,state,ray.direction,ray.direction,true,true).pdf;
    var anchor=thin_empty_anchor();anchor.position=ray.origin;anchor.depth=depth;
    if pdf==0.0 {return anchor;}
    let checked=thin_positive_log2(pdf);
    if checked.valid==0u {anchor.failure_mask=THIN_PATH_INPUT;return anchor;}
    anchor.base_log2_pdf=checked.value;anchor.continuous=1u;
    return anchor;
}
@compute @workgroup_size(1) fn optical_probe() {
    let row=pixels[0];let case_kind=row.count.x;let maximum=row.sum.w;
    let m=row.count.y;let d=row.count.z;
    let ray=point_ray(row.sum.xyz,row.catcher.xyz,137u);
    let first=trace_scene(ray,maximum,true);
    var anchor=optical_anchor(ray,first,d);
    var shadow=thin_optical_shadow(ray,maximum,d,m);
    var pl=environment_probability()*environment_pdf(ray.direction);
    var a:Pixel;var b:Pixel;
    if case_kind==0u || case_kind==1u {
        let endpoint=trace_scene_interval(ray,FAR,true,RayInterval(maximum,NONE,NONE,0.0));
        pl=thin_anchor_emissive_pdf(anchor,endpoint,ray);
        // Query a real endpoint from a later ray, then restore the anchor measure.
        let later=point_ray(ray.origin+first.distance*ray.direction,ray.direction,137u);
        let later_hit=trace_scene_interval(later,FAR,true,RayInterval(maximum-first.distance,NONE,NONE,0.0));
        b.sum=vec4<f32>(thin_anchor_emissive_pdf(anchor,later_hit,later),emissive_pdf(later_hit,later),later_hit.distance,pl);
        b.count.x=optical_bit(endpoint.kind==2u && later_hit.kind==2u,0u);
    }
    if case_kind==10u {
        let before_last=thin_optical_shadow(ray,row.albedo.x,d,m);
        b.catcher=vec4<f32>(before_last.transmittance.x,f32(before_last.sheet_count),f32(before_last.failure_mask),f32(before_last.blocked));
        b.count.x=optical_bit(before_last.sheet_count==32u && before_last.failure_mask==0u && all(before_last.transmittance==vec3<f32>(1.0)),0u);
    }
    if case_kind==11u {
        let other=point_ray(ray.origin+vec3<f32>(2.0,0.0,0.0),ray.direction,137u);
        let zero=thin_optical_shadow(other,maximum,d,m);
        b.catcher=vec4<f32>(f32(zero.blocked),f32(zero.failure_mask),f32(zero.sheet_count),f32(zero.depth_truncated));
        b.albedo=vec4<f32>(zero.transmittance,0.0);
        let infinite=thin_optical_shadow(point_ray(ray.origin+vec3<f32>(4.0,0.0,0.0),ray.direction,137u),maximum,d,m);
        b.normal=vec4<f32>(infinite.transmittance.x,f32(infinite.sheet_count),f32(infinite.failure_mask),f32(infinite.q_support));
        b.count.x=optical_bit(zero.blocked==1u && zero.failure_mask==0u && zero.sheet_count==2u && all(zero.transmittance==vec3<f32>(0.0)),0u)
            |optical_bit(infinite.blocked==1u && infinite.failure_mask==0u && infinite.sheet_count==1u && infinite.q_support==0u && all(infinite.transmittance==vec3<f32>(0.0)),1u);
    }
    if case_kind==12u {
        anchor.sheet_count=31u;anchor.log2_q_chain=-744.0;
        shadow=ThinOpticalShadow(vec3<f32>(1.0),0.0,0u,1u,0u,0u,1u,0u,0.0);
        let sub=thin_positive_log2(bitcast<f32>(1u));
        let zero=thin_mis_weights(anchor,0.0,0u,shadow,m);
        let bad=thin_mis_weights(anchor,-1.0,0u,shadow,m);
        let nan=thin_mis_weights(anchor,bitcast<f32>(0x7fc00000u),0u,shadow,m);
        b.sum=vec4<f32>(sub.value,zero.weights,bad.weights.x);
        b.catcher=vec4<f32>(f32(sub.valid),f32(bad.failure_mask),f32(nan.failure_mask),0.0);
        b.count.x=optical_bit(sub.valid==1u && sub.value==-149.0,0u)
            |optical_bit(all(zero.weights==vec2<f32>(0.0,1.0)) && zero.failure_mask==0u,1u)
            |optical_bit(bad.failure_mask==THIN_PATH_INPUT,2u)|optical_bit(nan.failure_mask==THIN_PATH_INPUT,3u);
    }
    if case_kind==13u {
        var checks=0u;
        for(var j=0u;j<3u;j++) {
            let light=load_light(j);var before=0.0;
            if j>0u {before=bitcast<f32>(load_light(j-1u).header.w);}
            let select_u=0.5*(before+bitcast<f32>(light.header.w));
            let sampled=sample_light(anchor.position,vec4<f32>(0.5,select_u,0.375,0.625));
            let weights=thin_mis_weights(anchor,sampled.pdf,sampled.delta,shadow,m);
            var expected_direction=-safe_normalize(light.p1.xyz);
            if light.header.x==0u || light.header.x==2u {expected_direction=safe_normalize(light.p0.xyz-anchor.position);}
            checks|=optical_bit(all(abs(sampled.direction-expected_direction)<vec3<f32>(0.000001)) && sampled.pdf>0.0 && sampled.distance>0.0 && abs(length(sampled.direction)-1.0)<0.000001 && any(sampled.radiance>vec3<f32>(0.0)) && sampled.delta==1u && weights.failure_mask==0u && all(weights.weights==vec2<f32>(1.0,0.0)),j);
            if j==0u {b.sum.x=sampled.pdf;b.albedo=vec4<f32>(sampled.direction,sampled.distance);}
            else if j==1u {b.sum.y=sampled.pdf;b.normal=vec4<f32>(sampled.direction,sampled.distance);}
            else {b.sum.z=sampled.pdf;b.sum.w=sampled.direction.z;}
        }
        b.catcher=vec4<f32>(f32(load_light(0u).header.x),f32(load_light(1u).header.x),f32(load_light(2u).header.x),0.0);
        b.count.x=checks;
    }
    if case_kind==14u {
        let s=surface(first,ray);var rough=s;rough.position=ray.origin;rough.normal=-s.normal;rough.geometric=-s.geometric;rough.roughness=0.6;
        let state=prepare_bsdf(rough,ray.direction,true,true);
        let choices=vec3<f32>(0.5*state.probability.x,state.probability.x+0.5*state.probability.y,
            state.probability.x+state.probability.y+0.5*state.probability.z);
        var checks=0u;var diffuse_anchor=thin_empty_anchor();
        for(var j=0u;j<3u;j++) {
            let sample=sample_prepared_bsdf(rough,state,ray.direction,true,true,choices[j],vec2<f32>(0.05,0.125));
            let full=evaluate_prepared_bsdf(rough,state,ray.direction,sample.direction,true,true).pdf;
            let made=thin_anchor_after_sample(thin_empty_anchor(),ray.origin,0u,ThinBsdfSample(sample,THIN_BSDF_OPAQUE_EVENT,0u));
            checks|=optical_bit(!sample.delta && sample.pdf>0.0 && made.continuous==1u && made.failure_mask==0u
                && abs(made.base_log2_pdf-thin_positive_log2(full).value)<0.00001, j);
            b.sum[j]=sample.pdf;
            if j==2u {diffuse_anchor=made;}
        }
        let opaque=prepare_thin_bsdf(s,-ray.direction,0.0,1.5,true,true);
        let mirror=sample_prepared_thin_bsdf(s,opaque,-ray.direction,0u,vec2<f32>(0.05,0.125));
        let cleared=thin_anchor_after_sample(diffuse_anchor,ray.origin,1u,mirror);
        let emitter=thin_bsdf_endpoint_weight(cleared,pl,m);
        checks|=optical_bit(mirror.sample.delta && cleared.continuous==0u && emitter.value==1.0 && emitter.failure_mask==0u,3u);
        let connection_pdf=evaluate_prepared_bsdf(rough,state,ray.direction,ray.direction,true,true).pdf;
        diffuse_anchor.base_log2_pdf=thin_positive_log2(connection_pdf).value;
        let mat=load_material(load_instance(first.instance).header.y);
        let prepared=prepare_thin_bsdf(s,-ray.direction,mat.extension_factors.x,mat.specular_color.w,true,true);
        let straight=sample_prepared_thin_bsdf(s,prepared,-ray.direction,16777215u,vec2<f32>(0.05,0.125));
        let kept=thin_anchor_after_sample(diffuse_anchor,ray.origin,1u,straight);
        let endpoint=thin_bsdf_endpoint_weight(kept,pl,m);
        checks|=optical_bit(straight.family==3u && all(kept.position==diffuse_anchor.position) && kept.depth==diffuse_anchor.depth
            && kept.continuous==1u && kept.sheet_count==1u && kept.failure_mask==0u,4u);
        b.sum.w=kept.base_log2_pdf;b.catcher=vec4<f32>(emitter.value,endpoint.value,kept.log2_q_chain,straight.sample.pdf);
        b.albedo=vec4<f32>(diffuse_anchor.base_log2_pdf,f32(cleared.continuous),f32(kept.depth),f32(kept.sheet_count));
        b.count.x=checks;b.count.z=straight.family;b.count.w=straight.fault_mask;
    }
    if case_kind==15u {
        let edge=thin_optical_shadow(point_ray(ray.origin+vec3<f32>(2.25,0.25,0.0),ray.direction,137u),maximum,d,m);
        let vertex=thin_optical_shadow(point_ray(ray.origin+vec3<f32>(4.75,-0.25,0.0),ray.direction,137u),maximum,d,m);
        let one=thin_optical_shadow(point_ray(ray.origin+vec3<f32>(6.0,0.0,0.0),ray.direction,137u),maximum,d,m);
        let two=thin_optical_shadow(point_ray(ray.origin+vec3<f32>(8.0,0.0,0.0),ray.direction,137u),maximum,d,m);
        b.catcher=vec4<f32>(f32(edge.failure_mask),f32(vertex.failure_mask),f32(one.failure_mask),f32(two.failure_mask));
        b.albedo=vec4<f32>(f32(one.sheet_count),f32(two.sheet_count),one.transmittance.x,two.transmittance.x);
        b.count.x=optical_bit(shadow.failure_mask==THIN_PATH_COINCIDENT,0u)
            |optical_bit(edge.failure_mask==THIN_PATH_COINCIDENT,1u)|optical_bit(vertex.failure_mask==THIN_PATH_COINCIDENT,2u)
            |optical_bit(one.failure_mask==0u && one.sheet_count==2u,3u)|optical_bit(two.failure_mask==0u && two.sheet_count==2u,4u);
    }
    let pair=thin_mis_weights(anchor,pl,0u,shadow,m);
    a.sum=vec4<f32>(shadow.transmittance,shadow.log2_q_chain);
    a.count=vec4<u32>(shadow.sheet_count,shadow.bsdf_reachable,shadow.depth_truncated,shadow.failure_mask);
    a.catcher=vec4<f32>(pair.weights,f32(shadow.blocked),f32(shadow.q_support));
    a.albedo=vec4<f32>(pl,anchor.base_log2_pdf,pair.weights.x+pair.weights.y,shadow.minimum_cursor);
    a.normal=vec4<f32>(f32(pair.failure_mask),anchor.log2_q_chain,f32(anchor.sheet_count),0.0);
    b.count.y=row.count.w;
    pixels[0]=a;pixels[1]=b;
}
"#;
fn source(abi: TraceAbi) -> String {
    format!(
        "{}\n{HARNESS}",
        crate::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
#[derive(Clone, Copy)]
struct Sheet {
    x: f64,
    z: f64,
    active: bool,
    t: f32,
    eta: f64,
    tint: [f32; 3],
    mask: bool,
    quad: bool,
}
fn sheet(z: f64) -> Sheet {
    Sheet {
        x: 0.,
        z,
        active: true,
        t: 0.5,
        eta: 1.5,
        tint: [0.8, 0.6, 0.4],
        mask: false,
        quad: false,
    }
}
struct Case {
    index: usize,
    scene: PreparedScene,
    source_sheets: Vec<Sheet>,
    ray: [f32; 3],
    maximum: f32,
    maximum32: f32,
    m: u32,
    d: u32,
    mask: u32,
}
fn cases() -> Vec<Case> {
    (0..COUNT)
        .map(|index| {
            let n = match index {
                1 | 4 | 5 => 2,
                3 => 31,
                10 => 33,
                11 => 4,
                15 => 2,
                _ => 1,
            };
            let mut defs: Vec<_> = (1..=n).rev().map(|z| sheet(z as f64)).collect();
            if index == 1 {
                defs[1].t = 0.25;
                defs[1].tint = [0.6, 0.4, 0.2];
            }
            if index == 3 || index == 10 {
                for s in &mut defs {
                    s.t = 1.;
                    s.eta = 1.;
                    s.tint = [1.; 3];
                }
            }
            if index == 4 {
                defs[1].active = false;
            }
            if index == 5 {
                defs[1].active = false;
                defs[1].mask = true;
            }
            if index == 11 {
                for s in &mut defs {
                    s.t = 1. / 65536.;
                    s.eta = 1.;
                    s.tint = [1. / 65536.; 3];
                }
                for (z, tint) in [(4., [1., 0., 0.]), (3., [0., 1., 0.]), (2., [1e-30; 3])] {
                    defs.push(Sheet {
                        x: 2.,
                        z,
                        t: 1.,
                        eta: 1.,
                        tint,
                        ..sheet(z)
                    });
                }
            }
            if index == 11 {
                defs.push(Sheet {
                    x: 4.,
                    z: 4.,
                    t: 1.,
                    eta: 0.,
                    tint: [1.; 3],
                    ..sheet(4.)
                });
            }
            if index == 12 {
                defs[0].t = 1.;
                defs[0].eta = 1.;
                defs[0].tint = [1.; 3];
            }
            if index == 15 {
                defs.clear();
                let perfect = |x, z, quad| Sheet {
                    x,
                    z,
                    t: 1.,
                    eta: 1.,
                    tint: [1.; 3],
                    quad,
                    ..sheet(z)
                };
                defs.extend([
                    perfect(0., 1., false),
                    perfect(0., 1., false),
                    perfect(2., 1., true),
                    perfect(4., 1., true),
                    perfect(6., 1., false),
                    perfect(6., 1. - 2f64.powi(-23), false),
                    perfect(8., 1., false),
                    perfect(8., 1. - 2f64.powi(-22), false),
                ]);
            }
            let geometry = |quad| DecodedPrimitive {
                positions: if quad {
                    vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]]
                } else {
                    vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
                },
                indices: if quad {
                    vec![0, 1, 2, 1, 3, 2]
                } else {
                    vec![0, 1, 2]
                },
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![if quad {
                    vec![[0., 0.], [1., 0.], [0., 1.], [1., 1.]]
                } else {
                    vec![[0., 0.], [1., 0.], [0., 1.]]
                }],
                joints: None,
                weights: None,
            };
            let mut input = TraceScene {
                meshes: vec![
                    TraceMesh {
                        name: "unit plane".into(),
                        geometry: geometry(false),
                    },
                    TraceMesh {
                        name: "unit quad".into(),
                        geometry: geometry(true),
                    },
                ],
                ..Default::default()
            };
            input.environment = TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![if index == 0 || index == 1 || index == 6 || index == 13 {
                    [0.; 3]
                } else {
                    [1.; 3]
                }],
                intensity: 1.,
                rotation: 0.,
            };
            for (material, s) in defs.iter().enumerate() {
                let mut m = TraceMaterial {
                    base_color: [s.tint[0], s.tint[1], s.tint[2], 1.],
                    roughness: 0.,
                    metallic: 0.,
                    double_sided: true,
                    extensions: PbrExtensions {
                        ior: s.eta,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                if s.mask {
                    input.textures.push(TraceTexture::Authored {
                        mips: vec![DecodedTextureMip {
                            width: 1,
                            height: 1,
                            pixels: TexturePixels::Rgba8Unorm(vec![255, 255, 255, 0]),
                        }],
                    });
                    m.alpha_cutoff = Some(0.5);
                    m.maps[0] = Some(TraceTextureBinding {
                        texture: 0,
                        uv_set: 0,
                        transform: TextureTransform {
                            offset: [0.; 2],
                            scale: [1.; 2],
                            rotation: 0.,
                        },
                        sampler: Sampler {
                            wrap_u: WrapMode::Repeat,
                            wrap_v: WrapMode::Repeat,
                            min: FilterMode::Nearest,
                            mag: FilterMode::Nearest,
                            mip: None,
                        },
                    });
                }
                input.materials.push(m);
                let mut world = IDENTITY;
                world[3][0] = s.x;
                world[3][2] = s.z;
                input.instances.push(TraceInstance {
                    mesh: usize::from(s.quad),
                    material,
                    world,
                });
            }
            if index == 0 || index == 1 {
                input.lights.push(TraceLight::Rectangle {
                    corner: [0., 0., 0.],
                    u: [1., 0., 0.],
                    v: [0., 1., 0.],
                    radiance: [1.; 3],
                });
            }
            if index == 6 {
                input.lights.push(TraceLight::Rectangle {
                    corner: [0., 0., 0.5],
                    u: [1., 0., 0.],
                    v: [0., 1., 0.],
                    radiance: [1.; 3],
                });
            }
            if index == 13 {
                input.lights = vec![
                    TraceLight::Point {
                        position: [1., 1., 2.],
                        intensity: [1.; 3],
                        range: None,
                    },
                    TraceLight::Spot {
                        position: [0.25, 0.25, 4.],
                        direction: [0., 0., -1.],
                        intensity: [1.; 3],
                        range: None,
                        inner_angle: 0.2,
                        outer_angle: 0.4,
                    },
                    TraceLight::Directional {
                        direction: [0., 0., -1.],
                        radiance: [1.; 3],
                    },
                ];
            }
            let scene = prepare(&input).unwrap();
            let origin = scene.origin();
            let z = if index == 15 { 2. } else { n as f64 + 2. };
            let ray = [
                (0.25 - origin[0]) as f32,
                (0.25 - origin[1]) as f32,
                (z - origin[2]) as f32,
            ];
            let m = if index == 10 || index == 12 { 64 } else { 32 };
            let (m, d) = match index {
                7 => (4, 3),
                8 => (4, 2),
                9 => (4, 1),
                _ => (m, 0),
            };
            let mask = match index {
                0 | 1 | 10 => 1,
                11 => 3,
                12 => 15,
                13 => 7,
                14 | 15 => 31,
                _ => 0,
            };
            Case {
                index,
                scene,
                source_sheets: defs,
                ray,
                maximum: (z - 1. + 0.75) as f32,
                maximum32: (n + 1) as f32,
                m,
                d,
                mask,
            }
        })
        .collect()
}
fn params(c: &Case, abi: TraceAbi) -> [[u32; 4]; 16] {
    let s = &c.scene;
    let mut p = [[0; 4]; 16];
    p[6] = [
        0,
        s.tlas_root,
        s.lights.len() as u32,
        s.instances.len() as u32,
    ];
    p[7] = [
        s.env_offset,
        s.env_width,
        s.env_height,
        s.bsdf_table_offset(abi),
    ];
    p[8] = [1f32.to_bits(), 0, s.env_intensity.to_bits(), 0];
    p[9] = [
        0,
        s.lights
            .iter()
            .position(|v| v.meta[0] == 4)
            .unwrap_or(s.lights.len()) as u32,
        0,
        0,
    ];
    p[10] = s.record_offsets;
    p[14] = [
        s.light_power[0].to_bits(),
        s.light_power[1].to_bits(),
        1f32.to_bits(),
        0,
    ];
    p
}
fn patched(c: &Case, abi: TraceAbi, slot: usize) -> Vec<u8> {
    let mut b = c.scene.gpu_scene_bytes(abi, slot).to_vec();
    if (abi == TraceAbi::Compact4 && slot == 1) || (abi == TraceAbi::Extended8 && slot == 3) {
        let base = if abi == TraceAbi::Compact4 {
            c.scene.record_offsets[2] as usize * 16
        } else {
            0
        };
        for (i, s) in c.source_sheets.iter().enumerate() {
            let start = base + i * std::mem::size_of::<GpuMaterial>();
            b[start + 52..start + 56].copy_from_slice(&u32::from(s.active).to_le_bytes());
            b[start + 320..start + 324].copy_from_slice(&s.t.to_le_bytes());
            b[start + 348..start + 352].copy_from_slice(&(s.eta as f32).to_le_bytes());
        }
    }
    b
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
struct Probe {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}
fn buffer_bytes(c: &Case, abi: TraceAbi) -> usize {
    let mut n = 256 + 2 * STORAGE_STRIDE * 2;
    for slot in 0..if abi == TraceAbi::Compact4 { 3 } else { 7 } {
        n += patched(c, abi, slot)
            .len()
            .max(if abi == TraceAbi::Extended8 && slot == 4 {
                80
            } else {
                16
            });
    }
    assert!(n <= LIMIT);
    n
}
#[test]
fn optical_actual_sources_parse_validate_both_abis_without_gpu() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}
#[test]
fn sixteen_cases_have_independent_depth_energy_strategy_and_layout_oracles() {
    assert_eq!(std::mem::size_of::<Probe>(), 80);
    assert_eq!(std::mem::size_of::<GpuMaterial>(), 512);
    assert_eq!(std::mem::offset_of!(GpuMaterial, flags), 48);
    assert_eq!(std::mem::offset_of!(GpuMaterial, extension_factors), 320);
    assert_eq!(std::mem::offset_of!(GpuMaterial, specular_color), 336);
    let cases = cases();
    assert_eq!(cases.len(), 16);
    for c in cases {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            println!("{} {abi:?} {}", c.index, buffer_bytes(&c, abi));
        }
        // For all normal columns, read the actual CPU packed inverse as input
        // to a unit-axis plane equation. The expected cursor is fixed before GPU.
        if c.index != 15 {
            let (source, _) = c
                .source_sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.x == 0.)
                .max_by(|(_, a), (_, b)| a.z.total_cmp(&b.z))
                .unwrap();
            let instance = c
                .scene
                .instances
                .iter()
                .find(|i| i.meta[3] == source as u32)
                .unwrap();
            assert_eq!(instance.inverse[2][2], 1.);
            let local_z = (f64::from(c.ray[2]) + f64::from(instance.inverse[2][3])) as f32;
            assert_eq!(local_z, 2.);
        }
        assert!(
            c.scene
                .materials
                .iter()
                .all(|m| m.extension_factors[0] == 0. && m.specular_color[3] == 0.)
        );
    }
    assert_eq!(reference::finite_support(3, 1, 4), [false, false]);
    assert_eq!(reference::finite_support(2, 1, 4), [true, false]);
    assert_eq!(reference::finite_support(1, 1, 4), [true, true]);
    let pair = reference::pair(
        (1. / (4. * std::f64::consts::PI)).log2(),
        (1. / std::f64::consts::PI).log2() - 744.,
    );
    assert_eq!(pair, [1., 0.]);
    let one = reference::sheet_transmission(0.5, 1.5, [0.8, 0.6, 0.4]);
    assert!(one.iter().all(|x| *x > 0. && *x < 1.));
    let q = reference::coefficients(0.5, 1.5, [0.8, 0.6, 0.4]).1;
    let interval = reference::q_interval(0.5, 1.5, [0.8, 0.6, 0.4]);
    assert!(q >= interval[0] && q <= interval[1]);
    assert_eq!(
        reference::physical_product(&[[1., 0., 0.], [0., 1., 0.]]),
        [0.; 3]
    );
}
fn near(actual: f32, expected: f64) -> bool {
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
fn check(c: &Case, a: Probe, b: Probe) -> bool {
    if [&a, &b].iter().any(|p| {
        p.sum
            .iter()
            .chain(p.catcher.iter())
            .chain(p.albedo.iter())
            .chain(p.normal.iter())
            .any(|v| !v.is_finite())
    }) {
        return false;
    }
    let (n, reach, truncated, blocked, fault) = match c.index {
        3 => (31, 0, 0, 0, 0),
        4 | 6 => (1, 0, 0, 1, 0),
        7 => (0, 0, 1, 0, 0),
        8 => (1, 0, 0, 0, 0),
        10 => (32, 0, 0, 0, 8),
        11 => (4, 0, 0, 0, 16),
        12 => (0, 1, 0, 0, 0),
        15 => (1, 0, 0, 0, 4),
        1 => (2, 1, 0, 0, 0),
        _ => (1, 1, 0, 0, 0),
    };
    let cursor = match c.index {
        1 => 3.,
        3 => 32.,
        7 | 12 => 0.,
        10 => 33.,
        11 => 4.,
        15 => 1.,
        _ => 2.,
    };
    let mut valid = a.count == [n, reach, truncated, fault]
        && a.catcher[2] == blocked as f32
        && b.count[0] == c.mask
        && b.count[1] == c.mask
        && a.catcher[3] == 1.
        && a.albedo[3] == cursor;
    // Independent flags/numeric assertions for every sub-bit, never only a shader
    // aggregate pass. Fault rows preserve produced candidates but do not compare
    // underflowed physical coefficients as if they were successful energy.
    if c.index == 10 {
        valid &= b.catcher == [1., 32., 0., 0.];
    }
    if c.index == 11 {
        valid &= b.catcher == [1., 0., 2., 0.]
            && b.albedo[..3] == [0.; 3]
            && b.normal == [0., 1., 0., 0.];
    }
    if c.index == 12 {
        valid &= b.sum[0] == -149. && b.sum[1..3] == [0., 1.] && b.catcher[..3] == [1., 1., 1.];
    }
    if c.index == 13 {
        valid &=
            b.catcher[..3] == [0., 2., 1.] && b.sum[..3].iter().all(|p| p.is_finite() && *p > 0.);
        let anchor = [0.25, 0.25, 3.];
        let point = [1., 1., 2.];
        let delta = std::array::from_fn::<_, 3, _>(|i| point[i] - anchor[i]);
        let distance = delta.iter().map(|x| x * x).sum::<f64>().sqrt();
        valid &=
            (0..3).all(|i| near(b.albedo[i], delta[i] / distance)) && near(b.albedo[3], distance);
        valid &= b.normal[..3] == [0., 0., 1.] && b.normal[3] == 1. && b.sum[3] == 1.;
        for i in 0..3 {
            let before = if i == 0 {
                0.
            } else {
                c.scene.lights[i - 1].emission[3]
            };
            // CDF lives in meta.w, not emission; parse the actual immutable CPU
            // distribution (input), independent of GPU selection output.
            let before = if i == 0 {
                before
            } else {
                f32::from_bits(c.scene.lights[i - 1].meta[3])
            };
            let mass = f32::from_bits(c.scene.lights[i].meta[3]) - before;
            valid &= near(b.sum[i], f64::from(mass));
        }
    }
    if c.index == 14 {
        let q = reference::q_interval(
            f64::from(c.source_sheets[0].t),
            c.source_sheets[0].eta,
            c.source_sheets[0].tint.map(f64::from),
        );
        valid &= f64::from(b.catcher[3]) >= q[0] && f64::from(b.catcher[3]) <= q[1];
        valid &= b.sum[..3].iter().all(|p| p.is_finite() && *p > 0.)
            && b.catcher[0] == 1.
            && b.catcher[1] > 0.
            && b.catcher[2].is_finite()
            && b.catcher[3] > 0.
            && b.count[2] == 3
            && b.count[3] == 0
            && b.albedo[1..4] == [0., 0., 1.]
            && near(b.sum[3], f64::from(b.albedo[0]))
            && near(b.catcher[2], f64::from(b.catcher[3]).log2());
        // The prior chain must participate in the endpoint strategy weight.
        let expected = reference::pair(
            f64::from(a.albedo[0]).log2(),
            f64::from(b.albedo[0]) + f64::from(b.catcher[3]).log2(),
        );
        valid &= near(b.catcher[1], expected[1]);
    }
    if c.index == 15 {
        valid &= b.catcher == [4., 4., 0., 0.] && b.albedo == [2., 2., 1., 1.];
    }
    if fault != 0 {
        return valid && a.normal[0] == fault as f32;
    }
    let mut tr = [1.; 3];
    let mut log_lo = 0.;
    let mut log_hi = 0.;
    if !(blocked == 1 || truncated == 1 || c.index == 12) {
        for s in c.source_sheets.iter().filter(|s| s.x == 0. && s.active) {
            let t = reference::sheet_transmission(f64::from(s.t), s.eta, s.tint.map(f64::from));
            for i in 0..3 {
                tr[i] *= t[i];
            }
            let q = reference::q_interval(f64::from(s.t), s.eta, s.tint.map(f64::from));
            log_lo += q[0].log2();
            log_hi += q[1].log2();
        }
    }
    if blocked == 1 || truncated == 1 {
        tr = [0.; 3];
    }
    valid &= (0..3).all(|i| near(a.sum[i], tr[i]));
    if blocked == 0 && truncated == 0 && c.index != 12 {
        valid &= f64::from(a.sum[3]) >= log_lo - 3e-5 && f64::from(a.sum[3]) <= log_hi + 3e-5;
    }
    let pl = if c.index == 0 || c.index == 1 {
        (c.source_sheets.len() as f64 + 2.).powi(2)
    } else if c.index == 6 || c.index == 13 {
        0.
    } else {
        1. / (4. * std::f64::consts::PI)
    };
    valid &= near(a.albedo[0], pl);
    let first = c.source_sheets[0];
    let base = reference::smooth_base_pdf(first.eta, first.tint.map(f64::from));
    valid &= (f64::from(a.albedo[1]) - base.log2()).abs() < 0.0001;
    if blocked != 0 || truncated != 0 {
        valid &= a.catcher[..2] == [0.; 2];
    } else if reach == 0 {
        valid &= a.catcher[..2] == [1., 0.];
    } else if c.index == 12 {
        valid &= a.catcher[..2] == [1., 0.] && a.normal[1] == -744. && a.normal[2] == 31.;
    } else if pl == 0. {
        valid &= a.catcher[..2] == [0., 1.];
    } else {
        // Propagate independent pre-output PMF intervals into joint strategy,
        // while requiring exact paired sum. Do not use observed Q as oracle.
        let low = reference::pair(pl.log2(), base.log2() + log_lo);
        let high = reference::pair(pl.log2(), base.log2() + log_hi);
        valid &= (0..2).all(|i| {
            f64::from(a.catcher[i]) >= low[i].min(high[i]) - 3e-6
                && f64::from(a.catcher[i]) <= low[i].max(high[i]) + 3e-6
        });
    }
    if c.index == 0 || c.index == 1 {
        let expected = (c.source_sheets.len() as f64 + 2.).powi(2);
        valid &= near(b.sum[0], expected)
            && near(b.sum[3], expected)
            && near(b.sum[1], (c.source_sheets.len() as f64).powi(2))
            && b.sum[0] > b.sum[1];
    }
    valid
        && a.normal[0] == 0.
        && if blocked != 0 || truncated != 0 {
            a.albedo[2] == 0.
        } else {
            a.albedo[2] == 1.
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
        let mut n = text.len().min(512 - self.len);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        self.truncated = n < text.len();
        Ok(())
    }
}
impl FixedMessage {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    fn debug(v: &impl std::fmt::Debug) -> Self {
        let mut m = Self::default();
        std::fmt::write(&mut m, format_args!("{v:?}")).unwrap();
        m
    }
}
#[derive(Clone, Default)]
struct Errors {
    count: u64,
    first: FixedMessage,
}
impl Errors {
    fn record(&mut self, e: &impl std::fmt::Debug) {
        if self.count == 0 {
            self.first = FixedMessage::debug(e);
        }
        self.count = self.count.saturating_add(1);
    }
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn write(p: &std::path::Path, name: &str, b: impl AsRef<[u8]>) {
    std::fs::write(p.join(name), b).unwrap();
}
struct BinaryAfter {
    path: std::path::PathBuf,
    binary: std::path::PathBuf,
}
impl Drop for BinaryAfter {
    fn drop(&mut self) {
        if let Ok(b) = std::fs::read(&self.binary) {
            let _ = std::fs::write(self.path.join("binary-after.sha256"), hash(&b));
        }
    }
}
fn entry(binding: u32, pixel: u32) -> wgpu::BindGroupLayoutEntry {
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
#[test]
#[ignore = "actual Optical/anchor/MIS diagnostic, Root frozen-source/exclusive GPU authorization"]
fn optical_shadow_and_full_pdf_anchor_actual_gpu() {
    use wgpu::util::DeviceExt;
    let label = std::env::var("CELL_THIN_OPTICAL_RUN").expect("fresh explicit gpu-01 label");
    assert!(
        !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    std::fs::create_dir_all(ROOT).unwrap();
    let path = std::path::Path::new(ROOT).join(label);
    std::fs::create_dir(&path).expect("raw run cannot overwrite");
    let binary = std::env::current_exe().unwrap();
    let before = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-before.sha256", &before);
    let _after = BinaryAfter {
        path: path.clone(),
        binary: binary.clone(),
    };
    write(
        &path,
        "test-source.rs",
        include_bytes!("thin_optical_gpu_tests.rs"),
    );
    write(
        &path,
        "reference-source.rs",
        include_bytes!("thin_optical_reference.rs"),
    );
    let fixture = cases();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    write(
        &path,
        "adapter.txt",
        format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
    );
    let mut all = true;
    let mut verdict = String::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .unwrap();
        let errors = std::sync::Arc::new(std::sync::Mutex::new(Errors::default()));
        let cb = errors.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |e| cb.lock().unwrap().record(&e)));
        let pv = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let po = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let pi = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &(0..=slots).map(|b| entry(b, slots)).collect::<Vec<_>>(),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let text = source(abi);
        write(&path, &format!("{abi:?}-source.wgsl"), &text);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&pl),
            module: &module,
            entry_point: Some("optical_probe"),
            compilation_options: Default::default(),
            cache: None,
        });
        let ir = pollster::block_on(pi.pop());
        let or = pollster::block_on(po.pop());
        let vr = pollster::block_on(pv.pop());
        write(
            &path,
            &format!("{abi:?}-pipeline-errors.txt"),
            format!(
                "validation={} oom={} internal={}",
                FixedMessage::debug(&vr).text(),
                FixedMessage::debug(&or).text(),
                FixedMessage::debug(&ir).text()
            ),
        );
        assert!(
            ir.is_none() && or.is_none() && vr.is_none(),
            "pipeline evidence saved"
        );
        for c in &fixture {
            let name = format!("{abi:?}-{:02}", c.index);
            let bytes = buffer_bytes(c, abi);
            write(
                &path,
                &format!("{name}-case.txt"),
                format!(
                    "kind={} M={} d={} mask={} ray={:?} maximum={} maximum32={} gpuBytes={bytes} limit={LIMIT}",
                    c.index, c.m, c.d, c.mask, c.ray, c.maximum, c.maximum32
                ),
            );
            let v = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let o = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let p = params(c, abi);
            write(
                &path,
                &format!("{name}-params.bin"),
                bytemuck::cast_slice(&p),
            );
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&p),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let mut buffers = Vec::new();
            for slot in 0..if abi == TraceAbi::Compact4 { 3 } else { 7 } {
                write(
                    &path,
                    &format!("{name}-original-{slot}.bin"),
                    c.scene.gpu_scene_bytes(abi, slot),
                );
                let mut b = patched(c, abi, slot);
                if b.is_empty() {
                    b.resize(
                        if abi == TraceAbi::Extended8 && slot == 4 {
                            80
                        } else {
                            16
                        },
                        0,
                    );
                }
                write(&path, &format!("{name}-upload-{slot}.bin"), &b);
                buffers.push(
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: None,
                        contents: &b,
                        usage: wgpu::BufferUsages::STORAGE,
                    }),
                );
            }
            let input = [
                Probe {
                    sum: [c.ray[0], c.ray[1], c.ray[2], c.maximum],
                    count: [c.index as u32, c.m, c.d, c.mask],
                    catcher: [0., 0., -1., 0.],
                    albedo: [c.maximum32, 0., 0., 0.],
                    normal: [0.; 4],
                },
                Probe::zeroed(),
            ];
            write(
                &path,
                &format!("{name}-pixels-input.bin"),
                bytemuck::cast_slice(&input),
            );
            let out = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &storage_wire::pad_fields(bytemuck::cast_slice(&input), STORAGE_STRIDE),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (2 * STORAGE_STRIDE) as u64,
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
                    .map(|(n, b)| wgpu::BindGroupEntry {
                        binding: n as u32 + 1,
                        resource: b.as_entire_binding(),
                    }),
            );
            entries.push(wgpu::BindGroupEntry {
                binding: slots,
                resource: out.as_entire_binding(),
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &entries,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&out, 0, &staging, 0, (2 * STORAGE_STRIDE) as u64);
            queue.submit([encoder.finish()]);
            let (send, receive) = std::sync::mpsc::channel();
            staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = send.send(r);
            });
            let poll = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            });
            let mapped = receive.recv_timeout(std::time::Duration::from_secs(5));
            let ir = pollster::block_on(i.pop());
            let or = pollster::block_on(o.pop());
            let vr = pollster::block_on(v.pop());
            let er = errors.lock().unwrap().clone();
            write(
                &path,
                &format!("{name}-errors.txt"),
                format!(
                    "poll={} map={} validation={} oom={} internal={} count={} first={} truncated={}",
                    FixedMessage::debug(&poll).text(),
                    FixedMessage::debug(&mapped).text(),
                    FixedMessage::debug(&vr).text(),
                    FixedMessage::debug(&or).text(),
                    FixedMessage::debug(&ir).text(),
                    er.count,
                    er.first.text(),
                    er.first.truncated
                ),
            );
            assert!(
                poll.is_ok() && matches!(mapped, Ok(Ok(()))),
                "map stage evidence saved"
            );
            let view = match staging.slice(..).get_mapped_range() {
                Ok(v) => v,
                Err(e) => {
                    write(
                        &path,
                        &format!("{name}-range-error.txt"),
                        FixedMessage::debug(&e).text(),
                    );
                    panic!("range evidence saved");
                }
            };
            write(&path, &format!("{name}-storage96.bin"), &view);
            let fields = storage_wire::project_fields(&view, STORAGE_STRIDE);
            write(&path, &format!("{name}-output.bin"), &fields);
            let a = bytemuck::pod_read_unaligned::<Probe>(&fields[..80]);
            let b = bytemuck::pod_read_unaligned::<Probe>(&fields[80..]);
            let numeric = check(c, a, b);
            let scopes = ir.is_none() && or.is_none() && vr.is_none() && er.count == 0;
            let pass = numeric && scopes;
            all &= pass;
            verdict +=
                &format!("{name} a={a:?} b={b:?} numeric={numeric} scopes={scopes} pass={pass}\n");
            write(&path, "partial-verdict.txt", &verdict);
            drop(view);
            staging.unmap();
        }
    }
    let after = hash(&std::fs::read(&binary).unwrap());
    write(&path, "binary-after.sha256", &after);
    write(
        &path,
        "verdict.txt",
        format!("{verdict}pass={all} binary_same={}\n", before == after),
    );
    assert_eq!(before, after);
    assert!(
        all,
        "all raw sixteen cases captured before numeric assertions"
    );
}
