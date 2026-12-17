//! Formal release bytes exercise the worker/main ownership and cancellation boundary.
use super::*;
use crate::package::{self, FileRangeSource};
use cell_3d::{asset::*, document::*, projection::ResourceVersion};
use cell_release::*;
use cell_storage::OperationContext;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cell-cpu-candidate-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, bytes: &[u8]) -> PathBuf {
        let path = self.0.join("prepared.cellapp");
        std::fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn key(byte: u8) -> ResourceKey {
    ResourceKey {
        source_project: db::ProjectId::from_bytes([1; 16]).unwrap(),
        asset: db::AssetId::from_bytes([byte; 16]).unwrap(),
        revision: db::AssetRevisionId::from_bytes([byte + 1; 16]).unwrap(),
    }
}
fn version(key: &ResourceKey) -> ResourceVersion {
    ResourceVersion {
        asset: key.asset,
        revision: key.revision,
    }
}
fn chunk(id: &str, role: ChunkRole, bytes: Vec<u8>) -> ChunkInput {
    ChunkInput {
        id: id.into(),
        role,
        codec: ChunkCodec::Deflate,
        bytes,
    }
}
fn variant(ids: &[String]) -> ResourceVariant {
    ResourceVariant {
        id: "native".into(),
        target_profile: "native".into(),
        requires: vec![],
        payload_chunks: ids.to_vec(),
        fallback_order: 0,
    }
}
fn record(key: ResourceKey, kind: &str, codec: &str, chunk: &str) -> ResourceRecord {
    ResourceRecord {
        key,
        kind: kind.into(),
        domain_codec: DomainCodec {
            id: codec.into(),
            version: 1,
        },
        runtime_descriptor_chunk: chunk.into(),
        behavior: None,
        constructor_bindings: vec![],
        dependencies: vec![],
        variants: vec![],
    }
}
/// The existing camera scene plus canonical generated geometry/material/texture bytes.
/// A raw binary tests assembly retention independently of a media/device decoder.
fn release_fixture(corrupt_raw_part: bool) -> (Vec<u8>, Vec<u8>) {
    let original = package::tests::native_camera_fixture();
    let context = OperationContext::default();
    let reader = ReleaseReader::open(
        SliceSource(&original),
        0,
        original.len() as u64,
        Default::default(),
        &context,
    )
    .unwrap();
    let loaded = package::load(reader, "", &crate::native::capabilities()).unwrap();
    let mut manifest = loaded.manifest.clone();
    let LoadedDomain::Scene(data) = &loaded.resources[&key(2)].domain else {
        panic!("formal scene fixture");
    };
    let mut scene = data.to_scene().unwrap();
    let material_key = key(12);
    let texture_key = key(14);
    let binary_key = key(16);
    let entity = scene.roots[0];
    let cube = SceneComponentId::from_bytes([172; 16]).unwrap();
    let mut parameters = cell_3d::parametric::CubeMesh::default();
    parameters.surface.material = Some(AssetRef {
        asset: material_key.asset,
        revision: Some(material_key.revision),
    });
    scene
        .entities
        .get_mut(&entity)
        .unwrap()
        .components
        .push(cube);
    scene.components.insert(
        cube,
        SceneComponent {
            id: cube,
            entity,
            kind: SceneComponentKind::CubeMesh(parameters),
        },
    );
    let scene =
        cell_3d::runtime::scene_data::SceneRuntimeData::from_scene(&scene, &BTreeMap::new())
            .unwrap();
    let mut material = AssetDocument::decode(include_bytes!(
        "../../../../three_d/tests/fixtures/material-v1.json"
    ))
    .unwrap();
    let AssetData::Material(value) = &mut material.data else {
        panic!("canonical material");
    };
    value.textures.push(TextureBinding {
        id: LocalId::new("texture:base").unwrap(),
        texture: AssetRef {
            asset: texture_key.asset,
            revision: Some(texture_key.revision),
        },
        usage: TextureUsage::BaseColor,
        color_space: ColorSpace::Srgb,
        channels: TextureChannels::Rgba,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    });
    let texture = AssetDocument::decode(include_bytes!(
        "../../../../three_d/tests/fixtures/texture-v1.json"
    ))
    .unwrap();
    let raw = b"one immutable source assembled from several verified parts".to_vec();
    let metadata = cell_resources::runtime_source::RawRuntimeSource::for_bytes(
        "media.binary",
        &raw,
        11,
        Default::default(),
    )
    .unwrap();
    let ranges = metadata.ranges(Default::default()).unwrap();
    let part_ids = (0..ranges.len())
        .map(|index| format!("part-{index}"))
        .collect::<Vec<_>>();
    let mut scene_record = record(
        key(2),
        "scene",
        cell_3d::runtime::scene_data::SCENE_RUNTIME_SCHEMA,
        "scene",
    );
    scene_record.dependencies.push(material_key.clone());
    let mut material_record = record(material_key, "material", "cell.material", "material");
    material_record.dependencies.push(texture_key.clone());
    let mut texture_record = record(texture_key, "texture", "cell.texture", "texture");
    texture_record.variants.push(variant(&["pixels".into()]));
    let mut binary_record = record(
        binary_key,
        "binary",
        cell_resources::runtime_source::RAW_RUNTIME_SOURCE_SCHEMA_ID,
        "raw",
    );
    binary_record.variants.push(variant(&part_ids));
    manifest.resources = vec![scene_record, material_record, texture_record, binary_record];
    // Match the publisher's eager prepared set after expanding the camera-only
    // fixture: Scene -> Material -> Texture must all be ready at startup.
    manifest.startup_set = manifest
        .resources
        .iter()
        .map(|resource| resource.key.clone())
        .collect();
    manifest.chunks.clear();
    manifest.runtime_contract.required_domain_codecs = manifest
        .resources
        .iter()
        .map(|resource| resource.domain_codec.clone())
        .collect();
    let mut chunks = vec![
        chunk(
            "scene",
            ChunkRole::RuntimeDescriptor,
            scene.encode(Default::default()).unwrap(),
        ),
        chunk(
            "material",
            ChunkRole::RuntimeDescriptor,
            material.encode().unwrap(),
        ),
        chunk(
            "texture",
            ChunkRole::RuntimeDescriptor,
            texture.encode().unwrap(),
        ),
        chunk(
            "pixels",
            ChunkRole::RuntimePayload,
            include_bytes!("../../../../three_d/tests/fixtures/pixels-v1.bin").to_vec(),
        ),
        chunk(
            "raw",
            ChunkRole::RuntimeDescriptor,
            metadata.encode(Default::default()).unwrap(),
        ),
    ];
    for (index, range) in ranges.into_iter().enumerate() {
        let mut part = raw[range].to_vec();
        if corrupt_raw_part && index == 0 {
            part[0] ^= 1;
        }
        chunks.push(chunk(&part_ids[index], ChunkRole::RuntimePayload, part));
    }
    (
        encode_package(manifest, chunks, &Default::default(), &context).unwrap(),
        raw,
    )
}
fn load_file(path: &std::path::Path, context: OperationContext) -> LoadedPackage<FileRangeSource> {
    package::open_file_with_context(path, "", &crate::native::capabilities(), context).unwrap()
}

#[test]
fn effect_audio_requires_its_own_exact_edge_and_shares_the_verified_source() {
    use cell_3d::{effects::ops::ParticlePreset, runtime::scene_data::SceneRuntimeData};
    use cell_resources::runtime_source::{RAW_RUNTIME_SOURCE_SCHEMA_ID, RawRuntimeSource};

    fn open(bytes: &[u8]) -> std::result::Result<LoadedPackage<SliceSource<'_>>, String> {
        let reader = ReleaseReader::open(
            SliceSource(bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        package::load(reader, "native", &BTreeSet::new())
    }
    let original = package::tests::native_camera_fixture();
    let loaded = open(&original).unwrap();
    let LoadedDomain::Scene(data) = &loaded.resources[&key(2)].domain else {
        unreachable!()
    };
    let mut scene = data.to_scene().unwrap();
    let mut manifest = loaded.manifest;
    manifest.chunks.clear();
    let fx = key(4);
    let sound = key(6);
    let other = ResourceKey {
        revision: key(8).revision,
        ..sound.clone()
    };
    let entity = scene.roots[0];
    let transform = scene.entities[&entity].components[0];
    let component = SceneComponentId::from_bytes([75; 16]).unwrap();
    scene
        .entities
        .get_mut(&entity)
        .unwrap()
        .components
        .push(component);
    scene.components.insert(
        component,
        SceneComponent {
            id: component,
            entity,
            kind: SceneComponentKind::Effect(EffectComponent {
                effect: AssetRef {
                    asset: fx.asset,
                    revision: Some(fx.revision),
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors: BTreeMap::from([(
                    LocalId::new("origin").unwrap(),
                    EffectAnchorBinding {
                        target: EffectTarget::Scene {
                            scene: key(2).asset,
                            entity,
                            component: transform,
                            instance_path: vec![],
                            model_node: None,
                        },
                        offset: Default::default(),
                    },
                )]),
                clock: EffectClockBinding::Scene {
                    group: LocalId::new("fx").unwrap(),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            }),
        },
    );
    let scene = SceneRuntimeData::from_scene(&scene, &BTreeMap::new()).unwrap();
    manifest.resources[0].dependencies.push(fx.clone());
    let encode = |track: AssetRef, additional: Option<AssetRef>, dependencies: Vec<ResourceKey>| {
        let mut manifest = manifest.clone();
        let mut chunks = vec![chunk(
            "scene",
            ChunkRole::RuntimeDescriptor,
            scene.encode(Default::default()).unwrap(),
        )];
        let mut effect = record(fx.clone(), "cell.effect", "cell.effect", "fx");
        effect.dependencies = dependencies;
        manifest.resources.push(effect);
        // The audio records come after their consumer. Decoding is lazy, so
        // distinct encoded byte strings suffice for the identity assertions.
        for (audio, name) in [(sound.clone(), "selected"), (other.clone(), "other")] {
            let mut source = record(audio, "audio", RAW_RUNTIME_SOURCE_SCHEMA_ID, name);
            let part = format!("{name}-part");
            source.variants.push(variant(std::slice::from_ref(&part)));
            manifest.resources.push(source);
            let raw =
                RawRuntimeSource::for_bytes("media.audio", name.as_bytes(), 64, Default::default())
                    .unwrap();
            chunks.push(chunk(
                name,
                ChunkRole::RuntimeDescriptor,
                raw.encode(Default::default()).unwrap(),
            ));
            chunks.push(chunk(
                &part,
                ChunkRole::RuntimePayload,
                name.as_bytes().to_vec(),
            ));
        }
        manifest
            .startup_set
            .extend([fx.clone(), sound.clone(), other.clone()]);
        manifest.runtime_contract.required_domain_codecs.extend([
            manifest.resources[1].domain_codec.clone(),
            manifest.resources[2].domain_codec.clone(),
        ]);
        let mut definition = ParticlePreset::Fountain.build("Soundtrack");
        definition.preview_audio = Some(track);
        if let Some(clip) = additional {
            definition.sounds.push(cell_3d::effects::EffectSound {
                id: LocalId::new("voice").unwrap(),
                name: "讲解".into(),
                clip,
                volume: 0.25,
                looping: true,
            });
        }
        chunks.push(chunk(
            "fx",
            ChunkRole::RuntimeDescriptor,
            AssetDocument::new(AssetData::Effect(definition))
                .encode()
                .unwrap(),
        ));
        encode_package(
            manifest,
            chunks,
            &Default::default(),
            &OperationContext::default(),
        )
        .unwrap()
    };
    let exact = AssetRef {
        asset: sound.asset,
        revision: Some(sound.revision),
    };
    for (track, edges) in [
        (
            AssetRef {
                revision: None,
                ..exact
            },
            vec![sound.clone()],
        ),
        (exact, vec![]),
        (exact, vec![other.clone()]),
        (
            AssetRef {
                asset: key(2).asset,
                revision: Some(key(2).revision),
            },
            vec![key(2)],
        ),
    ] {
        assert!(
            open(&encode(track, None, edges))
                .err()
                .unwrap()
                .contains("特效音轨")
        );
    }
    let second = AssetRef {
        asset: other.asset,
        revision: Some(other.revision),
    };
    assert!(
        open(&encode(exact, Some(second), vec![sound.clone()]))
            .err()
            .unwrap()
            .contains("特效音轨")
    );
    let bytes = encode(exact, Some(second), vec![sound.clone(), other.clone()]);
    let loaded = open(&bytes).unwrap();
    let prepared = pollster::block_on(
        loaded.prepare_player(&eui::WidgetFactoryRegistry::new(), Default::default()),
    )
    .unwrap();
    assert_eq!(prepared.effects[&asset_key(&fx)].preview_audio, Some(exact));
    assert_eq!(prepared.effects[&asset_key(&fx)].sounds[0].clip, second);
    assert!(!prepared.frozen.floating.contains_key(&sound.asset));
    let Some(EncodedAudio::Shared(bytes)) = &prepared.frozen.assets[&asset_key(&sound)].audio
    else {
        panic!("missing shared effect audio")
    };
    let scene = &prepared.scenes[&prepared.frozen.root].source;
    assert_eq!(scene.audios.len(), 2);
    assert_eq!(scene.audios[&version(&other)].as_ref(), b"other");
    assert!(Arc::ptr_eq(&scene.audios[&version(&sound)], bytes));
    assert!(Arc::ptr_eq(
        loaded.resources[&sound].raw_source.as_ref().unwrap(),
        bytes
    ));
}

#[test]
fn worker_scene_geometry_and_mips_are_consumed_once_by_main_finish() {
    fn assert_send<T: Send>() {}
    assert_send::<CpuPreparedPackage<FileRangeSource>>();
    let fixture = Fixture::new();
    let path = fixture.write(&release_fixture(false).0);
    let package = load_file(&path, Default::default());
    let main_thread = std::thread::current().id();
    let (candidate, worker_thread) = std::thread::spawn(move || {
        (
            pollster::block_on(package.into_cpu_candidate(Default::default())).unwrap(),
            std::thread::current().id(),
        )
    })
    .join()
    .unwrap();
    assert_ne!(main_thread, worker_thread);
    let root = asset_key(&key(2));
    let source = candidate.scene.scenes[&root].source.clone();
    let cache = source.prepared.cache.clone().unwrap();
    let prepared_count = cache.stats().preparations;
    assert!(
        prepared_count >= 2,
        "generated geometry and real texture mips prepared on worker"
    );
    let generated_key = source.projection.generated.keys().next().unwrap();
    let geometry = source.prepared.generated(generated_key).unwrap();
    let texture_version = version(&key(14));
    let mips = source
        .prepared
        .mips(texture_version, &source.textures[&texture_version])
        .unwrap();
    let registry = eui::WidgetFactoryRegistry::new();
    let prepared = pollster::block_on(candidate.finish(&registry, Default::default())).unwrap();
    assert!(Arc::ptr_eq(&source, &prepared.scenes[&root].source));
    assert_eq!(
        cache.stats().preparations,
        prepared_count,
        "main finish did not prepare Scene CPU resources again"
    );
    assert!(Arc::ptr_eq(
        &geometry,
        &prepared.scenes[&root]
            .source
            .prepared
            .generated(generated_key)
            .unwrap()
    ));
    assert!(Arc::ptr_eq(
        &mips,
        &prepared.scenes[&root]
            .source
            .prepared
            .mips(texture_version, &source.textures[&texture_version])
            .unwrap()
    ));
    let direct = load_file(&path, Default::default());
    let direct = pollster::block_on(direct.prepare_player(&registry, Default::default())).unwrap();
    assert_eq!(prepared.frozen.root, direct.frozen.root);
    assert_eq!(prepared.entry, direct.entry);
    assert_eq!(
        source.source_identity,
        direct.scenes[&root].source.source_identity
    );
    assert_eq!(
        source.projection.draws.len(),
        direct.scenes[&root].source.projection.draws.len()
    );
    assert!(prepared.installation.as_ref().unwrap().is_active());
}
#[test]
fn cancellation_keeps_owned_cpu_sources_and_credits_until_candidate_is_discarded() {
    let fixture = Fixture::new();
    let path = fixture.write(&release_fixture(false).0);
    let context = OperationContext::default();
    let candidate =
        pollster::block_on(load_file(&path, context.clone()).into_cpu_candidate(context.clone()))
            .unwrap();
    let source = Arc::downgrade(&candidate.scene.scenes[&asset_key(&key(2))].source);
    let admission = Arc::downgrade(&candidate.package.admission);
    context.cancellation.cancel();
    assert!(source.upgrade().is_some());
    assert!(
        admission.upgrade().is_some(),
        "cancel is not an early budget refund"
    );
    assert!(
        pollster::block_on(
            candidate.finish(&eui::WidgetFactoryRegistry::new(), Default::default())
        )
        .is_err()
    );
    assert!(source.upgrade().is_none());
    assert!(admission.upgrade().is_none());
}
#[test]
fn existing_worker_discards_stale_complete_cpu_candidate_before_starting_replacement() {
    let fixture = Fixture::new();
    let path = fixture.write(&release_fixture(false).0);
    let (entered, observed) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (ready, completed) = mpsc::channel();
    let wake: eui_winit::HostWaker = Arc::new(move || {
        let _ = ready.send(());
    });
    let mut loading = crate::loading::LoadingController::new(
        move |job| {
            let package = load_file(&job.path, job.context.clone());
            let candidate = pollster::block_on(package.into_cpu_candidate(job.context))?;
            entered
                .send((
                    job.generation,
                    Arc::downgrade(&candidate.scene.scenes[&asset_key(&key(2))].source),
                    Arc::downgrade(&candidate.package.admission),
                ))
                .unwrap();
            gate.recv().unwrap();
            Ok(candidate)
        },
        Arc::new(Mutex::new(Some(wake))),
    );
    let a = loading.schedule(path.clone(), String::new()).unwrap();
    let (generation, old_source, old_admission) =
        observed.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(generation, a);
    let b = loading.schedule(path, String::new()).unwrap();
    assert!(old_source.upgrade().is_some());
    assert!(old_admission.upgrade().is_some());
    release.send(()).unwrap();
    let (generation, new_source, new_admission) =
        observed.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(generation, b);
    assert!(old_source.upgrade().is_none());
    assert!(
        old_admission.upgrade().is_none(),
        "old candidate dropped before another full candidate is handed off"
    );
    release.send(()).unwrap();
    completed.recv_timeout(Duration::from_secs(10)).unwrap();
    let result = loading.take_current().unwrap();
    assert_eq!(result.generation, b);
    let input = pollster::block_on(
        result
            .result
            .unwrap()
            .finish(&eui::WidgetFactoryRegistry::new(), Default::default()),
    )
    .unwrap();
    assert!(new_source.upgrade().is_some());
    assert!(new_admission.upgrade().is_some());
    drop(input);
    assert!(new_source.upgrade().is_none());
    assert!(new_admission.upgrade().is_none());
}
#[test]
fn raw_assembly_releases_parts_only_after_the_existing_integrity_gate_succeeds() {
    let fixture = Fixture::new();
    let (bytes, expected) = release_fixture(false);
    let path = fixture.write(&bytes);
    let loaded = load_file(&path, Default::default());
    let binary = &loaded.resources[&key(16)];
    assert_eq!(binary.raw_source.as_deref(), Some(expected.as_slice()));
    assert!(
        binary.payloads.is_empty(),
        "only unused verified raw parts are released"
    );
    assert!(
        !loaded.resources[&key(14)].payloads.is_empty(),
        "typed texture payloads are still required"
    );
    assert!(
        loaded.admission.credits() > expected.len() as u64,
        "steady-state release does not weaken conservative admission"
    );
    loaded.verify_all().unwrap();
    let corrupt = fixture.0.join("bad-parts.cellapp");
    std::fs::write(&corrupt, release_fixture(true).0).unwrap();
    assert!(
        package::open_file(&corrupt, "", &crate::native::capabilities()).is_err(),
        "container hashes cannot hide a bad ordered raw part"
    );
}
