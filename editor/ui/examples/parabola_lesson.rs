//! Editable quadratic lesson recipe; generated works use ordinary Project Commands.
#[cfg(not(target_arch = "wasm32"))]
#[path = "parabola_lesson/document.rs"]
mod lesson;
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::lesson::document;
    mod session_commands {

        use std::collections::{BTreeMap, BTreeSet};
        use std::sync::Arc;
        #[allow(unused_imports)]
        use ui_editor::layout_document::IntoStoredSlot;

        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        use cell_permission::{
            Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector,
        };
        use cell_project::{
            ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
            ProjectCommandStatus, ProjectResourceSession, ProjectResourceState,
        };
        use cell_semantics::{
            SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
            SemanticValue,
        };
        use cell_storage::{DesktopFsStorage, StorageScheme};
        use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
        use ui_editor::UiProjectAdapter;

        struct Fixture {
            principal: PrincipalContext,
            ids: SequenceIdGenerator,
            asset: db::AssetId,
            session: ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>,
        }

        impl Fixture {
            async fn new(root: &std::path::Path) -> Self {
                Self::with_adapter(UiProjectAdapter::new(), root).await
            }
            async fn with_adapter(adapter: UiProjectAdapter, root: &std::path::Path) -> Self {
                let mut ids = SequenceIdGenerator::new(1_000);
                let project = cell_id::SystemIdGenerator.generate::<ProjectId>();
                let asset = cell_id::SystemIdGenerator.generate();
                let principal = PrincipalContext::new(
                    cell_id::NamespacedIdGenerator::new(project.into_raw())
                        .derive("desktop-local-owner"),
                );
                let mut catalog = ResourceCatalog::new(project, "抛物线实验室");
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
                    "project.view",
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
                let workspace = db::ProjectWorkspace::create(root, {
                    let mut manifest = db::ProjectManifest::new(project, "抛物线实验室");
                    manifest.set_entrypoint("main", asset);
                    manifest
                })
                .unwrap();
                let storage = DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, workspace.layout().root())
                    .build()
                    .unwrap();
                let state =
                    ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), asset)]))
                        .unwrap();
                let mut session = ProjectResourceSession::create(
                    storage,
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
                    label: match &command {
                        ProjectCommand::ReplaceAssetContent { .. } => "更新课件正文",
                        ProjectCommand::ApplySemanticAction { .. } => "编辑课件",
                        ProjectCommand::SaveAll => "保存课件",
                        _ => "课件项目操作",
                    }
                    .into(),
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

        pub async fn inspect(root: &std::path::Path) {
            let desktop =
                cell_project::DesktopProjectSession::open(root, ProjectAccessMode::ReadOnly)
                    .await
                    .unwrap();
            let adapter = UiProjectAdapter::new();
            desktop
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            let mut reports = vec![];
            for asset in desktop
                .current_catalog()
                .assets
                .values()
                .filter(|asset| asset.kind == AssetKind::Custom("ui".into()))
            {
                let saved = desktop.read_domain_document(asset.id).unwrap();
                let document = adapter.decode_layout(&saved.bytes).unwrap();
                reports.push(serde_json::json!({ "asset": asset.id, "dirty": saved.dirty,
                    "curves": document.plot_curves,
                    "plots": document.nodes.values().filter(|node| node.tag == "Plot").map(|node| serde_json::json!({"node":node.id,"attributes":node.attributes})).collect::<Vec<_>>() }));
            }
            println!(
                "{}",
                serde_json::json!({"official_desktop_readonly_open":true,"project":root,"documents":reports})
            );
        }

        pub async fn run(root: &std::path::Path) {
            let mut f = Fixture::new(root).await;
            let adapter = UiProjectAdapter::new();
            let mut document = super::document();
            let curve = document.plot_curves.remove(0);
            let mut expected_curves = document.plot_curves.clone();
            expected_curves.push(curve.clone());
            f.execute(ProjectCommand::ReplaceAssetContent {
                asset: f.asset,
                role: "content".into(),
                bytes: adapter.encode_layout(&document).unwrap(),
            })
            .await;
            let history = f.session.history_state().undo_len;
            let revision = f.session.state().working_copies[&f.asset].revision;
            let command = f.action(
                curve.target,
                "ui.plot_curve_set",
                BTreeMap::from([(
                    name("ui.curve"),
                    UiProjectAdapter::plot_curve_value(&curve).unwrap(),
                )]),
                revision,
            );
            f.execute(command).await;
            assert_eq!(f.session.history_state().undo_len, history + 1);
            let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
            assert_eq!(
                adapter.decode_layout(&accepted).unwrap().plot_curves,
                expected_curves
            );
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
            assert_eq!(reopened.state().entrypoints.get("main"), Some(&asset));
            drop(reopened);
            let desktop =
                cell_project::DesktopProjectSession::open(root, ProjectAccessMode::ReadOnly)
                    .await
                    .expect(
                        "the official Desktop project opener must accept the generated project",
                    );
            desktop
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            assert_eq!(desktop.manifest().settings().main, Some(asset));
            let official_document = desktop.read_domain_document(asset).unwrap();
            assert_eq!(official_document.bytes, accepted);
            assert!(!official_document.dirty);
            assert!(root.join(".cell/HEAD.json").is_file());
            assert!(!root.join(".cell/.cell/HEAD.json").exists());
            println!(
                "{}",
                serde_json::json!({"project":root,"asset":asset,"plot":curve.target,"function":curve.function,"series":curve.id,"command_transactions":1,"reopen_equal":true,"official_desktop_readonly_open":true,"official_document_equal":true})
            );
        }
    }

    pub fn run() {
        let mut arguments = std::env::args_os().skip(1);
        if arguments
            .next()
            .is_some_and(|argument| argument == "--inspect")
        {
            let root = std::path::PathBuf::from(
                arguments.next().expect("--inspect <existing project.cell>"),
            );
            assert!(root.starts_with("/Volumes/App/codex/cell-plot/p5/lesson"));
            pollster::block_on(session_commands::inspect(&root));
            return;
        }
        let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect(
            "usage: parabola_lesson <new /Volumes/App/codex/cell-plot/p5/lesson/name.cell>",
        ));
        assert!(root.starts_with("/Volumes/App/codex/cell-plot/p5/lesson"));
        assert!(!root.exists(), "QA project destination must be new");
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        pollster::block_on(session_commands::run(&root));
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run();
}
#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("parabola_lesson requires Native filesystem storage");
}
