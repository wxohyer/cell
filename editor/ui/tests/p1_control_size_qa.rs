#![cfg(feature = "time-picker")]
//! Merge regression: enum control size shares the established tag-aware author contract.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{
    UiProjectAdapter,
    layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode},
    widget_ref,
};
const TAGS: [&str; 5] = ["TextInput", "TimePicker", "Switch", "Label", "OverlayPanel"];
type Session = ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>;

fn fixture(
    css: bool,
) -> (
    UiProjectAdapter,
    db::AssetId,
    LayoutDocument,
    Vec<ui_editor::NodeId>,
) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(994_100_000).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let registry = cell_ui_eui::author_registry();
    let mut nodes = vec![];
    for (index, tag) in TAGS.into_iter().enumerate() {
        let mut node = UiLayoutNode::new(tag);
        node.name = format!("control_{index}");
        nodes.push(
            doc.add_node(
                doc.root,
                index,
                node,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap(),
        );
    }
    if css {
        doc.stylesheet =
            "TextInput { size: small; } TimePicker { size: small; } Switch { size: small; }".into();
    }
    (adapter, asset, doc, nodes)
}
fn action(
    asset: db::AssetId,
    node: ui_editor::NodeId,
    revision: u64,
    property: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: widget_ref(asset, node),
        operation: "ui.property_set".parse().unwrap(),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text(property.into()),
            ),
            ("ui.property_value".parse().unwrap(), value),
        ]),
    }
}
fn batch(asset: db::AssetId, nodes: &[ui_editor::NodeId], revision: u64) -> SemanticActionRequest {
    let edits = nodes[..3]
        .iter()
        .zip(["large", "large", "small"])
        .map(|(node, value)| {
            SemanticValue::Object(BTreeMap::from([
                (
                    "ui.node".parse().unwrap(),
                    SemanticValue::Reference(Box::new(widget_ref(asset, *node))),
                ),
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("attribute.size".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text(value.into()),
                ),
            ]))
        })
        .collect();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: widget_ref(asset, nodes[0]),
        operation: "ui.properties_set".parse().unwrap(),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: BTreeMap::from([("ui.edits".parse().unwrap(), SemanticValue::List(edits))]),
    }
}
#[test]
fn p1_control_enum_sizes_and_css_match_full_reducer_diff_bytes_and_inverse() {
    for css in [false, true] {
        let (adapter, asset, doc, nodes) = fixture(css);
        let original = adapter.encode_layout(&doc).unwrap();
        let mut bytes = original.clone();
        let mut body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let mut actions = if css {
            nodes[..3]
                .iter()
                .map(|node| {
                    action(
                        asset,
                        *node,
                        0,
                        "attribute.disabled",
                        SemanticValue::Text("true".into()),
                    )
                })
                .collect::<Vec<_>>()
        } else {
            nodes[..3]
                .iter()
                .zip(["small", "small", "medium"])
                .map(|(node, value)| {
                    action(
                        asset,
                        *node,
                        0,
                        "attribute.size",
                        SemanticValue::Text(value.into()),
                    )
                })
                .collect::<Vec<_>>()
        };
        actions.push(batch(asset, &nodes, 0));
        let mut deltas = vec![];
        for (revision, mut request) in actions.into_iter().enumerate() {
            request.expected_revision = Some(revision as u64);
            let oracle = adapter
                .apply_action(asset, &bytes, revision as u64, &request)
                .unwrap();
            let effect = body
                .prepare_action(asset, revision as u64, &request)
                .unwrap()
                .unwrap_or_else(|| {
                    panic!("registered control field fell back: css={css} revision={revision}")
                });
            assert_eq!(effect.diff, oracle.diff, "css={css} revision={revision}");
            assert_eq!(effect.reverse_diff, oracle.reverse_diff);
            let next = body.transition(&effect.delta, false).unwrap();
            assert_eq!(next.encode(), oracle.bytes);
            assert_eq!(
                next.transition(&effect.delta, true).unwrap().encode(),
                bytes
            );
            deltas.push(effect.delta);
            bytes = oracle.bytes;
            body = next;
        }
        for delta in deltas.iter().rev() {
            body = body.transition(delta, true).unwrap();
        }
        assert_eq!(body.encode(), original);
    }
}
#[test]
fn p1_control_size_replay_checks_actual_widget_tag_and_source_is_unchanged() {
    let (adapter, asset, doc, nodes) = fixture(false);
    let bytes = adapter.encode_layout(&doc).unwrap();
    let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let request = action(
        asset,
        nodes[0],
        0,
        "attribute.size",
        SemanticValue::Text("large".into()),
    );
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    for node in &nodes[3..] {
        let mut invalid = prepared.delta.clone();
        invalid["edits"][0]["target"] = serde_json::to_value(widget_ref(asset, *node)).unwrap();
        assert!(
            body.transition(&invalid, false).is_err(),
            "foreign tag must not inherit enum-size authority"
        );
        assert_eq!(body.encode(), bytes);
    }
    for tag in ["Label", "OverlayPanel"] {
        let mut invalid = doc.clone();
        invalid.stylesheet = format!("{tag} {{ size: small; }}");
        assert!(
            adapter.encode_layout(&invalid).is_err(),
            "CSS size stays reserved for {tag}"
        );
    }
}
fn storage(root: &std::path::Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap()
}
fn request(
    session: &Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "控制尺寸集成回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(session: &mut Session, principal: &PrincipalContext, command: ProjectCommand) {
    let result = session
        .accept_in_session(&request(session, principal, command))
        .await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}
#[test]
fn p1_control_size_session_batch_history_rejections_save_and_storage_reopen() {
    pollster::block_on(async {
        let (adapter, asset, doc, nodes) = fixture(true);
        let adapter = Arc::new(adapter);
        let initial = adapter.encode_layout(&doc).unwrap();
        let mut ids = SequenceIdGenerator::new(994_200_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(format!(
            "/Volumes/App/codex/cell-merge-large-document-p1-2026-10-24/fixtures/control-size-{}.cell",
            cell_id::SystemIdGenerator.generate::<db::AssetId>()
        ));
        db::ProjectWorkspace::create(&root, db::ProjectManifest::new(project, "Control size QA"))
            .unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Control size QA");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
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
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("UI/Controls.eui").unwrap(),
                display_name: "Controls".into(),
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
                dirty: true,
                bytes: initial.clone().into(),
            },
        );
        let session = Session::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        drop(session);
        let registry = ProjectMigrationDomainRegistry::new(vec![adapter.clone()]).unwrap();
        let plan = plan_desktop_format_migration_with_domains(&root, ids.generate(), &registry)
            .await
            .unwrap();
        execute_desktop_format_migration_with_domains(&root, &plan, &registry)
            .await
            .unwrap();
        let mut session = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        let original = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap()
            .bytes
            .as_ref()
            .clone();
        assert_eq!(original, initial);
        let cursor = session.edit_cursor();
        let revision = session.state().working_copies[&asset].revision;
        let semantic = batch(asset, &nodes, revision);
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: semantic,
            },
        )
        .await;
        assert_eq!(
            session.edit_cursor().seq,
            cursor.seq + 1,
            "three controls are one transaction"
        );
        let accepted = session.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        assert_eq!(
            session.state().working_copies[&asset].bytes.as_ref(),
            &original
        );
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        assert_eq!(
            session.state().working_copies[&asset].bytes.as_ref(),
            &accepted
        );
        // Ordinary properties must also remain valid beneath registered enum-size CSS.
        for node in &nodes[..3] {
            let semantic = action(
                asset,
                *node,
                session.state().working_copies[&asset].revision,
                "visible",
                SemanticValue::Bool(false),
            );
            let before = session.edit_cursor();
            accept(
                &mut session,
                &principal,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: semantic,
                },
            )
            .await;
            assert_eq!(session.edit_cursor().seq, before.seq + 1);
        }
        let accepted = session.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        let cases = [
            (nodes[3], "attribute.size", "small"),
            (nodes[4], "attribute.size", "small"),
            (nodes[0], "attribute.width", "80"),
            (nodes[1], "attribute.style", "size: small"),
            (nodes[0], "attribute.size", "42 24"),
            (nodes[1], "attribute.size", "giant"),
            (nodes[2], "attribute.size", "large"),
        ];
        for (node, property, value) in cases {
            let before = session.edit_cursor();
            let history = session.history_state();
            let revision = session.revision();
            let semantic = action(
                asset,
                node,
                session.state().working_copies[&asset].revision,
                property,
                SemanticValue::Text(value.into()),
            );
            let rejected = session
                .accept_in_session(&request(
                    &session,
                    &principal,
                    ProjectCommand::ApplySemanticAction {
                        asset,
                        request: semantic,
                    },
                ))
                .await;
            assert_ne!(
                rejected.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{property}={value}"
            );
            assert_eq!(session.edit_cursor(), before);
            assert_eq!(session.revision(), revision);
            assert_eq!(session.history_state(), history);
            assert_eq!(
                session.state().working_copies[&asset].bytes.as_ref(),
                &accepted
            );
        }
        let save = request(&session, &principal, ProjectCommand::SaveAll).command;
        let result = session
            .save_all_in_session(&save, session.edit_cursor())
            .await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        drop(session);
        let mut reopened = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(adapter.clone()).unwrap();
        let cold = reopened
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        assert_eq!(cold.bytes.as_ref(), &accepted);
        assert!(!reopened.state().working_copies[&asset].dirty);
        let decoded = adapter.decode_layout(&cold.bytes).unwrap();
        for (node, value) in nodes[..3].iter().zip(["large", "large", "small"]) {
            assert_eq!(decoded.nodes[node].attributes["size"], value);
        }
        assert_eq!(decoded.stylesheet, doc.stylesheet);
    });
}
