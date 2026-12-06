use super::hosted_behavior_protocol_tests::{
    assert_author_apply, assert_unsupported_prepare_unchanged, author, author_baseline,
    producer_supported, query, run,
};
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommand, ProjectStoreProvider};
use cell_semantics::{SemanticName, SemanticRef, SemanticValue};
fn args(
    values: Vec<(&str, SemanticValue)>,
) -> std::collections::BTreeMap<cell_semantics::SemanticName, SemanticValue> {
    values
        .into_iter()
        .map(|(name, value)| (name.parse().unwrap(), value))
        .collect()
}
fn node(view: &cell_project::ProjectDomainView, kind: &str) -> SemanticRef {
    view.snapshot
        .nodes
        .iter()
        .find(|node| node.reference.kind.as_str() == kind || node.kind.as_str() == kind)
        .unwrap_or_else(|| panic!("missing {kind}"))
        .reference
        .clone()
}
fn create(
    app: &mut Automation,
    session: &ProjectSessionHandle,
    name: &str,
    kind: db::AssetKind,
) -> db::AssetId {
    let revision = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
        session.manifest().project_id,
    )))
    .unwrap()
    .project_revision;
    let ticket = run(
        app,
        session,
        Request::Prepare {
            command: ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: name.into(),
                kind: kind.clone(),
            },
            label: format!("公开创建{name}"),
            expected_revision: revision,
        },
    );
    let before = author_baseline(session);
    let result = run(
        app,
        session,
        Request::Apply {
            prepared: ticket["prepared"].as_str().unwrap().into(),
        },
    );
    assert_author_apply(session, revision, before, &result);
    pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
        session.manifest().project_id,
    )))
    .unwrap()
    .assets
    .into_iter()
    .find(|asset| asset.display_name == name)
    .unwrap()
    .asset
}
#[test]
fn public_m7_extract_library_types_locals_tasks_source_and_composition_are_real_project_commands() {
    let temp = tempfile::tempdir().unwrap();
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
    provider
        .register_domain_adapters(vec![
            Arc::new(ui_editor::UiProjectAdapter::new()),
            Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        ])
        .unwrap();
    let session = pollster::block_on(provider.create_project(cell_project::ProjectCreateRequest {
        name: "M7Public".into(),
        locator: Some(cell_project::ProjectLocator::DesktopPath(
            temp.path().join("M7Public.cell"),
        )),
    }))
    .unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let first = create(
        &mut app,
        &session,
        "Host A",
        db::AssetKind::Custom("ui".into()),
    );
    let view = query(&mut app, &session, first);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "behavior.owner"),
        "behavior.ensure",
        Default::default(),
    );
    let view = query(&mut app, &session, first);
    let extraction = ProjectCommand::ExtractDomainArtifact {
        asset: first,
        request: cell_semantics::SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: node(&view, "behavior.attachment"),
            operation: "behavior.extract_shared".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(view.document_revision),
            dry_run: false,
        },
        destination: cell_project::ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "Shared Login".into(),
        pin_new_reference: false,
    };
    assert!(validate_command(&extraction).is_ok());
    if !producer_supported(&session, first, "extract_domain_artifact", false) {
        assert_unsupported_prepare_unchanged(
            &mut app,
            &session,
            first,
            extraction,
            "unsupported",
            "no reference-format producer",
        );
        return;
    }

    let ticket = run(
        &mut app,
        &session,
        Request::Prepare {
            command: extraction,
            label: "公开提取共享蓝图库".into(),
            expected_revision: view.project_revision,
        },
    );
    let preview: cell_project::ProjectCommandPreview =
        serde_json::from_value(ticket["review"].clone()).unwrap();
    assert_eq!(preview.affected_assets.len(), 2);
    assert!(preview.affected_assets.contains(&first));
    let library = *preview
        .affected_assets
        .iter()
        .find(|asset| **asset != first)
        .unwrap();
    assert!(!preview.semantic_mapping.is_empty());
    for (old, new) in &preview.semantic_mapping {
        assert_eq!(old.kind, new.kind);
        match (&old.identity, &new.identity) {
            (
                cell_semantics::SemanticIdentity::DocumentPath { document: old, .. },
                cell_semantics::SemanticIdentity::DocumentPath { document: new, .. },
            ) => {
                assert_eq!(*old, first.into_raw());
                assert_eq!(*new, library.into_raw());
            }
            _ => panic!("extraction must publish complete owner-qualified mapping"),
        }
    }
    let before = author_baseline(&session);
    let result = run(
        &mut app,
        &session,
        Request::Apply {
            prepared: ticket["prepared"].as_str().unwrap().into(),
        },
    );
    assert_author_apply(&session, view.project_revision, before, &result);
    let view = query(&mut app, &session, library);
    assert_eq!(view.schema.domain.as_str(), "cell.blueprint_library");
    author(
        &mut app,
        &session,
        &view,
        node(&view, "blueprint.definition"),
        "behavior.type_create",
        args(vec![
            ("behavior.name", SemanticValue::Text("Numbers".into())),
            ("behavior.kind", SemanticValue::Text("array".into())),
            ("behavior.element", SemanticValue::Text("integer".into())),
            ("behavior.max_items", SemanticValue::Integer(4)),
        ]),
    );
    let view = query(&mut app, &session, library);
    let nominal = view
        .snapshot
        .nodes
        .iter()
        .find(|n| n.kind.as_str() == "blueprint.type")
        .unwrap()
        .properties[&"behavior.type".parse::<SemanticName>().unwrap()]
        .value
        .clone();
    let integer = |v| {
        SemanticValue::Object(args(vec![
            ("behavior.kind", SemanticValue::Text("integer".into())),
            ("behavior.value", SemanticValue::Integer(v)),
        ]))
    };
    let value = SemanticValue::Object(args(vec![
        ("behavior.kind", SemanticValue::Text("array".into())),
        (
            "behavior.value",
            SemanticValue::Object(args(vec![
                ("behavior.type", nominal.clone()),
                (
                    "behavior.items",
                    SemanticValue::List(vec![integer(1), integer(2)]),
                ),
            ])),
        ),
    ]));
    author(
        &mut app,
        &session,
        &view,
        node(&view, "blueprint.definition"),
        "behavior.variable_create",
        args(vec![
            ("behavior.name", SemanticValue::Text("numbers".into())),
            ("behavior.type", nominal),
            ("behavior.value", value),
        ]),
    );
    let view = query(&mut app, &session, library);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "blueprint.definition"),
        "behavior.graph_create",
        args(vec![(
            "behavior.name",
            SemanticValue::Text("Scratch".into()),
        )]),
    );
    let view = query(&mut app, &session, library);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "blueprint.graph"),
        "behavior.local_create",
        args(vec![
            ("behavior.name", SemanticValue::Text("index".into())),
            ("behavior.type", SemanticValue::Text("integer".into())),
            ("behavior.value", integer(0)),
        ]),
    );
    let view = query(&mut app, &session, library);
    assert!(
        view.snapshot
            .nodes
            .iter()
            .any(|n| n.kind.as_str() == "blueprint.local")
    );
    let ports = SemanticValue::List(vec![
        SemanticValue::Object(args(vec![
            ("behavior.name", SemanticValue::Text("a".into())),
            ("behavior.type", SemanticValue::Text("integer".into())),
        ])),
        SemanticValue::Object(args(vec![
            ("behavior.name", SemanticValue::Text("b".into())),
            ("behavior.type", SemanticValue::Text("integer".into())),
        ])),
    ]);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "blueprint.definition"),
        "behavior.task_create",
        args(vec![
            ("behavior.name", SemanticValue::Text("Work".into())),
            ("behavior.inputs", ports),
        ]),
    );
    let library_view = query(&mut app, &session, library);
    let second = create(
        &mut app,
        &session,
        "Host B",
        db::AssetKind::Custom("ui".into()),
    );
    let view = query(&mut app, &session, second);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "behavior.owner"),
        "behavior.source_set",
        args(vec![
            (
                "behavior.resource",
                SemanticValue::Object(args(vec![
                    ("behavior.asset", SemanticValue::Text(library.to_string())),
                    (
                        "behavior.expected_kind",
                        SemanticValue::Text("blueprint_library".into()),
                    ),
                ])),
            ),
            (
                "behavior.definition",
                SemanticValue::Reference(Box::new(node(&library_view, "blueprint.definition"))),
            ),
        ]),
    );
    let view = query(&mut app, &session, first);
    author(
        &mut app,
        &session,
        &view,
        node(&view, "ui.widget"),
        "ui.public_slot_declare",
        args(vec![("ui.name", SemanticValue::Text("content".into()))]),
    );
    let source_view = query(&mut app, &session, first);
    assert!(
        source_view
            .snapshot
            .nodes
            .iter()
            .any(|n| n.kind.as_str() == "ui.public_slot")
    );
    let view = query(&mut app, &session, second);
    let resource = SemanticValue::Object(args(vec![
        ("ui.asset", SemanticValue::Text(first.to_string())),
        (
            "ui.expected_kind",
            SemanticValue::Object(args(vec![("ui.custom", SemanticValue::Text("ui".into()))])),
        ),
        ("ui.pinned_revision", SemanticValue::Null),
    ]));
    author(
        &mut app,
        &session,
        &view,
        node(&view, "ui.widget"),
        "ui.resource_instance_create",
        args(vec![
            ("ui.resource", resource),
            ("ui.name", SemanticValue::Text("Shared content".into())),
        ]),
    );
    let view = query(&mut app, &session, second);
    assert!(
        view.snapshot
            .nodes
            .iter()
            .any(|n| { n.properties.contains_key("ui.resource_instance") })
    );
    let revision = view.project_revision;
    let saved = run(
        &mut app,
        &session,
        Request::SaveAll {
            expected_revision: revision,
        },
    );
    assert_eq!(saved["command"]["status"], "applied", "{saved}");
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        revision.value() + 1,
        "SaveAll publishes the accepted batch in one revision"
    );
    for asset in [first, library, second] {
        assert!(!query(&mut app, &session, asset).dirty);
    }
    assert!(app.prepared.is_empty());
    assert!(app.receipts.is_empty());
    assert_eq!(
        app.take_completed_results().last().unwrap().project,
        session.manifest().project_id
    );
    drop(app);
    drop(session);
    let reopened = pollster::block_on(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
            .open_project(
                cell_project::ProjectLocator::DesktopPath(temp.path().join("M7Public.cell")),
                cell_project::ProjectAccessMode::Writable,
            ),
    )
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
        .unwrap();
    reopened
        .register_domain_adapter(Arc::new(
            blueprint_editor::BlueprintLibraryProjectAdapter::new(),
        ))
        .unwrap();
    let reopened_library =
        pollster::block_on(reopened.query_domain(cell_project::ProjectDomainQuery::new(library)))
            .unwrap();
    assert!(!reopened_library.dirty);
    assert!(
        reopened_library
            .snapshot
            .nodes
            .iter()
            .any(|node| node.kind.as_str() == "blueprint.type")
    );
    assert!(
        reopened_library
            .snapshot
            .nodes
            .iter()
            .any(|node| node.kind.as_str() == "blueprint.local")
    );
    let reopened_ui =
        pollster::block_on(reopened.query_domain(cell_project::ProjectDomainQuery::new(second)))
            .unwrap();
    assert!(!reopened_ui.dirty);
    assert!(
        reopened_ui
            .snapshot
            .nodes
            .iter()
            .any(|node| { node.properties.contains_key("ui.resource_instance") })
    );
}
#[test]
fn private_debug_reads_require_distinct_write_grant_before_host_or_private_payload() {
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let run = SystemIdGenerator.generate();
    let intent = RuntimeIntent::Debug {
        control: super::super::DebugIntent::Targets { run, limit: 128 },
    };
    let ctx = HostContext {
        session: None,
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: Default::default(),
        runtime_access: None,
        authorize: &|operation, _| operation == "run.observe",
    };
    assert_eq!(
        app.start_runtime(intent, uuid::Uuid::new_v4().to_string(), &ctx)
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert!(!app.in_flight);
    assert!(app.receipts.is_empty());
}
