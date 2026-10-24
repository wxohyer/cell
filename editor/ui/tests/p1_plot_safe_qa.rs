//! Real Plot host differential gate. The independent oracle uses the complete
//! definition in the standalone Blueprint typed reducer, then the full UI codec.
//! Legacy Plot scalar ApplyResult is intentionally not an oracle for new P1 semantics.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use blueprint_definition::{BlueprintDefinition, DefinitionId, NodeProperty, NodeTemplate};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommandError, ProjectDocumentBytes, ProjectDomainAdapter, ProjectDomainWorkingState,
};
use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::UiProjectAdapter;

struct DefinitionOnly {
    id: DefinitionId,
}
impl blueprint_editor::EmbeddedBlueprintHost for DefinitionOnly {
    fn schema(&self) -> &'static str {
        "qa.plot-independent-definition.v1"
    }
    fn max_document_bytes(&self) -> usize {
        32 * 1024 * 1024
    }
    fn validate_locations(
        &self,
        definitions: &[BlueprintDefinition],
    ) -> Result<(), ProjectCommandError> {
        assert_eq!(definitions.len(), 1);
        assert_eq!(definitions[0].id, self.id);
        Ok(())
    }
    fn validate_action(
        &self,
        definition: DefinitionId,
        _: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        assert_eq!(definition, self.id);
        Ok(())
    }
    fn validate_delta(
        &self,
        definition: DefinitionId,
        _: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        assert_eq!(definition, self.id);
        Ok(())
    }
    fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8> {
        assert_eq!(definitions.len(), 1);
        serde_json::to_vec_pretty(&definitions[0]).unwrap()
    }
}
fn request(
    _asset: db::AssetId,
    target: SemanticRef,
    field: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target,
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text(field.into()),
            ),
            ("blueprint.property_value".parse().unwrap(), value),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    }
}
fn hot_zero(f: impl FnOnce()) {
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let definition = blueprint_definition::DefinitionWorkCapture::start();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    f();
    ui.stop();
    definition.stop();
    blueprint.stop();
    let u = ui.snapshot().work;
    let d = definition.snapshot();
    let b = blueprint.snapshot();
    assert_eq!(
        (
            u.cold_opens,
            u.full_decodes,
            u.full_encodes,
            u.full_encode_measurements,
            u.materializations,
            u.full_layout_clones
        ),
        (0, 0, 0, 0, 0, 0),
        "{u:?}"
    );
    assert_eq!((d.full_clone_calls, d.full_validate_calls), (0, 0), "{d:?}");
    assert_eq!(
        (
            b.document_decodes,
            b.document_encodes,
            b.typed_decode_attempts,
            b.typed_encode_attempts,
            b.graph_projection_clones,
            b.graph_projection_clone_nodes,
            b.graph_projection_clone_edges
        ),
        (0, 0, 0, 0, 0, 0, 0),
        "{b:?}"
    );
}

#[test]
#[ignore = "requires CELL_P1_QA_UI_FILE in the P1 isolated artifacts directory"]
fn real_plot_wrapped_scalar_matches_independent_definition_and_rejects_unsafe_history() {
    const MARKER: &str = "P1_PLOT_SAFE_QA_COMPLETE";
    const CHILD: &str = "CELL_P1_PLOT_SAFE_QA_CHILD";
    let exact = std::thread::current().name().unwrap().to_owned();
    if std::env::var(CHILD).ok().as_deref() != Some(exact.as_str()) {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &exact,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, &exact)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{stdout}\n{stderr}");
        assert!(
            stdout.contains("1 passed") && stdout.contains(MARKER),
            "child must execute and complete the exact gate: {stdout}\n{stderr}"
        );
        return;
    }
    let path = std::path::PathBuf::from(std::env::var("CELL_P1_QA_UI_FILE").unwrap())
        .canonicalize()
        .unwrap();
    assert!(
        path.starts_with(
            std::path::Path::new("/Volumes/App/codex/cell-large-document-p1")
                .canonicalize()
                .unwrap()
        )
    );
    let source = std::fs::read(path).unwrap();
    let adapter = UiProjectAdapter::new();
    let mut doc = adapter.decode_layout(&source).unwrap();
    assert!(!doc.plot_curves.is_empty(), "must use the real Plot host");
    // Fixed literals are cold fixture additions; the original file stays read-only.
    let mut ids = SequenceIdGenerator::new(984_600_000);
    let asset: db::AssetId = ids.generate();
    let float = ids.generate();
    let integer = ids.generate();
    let definition = doc
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let owner = definition.id;
    let graph = definition.graphs[0].id;
    let mut float_data = blueprint_editor::NodeData::new(float, NodeTemplate::Float);
    float_data.property = NodeProperty::Float(-0.0);
    definition.graphs[0].data.push_node(float_data, [31., 42.]);
    definition.graphs[0].data.push_node(
        blueprint_editor::NodeData::new(integer, NodeTemplate::Integer),
        [67., 89.],
    );
    let target = |node| {
        blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition: owner,
                graph,
            },
            node,
        )
    };
    let initial = adapter.encode_layout(&doc).unwrap();
    let cold: serde_json::Value = serde_json::from_slice(&initial).unwrap();
    let cold_text = serde_json::to_string(&cold).unwrap();
    assert!(
        cold_text.contains("-0.0"),
        "cold fixture must retain a negative-zero encoding"
    );
    let body = adapter
        .open_working_state(asset, &initial)
        .unwrap()
        .unwrap();
    let full_definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let definition_bytes = serde_json::to_vec_pretty(full_definition).unwrap();
    let oracle = blueprint_editor::open_embedded_blueprint_working_state(
        asset,
        &definition_bytes,
        vec![full_definition.clone()],
        vec![],
        Arc::new(DefinitionOnly { id: owner }),
    )
    .unwrap()
    .unwrap();
    let actions = [
        request(
            asset,
            target(float),
            "blueprint.title",
            SemanticValue::Text("P1 Plot safe 标题".into()),
        ),
        request(
            asset,
            target(float),
            "blueprint.value",
            SemanticValue::Number(17.25),
        ),
        request(
            asset,
            target(integer),
            "blueprint.value",
            SemanticValue::Integer(19),
        ),
        request(
            asset,
            target(float),
            "blueprint.value",
            SemanticValue::Number(0.0),
        ),
    ];
    for (index, action) in actions.into_iter().enumerate() {
        eprintln!("plot_safe_case={index}");
        let mut actual = None;
        hot_zero(|| {
            let prepared = body
                .prepare_action(asset, 0, &action)
                .unwrap()
                .expect("safe scalar wrapper");
            assert_eq!(
                prepared.delta["schema_id"],
                ui_editor::owning_working::PLOT_SAFE_BLUEPRINT_EFFECT_SCHEMA
            );
            let next = body.transition(&prepared.delta, false).unwrap();
            let inverse = next.transition(&prepared.delta, true).unwrap();
            let redo = inverse.transition(&prepared.delta, false).unwrap();
            actual = Some((prepared, next, inverse, redo));
        });
        let (prepared, next, inverse, redo) = actual.unwrap();
        // This reducer has the complete same Definition, no UI owning wrapper,
        // no Plot-specific applicability or wrapper parsing code.
        let oracle_edit = oracle.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert_eq!(prepared.delta["blueprint_delta"], oracle_edit.delta);
        assert!(
            prepared.diff == oracle_edit.diff,
            "Plot sparse forward Diff must match independent definition reducer: actual={}, oracle={}",
            prepared.diff.changes.len(),
            oracle_edit.diff.changes.len()
        );
        assert!(
            prepared.reverse_diff == oracle_edit.reverse_diff,
            "Plot sparse reverse Diff must match independent definition reducer: actual={}, oracle={}",
            prepared.reverse_diff.changes.len(),
            oracle_edit.reverse_diff.changes.len()
        );
        let oracle_next = oracle.transition(&oracle_edit.delta, false).unwrap();
        let updated: BlueprintDefinition = serde_json::from_slice(&oracle_next.encode()).unwrap();
        let mut full_ui = adapter.decode_layout(&initial).unwrap();
        *full_ui
            .attachment
            .as_mut()
            .unwrap()
            .inline_definition_mut()
            .unwrap() = updated;
        let expected = adapter.encode_layout(&full_ui).unwrap();
        assert_eq!(
            next.encode(),
            expected,
            "complete canonical host preserves Slots, Plot and attachment identity"
        );
        assert_eq!(redo.encode(), expected);
        assert_eq!(inverse.encode(), initial);
        assert_eq!(
            oracle_next
                .transition(&oracle_edit.delta, true)
                .unwrap()
                .encode(),
            definition_bytes
        );
        assert!(
            body.transition(&prepared.delta["blueprint_delta"], false)
                .is_err(),
            "raw legacy non-move must not bypass the P1 capability wrapper"
        );
        for key in ["schema_id", "asset", "target"] {
            let mut forged = prepared.delta.clone();
            forged[key] = serde_json::Value::Null;
            assert!(
                body.transition(&forged, false).is_err(),
                "bad wrapper {key}"
            );
        }
        let mut extra = prepared.delta.clone();
        extra["unknown"] = serde_json::json!(true);
        assert!(
            body.transition(&extra, false).is_err(),
            "unknown wrapper field"
        );
        let foreign_target = blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition: owner,
                graph: ids.generate(),
            },
            float,
        );
        let mut wrong_scope = prepared.delta.clone();
        wrong_scope["target"] = serde_json::to_value(&foreign_target).unwrap();
        wrong_scope["blueprint_delta"]["target"] = serde_json::to_value(&foreign_target).unwrap();
        assert!(
            body.transition(&wrong_scope, false).is_err(),
            "paired but foreign graph scope must fail"
        );
        let mut wrong_inner = prepared.delta.clone();
        wrong_inner["blueprint_delta"]["target"] = serde_json::Value::Null;
        assert!(
            body.transition(&wrong_inner, false).is_err(),
            "inner/outer scope must pair"
        );
        if index == 3 {
            assert!(
                expected != initial,
                "-0 and +0 must have different actual canonical bytes"
            );
            assert!(
                !body.is_noop_action(asset, 0, &action, &prepared).unwrap(),
                "semantic numeric equality is not byte no-op proof"
            );
            let same = next.prepare_action(asset, 0, &action).unwrap().unwrap();
            assert!(
                next.is_noop_action(asset, 0, &action, &same).unwrap(),
                "exact +0 is a proven no-op"
            );
            let root = ProjectDocumentBytes::from_working_state(next.clone());
            let identity = root.root_identity();
            let retained = root.clone();
            assert_eq!(retained.root_identity(), identity);
            assert!(root.ptr_eq(&retained));
            assert_eq!(retained.as_ref(), &expected);
        }
    }
    let enabled = request(
        asset,
        target(float),
        "blueprint.enabled",
        SemanticValue::Bool(false),
    );
    assert!(
        body.prepare_action(asset, 0, &enabled).unwrap().is_none(),
        "Plot sensitive Enabled must use the full owning fallback"
    );
    let foreign = request(
        ids.generate(),
        target(float),
        "blueprint.title",
        SemanticValue::Text("wrong owner".into()),
    );
    assert!(body.prepare_action(ids.generate(), 0, &foreign).is_err());
    assert_eq!(
        body.encode(),
        initial,
        "every rejected transition retains the original immutable root"
    );
    println!("{MARKER}");
}
