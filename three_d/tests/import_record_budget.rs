//! Final import identities must not fail solely because optional JSON whitespace exceeds budget.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{
    asset::{AssetError, AssetRef, BlobSpan, DataBlock, MAX_DESCRIPTOR_BYTES},
    import_record::*,
    provenance::*,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use std::collections::BTreeMap;

fn identity(label: &str) -> SourceIdentity {
    SourceIdentity {
        project_namespace: "bounded-import-codec-fixture".into(),
        object: SourceObjectIdentity::Sidecar { id: label.into() },
    }
}

fn record(node_count: usize) -> ImportRecord {
    let root_name = "objects.gltf";
    let payload = br#"{"asset":{"version":"2.0"},"scenes":[{}],"scene":0}"#;
    let digest = BlobId::for_bytes(payload);
    let len = payload.len() as u64;
    let mut sidecar = vec![
        SourceLocator {
            locator: format!("file/{root_name}"),
            source: identity("retained-root"),
        },
        SourceLocator {
            locator: "scene/0".into(),
            source: identity("selected-scene"),
        },
        SourceLocator {
            locator: "generated/prefab/scene/0".into(),
            source: identity("generated-prefab"),
        },
    ];
    let exact = |source, target_slot, local_id| ImportedObjectDraft {
        source,
        target_slot: Some(target_slot),
        local_id,
        fidelity: ImportFidelity::Exact,
        losses: vec![],
        required_action: None,
    };
    let mut objects = vec![
        exact(identity("selected-scene"), "model".into(), None),
        exact(identity("generated-prefab"), "prefab".into(), None),
    ];
    for index in 0..node_count {
        let source = identity(&format!("assigned-object-identity-{index:08}"));
        sidecar.push(SourceLocator {
            locator: format!("node/{index}"),
            source: source.clone(),
        });
        objects.push(exact(
            source,
            "model".into(),
            Some(format!("stable-node-{index:08}")),
        ));
    }
    let draft = ImportRecordDraft {
        schema_id: "cell.import_record_draft".into(),
        schema_version: 1,
        recipe: ImportRecipe {
            format: "gltf.static.v2".into(),
            root_name: root_name.into(),
            selected_scene: Some(0),
            snapshot_digest: source_snapshot_digest([(root_name, digest, len)]).unwrap(),
            sidecar,
        },
        blocks: vec![DataBlock {
            role: "source/root".into(),
            blob: digest,
            len,
        }],
        sources: vec![SourceFileSnapshot {
            kind: SourceFileKind::Root,
            source: identity("retained-root"),
            name: root_name.into(),
            digest,
            len,
            chunks: vec![BlobSpan {
                role: "source/root".into(),
                offset: 0,
                len,
            }],
        }],
        importer: ImporterIdentity {
            name: "fixture.importer".into(),
            version: "1".into(),
            profile: "cell.static-gltf-v2".into(),
        },
        objects,
        warnings: vec![],
        budget: ImportBudget::default(),
        statistics: ImportStatistics {
            input_bytes: len,
            decoded_bytes: 0,
            output_bytes: len,
            input_objects: node_count as u64 + 2,
            output_assets: 2,
            output_blobs: 1,
        },
    };
    let mut ids = SequenceIdGenerator::new(83_000);
    let bindings = BTreeMap::from([
        (
            "model".into(),
            AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
        ),
        (
            "prefab".into(),
            AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
        ),
    ]);
    draft.resolve(&bindings).unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn small_record_keeps_deterministic_pretty_encoding() {
    let record = record(4);
    let expected = serde_json::to_vec_pretty(&record).unwrap();
    assert!(expected.len() < MAX_DESCRIPTOR_BYTES);
    assert_eq!(record.encode().unwrap(), expected);
    assert_eq!(ImportRecord::decode(&expected).unwrap(), record);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_large_record_falls_back_to_compact_without_losing_any_identity() {
    // Select by the public byte ceiling, not a particular application's object count.
    let (record, pretty) = (64..=4096)
        .step_by(64)
        .map(|count| {
            let record = record(count);
            let pretty = serde_json::to_vec_pretty(&record).unwrap();
            (record, pretty)
        })
        .find(|(_, pretty)| pretty.len() > MAX_DESCRIPTOR_BYTES)
        .expect("bounded generic source-map fixture exceeds pretty byte limit");
    record.validate().unwrap();
    let compact = serde_json::to_vec(&record).unwrap();
    assert!(pretty.len() > MAX_DESCRIPTOR_BYTES);
    assert!(compact.len() <= MAX_DESCRIPTOR_BYTES);
    let encoded = record.encode().unwrap();
    assert_eq!(encoded, compact);
    assert_eq!(record.encode().unwrap(), encoded);
    assert!(matches!(
        ImportRecord::decode(&pretty),
        Err(AssetError::Budget)
    ));
    let reopened = ImportRecord::decode(&encoded).unwrap();
    assert_eq!(reopened, record);
    assert_eq!(reopened.recipe.sidecar.len(), record.recipe.sidecar.len());
    assert_eq!(reopened.source_map.mappings, record.source_map.mappings);
    assert_eq!(reopened.report.outcomes, record.report.outcomes);
    assert_eq!(reopened.references(), record.references());
    assert!(
        reopened
            .references()
            .iter()
            .all(|reference| reference.revision.is_some())
    );
    assert_eq!(reopened.encode().unwrap(), encoded);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn compact_content_that_exceeds_byte_budget_still_fails_on_write_and_read() {
    let record = record(4096);
    record.validate().unwrap();
    let compact = serde_json::to_vec(&record).unwrap();
    assert!(compact.len() > MAX_DESCRIPTOR_BYTES);
    assert!(matches!(record.encode(), Err(AssetError::Budget)));
    assert!(matches!(
        ImportRecord::decode(&compact),
        Err(AssetError::Budget)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn compact_fallback_does_not_relax_the_semantic_validation_gate() {
    let mut record = record(4);
    record.source_map.mappings[0].target.baseline_revision = None;
    assert!(record.validate().is_err());
    assert!(record.encode().is_err());
}
