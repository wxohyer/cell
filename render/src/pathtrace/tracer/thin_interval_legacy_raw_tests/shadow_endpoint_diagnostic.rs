//! Test-only source clones for explaining a failed historical equality gate.
//! This never changes a fixture, reference, runtime cache, or production source.
use super::*;
use std::fmt::Write as _;
use wgpu::util::DeviceExt;

const EVENTS: usize = 4;
const EVENT_RECORDS: usize = 4;
const WAVE_RECORDS: usize = 1 + EVENTS * EVENT_RECORDS;
const DIAGNOSTIC_BYTES: usize = (PIXELS + 2 * WAVE_RECORDS) * ACCUMULATION_PIXEL_BYTES;
const LOG: &str = r#"
fn endpoint_diagnostic(s:Surface,direct:LightSample,epsilon:f32,depth:u32,key:SampleKey,new_connection:ShadowConnection,new_blocked:bool) {
 let pixel=key.pixel.y*p.image.x+key.pixel.x;
 if pixel!=DIAGNOSTIC_PIXEL || key.index>=2u {return;}
 let seed=sample_seed(key,SAMPLE_SHADOW_ALPHA,depth);
 let old_ray=point_ray(s.position+s.geometric*epsilon,direct.direction,seed);
 let old_maximum=max(0.0,direct.distance-2.0*epsilon);
 let old_blocked=shadow_scene(old_ray,old_maximum);
 if old_blocked==new_blocked {return;}
 let head=256u+key.index*17u;
 var header=pixels[head];let slot=header.count.x;header.count.x+=1u;pixels[head]=header;
 if slot>=4u {return;}
 let old_hit=trace_scene(old_ray,old_maximum,true);
 let new_hit=trace_scene(new_connection.ray,new_connection.maximum,true);
 var selected:Light;
 if direct.endpoint_light!=NONE && direct.endpoint_light<p.misc.z {selected=load_light(direct.endpoint_light);}
 let base=head+1u+slot*4u;
 var a:Pixel;var b:Pixel;var c:Pixel;var d:Pixel;
 a.sum=bitcast<vec4<f32>>(vec4<u32>(pixel,key.index,depth,seed));
 a.count=vec4<u32>(direct.endpoint_light,selected.header.x,selected.header.y,selected.header.z);
 a.catcher=vec4<f32>(s.position,epsilon);
 a.albedo=vec4<f32>(old_ray.origin,old_maximum);
 a.normal=vec4<f32>(new_connection.ray.origin,new_connection.maximum);
 a.compensation=vec4<f32>(direct.endpoint,direct.pdf);
 b.sum=vec4<f32>(direct.direction,direct.distance);
 b.count=vec4<u32>(old_hit.kind,old_hit.instance,old_hit.triangle,old_hit.light);
 b.catcher=vec4<f32>(new_connection.ray.direction,new_connection.maximum);
 b.albedo=vec4<f32>(old_hit.distance,old_hit.bary,0.0);
 b.normal=vec4<f32>(direct.radiance,f32(direct.delta));
 b.compensation=vec4<f32>(f32(u32(old_blocked)),f32(u32(new_blocked)),0.0,0.0);
 c.sum=vec4<f32>(old_ray.direction,old_maximum);
 c.count=vec4<u32>(new_hit.kind,new_hit.instance,new_hit.triangle,new_hit.light);
 c.catcher=vec4<f32>(new_hit.distance,new_hit.bary,0.0);
 c.albedo=vec4<f32>(s.normal,dot(s.normal,direct.direction));
 c.normal=vec4<f32>(s.geometric,0.0);
 c.compensation=vec4<f32>(s.base,s.roughness);
 d.sum=selected.p0;d.count=selected.header;d.catcher=selected.p1;
 d.albedo=selected.p2;d.normal=selected.emission;
 pixels[base]=a;pixels[base+1u]=b;pixels[base+2u]=c;pixels[base+3u]=d;
}
"#;
fn visibility_clone(abi: TraceAbi, tagged: bool) -> String {
    let source = current_source(abi);
    let needle = "let shadow=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));";
    let start = source
        .find("fn integrate(initial:Ray,key:SampleKey)")
        .unwrap();
    let end = source[start..].find("fn thin_endpoint_physical(").unwrap() + start;
    let body = &source[start..end];
    assert_eq!(body.matches(needle).count(), 1);
    // Initialize every finite q endpoint field through the production factory.
    // Then retain the old float direction/range while keeping that full q target
    // and distance metadata. This is a complete tagged/q-target query experiment,
    // not an experiment that varies endpoint identity alone.
    let replace = if tagged {
        "var shadow=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));shadow.ray.direction=direct.direction;shadow.maximum=max(0.0,direct.distance-2.0*epsilon);"
    } else {
        "let shadow=ShadowConnection(point_ray(s.position+s.geometric*epsilon,direct.direction,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth)),max(0.0,direct.distance-2.0*epsilon),true);"
    };
    format!(
        "{}{}{}",
        &source[..start],
        body.replace(needle, replace),
        &source[end..]
    )
}
fn logging_clone(abi: TraceAbi, pixel: u32) -> String {
    let source = current_source(abi);
    let start = source
        .find("fn integrate(initial:Ray,key:SampleKey)")
        .unwrap();
    let end = source[start..].find("fn thin_endpoint_physical(").unwrap() + start;
    let body = &source[start..end];
    let needle = "let blocked=shadow_scene(shadow.ray,shadow.maximum);";
    assert_eq!(body.matches(needle).count(), 1);
    format!(
        "{}{}{}\nconst DIAGNOSTIC_PIXEL:u32={pixel}u;\n{LOG}",
        &source[..start],
        body.replace(
            needle,
            &format!("{needle}\nendpoint_diagnostic(s,direct,epsilon,depth,key,shadow,blocked);")
        ),
        &source[end..]
    )
}
#[test]
fn source_clones_validate_both_abis_without_changing_pinned_sources() {
    assert_eq!(DIAGNOSTIC_BYTES, 27_840);
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let original = hash(current_source(abi).as_bytes());
        for text in [
            visibility_clone(abi, false),
            visibility_clone(abi, true),
            logging_clone(abi, 84),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&text)
                .unwrap_or_else(|e| panic!("{abi:?}: {}", e.emit_to_string(&text)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
        }
        assert_eq!(original, hash(current_source(abi).as_bytes()));
        for case in 0..4 {
            let scene = fixture(case);
            let resident: usize = scene_minimum_bytes(abi)
                .iter()
                .enumerate()
                .map(|(slot, min)| scene.gpu_scene_bytes(abi, slot).len().max(*min))
                .sum();
            let upper = resident
                + 3 * CURRENT_PIXEL_BYTES
                + 2 * DIAGNOSTIC_BYTES
                + 2 * std::mem::size_of::<TraceUniform>();
            assert!(upper < LIMIT, "{abi:?} case{case} diagnostic peak {upper}");
        }
    }
}
fn logging_dispatch(
    tracer: &PathTracer,
    uniforms: &[TraceUniform],
    source: &str,
    path: &Path,
    prefix: &str,
) -> Result<Vec<u8>, String> {
    let device = tracer.domain.device();
    let queue = tracer.domain.queue();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("artifact-only endpoint events"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&tracer.trace.resource.layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("trace_main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: tracer.compiled_transport().constants(),
            ..Default::default()
        },
        cache: None,
    });
    let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("canonical 256 plus bounded diagnostic tail"),
        contents: &vec![0u8; DIAGNOSTIC_BYTES],
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    for uniform in uniforms {
        let u = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bindings =
            TraceDispatchBindings::new(tracer.actual_abi, &u, &tracer.scene_buffers, &output)?;
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &tracer.trace.resource.layout,
            entries: bindings.as_slice(),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(4, 1, 1);
        }
        queue.submit([encoder.finish()]);
        wait(device)?;
    }
    // Do not broaden the parent's strict raw() stride/storage rules.
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: DIAGNOSTIC_BYTES as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, DIAGNOSTIC_BYTES as u64);
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(device)?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mapped = staging
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let bytes = mapped.to_vec();
    drop(mapped);
    staging.unmap();
    write(path, &format!("{prefix}-storage96-and-events.bin"), &bytes);
    let canonical =
        storage_wire::project_fields(&bytes[..CURRENT_PIXEL_BYTES], ACCUMULATION_PIXEL_BYTES);
    write(path, &format!("{prefix}-canonical80.bin"), &canonical);
    dump_events(&bytes, path, prefix)?;
    Ok(canonical)
}
fn dump_events(bytes: &[u8], path: &Path, prefix: &str) -> Result<(), String> {
    let u = |offset| -> [u32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let f = |offset| -> [f32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let mut text = String::from(
        "event fields are raw f32/debug values; source-shifted coordinates. Hit IDs are kind/instance/triangle/light. NONE=4294967295.\n",
    );
    for sample in 0..2 {
        let head = (PIXELS + sample * WAVE_RECORDS) * ACCUMULATION_PIXEL_BYTES;
        let count = u(head + 16)[0] as usize;
        writeln!(
            &mut text,
            "sample={sample} differences={count} capacity={EVENTS}"
        )
        .unwrap();
        for slot in 0..count.min(EVENTS) {
            let a =
                head + ACCUMULATION_PIXEL_BYTES + slot * EVENT_RECORDS * ACCUMULATION_PIXEL_BYTES;
            let b = a + 96;
            let c = b + 96;
            let d = c + 96;
            writeln!(&mut text,"event={slot} pixel/sample/depth/seed={:?} selected index/type/instance/triangle={:?}",u(a),u(a+16)).unwrap();
            for (name, offset) in [
                ("shade/epsilon", a + 32),
                ("old-origin/max", a + 48),
                ("new-origin/max", a + 64),
                ("endpoint/pdf", a + 80),
                ("physical-direction/distance", b),
                ("new-direction/max", b + 32),
                ("old-hit-t/bary", b + 48),
                ("radiance/delta", b + 64),
                ("old/new-blocked", b + 80),
                ("old-direction/max", c),
                ("new-hit-t/bary", c + 32),
                ("normal/cosine", c + 48),
                ("geometric", c + 64),
                ("base/roughness", c + 80),
                ("light-p0", d),
                ("light-p1", d + 32),
                ("light-p2", d + 48),
                ("light-emission", d + 64),
            ] {
                writeln!(&mut text, "{name}={:?}", f(offset)).unwrap();
            }
            writeln!(
                &mut text,
                "old-hit-ID={:?} new-hit-ID={:?} light-header={:?}",
                u(b + 16),
                u(c + 16),
                u(d + 16)
            )
            .unwrap();
        }
        if count > EVENTS {
            write(path, &format!("{prefix}-events.txt"), &text);
            return Err(
                "bounded event log overflow: do not treat as complete event capture".into(),
            );
        }
    }
    write(path, &format!("{prefix}-events.txt"), text);
    Ok(())
}
type D3 = [f64; 3];
fn dsub(a: D3, b: D3) -> D3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn ddot(a: D3, b: D3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn dcross(a: D3, b: D3) -> D3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
// Independent line-plane intersection + f64 Gram solve. No GPU Moller-Trumbore,
// BVH predicates, epsilon bands, sidedness or alpha decision are reused.
fn segment_triangle(origin: D3, endpoint: D3, tri: [D3; 3]) -> Option<[f64; 3]> {
    let direction = dsub(endpoint, origin);
    let a = dsub(tri[1], tri[0]);
    let b = dsub(tri[2], tri[0]);
    let normal = dcross(a, b);
    let denominator = ddot(normal, direction);
    if denominator == 0. {
        return None;
    }
    let t = ddot(normal, dsub(tri[0], origin)) / denominator;
    if !(t > 0. && t < 1.) {
        return None;
    }
    let hit = std::array::from_fn(|i| origin[i] + t * direction[i] - tri[0][i]);
    let aa = ddot(a, a);
    let ab = ddot(a, b);
    let bb = ddot(b, b);
    let determinant = aa * bb - ab * ab;
    if determinant <= 0. {
        return None;
    }
    let ap = ddot(a, hit);
    let bp = ddot(b, hit);
    let u = (ap * bb - bp * ab) / determinant;
    let v = (bp * aa - ap * ab) / determinant;
    (u >= 0. && v >= 0. && u + v <= 1.).then_some([t, u, v])
}
#[test]
fn independent_f64_segment_oracle_has_open_endpoints_and_closed_triangle_edges() {
    let triangle = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    assert_eq!(
        segment_triangle([0.25, 0.25, 1.], [0.25, 0.25, -1.], triangle),
        Some([0.5, 0.25, 0.25])
    );
    assert_eq!(
        segment_triangle([0.5, 0.5, -1.], [0.5, 0.5, 1.], triangle),
        Some([0.5, 0.5, 0.5])
    );
    for (origin, end) in [
        ([0.25, 0.25, 1.], [0.25, 0.25, 0.]),
        ([0.25, 0.25, 0.], [0.25, 0.25, 1.]),
        ([1., 1., 1.], [1., 1., -1.]),
        ([0.25, 0.25, 1.], [0.5, 0.5, 1.]),
    ] {
        assert_eq!(segment_triangle(origin, end, triangle), None);
    }
}
fn independent_segment_evidence(
    bytes: &[u8],
    scene: &PreparedScene,
    path: &Path,
    prefix: &str,
) -> Result<usize, String> {
    let u = |offset| -> [u32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let f = |offset| -> [f32; 4] { bytemuck::pod_read_unaligned(&bytes[offset..offset + 16]) };
    let xyz = |v: [f32; 4]| -> [f64; 3] { [v[0] as f64, v[1] as f64, v[2] as f64] };
    let mut text = String::from(
        "Independent f64 (logged shadow origin -> actual endpoint), strict 0<t<1; enumerate BLAS leaves without traversal predicates; transform packed local positions by packed world rows in f64; only exact selected primitive excluded. Any other geometric candidate requires alpha evaluation and stays unproved.\n",
    );
    let mut events = 0;
    let mut valid = true;
    for sample in 0..2 {
        let head = (PIXELS + sample * WAVE_RECORDS) * ACCUMULATION_PIXEL_BYTES;
        let count = u(head + 16)[0] as usize;
        if count > EVENTS {
            return Err("event overflow; cannot claim complete capture".into());
        }
        for slot in 0..count {
            events += 1;
            let a =
                head + ACCUMULATION_PIXEL_BYTES + slot * EVENT_RECORDS * ACCUMULATION_PIXEL_BYTES;
            let b = a + 96;
            let selected = u(a + 16);
            let old_hit = u(b + 16);
            let blocked = f(b + 80);
            let identity_ok = match selected[1] {
                4 => old_hit[0] == 1 && old_hit[1] == selected[2] && old_hit[2] == selected[3],
                3 => old_hit[0] == 2 && old_hit[3] == selected[0],
                _ => false,
            };
            let blocker_ok = blocked[0] == 1. && blocked[1] == 0.;
            valid &= identity_ok && blocker_ok;
            let origin = xyz(f(a + 64));
            let endpoint = xyz(f(a + 80));
            let old_origin = xyz(f(a + 48));
            let old_direction = xyz(f(a + 2 * 96));
            let old_max = f(a + 48)[3] as f64;
            let old_endpoint = std::array::from_fn(|i| old_origin[i] + old_direction[i] * old_max);
            writeln!(&mut text,"sample={sample} slot={slot} pixel/sample/depth/seed={:?} selected={selected:?} old_hit={old_hit:?} blocked={blocked:?} exact_endpoint_identity={identity_ok} old1_new0={blocker_ok} origin={origin:?} actual_endpoint={endpoint:?}",u(a)).unwrap();
            let mut other_candidates = 0usize;
            let mut selected_old_segment_hit = false;
            for (instance_index, instance) in scene.instances.iter().enumerate() {
                let mut stack = vec![instance.meta[0] as usize];
                while let Some(node_index) = stack.pop() {
                    let node = &scene.nodes[node_index];
                    if node.links[3] == 0 {
                        stack.push(node.links[0] as usize);
                        stack.push(node.links[1] as usize);
                        continue;
                    }
                    for triangle_index in node.links[2]..node.links[2] + node.links[3] {
                        let tri = &scene.triangles[triangle_index as usize];
                        let world = tri.positions.map(|point| {
                            std::array::from_fn(|axis| {
                                let row = instance.world[axis];
                                f64::from(row[0]) * f64::from(point[0])
                                    + f64::from(row[1]) * f64::from(point[1])
                                    + f64::from(row[2]) * f64::from(point[2])
                                    + f64::from(row[3])
                            })
                        });
                        let is_selected = selected[1] == 4
                            && selected[2] == instance_index as u32
                            && selected[3] == triangle_index;
                        let candidate = segment_triangle(origin, endpoint, world);
                        if is_selected {
                            let old_candidate = segment_triangle(old_origin, old_endpoint, world);
                            selected_old_segment_hit |= old_candidate.is_some();
                            writeln!(&mut text,"selected mesh world={world:?} old_f64_segment_hit={old_candidate:?} new_f64_segment_hit={candidate:?} excluded_exact=true").unwrap();
                        } else if let Some(hit) = candidate {
                            other_candidates += 1;
                            let material = &scene.materials[instance.meta[1] as usize];
                            writeln!(&mut text,"OTHER mesh instance={instance_index} triangle={triangle_index} material={} alpha_mode_or_cutoff={} double_sided={} hit={hit:?} world={world:?}; alpha_not_evaluated",instance.meta[1],material.factors[3],material.flags[0]).unwrap();
                        }
                    }
                }
            }
            for (index, light) in scene.lights.iter().enumerate() {
                if light.meta[0] != 3 {
                    continue;
                }
                let is_selected = selected[1] == 3 && selected[0] == index as u32;
                let corner = xyz(light.p0);
                let edge_u = xyz(light.p1);
                let edge_v = xyz(light.p2);
                let corners = [
                    corner,
                    std::array::from_fn(|i| corner[i] + edge_u[i]),
                    std::array::from_fn(|i| corner[i] + edge_u[i] + edge_v[i]),
                    std::array::from_fn(|i| corner[i] + edge_v[i]),
                ];
                for triangle in [
                    [corners[0], corners[1], corners[2]],
                    [corners[0], corners[2], corners[3]],
                ] {
                    if is_selected {
                        let old_candidate = segment_triangle(old_origin, old_endpoint, triangle);
                        selected_old_segment_hit |= old_candidate.is_some();
                        writeln!(&mut text,"selected rectangle index={index} old_f64_segment_hit={old_candidate:?} new_f64_segment_hit={:?} world={triangle:?} excluded_exact=true",segment_triangle(origin,endpoint,triangle)).unwrap();
                    } else if let Some(hit) = segment_triangle(origin, endpoint, triangle) {
                        other_candidates += 1;
                        writeln!(
                            &mut text,
                            "OTHER analytic rectangle index={index} hit={hit:?} world={triangle:?}"
                        )
                        .unwrap();
                    }
                }
            }
            writeln!(&mut text,"other_geometric_candidates={other_candidates} clear_without_alpha_assumptions={}\n",other_candidates==0).unwrap();
            writeln!(
                &mut text,
                "selected_primitive_has_independent_old_segment_hit={selected_old_segment_hit}"
            )
            .unwrap();
            valid &= other_candidates == 0 && selected_old_segment_hit;
        }
    }
    write(path, &format!("{prefix}-independent-f64.txt"), text);
    if !valid {
        return Err("endpoint identity/visibility direction/selected old f64 hit failed, or new f64 segment has another geometric candidate; keep blocking".into());
    }
    Ok(events)
}
fn capture_job(
    domain: Arc<DeviceResources>,
    case: usize,
    abi: TraceAbi,
) -> Result<(crate::pathtrace::job::RenderJob, Vec<TraceUniform>), String> {
    let scene = Arc::new(fixture(case));
    let mut job = crate::pathtrace::job::RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        camera(&scene),
        16,
        16,
        2,
        abi,
    )?;
    job.settings = case_settings(case);
    job.tile_pixels = 256;
    job.presentation_enabled = false;
    job.qualify_static_recipe_profile_with_no_wake_frames(upload_budget().limits())?;
    let capture = Capture::begin();
    let start = std::time::Instant::now();
    while !job.is_complete() {
        if start.elapsed() > std::time::Duration::from_secs(30) {
            return Err("actual two-sweep Job timeout".into());
        }
        wait(domain.device())?;
        job.retire_completed()?;
        if !job.needs_encode() {
            continue;
        }
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().map_err(|e| e.to_string())?;
        let mut budget = job.new_static_recipe_frame()?;
        if let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut budget)? {
            domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| e.to_string())?;
            drop(budget.take_readback_signals());
            domain
                .queue()
                .on_submitted_work_done(batch.into_completion());
        }
    }
    job.validate_static_recipe_for_export()?;
    let uniforms = capture.finish();
    if uniforms.len() != 2 {
        return Err("expected exactly two actual uniforms".into());
    }
    Ok((job, uniforms))
}
#[test]
#[ignore = "artifact-only historical visibility diagnosis, exclusive GPU, fresh CELL_SHADOW_ENDPOINT_DIAGNOSTIC_OUTPUT"]
fn actual_legacy_visibility_clones_and_bounded_endpoint_events() {
    let path = PathBuf::from(
        std::env::var_os("CELL_SHADOW_ENDPOINT_DIAGNOSTIC_OUTPUT")
            .expect("fresh diagnostic output"),
    );
    assert!(path.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&path).unwrap();
    let mut verdict = String::new();
    let mut all_legacy = true;
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let domain = domain(slots, &path);
        write(
            &path,
            &format!("{abi:?}-production-current.wgsl"),
            current_source(abi),
        );
        write(&path, &format!("{abi:?}-frozen-old.wgsl"), old_source(abi));
        for case in 0..4 {
            let prefix = format!("{abi:?}-{case}");
            let validation = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal);
            let (job, uniforms) = capture_job(domain.clone(), case, abi).unwrap();
            let tracer = &job.tracer;
            for slot in 0..scene_minimum_bytes(abi).len() {
                write(
                    &path,
                    &format!("{prefix}-actual-scene-{slot}.bin"),
                    tracer.scene.gpu_scene_bytes(abi, slot),
                );
            }
            let actual = raw(
                domain.device(),
                domain.queue(),
                tracer.accumulation.single_buffer(),
                &path,
                &format!("{prefix}-actual-current"),
            )
            .unwrap();
            let constants = tracer.compiled_transport().constants();
            let current = prototype_dispatch(
                tracer,
                &uniforms,
                current_source(abi),
                true,
                Some(constants),
                &path,
                &format!("{prefix}-current-replay"),
            )
            .unwrap();
            assert_eq!(actual, current, "same-source plain replay identity");
            let actual_storage =
                std::fs::read(path.join(format!("{prefix}-actual-current-storage96.bin"))).unwrap();
            let current_storage =
                std::fs::read(path.join(format!("{prefix}-current-replay-storage96.bin"))).unwrap();
            assert_eq!(
                actual_storage, current_storage,
                "actual Job to plain replay: all256 complete Pixel96 including compensation"
            );
            let old = legacy30_dispatch(
                tracer,
                &uniforms,
                old_source(abi),
                &path,
                &format!("{prefix}-frozen-old"),
            )
            .unwrap();
            let legacy_source = visibility_clone(abi, false);
            let tagged_source = visibility_clone(abi, true);
            for (name, text) in [
                ("old-visibility", &legacy_source),
                ("old-direction-tagged", &tagged_source),
            ] {
                write(&path, &format!("{prefix}-{name}.wgsl"), text);
                write(
                    &path,
                    &format!("{prefix}-{name}.sha256"),
                    hash(text.as_bytes()),
                );
            }
            let legacy = prototype_dispatch(
                tracer,
                &uniforms,
                &legacy_source,
                true,
                Some(constants),
                &path,
                &format!("{prefix}-old-visibility"),
            )
            .unwrap();
            let tagged = prototype_dispatch(
                tracer,
                &uniforms,
                &tagged_source,
                true,
                Some(constants),
                &path,
                &format!("{prefix}-old-direction-tagged"),
            )
            .unwrap();
            for (pixel, (old_record, current_record)) in old
                .chunks_exact(80)
                .zip(current.chunks_exact(80))
                .enumerate()
            {
                assert_eq!(
                    &old_record[12..],
                    &current_record[12..],
                    "{prefix} pixel{pixel}: every field beyond sumRGB must remain bitwise equal"
                );
            }
            let changed_pixels: Vec<usize> = old
                .chunks_exact(80)
                .zip(current.chunks_exact(80))
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some(i))
                .collect();
            let restored = legacy == old;
            let changed = |a: &[u8], b: &[u8]| {
                a.chunks_exact(80)
                    .zip(b.chunks_exact(80))
                    .filter(|(a, b)| a != b)
                    .count()
            };
            writeln!(&mut verdict,"{prefix} changed_pixels={changed_pixels:?} old_visibility_restores_frozen={restored} old/current_changed={} old/tagged_changed={} tagged/current_changed={}",changed(&old,&current),changed(&old,&tagged),changed(&tagged,&current)).unwrap();
            write(&path, "verdict.txt", &verdict);
            for selected in changed_pixels {
                let log_prefix = format!("{prefix}-pixel-{selected}-logging");
                let logged_source = logging_clone(abi, selected as u32);
                write(&path, &format!("{log_prefix}.wgsl"), &logged_source);
                write(
                    &path,
                    &format!("{log_prefix}.sha256"),
                    hash(logged_source.as_bytes()),
                );
                let logged =
                    logging_dispatch(tracer, &uniforms, &logged_source, &path, &log_prefix)
                        .unwrap();
                let logging_storage =
                    std::fs::read(path.join(format!("{log_prefix}-storage96-and-events.bin")))
                        .unwrap();
                let log_equal =
                    logged == current && logging_storage[..CURRENT_PIXEL_BYTES] == current_storage;
                writeln!(
                    &mut verdict,
                    "{prefix} selected_pixel={selected} logging_canonical96_equal={log_equal}"
                )
                .unwrap();
                write(&path, "verdict.txt", &verdict);
                assert!(
                    log_equal,
                    "instrumentation changed first256 canonical Pixel96: event capture cannot establish identity"
                );
                let events = independent_segment_evidence(
                    &logging_storage,
                    &tracer.scene,
                    &path,
                    &log_prefix,
                )
                .unwrap();
                assert!(
                    events > 0,
                    "changed pixel {selected} has no visibility divergence: cannot explain its historical difference"
                );
                writeln!(&mut verdict,"{prefix} selected_pixel={selected} verified_endpoint_events={events} independent_f64_other_candidates=0").unwrap();
                write(&path, "verdict.txt", &verdict);
            }
            all_legacy &= restored;
            let scopes = pollster::block_on(async {
                (
                    internal.pop().await,
                    oom.pop().await,
                    validation.pop().await,
                )
            });
            assert!(
                scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
                "{scopes:?}"
            );
        }
    }
    assert!(
        all_legacy,
        "old visibility alone did not restore every frozen Pixel80; inspect saved records without weakening the gate"
    );
}

mod catcher;
