#![cfg(feature = "memory-first-authoring")]
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::collections::BTreeMap;
#[test]
fn function_entry_and_return_cannot_be_disabled_by_typed_prepare_or_raw_transition() {
    let mut ids = SequenceIdGenerator::new(984_300_000);
    let asset: db::AssetId = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "QA function".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "QA function".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    blueprint_editor::function_layout::initialize_function(&mut definition, export).unwrap();
    let ordinary = ids.generate();
    definition.graphs[0]
        .data
        .push_node(NodeData::new(ordinary, NodeTemplate::Float), [200., 100.]);
    definition.validate(DefinitionLimits::default()).unwrap();
    let document = BlueprintLibraryDocument {
        schema_id: BLUEPRINT_LIBRARY_SCHEMA_ID.into(),
        schema_version: BLUEPRINT_LIBRARY_SCHEMA_VERSION,
        definition: definition.clone(),
        requirements: LibraryRequirements {
            host_kind: LibraryHostKind::Utility,
            bindings: BTreeMap::new(),
        },
    };
    let bytes = blueprint_editor::library_document::encode_library(&document).unwrap();
    let adapter = blueprint_editor::BlueprintLibraryProjectAdapter::new();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let original_root_bytes = root.encode();
    let mut failures = vec![];
    for template in [NodeTemplate::FunctionEntry, NodeTemplate::Return] {
        let node = definition.graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.template == template)
            .unwrap();
        let protected_target = blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            node.id,
        );
        let mut request = SemanticActionRequest {
            request_id: ids.generate(),
            target: protected_target.clone(),
            operation: "blueprint.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.property_name".parse().unwrap(),
                    SemanticValue::Text("blueprint.enabled".into()),
                ),
                (
                    "blueprint.property_value".parse().unwrap(),
                    SemanticValue::Bool(false),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let mut invalid = definition.clone();
        invalid.graphs[0]
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == node.id)
            .unwrap()
            .enabled = false;
        assert!(invalid.validate(DefinitionLimits::default()).is_err());
        let full_rejected = adapter.apply_action(asset, &bytes, 0, &request).is_err();
        let typed_prepare_accepts = matches!(root.prepare_action(asset, 0, &request), Ok(Some(_)));
        // Obtain the real wire shape from an ordinary node, then test the reducer's
        // own protected-target invariant independently of its prepare-only guard.
        request.target = blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            ordinary,
        );
        request.arguments.insert(
            "blueprint.property_value".parse().unwrap(),
            SemanticValue::Bool(true),
        );
        let valid = root
            .prepare_action(asset, 0, &request)
            .unwrap()
            .expect("ordinary enabled=true scalar");
        let mut forward = valid.delta.clone();
        forward["target"] = serde_json::to_value(&protected_target).unwrap();
        forward["edit"]["after"] = false.into();
        let raw_transition_accepts = root.transition(&forward, false).is_ok();
        let mut reverse = valid.delta;
        reverse["target"] = serde_json::to_value(&protected_target).unwrap();
        reverse["edit"]["before"] = false.into();
        let reverse_transition_accepts = root.transition(&reverse, true).is_ok();
        eprintln!(
            "endpoint={template:?}; full_rejected={full_rejected}; prepare_accepts={typed_prepare_accepts}; forward_accepts={raw_transition_accepts}; reverse_accepts={reverse_transition_accepts}"
        );
        assert!(full_rejected);
        if typed_prepare_accepts || raw_transition_accepts || reverse_transition_accepts {
            failures.push(template);
        }
    }
    assert_eq!(
        root.encode(),
        original_root_bytes,
        "rejected transitions preserve old root exactly"
    );
    assert!(
        failures.is_empty(),
        "invalid disabled function endpoints accepted: {failures:?}"
    );
}
