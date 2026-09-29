//! New attachment wire contracts are explicit. Old documents remain legacy
//! until their domain's migration command selects a new document schema.
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn attachment_wire_keeps_shared_source_separate_and_rejects_inline_body_aliases() {
    let mut ids = SequenceIdGenerator::new(95_000_000);
    let definition = BlueprintDefinition::new(ids.generate());
    let attachment: BehaviorAttachment<u64, u64> = BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Shared {
            resource: 7,
            definition: definition.id,
        },
        slot: Default::default(),
    };
    let encoded = serde_json::to_value(&attachment).unwrap();
    assert_eq!(encoded["source"]["kind"], "shared");
    assert_eq!(encoded["source"]["resource"], 7);
    assert!(!encoded["source"]["definition"].is_object());
    assert_eq!(
        serde_json::from_value::<BehaviorAttachment<u64, u64>>(encoded.clone()).unwrap(),
        attachment
    );

    let mut invalid = encoded;
    invalid["source"]["definition_body"] = serde_json::to_value(&definition).unwrap();
    assert!(serde_json::from_value::<BehaviorAttachment<u64, u64>>(invalid).is_err());
    let legacy: EmbeddedBehavior<u64, u64> = EmbeddedBehavior {
        definition,
        slot: Default::default(),
    };
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(serde_json::from_slice::<BehaviorAttachment<u64, u64>>(&bytes).is_err());
    assert_eq!(
        serde_json::from_slice::<EmbeddedBehavior<u64, u64>>(&bytes).unwrap(),
        legacy
    );
}

#[test]
fn library_requirements_and_attachment_slots_reject_duplicate_map_keys() {
    let mut ids = SequenceIdGenerator::new(96_000_000);
    let binding: BindingId = ids.generate();
    let requirement = format!(
        "{{\"host_kind\":\"ui\",\"bindings\":{{\"{binding}\":{{\"kind\":\"local\",\"object_kind\":\"ui_widget\"}},\"{binding}\":{{\"kind\":\"local\",\"object_kind\":\"animator\"}}}}}}"
    );
    assert!(serde_json::from_str::<LibraryRequirements<u64>>(&requirement).is_err());
    let slot: BehaviorSlotId = ids.generate();
    let definition: DefinitionId = ids.generate();
    let attachment = format!(
        "{{\"slot_id\":\"{slot}\",\"source\":{{\"kind\":\"shared\",\"resource\":7,\"definition\":\"{definition}\"}},\"slot\":{{\"initial_values\":{{}},\"resources\":{{\"{binding}\":1,\"{binding}\":2}},\"targets\":{{}}}}}}"
    );
    assert!(serde_json::from_str::<BehaviorAttachment<u64, u64>>(&attachment).is_err());
}

#[test]
fn fresh_slot_id_distinguishes_attachments_of_the_same_shared_definition() {
    let mut ids = SequenceIdGenerator::new(97_000_000);
    let definition: DefinitionId = ids.generate();
    let a: BehaviorAttachment<u64, u64> = BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Shared {
            resource: 7,
            definition,
        },
        slot: Default::default(),
    };
    let b = BehaviorAttachment {
        slot_id: ids.generate(),
        source: a.source.clone(),
        slot: a.slot.clone(),
    };
    assert_ne!(a.slot_id, b.slot_id);
    assert_eq!(a.source, b.source);
}

#[test]
fn formal_library_compilation_keeps_code_source_and_static_binding_contracts_without_widget_ids() {
    use blueprint::{
        DefinitionSourceKey, FrozenResourceRef, ResourceKind, ResourceVersion, SourceOwner,
    };
    use blueprint_editor::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    use std::collections::BTreeMap;
    let mut ids = SequenceIdGenerator::new(98_700_000);
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::BlueprintLibrary,
            version: ResourceVersion::Author {
                project_revision: 4,
                document_revision: 2,
                fingerprint: [7; 32],
            },
        },
        definition: owner.definition,
    };
    let mut d = BlueprintDefinition::new(owner.definition);
    let graph = ids.generate();
    d.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "Library code".into(),
        data: GraphData {
            nodes: vec![NodeData::new(
                ids.generate(),
                NodeTemplate::BeginPlay,
                [0., 0.],
            )],
            connections: vec![],
        },
    });
    let binding = ids.generate();
    d.bindings.push(BindingDeclaration {
        id: binding,
        name: "target".into(),
        kind: BindingKind::LocalTarget,
    });
    let reqs = [(
        binding,
        blueprint::CompiledBindingRequirement::Local {
            object_kind: blueprint::ObjectKind::UiWidget,
        },
    )]
    .into();
    let p = compile_definition(CompileDefinitionInput {
        owner,
        source,
        definition: &d,
        required_bindings: &reqs,
        host_specs: &[],
        imports: &BTreeMap::new(),
        module: CompileModuleKind::Ui,
    })
    .unwrap();
    assert_eq!(p.owner, owner);
    assert_eq!(p.definition_source, Some(source));
    assert!(p.bindings.is_empty());
    assert_eq!(p.required_bindings, reqs);
    assert!(
        p.sources
            .nodes
            .values()
            .all(|location| location.owner == owner)
    );
}
