#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::{cell::Cell, collections::BTreeMap, rc::Rc, sync::Arc};

use cell_3d::asset::{ElementFormat, ModelAsset, ResourceDraftData};
use cell_3d_tools::{
    BlobSink, DependencyRequest, ImportControl, ImportDraft, ImportError, ImportFuture,
    ImportOptions, ImportResult, SourceFile, SourceFileKind, SourceResolver, import_animated_gltf,
    import_static_gltf,
};
use cell_id::SequenceIdGenerator;
use db::BlobId;
use serde_json::{Value, json};

#[derive(Default)]
struct MemoryResolver {
    files: BTreeMap<String, Arc<[u8]>>,
    requests: Vec<DependencyRequest>,
    cancel_after_read: Option<Rc<Cell<bool>>>,
}

impl MemoryResolver {
    fn insert(&mut self, path: &str, bytes: Vec<u8>) {
        self.files.insert(path.into(), bytes.into());
    }
}

impl SourceResolver for MemoryResolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            self.requests.push(request.clone());
            let bytes = self.files.get(&request.path).cloned().ok_or_else(|| {
                ImportError::Resolver(format!("missing fixture {}", request.path))
            })?;
            if bytes.len() as u64 > request.max_bytes {
                return Err(ImportError::Budget("fixture dependency admission"));
            }
            if let Some(cancelled) = &self.cancel_after_read {
                cancelled.set(true);
            }
            Ok(bytes)
        })
    }
}

#[derive(Default)]
struct MemorySink {
    blobs: BTreeMap<BlobId, Vec<u8>>,
    writes: usize,
    written_bytes: u64,
}

impl BlobSink for MemorySink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let id = BlobId::for_bytes(bytes);
            self.blobs.insert(id, bytes.to_vec());
            self.writes += 1;
            self.written_bytes += bytes.len() as u64;
            Ok(id)
        })
    }
}

fn import(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut MemoryResolver,
    sink: &mut MemorySink,
) -> ImportResult<ImportDraft> {
    pollster::block_on(import_static_gltf(
        root,
        options,
        resolver,
        sink,
        &mut SequenceIdGenerator::new(7),
        &ImportControl::default(),
    ))
}

fn import_animated(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut MemoryResolver,
    sink: &mut MemorySink,
) -> ImportResult<ImportDraft> {
    pollster::block_on(import_animated_gltf(
        root,
        options,
        resolver,
        sink,
        &mut SequenceIdGenerator::new(7),
        &ImportControl::default(),
    ))
}

fn triangle() -> (Value, Vec<u8>) {
    let positions = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.];
    let mut bytes: Vec<u8> = positions.into_iter().flat_map(f32::to_le_bytes).collect();
    bytes.extend([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    let document = json!({
        "asset": { "version": "2.0", "generator": "Cell static import regression fixture" },
        "scene": 0,
        "scenes": [{ "name": "Triangle scene", "nodes": [0] }],
        "nodes": [{ "name": "Triangle", "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "mode": 4 }] }],
        "buffers": [{ "byteLength": bytes.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 6, "target": 34963 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    (document, bytes)
}

fn glb(document: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let padded_bin_len = (bin.len() + 3) & !3;
    let total = 12 + 8 + json.len() + 8 + padded_bin_len;
    let mut result = Vec::with_capacity(total);
    result.extend_from_slice(b"glTF");
    result.extend_from_slice(&2_u32.to_le_bytes());
    result.extend_from_slice(&(total as u32).to_le_bytes());
    result.extend_from_slice(&(json.len() as u32).to_le_bytes());
    result.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
    result.extend_from_slice(&json);
    result.extend_from_slice(&(padded_bin_len as u32).to_le_bytes());
    result.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
    result.extend_from_slice(bin);
    result.resize(total, 0);
    result
}

#[test]
fn gltf_spot_light_imports_as_typed_model_light() {
    let (mut document, bytes) = triangle();
    document["extensionsUsed"] = json!(["KHR_lights_punctual"]);
    document["extensions"] = json!({"KHR_lights_punctual": {"lights": [{
        "type": "spot", "color": [1.0, 0.5, 0.25], "intensity": 700.0,
        "range": 15.0, "spot": {"innerConeAngle": 0.2, "outerConeAngle": 0.5}
    }]}});
    document["nodes"][0]["extensions"] = json!({"KHR_lights_punctual": {"light": 0}});
    let mut resolver = MemoryResolver::default();
    let mut sink = MemorySink::default();
    let draft = import(
        &glb(&document, &bytes),
        &ImportOptions::new("spot", "spot.glb"),
        &mut resolver,
        &mut sink,
    )
    .unwrap();
    let model = draft
        .assets
        .iter()
        .find_map(|asset| match &asset.document.data {
            ResourceDraftData::Model(model) => Some(model),
            _ => None,
        })
        .unwrap();
    let lighting = model.lighting.as_ref().unwrap();
    assert_eq!(lighting.bindings.len(), 1);
    assert!(matches!(
        lighting.lights[0].light,
        cell_3d::light::PunctualLight::Spot {
            intensity_candela: 700.0,
            range_meters: Some(15.0),
            ..
        }
    ));
}

#[test]
fn animated_glb_publishes_a_node_trs_animation_asset() {
    let (mut document, mut bytes) = triangle();
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    let time_offset = bytes.len();
    bytes.extend([0_f32, 1.].into_iter().flat_map(f32::to_le_bytes));
    let value_offset = bytes.len();
    bytes.extend(
        [0_f32, 0., 0., 1., 2., 3.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    document["bufferViews"] = json!([
        { "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 },
        { "buffer": 0, "byteOffset": 36, "byteLength": 6, "target": 34963 },
        { "buffer": 0, "byteOffset": time_offset, "byteLength": 8 },
        { "buffer": 0, "byteOffset": value_offset, "byteLength": 24 }
    ]);
    document["accessors"] = json!([
        { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
        { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" },
        { "bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
        { "bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3", "min": [0, 0, 0], "max": [1, 2, 3] }
    ]);
    document["animations"] = json!([{"name":"Move","samplers":[{"input":2,"output":3,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]);
    document["buffers"][0]["byteLength"] = json!(bytes.len());
    let root = glb(&document, &bytes);
    let mut resolver = MemoryResolver::default();
    let mut sink = MemorySink::default();
    let draft = import_animated(
        &root,
        &ImportOptions::new("animated-test", "move.glb"),
        &mut resolver,
        &mut sink,
    )
    .unwrap();
    let animation = draft
        .assets
        .iter()
        .find_map(|asset| match &asset.document.data {
            ResourceDraftData::Animation(animation) => Some(animation),
            _ => None,
        })
        .expect("animation candidate");
    assert_eq!(animation.clip.name, "Move");
    let animation_candidate = draft
        .assets
        .iter()
        .find(|asset| matches!(asset.document.data, ResourceDraftData::Animation(_)))
        .unwrap();
    assert_eq!(animation_candidate.name, animation.clip.name);
    assert_eq!(animation.clip.tracks.len(), 1);
    let animation_key = draft
        .assets
        .iter()
        .find(|asset| matches!(asset.document.data, ResourceDraftData::Animation(_)))
        .unwrap()
        .key
        .clone();
    assert_eq!(draft.prefab.document.schema_version, 1);
    assert_eq!(draft.prefab.document.animation_count, 1);
    assert_eq!(draft.prefab.animation_keys, [animation_key]);
    assert_eq!(draft.importer.profile, "cell.gltf-animated-v1");

    // Display names are clip metadata, not paths or identities. Duplicate names
    // and non-ASCII/path-like source names must keep distinct source identities.
    let mut named = document["animations"][0].clone();
    named["name"] = json!("进气 / Intake");
    let mut unnamed = named.clone();
    unnamed.as_object_mut().unwrap().remove("name");
    document["animations"] = json!([named.clone(), named, unnamed]);
    let multiple = import_animated(
        &glb(&document, &bytes),
        &ImportOptions::new("animated-test", "move.glb"),
        &mut MemoryResolver::default(),
        &mut MemorySink::default(),
    )
    .unwrap();
    let clips: Vec<_> = multiple
        .assets
        .iter()
        .filter_map(|asset| {
            if let ResourceDraftData::Animation(animation) = &asset.document.data {
                assert_eq!(asset.name, animation.clip.name);
                Some((asset.key.clone(), asset.name.as_str()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        clips.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
        ["进气 / Intake", "进气 / Intake", "Unnamed Clip"]
    );
    assert_eq!(
        clips
            .iter()
            .map(|(key, _)| key)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
}

#[test]
fn skinned_glb_publishes_current_joint_and_weight_streams() {
    let (mut document, mut bytes) = triangle();
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    let joints_offset = bytes.len();
    for _ in 0..3 {
        bytes.extend([0_u16, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes));
    }
    let weights_offset = bytes.len();
    for _ in 0..3 {
        bytes.extend([1_f32, 0., 0., 0.].into_iter().flat_map(f32::to_le_bytes));
    }
    document["nodes"] = json!([{"name":"Mesh","mesh":0,"skin":0},{"name":"Joint"}]);
    document["scenes"][0]["nodes"] = json!([0, 1]);
    document["skins"] = json!([{"joints":[1]}]);
    document["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(2);
    document["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(3);
    document["bufferViews"] = json!([
        { "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 },
        { "buffer": 0, "byteOffset": 36, "byteLength": 6, "target": 34963 },
        { "buffer": 0, "byteOffset": joints_offset, "byteLength": 24, "target": 34962 },
        { "buffer": 0, "byteOffset": weights_offset, "byteLength": 48, "target": 34962 }
    ]);
    document["accessors"] = json!([
        { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
        { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" },
        { "bufferView": 2, "componentType": 5123, "count": 3, "type": "VEC4" },
        { "bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4", "min": [0, 0, 0, 0], "max": [1, 0, 0, 0] }
    ]);
    document["buffers"][0]["byteLength"] = json!(bytes.len());
    let root = glb(&document, &bytes);
    let mut resolver = MemoryResolver::default();
    let mut sink = MemorySink::default();
    let draft = import_animated(
        &root,
        &ImportOptions::new("skin-test", "skin.glb"),
        &mut resolver,
        &mut sink,
    )
    .unwrap();
    let model = model(&draft);
    let skin = model.skinning.as_ref().expect("current model skin");
    assert_eq!(skin.skeleton.joints.len(), 1);
    assert_eq!(
        model.meshes[0].primitives[0]
            .joints
            .as_ref()
            .unwrap()
            .format,
        ElementFormat::U16x4
    );
    assert_eq!(
        model.meshes[0].primitives[0]
            .weights
            .as_ref()
            .unwrap()
            .format,
        ElementFormat::F32x4
    );
}

fn external(document: &mut Value, bin: Vec<u8>) -> (Vec<u8>, MemoryResolver) {
    document["buffers"][0]["uri"] = json!("mesh.bin");
    let mut resolver = MemoryResolver::default();
    resolver.insert("package/mesh.bin", bin);
    (serde_json::to_vec(document).unwrap(), resolver)
}

fn model(draft: &ImportDraft) -> &ModelAsset {
    let models: Vec<_> = draft
        .assets
        .iter()
        .filter_map(|asset| match &asset.document.data {
            ResourceDraftData::Model(model) => Some(model),
            _ => None,
        })
        .collect();
    assert_eq!(models.len(), 1);
    models[0]
}

fn source_bytes(file: &SourceFile, sink: &MemorySink) -> Vec<u8> {
    let mut bytes = Vec::new();
    for chunk in &file.chunks {
        let stored = &sink.blobs[&chunk.blob];
        assert_eq!(stored.len() as u64, chunk.len);
        assert_eq!(BlobId::for_bytes(stored), chunk.blob);
        bytes.extend_from_slice(stored);
    }
    assert_eq!(bytes.len() as u64, file.len);
    assert_eq!(BlobId::for_bytes(&bytes), file.digest);
    bytes
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn tiny_glb_converts_to_valid_canonical_triangle_and_retains_exact_source() {
    let (document, bin) = triangle();
    let root = glb(&document, &bin);
    let mut resolver = MemoryResolver::default();
    let mut sink = MemorySink::default();
    let options = ImportOptions::new("fixture/triangle", "triangle.glb");
    let draft = import(&root, &options, &mut resolver, &mut sink).unwrap();
    assert!(resolver.requests.is_empty());
    assert_eq!(draft.assets.len(), 1);
    assert_eq!(draft.selected_scene, 0);
    let model = model(&draft);
    assert_eq!(model.nodes.len(), 1);
    assert_eq!(model.meshes.len(), 1);
    assert_eq!(model.nodes[0].mesh.as_ref(), Some(&model.meshes[0].id));
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!(primitive.positions.format, ElementFormat::F32x3);
    assert_eq!(primitive.positions.count, 3);
    assert_eq!(primitive.indices.format, ElementFormat::U32);
    assert_eq!(primitive.indices.count, 3);
    assert_eq!(primitive.bounds.min, [0., 0., 0.]);
    assert_eq!(primitive.bounds.max, [1., 1., 0.]);
    let asset = draft.assets[0].document.resolve(&BTreeMap::new()).unwrap();
    asset.validate().unwrap();
    for block in asset.blobs() {
        asset
            .validate_blob(&block.role, &sink.blobs[&block.blob])
            .unwrap();
    }
    let source = draft
        .files
        .iter()
        .find(|file| file.kind == SourceFileKind::Root)
        .unwrap();
    assert!(source.chunks.is_empty());
    assert_eq!(
        (source.len, source.digest),
        (root.len() as u64, BlobId::for_bytes(&root))
    );
    assert_eq!(draft.statistics.input_bytes, root.len() as u64);
    assert_eq!(draft.statistics.decoded_bytes, 36 + 12);
    assert_eq!(draft.statistics.output_blobs, sink.writes as u64);
    assert_eq!(draft.statistics.output_bytes, sink.written_bytes);
    assert!(!draft.mappings.is_empty());
    assert!(!draft.outcomes.is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn external_source_chunks_and_sidecar_reassemble_without_changing_bytes() {
    let (mut document, bin) = triangle();
    let expected_bin = bin.clone();
    let (root, mut resolver) = external(&mut document, bin);
    let mut options = ImportOptions::new("fixture/external", "package/external.gltf");
    options.retain_source_bytes = true;
    options.limits.block_bytes = 16;
    let mut sink = MemorySink::default();
    let draft = import(&root, &options, &mut resolver, &mut sink).unwrap();
    assert_eq!(resolver.requests.len(), 1);
    assert_eq!(resolver.requests[0].path, "package/mesh.bin");
    assert_eq!(
        draft.statistics.input_bytes,
        (root.len() + expected_bin.len()) as u64
    );
    assert_eq!(
        draft.retained_source_bytes,
        draft.files.iter().map(|file| file.len).sum::<u64>()
    );
    for file in &draft.files {
        assert!(file.chunks.iter().all(|chunk| chunk.len <= 16));
        let bytes = source_bytes(file, &sink);
        match file.kind {
            SourceFileKind::Root => assert_eq!(bytes, root),
            SourceFileKind::Dependency => assert_eq!(bytes, expected_bin),
            SourceFileKind::Sidecar => {
                let sidecar =
                    serde_json::from_slice::<cell_3d_tools::SourceSidecar>(&bytes).unwrap();
                assert_eq!(sidecar, draft.sidecar);
            }
            SourceFileKind::EmbeddedImage => panic!("fixture has no images"),
        }
    }
    assert_eq!(draft.files.len(), 3);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn two_nodes_share_one_converted_mesh_and_keep_f64_author_translation() {
    let (mut document, bin) = triangle();
    document["nodes"] = json!([
        { "name": "First", "mesh": 0, "translation": [16_777_217.125, 0, 0] },
        { "name": "Second", "mesh": 0, "translation": [0, 2, 0], "scale": [-1, 2, 3] }
    ]);
    document["scenes"][0]["nodes"] = json!([0, 1]);
    let root = glb(&document, &bin);
    let draft = import(
        &root,
        &ImportOptions::new("fixture/shared", "shared.glb"),
        &mut MemoryResolver::default(),
        &mut MemorySink::default(),
    )
    .unwrap();
    let model = model(&draft);
    assert_eq!(model.nodes.len(), 2);
    assert_eq!(model.meshes.len(), 1);
    assert_eq!(model.blocks.len(), 1);
    assert_eq!(model.nodes[0].mesh, model.nodes[1].mesh);
    assert_eq!(model.nodes[0].transform.translation[0], 16_777_217.125);
    assert_eq!(model.nodes[1].transform.scale, [-1., 2., 3.]);
    assert_eq!(draft.statistics.decoded_bytes, 48);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_snapshot_sidecar_reuses_all_source_and_local_identities() {
    let (mut document, bin) = triangle();
    let (root, mut resolver) = external(&mut document, bin);
    let mut options = ImportOptions::new("fixture/reimport", "package/external.gltf");
    let first = import(&root, &options, &mut resolver, &mut MemorySink::default()).unwrap();
    options.sidecar = Some(first.sidecar.clone());
    let second = pollster::block_on(import_static_gltf(
        &root,
        &options,
        &mut resolver,
        &mut MemorySink::default(),
        &mut SequenceIdGenerator::new(50_000),
        &ImportControl::default(),
    ))
    .unwrap();
    assert_eq!(first.sidecar, second.sidecar);
    assert_eq!(first.snapshot_digest, second.snapshot_digest);
    assert_eq!(first.mappings, second.mappings);
    assert_eq!(first.assets[0].key, second.assets[0].key);
    assert_eq!(first.assets[0].document, second.assets[0].document);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn changed_external_bytes_conflict_with_sidecar_before_any_sink_write() {
    let (mut document, bin) = triangle();
    let (root, mut resolver) = external(&mut document, bin.clone());
    let mut options = ImportOptions::new("fixture/conflict", "package/external.gltf");
    let first = import(&root, &options, &mut resolver, &mut MemorySink::default()).unwrap();
    let mut changed = bin;
    changed[12..16].copy_from_slice(&0.5_f32.to_le_bytes());
    resolver.insert("package/mesh.bin", changed);
    for sidecar in [legacy_sidecar(&first.sidecar), first.sidecar] {
        options.sidecar = Some(sidecar);
        let mut sink = MemorySink::default();
        let mut ids = CountingIds::new(80_000);
        let result = pollster::block_on(import_static_gltf(
            &root,
            &options,
            &mut resolver,
            &mut sink,
            &mut ids,
            &ImportControl::default(),
        ));
        assert!(matches!(result, Err(ImportError::Conflict(_))));
        assert_eq!(ids.calls, 0);
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn malformed_glb_headers_chunks_and_declared_lengths_are_rejected() {
    let (document, bin) = triangle();
    let valid = glb(&document, &bin);
    let mut mismatched_length = valid.clone();
    mismatched_length[8..12].copy_from_slice(&12_u32.to_le_bytes());
    let mut oversized_chunk = valid.clone();
    oversized_chunk[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut mismatched_buffer = document;
    mismatched_buffer["buffers"][0]["byteLength"] = json!(bin.len() + 4);
    for root in [
        b"glTF".to_vec(),
        valid[..11].to_vec(),
        valid[..valid.len() - 1].to_vec(),
        mismatched_length,
        oversized_chunk,
        glb(&mismatched_buffer, &bin),
    ] {
        let mut resolver = MemoryResolver::default();
        let mut sink = MemorySink::default();
        assert!(
            import(
                &root,
                &ImportOptions::new("fixture/bad-glb", "bad.glb"),
                &mut resolver,
                &mut sink
            )
            .is_err()
        );
        assert!(resolver.requests.is_empty());
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unsafe_dependency_uris_are_rejected_without_calling_the_resolver() {
    for uri in [
        "../mesh.bin",
        "%2e%2e/mesh.bin",
        "%252e%252e/mesh.bin",
        "/tmp/mesh.bin",
        "C:\\assets\\mesh.bin",
        "file:///tmp/mesh.bin",
        "https://example.test/mesh.bin",
        "//example.test/mesh.bin",
        "sub/./mesh.bin",
        "sub/%2fmesh.bin",
        "mesh.bin?x=1",
    ] {
        let (mut document, _) = triangle();
        document["buffers"][0]["uri"] = json!(uri);
        let root = serde_json::to_vec(&document).unwrap();
        let mut resolver = MemoryResolver::default();
        let mut sink = MemorySink::default();
        assert!(
            import(
                &root,
                &ImportOptions::new("fixture/uri", "safe.gltf"),
                &mut resolver,
                &mut sink
            )
            .is_err(),
            "accepted {uri}"
        );
        assert!(resolver.requests.is_empty(), "resolved unsafe URI {uri}");
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn buffer_views_and_accessor_ranges_must_fit_the_supplied_bytes() {
    for accessor_overflow in [false, true] {
        let (mut document, bin) = triangle();
        if accessor_overflow {
            document["accessors"][0]["count"] = json!(4);
        } else {
            document["bufferViews"][0]["byteLength"] = json!(bin.len() + 1);
        }
        let root = glb(&document, &bin);
        let mut sink = MemorySink::default();
        assert!(matches!(
            import(
                &root,
                &ImportOptions::new("fixture/range", "range.glb"),
                &mut MemoryResolver::default(),
                &mut sink
            ),
            Err(ImportError::Invalid(_))
        ));
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sparse_indices_must_be_strictly_increasing_and_in_range() {
    for sparse_indices in [[2_u8, 1], [1, 1], [0, 3]] {
        let (mut document, mut bin) = triangle();
        bin.resize(44, 0);
        bin.extend(sparse_indices);
        bin.resize(48, 0);
        bin.extend([0_f32; 6].into_iter().flat_map(f32::to_le_bytes));
        document["buffers"][0]["byteLength"] = json!(bin.len());
        document["bufferViews"].as_array_mut().unwrap().extend([
            json!({ "buffer": 0, "byteOffset": 44, "byteLength": 2 }),
            json!({ "buffer": 0, "byteOffset": 48, "byteLength": 24 }),
        ]);
        document["accessors"][0]["sparse"] = json!({
            "count": 2,
            "indices": { "bufferView": 2, "componentType": 5121 },
            "values": { "bufferView": 3 }
        });
        let mut sink = MemorySink::default();
        let result = import(
            &glb(&document, &bin),
            &ImportOptions::new("fixture/sparse", "sparse.glb"),
            &mut MemoryResolver::default(),
            &mut sink,
        );
        assert!(matches!(result, Err(ImportError::Invalid(_))));
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn out_of_range_triangle_indices_and_nonfinite_positions_are_rejected() {
    for invalid_index in [false, true] {
        let (document, mut bin) = triangle();
        if invalid_index {
            bin[40..42].copy_from_slice(&3_u16.to_le_bytes());
        } else {
            bin[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        }
        assert!(matches!(
            import(
                &glb(&document, &bin),
                &ImportOptions::new("fixture/geometry", "invalid.glb"),
                &mut MemoryResolver::default(),
                &mut MemorySink::default()
            ),
            Err(ImportError::Invalid(_))
        ));
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cumulative_input_includes_external_bytes_and_enforces_resolver_admission() {
    let (mut document, bin) = triangle();
    let required_external = bin.len();
    let (root, mut resolver) = external(&mut document, bin);
    let mut options = ImportOptions::new("fixture/input-limit", "package/external.gltf");
    options.limits.max_input_bytes = (root.len() + required_external - 1) as u64;
    let mut sink = MemorySink::default();
    assert!(matches!(
        import(&root, &options, &mut resolver, &mut sink),
        Err(ImportError::Budget(_))
    ));
    assert_eq!(sink.writes, 0);
    assert_eq!(resolver.requests.len(), 1);
    assert_eq!(
        resolver.requests[0].max_bytes,
        (required_external - 1) as u64
    );
    options.limits.max_input_bytes += 1;
    assert!(import(&root, &options, &mut resolver, &mut MemorySink::default()).is_ok());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn decoded_and_output_budgets_stop_conversion_at_the_declared_limit() {
    let (document, bin) = triangle();
    let root = glb(&document, &bin);
    let mut options = ImportOptions::new("fixture/limits", "triangle.glb");
    options.limits.max_decoded_bytes = 47;
    assert!(matches!(
        import(
            &root,
            &options,
            &mut MemoryResolver::default(),
            &mut MemorySink::default()
        ),
        Err(ImportError::Budget(_))
    ));
    options.limits.max_decoded_bytes = 48;
    assert!(
        import(
            &root,
            &options,
            &mut MemoryResolver::default(),
            &mut MemorySink::default()
        )
        .is_ok()
    );
    options.limits.max_output_bytes = 1;
    let mut sink = MemorySink::default();
    assert!(matches!(
        import(&root, &options, &mut MemoryResolver::default(), &mut sink),
        Err(ImportError::Budget(_))
    ));
    assert_eq!(sink.writes, 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_before_work_or_after_dependency_read_never_publishes_a_draft() {
    let (mut document, bin) = triangle();
    let (root, mut resolver) = external(&mut document, bin);
    let options = ImportOptions::new("fixture/cancel", "package/external.gltf");
    let cancelled = Rc::new(Cell::new(true));
    let is_cancelled = || cancelled.get();
    let control = ImportControl::new(&is_cancelled);
    let mut sink = MemorySink::default();
    let result = pollster::block_on(import_static_gltf(
        &root,
        &options,
        &mut resolver,
        &mut sink,
        &mut SequenceIdGenerator::new(7),
        &control,
    ));
    assert!(matches!(result, Err(ImportError::Cancelled)));
    assert!(resolver.requests.is_empty());
    assert_eq!(sink.writes, 0);
    cancelled.set(false);
    resolver.cancel_after_read = Some(cancelled.clone());
    let result = pollster::block_on(import_static_gltf(
        &root,
        &options,
        &mut resolver,
        &mut sink,
        &mut SequenceIdGenerator::new(7),
        &control,
    ));
    assert!(matches!(result, Err(ImportError::Cancelled)));
    assert_eq!(resolver.requests.len(), 1);
    assert_eq!(sink.writes, 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn shared_png_is_decoded_once_and_keeps_rgba_pixel_order() {
    use image::ImageEncoder;

    let (mut document, mut bin) = triangle();
    bin.resize(44, 0);
    bin.extend(
        [0_f32, 0., 1., 0., 0., 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    document["buffers"][0]["byteLength"] = json!(bin.len());
    document["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "buffer": 0, "byteOffset": 44, "byteLength": 24, "target": 34962 }));
    document["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" }));
    document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(2);
    document["meshes"][0]["primitives"][0]["material"] = json!(0);
    document["materials"] = json!([{
        "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
        "emissiveTexture": { "index": 0 }, "emissiveFactor": [1, 1, 1]
    }]);
    document["textures"] = json!([{ "source": 0 }]);
    document["images"] = json!([{ "uri": "albedo.png", "mimeType": "image/png" }]);
    let pixels = [255_u8, 0, 0, 255, 0, 255, 0, 128];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, 2, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let (root, mut resolver) = external(&mut document, bin);
    resolver.insert("package/albedo.png", png);
    let mut sink = MemorySink::default();
    let draft = import(
        &root,
        &ImportOptions::new("fixture/png", "package/external.gltf"),
        &mut resolver,
        &mut sink,
    )
    .unwrap();
    assert_eq!(draft.assets.len(), 3);
    assert_eq!(draft.statistics.decoded_bytes, 36 + 12 + 24 + 8);
    let textures: Vec<_> = draft
        .assets
        .iter()
        .filter_map(|asset| match &asset.document.data {
            ResourceDraftData::Texture(texture) => Some(texture),
            _ => None,
        })
        .collect();
    assert_eq!(textures.len(), 1);
    let texture = textures[0];
    assert_eq!((texture.mips[0].width, texture.mips[0].height), (2, 1));
    assert_eq!(texture.blocks.len(), 1);
    assert_eq!(sink.blobs[&texture.blocks[0].blob], pixels);
    let material = draft
        .assets
        .iter()
        .find_map(|asset| match &asset.document.data {
            ResourceDraftData::Material(material) => Some((asset, material)),
            _ => None,
        })
        .unwrap();
    assert_eq!(material.1.textures.len(), 2);
    let targets: Vec<_> = material.0.bindings.values().collect();
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0], targets[1]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn out_of_range_position_is_rejected_before_third_party_validation_hook() {
    for index in [0_u64, u32::MAX as u64, u64::MAX] {
        let root=serde_json::to_vec(&json!({"asset":{"version":"2.0"},"meshes":[{"primitives":[{"attributes":{"POSITION":index}}]}]})).unwrap();
        let mut sink = MemorySink::default();
        let result = pollster::block_on(import_static_gltf(
            &root,
            &ImportOptions::new("tests", "bad.gltf"),
            &mut MemoryResolver::default(),
            &mut sink,
            &mut SequenceIdGenerator::new(70),
            &ImportControl::default(),
        ));
        assert!(matches!(result, Err(ImportError::Invalid(_))));
        assert!(sink.blobs.is_empty());
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn wider_than_u32_references_and_enums_cannot_wrap_to_another_object() {
    let cases = [
        json!({"asset":{"version":"2.0"},"scene":4294967296_u64,"scenes":[{"nodes":[0]}],"nodes":[{}]}),
        json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"camera":4294967296_u64}],"cameras":[{"type":"perspective","perspective":{"yfov":1.0,"znear":0.1}}]}),
        json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[4294967296_u64]}],"nodes":[{}]}),
        json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{}],"samplers":[{"magFilter":4294977024_u64}]}),
    ];
    for raw in cases {
        let root = serde_json::to_vec(&raw).unwrap();
        let mut sink = MemorySink::default();
        let result = pollster::block_on(import_static_gltf(
            &root,
            &ImportOptions::new("tests", "bad.gltf"),
            &mut MemoryResolver::default(),
            &mut sink,
            &mut SequenceIdGenerator::new(70),
            &ImportControl::default(),
        ));
        assert!(matches!(result, Err(ImportError::Invalid(_))));
        assert!(sink.blobs.is_empty());
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn aliased_unused_sparse_accessors_consume_cumulative_validation_budget() {
    let (mut document, mut bin) = triangle();
    bin.resize(44, 0);
    bin.extend([0u8, 1]);
    bin.resize(48, 0);
    bin.extend([0f32, 1.].into_iter().flat_map(f32::to_le_bytes));
    document["buffers"][0]["byteLength"] = json!(bin.len());
    document["bufferViews"].as_array_mut().unwrap().extend([
        json!({"buffer":0,"byteOffset":44,"byteLength":2}),
        json!({"buffer":0,"byteOffset":48,"byteLength":8}),
    ]);
    let sparse = json!({"componentType":5126,"count":2,"type":"SCALAR","sparse":{"count":2,"indices":{"bufferView":2,"componentType":5121},"values":{"bufferView":3}}});
    document["accessors"]
        .as_array_mut()
        .unwrap()
        .extend([sparse.clone(), sparse]);
    let mut options = ImportOptions::new("fixture/sparse-work", "sparse.glb");
    options.limits.max_indices = 3;
    let mut sink = MemorySink::default();
    let result = import(
        &glb(&document, &bin),
        &options,
        &mut MemoryResolver::default(),
        &mut sink,
    );
    assert!(matches!(
        result,
        Err(ImportError::Budget("sparse validation indices"))
    ));
    assert_eq!(sink.writes, 0);
    options.limits.max_indices = 4;
    let draft = import(
        &glb(&document, &bin),
        &options,
        &mut MemoryResolver::default(),
        &mut sink,
    )
    .unwrap();
    assert_eq!(draft.statistics.decoded_bytes, 48);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn image_source_one_of_and_buffer_view_mime_are_checked_before_library_access() {
    for image in [
        json!({}),
        json!({"bufferView":0}),
        json!({"uri":"image.png","bufferView":0,"mimeType":"image/png"}),
    ] {
        let (mut document, bin) = triangle();
        document["images"] = json!([image]);
        let mut resolver = MemoryResolver::default();
        let mut sink = MemorySink::default();
        let result = import(
            &glb(&document, &bin),
            &ImportOptions::new("fixture/image-shape", "bad.glb"),
            &mut resolver,
            &mut sink,
        );
        assert!(matches!(result, Err(ImportError::Invalid(_))));
        assert_eq!(sink.writes, 0);
        assert!(resolver.requests.is_empty());
    }
}

struct CountingIds {
    sequence: SequenceIdGenerator,
    calls: usize,
}
impl CountingIds {
    fn new(first: u128) -> Self {
        Self {
            sequence: SequenceIdGenerator::new(first),
            calls: 0,
        }
    }
}
impl cell_id::IdGenerator for CountingIds {
    fn next_raw(&mut self) -> cell_id::CellId {
        self.calls += 1;
        cell_id::IdGenerator::next_raw(&mut self.sequence)
    }
}
fn with_ids(
    root: &[u8],
    options: &ImportOptions,
    sink: &mut MemorySink,
    ids: &mut CountingIds,
) -> ImportResult<ImportDraft> {
    pollster::block_on(import_static_gltf(
        root,
        options,
        &mut MemoryResolver::default(),
        sink,
        ids,
        &ImportControl::default(),
    ))
}
fn legacy_sidecar(sidecar: &cell_3d_tools::SourceSidecar) -> cell_3d_tools::SourceSidecar {
    let mut legacy = sidecar.clone();
    legacy.schema_version = 1;
    legacy
        .entries
        .retain(|locator, _| !locator.starts_with("generated/prefab/"));
    legacy
}
fn two_scene_root() -> Vec<u8> {
    let (mut document, bin) = triangle();
    document["scenes"] = json!([
        {"name":"First scene", "nodes":[0]},
        {"name":"Second scene", "nodes":[1]},
    ]);
    document["nodes"] = json!([
        {"name":"First", "mesh":0},
        {"name":"Second", "mesh":0, "translation":[2,0,0]},
    ]);
    glb(&document, &bin)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn selected_scene_emits_one_independent_prefab_with_exact_mapping_and_full_statistics() {
    use cell_3d::provenance::ImportFidelity;
    let root = two_scene_root();
    let mut sink = MemorySink::default();
    let draft = import(
        &root,
        &ImportOptions::new("fixture/prefab", "scenes.glb"),
        &mut MemoryResolver::default(),
        &mut sink,
    )
    .unwrap();
    assert_eq!(
        draft.assets.len(),
        1,
        "resource assets remain Model/Material/Texture only"
    );
    assert_eq!(draft.prefab.model_key, draft.assets[0].key);
    assert_ne!(draft.prefab.key, draft.prefab.model_key);
    assert_eq!(draft.prefab.name, "First scene");
    draft.prefab.document.encode().unwrap();
    assert_eq!(draft.sidecar.schema_version, 1);
    assert_eq!(draft.importer.profile, "cell.static-gltf-v2");
    assert_eq!(draft.statistics.output_assets, 2);
    assert_eq!(
        draft.statistics.input_objects,
        draft.sidecar.entries.len() as u64
    );
    assert_eq!(draft.statistics.output_bytes, sink.written_bytes);
    assert_eq!(draft.statistics.output_blobs, sink.writes as u64);
    assert_eq!(draft.retained_source_bytes, 0);
    assert!(
        draft
            .files
            .iter()
            .all(|file| file.chunks.is_empty() && file.len > 0)
    );
    let source = &draft.sidecar.entries["generated/prefab/scene/0"];
    let mappings: Vec<_> = draft
        .mappings
        .iter()
        .filter(|mapping| &mapping.source.object == source)
        .collect();
    assert_eq!(mappings.len(), 1);
    assert_eq!(mappings[0].target.key, draft.prefab.key);
    assert_eq!(mappings[0].target.local_id, None);
    let outcomes: Vec<_> = draft
        .outcomes
        .iter()
        .filter(|outcome| &outcome.source.object == source)
        .collect();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].fidelity, ImportFidelity::Exact);
    assert!(outcomes[0].losses.is_empty());
    assert_eq!(outcomes[0].target.as_ref(), Some(&mappings[0].target));
    let unselected = &draft.sidecar.entries["generated/prefab/scene/1"];
    assert_ne!(source, unselected);
    assert!(
        !draft
            .mappings
            .iter()
            .any(|mapping| &mapping.source.object == unselected)
    );
    let model_source = &draft.sidecar.entries["scene/0"];
    assert_ne!(source, model_source);
    assert!(
        draft
            .mappings
            .iter()
            .any(|mapping| &mapping.source.object == model_source
                && mapping.target.key == draft.prefab.model_key
                && mapping.target.local_id.is_none())
    );
    let retained_sidecar = draft
        .files
        .iter()
        .find(|file| file.kind == SourceFileKind::Sidecar)
        .unwrap();
    let expected_sidecar = serde_json::to_vec(&draft.sidecar).unwrap();
    assert!(retained_sidecar.chunks.is_empty());
    assert_eq!(
        (retained_sidecar.len, retained_sidecar.digest),
        (
            expected_sidecar.len() as u64,
            BlobId::for_bytes(&expected_sidecar)
        )
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_complete_sidecar_replay_preserves_all_ids_without_allocating() {
    let root = two_scene_root();
    let mut options = ImportOptions::new("fixture/prefab-current", "scenes.glb");
    let first = import(
        &root,
        &options,
        &mut MemoryResolver::default(),
        &mut MemorySink::default(),
    )
    .unwrap();
    options.sidecar = Some(first.sidecar.clone());
    let mut ids = CountingIds::new(90_000);
    let replay = with_ids(&root, &options, &mut MemorySink::default(), &mut ids).unwrap();
    assert_eq!(ids.calls, 0);
    assert_eq!(replay.sidecar, first.sidecar);
    assert_eq!(replay.assets.len(), first.assets.len());
    for (a, b) in replay.assets.iter().zip(&first.assets) {
        assert_eq!(a.key, b.key);
        assert_eq!(a.document, b.document);
    }
    assert_eq!(replay.prefab.key, first.prefab.key);
    assert_eq!(replay.prefab.model_key, first.prefab.model_key);
    assert_eq!(
        replay.prefab.document.encode().unwrap(),
        first.prefab.document.encode().unwrap()
    );
    assert_eq!(replay.mappings, first.mappings);
    assert_eq!(replay.outcomes, first.outcomes);
    for mut old in [legacy_sidecar(&first.sidecar), first.sidecar.clone()] {
        old.schema_id.clear();
        options.sidecar = Some(old);
        let mut sink = MemorySink::default();
        assert!(with_ids(&root, &options, &mut sink, &mut ids).is_err());
        assert_eq!(ids.calls, 0);
        assert_eq!(sink.writes, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn switching_selected_scene_uses_its_preallocated_distinct_prefab_identity() {
    let root = two_scene_root();
    let mut options = ImportOptions::new("fixture/prefab-selection", "scenes.glb");
    let first = import(
        &root,
        &options,
        &mut MemoryResolver::default(),
        &mut MemorySink::default(),
    )
    .unwrap();
    options.sidecar = Some(first.sidecar.clone());
    options.selected_scene = Some(1);
    let mut ids = CountingIds::new(100_000);
    let second = with_ids(&root, &options, &mut MemorySink::default(), &mut ids).unwrap();
    assert_eq!(ids.calls, 0);
    assert_eq!(second.sidecar, first.sidecar);
    assert_eq!(second.selected_scene, 1);
    assert_eq!(second.prefab.name, "Second scene");
    assert_ne!(second.prefab.key, first.prefab.key);
    assert_ne!(second.prefab.model_key, first.prefab.model_key);
    assert_ne!(second.prefab.key, second.prefab.model_key);
    assert_eq!(second.assets.len(), 1);
    assert_eq!(second.prefab.model_key, second.assets[0].key);
    options.selected_scene = Some(0);
    let returned = with_ids(&root, &options, &mut MemorySink::default(), &mut ids).unwrap();
    assert_eq!(ids.calls, 0);
    assert_eq!(returned.prefab.key, first.prefab.key);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn malformed_old_and_current_sidecars_reject_before_allocating_or_emitting() {
    use cell_3d::provenance::SourceObjectIdentity;
    let root = two_scene_root();
    let options = ImportOptions::new("fixture/prefab-invalid", "scenes.glb");
    let first = import(
        &root,
        &options,
        &mut MemoryResolver::default(),
        &mut MemorySink::default(),
    )
    .unwrap();
    for version in [1, 2] {
        let valid = if version == 1 {
            legacy_sidecar(&first.sidecar)
        } else {
            first.sidecar.clone()
        };
        for case in 0..9 {
            let mut sidecar = valid.clone();
            match case {
                0 => {
                    sidecar.entries.remove("scene/0");
                }
                1 => {
                    sidecar.entries.insert(
                        "extra/source".into(),
                        SourceObjectIdentity::Sidecar {
                            id: "extra-id".into(),
                        },
                    );
                }
                2 => {
                    sidecar
                        .entries
                        .insert("node/0".into(), sidecar.entries["scene/0"].clone());
                }
                3 => {
                    sidecar.schema_version = 99;
                }
                4 => {
                    sidecar.snapshot_digest = BlobId::for_bytes(b"changed snapshot");
                }
                5 => {
                    sidecar.project_namespace = "different namespace".into();
                }
                6 => {
                    // An incomplete old table or a current table missing a locator is never repaired.
                    if version == 1 {
                        sidecar.entries.insert(
                            "generated/prefab/scene/0".into(),
                            first.sidecar.entries["generated/prefab/scene/0"].clone(),
                        );
                    } else {
                        sidecar.entries.remove("generated/prefab/scene/0");
                    }
                }
                7 => {
                    sidecar.entries.insert(
                        "scene/0".into(),
                        SourceObjectIdentity::Persistent {
                            id: "unsupported-id".into(),
                        },
                    );
                }
                _ => {
                    sidecar.entries.insert(
                        "scene/0".into(),
                        SourceObjectIdentity::Sidecar { id: "".into() },
                    );
                }
            }
            let mut options = options.clone();
            options.sidecar = Some(sidecar);
            let mut ids = CountingIds::new(110_000);
            let mut sink = MemorySink::default();
            assert!(
                with_ids(&root, &options, &mut sink, &mut ids).is_err(),
                "accepted sidecar v{version} case {case}"
            );
            assert_eq!(ids.calls, 0, "allocated for sidecar v{version} case {case}");
            assert_eq!(sink.writes, 0);
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn fresh_current_sidecar_rejects_colliding_generator_before_emitting_any_source() {
    struct ConstantIds {
        id: cell_id::CellId,
        calls: usize,
    }
    impl cell_id::IdGenerator for ConstantIds {
        fn next_raw(&mut self) -> cell_id::CellId {
            self.calls += 1;
            self.id
        }
    }
    let root = two_scene_root();
    let options = ImportOptions::new("fixture/prefab-collision", "scenes.glb");
    let mut sequence = SequenceIdGenerator::new(7);
    let mut ids = ConstantIds {
        id: cell_id::IdGenerator::next_raw(&mut sequence),
        calls: 0,
    };
    let mut sink = MemorySink::default();
    assert!(matches!(
        pollster::block_on(import_static_gltf(
            &root,
            &options,
            &mut MemoryResolver::default(),
            &mut sink,
            &mut ids,
            &ImportControl::default()
        )),
        Err(ImportError::Conflict(_))
    ));
    assert_eq!(ids.calls, 2);
    assert_eq!(sink.writes, 0);
    assert!(options.sidecar.is_none());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_counts_toward_asset_object_and_retained_sidecar_budgets() {
    let (mut document, bin) = triangle();
    // The unused material adds seven identity locators but only one source object. This
    // isolates the identity budget: 10 source objects fit the 13 legacy locators, whereas
    // the new generated Prefab locator requires a fourteenth slot.
    document["materials"] = json!([{ "name": "Unused source material" }]);
    let root = glb(&document, &bin);
    let mut options = ImportOptions::new("fixture/prefab-budgets", "triangle.glb");
    options.limits.max_assets = 1;
    let mut sink = MemorySink::default();
    let mut ids = CountingIds::new(120_000);
    assert!(matches!(
        with_ids(&root, &options, &mut sink, &mut ids),
        Err(ImportError::Budget("output assets"))
    ));
    assert_eq!(sink.writes, 0);
    assert_eq!(ids.calls, 0);
    options.limits.max_assets = 2;
    let valid = with_ids(&root, &options, &mut sink, &mut ids).unwrap();
    assert_eq!(valid.statistics.output_assets, 2);
    assert_eq!(legacy_sidecar(&valid.sidecar).entries.len(), 13);
    assert_eq!(valid.sidecar.entries.len(), 14);
    options.sidecar = Some(valid.sidecar.clone());
    options.limits.max_objects = valid.sidecar.entries.len() - 1;
    let mut sink = MemorySink::default();
    let mut ids = CountingIds::new(130_000);
    assert!(matches!(
        with_ids(&root, &options, &mut sink, &mut ids),
        Err(ImportError::Budget("source identity objects"))
    ));
    assert_eq!(sink.writes, 0);
    assert_eq!(ids.calls, 0);
    options.limits.max_objects += 1;
    options.limits.max_output_bytes = valid.statistics.output_bytes - 1;
    assert!(matches!(
        with_ids(&root, &options, &mut sink, &mut ids),
        Err(ImportError::Budget("output bytes"))
    ));
    options.limits.max_output_bytes += 1;
    let exact = with_ids(&root, &options, &mut MemorySink::default(), &mut ids).unwrap();
    assert_eq!(exact.statistics.output_bytes, valid.statistics.output_bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_name_uses_the_same_unicode_safe_cleanup_as_resource_names() {
    for raw in ["  \n\t  ".into(), format!("  \n{}\t", "场景".repeat(100))] {
        let (mut document, bin) = triangle();
        document["scenes"][0]["name"] = json!(raw);
        let draft = import(
            &glb(&document, &bin),
            &ImportOptions::new("fixture/prefab-name", "triangle.glb"),
            &mut MemoryResolver::default(),
            &mut MemorySink::default(),
        )
        .unwrap();
        assert!(!draft.prefab.name.trim().is_empty());
        assert!(draft.prefab.name.len() <= 256);
        assert!(!draft.prefab.name.chars().any(char::is_control));
        assert_eq!(draft.prefab.document.name, draft.prefab.name);
        draft.prefab.document.encode().unwrap();
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn material_model_and_prefab_require_three_asset_slots_before_any_sink_write() {
    let (mut document, bin) = triangle();
    document["materials"] = json!([{"name":"Paint"}]);
    document["meshes"][0]["primitives"][0]["material"] = json!(0);
    let root = glb(&document, &bin);
    let mut options = ImportOptions::new("fixture/prefab-material-budget", "triangle.glb");
    options.limits.max_assets = 2;
    let mut sink = MemorySink::default();
    assert!(matches!(
        import(&root, &options, &mut MemoryResolver::default(), &mut sink),
        Err(ImportError::Budget("output assets"))
    ));
    assert_eq!(sink.writes, 0);
    options.limits.max_assets = 3;
    let draft = import(&root, &options, &mut MemoryResolver::default(), &mut sink).unwrap();
    assert_eq!(draft.assets.len(), 2);
    assert_eq!(draft.statistics.output_assets, 3);
}
