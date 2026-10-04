#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::provenance::*;
use db::{AssetId, AssetRevisionId, BlobId};

fn asset(value: u32) -> AssetId {
    format!("asset:00000000-0000-0000-0000-{value:012}")
        .parse()
        .unwrap()
}

fn revision(value: u32) -> AssetRevisionId {
    format!("revision:00000000-0000-0000-0000-{value:012}")
        .parse()
        .unwrap()
}

fn source(namespace: &str, object: &str) -> SourceIdentity {
    SourceIdentity {
        project_namespace: namespace.into(),
        object: SourceObjectIdentity::Persistent { id: object.into() },
    }
}

fn target(value: u32) -> SourceTarget {
    SourceTarget {
        asset: asset(value),
        local_id: Some("mesh-main".into()),
        baseline_revision: Some(revision(value + 10)),
    }
}

fn source_map() -> SourceMap {
    let mut map = SourceMap::new();
    map.mappings.push(SourceMapping {
        source: source("project-a", "mesh-guid"),
        target: target(1),
    });
    map
}

fn report() -> ImportReport {
    let mut report = ImportReport::new(ImporterIdentity {
        name: "fixture.converter".into(),
        version: "1.2.3".into(),
        profile: "static-mesh-v1".into(),
    });
    report.dependencies.push(SourceDependencyDigest {
        source: source("project-a", "document-guid"),
        digest: BlobId::for_bytes(b"file"),
        byte_length: 4,
    });
    report.outcomes.push(ImportOutcome {
        source: source("project-a", "mesh-guid"),
        target: Some(target(1)),
        fidelity: ImportFidelity::Exact,
        losses: vec![],
        required_action: None,
    });
    report.statistics = ImportStatistics {
        input_bytes: 4,
        decoded_bytes: 8,
        output_bytes: 4,
        input_objects: 1,
        output_assets: 1,
        output_blobs: 1,
    };
    report
}

fn loss() -> ImportLoss {
    ImportLoss {
        feature: "procedural-material".into(),
        description: "Animated parameters were baked at the declared source time.".into(),
    }
}

fn warning() -> ImportWarning {
    ImportWarning {
        code: "source-color-profile".into(),
        message: "The source supplied no color profile.\nReview the selected profile.".into(),
        source: Some(source("project-a", "document-guid")),
    }
}

fn assert_budget(error: ProvenanceError, field: &'static str) {
    assert!(
        matches!(error, ProvenanceError::BudgetExceeded { field: actual, .. } if actual == field),
        "{error:?}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_map_v1_bytes_and_persistent_identities_round_trip() {
    let map = source_map();
    map.validate().unwrap();
    let expected = r#"{"format_generation":"cell-baseline-1","schema_id":"cell.source_map","schema_version":1,"mappings":[{"source":{"project_namespace":"project-a","object":{"kind":"persistent","id":"mesh-guid"}},"target":{"asset":"asset:00000000-0000-0000-0000-000000000001","local_id":"mesh-main","baseline_revision":"revision:00000000-0000-0000-0000-000000000011"}}]}"#;
    assert_eq!(serde_json::to_string(&map).unwrap(), expected);
    let reopened = SourceMap::decode(expected.as_bytes()).unwrap();
    assert_eq!(reopened, map);
    let bytes = reopened.encode().unwrap();
    assert!(
        bytes.starts_with(b"{\n  \"format_generation\": \"cell-baseline-1\",\n  \"schema_id\": ")
    );
    assert_eq!(bytes.last(), Some(&b'}'));
    assert_eq!(bytes, serde_json::to_vec_pretty(&map).unwrap());
    let reopened = SourceMap::decode(&bytes).unwrap();
    assert_eq!(reopened, map);
    assert_eq!(reopened.encode().unwrap(), bytes);

    let mut reordered = map.clone();
    reordered.mappings.push(SourceMapping {
        source: SourceIdentity {
            project_namespace: "project-b".into(),
            object: SourceObjectIdentity::Sidecar {
                id: "sidecar-mesh-id".into(),
            },
        },
        target: target(2),
    });
    reordered.mappings.reverse();
    reordered.validate().unwrap();
    assert_eq!(
        reordered.mappings[1], map.mappings[0],
        "position changes must not create another identity"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn import_report_reads_compact_and_emits_stable_pretty_json() {
    let mut value = report();
    value.warnings.push(warning());
    let compact = serde_json::to_vec(&value).unwrap();
    let decoded = ImportReport::decode(&compact).unwrap();
    assert_eq!(decoded, value);
    let bytes = decoded.encode().unwrap();
    assert!(
        bytes.starts_with(b"{\n  \"format_generation\": \"cell-baseline-1\",\n  \"schema_id\": ")
    );
    assert_eq!(bytes.last(), Some(&b'}'));
    assert_eq!(bytes, serde_json::to_vec_pretty(&value).unwrap());
    let reopened = ImportReport::decode(&bytes).unwrap();
    assert_eq!(reopened, value);
    assert_eq!(reopened.encode().unwrap(), bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pretty_source_map_bytes_keep_the_original_descriptor_budget() {
    let mut map = SourceMap::new();
    map.mappings = (1..=3_000)
        .map(|index| SourceMapping {
            source: source("project-a", &format!("mesh-guid-{index}")),
            target: target(index),
        })
        .collect();
    let compact = serde_json::to_vec(&map).unwrap();
    assert!(compact.len() <= MAX_PROVENANCE_BYTES);
    assert!(serde_json::to_vec_pretty(&map).unwrap().len() > MAX_PROVENANCE_BYTES);
    assert_eq!(SourceMap::decode(&compact).unwrap(), map);
    assert_budget(map.encode().unwrap_err(), "descriptor_bytes");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_identity_requires_an_explicit_persistent_or_sidecar_contract() {
    for json in [
        r#"{"kind":"array_index","index":0}"#,
        r#"{"kind":"persistent","id":"mesh-guid","array_index":0}"#,
        r#"{"kind":"persistent","id":0}"#,
    ] {
        assert!(serde_json::from_str::<SourceObjectIdentity>(json).is_err());
    }
    let mut map = source_map();
    map.mappings[0].source.object = SourceObjectIdentity::Sidecar { id: "".into() };
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::InvalidText {
            field: "source.object.id"
        })
    );
    map = source_map();
    map.mappings[0].source.project_namespace = " \t".into();
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::InvalidText {
            field: "source.project_namespace"
        })
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn duplicate_sources_and_targets_cannot_alias_across_versions() {
    let mut map = source_map();
    let mut other = map.mappings[0].clone();
    other.target = target(2);
    map.mappings.push(other);
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::DuplicateSource { index: 1 })
    );

    map.mappings[1].source.project_namespace = "another-project".into();
    map.validate().unwrap();
    map.mappings[1].target = map.mappings[0].target.clone();
    map.mappings[1].target.baseline_revision = Some(revision(99));
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::DuplicateTarget { index: 1 })
    );
    map.mappings[1].target.local_id = Some("another-stable-mesh".into());
    map.validate().unwrap();

    map.mappings[0].target.local_id = None;
    map.mappings[1].target.local_id = None;
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::DuplicateTarget { index: 1 })
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unsupported_schemas_and_unknown_fields_are_never_silently_dropped() {
    for version in [0, 2, u32::MAX] {
        let mut map = source_map();
        map.schema_version = version;
        assert!(matches!(
            map.validate(),
            Err(ProvenanceError::UnsupportedSchema { .. })
        ));
        let mut report = report();
        report.schema_version = version;
        assert!(matches!(
            report.validate(),
            Err(ProvenanceError::UnsupportedSchema { .. })
        ));
    }
    let mut map = source_map();
    map.schema_id = "cell.future-source-map".into();
    assert!(matches!(
        map.validate(),
        Err(ProvenanceError::UnsupportedSchema { .. })
    ));

    for location in 0..5 {
        let mut value = serde_json::to_value(source_map()).unwrap();
        let object = match location {
            0 => &mut value,
            1 => &mut value["mappings"][0],
            2 => &mut value["mappings"][0]["source"],
            3 => &mut value["mappings"][0]["source"]["object"],
            4 => &mut value["mappings"][0]["target"],
            _ => unreachable!(),
        };
        object
            .as_object_mut()
            .unwrap()
            .insert("future_required_semantics".into(), true.into());
        assert!(
            serde_json::from_value::<SourceMap>(value).is_err(),
            "location {location}"
        );
    }
    for location in 0..8 {
        let mut report = report();
        report.outcomes[0].fidelity = ImportFidelity::Baked;
        report.outcomes[0].losses.push(loss());
        report.warnings.push(warning());
        let mut value = serde_json::to_value(report).unwrap();
        let object = match location {
            0 => &mut value,
            1 => &mut value["importer"],
            2 => &mut value["dependencies"][0],
            3 => &mut value["outcomes"][0],
            4 => &mut value["outcomes"][0]["losses"][0],
            5 => &mut value["warnings"][0],
            6 => &mut value["budget"],
            7 => &mut value["statistics"],
            _ => unreachable!(),
        };
        object
            .as_object_mut()
            .unwrap()
            .insert("future_required_semantics".into(), true.into());
        assert!(
            serde_json::from_value::<ImportReport>(value).is_err(),
            "location {location}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn non_exact_reports_preserve_explicit_losses_warnings_and_required_actions() {
    for fidelity in [
        ImportFidelity::Exact,
        ImportFidelity::Baked,
        ImportFidelity::Approximate,
        ImportFidelity::PreservedOnly,
        ImportFidelity::Unsupported,
        ImportFidelity::Failed,
    ] {
        let mut report = report();
        report.outcomes[0].fidelity = fidelity;
        if fidelity != ImportFidelity::Exact {
            report.outcomes[0].losses.push(loss());
            report.outcomes[0].required_action =
                Some("Review the stated material approximation.".into());
        }
        if matches!(
            fidelity,
            ImportFidelity::Unsupported | ImportFidelity::Failed
        ) {
            report.outcomes[0].target = None;
            report.statistics.output_assets = 0;
            report.statistics.output_bytes = 0;
            report.statistics.output_blobs = 0;
        }
        report.warnings.push(warning());
        report.validate().unwrap();
        let reopened: ImportReport =
            serde_json::from_slice(&serde_json::to_vec(&report).unwrap()).unwrap();
        reopened.validate().unwrap();
        assert_eq!(reopened, report);
    }
    let mut report = report();
    report.outcomes[0].losses.push(loss());
    assert!(matches!(
        report.validate(),
        Err(ProvenanceError::InvalidOutcome { index: 0, .. })
    ));
    report.outcomes[0].losses.clear();
    report.outcomes[0].fidelity = ImportFidelity::Approximate;
    assert!(matches!(
        report.validate(),
        Err(ProvenanceError::InvalidOutcome { index: 0, .. })
    ));
    report.outcomes[0].fidelity = ImportFidelity::Unsupported;
    report.outcomes[0].losses.push(loss());
    assert!(matches!(
        report.validate(),
        Err(ProvenanceError::InvalidOutcome { index: 0, .. })
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn report_uniqueness_and_statistics_are_checked_against_records() {
    let mut value = report();
    value.dependencies.push(value.dependencies[0].clone());
    value.statistics.input_bytes = 8;
    assert_eq!(
        value.validate(),
        Err(ProvenanceError::DuplicateDependency { index: 1 })
    );

    value = report();
    value.outcomes.push(value.outcomes[0].clone());
    value.statistics.input_objects = 2;
    assert_eq!(
        value.validate(),
        Err(ProvenanceError::DuplicateSource { index: 1 })
    );
    value.outcomes[1].source = source("project-a", "different-mesh");
    value.outcomes[1].target.as_mut().unwrap().baseline_revision = Some(revision(99));
    assert_eq!(
        value.validate(),
        Err(ProvenanceError::DuplicateTarget { index: 1 })
    );

    for field in ["input_bytes", "input_objects", "output_assets"] {
        let mut value = report();
        match field {
            "input_bytes" => value.statistics.input_bytes = 3,
            "input_objects" => value.statistics.input_objects = 0,
            "output_assets" => value.statistics.output_assets = 0,
            _ => unreachable!(),
        }
        assert_eq!(
            value.validate(),
            Err(ProvenanceError::InconsistentStatistics { field })
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn count_and_utf8_text_budgets_include_repeated_metadata() {
    let limits = ProvenanceLimits {
        max_mappings: 0,
        ..Default::default()
    };
    assert_budget(
        source_map().validate_with_limits(&limits).unwrap_err(),
        "mappings",
    );
    for field in ["dependencies", "outcomes", "warnings", "losses"] {
        let mut value = report();
        let mut limits = ProvenanceLimits::default();
        match field {
            "dependencies" => limits.max_dependencies = 0,
            "outcomes" => limits.max_outcomes = 0,
            "warnings" => {
                limits.max_warnings = 0;
                value.warnings.push(warning());
            }
            "losses" => {
                limits.max_losses = 0;
                value.outcomes[0].fidelity = ImportFidelity::Baked;
                value.outcomes[0].losses.push(loss());
            }
            _ => unreachable!(),
        }
        assert_budget(value.validate_with_limits(&limits).unwrap_err(), field);
    }
    let mut map = source_map();
    map.mappings[0].target.local_id = Some("网格".into());
    let limits = ProvenanceLimits {
        max_local_id_bytes: 5,
        ..Default::default()
    };
    assert_eq!(
        map.validate_with_limits(&limits),
        Err(ProvenanceError::BudgetExceeded {
            field: "target.local_id",
            actual: 6,
            limit: 5
        })
    );
    map.mappings[0].target.local_id = Some(" \n".into());
    assert_eq!(
        map.validate(),
        Err(ProvenanceError::InvalidText {
            field: "target.local_id"
        })
    );

    let map = source_map();
    let required =
        (SOURCE_MAP_SCHEMA_ID.len() + "project-a".len() + "mesh-guid".len() + "mesh-main".len())
            as u64;
    let mut limits = ProvenanceLimits {
        max_total_text_bytes: required,
        ..Default::default()
    };
    map.validate_with_limits(&limits).unwrap();
    limits.max_total_text_bytes -= 1;
    assert_budget(
        map.validate_with_limits(&limits).unwrap_err(),
        "total_text_bytes",
    );

    let mut value = report();
    value.warnings.push(ImportWarning {
        code: "color".into(),
        message: "颜色".into(),
        source: None,
    });
    let limits = ProvenanceLimits {
        max_text_field_bytes: 5,
        ..Default::default()
    };
    assert_budget(
        value.validate_with_limits(&limits).unwrap_err(),
        "warning.message",
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn declared_and_actual_import_budgets_cannot_override_the_trusted_ceiling() {
    for field in [
        "input_bytes",
        "decoded_bytes",
        "output_bytes",
        "input_objects",
        "output_assets",
        "output_blobs",
    ] {
        for alter_declared in [false, true] {
            let mut value = report();
            let (limit, actual) = match field {
                "input_bytes" => (
                    &mut value.budget.max_input_bytes,
                    &mut value.statistics.input_bytes,
                ),
                "decoded_bytes" => (
                    &mut value.budget.max_decoded_bytes,
                    &mut value.statistics.decoded_bytes,
                ),
                "output_bytes" => (
                    &mut value.budget.max_output_bytes,
                    &mut value.statistics.output_bytes,
                ),
                "input_objects" => (
                    &mut value.budget.max_input_objects,
                    &mut value.statistics.input_objects,
                ),
                "output_assets" => (
                    &mut value.budget.max_output_assets,
                    &mut value.statistics.output_assets,
                ),
                "output_blobs" => (
                    &mut value.budget.max_output_blobs,
                    &mut value.statistics.output_blobs,
                ),
                _ => unreachable!(),
            };
            if alter_declared {
                *limit += 1;
            } else {
                *actual = *limit + 1;
            }
            assert_budget(value.validate().unwrap_err(), field);
        }
    }
    let mut value = report();
    value.budget.max_output_bytes = 3;
    assert_budget(value.validate().unwrap_err(), "output_bytes");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn dependency_byte_totals_use_checked_arithmetic_without_allocating_payloads() {
    let mut value = report();
    value.budget.max_input_bytes = u64::MAX;
    value.statistics.input_bytes = u64::MAX;
    value.dependencies[0].byte_length = u64::MAX;
    value.dependencies.push(SourceDependencyDigest {
        source: source("project-a", "another-document"),
        digest: BlobId::for_bytes(b"another"),
        byte_length: 1,
    });
    let mut limits = ProvenanceLimits::default();
    limits.max_import.max_input_bytes = u64::MAX;
    assert_eq!(
        value.validate_with_limits(&limits),
        Err(ProvenanceError::ArithmeticOverflow {
            field: "dependency_bytes"
        })
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_codec_bounds_untrusted_records_before_parsing() {
    let oversized = vec![b' '; MAX_PROVENANCE_BYTES + 1];
    assert!(SourceMap::decode(&oversized).is_err());
    assert!(ImportReport::decode(&oversized).is_err());
    let map = SourceMap::new();
    assert_eq!(SourceMap::decode(&map.encode().unwrap()).unwrap(), map);
    assert!(
        SourceMap::decode(
            br#"{"format_generation":"cell-baseline-1","schema_id":"cell.source_map","schema_version":1,"mappings":[],"extra":true}"#
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn retained_source_can_have_no_converted_target_without_claiming_an_output_asset() {
    let mut value = report();
    value.outcomes[0].fidelity = ImportFidelity::PreservedOnly;
    value.outcomes[0].target = None;
    value.outcomes[0].losses.push(loss());
    value.statistics.output_assets = 0;
    value.validate().unwrap();
    assert_eq!(
        ImportReport::decode(&value.encode().unwrap()).unwrap(),
        value
    );
    value.outcomes[0].fidelity = ImportFidelity::Approximate;
    assert!(matches!(
        value.validate(),
        Err(ProvenanceError::InvalidOutcome { .. })
    ));
}

#[test]
fn current_provenance_header_identity_is_mandatory_for_map_and_report() {
    let map = source_map();
    let report = report();
    for original in [
        serde_json::to_value(&map).unwrap(),
        serde_json::to_value(&report).unwrap(),
    ] {
        for field in ["format_generation", "schema_id"] {
            let mut missing = original.clone();
            missing.as_object_mut().unwrap().remove(field);
            let bytes = serde_json::to_vec(&missing).unwrap();
            assert!(SourceMap::decode(&bytes).is_err());
            assert!(ImportReport::decode(&bytes).is_err());
            let mut wrong = original.clone();
            wrong[field] = "old".into();
            let bytes = serde_json::to_vec(&wrong).unwrap();
            assert!(SourceMap::decode(&bytes).is_err());
            assert!(ImportReport::decode(&bytes).is_err());
        }
    }
}
