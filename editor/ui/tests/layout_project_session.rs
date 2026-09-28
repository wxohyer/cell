use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
    SemanticValue,
};
use cell_storage::MemoryStorage;
use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use ui_editor::UiProjectAdapter;

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_adapter(UiProjectAdapter::layout_authoring()).await
    }
    async fn with_adapter(adapter: UiProjectAdapter) -> Self {
        let mut ids = SequenceIdGenerator::new(1_000);
        let project = ids.generate::<ProjectId>();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "UI Domain");
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Custom("ui".into()),
                path: AssetPath::new("UI/Main.eui").unwrap(),
                display_name: "Main".into(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.migrate",
            "project.checkpoint",
            "project.resource.create",
            "project.resource.duplicate",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate::<PolicyId>(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(Arc::new(adapter)).unwrap();
        Self {
            principal,
            ids: SequenceIdGenerator::new(20_000),
            asset,
            session,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: format!("{command:?}"),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn execute(&mut self, command: ProjectCommand) {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
    }

    fn action(
        &mut self,
        target: ui_editor::NodeId,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        revision: u64,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate::<SemanticRequestId>(),
                target: widget_ref(self.asset, target),
                operation: name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
}

fn widget_ref(asset: db::AssetId, node: ui_editor::NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

#[test]
fn schema_three_edit_undo_redo_save_and_reopen_share_project_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::layout_authoring();
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
            0,
        );
        f.execute(create).await;
        let document = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let child = document.nodes[&root].children[0].child;
        let slot = ui_editor::layout_document::StoredSlot::Overlay {
            item: ui_editor::layout_document::StoredItemLayout {
                width: ui_editor::layout_document::StoredLength::Pixels(96.5),
                ..Default::default()
            },
            horizontal: ui_editor::layout_document::StoredAlign::Center,
            vertical: ui_editor::layout_document::StoredAlign::Start,
        };
        let edit = f.action(
            child,
            "ui.layout_set",
            BTreeMap::from([(
                name("ui.slot"),
                UiProjectAdapter::slot_value(&slot).unwrap(),
            )]),
            1,
        );
        f.execute(edit).await;
        let edited = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_ne!(f.session.state().working_copies[&f.asset].bytes, edited);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, edited);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "schema3".into(),
        })
        .await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(90000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
            .unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert!(!saved.dirty);
        assert_eq!(
            adapter.decode_layout(&saved.bytes).unwrap().layout(child),
            Some(&slot)
        );
    });
}
#[test]
fn schema_two_dirty_migration_uses_barrier_and_reopens_schema_three() {
    pollster::block_on(async {
        use cell_project::ProjectDomainAdapter;
        let mut f = Fixture::new().await;
        let legacy = UiProjectAdapter::new();
        let old = legacy.create_document(f.asset).unwrap();
        let mut state = f.session.state().clone();
        state.working_copies.insert(
            f.asset,
            cell_project::ProjectWorkingCopy {
                domain: "cell.ui".into(),
                revision: 9,
                bytes: old.clone().into(),
                dirty: true,
            },
        );
        f.session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(40000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
            .unwrap();
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.asset])
            .await
            .unwrap();
        assert!(plan.needs_migration());
        let result = f.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let migrated = f.session.state().working_copies[&f.asset].clone();
        assert!(migrated.dirty);
        assert_eq!(migrated.revision, 10);
        let adapter = UiProjectAdapter::layout_authoring();
        let document = adapter.decode_layout(&migrated.bytes).unwrap();
        assert_eq!(document.root, legacy.decode(&old).unwrap().root);
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(90000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        assert_eq!(
            reopened.state().working_copies[&f.asset].bytes,
            migrated.bytes
        );
        assert!(!reopened.history_state().can_undo);
        let plan = reopened
            .prepare_domain_migration(f.principal, &[f.asset])
            .await
            .unwrap();
        assert!(!plan.needs_migration());
    });
}

#[test]
fn schema_two_saved_and_dirty_images_migrate_with_identical_wrapper_identity() {
    pollster::block_on(async {
        let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
            0,
        );
        f.execute(create).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "legacy baseline".into(),
        })
        .await;
        let revision = f.session.state().working_copies[&f.asset].revision;
        let edit = f.action(
            root,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("dirty title".into()),
                ),
            ]),
            revision,
        );
        f.execute(edit).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(80000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
            .unwrap();
        let plan = reopened
            .prepare_domain_migration(f.principal, &[f.asset])
            .await
            .unwrap();
        assert_eq!(plan.entries().len(), 2);
        let result = reopened.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let draft = &reopened.state().working_copies[&f.asset];
        assert!(draft.dirty);
        let adapter = UiProjectAdapter::layout_authoring();
        let dirty = adapter.decode_layout(&draft.bytes).unwrap();
        assert_eq!(dirty.nodes[&root].text, "dirty title");
        use cell_storage::{OperationContext, Storage};
        let storage = reopened.into_storage();
        let saved = storage
            .read(
                &"project://Content/UI/Main.eui".parse().unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let baseline = adapter.decode_layout(&saved).unwrap();
        assert_eq!(baseline.nodes[&root].text, "");
        assert_eq!(
            baseline.nodes[&root].children[0].child,
            dirty.nodes[&root].children[0].child
        );
    });
}

#[test]
fn frame_creation_installs_content_atomically_and_survives_history_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("frame".into()))]),
            0,
        );
        f.execute(create).await;
        let adapter = UiProjectAdapter::layout_authoring();
        let created = f.session.state().working_copies[&f.asset].bytes.clone();
        let document = adapter.decode_layout(&created).unwrap();
        let frame = document.nodes[&root].children[0].child;
        assert_eq!(document.nodes[&frame].tag, "Frame");
        let links = &document.nodes[&frame].children;
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].slot,
            ui_editor::layout_document::StoredSlot::Content {}
        );
        let content = links[0].child;
        assert_eq!(document.nodes[&content].tag, "AnchorPanel");
        assert!(document.nodes[&content].children.is_empty());
        assert_eq!(document.nodes.len(), 3);
        let add = f.action(
            content,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
            1,
        );
        f.execute(add).await;
        let completed = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, created);
        f.execute(ProjectCommand::Undo).await;
        if let Some(copy) = f.session.state().working_copies.get(&f.asset) {
            assert_eq!(adapter.decode_layout(&copy.bytes).unwrap().nodes.len(), 1);
        }
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, created);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, completed);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "frame content".into(),
        })
        .await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(92000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
            .unwrap();
        let doc = adapter
            .decode_layout(&reopened.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert_eq!(doc.nodes[&frame].children[0].child, content);
        assert_eq!(doc.nodes[&content].children.len(), 1);
    });
}

#[test]
fn content_replacement_prepare_history_and_save_reopen_preserve_author_state() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::layout_authoring();
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Frame".into()))]),
            0,
        );
        f.execute(create).await;
        let before_bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        let before = adapter.decode_layout(&before_bytes).unwrap();
        let frame = before.nodes[&root].children[0].child;
        let old_content = before.nodes[&frame].children[0].child;
        let history = f.session.history_state().undo_len;
        let replace = f.action(
            frame,
            "ui.widget_replace_content",
            BTreeMap::from([
                (name("ui.widget_kind"), SemanticValue::Text("VBox".into())),
                (name("ui.name"), SemanticValue::Text("replacement".into())),
            ]),
            1,
        );
        let request = f.request(replace);
        let prepared = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            before_bytes
        );
        let expected_changes = prepared.changes().to_vec();
        let result = f.session.apply_prepared(prepared).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.diff.changes, expected_changes);
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let after_bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        let after = adapter.decode_layout(&after_bytes).unwrap();
        let replacement = after.nodes[&frame].children[0].child;
        assert!(!after.nodes.contains_key(&old_content));
        assert_ne!(replacement, old_content);
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            before_bytes
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            after_bytes
        );
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "原子内容替换".into(),
        })
        .await;
        let reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(950_000),
            Default::default(),
        )
        .await
        .unwrap();
        let copy = &reopened.state().working_copies[&f.asset];
        assert!(!copy.dirty);
        assert_eq!(copy.bytes, after_bytes);
        assert_eq!(
            adapter.decode_layout(&copy.bytes).unwrap().nodes[&frame].children[0].child,
            replacement
        );
    });
}

#[test]
fn batch_layout_and_delete_are_single_history_steps_and_failed_batch_preserves_saved_work() {
    pollster::block_on(async {
        use ui_editor::layout_document::{StoredItemLayout, StoredLength, StoredSlot};
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::layout_authoring();
        let root = UiProjectAdapter::initial_root(f.asset);
        for revision in 0..2 {
            let command = f.action(
                root,
                "ui.widget_create",
                BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
                revision,
            );
            f.execute(command).await;
        }
        let original = f.session.state().working_copies[&f.asset].bytes.clone();
        let document = adapter.decode_layout(&original).unwrap();
        let children: Vec<_> = document.nodes[&root]
            .children
            .iter()
            .map(|link| link.child)
            .collect();
        let slots: Vec<_> = children
            .iter()
            .enumerate()
            .map(|(index, _)| StoredSlot::Overlay {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(90. + index as f32 * 20.),
                    height: StoredLength::Pixels(30. + index as f32 * 10.),
                    ..Default::default()
                },
                horizontal: Default::default(),
                vertical: Default::default(),
            })
            .collect();
        let edits: Vec<_> = children
            .iter()
            .zip(&slots)
            .map(|(id, slot)| {
                SemanticValue::Object(BTreeMap::from([
                    (
                        name("ui.node"),
                        SemanticValue::Reference(Box::new(widget_ref(f.asset, *id))),
                    ),
                    (name("ui.slot"), UiProjectAdapter::slot_value(slot).unwrap()),
                ]))
            })
            .collect();
        let edit = f.action(
            children[0],
            "ui.layout_set",
            BTreeMap::from([(name("ui.edits"), SemanticValue::List(edits.clone()))]),
            2,
        );
        f.execute(edit).await;
        let edited = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, original);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, edited);
        let revision = f.session.state().working_copies[&f.asset].revision;
        let delete = f.action(
            children[0],
            "ui.widget_delete",
            BTreeMap::from([(
                name("ui.nodes"),
                SemanticValue::List(
                    children
                        .iter()
                        .map(|id| SemanticValue::Reference(Box::new(widget_ref(f.asset, *id))))
                        .collect(),
                ),
            )]),
            revision,
        );
        f.execute(delete).await;
        assert_eq!(
            adapter
                .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .nodes
                .len(),
            1
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, edited);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(
            adapter
                .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .nodes
                .len(),
            1
        );
        f.execute(ProjectCommand::Undo).await;
        let revision = f.session.state().working_copies[&f.asset].revision;
        let bad = f.action(
            children[0],
            "ui.layout_set",
            BTreeMap::from([(
                name("ui.edits"),
                SemanticValue::List(vec![edits[0].clone(), edits[0].clone()]),
            )]),
            revision,
        );
        let request = f.request(bad);
        assert_ne!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, edited);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "batch layout".into(),
        })
        .await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(95000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert!(!saved.dirty);
        let document = UiProjectAdapter::layout_authoring()
            .decode_layout(&saved.bytes)
            .unwrap();
        for (id, slot) in children.iter().zip(&slots) {
            assert_eq!(document.layout(*id), Some(slot));
        }
    });
}

#[test]
fn remaining_layout_families_batch_history_and_save_reopen_keep_parent_edge_values() {
    pollster::block_on(async {
        use ui_editor::layout_document::{StoredLength, StoredSlot};
        for tag in ["GridPanel", "UniformGridPanel", "WrapBox", "DockPanel"] {
            let mut f = Fixture::new().await;
            let adapter = UiProjectAdapter::layout_authoring();
            let root = UiProjectAdapter::initial_root(f.asset);
            let create = f.action(
                root,
                "ui.widget_create",
                BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text(tag.into()))]),
                0,
            );
            f.execute(create).await;
            let doc = adapter
                .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap();
            let parent = doc.nodes[&root].children[0].child;
            for revision in 1..3 {
                let add = f.action(
                    parent,
                    "ui.widget_create",
                    BTreeMap::from([(
                        name("ui.widget_kind"),
                        SemanticValue::Text("Button".into()),
                    )]),
                    revision,
                );
                f.execute(add).await;
            }
            let before = f.session.state().working_copies[&f.asset].bytes.clone();
            let doc = adapter.decode_layout(&before).unwrap();
            let mut changes = Vec::new();
            for (index, link) in doc.nodes[&parent].children.iter().enumerate() {
                let mut slot = link.slot;
                match &mut slot {
                    StoredSlot::Grid { item, .. }
                    | StoredSlot::Dock { item, .. }
                    | StoredSlot::Wrap { item } => {
                        item.width = StoredLength::Pixels(80.5 + index as f32)
                    }
                    _ => unreachable!(),
                }
                changes.push((link.child, slot));
            }
            let edits = changes
                .iter()
                .map(|(child, slot)| {
                    SemanticValue::Object(BTreeMap::from([
                        (
                            name("ui.node"),
                            SemanticValue::Reference(Box::new(widget_ref(f.asset, *child))),
                        ),
                        (name("ui.slot"), UiProjectAdapter::slot_value(slot).unwrap()),
                    ]))
                })
                .collect();
            let edit = f.action(
                changes[0].0,
                "ui.layout_set",
                BTreeMap::from([(name("ui.edits"), SemanticValue::List(edits))]),
                3,
            );
            f.execute(edit).await;
            let edited = f.session.state().working_copies[&f.asset].bytes.clone();
            assert_ne!(before, edited);
            f.execute(ProjectCommand::Undo).await;
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
            f.execute(ProjectCommand::Redo).await;
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, edited);
            f.execute(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: tag.into(),
            })
            .await;
            let mut reopened = ProjectResourceSession::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(95000),
                Default::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
                .unwrap();
            let saved = &reopened.state().working_copies[&f.asset];
            assert!(!saved.dirty);
            let document = adapter.decode_layout(&saved.bytes).unwrap();
            for (child, slot) in changes {
                assert_eq!(document.layout(child), Some(&slot));
            }
            document
                .to_ir(&Default::default(), Default::default())
                .unwrap()
                .document
                .build(&Default::default(), &Default::default())
                .unwrap();
        }
    });
}

#[test]
fn l6_multi_child_canvas_migration_builds_hits_and_reopens_with_stable_sources() {
    use eui::{PointerState, UiInput, UiScene};
    use math::Vec2;
    use ui_editor::{EditorDocument, WidgetKind, layout_document::LayoutBudget};

    fn exercise(
        document: &ui_editor::layout_document::LayoutDocument,
        children: &[ui_editor::NodeId],
    ) {
        let registry = eui::WidgetFactoryRegistry::new();
        let lowered = document.to_ir(&registry, LayoutBudget::default()).unwrap();
        let mut output = lowered
            .document
            .build(
                &eui::StyleSheet::parse(&document.stylesheet).unwrap(),
                &registry,
            )
            .unwrap();
        let sources: BTreeMap<_, _> = lowered
            .sources
            .iter()
            .map(|(key, node)| (*node, output.source_widget(*key).unwrap()))
            .collect();
        let mut scene =
            UiScene::from_boxed_with_font(output.take_root(), eui::FontAtlas::default());
        scene.set_root_slot_layout(true);
        let size = Vec2::new(800.0, 600.0);
        let frame = scene.update(size, UiInput::default());
        assert!(
            !frame.mesh.vertices.is_empty(),
            "the migrated document must actually render"
        );
        let expected = [
            Vec2::new(28.5, 38.25),
            Vec2::new(208.0, 58.0),
            Vec2::new(368.0, 118.0),
        ];
        for (node, expected) in children.iter().zip(expected) {
            let widget = sources[node];
            let bounds = scene.with_widget(widget, |widget| widget.bounds()).unwrap();
            assert_eq!(bounds.min, expected);
            assert_eq!(bounds.size(), Vec2::new(120.0, 36.0));
            let position = bounds.min + Vec2::new(12.0, 12.0);
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..Default::default()
                },
            );
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: false,
                        released: true,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(
                scene.focused_widget(),
                Some(widget),
                "each migrated sibling must remain independently hittable"
            );
        }
    }

    pollster::block_on(async {
        let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
        let legacy = UiProjectAdapter::new();
        let mut old = EditorDocument::empty("Multiple legacy children");
        let positions = [
            Vec2::new(10.5, 20.25),
            Vec2::new(190.0, 40.0),
            Vec2::new(350.0, 100.0),
        ];
        let mut children = Vec::new();
        for (index, position) in positions.into_iter().enumerate() {
            let id = old.add_node(old.root, WidgetKind::Button).unwrap();
            let node = old.node_mut(id).unwrap();
            node.name = format!("legacy-button-{index}");
            node.text = format!("Button {index}");
            node.position = position;
            node.size = Vec2::new(120.0, 36.0);
            children.push(id);
        }
        let mut state = f.session.state().clone();
        state.working_copies.insert(
            f.asset,
            cell_project::ProjectWorkingCopy {
                domain: "cell.ui".into(),
                revision: 0,
                bytes: legacy.encode(&old).unwrap().into(),
                dirty: true,
            },
        );
        f.session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(600_000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session.register_domain_adapter(Arc::new(legacy)).unwrap();
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "legacy multi-child baseline".into(),
        })
        .await;
        let revision = f.session.state().working_copies[&f.asset].revision;
        let edit = f.action(
            children[1],
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("Unsaved second button".into()),
                ),
            ]),
            revision,
        );
        f.execute(edit).await;
        f.session = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(700_000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(UiProjectAdapter::layout_authoring()))
            .unwrap();
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.asset])
            .await
            .unwrap();
        assert_eq!(
            plan.entries().len(),
            2,
            "both saved and dirty images must migrate"
        );
        let result = f.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let adapter = UiProjectAdapter::layout_authoring();
        let migrated = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert_eq!(migrated.root, old.root);
        assert_eq!(migrated.nodes[&old.root].children.len(), 1);
        let wrapper = migrated.nodes[&old.root].children[0].child;
        assert_eq!(
            migrated.nodes[&wrapper]
                .children
                .iter()
                .map(|edge| edge.child)
                .collect::<Vec<_>>(),
            children
        );
        assert_eq!(migrated.nodes[&children[1]].text, "Unsaved second button");
        assert!(
            !f.session.history_state().can_undo,
            "migration installs a history barrier"
        );
        exercise(&migrated, &children);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "migrated multi-child layout".into(),
        })
        .await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(800_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert!(!saved.dirty);
        let restored = UiProjectAdapter::layout_authoring()
            .decode_layout(&saved.bytes)
            .unwrap();
        assert_eq!(restored, migrated);
        assert_eq!(restored.nodes[&old.root].children[0].child, wrapper);
        exercise(&restored, &children);
    });
}

#[test]
fn property_batch_is_one_project_edit_with_atomic_failure_history_save_and_reopen() {
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::layout_authoring();
        let root = UiProjectAdapter::initial_root(f.asset);
        for revision in 0..2 {
            let create = f.action(
                root,
                "ui.widget_create",
                BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("label".into()))]),
                revision,
            );
            f.execute(create).await;
        }
        let before = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let nodes = before.nodes[&root]
            .children
            .iter()
            .map(|link| link.child)
            .collect::<Vec<_>>();
        let old_bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        let before_history = f.session.history_state().undo_len;
        let plan = UiAuthorCommandPlan::properties_set(
            Some(f.asset),
            vec![
                UiPropertyEdit {
                    node: nodes[0],
                    property: "name".into(),
                    value: SemanticValue::Text(before.nodes[&nodes[1]].name.clone()),
                },
                UiPropertyEdit {
                    node: nodes[1],
                    property: "name".into(),
                    value: SemanticValue::Text(before.nodes[&nodes[0]].name.clone()),
                },
                UiPropertyEdit {
                    node: nodes[0],
                    property: "text".into(),
                    value: SemanticValue::Text("批量修改".into()),
                },
                UiPropertyEdit {
                    node: nodes[1],
                    property: "attribute.font-size".into(),
                    value: SemanticValue::Text("24".into()),
                },
            ],
        )
        .unwrap();
        let command = f.action(plan.target, plan.operation, plan.arguments, 2);
        let request = f.request(command);
        let frozen = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, old_bytes);
        let changes = frozen.changes().to_vec();
        let result = f.session.apply_prepared(frozen).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.diff.changes, changes);
        assert_eq!(f.session.history_state().undo_len, before_history + 1);
        assert_eq!(f.session.state().working_copies[&f.asset].revision, 3);
        let after_bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, old_bytes);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            after_bytes
        );
        // One invalid later builtin value cannot preserve the first candidate mutation.
        let plan = UiAuthorCommandPlan::properties_set(
            Some(f.asset),
            vec![
                UiPropertyEdit {
                    node: nodes[0],
                    property: "text".into(),
                    value: SemanticValue::Text("must not apply".into()),
                },
                UiPropertyEdit {
                    node: nodes[1],
                    property: "attribute.font-size".into(),
                    value: SemanticValue::Text("bad-number".into()),
                },
            ],
        )
        .unwrap();
        let revision = f.session.state().working_copies[&f.asset].revision;
        let command = f.action(plan.target, plan.operation, plan.arguments, revision);
        let request = f.request(command);
        let state = f.session.state().clone();
        let history = f.session.history_state();
        let project_revision = f.session.revision();
        assert_eq!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Rejected
        );
        assert_eq!(f.session.state(), &state);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.revision(), project_revision);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "Save property batch".into(),
        })
        .await;
        let storage = f.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(940_000),
            Default::default(),
        )
        .await
        .unwrap();
        let copy = &reopened.state().working_copies[&f.asset];
        assert!(!copy.dirty);
        assert_eq!(copy.bytes, after_bytes);
        let restored = adapter.decode_layout(&copy.bytes).unwrap();
        assert_eq!(restored.nodes[&nodes[0]].text, "批量修改");
        assert_eq!(restored.nodes[&nodes[1]].attributes["font-size"], "24");
    });
}

#[test]
fn schema_four_handler_creation_undo_conflict_save_reopen_preserves_single_authority() {
    pollster::block_on(async {
        let mut f = Fixture::with_adapter(UiProjectAdapter::behavior_authoring()).await;
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 9);
        let migrated = f.session.apply_domain_migration(plan).await;
        assert_eq!(
            migrated.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            migrated.diagnostics
        );
        let adapter = UiProjectAdapter::behavior_authoring();
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
            0,
        );
        f.execute(create).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let document = adapter.decode_layout(&before).unwrap();
        assert_eq!(document.schema_version, 4);
        let button = document.nodes[&root].children[0].child;
        let author_revision = f.session.state().working_copies[&f.asset].revision;
        let owner = blueprint_editor::behavior::behavior_owner_ref(f.asset.into_raw());
        let request = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: owner,
            operation: name("behavior.event_handler_ensure"),
            arguments: BTreeMap::from([
                (
                    name("behavior.host_event"),
                    SemanticValue::Text("ui.activate".into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(widget_ref(f.asset, button))),
                ),
            ]),
            expected_revision: Some(author_revision),
            dry_run: false,
        };
        let command = ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request: request.clone(),
        };
        f.execute(command).await;
        let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
        let behavior = adapter.decode_layout(&accepted).unwrap().behavior.unwrap();
        assert_eq!(behavior.definition.handlers.len(), 1);
        assert_eq!(
            behavior.slot.targets.values().next().unwrap().node(),
            button
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
        let frozen = f.session.state().working_copies[&f.asset].bytes.clone();
        let stale = ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request,
        };
        let stale = f.request(stale);
        let failed = f.session.execute(&stale).await;
        assert_ne!(failed.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, frozen);
        let revision = f.session.state().working_copies[&f.asset].revision;
        let plan = ui_editor::author_commands::UiAuthorCommandPlan::properties_set(
            Some(f.asset),
            vec![ui_editor::author_commands::UiPropertyEdit {
                node: button,
                property: "text".into(),
                value: SemanticValue::Text("Login".into()),
            }],
        )
        .unwrap();
        let edit = f.action(plan.target, plan.operation, plan.arguments, revision);
        f.execute(edit).await;
        assert_eq!(
            adapter
                .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .behavior
                .as_ref(),
            Some(&behavior)
        );
        f.execute(ProjectCommand::SaveAll).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(940_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::behavior_authoring()))
            .unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert!(!saved.dirty);
        let restored = adapter.decode_layout(&saved.bytes).unwrap();
        assert_eq!(restored.behavior.as_ref(), Some(&behavior));
        assert_eq!(restored.nodes[&button].text, "Login");
    });
}

#[test]
fn ui_latest_writer_is_nine_but_basic_behavior_stays_eight_and_advanced_content_requires_nine() {
    use blueprint_definition::{
        EventDeclaration, InterfaceDeclaration, InterfaceKind, PinType, PortDeclaration,
    };
    use cell_project::ProjectDomainAdapter;
    let mut ids = SequenceIdGenerator::new(9_310_000);
    let asset = ids.generate();
    let adapter = UiProjectAdapter::behavior_authoring();
    assert_eq!(adapter.minimum_project_epoch(), 9);
    let bytes = adapter.create_document(asset).unwrap();
    assert_eq!(adapter.minimum_document_epoch(&bytes).unwrap(), 8);
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        operation: name("behavior.ensure"),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let basic = adapter
        .apply_action(asset, &bytes, 0, &request)
        .unwrap()
        .bytes;
    assert_eq!(adapter.minimum_document_epoch(&basic).unwrap(), 8);
    assert_eq!(adapter.decode_layout(&basic).unwrap().schema_version, 4);
    for ty in [PinType::Handle, PinType::Resource] {
        let mut document = adapter.decode_layout(&basic).unwrap();
        document
            .behavior
            .as_mut()
            .unwrap()
            .definition
            .events
            .push(EventDeclaration {
                id: ids.generate(),
                name: "resource_or_owner".into(),
                parameters: vec![PortDeclaration {
                    id: ids.generate(),
                    name: "value".into(),
                    data_type: ty,
                }],
            });
        let encoded = adapter.encode_layout(&document).unwrap();
        assert_eq!(adapter.minimum_document_epoch(&encoded).unwrap(), 9);
        assert_eq!(adapter.decode_layout(&encoded).unwrap(), document);
    }
    for kind in [InterfaceKind::Function, InterfaceKind::Task] {
        let mut document = adapter.decode_layout(&basic).unwrap();
        document
            .behavior
            .as_mut()
            .unwrap()
            .definition
            .interfaces
            .push(InterfaceDeclaration {
                id: ids.generate(),
                name: "callable_draft".into(),
                kind,
                inputs: Vec::new(),
                outputs: Vec::new(),
                graph: None,
                variable: None,
                event: None,
            });
        let encoded = adapter.encode_layout(&document).unwrap();
        assert_eq!(adapter.minimum_document_epoch(&encoded).unwrap(), 9);
        assert_eq!(adapter.decode_layout(&encoded).unwrap(), document);
    }
}

#[test]
fn schema_two_and_three_saved_and_dirty_images_explicitly_migrate_to_four() {
    for source_adapter in [
        UiProjectAdapter::new(),
        UiProjectAdapter::layout_authoring(),
    ] {
        pollster::block_on(async {
            let mut f = Fixture::with_adapter(source_adapter).await;
            let root = UiProjectAdapter::initial_root(f.asset);
            let create = f.action(
                root,
                "ui.widget_create",
                BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("button".into()))]),
                0,
            );
            f.execute(create).await;
            f.execute(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "legacy baseline".into(),
            })
            .await;
            let revision = f.session.state().working_copies[&f.asset].revision;
            let edit = f.action(
                root,
                "ui.property_set",
                BTreeMap::from([
                    (name("ui.property_name"), SemanticValue::Text("text".into())),
                    (
                        name("ui.property_value"),
                        SemanticValue::Text("dirty title".into()),
                    ),
                ]),
                revision,
            );
            f.execute(edit).await;
            let mut reopened = ProjectResourceSession::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(80000),
                Default::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(UiProjectAdapter::behavior_authoring()))
                .unwrap();
            let plan = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert_eq!(plan.entries().len(), 2);
            assert_eq!(plan.target_epoch(), 9);
            let result = reopened.apply_domain_migration(plan).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            let draft = &reopened.state().working_copies[&f.asset];
            assert!(draft.dirty);
            assert!(!reopened.history_state().can_undo);
            let adapter = UiProjectAdapter::behavior_authoring();
            let dirty = adapter.decode_layout(&draft.bytes).unwrap();
            assert_eq!(dirty.schema_version, 4);
            assert!(dirty.behavior.is_none());
            assert_eq!(dirty.nodes[&root].text, "dirty title");
            use cell_storage::{OperationContext, Storage};
            let storage = reopened.into_storage();
            let saved = storage
                .read(
                    &"project://Content/UI/Main.eui".parse().unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            let baseline = adapter.decode_layout(&saved).unwrap();
            assert_eq!(baseline.schema_version, 4);
            assert!(baseline.behavior.is_none());
            assert_eq!(baseline.nodes[&root].text, "");
            assert_eq!(
                baseline.nodes[&root].children[0].child,
                dirty.nodes[&root].children[0].child
            );
        });
    }
}
