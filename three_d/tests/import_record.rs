#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::collections::BTreeMap;

use cell_3d::asset::{AssetRef, BlobSpan, DataBlock, MAX_DESCRIPTOR_BYTES};
use cell_3d::import_record::*;
use cell_3d::provenance::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::{BlobId, BlobReference};

const ROOT_NAME: &str = "models/fixture.gltf";
const DEPENDENCY_NAME: &str = "models/geometry.bin";
const EMBEDDED_NAME: &str = "@embedded/image/0";
const SIDECAR_NAME: &str = "@generated/identity.json";

fn source(id: &str) -> SourceIdentity {
    SourceIdentity {
        project_namespace: "fixture-package".into(),
        object: SourceObjectIdentity::Sidecar { id: id.into() },
    }
}

struct Fixture {
    draft: ImportRecordDraft,
    bindings: BTreeMap<String, AssetRef>,
    payloads: BTreeMap<String, Vec<u8>>,
}

impl Fixture {
    fn source_fixture_with_root_name(root_name: &str) -> Self {
        let root = br#"{"asset":{"version":"2.0"},"scenes":[{"name":"default"},{"name":"selected"}],"scene":0}"#.to_vec();
        let dependency = vec![11, 13, 17, 19, 23, 29, 31, 37];
        let snapshot_digest = source_snapshot_digest([
            (root_name, BlobId::for_bytes(&root), root.len() as u64),
            (
                DEPENDENCY_NAME,
                BlobId::for_bytes(&dependency),
                dependency.len() as u64,
            ),
        ])
        .unwrap();
        let sidecar: Vec<_> = [
            (format!("file/{root_name}"), "root-file"),
            (format!("file/{DEPENDENCY_NAME}"), "dependency-file"),
            (format!("file/{EMBEDDED_NAME}"), "embedded-file"),
            ("generated/sidecar".into(), "sidecar-file"),
            ("scene/0".into(), "default-scene"),
            ("scene/1".into(), "selected-scene"),
            ("node/0".into(), "selected-node"),
            ("material/0".into(), "selected-material"),
        ]
        .into_iter()
        .map(|(locator, id)| SourceLocator {
            locator,
            source: source(id),
        })
        .collect();
        let entries: BTreeMap<_, _> = sidecar
            .iter()
            .map(|entry| (&entry.locator, &entry.source.object))
            .collect();
        let sidecar_bytes = serde_json::to_vec(&serde_json::json!({
            "format_generation":"cell-baseline-1", "schema_id": "cell.gltf_sidecar", "schema_version": 1,
            "snapshot_digest": snapshot_digest, "project_namespace": "fixture-package",
            "entries": entries,
        }))
        .unwrap();
        let middle = root.len() / 2;
        let payloads: BTreeMap<String, Vec<u8>> = [
            ("source/root-0".into(), root[..middle].to_vec()),
            ("source/root-1".into(), root[middle..].to_vec()),
            ("source/dependency".into(), dependency.clone()),
            ("source/sidecar".into(), sidecar_bytes.clone()),
        ]
        .into_iter()
        .collect();
        let blocks: Vec<_> = payloads
            .iter()
            .map(|(role, bytes)| DataBlock {
                role: role.clone(),
                blob: BlobId::for_bytes(bytes),
                len: bytes.len() as u64,
            })
            .collect();
        let span = |role: &str| BlobSpan {
            role: role.into(),
            offset: 0,
            len: payloads[role].len() as u64,
        };
        let sources = vec![
            SourceFileSnapshot {
                kind: SourceFileKind::Root,
                source: source("root-file"),
                name: root_name.into(),
                digest: BlobId::for_bytes(&root),
                len: root.len() as u64,
                chunks: vec![span("source/root-0"), span("source/root-1")],
            },
            SourceFileSnapshot {
                kind: SourceFileKind::Dependency,
                source: source("dependency-file"),
                name: DEPENDENCY_NAME.into(),
                digest: BlobId::for_bytes(&dependency),
                len: dependency.len() as u64,
                chunks: vec![span("source/dependency")],
            },
            // A retained embedded view may reuse the same bytes as an input dependency.
            SourceFileSnapshot {
                kind: SourceFileKind::EmbeddedImage,
                source: source("embedded-file"),
                name: EMBEDDED_NAME.into(),
                digest: BlobId::for_bytes(&dependency),
                len: dependency.len() as u64,
                chunks: vec![span("source/dependency")],
            },
            SourceFileSnapshot {
                kind: SourceFileKind::Sidecar,
                source: source("sidecar-file"),
                name: SIDECAR_NAME.into(),
                digest: BlobId::for_bytes(&sidecar_bytes),
                len: sidecar_bytes.len() as u64,
                chunks: vec![span("source/sidecar")],
            },
        ];
        let mut ids = SequenceIdGenerator::new(910_000);
        let model = AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        };
        let material = AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        };
        let bindings = BTreeMap::from([("model".into(), model), ("material".into(), material)]);
        let objects = [
            ("selected-scene", "model", None),
            ("selected-node", "model", Some("stable-node")),
            ("selected-material", "material", None),
        ]
        .into_iter()
        .map(|(id, slot, local_id)| ImportedObjectDraft {
            source: source(id),
            target_slot: Some(slot.into()),
            local_id: local_id.map(str::to_owned),
            fidelity: ImportFidelity::Exact,
            losses: vec![],
            required_action: None,
        })
        .collect();
        let statistics = ImportStatistics {
            input_bytes: root.len() as u64 + dependency.len() as u64,
            decoded_bytes: 0,
            output_bytes: sources.iter().map(|s| s.len).sum(),
            input_objects: 3,
            output_assets: 2,
            output_blobs: blocks.len() as u64,
        };
        let draft = ImportRecordDraft {
            format_generation: cell_3d::FORMAT_GENERATION.into(),
            schema_id: "cell.import_record_draft".into(),
            schema_version: 1,
            recipe: ImportRecipe {
                format: "gltf.static.v2".into(),
                root_name: root_name.into(),
                selected_scene: Some(1),
                snapshot_digest,
                sidecar,
            },
            blocks,
            sources,
            importer: ImporterIdentity {
                name: "fixture.converter".into(),
                version: "1.0".into(),
                profile: "cell.static-gltf-v2".into(),
            },
            objects,
            warnings: vec![],
            budget: ImportBudget::default(),
            statistics,
        };
        Self {
            draft,
            bindings,
            payloads,
        }
    }

    fn record(&self) -> ImportRecord {
        self.draft.resolve(&self.bindings).unwrap()
    }

    fn new() -> Self {
        Self::with_root_name(ROOT_NAME)
    }

    fn with_root_name(root_name: &str) -> Self {
        let mut fixture = Self::source_fixture_with_root_name(root_name);
        fixture.draft.recipe.format = "gltf.static.v2".into();
        fixture.draft.importer.profile = "cell.static-gltf-v2".into();
        fixture.draft.recipe.sidecar.extend([
            SourceLocator {
                locator: "generated/prefab/scene/0".into(),
                source: source("generated-default-prefab"),
            },
            SourceLocator {
                locator: "generated/prefab/scene/1".into(),
                source: source("generated-selected-prefab"),
            },
        ]);
        let mut ids = SequenceIdGenerator::new(915_000);
        fixture.bindings.insert(
            "prefab".into(),
            AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
        );
        fixture.draft.objects.push(ImportedObjectDraft {
            source: source("generated-selected-prefab"),
            target_slot: Some("prefab".into()),
            local_id: None,
            fidelity: ImportFidelity::Exact,
            losses: vec![],
            required_action: None,
        });
        let entries: BTreeMap<_, _> = fixture
            .draft
            .recipe
            .sidecar
            .iter()
            .map(|entry| (&entry.locator, &entry.source.object))
            .collect();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "format_generation":"cell-baseline-1", "schema_id": "cell.gltf_sidecar", "schema_version": 1,
            "snapshot_digest": fixture.draft.recipe.snapshot_digest,
            "project_namespace": "fixture-package", "entries": entries,
        }))
        .unwrap();
        let block = fixture
            .draft
            .blocks
            .iter_mut()
            .find(|block| block.role == "source/sidecar")
            .unwrap();
        block.blob = BlobId::for_bytes(&bytes);
        block.len = bytes.len() as u64;
        let retained = fixture
            .draft
            .sources
            .iter_mut()
            .find(|file| file.kind == SourceFileKind::Sidecar)
            .unwrap();
        retained.digest = block.blob;
        retained.len = block.len;
        retained.chunks[0].len = block.len;
        fixture.payloads.insert("source/sidecar".into(), bytes);
        fixture.draft.statistics.output_assets = 3;
        fixture.draft.statistics.input_objects = fixture.draft.recipe.sidecar.len() as u64;
        fixture.draft.statistics.output_bytes =
            fixture.draft.sources.iter().map(|file| file.len).sum();
        fixture
    }
}

fn update_target(
    record: &mut ImportRecord,
    identity: &SourceIdentity,
    update: impl Fn(&mut SourceTarget),
) {
    update(
        &mut record
            .source_map
            .mappings
            .iter_mut()
            .find(|mapping| &mapping.source == identity)
            .unwrap()
            .target,
    );
    update(
        record
            .report
            .outcomes
            .iter_mut()
            .find(|outcome| &outcome.source == identity)
            .unwrap()
            .target
            .as_mut()
            .unwrap(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_records_pin_distinct_model_and_generated_prefab() {
    let fixture = Fixture::new();
    let record = fixture.record();
    assert_eq!(record.recipe.format, "gltf.static.v2");
    assert_eq!(record.report.importer.profile, "cell.static-gltf-v2");
    assert_eq!(record.report.statistics.output_assets, 3);
    for (identity, slot) in [
        (source("selected-scene"), "model"),
        (source("generated-selected-prefab"), "prefab"),
    ] {
        let target = &record
            .source_map
            .mappings
            .iter()
            .find(|mapping| mapping.source == identity)
            .unwrap()
            .target;
        assert_eq!(target.asset, fixture.bindings[slot].asset);
        assert_eq!(target.baseline_revision, fixture.bindings[slot].revision);
        assert_eq!(target.local_id, None);
    }
    assert_ne!(
        fixture.bindings["model"].asset,
        fixture.bindings["prefab"].asset
    );
    let retained: serde_json::Value =
        serde_json::from_slice(&fixture.payloads["source/sidecar"]).unwrap();
    assert_eq!(retained["schema_version"], 1);
    assert!(retained["entries"]["generated/prefab/scene/0"].is_object());
    assert!(retained["entries"]["generated/prefab/scene/1"].is_object());
    record
        .validate_blob("source/sidecar", &fixture.payloads["source/sidecar"])
        .unwrap();
    assert_eq!(
        ImportRecord::decode(&record.encode().unwrap()).unwrap(),
        record
    );
    assert_eq!(
        ImportRecordDraft::decode(&fixture.draft.encode().unwrap()).unwrap(),
        fixture.draft
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_requires_the_selected_scene_model_and_generated_prefab_outcomes() {
    let fixture = Fixture::new();
    let mut profile = fixture.record();
    profile.report.importer.profile = "cell.static-gltf-v1".into();
    assert!(profile.validate().is_err());

    for identity in [
        source("selected-scene"),
        source("generated-selected-prefab"),
    ] {
        let mut missing = fixture.record();
        missing
            .source_map
            .mappings
            .retain(|mapping| mapping.source != identity);
        missing
            .report
            .outcomes
            .retain(|outcome| outcome.source != identity);
        if identity == source("generated-selected-prefab") {
            missing.report.statistics.output_assets = 2;
        }
        assert!(missing.validate().is_err());
    }
    let mut no_locator = fixture.record();
    no_locator
        .recipe
        .sidecar
        .retain(|entry| entry.locator != "generated/prefab/scene/1");
    assert!(no_locator.validate().is_err());

    let mut wrong_scene = fixture.record();
    wrong_scene.recipe.selected_scene = Some(0);
    assert!(
        wrong_scene.validate().is_err(),
        "an unselected scene locator cannot stand in for its published targets"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_root_targets_must_be_distinct_assets_and_have_pinned_baselines() {
    let fixture = Fixture::new();
    for identity in [
        source("selected-scene"),
        source("generated-selected-prefab"),
    ] {
        let mut local = fixture.record();
        update_target(&mut local, &identity, |target| {
            target.local_id = Some("local-root".into())
        });
        assert!(local.validate().is_err());

        let mut unpinned = fixture.record();
        update_target(&mut unpinned, &identity, |target| {
            target.baseline_revision = None
        });
        assert!(unpinned.validate().is_err());
    }
    let mut same_asset = fixture.record();
    let model = fixture.bindings["model"];
    update_target(
        &mut same_asset,
        &source("generated-selected-prefab"),
        |target| {
            target.asset = model.asset;
            target.baseline_revision = model.revision;
        },
    );
    same_asset.report.statistics.output_assets = 2;
    assert!(same_asset.validate().is_err());

    let mut unpinned_binding = fixture.bindings.clone();
    unpinned_binding.get_mut("prefab").unwrap().revision = None;
    assert!(fixture.draft.resolve(&unpinned_binding).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_generated_prefab_outcome_cannot_claim_lossy_fidelity() {
    let fixture = Fixture::new();
    let mut lossy = fixture.record();
    let outcome = lossy
        .report
        .outcomes
        .iter_mut()
        .find(|outcome| outcome.source == source("generated-selected-prefab"))
        .unwrap();
    outcome.fidelity = ImportFidelity::Approximate;
    outcome.losses.push(ImportLoss {
        feature: "node transform".into(),
        description: "A generated instance changed the selected scene transform".into(),
    });
    // This is a well-formed generic lossy report; the generated Prefab profile rejects it.
    lossy.report.validate().unwrap();
    assert!(lossy.validate().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn draft_and_record_round_trip_preserve_the_non_default_scene_and_pinned_baseline() {
    let fixture = Fixture::new();
    let compact_draft = serde_json::to_vec(&fixture.draft).unwrap();
    let from_compact = ImportRecordDraft::decode(&compact_draft).unwrap();
    assert_eq!(from_compact, fixture.draft);
    let encoded_draft = from_compact.encode().unwrap();
    assert!(
        encoded_draft
            .starts_with(b"{\n  \"format_generation\": \"cell-baseline-1\",\n  \"schema_id\": ")
    );
    assert_eq!(encoded_draft.last(), Some(&b'}'));
    assert_eq!(
        encoded_draft,
        serde_json::to_vec_pretty(&fixture.draft).unwrap()
    );
    let decoded_draft = ImportRecordDraft::decode(&encoded_draft).unwrap();
    assert_eq!(decoded_draft, fixture.draft);
    assert_eq!(decoded_draft.encode().unwrap(), encoded_draft);
    let record = decoded_draft.resolve(&fixture.bindings).unwrap();
    let compact = serde_json::to_vec(&record).unwrap();
    let from_compact = ImportRecord::decode(&compact).unwrap();
    assert_eq!(from_compact, record);
    let encoded = from_compact.encode().unwrap();
    assert!(
        encoded.starts_with(b"{\n  \"format_generation\": \"cell-baseline-1\",\n  \"schema_id\": ")
    );
    assert_eq!(encoded.last(), Some(&b'}'));
    assert_eq!(encoded, serde_json::to_vec_pretty(&record).unwrap());
    let reopened = ImportRecord::decode(&encoded).unwrap();
    assert_eq!(reopened, record);
    assert_eq!(reopened.encode().unwrap(), encoded);
    assert_eq!(reopened.recipe.selected_scene, Some(1));
    assert_eq!(reopened.recipe.root_name, ROOT_NAME);
    assert_eq!(reopened.source_map.mappings.len(), 4);
    assert_eq!(reopened.report.statistics.output_assets, 3);
    for reference in reopened.references() {
        assert!(reference.revision.is_some());
        assert!(
            fixture
                .bindings
                .values()
                .any(|binding| *binding == reference)
        );
    }
    assert_eq!(
        reopened.references().len(),
        3,
        "several local objects share one pinned model baseline"
    );
    let manifest: Vec<_> = reopened
        .blocks
        .iter()
        .map(|block| BlobReference {
            role: block.role.clone(),
            blob: block.blob,
            len: block.len,
        })
        .collect();
    reopened.validate_blob_manifest(&manifest).unwrap();
    for (role, bytes) in &fixture.payloads {
        reopened.validate_blob(role, bytes).unwrap();
    }
    for retained in &reopened.sources {
        let bytes: Vec<_> = retained
            .chunks
            .iter()
            .flat_map(|span| {
                let block = &fixture.payloads[&span.role];
                block[span.offset as usize..(span.offset + span.len) as usize]
                    .iter()
                    .copied()
            })
            .collect();
        assert_eq!(bytes.len() as u64, retained.len);
        assert_eq!(BlobId::for_bytes(&bytes), retained.digest);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn resolution_rejects_missing_unused_and_unpinned_candidate_bindings() {
    let fixture = Fixture::new();
    let mut missing = fixture.bindings.clone();
    missing.remove("material");
    assert!(fixture.draft.resolve(&missing).is_err());
    let mut unused = fixture.bindings.clone();
    unused.insert("unused".into(), fixture.bindings["model"]);
    assert!(fixture.draft.resolve(&unused).is_err());
    let mut unpinned = fixture.bindings.clone();
    unpinned.get_mut("model").unwrap().revision = None;
    assert!(fixture.draft.resolve(&unpinned).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_files_and_outcomes_must_use_the_recipe_sidecar_namespace_and_identities() {
    let fixture = Fixture::new();
    let mut foreign = fixture.draft.clone();
    foreign.recipe.sidecar[0].source.project_namespace = "another-package".into();
    assert!(foreign.resolve(&fixture.bindings).is_err());

    let mut unknown = fixture.draft.clone();
    unknown.objects[0].source = source("unregistered-object");
    assert!(unknown.resolve(&fixture.bindings).is_err());

    let mut removed = fixture.draft.clone();
    removed
        .recipe
        .sidecar
        .retain(|entry| entry.source != source("selected-node"));
    assert!(removed.resolve(&fixture.bindings).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_retained_file_cannot_borrow_another_valid_sidecar_identity() {
    let fixture = Fixture::new();
    let mut wrong_file_identity = fixture.draft.clone();
    wrong_file_identity.sources[0].source = source("selected-node");
    assert!(
        wrong_file_identity.resolve(&fixture.bindings).is_err(),
        "membership alone does not bind a source file to its locator"
    );

    let mut renamed_locator = fixture.draft.clone();
    renamed_locator
        .recipe
        .sidecar
        .iter_mut()
        .find(|entry| entry.source == source("root-file"))
        .unwrap()
        .locator = "file/models/other.gltf".into();
    assert!(renamed_locator.resolve(&fixture.bindings).is_err());

    let mut wrong_sidecar = fixture.draft.clone();
    wrong_sidecar
        .sources
        .iter_mut()
        .find(|file| file.kind == SourceFileKind::Sidecar)
        .unwrap()
        .source = source("selected-material");
    assert!(wrong_sidecar.resolve(&fixture.bindings).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_snapshot_and_dependency_manifests_cannot_disagree() {
    let fixture = Fixture::new();
    let mut digest = fixture.draft.clone();
    digest.sources[0].digest = BlobId::for_bytes(b"other root");
    assert!(
        digest.resolve(&fixture.bindings).is_err(),
        "resolving dependencies from altered source metadata must still reject the old recipe fingerprint"
    );

    let mut recipe = fixture.draft.clone();
    recipe.recipe.snapshot_digest = BlobId::for_bytes(b"another source manifest");
    assert!(recipe.resolve(&fixture.bindings).is_err());

    let mut manifest = fixture.record();
    manifest.report.dependencies[0].digest = BlobId::for_bytes(b"another dependency");
    assert!(manifest.validate().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn derived_sources_do_not_inflate_inputs_but_all_retained_bytes_obey_output_statistics() {
    let fixture = Fixture::new();
    let record = fixture.record();
    assert_eq!(record.report.dependencies.len(), 2);
    let input = record
        .sources
        .iter()
        .filter(|file| matches!(file.kind, SourceFileKind::Root | SourceFileKind::Dependency))
        .map(|file| file.len)
        .sum::<u64>();
    let retained = record.sources.iter().map(|file| file.len).sum::<u64>();
    assert_eq!(record.report.statistics.input_bytes, input);
    assert_eq!(record.report.statistics.output_bytes, retained);
    assert!(retained > input);

    let mut bad_input = fixture.draft.clone();
    bad_input.statistics.input_bytes = retained;
    assert!(bad_input.resolve(&fixture.bindings).is_err());
    let mut bad_output = fixture.draft.clone();
    let unique_bytes = record.blocks.iter().map(|block| block.len).sum();
    bad_output.statistics.output_bytes = unique_bytes;
    bad_output.budget.max_output_bytes = unique_bytes;
    assert!(bad_output.resolve(&fixture.bindings).is_err());
    let mut no_blocks = fixture.draft.clone();
    no_blocks.statistics.output_blobs = 0;
    no_blocks.budget.max_output_blobs = 0;
    assert!(no_blocks.resolve(&fixture.bindings).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn chunk_spans_block_manifests_and_payload_digests_are_verified() {
    let fixture = Fixture::new();
    let mut truncated_source = fixture.draft.clone();
    truncated_source.sources[0].chunks.pop();
    assert!(truncated_source.resolve(&fixture.bindings).is_err());
    let mut overflowing_span = fixture.draft.clone();
    overflowing_span.sources[0].chunks[0].offset = u64::MAX;
    assert!(overflowing_span.resolve(&fixture.bindings).is_err());
    let record = fixture.record();
    let mut manifest: Vec<_> = record
        .blocks
        .iter()
        .map(|block| BlobReference {
            role: block.role.clone(),
            blob: block.blob,
            len: block.len,
        })
        .collect();
    manifest.pop();
    assert!(record.validate_blob_manifest(&manifest).is_err());
    let mut damaged = fixture.payloads["source/dependency"].clone();
    damaged[0] ^= 1;
    assert!(record.validate_blob("source/dependency", &damaged).is_err());
    assert!(record.validate_blob("not-a-role", &damaged).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn one_asset_cannot_mix_baseline_revisions_across_local_mappings() {
    let fixture = Fixture::new();
    let mut record = fixture.record();
    let mut ids = SequenceIdGenerator::new(920_000);
    let other_revision = ids.generate();
    let node = source("selected-node");
    record
        .source_map
        .mappings
        .iter_mut()
        .find(|mapping| mapping.source == node)
        .unwrap()
        .target
        .baseline_revision = Some(other_revision);
    record
        .report
        .outcomes
        .iter_mut()
        .find(|outcome| outcome.source == node)
        .unwrap()
        .target
        .as_mut()
        .unwrap()
        .baseline_revision = Some(other_revision);
    assert!(record.validate().is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn snapshot_fingerprint_is_order_independent_and_rejects_duplicate_paths() {
    let first = ("models/a.gltf", BlobId::for_bytes(b"a"), 1);
    let second = ("models/b.bin", BlobId::for_bytes(b"b"), 1);
    // Document indentation must not change the v1 compact source fingerprint contract.
    let compact = serde_json::to_vec(&[first, second]).unwrap();
    assert_eq!(
        source_snapshot_digest([second, first]).unwrap(),
        BlobId::for_bytes(&compact)
    );
    assert_ne!(
        source_snapshot_digest([first, second]).unwrap(),
        BlobId::for_bytes(&serde_json::to_vec_pretty(&[first, second]).unwrap())
    );
    assert_eq!(
        source_snapshot_digest([first, second]).unwrap(),
        source_snapshot_digest([second, first]).unwrap()
    );
    assert!(source_snapshot_digest([first, first]).is_err());
    assert_ne!(
        source_snapshot_digest([first]).unwrap(),
        source_snapshot_digest([second]).unwrap()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn maximum_source_path_and_its_file_locator_survive_record_encoding() {
    let root_name = format!(
        "{}/{}.gltf",
        vec!["a".repeat(200); 5].join("/"),
        "r".repeat(14)
    );
    assert_eq!(root_name.len(), 1024);
    let fixture = Fixture::with_root_name(&root_name);
    let record = fixture.record();
    assert!(
        record
            .recipe
            .sidecar
            .iter()
            .any(|entry| entry.locator.len() == 1029)
    );
    let reopened = ImportRecord::decode(&record.encode().unwrap()).unwrap();
    assert_eq!(reopened.recipe.root_name, root_name);
    assert_eq!(reopened.recipe.selected_scene, Some(1));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn selected_scene_must_exist_in_the_exact_snapshot_sidecar() {
    let fixture = Fixture::new();
    let mut unavailable = fixture.draft.clone();
    unavailable.recipe.selected_scene = Some(99);
    assert!(unavailable.resolve(&fixture.bindings).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn wire_records_reject_unknown_fields_schemas_and_oversized_descriptors() {
    let fixture = Fixture::new();
    let mut value = serde_json::to_value(fixture.record()).unwrap();
    value["recipe"]["unrecognized_option"] = serde_json::json!(true);
    assert!(ImportRecord::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    let mut schema = fixture.draft.clone();
    schema.schema_version += 1;
    assert!(schema.encode().is_err());
    assert!(ImportRecordDraft::decode(&serde_json::to_vec(&schema).unwrap()).is_err());
    let oversized = vec![b' '; MAX_DESCRIPTOR_BYTES + 1];
    assert!(ImportRecord::decode(&oversized).is_err());
    assert!(ImportRecordDraft::decode(&oversized).is_err());
}

#[test]
fn current_record_and_draft_reject_old_generation_and_old_static_recipe() {
    let fixture = Fixture::new();
    for original in [
        serde_json::to_value(fixture.record()).unwrap(),
        serde_json::to_value(&fixture.draft).unwrap(),
    ] {
        let mut old = original.clone();
        old.as_object_mut().unwrap().remove("format_generation");
        let bytes = serde_json::to_vec(&old).unwrap();
        assert!(ImportRecord::decode(&bytes).is_err());
        assert!(ImportRecordDraft::decode(&bytes).is_err());
        let mut wrong = original;
        wrong["format_generation"] = "old".into();
        let bytes = serde_json::to_vec(&wrong).unwrap();
        assert!(ImportRecord::decode(&bytes).is_err());
        assert!(ImportRecordDraft::decode(&bytes).is_err());
    }
    let mut old = fixture.draft.clone();
    old.recipe.format = "gltf.static.v1".into();
    assert!(old.resolve(&fixture.bindings).is_err());
    for (recipe, profile) in [
        ("gltf.static.v2", "cell.static-gltf-v2"),
        ("gltf.static.v2", "cell.gltf-punctual-v1"),
        ("gltf.animated.v1", "cell.gltf-animated-v1"),
        ("gltf.animated.v1", "cell.gltf-animated-punctual-v1"),
    ] {
        let mut current = fixture.draft.clone();
        current.recipe.format = recipe.into();
        current.importer.profile = profile.into();
        current
            .resolve(&fixture.bindings)
            .unwrap()
            .validate()
            .unwrap();
    }
    let mut unknown = fixture.draft.clone();
    unknown.recipe.format = "gltf.animated.v1".into();
    unknown.importer.profile = "cell.gltf-animated-unknown".into();
    assert!(unknown.resolve(&fixture.bindings).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn gltf_record_and_draft_current_json_bytes_are_stable() {
    // Captured from 40e6446e before selected_scene became required nullable.
    let fixture = Fixture::new();
    for (recipe, profile, record_hash, draft_hash) in [
        (
            "gltf.static.v2",
            "cell.static-gltf-v2",
            "adff9e43e86943156c5ef4e05caef595f5c76c2f7144b0540ace52cb98bc9329",
            "b01890355d269c22fa5a3d3f682bb96e025b92cddb9723c43394dd248839ac36",
        ),
        (
            "gltf.static.v2",
            "cell.gltf-punctual-v1",
            "0d56a815f8dfa04305e0133bcc712e17c99a891d84e0056a1ca531c95ffbdd36",
            "cc3be4e76078cc62306dd9929709b0d653ad05e77c637a5e013a082b3431b494",
        ),
        (
            "gltf.animated.v1",
            "cell.gltf-animated-v1",
            "f5e573d23138509890470efabd34d0842bfe392d07cef4524b08cb6c1ce85bd3",
            "2fc9fdfacd10dea218eb1dc8ef920070a3e32a7df56c5a70ea849366f86455f7",
        ),
        (
            "gltf.animated.v1",
            "cell.gltf-animated-punctual-v1",
            "67c3a5742637b0267124515cacd2f89c21ca68802f1a35af31ad7bc77bfa4a20",
            "5ee150e5a6aa54c5f3c5cd8c8896823f60ea6b351d86cf1d0d4296abd71688c6",
        ),
    ] {
        let mut draft = fixture.draft.clone();
        draft.recipe.format = recipe.into();
        draft.importer.profile = profile.into();
        let record = draft.resolve(&fixture.bindings).unwrap();
        assert_eq!(
            BlobId::for_bytes(&record.encode().unwrap()).hex(),
            record_hash,
            "{profile}"
        );
        assert_eq!(
            BlobId::for_bytes(&draft.encode().unwrap()).hex(),
            draft_hash,
            "{profile}"
        );
        assert_eq!(
            serde_json::to_value(&record).unwrap()["recipe"]["selected_scene"],
            serde_json::json!(1)
        );
    }
}

fn hdr_fixture() -> Fixture {
    let root_name = "studio/environment.hdr";
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend_from_slice(&[128, 64, 32, 130, 128, 16, 0, 133]);
    let identity = SourceIdentity {
        project_namespace: "hdr-source-namespace".into(),
        object: SourceObjectIdentity::Persistent {
            id: "host-maintained-source".into(),
        },
    };
    let payloads: BTreeMap<String, Vec<u8>> = [
        ("source-0".into(), bytes[..16].to_vec()),
        ("source-1".into(), bytes[16..].to_vec()),
    ]
    .into();
    let blocks: Vec<_> = payloads
        .iter()
        .map(|(role, bytes)| DataBlock {
            role: role.clone(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        })
        .collect();
    let sources = vec![SourceFileSnapshot {
        kind: SourceFileKind::Root,
        source: identity.clone(),
        name: root_name.into(),
        digest: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
        chunks: blocks
            .iter()
            .map(|b| BlobSpan {
                role: b.role.clone(),
                offset: 0,
                len: b.len,
            })
            .collect(),
    }];
    let mut ids = SequenceIdGenerator::new(934000);
    let bindings = BTreeMap::from([(
        "hdr-texture".into(),
        AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        },
    )]);
    Fixture {
        draft: ImportRecordDraft {
            format_generation: cell_3d::FORMAT_GENERATION.into(),
            schema_id: "cell.import_record_draft".into(),
            schema_version: 1,
            recipe: ImportRecipe {
                format: HDR_TEXTURE_RECIPE.into(),
                root_name: root_name.into(),
                selected_scene: None,
                snapshot_digest: source_snapshot_digest([(
                    root_name,
                    BlobId::for_bytes(&bytes),
                    bytes.len() as u64,
                )])
                .unwrap(),
                sidecar: vec![SourceLocator {
                    locator: format!("file/{root_name}"),
                    source: identity.clone(),
                }],
            },
            blocks,
            sources,
            importer: ImporterIdentity {
                name: "cell_3d_tools".into(),
                version: "0.1.0".into(),
                profile: HDR_TEXTURE_IMPORT_PROFILE.into(),
            },
            objects: vec![ImportedObjectDraft {
                source: identity,
                target_slot: Some("hdr-texture".into()),
                local_id: None,
                fidelity: ImportFidelity::Exact,
                losses: vec![],
                required_action: None,
            }],
            warnings: vec![],
            budget: ImportBudget::default(),
            statistics: ImportStatistics {
                input_bytes: bytes.len() as u64,
                decoded_bytes: 40,
                output_bytes: bytes.len() as u64 + 16,
                input_objects: 1,
                output_assets: 1,
                output_blobs: 3,
            },
        },
        bindings,
        payloads,
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn hdr_record_uses_one_real_file_identity_one_pinned_root_and_explicit_null_scene() {
    let fixture = hdr_fixture();
    let record = fixture.record();
    assert_eq!(record.recipe.format, HDR_TEXTURE_RECIPE);
    assert_eq!(record.recipe.selected_scene, None);
    assert_eq!(record.recipe.sidecar.len(), 1);
    assert!(record.recipe.sidecar[0].locator.starts_with("file/"));
    assert_eq!(record.references(), vec![fixture.bindings["hdr-texture"]]);
    let encoded = record.encode().unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&encoded).unwrap()["recipe"]["selected_scene"],
        serde_json::Value::Null
    );
    assert_eq!(ImportRecord::decode(&encoded).unwrap(), record);
    assert_eq!(
        ImportRecordDraft::decode(&fixture.draft.encode().unwrap()).unwrap(),
        fixture.draft
    );
    let bytes: Vec<_> = record.sources[0]
        .chunks
        .iter()
        .flat_map(|span| {
            fixture.payloads[&span.role][span.offset as usize..(span.offset + span.len) as usize]
                .to_vec()
        })
        .collect();
    assert_eq!(BlobId::for_bytes(&bytes), record.sources[0].digest);
    for block in &record.blocks {
        record
            .validate_blob(&block.role, &fixture.payloads[&block.role])
            .unwrap();
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn required_nullable_selected_scene_rejects_missing_or_wrong_profile_values_in_both_envelopes() {
    for fixture in [Fixture::new(), hdr_fixture()] {
        let hdr = fixture.draft.recipe.format == HDR_TEXTURE_RECIPE;
        for original in [
            serde_json::to_value(fixture.record()).unwrap(),
            serde_json::to_value(&fixture.draft).unwrap(),
        ] {
            let is_draft = original["schema_id"] == "cell.import_record_draft";
            let accepted = |v: &serde_json::Value| {
                if is_draft {
                    ImportRecordDraft::decode(&serde_json::to_vec(v).unwrap()).is_ok()
                } else {
                    ImportRecord::decode(&serde_json::to_vec(v).unwrap()).is_ok()
                }
            };
            assert!(accepted(&original));
            let mut missing = original.clone();
            missing["recipe"]
                .as_object_mut()
                .unwrap()
                .remove("selected_scene");
            assert!(!accepted(&missing), "missing must not be treated as null");
            let mut wrong = original.clone();
            wrong["recipe"]["selected_scene"] = if hdr {
                serde_json::json!(0)
            } else {
                serde_json::Value::Null
            };
            assert!(!accepted(&wrong));
            let mut unknown = original.clone();
            unknown["recipe"]["format"] = serde_json::json!("hdr.texture.v2");
            assert!(!accepted(&unknown));
            let mut extra = original.clone();
            extra["recipe"]["image_root"] = serde_json::json!("invented");
            assert!(!accepted(&extra));
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn hdr_profile_does_not_accept_gltf_targets_extra_sources_foreign_identity_or_unpinned_output() {
    let fixture = hdr_fixture();
    let base = fixture.record();
    let mut cases = Vec::new();
    let mut wrong = base.clone();
    wrong.report.importer.profile = "cell.static-gltf-v2".into();
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.recipe.selected_scene = Some(0);
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.recipe.sidecar[0].locator = "scene/0".into();
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.recipe.sidecar.push(SourceLocator {
        locator: "image/root".into(),
        source: wrong.sources[0].source.clone(),
    });
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.sources.push(wrong.sources[0].clone());
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.source_map.mappings[0].source = source("foreign");
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.report.outcomes[0].source = source("foreign");
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.report.statistics.input_objects = 2;
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.source_map.mappings[0].target.local_id = Some("not-root".into());
    wrong.report.outcomes[0].target = Some(wrong.source_map.mappings[0].target.clone());
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.source_map.mappings[0].target.baseline_revision = None;
    wrong.report.outcomes[0].target = Some(wrong.source_map.mappings[0].target.clone());
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.report.outcomes[0].fidelity = ImportFidelity::PreservedOnly;
    wrong.report.outcomes[0].losses = vec![ImportLoss {
        feature: "preserved".into(),
        description: "no actual conversion".into(),
    }];
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.report.warnings.push(ImportWarning {
        code: "foreign".into(),
        message: "warning for another source".into(),
        source: Some(source("foreign")),
    });
    cases.push(wrong);
    let mut wrong = base.clone();
    wrong.recipe.snapshot_digest = BlobId::for_bytes(b"other source snapshot");
    cases.push(wrong);
    // Internally consistent generic provenance with a second target is still outside HDR v1.
    let mut wrong = base.clone();
    let mut other = wrong.sources[0].source.clone();
    other.object = SourceObjectIdentity::Persistent {
        id: "second-output".into(),
    };
    let mut ids = SequenceIdGenerator::new(965000);
    let target = SourceTarget {
        asset: ids.generate(),
        local_id: None,
        baseline_revision: Some(ids.generate()),
    };
    wrong.recipe.sidecar.push(SourceLocator {
        locator: "generated/extra".into(),
        source: other.clone(),
    });
    wrong.source_map.mappings.push(SourceMapping {
        source: other.clone(),
        target: target.clone(),
    });
    wrong.report.outcomes.push(ImportOutcome {
        source: other,
        target: Some(target),
        fidelity: ImportFidelity::Exact,
        losses: vec![],
        required_action: None,
    });
    wrong.report.statistics.input_objects = 2;
    wrong.report.statistics.output_assets = 2;
    wrong.report.validate().unwrap();
    wrong.source_map.validate().unwrap();
    cases.push(wrong);
    for (index, record) in cases.iter().enumerate() {
        assert!(record.validate().is_err(), "case {index}");
        assert!(
            ImportRecord::decode(&serde_json::to_vec(record).unwrap()).is_err(),
            "case {index}"
        );
    }
    let mut bindings = fixture.bindings.clone();
    bindings.get_mut("hdr-texture").unwrap().revision = None;
    assert!(fixture.draft.resolve(&bindings).is_err());
    let mut bindings = fixture.bindings.clone();
    bindings.insert("unused".into(), fixture.bindings["hdr-texture"]);
    assert!(fixture.draft.resolve(&bindings).is_err());
}
