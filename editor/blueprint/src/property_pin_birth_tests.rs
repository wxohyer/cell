use super::*;
use cell_id::{CellId, IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::SemanticValue;
use std::collections::BTreeMap;
fn raw(n: u128) -> CellId {
    CellId::from_bytes(n.to_be_bytes()).unwrap()
}
fn action() -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_semantics::SemanticRequestId::from_raw(raw(5)),
        target: node_semantic_ref(
            raw(1),
            GraphTarget::Definition {
                definition: DefinitionId::from_raw(raw(2)),
                graph: GraphId::from_raw(raw(3)),
            },
            NodeId::from_raw(raw(4)),
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text("blueprint.arguments".into()),
            ),
            (
                "blueprint.property_value".parse().unwrap(),
                SemanticValue::Number(2.),
            ),
        ]),
        expected_revision: Some(9),
        dry_run: false,
    }
}
#[test]
fn property_pin_birth_v2_independent_uuid_golden_and_branch_identity() {
    let request = action();
    let birth = PropertyPinBirth {
        command_id: ProjectCommandId::from_raw(raw(6)),
        source_cursor: ProjectEditCursor {
            session: ProjectEditSessionId::from_raw(raw(7)),
            seq: 8,
        },
    };
    let pin = PinIdentitySource::ProgramConfirmed(Some(&birth))
        .fresh_pin(&request, 2)
        .unwrap();
    assert_eq!(
        pin.to_string(),
        "bppin:b4cc847c-230c-5bd3-b644-4e7acf1363f6"
    );
    assert_eq!(
        pin,
        PinIdentitySource::ProgramConfirmed(Some(&birth))
            .fresh_pin(&request, 2)
            .unwrap()
    );
    let mut next = birth;
    next.source_cursor.seq += 1;
    assert_ne!(
        pin,
        PinIdentitySource::ProgramConfirmed(Some(&next))
            .fresh_pin(&request, 2)
            .unwrap()
    );
    next = birth;
    next.command_id = ProjectCommandId::from_raw(raw(8));
    assert_ne!(
        pin,
        PinIdentitySource::ProgramConfirmed(Some(&next))
            .fresh_pin(&request, 2)
            .unwrap()
    );
    assert!(
        PinIdentitySource::ProgramConfirmed(None)
            .fresh_pin(&request, 2)
            .is_err()
    );
    assert!(
        PinIdentitySource::Unconfirmed
            .fresh_pin(&request, 2)
            .is_ok()
    );
}
#[test]
fn property_pin_birth_objects_cursor_and_asset_are_strict() {
    let mut ids = SequenceIdGenerator::new(911_000_000);
    let asset = ids.generate();
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 7,
        },
    );
    let birth = PropertyPinBirth::from_context(asset, &context).unwrap();
    assert!(PropertyPinBirth::from_context(ids.generate(), &context).is_err());
    let json = serde_json::to_value(birth).unwrap();
    assert_eq!(
        serde_json::from_value::<PropertyPinBirth>(json.clone()).unwrap(),
        birth
    );
    for bad in [
        serde_json::json!([json["command_id"], json["source_cursor"]]),
        serde_json::json!({"command_id":json["command_id"],"source_cursor":[json["source_cursor"]["session"],7]}),
        serde_json::json!({"command_id":json["command_id"],"source_cursor":{"session":json["source_cursor"]["session"],"seq":7,"extra":0}}),
        serde_json::json!({"command_id":json["command_id"]}),
    ] {
        assert!(serde_json::from_value::<PropertyPinBirth>(bad).is_err());
    }
    let duplicate = format!(
        "{{\"command_id\":{},\"command_id\":{},\"source_cursor\":{}}}",
        json["command_id"], json["command_id"], json["source_cursor"]
    );
    assert!(serde_json::from_str::<PropertyPinBirth>(&duplicate).is_err());
    assert_eq!(std::mem::size_of::<PropertyPinBirth>(), 40);
}
#[test]
fn unconfirmed_behavior_max_keeps_original_error_contract() {
    let owner = raw(99);
    let request = SemanticActionRequest {
        target: behavior::behavior_owner_ref(owner),
        operation: "behavior.ensure".parse().unwrap(),
        arguments: BTreeMap::new(),
        expected_revision: Some(u64::MAX),
        ..action()
    };
    let error = behavior::apply_behavior_request::<
        cell_project::ProjectDomainAssetReference,
        NoLocalTarget,
    >(owner, u64::MAX, None, &request, &StandaloneBehaviorHost)
    .err()
    .unwrap();
    assert_eq!(error.code, ProjectErrorCode::RevisionOverflow);
    assert_eq!(error.message, "owner revision exhausted");
    assert!(!PinIdentitySource::Unconfirmed.defers_revision(&request));
}

#[test]
fn unconfirmed_attachment_and_program_max_keep_original_error_contract() {
    let owner = raw(100);
    let asset = db::AssetId::from_raw(owner);
    let bytes = crate::program_adapter::empty(asset).unwrap();
    let document = crate::decode_program(&bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let node = &definition.graph(document.main_graph).unwrap().nodes[0];
    let mut request = action();
    request.target = node_semantic_ref(
        owner,
        GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        },
        node.id,
    );
    request.expected_revision = Some(u64::MAX);
    request.arguments = BTreeMap::from([
        (
            "blueprint.property_name".parse().unwrap(),
            SemanticValue::Text("blueprint.enabled".into()),
        ),
        (
            "blueprint.property_value".parse().unwrap(),
            SemanticValue::Bool(node.enabled),
        ),
    ]);
    let attachment = crate::attachment_authoring::apply_attachment_request(
        owner,
        u64::MAX,
        Some(&document.attachment),
        &request,
        None,
        &StandaloneBehaviorHost,
    )
    .err()
    .unwrap();
    let program = crate::program_adapter::apply_with_pin_identity(
        asset,
        &bytes,
        u64::MAX,
        &request,
        &Default::default(),
        PinIdentitySource::Unconfirmed,
    )
    .err()
    .unwrap();
    for error in [attachment, program] {
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert_eq!(error.message, "revision exhausted");
    }
    assert_eq!(crate::encode_program(&document).unwrap(), bytes);
}
