#![cfg(feature = "math-formula")]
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
fn formula_formal_command_is_atomic_validated_undoable_and_survives_cold_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::new();
        let root = UiProjectAdapter::initial_root(f.asset);
        let create = f.action(
            root,
            "ui.widget_create",
            BTreeMap::from([(
                name("ui.widget_kind"),
                SemanticValue::Text("MathFormula".into()),
            )]),
            0,
        );
        f.execute(create).await;
        let initial = adapter
            .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let node = initial.nodes[&root].children[0].child;
        assert_eq!(initial.nodes[&node].text, "y=ax^2+bx+c");
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let revision = f.session.state().working_copies[&f.asset].revision;
        let history = f.session.history_state().undo_len;
        let source = r"\begin{cases}x^2&x\geq0\\-x&x<0\end{cases}";
        let edit = f.action(
            node,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text(source.into()),
                ),
            ]),
            revision,
        );
        let stale = f.request(edit.clone());
        f.execute(edit).await;
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
        assert_ne!(accepted, before);
        assert_eq!(
            adapter.decode_layout(&accepted).unwrap().nodes[&node].text,
            source
        );
        assert_eq!(
            f.session.execute(&stale).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
        for invalid in [r"\frac{", r"\unknown", &"x".repeat(8193)] {
            let revision = f.session.state().working_copies[&f.asset].revision;
            let edit = f.action(
                node,
                "ui.property_set",
                BTreeMap::from([
                    (name("ui.property_name"), SemanticValue::Text("text".into())),
                    (
                        name("ui.property_value"),
                        SemanticValue::Text(invalid.into()),
                    ),
                ]),
                revision,
            );
            let request = f.request(edit);
            assert_eq!(
                f.session.execute(&request).await.status,
                ProjectCommandStatus::Rejected
            );
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
            assert_eq!(f.session.history_state().undo_len, history + 1);
        }
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
        f.execute(ProjectCommand::SaveAll).await;
        let asset = f.asset;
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
        assert_eq!(reopened.state().working_copies[&asset].bytes, accepted);
        assert!(!reopened.state().working_copies[&asset].dirty);
        assert_eq!(
            adapter
                .decode_layout(&reopened.state().working_copies[&asset].bytes)
                .unwrap()
                .nodes[&node]
                .text,
            source
        );
    });
}
