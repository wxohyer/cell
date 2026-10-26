//! Baseline/fix regression: only formal Project commands mutate the fixture.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::MemoryStorage;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    asset: AssetId,
    definition: DefinitionId,
    variable: VariableId,
    interface: blueprint_definition::ExportId,
    initial: Vec<u8>,
}
async fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(908_000_000);
    let asset: AssetId = ids.generate();
    let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
    for spelling in ["counter", "other_counter"] {
        initial.definition.variables.push(VariableDeclaration {
            id: ids.generate(),
            name: spelling.into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(1.),
        });
    }
    for spelling in ["compute", "other_compute"] {
        initial.definition.interfaces.push(InterfaceDeclaration {
            id: ids.generate(),
            name: spelling.into(),
            kind: InterfaceKind::Function,
            purity: blueprint_definition::FunctionPurity::Impure,
            visibility: blueprint_definition::InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "amount".into(),
                data_type: PinType::Number,
            }],
            outputs: Vec::new(),
            graph: None,
            variable: None,
            event: None,
        });
    }
    let definition = initial.definition.id;
    let variable = initial.definition.variables[0].id;
    let interface = initial.definition.interfaces[0].id;
    let graph = initial.definition.graphs[0].id;
    let doc = BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(ids.generate(), initial),
        graph,
    );
    let bytes = encode_program(&doc).unwrap();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Member name regression");
    for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        db::AssetRecord {
            id: asset,
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Blueprints/members.bp").unwrap(),
            display_name: "Members".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        },
    );
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    state.working_copies.insert(
        asset,
        ProjectWorkingCopy {
            domain: "cell.blueprint".into(),
            revision: 0,
            dirty: false,
            bytes: bytes.clone().into(),
        },
    );
    let mut session = Session::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        ids,
        db::HistoryLimits::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    Fixture {
        session,
        principal,
        asset,
        definition,
        variable,
        interface,
        initial: bytes,
    }
}
fn envelope(f: &Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "Member rename regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
fn rename(f: &Fixture, is_interface: bool, spelling: &str) -> ProjectCommand {
    let (target, operation) = if is_interface {
        (
            behavior::member_ref(f.asset.into_raw(), f.definition, "interfaces", f.interface),
            "behavior.interface_set",
        )
    } else {
        (
            behavior::member_ref(f.asset.into_raw(), f.definition, "variables", f.variable),
            "behavior.variable_set",
        )
    };
    ProjectCommand::ApplySemanticAction {
        asset: f.asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: BTreeMap::from([(
                name("behavior.name"),
                SemanticValue::Text(spelling.into()),
            )]),
            expected_revision: Some(f.session.state().working_copies[&f.asset].revision),
            dry_run: false,
        },
    }
}
async fn accept(f: &mut Fixture, command: ProjectCommand) {
    let request = envelope(f, command);
    let result = f.session.accept_in_session(&request).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}
async fn check_duplicate_name(is_interface: bool) {
    let mut f = fixture().await;
    // Warm the official typed root and retain an Undo-capable state, without
    // private Working mutation or a domain-only substitute for Core acceptance.
    let legal = rename(&f, is_interface, "legal_rename");
    accept(&mut f, legal).await;
    accept(&mut f, ProjectCommand::Undo).await;
    let prior = f.session.state().working_copies[&f.asset].clone();
    assert_eq!(prior.bytes.as_ref(), &f.initial);
    let old_lease = project_working_definition(&prior.bytes).unwrap();
    let before_cursor = f.session.edit_cursor();
    let before_history = f.session.history_state();
    let duplicate = rename(
        &f,
        is_interface,
        if is_interface {
            "other_compute"
        } else {
            "other_counter"
        },
    );
    let request = envelope(&f, duplicate);
    let result = f.session.accept_in_session(&request).await;
    let after = &f.session.state().working_copies[&f.asset];
    eprintln!(
        "duplicate {}: status={:?}, cursor_unchanged={}, history_unchanged={}, revision_unchanged={}, root_unchanged={}",
        if is_interface {
            "interface"
        } else {
            "variable"
        },
        result.status,
        f.session.edit_cursor() == before_cursor,
        f.session.history_state() == before_history,
        after.revision == prior.revision,
        after.bytes.root_identity() == prior.bytes.root_identity()
    );
    assert_ne!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "same-namespace duplicate must not become an accepted author root: {:?}",
        result.diagnostics
    );
    assert_eq!(f.session.edit_cursor(), before_cursor);
    assert_eq!(f.session.history_state(), before_history);
    assert_eq!(after.revision, prior.revision);
    assert_eq!(after.dirty, prior.dirty);
    assert_eq!(after.bytes.root_identity(), prior.bytes.root_identity());
    assert_eq!(after.bytes.as_ref(), prior.bytes.as_ref());
    let old = old_lease.materialize();
    assert_eq!(old.variables[0].name, "counter");
    assert_eq!(old.interfaces[0].name, "compute");
}
async fn legal_rename_undo_canonical(is_interface: bool) {
    let mut f = fixture().await;
    let mut expected = decode_program(&f.initial).unwrap();
    let BehaviorSource::Inline { definition } = &mut expected.attachment.source else {
        panic!("inline fixture")
    };
    // Spaces and case remain significant; trim is only an empty-name test.
    let spelling = if is_interface {
        " Other_Compute "
    } else {
        " Other_Counter "
    };
    if is_interface {
        definition.interfaces[0].name = spelling.into();
    } else {
        definition.variables[0].name = spelling.into();
    }
    let before = f.session.state().working_copies[&f.asset].bytes.clone();
    let command = rename(&f, is_interface, spelling);
    accept(&mut f, command).await;
    assert_eq!(
        f.session.state().working_copies[&f.asset].bytes.as_ref(),
        &encode_program(&expected).unwrap()
    );
    assert_eq!(before.as_ref(), &f.initial);
    accept(&mut f, ProjectCommand::Undo).await;
    assert_eq!(
        f.session.state().working_copies[&f.asset].bytes.as_ref(),
        &f.initial
    );
    accept(&mut f, ProjectCommand::Redo).await;
    assert_eq!(
        f.session.state().working_copies[&f.asset].bytes.as_ref(),
        &encode_program(&expected).unwrap()
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn duplicate_variable_name_is_rejected_atomically_by_formal_session() {
    pollster::block_on(check_duplicate_name(false));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn duplicate_interface_name_is_rejected_atomically_by_formal_session() {
    pollster::block_on(check_duplicate_name(true));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn legal_member_names_preserve_exact_case_space_order_and_undo_canonical() {
    pollster::block_on(async {
        legal_rename_undo_canonical(false).await;
        legal_rename_undo_canonical(true).await;
    });
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn duplicate_variable_name_is_rejected_atomically_by_formal_session() {
    check_duplicate_name(false).await;
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn duplicate_interface_name_is_rejected_atomically_by_formal_session() {
    check_duplicate_name(true).await;
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn legal_member_names_preserve_exact_case_space_order_and_undo_canonical() {
    legal_rename_undo_canonical(false).await;
    legal_rename_undo_canonical(true).await;
}
