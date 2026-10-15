use super::*;
use blueprint_editor::{function_library_contract::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
const LIBRARY: &str = r###"{"description":"","functions":[{"call_kind":"task","capabilities":[],"category":"函数库","description":"","determinism":"input_deterministic","effect":"compute","errors":[{"code":"test.typed.range","description":"Result exceeds the allowed gain range","name":"Range","retryable":false}],"id":"author_demo","inputs":[{"constraints":{"kind":"none"},"default":{"kind":"array","value":{"items":[{"kind":"struct","value":{"fields":{"bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95":{"kind":"integer","value":"2"},"bpfield:66367c35-4895-5500-8084-6842c68348b4":{"kind":"vector","value":[0,1.25,-2]},"bpfield:d95f3b7f-47ad-5652-92a2-f29f70905285":{"kind":"color","value":[0.20000000298023224,0,1.5,1]},"bpfield:ede057f0-0dd8-51dd-85f3-a0c3c9facf93":{"kind":"number","value":0.10000000149011612}},"ty":{"named_type":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8"}}}],"ty":{"named_type":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}},"key":"samples","name":"samples","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}],"name":"Compound author values","outputs":[{"constraints":{"kind":"none"},"key":"result","name":"result","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}},{"constraints":{"kind":"none"},"key":"state","name":"state","value_type":{"kind":"named","type_id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"}},{"constraints":{"kind":"none"},"key":"maximum","name":"maximum","value_type":"integer"},{"constraints":{"kind":"none"},"key":"caption","name":"caption","value_type":"string"}],"parameters":[{"constraints":{"kind":"none"},"default":{"kind":"struct","value":{"fields":{"bpfield:145f7f48-2528-5991-b45d-8d7b8ed87266":{"kind":"number","value":1},"bpfield:183095bd-f27b-5d08-8f07-a704625e8e52":{"kind":"color","value":[0.25,0,1.5,1]},"bpfield:23e7f43e-d515-5aa3-a021-5c971e850e00":{"kind":"enum","value":{"ty":{"named_type":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"},"variant":"bpvariant:04b7b3b6-e77b-5cd9-a034-91ab9257884f"}},"bpfield:4a6c65fe-ac81-5787-9edf-a094e41bfeff":{"kind":"string","value":"复合默认值"},"bpfield:5fccccfa-1f21-5e38-b48a-4edc8f4f3817":{"kind":"vector","value":[0,0.5,0]}},"ty":{"named_type":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17"}}},"key":"settings","name":"settings","value_type":{"kind":"named","type_id":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17"}}],"query_epoch":"none","state_model":"invocation","version":"1.0.0"},{"call_kind":"task","capabilities":[],"category":"函数库","description":"","determinism":"input_deterministic","effect":"compute","errors":[{"code":"test.typed.range","description":"Result exceeds the allowed gain range","name":"Range","retryable":false}],"id":"transform","inputs":[{"constraints":{"kind":"none"},"key":"samples","name":"samples","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}],"name":"Transform samples","outputs":[{"constraints":{"kind":"none"},"key":"result","name":"result","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}},{"constraints":{"kind":"none"},"key":"state","name":"state","value_type":{"kind":"named","type_id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"}},{"constraints":{"kind":"none"},"key":"maximum","name":"maximum","value_type":"integer"}],"parameters":[{"constraints":{"kind":"number","max":2,"min":0},"default":{"kind":"number","value":1},"key":"scale","name":"scale","value_type":"number32"}],"query_epoch":"none","state_model":"invocation","version":"1.0.0"}],"id":"test.typed","name":"Typed data conformance","namespace":"51419c36-9808-45d2-a76d-83bfda45b3d5","schema_id":"cell.blueprint_function_library","schema_version":1,"types":[{"body":{"fields":[{"data_type":"integer","id":"bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95","name":"count","numeric":{"constraints":{"kind":"integer","max":"255","min":"1"},"value_type":"integer"}},{"data_type":"number","id":"bpfield:ede057f0-0dd8-51dd-85f3-a0c3c9facf93","name":"gain","numeric":{"constraints":{"kind":"number","max":2,"min":0},"value_type":"number32"}},{"data_type":"color","id":"bpfield:d95f3b7f-47ad-5652-92a2-f29f70905285","name":"color"},{"data_type":"vector","id":"bpfield:66367c35-4895-5500-8084-6842c68348b4","name":"position"}],"kind":"struct"},"id":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8","name":"Sample"},{"body":{"element":{"named_type":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8"},"kind":"array","max_items":16},"id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8","name":"Samples"},{"body":{"kind":"enum","variants":[{"id":"bpvariant:04b7b3b6-e77b-5cd9-a034-91ab9257884f","name":"Ready"},{"id":"bpvariant:f07abead-fce3-564c-a72a-c616905e7174","name":"Done"}]},"id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719","name":"State"},{"body":{"fields":[{"data_type":"number","id":"bpfield:145f7f48-2528-5991-b45d-8d7b8ed87266","name":"scale","numeric":{"constraints":{"kind":"number","max":2,"min":0},"value_type":"number32"}},{"data_type":"string","id":"bpfield:4a6c65fe-ac81-5787-9edf-a094e41bfeff","name":"caption"},{"data_type":"vector","id":"bpfield:5fccccfa-1f21-5e38-b48a-4edc8f4f3817","name":"offset"},{"data_type":"color","id":"bpfield:183095bd-f27b-5d08-8f07-a704625e8e52","name":"accent"},{"data_type":{"named_type":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"},"id":"bpfield:23e7f43e-d515-5aa3-a021-5c971e850e00","name":"mode"}],"kind":"struct"},"id":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17","name":"Settings"}],"version":"1.0.0"}"###;
fn definition(ids: &mut SequenceIdGenerator) -> BlueprintDefinition {
    let library: LibrarySpec = serde_json::from_str(LIBRARY).unwrap();
    let function = library
        .functions
        .iter()
        .find(|f| f.id == "author_demo")
        .unwrap();
    let ports = [
        (
            &function.parameters[0].value_type,
            &function.parameters[0].default,
            "Settings",
        ),
        (
            &function.inputs[0].value_type,
            &function.inputs[0].default,
            "Samples",
        ),
    ];
    let import = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    for (value_type, default, name) in ports {
        let ScalarType::Named(type_id) = *value_type else {
            panic!()
        };
        let ty = PinType::LibraryType { import, type_id };
        let mut value = default.clone().unwrap();
        qualify(&mut value, import);
        let variable = ids.generate();
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: name.into(),
            data_type: ty,
            default: value,
        });
        definition.interfaces.push(InterfaceDeclaration {
            id: ids.generate(),
            name: name.into(),
            kind: InterfaceKind::Property,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            outputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            variable: Some(variable),
            graph: None,
            event: None,
        });
    }
    let reference: ExactCallableRef = serde_json::from_str(r#"{"identity":{"library":{"id":"test.typed","namespace":"51419c36-9808-45d2-a76d-83bfda45b3d5","version":"1.0.0"},"function_id":"author_demo","contract_version":"1.0.0","contract_digest":"sha256:155592de12a281c74c43f03e4d8878aca7ad00b978405d33e99ef5cbd35bfabb"},"implementation":{"kind":"wasm","package_digest":"sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f","module_digest":"sha256:5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22","entry_key":1,"abi_version":1,"profile":"cell.typed.v1"}}"#).unwrap();
    // This saved declaration is unresolved for execution (no package_source).
    // It does not fabricate a provider, trusted Source, or runtime implementation.
    definition.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        library,
        callables: vec![reference],
        package_source: None,
    });
    definition.validate(Default::default()).unwrap();
    definition
}
fn qualify(value: &mut AuthorValue, import: LibraryImportId) {
    let convert = |ty: &mut PinType| {
        let PinType::NamedType(type_id) = *ty else {
            panic!()
        };
        *ty = PinType::LibraryType { import, type_id };
    };
    match value {
        AuthorValue::Struct { ty, fields } => {
            convert(ty);
            for value in fields.values_mut() {
                qualify(value, import);
            }
        }
        AuthorValue::Array { ty, items } => {
            convert(ty);
            for value in items {
                qualify(value, import);
            }
        }
        AuthorValue::Enum { ty, .. } => convert(ty),
        _ => {}
    }
}

fn complete_contract() -> (SemanticValue, BlueprintDefinition) {
    let mut ids = SequenceIdGenerator::new(9_710_000);
    let project = ids.generate();
    let child = ids.generate();
    let definition = definition(&mut ids);
    let adapter = UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&adapter.create_document(child).unwrap())
        .unwrap();
    document.attachment = Some(BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition: definition.clone(),
            slot: Default::default(),
        },
    ));
    let snapshot = adapter
        .query_snapshot_with_project(
            project,
            child,
            &adapter.encode_layout(&document).unwrap(),
            0,
        )
        .unwrap();
    let root = snapshot
        .nodes
        .iter()
        .find(|n| n.reference == UiProjectAdapter::widget_reference(child, document.root))
        .unwrap();
    let exports = root.properties[&key("ui.constructor_exports")]
        .value
        .clone();
    (
        SemanticValue::Object(BTreeMap::from([
            (key("ui.schema_version"), SemanticValue::Integer(1)),
            (key("ui.constructor_exports"), exports),
            (key("ui.public_slots"), SemanticValue::List(Vec::new())),
        ])),
        definition,
    )
}
#[test]
fn compound_contract_over_display_budget_reaches_form_draft_cancel_and_one_request() {
    let (contract, definition) = complete_contract();
    assert!(serde_json::to_vec(&contract).unwrap().len() > 16 * 1024);
    let (records, slots) = resource_contract(Some(&contract)).unwrap();
    assert_eq!(records.len(), 2);
    assert!(slots.is_empty());
    let record = records.iter().find(|r| r.name == "Settings").unwrap();
    assert_eq!(records[0].name, "Settings");
    let original = definition.variables[0].default.clone();
    let entries = records
        .iter()
        .map(|record| SlotEntry {
            target: record.reference.clone(),
            label: record.name.clone(),
            editor: SlotEditorKind::Value {
                ty: record.signature.inputs[0].data_type,
                value: definition
                    .variables
                    .iter()
                    .find(|v| v.name == record.name)
                    .unwrap()
                    .default
                    .clone(),
                types: SlotTypes::from_public_signature(&record.signature).unwrap(),
            },
        })
        .collect();
    let (_, mut form) = SlotInspector::new(entries, &eui::Theme::default()).unwrap();
    let select = form.output_mut().id("slot-path").unwrap();
    assert!(
        form.action(
            &UiAction::new(select, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(eui::UiSelectionKey::Text("1".into()))
                }
            )
        )
        .unwrap()
        .flatten()
        .is_none()
    );
    form.take_rebuild(&eui::Theme::default());
    let value = form.output_mut().id("slot-value").unwrap();
    let edit = UiAction::new(value, UiActionKind::ValueChanged)
        .with_value(UiActionValue::Text("0.1".into()));
    assert!(
        matches!(form.action(&edit).unwrap(), Some(None)),
        "Draft cannot submit a Project request"
    );
    let cancel = form.output_mut().id("slot-cancel").unwrap();
    assert!(matches!(
        form.action(&UiAction::new(cancel, UiActionKind::Activated))
            .unwrap(),
        Some(None)
    ));
    assert_eq!(form.value_candidate().unwrap(), original);
    // Cancellation reset the selected path. Select the actual scale leaf again.
    let select = form.output_mut().id("slot-path").unwrap();
    form.action(
        &UiAction::new(select, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("1".into())),
            },
        ),
    )
    .unwrap();
    form.take_rebuild(&eui::Theme::default());
    let value = form.output_mut().id("slot-value").unwrap();
    assert!(matches!(
        form.action(
            &UiAction::new(value, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("0.1".into()))
        )
        .unwrap(),
        Some(None)
    ));
    let apply = form.output_mut().id("slot-apply").unwrap();
    let request = form
        .action(&UiAction::new(apply, UiActionKind::Activated))
        .unwrap()
        .flatten()
        .unwrap();
    assert_eq!(request.target, record.reference);
    let candidate =
        blueprint_editor::behavior::parse_author_value(&request.arguments[&key("behavior.value")])
            .unwrap();
    assert_ne!(candidate, original);
    let dto = UiProjectAdapter::constructor_property_value(&UiConstructorProperty {
        signature: record.signature.clone(),
        value: candidate,
    })
    .unwrap();
    assert!(matches!(dto, SemanticValue::Object(_)));
    assert_eq!(
        definition.variables[0].default, original,
        "no authoritative declaration mutation during form editing"
    );
}
#[test]
fn omitted_missing_and_malformed_contracts_are_errors_not_empty_exports() {
    let omitted = SemanticValue::Object(BTreeMap::from([
        (key("ui.omitted"), SemanticValue::Bool(true)),
        (key("ui.bytes"), SemanticValue::Integer(62679)),
    ]));
    assert!(
        resource_contract(Some(&omitted))
            .err()
            .unwrap()
            .contains("截断")
    );
    let (mut value, _) = complete_contract();
    let SemanticValue::Object(fields) = &mut value else {
        panic!()
    };
    fields.remove(&key("ui.constructor_exports"));
    assert!(resource_contract(Some(&value)).is_err());
    assert!(resource_contract(Some(&SemanticValue::Null)).is_err());
    let (mut value, _) = complete_contract();
    let SemanticValue::Object(fields) = &mut value else {
        panic!()
    };
    fields.insert(
        key("ui.constructor_exports"),
        SemanticValue::Text("bad ABI".into()),
    );
    assert!(resource_contract(Some(&value)).is_err());
    let huge = SemanticValue::Text("x".repeat(cell_project::DOMAIN_QUERY_MAX_BYTES));
    assert!(
        resource_contract(Some(&huge))
            .err()
            .unwrap()
            .contains("预算")
    );
    assert!(
        resource_contract(None).unwrap().0.is_empty(),
        "builtin containers legitimately have no resource contract"
    );
}
