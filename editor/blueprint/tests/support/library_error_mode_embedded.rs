//! Frozen 9155 author_demo contract from the operational constructor-query
//! fixture. This unresolved saved declaration grants no guest execution source.
use blueprint_editor::{function_library::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::MemoryStorage;
use std::{collections::BTreeMap, sync::Arc};

pub fn definition(ids: &mut SequenceIdGenerator) -> (BlueprintDefinition, NodeId) {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/library-error-mode-typed.json")).unwrap();
    let library: LibrarySpec = serde_json::from_value(fixture["library"].clone()).unwrap();
    let reference: ExactCallableRef = serde_json::from_value(fixture["reference"].clone()).unwrap();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Real embedded task".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(graph);
    let node = create_call(
        &mut definition,
        graph,
        LibraryCatalogEntry {
            library: Arc::new(library),
            reference,
            package_source: None,
        },
        [20., 30.],
    )
    .unwrap();
    (definition, node)
}

pub async fn exercise(
    asset: db::AssetId,
    kind: db::AssetKind,
    bytes: Vec<u8>,
    adapter: Arc<dyn ProjectDomainAdapter>,
    path: &str,
    node: NodeId,
) {
    let source: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let definition: BlueprintDefinition =
        serde_json::from_value(source.pointer(path).unwrap().clone()).unwrap();
    let graph = definition.graphs[0].id;
    let original = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap()
        .clone();
    let mut ids = SequenceIdGenerator::new(731_000_000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Real embedded error-mode no-op");
    let scope = db::project_scope(&catalog).unwrap();
    for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                scope.clone(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        db::AssetRecord {
            id: asset,
            kind,
            path: db::AssetPath::new("Main.asset").unwrap(),
            display_name: "Main".into(),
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
            domain: adapter.domain().to_string(),
            revision: 0,
            dirty: false,
            bytes: bytes.clone().into(),
        },
    );
    let mut session = ProjectResourceSession::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        ids.clone(),
        Default::default(),
    )
    .await
    .unwrap();
    session.register_domain_adapter(adapter.clone()).unwrap();
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        node,
    );
    for (mode, changes) in [
        (LibraryErrorMode::Propagate, false),
        (LibraryErrorMode::CaptureBusiness, true),
        (LibraryErrorMode::CaptureBusiness, false),
        (LibraryErrorMode::Propagate, true),
        (LibraryErrorMode::Propagate, false),
    ] {
        let before = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let history = session.history_state();
        let cursor = session.edit_cursor();
        let revision = session.revision();
        let action = SemanticActionRequest {
            request_id: ids.generate(),
            target: target.clone(),
            operation: "blueprint.library_error_mode".parse().unwrap(),
            arguments: BTreeMap::from([(
                "blueprint.error_mode".parse().unwrap(),
                SemanticValue::Text(library_error_authoring::error_mode_name(mode).into()),
            )]),
            expected_revision: Some(before.revision),
            dry_run: false,
        };
        let working = adapter
            .open_working_state(asset, &before.bytes)
            .unwrap()
            .unwrap();
        let prepared = working
            .prepare_action(asset, before.revision, &action)
            .unwrap()
            .unwrap();
        assert_eq!(
            working
                .is_noop_action(asset, before.revision, &action, &prepared)
                .unwrap(),
            !changes
        );
        let mut foreign = action.clone();
        foreign.target = node_semantic_ref(
            ids.generate::<db::AssetId>().into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            node,
        );
        assert!(
            !working
                .is_noop_action(asset, before.revision, &foreign, &prepared)
                .unwrap_or(false)
        );
        let command = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: revision,
            principal: principal.clone(),
            label: "Embedded business mode".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset,
                request: action,
            },
        };
        #[cfg(feature = "memory-first-authoring")]
        {
            let result = session
                .accept_in_session(&ProjectSessionEditRequest {
                    command,
                    expected: cursor,
                })
                .await;
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                result.diagnostics
            );
        }
        #[cfg(not(feature = "memory-first-authoring"))]
        {
            let result = session.execute(&command).await;
            assert_eq!(
                result.status,
                if changes {
                    ProjectCommandStatus::Applied
                } else {
                    ProjectCommandStatus::Validated
                },
                "{:?}",
                result.diagnostics
            );
        }
        let after = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let mut host: serde_json::Value = serde_json::from_slice(&after.bytes).unwrap();
        let actual: BlueprintDefinition =
            serde_json::from_value(host.pointer(path).unwrap().clone()).unwrap();
        let actual = actual
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == node)
            .unwrap();
        let NodeProperty::LibraryCall(call) = &actual.property else {
            panic!()
        };
        assert_eq!(call.error_mode, mode);
        assert_eq!(
            actual.pins.len(),
            original.pins.len()
                + if mode == LibraryErrorMode::CaptureBusiness {
                    4
                } else {
                    0
                }
        );
        for (port, pin) in original.dynamic_pins.iter().zip(&original.pins) {
            let idx = actual
                .dynamic_pins
                .iter()
                .position(|p| {
                    p.id == port.id && p.direction == port.direction && p.port == port.port
                })
                .unwrap();
            assert_eq!(actual.pins[idx], *pin);
        }
        let mut original_host = source.clone();
        *original_host.pointer_mut(path).unwrap() = serde_json::Value::Null;
        *host.pointer_mut(path).unwrap() = serde_json::Value::Null;
        assert_eq!(
            host, original_host,
            "mode edit cannot touch host/slot/other author fields"
        );
        if changes {
            assert_eq!(after.revision, before.revision + 1);
            assert_eq!(session.history_state().undo_len, history.undo_len + 1);
            #[cfg(feature = "memory-first-authoring")]
            assert_eq!(session.edit_cursor().seq, cursor.seq + 1);
        } else {
            assert_eq!(after.bytes, before.bytes);
            assert_eq!(after.revision, before.revision);
            assert_eq!(session.history_state(), history);
            assert_eq!(session.edit_cursor(), cursor);
            assert_eq!(session.revision(), revision);
        }
    }
}
