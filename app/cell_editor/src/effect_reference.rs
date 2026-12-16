//! Resource-only reference study. Uses the v1 mesh/UV/flipbook contract; no renderer fork.
use super::*;
use cell_3d::asset::{
    Bounds, CoordinateSystem, ElementFormat, MeshPrimitive, ModelAsset, ModelMesh, ModelNode,
    Transform, TypedStream,
};
use cell_project::ImportRun;

pub(super) struct ModelFixture {
    pub key: String,
    pub bytes: Vec<u8>,
    model: ModelAsset,
}

pub(super) async fn stage_model(
    port: &dyn ProjectSessionPort,
    run: &ImportRun,
    fixture: &ModelFixture,
    graph: &mut ImportCandidateGraph,
    aliases: &mut BTreeMap<String, ImportAssetTarget>,
) -> Result<()> {
    let blob = port
        .stage_import_blob(run, &fixture.bytes, OperationContext::default())
        .await?;
    let key = CandidateAssetKey::new(format!("proxy-{}", fixture.key))?;
    graph.assets.push(ImportCandidateAsset {
        key: key.clone(),
        kind: AssetKind::Model,
        path: AssetPath::new(format!("Effects/Geometry/{}.cellmodel", fixture.key))?,
        display_name: fixture.key.clone(),
        tags: Default::default(),
        document: AssetDocument::new(AssetData::Model(fixture.model.clone())).encode()?,
        blobs: vec![ImportCandidateBlob {
            role: "geometry".into(),
            blob,
        }],
        bindings: BTreeMap::new(),
    });
    aliases.insert(
        format!("fx.{}", fixture.key),
        ImportAssetTarget::candidate(key),
    );
    Ok(())
}

fn model(
    key: &str,
    vertices: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
) -> Result<ModelFixture> {
    let mut bytes = Vec::new();
    for p in &vertices {
        for v in p {
            bytes.extend(v.to_le_bytes());
        }
    }
    for p in &uv {
        for v in p {
            bytes.extend(v.to_le_bytes());
        }
    }
    for i in &indices {
        bytes.extend(i.to_le_bytes());
    }
    let stream = |format, count, offset, stride| TypedStream {
        format,
        count,
        stride,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len: count * stride as u64,
        }],
    };
    let n = vertices.len() as u64;
    let bounds = Bounds {
        min: std::array::from_fn(|a| {
            vertices
                .iter()
                .map(|p| p[a] as f64)
                .fold(f64::INFINITY, f64::min)
        }),
        max: std::array::from_fn(|a| {
            vertices
                .iter()
                .map(|p| p[a] as f64)
                .fold(f64::NEG_INFINITY, f64::max)
        }),
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: LocalId::new("root")?,
            name: key.into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(LocalId::new("mesh")?),
        }],
        meshes: vec![ModelMesh {
            id: LocalId::new("mesh")?,
            primitives: vec![MeshPrimitive {
                id: LocalId::new("surface")?,
                positions: stream(ElementFormat::F32x3, n, 0, 12),
                normals: None,
                tangents: None,
                texcoords: vec![stream(ElementFormat::F32x2, n, n * 12, 8)],
                colors: None,
                joints: None,
                weights: None,
                indices: stream(ElementFormat::U32, indices.len() as u64, n * 20, 4),
                material_slot: None,
                bounds,
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    model.validate()?;
    Ok(ModelFixture {
        key: key.into(),
        bytes,
        model,
    })
}

fn ribbon(key: &str, path: &Value) -> Result<ModelFixture> {
    let segments: Vec<[[f64; 3]; 4]> = serde_json::from_value(path["segments"].clone())?;
    let mut centers = Vec::new();
    for (i, s) in segments.iter().enumerate() {
        for j in 0..=12 {
            if i > 0 && j == 0 {
                continue;
            }
            let t = j as f64 / 12.;
            let a = 1. - t;
            centers.push(std::array::from_fn::<_, 3, _>(|k| {
                a * a * a * s[0][k]
                    + 3. * a * a * t * s[1][k]
                    + 3. * a * t * t * s[2][k]
                    + t * t * t * s[3][k]
            }));
        }
    }
    let mut arc = vec![0.];
    for pair in centers.windows(2) {
        arc.push(
            arc.last().unwrap()
                + ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][1] - pair[0][1]).powi(2)).sqrt(),
        );
    }
    let total = *arc.last().unwrap();
    let (mut vertices, mut uv, mut indices) = (vec![], vec![], vec![]);
    for (i, p) in centers.iter().enumerate() {
        let a = centers[i.saturating_sub(1)];
        let b = centers[(i + 1).min(centers.len() - 1)];
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let normal = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
        for j in 0..=12 {
            let v = j as f64 / 12.;
            let outside = smooth(0.08, 0.15, p[0].abs());
            let width = 0.0058 + outside * 0.024;
            vertices.push([
                (p[0] + normal[0] * (v * 2. - 1.) * width) as f32,
                (p[1] + normal[1] * (v * 2. - 1.) * width) as f32,
                (0.0008 + (v * std::f64::consts::PI).sin() * 0.0015) as f32,
            ]);
            uv.push([(arc[i] / total) as f32, v as f32]);
            if i > 0 && j > 0 {
                let c = (i * 13 + j) as u32;
                indices.extend([c - 14, c - 13, c, c - 14, c, c - 1]);
            }
        }
    }
    model(key, vertices, uv, indices)
}

fn chamber() -> Result<ModelFixture> {
    // Three nested curved sheets inside the cutaway. This is layered transparency, not a volume.
    let (mut vertices, mut uv, mut indices) = (vec![], vec![], vec![]);
    for layer in (0..3).rev() {
        let base = vertices.len() as u32;
        let half = 0.021 - (layer as f32) * 0.002;
        for y in 0..=16 {
            for x in 0..=24 {
                let u = x as f32 / 24.;
                let v = y as f32 / 16.;
                vertices.push([
                    (u * 2. - 1.) * half,
                    -v * 0.052,
                    0.0006 - layer as f32 * 0.004 - (u * 2. - 1.).powi(2) * 0.004,
                ]);
                uv.push([u, v]);
                if x > 0 && y > 0 {
                    let c = base + y * 25 + x;
                    indices.extend([c - 26, c, c - 25, c - 26, c - 1, c]);
                }
            }
        }
    }
    model("chamber", vertices, uv, indices)
}
fn proxy(key: &str) -> Value {
    json!({"id":key,"kind":"model","source":{"alias":format!("fx.{key}")}})
}
fn geometry(key: &str) -> Value {
    json!({"kind":"model_primitive","model":key,"node":"root","primitive":"surface"})
}
fn colors(c: [f64; 3], alpha: f64) -> Value {
    json!([
    {"u":0,"value":[c[0],c[1],c[2],0]}, {"u":0.07,"value":[c[0],c[1],c[2],alpha]},
    {"u":0.84,"value":[c[0],c[1],c[2],alpha]}, {"u":1,"value":[c[0],c[1],c[2],0]}])
}
fn scale() -> Value {
    json!([{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}])
}
fn band(key: &str, window: [u32; 2], c: [f64; 3]) -> Value {
    let texture = if key == "inlet-band" {
        "stream-in-atlas"
    } else {
        "stream-out-atlas"
    };
    let mut output = atlas(texture);
    output["blend"] = json!(if key == "inlet-band" {
        "additive"
    } else {
        "alpha"
    });
    output["intensity"] = json!(if key == "inlet-band" { 3.2 } else { 2.2 });
    output["flipbook"]["sampling"]["fps"] = json!(24);
    json!({"id":key,"anchor":"engine","transform":transform([0.;3]),"window":window,"geometry":geometry(key),
        "output":output,"color_over_phase":colors(c,0.85),"scale_over_phase":scale()})
}
fn atlas(texture: &str) -> Value {
    json!({"texture":texture,"blend":"alpha","intensity":1.8,
    "flipbook":{"columns":4,"rows":4,"first_frame":0,"frame_count":16,"padding_pixels":2,
    "order":"row_major_top_left","sampling":{"mode":"fps","fps":12,"wrap":"repeat"}}})
}
fn chamber_scale(start: f64, end: f64) -> Value {
    let keys: Vec<_> = (0..=12)
        .map(|i| {
            let u = i as f64 / 12.;
            let seconds = start + (end - start) * u;
            // Slider-crank approximation fitted to measured crown y=.218 / .170 at dead centers.
            let a = seconds * std::f64::consts::PI / 2.;
            let drop = 0.024 * (1. - a.cos()) + 0.004 * (1. - (a * 2.).cos());
            json!({"u":u,"value":[1,(0.003+drop)/0.052,1]})
        })
        .collect();
    json!(keys)
}

pub(super) fn restyle(effects: &mut [EffectFixture]) -> Result<Vec<ModelFixture>> {
    let cycle = &effects
        .iter()
        .find(|f| f.key == "EngineCycle")
        .ok_or("cycle")?
        .document["data"]["value"];
    let extend_path = |original: &Value, inlet: bool| -> Result<Value> {
        let segments: Vec<[[f64; 3]; 4]> = serde_json::from_value(original["segments"].clone())?;
        let mut xy: Vec<[f64; 2]> = vec![[segments[0][0][0], segments[0][0][1]]];
        xy.extend(segments.iter().map(|s| [s[3][0], s[3][1]]));
        if inlet {
            xy.splice(0..0, [[-0.15, 0.177], [-0.12, 0.181], [-0.098, 0.184]]);
        } else {
            xy.extend([[0.113, 0.189], [0.15, 0.201]]);
        }
        Ok(path(if inlet { "inlet" } else { "outlet" }, &xy))
    };
    let inlet_path = extend_path(&cycle["paths"][0], true)?;
    let outlet_path = extend_path(&cycle["paths"][1], false)?;
    let models = vec![
        ribbon("inlet-band", &inlet_path)?,
        ribbon("outlet-band", &outlet_path)?,
        chamber()?,
    ];
    let intake = band("inlet-band", [0, 264], [0.015, 0.30, 1.]);
    let exhaust = band("outlet-band", [720, 960], [1., 1., 1.]);
    let cloud = json!({"id":"charge-cloud","anchor":"engine","transform":transform([0.,0.221,0.]),"window":[0,496],
        "geometry":geometry("chamber"),"output":atlas("cloud-atlas"),
        "color_over_phase":[{"u":0,"value":[0.035,0.36,1,0]},{"u":0.08,"value":[0.035,0.36,1,0.45]},{"u":0.96,"value":[0.08,0.46,1,0.85]},{"u":1,"value":[0.15,0.5,1,0]}],"scale_over_phase":chamber_scale(0.,496./120.)});
    let fire = json!({"id":"burning-charge","anchor":"engine","transform":transform([0.,0.221,0.]),"window":[480,960],
        "geometry":geometry("chamber"),"output":atlas("flame-atlas"),
        "color_over_phase":[{"u":0,"value":[1,1,1,0]},{"u":0.045,"value":[1,1,1,0.9]},
            {"u":0.35,"value":[1,0.8,0.6,0.8]},{"u":0.5,"value":[0.8,0.36,0.16,0.6]},
            {"u":0.76,"value":[0.4,0.17,0.08,0.35]},{"u":1,"value":[0.25,0.16,0.12,0]}],
        "scale_over_phase":chamber_scale(4.,8.)});
    for fixture in effects {
        let d = &mut fixture.document["data"]["value"];
        if fixture.key == "NativeFlipbook" {
            continue;
        }
        for e in d["systems"][0]["kind"]["definition"]["emitters"]
            .as_array_mut()
            .unwrap()
        {
            if e["id"].as_str().unwrap_or("") == "ignition" {
                e["bursts"][0]["count"] = json!(3);
                e["lifetime_ticks"] = json!([24, 30]);
                e["output"]["intensity"] = json!(9);
                e["transform"] = transform([0., 0., 0.002]);
                e["motion"]["speed"] = json!([0., 0.002]);
                e["size_over_life"] = json!([{"u":0,"value":0.017},{"u":0.14,"value":0.033},{"u":0.55,"value":0.025},{"u":1,"value":0.002}]);
                e["color_over_life"] = json!([{"u":0,"value":[0.6,0.85,1,1]},{"u":0.25,"value":[0.22,0.5,1,0.9]},{"u":1,"value":[0.04,0.18,1,0]}]);
            }
        }
        d["systems"][0]["kind"]["definition"]["emitters"]
            .as_array_mut()
            .unwrap()
            .retain(|e| e["id"] == "ignition");
        let (surfaces, extra) = match fixture.key.as_str() {
            "EngineCycle" => (
                json!([intake, exhaust, cloud, fire]),
                json!([
                    proxy("inlet-band"),
                    proxy("outlet-band"),
                    proxy("chamber"),
                    resource("stream-in-atlas"),
                    resource("stream-out-atlas"),
                    resource("cloud-atlas")
                ]),
            ),
            "Intake" => (
                json!([intake, cloud]),
                json!([
                    proxy("inlet-band"),
                    proxy("chamber"),
                    resource("stream-in-atlas"),
                    resource("stream-out-atlas"),
                    resource("cloud-atlas")
                ]),
            ),
            "Exhaust" => (
                json!([exhaust]),
                json!([
                    proxy("outlet-band"),
                    resource("stream-in-atlas"),
                    resource("stream-out-atlas")
                ]),
            ),
            "CylinderUV" => (
                json!([cloud, fire]),
                json!([
                    proxy("chamber"),
                    resource("cloud-atlas"),
                    resource("flame-atlas")
                ]),
            ),
            _ => (json!([]), json!([])),
        };
        d["paths"] = match fixture.key.as_str() {
            "EngineCycle" => json!([inlet_path, outlet_path]),
            "Intake" => json!([inlet_path]),
            "Exhaust" => json!([outlet_path]),
            _ => json!([]),
        };
        d["surfaces"] = surfaces;
        d["resources"]
            .as_array_mut()
            .unwrap()
            .extend(extra.as_array().unwrap().clone());
        d["metadata"]["description"] = json!(
            "Reference study: curved UV streams and layered cloud/fire atlases. Limited-angle transparency, not volumetric simulation. Metal lighting deferred."
        );
    }
    Ok(models)
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn noise(x: f64, y: f64, z: f64) -> f64 {
    let p = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
    let f = [
        smooth(0., 1., x - x.floor()),
        smooth(0., 1., y - y.floor()),
        smooth(0., 1., z - z.floor()),
    ];
    let mut sum = 0.;
    for k in 0..8 {
        let d = [k & 1, (k >> 1) & 1, (k >> 2) & 1];
        let mut h = (p[0] + d[0]) as u32;
        h = h
            .wrapping_mul(374761393)
            .wrapping_add(((p[1] + d[1]) as u32).wrapping_mul(0x10001))
            .wrapping_add((p[2] + d[2]) as u32);
        h = (h ^ (h >> 13)).wrapping_mul(1274126177);
        h ^= h >> 16;
        let weight = (0..3)
            .map(|a| if d[a] == 1 { f[a] } else { 1. - f[a] })
            .product::<f64>();
        sum += weight * (h as f64 / u32::MAX as f64);
    }
    sum
}
fn fbm(mut x: f64, mut y: f64, z: f64) -> f64 {
    let (mut value, mut amp) = (0., 0.52);
    for _ in 0..5 {
        value += amp * noise(x, y, z);
        x = x * 2.03 + 11.7;
        y = y * 2.01 - 8.3;
        amp *= 0.49;
    }
    value
}

pub(super) fn textures() -> Vec<TextureFixture> {
    ["smoke","spark","flow","stream-in-atlas","stream-out-atlas","cloud-atlas","flame-atlas"].into_iter().map(|key|{
        let atlas=key.ends_with("atlas");let edge=if atlas {1024}else{256};
        let image=RgbaImage::from_fn(edge,edge,|x,y|{
            let (u,v,t)=if atlas {
                (((x%256).clamp(2,253)-2) as f64/251.,((y%256).clamp(2,253)-2) as f64/251.,((y/256)*4+x/256) as f64/16.)
            }else{((x as f64+0.5)/256.,(y as f64+0.5)/256.,0.)};
            let px=u*2.-1.;let py=v*2.-1.;let r=px*px+py*py;
            let angle=t*std::f64::consts::TAU;
            let dx=angle.cos()*0.7;let dy=angle.sin()*0.7;
            let n=if key=="spark" || key.starts_with("stream-") {0.}else{
                let warp=fbm(u*4.+dx,v*4.+dy,3.1);
                fbm(u*7.+warp*3.+dx,v*7.-warp*3.+dy,7.8)
            };
            let edge_mask=(1.-smooth(0.62,1.,px.abs()))*(1.-smooth(0.65,1.,py.abs()));
            let (rgb,alpha)=match key {
                "spark"=>{
                    let glow=(-r*5.).exp()*0.2;
                    let star=(-px*px*1800.-py*py*5.).exp()+(-py*py*1800.-px*px*5.).exp();
                    let diagonal=(-((px-py)*45.).powi(2)-r*8.).exp()*0.35;
                    ([1.,1.,1.],(((-r*120.).exp()+star+diagonal)*0.9+glow)*(1.-smooth(0.6,1.,r)))
                },
                "stream-in-atlas"|"stream-out-atlas"=>{
                    let travel=u*3.-t;
                    let mut streak=0.;
                    for j in 0..7 {
                        let j=j as f64;let center=0.12+j*0.125+0.03*(travel*std::f64::consts::TAU+j*1.7).sin();
                        let core=(-((v-center)/0.019).powi(2)).exp();
                        let pulse=0.85+0.15*(travel*std::f64::consts::TAU*2.+j*0.91).sin();
                        streak+=core*pulse;
                    }
                    let fade=if key=="stream-in-atlas" {smooth(0.,0.28,u)}else{1.-smooth(0.67,1.,u)};
                    let cool=smooth(0.68,1.,u);
                    let rgb=if key=="stream-in-atlas" {[0.55+streak*0.3,0.85+streak*0.15,1.]}else{
                        [1.-0.65*cool,0.2+0.16*cool,0.035+0.30*cool]
                    };
                    (rgb,fade*((0.28+streak*0.7)*(-py*py*2.).exp())*(1.-smooth(0.78,1.,py.abs())))
                },
                "flame-atlas"=>{
                    let density=smooth(0.22,0.70,n+0.12*(1.-v));
                    let heat=smooth(0.35,0.74,n+0.15*(1.-v));
                    ([1.,0.12+0.88*heat.powf(1.2),0.008+0.58*heat.powf(4.)],edge_mask*density*0.86)
                },
                "cloud-atlas"|"flow"=>([0.45+n*0.55,0.65+n*0.35,1.],edge_mask*smooth(0.15,0.85,n)*0.78),
                _=>([0.6+n*0.4,0.6+n*0.4,0.6+n*0.4],(1.-smooth(0.15,1.,r))*(0.22+n)*0.75),
            };
            Rgba([ (rgb[0].clamp(0.,1.)*255.) as u8,(rgb[1].clamp(0.,1.)*255.) as u8,(rgb[2].clamp(0.,1.)*255.) as u8,(alpha.clamp(0.,1.)*255.) as u8])
        });
        TextureFixture{key:key.into(),image,source:json!({"kind":"cell_native_procedural","baked":false,"alpha":"straight","color_space":"srgb","third_party":false,"study":"reference-v2"})}
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_assets_compile_with_resolved_proxy_streams_and_seek() {
        let mut effects = native_effects().unwrap();
        let models = restyle(&mut effects).unwrap();
        for m in models {
            m.model.validate().unwrap();
            assert_eq!(m.model.blocks[0].blob, BlobId::for_bytes(&m.bytes));
        }
        for f in effects {
            let AssetData::Effect(e) =
                AssetDocument::decode(&serde_json::to_vec(&f.document).unwrap())
                    .unwrap()
                    .data
            else {
                panic!()
            };
            let p = e.compile().unwrap();
            for tick in [
                0., 120., 360., 479., 480., 488., 600., 720., 840., 959., 960.,
            ] {
                let a = p
                    .evaluate(
                        TimeSample::from_ticks(tick, 0).unwrap(),
                        &Default::default(),
                    )
                    .unwrap();
                let b = p
                    .evaluate(
                        TimeSample::from_ticks(tick, 9).unwrap(),
                        &Default::default(),
                    )
                    .unwrap();
                assert_eq!(a, b, "{} tick {tick}", f.key);
                if f.key == "EngineCycle" && [120., 720., 840.].contains(&tick) {
                    assert!(
                        a.particles.is_empty(),
                        "Gas must be continuous mesh ribbons, not particle dots"
                    );
                }
                if f.key == "EngineCycle" && tick == 488. {
                    assert_eq!(a.particles.len(), 3);
                    assert!(a.particles.iter().all(|p| p.size > 0.02));
                }
                if f.key == "EngineCycle" && tick == 479. {
                    assert!(
                        a.surfaces
                            .iter()
                            .any(|s| s.color[2] > s.color[0] && s.color[3] > 0.5)
                    );
                }
            }
        }
    }
    #[test]
    fn ambient_flow_ends_are_wider_and_preserve_cross_section_uv() {
        let mut effects = native_effects().unwrap();
        for m in restyle(&mut effects).unwrap().into_iter().take(2) {
            let p = &m.model.meshes[0].primitives[0];
            let n = p.positions.count as usize;
            let vertex = |i: usize| -> [f32; 3] {
                std::array::from_fn(|a| {
                    f32::from_le_bytes(
                        m.bytes[i * 12 + a * 4..i * 12 + a * 4 + 4]
                            .try_into()
                            .unwrap(),
                    )
                })
            };
            let exterior = if m.key == "inlet-band" { 0 } else { n - 13 };
            let a = vertex(exterior);
            let b = vertex(exterior + 12);
            let width = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            assert!(
                width > 0.05,
                "ambient fan must be wider than 11.6mm pipe stream"
            );
            for i in exterior..exterior + 13 {
                let offset = n * 12 + i * 8 + 4;
                let v = f32::from_le_bytes(m.bytes[offset..offset + 4].try_into().unwrap());
                assert_eq!(v, (i - exterior) as f32 / 12.);
            }
        }
    }

    #[test]
    fn negative_noise_coordinates_are_deterministic_and_finite() {
        for i in -20..20 {
            let a = fbm(i as f64 * 0.17, -8.3, 3.1);
            assert!(a.is_finite() && (0.0..=1.0).contains(&a));
            assert_eq!(a, fbm(i as f64 * 0.17, -8.3, 3.1));
        }
    }
}
