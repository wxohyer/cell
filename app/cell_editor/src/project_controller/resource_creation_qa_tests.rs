//! 独立资源创建验收：默认产品 Provider，同一 reference 项目及新 Controller 冷开。
use super::*;
use eui_components::ProjectExplorerItemKind;

fn complete(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = controller.poll_async() {
            let bounded_cursor_retry = result.error_code
                == Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ))
                && !result.discard_submitted_edit
                && result
                    .status
                    .starts_with("project session edit cursor failed")
                && controller.has_pending_author_operation();
            assert!(
                result.error_code.is_none() || bounded_cursor_retry,
                "{result:?}"
            );
        }
        let loaded = match controller.active_document() {
            Some((_, EditorKind::Blueprint)) => controller.blueprint_snapshot().is_some(),
            Some((_, EditorKind::Ui)) => controller.ui_snapshot().is_some(),
            Some((asset, EditorKind::Scene | EditorKind::Prefab)) => controller
                .scene_snapshot()
                .is_some_and(|s| s.scene_asset == asset),
            _ => true,
        };
        #[cfg(feature = "memory-authoring-test")]
        let recovery_idle = !controller.session_recovery.has_pending_io();
        #[cfg(not(feature = "memory-authoring-test"))]
        let recovery_idle = true;
        if loaded
            && recovery_idle
            && !controller.asset_creation.worker_pending()
            && !controller.has_pending_operation()
            && !controller.has_pending_publication()
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "resource creation did not settle: initial={} active={:?} pending={} author_pending={} publication={} recovery_idle={} capability_worker={} ui_error={:?} scene_error={:?} tasks={} ui_refresh={} ui_refresh_needed={} ui_active={} recipe_read={} recipe_reading={} recipe_snapshot_none={} recipe_queued={} material_read={} scene_refresh={} bp_refresh={}",
            initial.status,
            controller.active_document(),
            controller.has_pending_operation(),
            controller.has_pending_author_operation(),
            controller.has_pending_publication(),
            recovery_idle,
            controller.asset_creation.worker_pending(),
            controller.ui_error(),
            controller.scene_error(),
            controller.tasks.is_pending(),
            controller.ui_author.refresh_requested,
            controller.ui_refresh_needed(),
            controller.ui_editor_active(),
            controller.render_recipe_author_read_requested(),
            controller.render_recipe_author.reading,
            controller.render_recipe_author.snapshot.is_none(),
            controller.render_recipe_author_queued(),
            controller.material_author_read_requested(),
            controller.scene.refresh_requested,
            controller.blueprint_refresh_needed()
        );
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, ProjectController) {
    let temporary = tempfile::Builder::new()
        .prefix("resource-create-qa-")
        .tempdir()
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(temporary.path().join("state"));
    let initial = controller.create_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Resources.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut controller, initial);
    assert!(
        temporary
            .path()
            .join("Resources.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists()
    );
    (temporary, controller)
}

#[test]
fn resource_creation_qa_accepted_document_is_listed_before_directory_poll() {
    let (_temporary, mut controller) = fixture();
    let deadline = Instant::now() + Duration::from_secs(30);
    while controller.document_directory.needs_poll() {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            Instant::now() < deadline,
            "initial directory did not settle"
        );
        std::thread::yield_now();
    }
    let source = controller.session.clone().unwrap();
    let document = source.document_session().expect("document project");
    let project = source.manifest().project_id;
    for (name, staged) in [("Direct.eui", false), ("Prepared.eui", true)] {
        let command = ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: name.into(),
            kind: AssetKind::Custom("ui".into()),
        };
        let result = pollster::block_on(async {
            if staged {
                let revision = source.current_project_revision()?;
                let prepared = source
                    .prepare_command(command, "创建 UI".into(), revision)
                    .await?;
                source.apply_prepared(prepared).await
            } else {
                source.execute_command(command, "创建 UI".into()).await
            }
        })
        .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
        assert!(
            source
                .current_explorer_snapshot()
                .unwrap()
                .entries
                .iter()
                .any(|entry| entry
                    .relative_path
                    .as_ref()
                    .is_some_and(|path| path.as_str() == name))
        );
        pollster::block_on(document.flush_document_recovery()).unwrap();
    }
}

#[test]
fn resource_creation_qa_browser_creates_renames_and_reopens_empty_directory() {
    let (temporary, mut controller) = fixture();
    let wait_for_recovery = |controller: &mut ProjectController| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let document = controller
                .session
                .as_ref()
                .unwrap()
                .document_session()
                .unwrap();
            if !controller.document_recovery.needs_poll()
                && document.state().is_ok_and(|state| {
                    state.recovery_synced >= state.author
                        && !state.save_in_flight
                        && !state.publication_uncertain
                })
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "directory recovery did not settle"
            );
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            std::thread::yield_now();
        }
    };
    wait_for_recovery(&mut controller);
    let mut parent = controller
        .model
        .items
        .iter()
        .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
        .expect("project root")
        .key
        .clone();
    let root = parent.clone();
    for _ in 0..2 {
        let created = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::CreateFolder {
                parent_key: parent.clone(),
            },
        );
        complete(&mut controller, created);
        wait_for_recovery(&mut controller);
        parent = controller
            .model
            .items
            .iter()
            .find(|item| {
                item.kind == ProjectExplorerItemKind::Folder
                    && item.label == "New Folder"
                    && item.parent_key.as_deref() == Some(parent.as_str())
            })
            .filter(|item| item.capabilities.rename)
            .expect("created directory appears under the requested parent")
            .key
            .clone();
    }
    let outer = "folder:New Folder";
    let rename = |controller: &mut ProjectController, name: &str| {
        controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::CommitRename {
                key: outer.into(),
                name: name.into(),
            },
        )
    };
    let initial = rename(&mut controller, "New Folder");
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    let unchanged = loop {
        if let Some(result) = controller.poll_async() {
            break result;
        }
        assert!(Instant::now() < deadline, "rename did not settle");
        std::thread::yield_now();
    };
    assert!(unchanged.finish_rename, "{unchanged:?}");
    assert!(unchanged.error_code.is_none(), "{unchanged:?}");
    let renamed = rename(&mut controller, "Gearbox");
    complete(&mut controller, renamed);
    wait_for_recovery(&mut controller);
    assert!(controller.model.items.iter().any(|item| {
        item.key == "folder:Gearbox"
            && item.parent_key.as_deref() == Some(root.as_str())
            && item.capabilities.rename
    }));
    assert!(controller.model.items.iter().any(|item| {
        item.key == "folder:Gearbox/New Folder"
            && item.parent_key.as_deref() == Some("folder:Gearbox")
    }));
    assert!(
        !controller
            .model
            .items
            .iter()
            .any(|item| item.key == outer || item.key == parent)
    );
    let saved = controller.save_project();
    complete(&mut controller, saved);
    wait_for_recovery(&mut controller);
    let closed = controller.close_project();
    complete(&mut controller, closed);
    drop(controller);

    let mut reopened = ProjectController::new();
    reopened.set_product_user_state_provider_for_test(temporary.path().join("reopened-state"));
    let opened = reopened.open_project_path_with_access(
        &temporary.path().join("Resources.cell"),
        "重新打开目录验收",
        ProjectAccessMode::ReadOnly,
    );
    complete(&mut reopened, opened);
    assert!(reopened.model.items.iter().any(|item| {
        item.key == "folder:Gearbox/New Folder"
            && item.kind == ProjectExplorerItemKind::Folder
            && !item.capabilities.rename
    }));
    assert!(
        !reopened
            .model
            .items
            .iter()
            .any(|item| item.key == outer || item.key == parent)
    );
}

#[test]
fn resource_creation_qa_five_types_repeat_history_save_and_cold_reopen() {
    let (temporary, mut controller) = fixture();
    let mut created = Vec::new();
    for template in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
        ProjectAssetTemplate::Prefab,
        ProjectAssetTemplate::RenderRecipe,
        ProjectAssetTemplate::Ui,
    ] {
        let before = controller.current_catalog().unwrap().assets.clone();
        eprintln!("resource creation QA template={template:?}");
        let initial = controller.create_asset(None, template);
        complete(&mut controller, initial);
        let after = controller.current_catalog().unwrap();
        assert_eq!(after.assets.len(), before.len() + 1, "{template:?}");
        let asset = after
            .assets
            .values()
            .find(|asset| !before.contains_key(&asset.id))
            .unwrap();
        created.push((asset.id, asset.clone()));
    }
    let catalog = controller.current_catalog().unwrap().clone();
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    complete(&mut controller, initial);
    assert_eq!(controller.current_catalog().unwrap().assets.len(), 5);
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    complete(&mut controller, initial);
    assert_eq!(controller.current_catalog().unwrap().assets, catalog.assets);
    let initial = controller.save_project();
    complete(&mut controller, initial);
    let catalog = controller.current_catalog().unwrap().clone();
    let project = controller.current_project_id().unwrap();
    let initial = controller.close_project();
    complete(&mut controller, initial);
    let initial = controller.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Resources.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut controller, initial);
    assert_eq!(controller.current_catalog().unwrap().assets, catalog.assets);
    let initial = controller.close_project();
    complete(&mut controller, initial);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join("cold-state"));
    let initial = cold.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Resources.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut cold, initial);
    assert_eq!(cold.current_project_id(), Some(project));
    assert_eq!(cold.current_catalog().unwrap().assets, catalog.assets);
    for (asset, _) in created {
        let initial = cold.open_document(project, asset);
        complete(&mut cold, initial);
        assert_eq!(cold.active_document().map(|(id, _)| id), Some(asset));
    }
}

#[test]
fn resource_creation_qa_busy_and_readonly_keep_prior_success() {
    let (temporary, mut controller) = fixture();
    let initial = controller.create_asset(None, ProjectAssetTemplate::Ui);
    complete(&mut controller, initial);
    let catalog = controller.current_catalog().unwrap().clone();
    controller.external_command_pending = true;
    let busy = controller.create_asset(None, ProjectAssetTemplate::Scene);
    assert!(
        busy.error_code.is_some() || busy.status.contains("正在进行"),
        "{busy:?}"
    );
    controller.external_command_pending = false;
    assert_eq!(controller.current_catalog().unwrap().assets, catalog.assets);
    let initial = controller.save_project();
    complete(&mut controller, initial);
    let catalog = controller.current_catalog().unwrap().clone();
    let initial = controller.close_project();
    complete(&mut controller, initial);
    drop(controller);
    let mut reader = ProjectController::new();
    reader.set_product_user_state_provider_for_test(temporary.path().join("reader-state"));
    let initial = reader.open_project_path_with_access(
        &temporary.path().join("Resources.cell"),
        "只读验收",
        ProjectAccessMode::ReadOnly,
    );
    complete(&mut reader, initial);
    let denied = reader.create_asset(None, ProjectAssetTemplate::Prefab);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut rejected = denied.error_code.is_some();
    while reader.has_pending_operation() {
        if let Some(result) = reader.poll_async() {
            rejected |= result.error_code.is_some();
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(rejected, "readonly creation must reject");
    assert_eq!(reader.current_catalog().unwrap().assets, catalog.assets);
}

#[test]
fn resource_creation_qa_headless_same_command_duplicate_and_stale_parent_preserve_success() {
    let (_temporary, mut controller) = fixture();
    let project = controller.current_project_id().unwrap();
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    complete(&mut controller, initial);
    let session = controller.session.as_ref().unwrap().clone();
    let parent = ProjectEntryRef::Project { id: project };
    let initial = controller.execute(
        ProjectCommand::CreateFolder {
            parent: parent.clone(),
            name: "Resources".into(),
        },
        "创建验收目录",
        CommandCompletionEffects::default(),
    );
    complete(&mut controller, initial);
    let folder = controller
        .model
        .items
        .iter()
        .find(|item| {
            item.label == "Resources"
                && item.kind == eui_components::ProjectExplorerItemKind::Folder
        })
        .unwrap()
        .key
        .clone();
    let parent_ref = ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: folder,
    };
    let initial = controller.create_asset(Some(&parent_ref), ProjectAssetTemplate::Ui);
    complete(&mut controller, initial);
    let before = controller.current_catalog().unwrap().clone();
    let ui = before
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Custom("ui".into()))
        .unwrap();
    assert!(ui.path.as_str().starts_with("Resources/"));
    let invalid_parent = ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: ui.id.to_string(),
    };
    assert!(
        controller
            .create_asset(Some(&invalid_parent), ProjectAssetTemplate::Scene)
            .error_code
            .is_some()
    );
    let stale = ProjectBrowserEntryRef {
        source_id: "missing-source".into(),
        entry_key: project.to_string(),
    };
    assert!(
        controller
            .create_asset(Some(&stale), ProjectAssetTemplate::Scene)
            .error_code
            .is_some()
    );
    assert_eq!(controller.current_catalog().unwrap().assets, before.assets);
    // 无窗口前端直接经同一 Session Command 合同创建；重名失败后先前成功不得丢失。
    let command = ProjectCommand::CreateAsset {
        parent,
        name: "Command Scene.scene".into(),
        kind: AssetKind::Scene,
    };
    #[cfg(feature = "memory-authoring-test")]
    {
        use cell_id::IdGeneratorExt;
        let prepared = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command.clone(),
            "无窗口资源创建".into(),
            cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            session.author_cursor().unwrap().unwrap(),
        ))
        .unwrap();
        let accepted = pollster::block_on(session.apply_prepared_session_edit(prepared)).unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert!(
            pollster::block_on(session.prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                command,
                "重名拒绝".into(),
                cell_project::ProjectRevision::new(
                    session.current_explorer_snapshot().unwrap().generation
                ),
                session.author_cursor().unwrap().unwrap(),
            ))
            .is_err()
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    {
        let result =
            pollster::block_on(session.execute_command(command.clone(), "无窗口资源创建".into()));
        assert!(result.is_ok(), "{result:?}");
        assert!(pollster::block_on(session.execute_command(command, "重名拒绝".into())).is_err());
    }
    controller.refresh();
    let after = controller.current_catalog().unwrap();
    assert_eq!(after.assets.len(), before.assets.len() + 1);
    for id in before.assets.keys() {
        assert!(after.assets.contains_key(id));
    }
}

fn basic_edit(controller: &mut ProjectController, asset: AssetId, pass: usize) {
    let project = controller.current_project_id().unwrap();
    let initial = controller.open_document(project, asset);
    complete(controller, initial);
    eprintln!(
        "resource edit QA editor={:?} pass={pass}",
        controller.active_document().unwrap().1
    );
    match controller.active_document().unwrap().1 {
        EditorKind::Blueprint => {
            let context = controller.blueprint_edit_context().unwrap();
            let before = controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .nodes
                .len();
            let initial =
                controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
                    context,
                    kind: crate::blueprint_actions::BlueprintEditKind::Create {
                        template: blueprint_editor::NodeTemplate::Float,
                        position: math::Vec2::new(20.0 * pass as f32, 40.0),
                    },
                });
            complete(controller, initial);
            assert_eq!(
                controller
                    .blueprint_snapshot()
                    .unwrap()
                    .document
                    .nodes
                    .len(),
                before + 1
            );
        }
        EditorKind::Ui => {
            let before = controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .keys()
                .copied()
                .collect::<Vec<_>>();
            let initial = controller.ui_create_widget("Label", None);
            complete(controller, initial);
            let node = controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .keys()
                .find(|id| !before.contains(id))
                .copied()
                .unwrap();
            let selected = controller.ui_select_node(node);
            complete(controller, selected);
            let text = format!("Resource creation QA {pass}");
            let initial = controller
                .ui_set_property("text", cell_semantics::SemanticValue::Text(text.clone()));
            complete(controller, initial);
            assert_eq!(
                controller
                    .ui_snapshot()
                    .unwrap()
                    .document
                    .as_ref()
                    .unwrap()
                    .nodes[&node]
                    .text,
                text
            );
            use ui_editor::layout_document::{
                StoredAlign, StoredItemLayout, StoredLength, StoredSlot,
            };
            let initial = controller.ui_set_layouts(vec![(
                node,
                StoredSlot::Overlay {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(180.0),
                        height: StoredLength::Pixels(40.0),
                        ..Default::default()
                    },
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
            )]);
            complete(controller, initial);
        }
        EditorKind::Scene | EditorKind::Prefab => {
            let before = controller.scene_snapshot().unwrap().scene.entities.len();
            let parent = (controller.active_document().unwrap().1 == EditorKind::Prefab)
                .then(|| controller.scene_snapshot().unwrap().scene.roots[0]);
            let initial = controller.execute_scene_edit(
                scene_editor::SceneEditRequest::CreateEntity {
                    parent,
                    name: format!("QA entity {pass}"),
                },
                "创建验收实体",
                true,
            );
            complete(controller, initial);
            assert_eq!(
                controller.scene_snapshot().unwrap().scene.entities.len(),
                before + 1
            );
            let entity = controller.scene_selected_entity().unwrap();
            let initial = controller.scene_set_transform(cell_3d::document::SceneTransform {
                translation: [pass as f64, 2.0, 3.0],
                scale: [2.0, 3.0, 4.0],
                ..Default::default()
            });
            complete(controller, initial);
            let initial = controller.execute_scene_edit(
                scene_editor::SceneEditRequest::AddCamera {
                    entity,
                    camera: cell_3d::document::SceneCamera::perspective_default(),
                },
                "添加验收相机组件",
                false,
            );
            complete(controller, initial);
        }
        EditorKind::RenderRecipe => {
            use asset_preview::render_recipe_inspector::{RecipeApplyRequest, RecipeAuthorVersion};
            super::tests::render_recipe_author_tests::read(controller, asset);
            let frame = controller.render_recipe_author_frame(asset).unwrap();
            let author = frame.author.unwrap();
            let mut definition =
                cell_3d::render_recipe::RenderRecipeAsset::decode(&author.document.bytes)
                    .unwrap()
                    .definition();
            definition.settings.output.exposure_ev = pass as f32;
            let request = RecipeApplyRequest {
                version: RecipeAuthorVersion {
                    project: author.project,
                    asset,
                    project_revision: author.project_revision,
                    author_revision: author.document.revision,
                },
                lease: frame.lease,
                options_generation: frame.options_generation,
                target: scene_editor::render_recipe_root_ref(asset),
                definition,
            };
            let initial = controller.apply_render_recipe_author(request);
            complete(controller, initial);
        }
        other => panic!("unexpected resource editor {other:?}"),
    }
    // 每类最后一次真实语义修改也经过同一个项目历史，不能仅验证资源目录历史。
    let edited = author_bytes(controller, asset);
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    complete(controller, initial);
    assert_ne!(
        author_bytes(controller, asset),
        edited,
        "semantic Undo must change this owner's body"
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    complete(controller, initial);
    assert_eq!(
        author_bytes(controller, asset),
        edited,
        "semantic Redo must restore exact accepted body and identities"
    );
}

fn author_bytes(controller: &ProjectController, asset: AssetId) -> Vec<u8> {
    let session = controller.session.as_ref().unwrap();
    let read = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    read.document
        .bytes
        .materialize(8 * 1024 * 1024)
        .unwrap()
        .to_vec()
}

#[test]
fn resource_creation_qa_same_project_five_domain_basic_edits_save_cold_continue() {
    let (temporary, mut controller) = fixture();
    let mut assets = Vec::new();
    for template in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
        ProjectAssetTemplate::Prefab,
        ProjectAssetTemplate::RenderRecipe,
    ] {
        let before = controller.current_catalog().unwrap().assets;
        eprintln!("resource creation QA template={template:?}");
        let initial = controller.create_asset(None, template);
        complete(&mut controller, initial);
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .keys()
            .find(|id| !before.contains_key(id))
            .copied()
            .unwrap();
        assets.push(asset);
    }
    // 新资源先按正式 SaveAll 发布出生元数据，再验证隔离作者保存。
    let initial = controller.save_project();
    complete(&mut controller, initial);
    for asset in &assets {
        basic_edit(&mut controller, *asset, 1);
    }
    eprintln!("QA phase=selected_ui_open");
    let initial = controller.open_document(controller.current_project_id().unwrap(), assets[1]);
    complete(&mut controller, initial);
    assert!(controller.ui_snapshot().unwrap().dirty);
    eprintln!("QA phase=selected_ui_save");
    let initial = controller.ui_save();
    complete(&mut controller, initial);
    assert!(
        !controller.ui_snapshot().unwrap().dirty,
        "selected UI save must publish its own owner"
    );
    eprintln!("QA phase=scene_open_after_selected_save");
    let initial = controller.open_document(controller.current_project_id().unwrap(), assets[2]);
    complete(&mut controller, initial);
    assert!(
        controller.scene_snapshot().unwrap().author_dirty,
        "selected UI save must preserve another owner's accepted edits"
    );
    let initial = controller.save_project();
    complete(&mut controller, initial);
    let saved = assets
        .iter()
        .map(|asset| (*asset, author_bytes(&controller, *asset)))
        .collect::<BTreeMap<_, _>>();
    let initial = controller.close_project();
    complete(&mut controller, initial);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join("edit-cold-state"));
    let initial = cold.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Resources.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut cold, initial);
    for asset in assets {
        assert_eq!(
            author_bytes(&cold, asset),
            saved[&asset],
            "cold source must preserve the exact saved domain body"
        );
        basic_edit(&mut cold, asset, 2);
    }
    let initial = cold.save_project();
    complete(&mut cold, initial);
}

fn creation_capabilities_ready(controller: &mut ProjectController, enabled: bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        controller.refresh_asset_creation_capabilities();
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        let ready = ProjectAssetTemplate::ALL.into_iter().all(|template| {
            if enabled {
                controller.can_create_asset(template)
            } else {
                controller
                    .asset_creation_disabled_reason(template)
                    .is_some_and(|reason| reason.contains("容量"))
            }
        });
        if ready && !controller.asset_creation.needs_poll() {
            for template in ProjectAssetTemplate::ALL {
                assert_eq!(
                    controller.can_create_asset(template),
                    enabled,
                    "{template:?}: {:?}",
                    controller.asset_creation_disabled_reason(template)
                );
            }
            return;
        }
        assert!(
            Instant::now() < deadline,
            "creation capability probe timed out"
        );
        std::thread::yield_now();
    }
}

#[test]
fn resource_creation_qa_empty_project_capabilities_are_readonly_typed_and_capacity_bound() {
    let (temporary, mut controller) = fixture();
    assert!(controller.active_document().is_none());
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.author_cursor().unwrap();
    let catalog = controller.current_catalog().unwrap();
    let head_path = temporary
        .path()
        .join("Resources.cell")
        .join(cell_project::publication::PROJECT_HEAD_PATH);
    let head = std::fs::read(&head_path).unwrap();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = wakes.clone();
    controller.set_host_completion_waker(Arc::new(move || {
        observed.fetch_add(1, Ordering::SeqCst);
    }));
    creation_capabilities_ready(&mut controller, true);
    assert!(
        wakes.load(Ordering::SeqCst) > 0,
        "real capability worker must wake an idle Host"
    );
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(controller.current_catalog().unwrap().assets, catalog.assets);
    assert_eq!(std::fs::read(&head_path).unwrap(), head);
    // 真正成功的 Command 推进作者 cursor 后，旧缓存不能继续授权显示。
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    // 已提交而未消费回执时旧显示能力必须立即退役。
    for template in ProjectAssetTemplate::ALL {
        assert!(!controller.can_create_asset(template));
    }
    complete(&mut controller, initial);
    creation_capabilities_ready(&mut controller, true);
    for n in 1..16 {
        let template = ProjectAssetTemplate::ALL[n % ProjectAssetTemplate::ALL.len()];
        let initial = controller.create_asset(None, template);
        complete(&mut controller, initial);
    }
    let full_cursor = session.author_cursor().unwrap();
    let full_catalog = controller.current_catalog().unwrap();
    let full_head = std::fs::read(&head_path).unwrap();
    creation_capabilities_ready(&mut controller, false);
    assert_eq!(session.author_cursor().unwrap(), full_cursor);
    assert_eq!(
        controller.current_catalog().unwrap().assets,
        full_catalog.assets
    );
    assert_eq!(std::fs::read(&head_path).unwrap(), full_head);
    let initial = controller.save_project();
    complete(&mut controller, initial);
    let initial = controller.close_project();
    complete(&mut controller, initial);
    drop(session);
    drop(controller);
    let mut reader = ProjectController::new();
    reader.set_product_user_state_provider_for_test(temporary.path().join("cap-reader-state"));
    let initial = reader.open_project_path_with_access(
        &temporary.path().join("Resources.cell"),
        "只读能力验收",
        ProjectAccessMode::ReadOnly,
    );
    complete(&mut reader, initial);
    for template in ProjectAssetTemplate::ALL {
        assert!(!reader.can_create_asset(template));
        assert!(
            reader
                .asset_creation_disabled_reason(template)
                .unwrap()
                .contains("只读")
        );
    }
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn resource_creation_qa_new_owner_isolated_save_rejects_without_losing_accepted_edits() {
    let (temporary, mut controller) = fixture();
    let initial = controller.create_asset(None, ProjectAssetTemplate::Ui);
    complete(&mut controller, initial);
    let asset = *controller
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    basic_edit(&mut controller, asset, 1);
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.author_cursor().unwrap();
    let body = author_bytes(&controller, asset);
    let head_path = temporary
        .path()
        .join("Resources.cell")
        .join(cell_project::publication::PROJECT_HEAD_PATH);
    let head = std::fs::read(&head_path).unwrap();
    let mut outcomes = vec![controller.ui_save()];
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = controller.poll_async() {
            outcomes.push(result);
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.session_recovery.has_pending_io()
            && !controller.asset_creation.worker_pending()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(
        outcomes.iter().any(|o| o.error_code
            == Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Unsupported
            ))),
        "{outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .any(|o| o.status.contains("新建资源") && o.status.contains("保存项目")),
        "{outcomes:?}"
    );
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(author_bytes(&controller, asset), body);
    assert_eq!(std::fs::read(&head_path).unwrap(), head);
    assert!(controller.ui_snapshot().unwrap().dirty);
    let initial = controller.save_project();
    complete(&mut controller, initial);
    assert!(!controller.ui_snapshot().unwrap().dirty);
    assert_eq!(author_bytes(&controller, asset), body);
}
