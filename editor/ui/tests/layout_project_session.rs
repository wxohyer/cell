use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;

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
        Self::with_adapter(UiProjectAdapter::new()).await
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
            label: "测试项目命令".into(),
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
fn current_resource_slots_use_formal_commands_undo_conflict_and_save_reopen() {
    pollster::block_on(async {
        let adapter = UiProjectAdapter::new();
        let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
        let parent = f.asset;
        let project = f.session.state().catalog.project_id;
        f.execute(ProjectCommand::CreateAsset {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "Child.eui".into(),
            kind: AssetKind::Custom("ui".into()),
        })
        .await;
        let child = *f
            .session
            .state()
            .catalog
            .assets
            .keys()
            .find(|id| **id != parent)
            .unwrap();
        f.asset = child;
        let child_root = UiProjectAdapter::initial_root(child);
        let initialize = f.action(
            child_root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Label".into()))]),
            0,
        );
        f.execute(initialize).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: child,
            message: "初始子界面".into(),
        })
        .await;
        let child_initial = f.session.state().catalog.assets[&child]
            .current_revision
            .unwrap();
        let child_revision = f.session.state().working_copies[&child].revision;
        let declaration = f.action(
            child_root,
            "ui.public_slot_declare",
            BTreeMap::from([(name("ui.name"), SemanticValue::Text("content".into()))]),
            child_revision,
        );
        f.execute(declaration).await;
        let child_doc = adapter
            .decode_layout(&f.session.state().working_copies[&child].bytes)
            .unwrap();
        let public_slot = *child_doc.public_slots.keys().next().unwrap();
        f.asset = parent;
        let root = UiProjectAdapter::initial_root(parent);
        let reference = cell_project::ProjectDomainAssetReference {
            asset: child,
            expected_kind: Some(AssetKind::Custom("ui".into())),
            pinned_revision: None,
        };
        let create = f.action(
            root,
            "ui.resource_instance_create",
            BTreeMap::from([(
                name("ui.resource"),
                UiProjectAdapter::resource_reference_value(&reference).unwrap(),
            )]),
            0,
        );
        f.execute(create).await;
        let document = adapter
            .decode_layout(&f.session.state().working_copies[&parent].bytes)
            .unwrap();
        let anchor = document.nodes[&root].children[0].child;
        let label = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Label".into()))]),
            1,
        );
        f.execute(label).await;
        let document = adapter
            .decode_layout(&f.session.state().working_copies[&parent].bytes)
            .unwrap();
        let label = document.nodes[&root].children[1].child;
        let slot_ref = SemanticRef::document_path(
            name("ui.public_slot"),
            child.into_raw(),
            SemanticPath::new(format!("ui/public-slot/{public_slot}")).unwrap(),
        );
        let attach = f.action(
            anchor,
            "ui.slot_content_attach",
            BTreeMap::from([
                (
                    name("ui.public_slot"),
                    SemanticValue::Reference(Box::new(slot_ref)),
                ),
                (
                    name("ui.child"),
                    SemanticValue::Reference(Box::new(widget_ref(parent, label))),
                ),
                (
                    name("ui.slot"),
                    UiProjectAdapter::slot_value(
                        &eui::layout::OverlaySlot::default().into_stored(),
                    )
                    .unwrap(),
                ),
            ]),
            2,
        );
        let stale = f.request(attach.clone());
        f.execute(attach).await;
        let accepted = f.session.state().working_copies[&parent].bytes.clone();
        let source = f.session.state().working_copies[&child].bytes.clone();
        let result = f.session.execute(&stale).await;
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert_eq!(f.session.state().working_copies[&parent].bytes, accepted);
        let doc = adapter.decode_layout(&accepted).unwrap();
        assert_eq!(
            doc.nodes[&anchor].children[0].public_slot,
            Some(public_slot)
        );
        assert_eq!(doc.nodes.len(), 3);
        assert!(!doc.nodes.contains_key(&child_root));
        assert_eq!(f.session.state().working_copies[&child].bytes, source);
        f.execute(ProjectCommand::Undo).await;
        assert_ne!(f.session.state().working_copies[&parent].bytes, accepted);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&parent].bytes, accepted);
        // A historical pin has no later author public slot; rebinding cannot keep its content.
        let mut pinned = reference.clone();
        pinned.pinned_revision = Some(child_initial);
        let current_revision = f.session.state().working_copies[&parent].revision;
        let rebind = f.action(
            anchor,
            "ui.resource_instance_rebind",
            BTreeMap::from([(
                name("ui.resource"),
                UiProjectAdapter::resource_reference_value(&pinned).unwrap(),
            )]),
            current_revision,
        );
        let request = f.request(rebind);
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(f.session.state().working_copies[&parent].bytes, accepted);
        f.execute(ProjectCommand::SaveAll).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(97000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        assert_eq!(reopened.state().working_copies[&parent].bytes, accepted);
        assert_eq!(reopened.state().working_copies[&child].bytes, source);
        assert!(!reopened.state().working_copies[&parent].dirty);
    });
}

#[test]
fn current_inline_extraction_and_shared_slot_edit_are_formal_atomic_history() {
    pollster::block_on(async {
        let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
        f.session
            .register_domain_adapter(Arc::new(
                blueprint_editor::BlueprintLibraryProjectAdapter::new(),
            ))
            .unwrap();
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(f.asset.into_raw()),
            operation: name("behavior.ensure"),
            arguments: BTreeMap::new(),
            expected_revision: Some(0),
            dry_run: false,
        };
        f.execute(ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request: action,
        })
        .await;
        let adapter = UiProjectAdapter::new();
        let doc = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let def = doc.attachment.as_ref().unwrap().definition_id();
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::behavior::definition_ref(f.asset.into_raw(), def),
            operation: name("behavior.variable_create"),
            arguments: BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("counter".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]),
            expected_revision: Some(1),
            dry_run: false,
        };
        f.execute(ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request: action,
        })
        .await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "提取前基线".into(),
        })
        .await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let saved = f.session.state().catalog.assets[&f.asset].current_revision;
        let before_doc = adapter.decode_layout(&before).unwrap();
        let attachment = before_doc.attachment.as_ref().unwrap();
        let slot_id = attachment.slot_id;
        let variable = attachment.inline_definition().unwrap().variables[0].id;
        let revision = f.session.state().working_copies[&f.asset].revision;
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::attachment_authoring::attachment_ref(
                f.asset.into_raw(),
                slot_id,
            ),
            operation: name("behavior.extract_shared"),
            arguments: BTreeMap::new(),
            expected_revision: Some(revision),
            dry_run: false,
        };
        let project = f.session.state().catalog.project_id;
        f.execute(ProjectCommand::ExtractDomainArtifact {
            asset: f.asset,
            request: action,
            destination: cell_project::ProjectEntryRef::Project { id: project },
            name: "Counter.bplib".into(),
            pin_new_reference: true,
        })
        .await;
        let owner = f.session.state().working_copies[&f.asset].bytes.clone();
        let owner_doc = adapter.decode_layout(&owner).unwrap();
        assert_eq!(owner_doc.attachment.as_ref().unwrap().slot_id, slot_id);
        assert_eq!(
            f.session.state().catalog.assets[&f.asset].current_revision,
            saved
        );
        let (library, pin) = match &owner_doc.attachment.as_ref().unwrap().source {
            blueprint_definition::BehaviorSource::Shared {
                resource,
                definition,
            } => {
                assert_eq!(*definition, def);
                (resource.asset, resource.pinned_revision.unwrap())
            }
            _ => panic!("expected real Shared source"),
        };
        assert!(f.session.state().catalog.assets.contains_key(&library));
        assert_eq!(
            f.session.state().catalog.assets[&library].kind,
            AssetKind::Custom("blueprint_library".into())
        );
        assert_eq!(
            f.session.state().catalog.assets[&library].current_revision,
            Some(pin)
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        assert!(!f.session.state().catalog.assets.contains_key(&library));
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, owner);
        assert!(f.session.state().catalog.assets.contains_key(&library));
        let before_library = f.session.state().working_copies[&library].bytes.clone();
        let revision = f.session.state().working_copies[&f.asset].revision;
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::attachment_authoring::slot_member_ref(
                f.asset.into_raw(),
                slot_id,
                "variables",
                variable,
            ),
            operation: name("behavior.slot_initial_set"),
            arguments: BTreeMap::from([(
                name("behavior.value"),
                SemanticValue::Object(BTreeMap::from([
                    (name("behavior.kind"), SemanticValue::Text("number".into())),
                    (name("behavior.value"), SemanticValue::Number(7.)),
                ])),
            )]),
            expected_revision: Some(revision),
            dry_run: false,
        };
        f.execute(ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request: action,
        })
        .await;
        let after = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert_eq!(
            after
                .attachment
                .as_ref()
                .unwrap()
                .slot
                .initial_values
                .get(&variable),
            Some(&blueprint_definition::AuthorValue::Number(7.))
        );
        assert_eq!(
            f.session.state().working_copies[&library].bytes,
            before_library
        );
        assert!(
            after
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .is_none()
        );
        // Select an existing pinned Library with a distinct UI; Project loads the requested source.
        f.execute(ProjectCommand::CreateAsset {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "Other.eui".into(),
            kind: AssetKind::Custom("ui".into()),
        })
        .await;
        let other = *f
            .session
            .state()
            .catalog
            .assets
            .keys()
            .find(|id| **id != f.asset && **id != library)
            .unwrap();
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(other.into_raw()),
            operation: name("behavior.source_set"),
            arguments: BTreeMap::from([
                (
                    name("behavior.resource"),
                    SemanticValue::Object(BTreeMap::from([
                        (
                            name("behavior.asset"),
                            SemanticValue::Text(library.to_string()),
                        ),
                        (
                            name("behavior.expected_kind"),
                            SemanticValue::Text("blueprint_library".into()),
                        ),
                        (
                            name("behavior.pinned_revision"),
                            SemanticValue::Text(pin.to_string()),
                        ),
                    ])),
                ),
                (
                    name("behavior.definition"),
                    SemanticValue::Reference(Box::new(blueprint_editor::behavior::definition_ref(
                        library.into_raw(),
                        def,
                    ))),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        f.execute(ProjectCommand::ApplySemanticAction {
            asset: other,
            request: action,
        })
        .await;
        let other_doc = adapter
            .decode_layout(&f.session.state().working_copies[&other].bytes)
            .unwrap();
        assert!(
            other_doc
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .is_none()
        );
        assert_ne!(other_doc.attachment.as_ref().unwrap().slot_id, slot_id);
        assert!(
            other_doc
                .attachment
                .as_ref()
                .unwrap()
                .slot
                .initial_values
                .is_empty()
        );
        assert_eq!(
            f.session.state().working_copies[&library].bytes,
            before_library
        );
        // Copy saved Inline and current Shared mirrors using the actual authorized Library source.
        let original_assets: std::collections::BTreeSet<_> =
            f.session.state().catalog.assets.keys().copied().collect();
        let history = f.session.history_state().undo_len;
        f.execute(ProjectCommand::DuplicateAssets {
            assets: vec![f.asset, library],
            destination: cell_project::ProjectEntryRef::Project { id: project },
        })
        .await;
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let copies: Vec<_> = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .filter(|a| !original_assets.contains(&a.id))
            .collect();
        assert_eq!(copies.len(), 2);
        let copied_ui = copies
            .iter()
            .find(|a| a.kind == AssetKind::Custom("ui".into()))
            .unwrap()
            .id;
        let copied_library = copies
            .iter()
            .find(|a| a.kind == AssetKind::Custom("blueprint_library".into()))
            .unwrap()
            .id;
        let copied = adapter
            .decode_layout(&f.session.state().working_copies[&copied_ui].bytes)
            .unwrap();
        let copied_attachment = copied.attachment.as_ref().unwrap();
        assert_ne!(copied_attachment.slot_id, slot_id);
        assert_ne!(copied.root, after.root);
        let copied_definition = match &copied_attachment.source {
            blueprint_definition::BehaviorSource::Shared {
                resource,
                definition,
            } => {
                assert_eq!(resource.asset, copied_library);
                let saved =
                    &f.session.state().catalog.revisions[&resource.pinned_revision.unwrap()];
                assert_eq!(saved.asset_id, copied_library);
                assert_ne!(resource.pinned_revision, Some(pin));
                *definition
            }
            _ => panic!("copy must retain a real Shared source"),
        };
        let library_doc = blueprint_editor::library_document::decode_library(
            &f.session.state().working_copies[&copied_library].bytes,
        )
        .unwrap();
        assert_eq!(library_doc.definition.id, copied_definition);
        let copied_variable = library_doc.definition.variables[0].id;
        assert_ne!(copied_variable, variable);
        assert_eq!(
            copied_attachment.slot.initial_values.get(&copied_variable),
            Some(&blueprint_definition::AuthorValue::Number(7.))
        );
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes.as_slice(),
            adapter.encode_layout(&after).unwrap().as_slice()
        );
        assert_eq!(
            f.session.state().working_copies[&library].bytes,
            before_library
        );
        f.execute(ProjectCommand::Undo).await;
        assert!(!f.session.state().catalog.assets.contains_key(&copied_ui));
        f.execute(ProjectCommand::Redo).await;
        assert!(f.session.state().catalog.assets.contains_key(&copied_ui));
        f.execute(ProjectCommand::SaveAll).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(98000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(
                blueprint_editor::BlueprintLibraryProjectAdapter::new(),
            ))
            .unwrap();
        assert_eq!(
            adapter
                .decode_layout(&reopened.state().working_copies[&f.asset].bytes)
                .unwrap(),
            after
        );
    });
}

#[test]
fn current_edit_undo_redo_save_and_reopen_share_project_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::new();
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
            message: "current UI baseline".into(),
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
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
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
        let adapter = UiProjectAdapter::new();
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
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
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
        let adapter = UiProjectAdapter::new();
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
        let adapter = UiProjectAdapter::new();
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
        let document = UiProjectAdapter::new().decode_layout(&saved.bytes).unwrap();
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
            let adapter = UiProjectAdapter::new();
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
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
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
fn switch_batch_uses_one_project_history_step_rejects_geometry_and_cold_reopens() {
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::new();
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Switch".into()))]),
            0,
        );
        f.execute(create).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let document = adapter.decode_layout(&before).unwrap();
        let switch = document.nodes[&root].children[0].child;
        let changes = [
            ("size", "small"),
            ("checked", "true"),
            ("disabled", "true"),
            ("loading", "true"),
            ("read-only", "true"),
            ("checked-text", "  通知开启  "),
            ("unchecked-text", "通知关闭"),
            ("checked-icon", "cell/actions/save"),
            ("unchecked-icon", "none"),
            ("semantics-label", "通知设置"),
            ("on-color", "#336699"),
        ];
        let plan = UiAuthorCommandPlan::properties_set(
            Some(f.asset),
            changes
                .iter()
                .map(|(key, value)| UiPropertyEdit {
                    node: switch,
                    property: format!("attribute.{key}"),
                    value: SemanticValue::Text((*value).into()),
                })
                .collect(),
        )
        .unwrap();
        let history = f.session.history_state().undo_len;
        let revision = f.session.state().working_copies[&f.asset].revision;
        let command = f.action(plan.target, plan.operation, plan.arguments, revision);
        f.execute(command).await;
        let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
        assert_eq!(f.session.history_state().undo_len, history + 1);
        assert_eq!(
            f.session.state().working_copies[&f.asset].revision,
            revision + 1
        );
        let after = adapter.decode_layout(&accepted).unwrap();
        for (key, value) in changes {
            assert_eq!(after.nodes[&switch].attributes[key], value);
        }
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);

        // Planner allows the enum key; the owning tag/parser remains authoritative.
        for (node, key, value, status, code) in [
            (
                switch,
                "size",
                "42 24",
                ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::AdapterFailure,
            ),
            (
                root,
                "size",
                "small",
                ProjectCommandStatus::Unsupported,
                cell_project::ProjectErrorCode::Unsupported,
            ),
            (
                switch,
                "loading",
                "yes",
                ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::AdapterFailure,
            ),
            (
                switch,
                "checked-icon",
                "bad key",
                ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::AdapterFailure,
            ),
            (
                switch,
                "disabled-opacity",
                "2",
                ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::AdapterFailure,
            ),
        ] {
            let plan = UiAuthorCommandPlan::properties_set(
                Some(f.asset),
                vec![
                    UiPropertyEdit {
                        node: switch,
                        property: "attribute.checked-text".into(),
                        value: SemanticValue::Text("must not apply".into()),
                    },
                    UiPropertyEdit {
                        node,
                        property: format!("attribute.{key}"),
                        value: SemanticValue::Text(value.into()),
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
            let result = f.session.execute(&request).await;
            assert_eq!(result.status, status, "{node} {key}={value}");
            assert_eq!(
                result.diagnostics.len(),
                1,
                "{node} {key}={value}: {:?}",
                result.diagnostics
            );
            assert_eq!(result.diagnostics[0].code, code, "{node} {key}={value}");
            assert_eq!(f.session.state(), &state);
            assert_eq!(f.session.history_state(), history);
            assert_eq!(f.session.revision(), project_revision);
        }
        f.execute(ProjectCommand::SaveAll).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(940_500),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        let copy = &reopened.state().working_copies[&f.asset];
        assert!(!copy.dirty);
        let document = adapter.decode_layout(&copy.bytes).unwrap();
        for (key, value) in changes {
            assert_eq!(document.nodes[&switch].attributes[key], value);
        }
        let lowered = document
            .to_ir(&Default::default(), Default::default())
            .unwrap();
        lowered
            .document
            .build(&Default::default(), &Default::default())
            .unwrap();
    });
}

#[test]
fn property_batch_is_one_project_edit_with_atomic_failure_history_save_and_reopen() {
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::new();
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
fn current_handler_creation_undo_conflict_save_reopen_preserves_single_authority() {
    pollster::block_on(async {
        let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
        let adapter = UiProjectAdapter::new();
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
        assert_eq!(document.schema_version, 1);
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
        let behavior = adapter
            .decode_layout(&accepted)
            .unwrap()
            .attachment
            .unwrap();
        assert_eq!(behavior.inline_definition().unwrap().handlers.len(), 1);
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
                .attachment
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
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert!(!saved.dirty);
        let restored = adapter.decode_layout(&saved.bytes).unwrap();
        assert_eq!(restored.attachment.as_ref(), Some(&behavior));
        assert_eq!(restored.nodes[&button].text, "Login");
    });
}

async fn behavior_request(
    f: &mut Fixture,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    let revision = f
        .session
        .state()
        .working_copies
        .get(&f.asset)
        .map_or(0, |w| w.revision);
    let request = SemanticActionRequest {
        request_id: f.ids.generate(),
        target,
        operation: name(operation),
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    };
    f.execute(ProjectCommand::ApplySemanticAction {
        asset: f.asset,
        request,
    })
    .await;
}

#[test]
fn ui_constructor_and_declaration_source_share_one_real_image_without_weakening_kind_checks() {
    use blueprint_definition::{AuthorValue, DeclarationSource, QualifiedInterface};
    use ui_editor::resource_instance::UiConstructorProperty;
    pollster::block_on(async {
        for pinned in [false, true] {
            let adapter = UiProjectAdapter::new();
            let mut f = Fixture::with_adapter(UiProjectAdapter::new()).await;
            let parent = f.asset;
            let project = f.session.state().catalog.project_id;
            f.execute(ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project { id: project },
                name: "ConstructorChild.eui".into(),
                kind: AssetKind::Custom("ui".into()),
            })
            .await;
            let child = *f
                .session
                .state()
                .catalog
                .assets
                .keys()
                .find(|id| **id != parent)
                .unwrap();
            f.asset = child;
            behavior_request(
                &mut f,
                blueprint_editor::behavior::behavior_owner_ref(child.into_raw()),
                "behavior.ensure",
                BTreeMap::new(),
            )
            .await;
            let doc = adapter
                .decode_layout(&f.session.state().working_copies[&child].bytes)
                .unwrap();
            let def = doc.attachment.as_ref().unwrap().definition_id();
            behavior_request(
                &mut f,
                blueprint_editor::behavior::definition_ref(child.into_raw(), def),
                "behavior.variable_create",
                BTreeMap::from([
                    (name("behavior.name"), SemanticValue::Text("Enabled".into())),
                    (name("behavior.type"), SemanticValue::Text("boolean".into())),
                ]),
            )
            .await;
            let doc = adapter
                .decode_layout(&f.session.state().working_copies[&child].bytes)
                .unwrap();
            let variable = doc
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap()
                .variables[0]
                .id;
            behavior_request(
                &mut f,
                blueprint_editor::behavior::definition_ref(child.into_raw(), def),
                "behavior.interface_create",
                BTreeMap::from([
                    (name("behavior.name"), SemanticValue::Text("Enabled".into())),
                    (
                        name("behavior.kind"),
                        SemanticValue::Text("property".into()),
                    ),
                    (
                        name("behavior.mode"),
                        SemanticValue::Text("read_write".into()),
                    ),
                    (
                        name("behavior.variable"),
                        SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                            child.into_raw(),
                            def,
                            "variables",
                            variable,
                        ))),
                    ),
                ]),
            )
            .await;
            f.execute(ProjectCommand::CommitWorkingCopy {
                asset: child,
                message: "实际构造签名来源".into(),
            })
            .await;
            let source = f.session.state().working_copies[&child].clone();
            let doc = adapter.decode_layout(&source.bytes).unwrap();
            let definition = doc
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap();
            let export = definition.interfaces[0].id;
            let pin = pinned.then(|| {
                f.session.state().catalog.assets[&child]
                    .current_revision
                    .unwrap()
            });
            let mut signature = blueprint_definition::public_interface_signature(
                definition,
                QualifiedInterface {
                    project: project.into_raw(),
                    owner_asset: child.into_raw(),
                    definition: def,
                    export,
                },
            )
            .unwrap();
            signature.declaration_source = Some(DeclarationSource {
                project: project.into_raw(),
                asset: child.into_raw(),
                definition: def,
                pinned_revision: pin.map(|r| r.into_raw()),
            });
            let property = UiConstructorProperty {
                signature,
                value: AuthorValue::Boolean(true),
            };
            f.asset = parent;
            let reference = cell_project::ProjectDomainAssetReference {
                asset: child,
                expected_kind: Some(AssetKind::Custom("ui".into())),
                pinned_revision: pin,
            };
            let create = f.action(
                UiProjectAdapter::initial_root(parent),
                "ui.resource_instance_create",
                BTreeMap::from([(
                    name("ui.resource"),
                    UiProjectAdapter::resource_reference_value(&reference).unwrap(),
                )]),
                0,
            );
            f.execute(create).await;
            let parent_doc = adapter
                .decode_layout(&f.session.state().working_copies[&parent].bytes)
                .unwrap();
            let anchor = parent_doc.nodes[&parent_doc.root].children[0].child;
            let set = f.action(
                anchor,
                "ui.constructor_property_set",
                BTreeMap::from([
                    (
                        name("ui.export"),
                        SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                            child.into_raw(),
                            def,
                            "interfaces",
                            export,
                        ))),
                    ),
                    (
                        name("ui.value"),
                        UiProjectAdapter::constructor_property_value(&property).unwrap(),
                    ),
                ]),
                1,
            );
            let history = f.session.history_state().undo_len;
            f.execute(set).await;
            assert_eq!(f.session.history_state().undo_len, history + 1);
            let applied = f.session.state().working_copies[&parent].bytes.clone();
            let doc = adapter.decode_layout(&applied).unwrap();
            assert_eq!(
                doc.nodes[&anchor]
                    .resource_instance
                    .as_ref()
                    .unwrap()
                    .properties[&export],
                property
            );
            assert_eq!(f.session.state().working_copies[&child], source);
            // A third reference to the same asset/image demands a genuinely different kind.
            // The earlier broad declaration reference must not satisfy that stricter requirement.
            behavior_request(
                &mut f,
                blueprint_editor::behavior::behavior_owner_ref(parent.into_raw()),
                "behavior.ensure",
                BTreeMap::new(),
            )
            .await;
            let doc = adapter
                .decode_layout(&f.session.state().working_copies[&parent].bytes)
                .unwrap();
            let own_def = doc.attachment.as_ref().unwrap().definition_id();
            behavior_request(
                &mut f,
                blueprint_editor::behavior::definition_ref(parent.into_raw(), own_def),
                "behavior.binding_create",
                BTreeMap::from([
                    (
                        name("behavior.name"),
                        SemanticValue::Text("wrong kind".into()),
                    ),
                    (
                        name("behavior.kind"),
                        SemanticValue::Text("resource".into()),
                    ),
                ]),
            )
            .await;
            let doc = adapter
                .decode_layout(&f.session.state().working_copies[&parent].bytes)
                .unwrap();
            let binding = doc
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap()
                .bindings[0]
                .id;
            let mut wrong_resource = BTreeMap::from([
                (
                    name("behavior.asset"),
                    SemanticValue::Text(child.to_string()),
                ),
                (
                    name("behavior.expected_kind"),
                    SemanticValue::Text("model".into()),
                ),
            ]);
            if let Some(pin) = pin {
                wrong_resource.insert(
                    name("behavior.pinned_revision"),
                    SemanticValue::Text(pin.to_string()),
                );
            }
            let before = f.session.state().clone();
            let history = f.session.history_state();
            let revision = f.session.state().working_copies[&parent].revision;
            let request = SemanticActionRequest {
                request_id: f.ids.generate(),
                target: blueprint_editor::behavior::member_ref(
                    parent.into_raw(),
                    own_def,
                    "bindings",
                    binding,
                ),
                operation: name("behavior.resource_bind"),
                arguments: BTreeMap::from([(
                    name("behavior.resource"),
                    SemanticValue::Object(wrong_resource),
                )]),
                expected_revision: Some(revision),
                dry_run: false,
            };
            let command = f.request(ProjectCommand::ApplySemanticAction {
                asset: parent,
                request,
            });
            let result = f.session.execute(&command).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "{:?}",
                result.diagnostics
            );
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains("kind")),
                "{:?}",
                result.diagnostics
            );
            assert_eq!(f.session.state(), &before);
            assert_eq!(f.session.history_state(), history);
            f.execute(ProjectCommand::SaveAll).await;
            let mut reopened = ProjectResourceSession::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(98_500),
                Default::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            let doc = adapter
                .decode_layout(&reopened.state().working_copies[&parent].bytes)
                .unwrap();
            assert_eq!(
                doc.nodes[&anchor]
                    .resource_instance
                    .as_ref()
                    .unwrap()
                    .properties[&export],
                property
            );
        }
    });
}
