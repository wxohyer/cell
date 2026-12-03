use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::cell::Cell;
struct Source {
    version: ResourceVersion,
    model: Arc<ModelAsset>,
    other_owner: Option<Arc<ModelAsset>>,
    material_version: ResourceVersion,
    material: MaterialAsset,
    texture_version: ResourceVersion,
    texture: TextureAsset,
    primitive: Option<Arc<VerifiedPrimitive>>,
    mips: Option<Arc<VerifiedTextureMips>>,
    wrong_pin: bool,
    geometry_reads: Cell<usize>,
    mip_reads: Cell<usize>,
}
impl SceneRenderSource for Source {
    fn model_owner(&self, v: ResourceVersion) -> Option<SourceModelOwner> {
        (v == self.version).then(|| {
            SourceModelOwner::Plain(self.other_owner.as_ref().unwrap_or(&self.model).clone())
        })
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        (v == self.version).then_some(self.model.as_ref())
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        (v == self.material_version).then_some(&self.material)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        (v == self.texture_version).then_some(&self.texture)
    }
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        if r.asset == self.material_version.asset {
            Some(self.material_version)
        } else if r.asset == self.texture_version.asset {
            let mut v = self.texture_version;
            if self.wrong_pin {
                v.revision = self.material_version.revision;
            }
            Some(v)
        } else {
            None
        }
    }
    fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.geometry_reads.set(self.geometry_reads.get() + 1);
        (k.model == self.version && k.primitive.as_str() == "primitive")
            .then(|| self.primitive.clone())
            .flatten()
    }
    fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.mip_reads.set(self.mip_reads.get() + 1);
        (v == self.texture_version)
            .then(|| self.mips.clone())
            .flatten()
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        panic!("formal bridge must never decode/read source blocks")
    }
}
fn local(v: &str) -> LocalId {
    LocalId::new(v).unwrap()
}
fn next_version(g: &mut SequenceIdGenerator) -> ResourceVersion {
    ResourceVersion {
        asset: g.generate(),
        revision: g.generate(),
    }
}
fn reference(v: ResourceVersion) -> AssetRef {
    AssetRef {
        asset: v.asset,
        revision: Some(v.revision),
    }
}
fn fixture(origin: f64) -> Source {
    let mut ids = SequenceIdGenerator::new(930461);
    let version = next_version(&mut ids);
    let material_version = next_version(&mut ids);
    let texture_version = next_version(&mut ids);
    let mut bytes = Vec::new();
    for p in [0f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend(p.to_le_bytes());
    }
    let uv_offset = bytes.len() as u64;
    for n in [0f32, 0., 1., 0., 0., 1.] {
        bytes.extend(n.to_le_bytes());
    }
    let ix_offset = bytes.len() as u64;
    for n in [0u32, 1, 2] {
        bytes.extend(n.to_le_bytes());
    }
    let stream = |format: ElementFormat, count, offset, len| TypedStream {
        format,
        count,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len,
        }],
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![
            ModelNode {
                id: local("a"),
                name: "first".into(),
                parent: None,
                transform: Transform {
                    translation: [origin, 0., 0.],
                    ..Default::default()
                },
                mesh: Some(local("mesh")),
            },
            ModelNode {
                id: local("b"),
                name: "second".into(),
                parent: None,
                transform: Transform {
                    translation: [origin + 2., 0.5, 0.],
                    ..Default::default()
                },
                mesh: Some(local("mesh")),
            },
        ],
        meshes: vec![ModelMesh {
            id: local("mesh"),
            primitives: vec![MeshPrimitive {
                id: local("primitive"),
                positions: stream(ElementFormat::F32x3, 3, 0, 36),
                indices: stream(ElementFormat::U32, 3, ix_offset, 12),
                normals: None,
                tangents: None,
                texcoords: vec![stream(ElementFormat::F32x2, 3, uv_offset, 24)],
                colors: None,
                joints: None,
                weights: None,
                material_slot: Some(local("surface")),
                bounds: Bounds {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![MaterialSlot {
            id: local("surface"),
            material: Some(reference(material_version)),
        }],
        lighting: Some(cell_3d::light::ModelLighting {
            lights: vec![cell_3d::light::ModelLight {
                id: local("point"),
                name: "point".into(),
                light: PunctualLight::Point {
                    color_linear: [1., 0.5, 0.25],
                    intensity_candela: 2.,
                    range_meters: Some(4.),
                },
            }],
            bindings: vec![cell_3d::light::ModelLightBinding {
                node: local("b"),
                light: local("point"),
            }],
        }),
        skinning: None,
    };
    let primitive = Arc::new(
        model
            .decode_verified_primitive(&local("primitive"), 1024 * 1024, |_| Some(bytes.as_slice()))
            .unwrap(),
    );
    let pixels = [128u8, 200, 64, 128].repeat(4);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: db::BlobId::for_bytes(&pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    };
    let mips = Arc::new(
        texture
            .decode_verified_mips(1024, |_| Some(pixels.as_slice()))
            .unwrap(),
    );
    let textures = [
        TextureUsage::BaseColor,
        TextureUsage::MetallicRoughness,
        TextureUsage::Normal,
        TextureUsage::Emissive,
        TextureUsage::SpecularWeight,
        TextureUsage::SpecularColor,
        TextureUsage::Occlusion,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, usage)| TextureBinding {
        id: local(&format!("map{i}")),
        texture: reference(texture_version),
        usage,
        color_space: if matches!(
            usage,
            TextureUsage::BaseColor | TextureUsage::Emissive | TextureUsage::SpecularColor
        ) {
            ColorSpace::Srgb
        } else {
            ColorSpace::Linear
        },
        channels: match usage {
            TextureUsage::BaseColor => TextureChannels::Rgba,
            TextureUsage::Normal => TextureChannels::NormalRgbPositiveY,
            TextureUsage::MetallicRoughness => TextureChannels::RoughnessGreenMetallicBlue,
            TextureUsage::SpecularWeight => TextureChannels::Alpha,
            TextureUsage::Occlusion => TextureChannels::Red,
            _ => TextureChannels::Rgb,
        },
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.125, 0.],
            scale: [1.; 2],
            rotation: 0.1,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        },
    })
    .collect();
    let material = MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.8, 0.3, 0.1, 1.],
            metallic: 0.5,
            roughness: 0.4,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: PbrExtensions {
                ior: 1.7,
                specular_weight: 0.3,
                specular_color: [0.2, 1., 2.],
                ..Default::default()
            },
        },
        alpha: AlphaMode::Blend,
        double_sided: true,
        textures,
    };
    Source {
        version,
        model: Arc::new(model),
        other_owner: None,
        material_version,
        material,
        texture_version,
        texture,
        primitive: Some(primitive),
        mips: Some(mips),
        wrong_pin: false,
        geometry_reads: Cell::new(0),
        mip_reads: Cell::new(0),
    }
}
#[test]
fn sealed_model_shared_geometry_six_roles_ao_origin_and_actual_capacity() {
    let source = fixture(1e12);
    let plan = plan_model_trace_input(
        source.version,
        &source,
        ModelTraceBridgeOptions {
            coordinate_origin: [1e12, 0., 0.],
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    let forecast = plan.forecast().clone();
    assert_eq!(
        (
            forecast.meshes,
            forecast.instances,
            forecast.materials,
            forecast.textures,
            forecast.lights
        ),
        (1, 2, 2, 1, 1)
    );
    assert_eq!(source.geometry_reads.get(), 1);
    assert_eq!(source.mip_reads.get(), 1);
    let input = plan
        .build(forecast.managed_copy_peak_bytes, &|| false)
        .unwrap();
    assert!(input.retained_bytes().unwrap() <= forecast.requested_input_bytes);
    assert_eq!(input.source_origin(), [1e12, 0., 0.]);
    let scene = input.unconfigured_scene();
    assert_eq!(scene.instances[0].world[3][0], 0.);
    assert_eq!(scene.instances[1].world[3][0], 2.);
    assert_eq!(scene.instances[1].world[3][1], 0.5);
    assert_eq!(scene.materials[1].texture_bindings().count(), 6);
    assert!(
        scene.materials[1]
            .texture_bindings()
            .all(|(_, b)| b.texture == 0 && b.uv_set == 0 && b.transform.offset == [0.125, 0.])
    );
    assert_eq!(scene.materials[1].extensions.ior, 1.7);
    assert_eq!(
        input.checked_references(),
        &[(reference(source.texture_version), source.texture_version)]
    );
    match scene.lights[0] {
        TraceLight::Point {
            position,
            intensity,
            range,
        } => {
            assert_eq!(position, [2., 0.5, 0.]);
            assert_eq!(intensity, [2., 1., 0.5]);
            assert_eq!(range, Some(4.));
        }
        _ => panic!("wrong light"),
    }
    assert_ne!(
        scene.meshes[0].geometry.positions.as_ptr(),
        source.primitive.as_ref().unwrap().positions.as_ptr()
    );
    assert_eq!(
        scene.textures[0].authored_mips().unwrap()[0].bytes(),
        source.mips.as_ref().unwrap()[0].bytes()
    );
    assert_ne!(
        scene.textures[0].authored_mips().unwrap()[0]
            .bytes()
            .as_ptr(),
        source.mips.as_ref().unwrap()[0].bytes().as_ptr()
    );
    let camera = TraceCamera {
        position: [0., 0., 2.],
        target: [0.; 3],
        ..Default::default()
    };
    let environment = TraceEnvironment {
        pixels: vec![[0.; 3]],
        ..Default::default()
    };
    let configured = input.into_scene(camera, environment);
    assert_eq!(configured.default_camera, camera);
    assert_eq!(configured.environment.pixels, vec![[0.; 3]]);
}
#[test]
fn missing_proofs_wrong_whole_owner_pin_and_uv_never_fallback_to_block() {
    let mut source = fixture(0.);
    source.primitive = None;
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false)
            .err()
            .unwrap()
            .contains("proof")
    );
    let mut source = fixture(0.);
    source.mips = None;
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
    let mut source = fixture(0.);
    source.other_owner = Some(Arc::new(source.model.as_ref().clone()));
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
    let mut source = fixture(0.);
    source.wrong_pin = true;
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
    let mut source = fixture(0.);
    source.material.textures[0].uv_set = 3;
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
    let mut source = fixture(0.);
    source.material.textures[6].texture.asset = source.material_version.asset;
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
}
#[test]
fn metadata_and_copy_admission_precede_proof_or_deepcopy_and_cancel_preserves_source() {
    let source = fixture(0.);
    assert!(
        plan_model_trace_input(
            source.version,
            &source,
            ModelTraceBridgeOptions {
                metadata_limit_bytes: 1,
                ..Default::default()
            },
            &|| false
        )
        .is_err()
    );
    assert_eq!(source.geometry_reads.get(), 0);
    assert_eq!(source.mip_reads.get(), 0);
    let plan =
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).unwrap();
    let bound = plan.forecast().managed_copy_peak_bytes;
    assert!(plan.build(bound - 1, &|| false).is_err());
    let plan =
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).unwrap();
    let count = Cell::new(0);
    let result = plan.build(bound, &|| {
        count.set(count.get() + 1);
        count.get() > 5
    });
    assert!(result.is_err());
    assert_eq!(
        source.primitive.as_ref().unwrap().positions,
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
    );
}
#[test]
fn caller_planning_admission_refuses_before_projection_and_preserves_old_plan() {
    for refused_stage in [0, 1] {
        let source = fixture(0.);
        let before = source.model.clone();
        let calls = Cell::new(0);
        let result = plan_model_trace_recipe_input_with_admission(
            source.version,
            &source,
            Default::default(),
            &|| false,
            &mut |peak| {
                assert!(peak > 0);
                let stage = calls.get();
                calls.set(stage + 1);
                if stage == refused_stage {
                    Err("caller source/factory coexistence refused".into())
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(result, Err(ref e) if e == "caller source/factory coexistence refused"));
        assert_eq!(calls.get(), refused_stage + 1);
        assert_eq!(source.geometry_reads.get(), 0);
        assert_eq!(source.mip_reads.get(), 0);
        assert!(Arc::ptr_eq(&before, &source.model));
    }
    let source = fixture(0.);
    let old = plan_model_trace_recipe_input(source.version, &source, Default::default(), &|| false)
        .unwrap();
    let mut peaks = Vec::new();
    let covered = plan_model_trace_recipe_input_with_admission(
        source.version,
        &source,
        Default::default(),
        &|| false,
        &mut |peak| {
            peaks.push(peak);
            Ok(())
        },
    )
    .unwrap();
    assert!(peaks.len() >= 2);
    assert!(peaks.windows(2).all(|p| p[0] <= p[1]));
    assert_eq!(old.forecast(), covered.forecast());
}
#[test]
fn light_conversion_uses_only_kind_parameters_and_source_none_is_explicit() {
    let source = fixture(0.);
    let point = ProjectedModelLight {
        model: source.version,
        node: local("point"),
        light: local("point"),
        definition: PunctualLight::Point {
            color_linear: [1.; 3],
            intensity_candela: 1.,
            range_meters: None,
        },
        world: math::core::Affine3d::from_scale_rotation_translation(
            [0.; 3],
            [0., 0., 0., 1.],
            [2., 3., 4.],
        ),
    };
    assert!(light(&point, [0.; 3]).is_ok());
    let mut directional = point.clone();
    directional.definition = PunctualLight::Directional {
        color_linear: [1.; 3],
        illuminance_lux: 1.,
    };
    directional.world = math::core::Affine3d::from_scale_rotation_translation(
        [1.; 3],
        [0., 0., 0., 1.],
        [1e100, 0., 0.],
    );
    assert!(light(&directional, [0.; 3]).is_ok());
    let plan = plan_model_trace_input(
        source.version,
        &source,
        ModelTraceBridgeOptions {
            lights: ModelTraceLights::None,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(plan.forecast().lights, 0);
}
#[test]
fn spot_model_bridge_preserves_soft_edges_or_reports_precision_loss() {
    for (inner, outer, accepted) in [
        (0., 0.001, true),
        (0.2, 0.6, true),
        (0., 1e-5, false),
        (0.2, 0.200000001, false),
    ] {
        let mut source = fixture(0.);
        let definition = PunctualLight::Spot {
            color_linear: [1.; 3],
            intensity_candela: 2.,
            range_meters: Some(4.),
            inner_cone_angle_rad: inner,
            outer_cone_angle_rad: outer,
        };
        definition.validate().unwrap();
        Arc::make_mut(&mut source.model)
            .lighting
            .as_mut()
            .unwrap()
            .lights[0]
            .light = definition.clone();
        let result = plan_model_trace_input(
            source.version,
            &source,
            ModelTraceBridgeOptions::default(),
            &|| false,
        );
        if accepted {
            let plan = result.unwrap();
            let budget = plan.forecast().managed_copy_peak_bytes;
            let input = plan.build(budget, &|| false).unwrap();
            match &input.scene.lights[0] {
                TraceLight::Spot {
                    inner_angle,
                    outer_angle,
                    ..
                } => {
                    assert!(inner_angle < outer_angle);
                    assert!(inner_angle.cos() > outer_angle.cos());
                    assert_eq!(*inner_angle, inner as f32);
                    assert_eq!(*outer_angle, outer as f32);
                }
                _ => panic!("spot light changed kind"),
            }
        } else {
            let error = match result {
                Ok(_) => panic!("nonzero author penumbra was silently narrowed away"),
                Err(error) => error,
            };
            assert!(error.contains("Unsupported"), "{error}");
        }
        assert_eq!(
            source.model.lighting.as_ref().unwrap().lights[0].light,
            definition,
            "bridge must never rewrite author light angles"
        );
    }
}
#[test]
fn recipe_stage_studio_and_nonphysical_material_capabilities_are_explicit() {
    let mut settings = ProjectRecipeSettings::default();
    settings.stage = RecipeStage::None;
    settings.lighting = RecipeLighting::Source;
    assert_eq!(
        model_trace_recipe_lights(&settings).unwrap(),
        ModelTraceLights::Source
    );
    settings.lighting = RecipeLighting::None;
    assert_eq!(
        model_trace_recipe_lights(&settings).unwrap(),
        ModelTraceLights::None
    );
    settings.lighting = RecipeLighting::Studio;
    assert!(model_trace_recipe_lights(&settings).is_err());
    settings.lighting = RecipeLighting::None;
    settings.stage = RecipeStage::Floor;
    assert!(model_trace_recipe_lights(&settings).is_err());
    let mut source = fixture(0.);
    source.material.model = MaterialModel::Unlit { color: [1.; 4] };
    source
        .material
        .textures
        .retain(|b| b.usage == TextureUsage::BaseColor);
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false).is_err()
    );
}

#[test]
fn legal_small_projection_many_blocks_and_large_mip_chunks_reject_before_fingerprints() {
    let mut source = fixture(0.);
    let model = Arc::make_mut(&mut source.model);
    model.blocks[0].len = 4096 * 8;
    let p = &mut model.meshes[0].primitives[0];
    p.positions.count = 4096;
    p.positions.chunks.clear();
    p.texcoords[0].count = 4096;
    p.texcoords[0].chunks[0].offset = 0;
    p.texcoords[0].chunks[0].len = 4096 * 8;
    for i in 0..4096 {
        let role = format!("p{i}");
        model.blocks.push(DataBlock {
            role: role.clone(),
            blob: db::BlobId::for_bytes(b"valid virtual fixture role"),
            len: 12,
        });
        p.positions.chunks.push(BlobSpan {
            role,
            offset: 0,
            len: 12,
        });
    }
    model.validate().unwrap(); // Legal Domain descriptor, not malformed input used to get a cheap failure.
    let failure = plan_model_trace_input(
        source.version,
        &source,
        ModelTraceBridgeOptions {
            metadata_limit_bytes: 512 * 1024,
            ..Default::default()
        },
        &|| false,
    )
    .err()
    .unwrap();
    assert!(failure.contains("metadata budget"));
    assert_eq!(source.geometry_reads.get(), 0);
    assert_eq!(source.mip_reads.get(), 0);
    let mut source = fixture(0.);
    source.texture.blocks[0].len = 4;
    source.texture.mips[0].width = 64;
    source.texture.mips[0].height = 64;
    source.texture.mips[0].chunks = vec![
        BlobSpan {
            role: "pixels".into(),
            offset: 0,
            len: 4
        };
        4096
    ];
    source.texture.validate().unwrap();
    let failure = plan_model_trace_input(
        source.version,
        &source,
        ModelTraceBridgeOptions {
            metadata_limit_bytes: 512 * 1024,
            ..Default::default()
        },
        &|| false,
    )
    .err()
    .unwrap();
    assert!(failure.contains("descriptor validation/fingerprint metadata budget"));
    assert_eq!(source.mip_reads.get(), 0);
}
#[test]
fn source_light_limit_counts_placements_not_definitions_and_none_does_not_project_lights() {
    let mut source = fixture(0.);
    let model = Arc::make_mut(&mut source.model);
    model.lighting.as_mut().unwrap().bindings.clear();
    for i in 0..257 {
        let id = local(&format!("lamp{i}"));
        model.nodes.push(ModelNode {
            id: id.clone(),
            name: "placement".into(),
            parent: None,
            transform: Transform::default(),
            mesh: None,
        });
        model
            .lighting
            .as_mut()
            .unwrap()
            .bindings
            .push(cell_3d::light::ModelLightBinding {
                node: id,
                light: local("point"),
            });
    }
    model.validate().unwrap();
    assert!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false)
            .err()
            .unwrap()
            .contains("trace analytic placement bound")
    );
    assert_eq!(
        plan_model_trace_input(
            source.version,
            &source,
            ModelTraceBridgeOptions {
                lights: ModelTraceLights::None,
                ..Default::default()
            },
            &|| false
        )
        .unwrap()
        .forecast()
        .lights,
        0
    );
    let model = Arc::make_mut(&mut source.model);
    model.lighting.as_mut().unwrap().bindings.truncate(33);
    model.validate().unwrap();
    assert_eq!(
        plan_model_trace_input(source.version, &source, Default::default(), &|| false)
            .unwrap()
            .forecast()
            .lights,
        33
    );
}

#[test]
fn configured_input_moves_hdr_and_preserves_owner_provenance_and_array_allocations() {
    let source = fixture(1e12);
    let plan = plan_model_trace_input(
        source.version,
        &source,
        ModelTraceBridgeOptions {
            coordinate_origin: [1e12, 0., 0.],
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    let forecast = plan.forecast().clone();
    let input = plan
        .build(forecast.managed_copy_peak_bytes, &|| false)
        .unwrap();
    let old_bytes = input.retained_bytes().unwrap();
    let old_environment_bytes =
        input.unconfigured_scene().environment.pixels.capacity() * size_of::<[f32; 3]>();
    let meshes = input.unconfigured_scene().meshes.as_ptr();
    let positions = input.unconfigured_scene().meshes[0]
        .geometry
        .positions
        .as_ptr();
    let materials = input.unconfigured_scene().materials.as_ptr();
    let mips = input.unconfigured_scene().textures[0]
        .authored_mips()
        .unwrap()
        .as_ptr();
    let pixel_bytes = input.unconfigured_scene().textures[0]
        .authored_mips()
        .unwrap()[0]
        .bytes()
        .as_ptr();
    let instances = input.instance_sources().as_ptr();
    let geometry = input.geometry_sources().as_ptr();
    let material_sources = input.material_sources().as_ptr();
    let textures = input.texture_sources().as_ptr();
    let references = input.checked_references().as_ptr();
    let owner_count = Arc::strong_count(&source.model);
    let camera = TraceCamera {
        position: [2., 3., 4.],
        target: [0.; 3],
        ..Default::default()
    };
    let environment = TraceEnvironment {
        width: 32,
        height: 16,
        pixels: vec![[16., 0.5, 4.]; 512],
        intensity: 2.,
        rotation: 0.3,
    };
    let hdr_pointer = environment.pixels.as_ptr();
    let hdr_bytes = environment.pixels.capacity() * size_of::<[f32; 3]>();
    let configured = input.configure(camera, environment);
    assert_eq!(configured.scene().default_camera, camera);
    assert_eq!(configured.source_origin(), [1e12, 0., 0.]);
    assert_eq!(configured.model(), source.version);
    assert_eq!(configured.scene().meshes.as_ptr(), meshes);
    assert_eq!(
        configured.scene().meshes[0].geometry.positions.as_ptr(),
        positions
    );
    assert_eq!(configured.scene().materials.as_ptr(), materials);
    assert_eq!(
        configured.scene().textures[0]
            .authored_mips()
            .unwrap()
            .as_ptr(),
        mips
    );
    assert_eq!(
        configured.scene().textures[0].authored_mips().unwrap()[0]
            .bytes()
            .as_ptr(),
        pixel_bytes
    );
    assert_eq!(configured.instance_sources().as_ptr(), instances);
    assert_eq!(configured.geometry_sources().as_ptr(), geometry);
    assert_eq!(configured.material_sources().as_ptr(), material_sources);
    assert_eq!(configured.texture_sources().as_ptr(), textures);
    assert_eq!(configured.checked_references().as_ptr(), references);
    assert_eq!(configured.scene().environment.pixels.as_ptr(), hdr_pointer);
    assert_eq!(Arc::strong_count(&source.model), owner_count);
    assert_eq!(
        configured.retained_bytes().unwrap(),
        old_bytes - old_environment_bytes + hdr_bytes
    );
    assert!(configured.retained_bytes().unwrap() > forecast.requested_input_bytes);
    let model = source.version;
    let weak = Arc::downgrade(&source.model);
    drop(source);
    assert!(
        weak.upgrade().is_some(),
        "configured wrapper retains the exact whole Model owner"
    );
    assert_eq!(configured.instance_sources()[0].model, model);
    drop(configured);
    assert!(weak.upgrade().is_none());
}

#[test]
fn public_texture_metadata_forecast_counts_chunks_and_checks_cancel_before_getters() {
    let source = fixture(0.);
    let small = estimate_texture_descriptor_scratch(&source.texture, &|| false).unwrap();
    let mut larger = source.texture.clone();
    larger.mips[0].width = 64;
    larger.mips[0].height = 64;
    larger.mips[0].chunks = vec![larger.mips[0].chunks[0].clone(); 1024];
    larger.validate().unwrap();
    assert!(estimate_texture_descriptor_scratch(&larger, &|| false).unwrap() > small);
    assert!(estimate_texture_descriptor_scratch(&source.texture, &|| true).is_err());
    let empty = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: source.texture.format,
        origin: source.texture.origin,
        blocks: vec![],
        mips: vec![],
    };
    assert!(estimate_texture_descriptor_scratch(&empty, &|| true).is_err());
    assert_eq!(source.geometry_reads.get(), 0);
    assert_eq!(source.mip_reads.get(), 0);
}

#[path = "model_bridge_interactive_texture_tests.rs"]
mod interactive_texture_tests;
