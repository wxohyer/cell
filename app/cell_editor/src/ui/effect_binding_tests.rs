//! The binding dialog must use the real application-global overlay, never an ExactSlot tool.
//! All fixtures create/open a genuine Scene through EditorDocuments and use production imports.
use super::*;
use cell_3d::document::{EffectComponent, SceneComponentKind};
use cell_project::{ImportAssetIdentity, ImportAssetTarget, ProjectAccessMode, ProjectEntryRef};
use eui::Widget;
use serde_json::json;
use std::collections::BTreeMap;

fn modal_id(app: &CellEditor) -> WidgetId {
    app.declarative.output().id("effect-binding-modal").unwrap()
}
fn visible(app: &CellEditor) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(modal_id(app), |w| {
            w.as_any()
                .downcast_ref::<eui::Modal>()
                .unwrap()
                .is_visible()
        })
        .unwrap()
}
fn find(widget: &dyn Widget, predicate: &dyn Fn(&dyn Widget) -> bool) -> Option<WidgetId> {
    if predicate(widget) {
        return Some(widget.id());
    }
    let mut result = None;
    widget.visit_all_children(&mut |child| {
        if result.is_none() {
            result = find(child, predicate);
        }
    });
    result
}
fn control(app: &CellEditor, root: WidgetId, predicate: impl Fn(&dyn Widget) -> bool) -> WidgetId {
    app.declarative
        .runtime()
        .scene()
        .with_widget(root, |w| find(w, &predicate))
        .flatten()
        .expect("effect binding control must exist in the real widget tree")
}
fn modal_button(app: &CellEditor, text: &str) -> WidgetId {
    control(app, modal_id(app), |w| {
        w.as_any()
            .downcast_ref::<eui::Button>()
            .is_some_and(|b| b.label() == text)
    })
}
fn input(app: &CellEditor, name: &str) -> WidgetId {
    let row = control(app, modal_id(app), |w| {
        w.as_any().is::<eui::HBox>()
            && find(w, &|child| {
                child
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .is_some_and(|label| label.text() == name)
            })
            .is_some()
    });
    control(app, row, |w| w.as_any().is::<eui::TextInput>())
}
fn text_action(app: &CellEditor, name: &str, value: &str) -> UiAction {
    UiAction::new(input(app, name), UiActionKind::ValueChanged)
        .with_value(UiActionValue::Text(value.into()))
}
fn enabled_action(app: &CellEditor, enabled: bool) -> UiAction {
    let id = control(app, modal_id(app), |w| {
        w.as_any()
            .downcast_ref::<eui::Checkbox>()
            .is_some_and(|c| c.label() == "启用特效")
    });
    UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(enabled))
}
fn press(app: &mut CellEditor, id: WidgetId) {
    queue_frame(
        app,
        &eui::UiInputFrame::default(),
        vec![UiAction::new(id, UiActionKind::Activated)],
    );
}
fn is_enabled(app: &CellEditor, id: WidgetId) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| w.is_enabled())
        .unwrap()
}
fn open_dialog(app: &mut CellEditor) {
    let tools = app.editor_documents.active_scene_ids().unwrap().scene_menu;
    let menu_open = app
        .declarative
        .runtime()
        .scene()
        .with_widget(tools, |w| w.visibility().is_visible())
        .unwrap();
    if !menu_open {
        app.handle_scene_command("scene-menu-scene");
        queue_frame(app, &Default::default(), vec![]);
    }
    let id = control(app, tools, |w| {
        w.as_any()
            .downcast_ref::<eui::Button>()
            .is_some_and(|b| b.label() == "特效绑定")
    });
    press(app, id);
    queue_frame(app, &eui::UiInputFrame::default(), vec![]);
    assert!(
        visible(app),
        "the actual Scene toolbar must open the global binding Modal"
    );
    assert!(
        app.editor_documents.effect_author_interaction_active(),
        "the open binding Draft must block autosave on the frozen Scene baseline"
    );
}
fn wait_definition(app: &mut CellEditor, effect: db::AssetId) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            app.apply_project_outcome(outcome);
        }
        app.refresh_scene_ui();
        queue_frame(app, &eui::UiInputFrame::default(), vec![]);
        if is_enabled(app, modal_button(app, "确认绑定")) {
            break;
        }
        assert!(
            app.project_controller.model_preview_error(effect).is_none(),
            "{:?}",
            app.project_controller.model_preview_error(effect)
        );
        assert!(
            std::time::Instant::now() < deadline,
            "authorized Effect definition did not reach the dialog"
        );
        std::thread::yield_now();
    }
}
type AuthorState = (
    u64,
    u64,
    cell_project::ProjectHistoryState,
    cell_3d::document::SceneDocument,
    Option<cell_project::ProjectEditCursor>,
);
fn author_state(app: &CellEditor) -> AuthorState {
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let cursor = Some(
        app.project_controller
            .recovery_ui_source()
            .expect("Scene fixture must retain its bound ProjectSession")
            .1
            .edit_cursor()
            .unwrap(),
    );
    #[cfg(not(feature = "memory-authoring-test"))]
    let cursor = None;
    (
        snapshot.project_revision.value(),
        snapshot.author_revision,
        app.project_controller.history_state_for_test(),
        snapshot.scene.clone(),
        cursor,
    )
}
fn assert_one_accepted_edit(before: &AuthorState, after: &AuthorState) {
    assert_eq!(after.0, before.0, "acceptance must not publish the Scene");
    assert_eq!(after.1, before.1 + 1, "one confirmed Scene document edit");
    let before_cursor = before.4.expect("memory-first Scene author cursor");
    let after_cursor = after.4.expect("accepted Scene author cursor");
    assert_eq!(after_cursor.session, before_cursor.session);
    assert_eq!(after_cursor.seq, before_cursor.seq + 1);
    assert_eq!(
        after.2.undo_len,
        before.2.undo_len + 1,
        "the complete confirmed edit must be one author transaction"
    );
}
fn bindings(app: &CellEditor, entity: SceneEntityId) -> Vec<EffectComponent> {
    app.project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components
        .values()
        .filter_map(|c| match &c.kind {
            SceneComponentKind::Effect(effect) if c.entity == entity => Some(effect.clone()),
            _ => None,
        })
        .collect()
}
fn tiny_effect() -> Vec<u8> {
    serde_json::to_vec(&json!({"schema_id":"cell.effect","schema_version":1,"data":{"kind":"effect","value":{
        "name":"Binding Test Flow","profile":"teaching_v1","tick_rate":120,"duration_ticks":120,"play_mode":"periodic","seed":3,
        "resources":[{"id":"image","kind":"texture","source":{"alias":"test.image"}}],
        "anchors":[{"id":"root","preview_transform":{"translation":[0.25,0.5,0.75],"rotation":[0,0,0.6,0.8],"scale":[2,3,4]}}],
        "paths":[],"systems":[],"surfaces":[{"id":"surface","anchor":"root",
            "transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},"window":[0,120],
            "geometry":{"kind":"quad","size":[1,1]},"output":{"texture":"image","blend":"alpha","intensity":1},
            "color_over_phase":[{"u":0,"value":[0,0.5,1,0.5]},{"u":1,"value":[0,0.5,1,0.5]}],
            "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]}]
    }}})).unwrap()
}
/// Add one embedded PNG to the existing canonical GLB fixture. The normal importer creates the
/// Texture via Project's candidate graph; no test-only asset store or private session writes.
fn textured_glb() -> Vec<u8> {
    let source = include_bytes!("../../fixtures/two-material-cube.glb");
    let json_len = u32::from_le_bytes(source[12..16].try_into().unwrap()) as usize;
    let mut document: serde_json::Value =
        serde_json::from_slice(&source[20..20 + json_len]).unwrap();
    let bin_header = 20 + json_len;
    assert_eq!(&source[bin_header + 4..bin_header + 8], b"BIN\0");
    let bin_len =
        u32::from_le_bytes(source[bin_header..bin_header + 4].try_into().unwrap()) as usize;
    let mut bin = source[bin_header + 8..bin_header + 8 + bin_len].to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    // The source cube uses factor-only materials. Add canonical UV0 before attaching a texture;
    // the production importer correctly rejects a texture whose UV set is absent.
    let position = document["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize;
    let vertices = document["accessors"][position]["count"].as_u64().unwrap() as usize;
    let uv_offset = bin.len();
    for _ in 0..vertices {
        bin.extend_from_slice(&0f32.to_le_bytes());
        bin.extend_from_slice(&0f32.to_le_bytes());
    }
    let uv_view = document["bufferViews"].as_array().unwrap().len();
    document["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":uv_offset,"byteLength":vertices*8}));
    let uv_accessor = document["accessors"].as_array().unwrap().len();
    document["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView":uv_view,"componentType":5126,"count":vertices,"type":"VEC2"}));
    for mesh in document["meshes"].as_array_mut().unwrap() {
        for primitive in mesh["primitives"].as_array_mut().unwrap() {
            assert_eq!(
                primitive["attributes"]["POSITION"].as_u64().unwrap() as usize,
                position
            );
            primitive["attributes"]["TEXCOORD_0"] = json!(uv_accessor);
        }
    }
    let image = include_bytes!("../../fixtures/import-checker.png");
    let offset = bin.len();
    bin.extend_from_slice(image);
    let views = document["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":image.len()}));
    document["images"] = json!([{"bufferView":view,"mimeType":"image/png"}]);
    document["textures"] = json!([{"source":0}]);
    document["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":0});
    document["buffers"][0]["byteLength"] = json!(bin.len());
    let mut json = serde_json::to_vec(&document).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let length = 12 + 8 + json.len() + 8 + bin.len();
    let mut result = Vec::with_capacity(length);
    result.extend_from_slice(b"glTF");
    result.extend_from_slice(&2u32.to_le_bytes());
    result.extend_from_slice(&(length as u32).to_le_bytes());
    result.extend_from_slice(&(json.len() as u32).to_le_bytes());
    result.extend_from_slice(b"JSON");
    result.extend(json);
    result.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    result.extend_from_slice(b"BIN\0");
    result.extend(bin);
    result
}
fn fixture_with_effect(name: &str) -> (Fixture, db::AssetId) {
    let mut fixture = Fixture::new(name);
    let old_textures: std::collections::BTreeSet<_> = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .filter(|a| a.kind == db::AssetKind::Texture)
        .map(|a| a.id)
        .collect();
    let imported = fixture
        .app
        .project_controller
        .scene_import_glb(textured_glb(), "fx-dialog-source.glb".into());
    settle(&mut fixture.app, Some(imported));
    let catalog = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let texture = catalog
        .assets
        .values()
        .find(|a| a.kind == db::AssetKind::Texture && !old_textures.contains(&a.id))
        .expect("normal GLB import must produce a Texture");
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let imported = fixture.app.project_controller.import_effect_descriptor(
        project,
        ProjectEntryRef::Project { id: project },
        "DialogFlow.fx".into(),
        tiny_effect(),
        BTreeMap::from([(
            "test.image".into(),
            ImportAssetTarget::Existing(ImportAssetIdentity {
                asset: texture.id,
                revision: texture.current_revision,
            }),
        )]),
    );
    settle(&mut fixture.app, Some(imported));
    let catalog = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let effect = catalog
        .assets
        .values()
        .find(|a| a.kind == scene_editor::effect_asset_kind())
        .unwrap()
        .id;
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(selected));
    fixture.app.inspector_owner = InspectorOwner::Editor;
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &eui::UiInputFrame::default(), vec![]);
    (fixture, effect)
}

#[test]
fn document_scene_mixed_effect_never_saved_source_binds_and_drops() {
    use crate::{titlebar_toolbar::PrimaryAction, ui::blueprint_tests};
    let mut fixture = Fixture::new("UnsavedEffectBinding");
    let app = &mut fixture.app;
    let scene = app.project_controller.active_scene_asset().unwrap();
    let effect = blueprint_tests::create_asset(app, ProjectAssetTemplate::ParticleSystem);
    let open = |app: &mut CellEditor, asset: db::AssetId| {
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        });
        blueprint_tests::settle(app, None);
        assert_eq!(app.project_controller.active_document().unwrap().0, asset);
    };
    open(app, effect);
    for label in ["+ 烟火模拟", "+ 流体系统"] {
        let add = find(app.declarative.runtime().scene().root(), &|widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .is_some_and(|button| button.label() == label)
        })
        .unwrap_or_else(|| panic!("missing hierarchy command {label}"));
        assert!(app.handle_particle_workbench_action(&UiAction::new(add, UiActionKind::Activated)));
    }
    app.handle_particle_titlebar_action(PrimaryAction::ParticleApply)
        .unwrap();
    blueprint_tests::settle(app, None);
    open(app, scene);
    let selected = app.project_controller.select_scene_entity(fixture.first);
    settle(app, Some(selected));
    app.inspector_owner = InspectorOwner::Editor;
    app.refresh_scene_ui();
    queue_frame(app, &Default::default(), vec![]);
    let never_saved = |app: &CellEditor| {
        assert_eq!(
            app.project_controller
                .current_catalog_for_test()
                .unwrap()
                .assets[&effect]
                .current_revision,
            None
        );
    };
    never_saved(app);
    open_dialog(app);
    wait_definition(app, effect);
    let confirm = modal_button(app, "确认绑定");
    press(app, confirm);
    settle(app, None);
    assert!(!visible(app));
    let attached = bindings(app, fixture.first);
    assert_eq!(attached.len(), 1);
    assert_eq!(
        attached[0].effect,
        cell_3d::asset::AssetRef {
            asset: effect,
            revision: None
        }
    );
    never_saved(app);
    let target = app.project_controller.scene_drop_target_id().unwrap();
    let dropped = app.project_controller.scene_drop_resource(
        &target,
        ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: effect.to_string(),
        },
    );
    settle(app, Some(dropped));
    never_saved(app);
    let frames = scene_samples(app, 30.);
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|frame| !frame.particles.is_empty()
        && !frame.fire.is_empty()
        && frame.fluid.len() == 1));
}

#[test]
fn document_scene_mixed_effect_dialog_and_drop_in_scene_and_prefab() {
    use cell_3d::{
        asset::AssetData,
        document::{EffectTarget, PrefabDocument, SceneDocument},
        effects::ops::{self, SystemTemplate},
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectDomainAdapter, ProjectLifecycleCommands, ProjectLocator,
    };
    use scene_editor::{EffectAdapter, PrefabProjectAdapter, SceneProjectAdapter};

    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("MixedBinding.cell");
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("setup"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let mut ids = SystemIdGenerator;
    let main = ids.generate();
    let prefab = ids.generate();
    let effect = ids.generate();
    let mut scene = SceneDocument::new("Main");
    let host = scene.create_entity(&mut ids, None, "Direct").unwrap();
    scene
        .instantiate_prefab(&mut ids, None, prefab, "Instance")
        .unwrap();
    let definition = PrefabDocument::new(prefab, "Campfire");
    let adapter = EffectAdapter::new();
    let mut document = adapter
        .decode(&adapter.create_document(effect).unwrap())
        .unwrap();
    let AssetData::Effect(fx) = &mut document.data else {
        unreachable!()
    };
    ops::add_system(fx, SystemTemplate::FireSimulation).unwrap();
    ops::add_system(fx, SystemTemplate::FluidSystem).unwrap();
    let asset = |id, path: &str, kind, bytes| db::AssetImport {
        id,
        kind,
        path: db::AssetPath::new(path).unwrap(),
        display_name: path.into(),
        tags: Default::default(),
        message: "Scene and Prefab binding".into(),
        bytes,
    };
    let initial = ProjectDocumentInitialState {
        main: Some(main),
        assets: vec![
            asset(
                main,
                "Main.scene",
                db::AssetKind::Scene,
                SceneProjectAdapter::new().encode(&scene).unwrap(),
            ),
            asset(
                prefab,
                "Campfire.prefab",
                db::AssetKind::Prefab,
                PrefabProjectAdapter::new().encode(&definition).unwrap(),
            ),
            asset(
                effect,
                "Campfire.fx",
                scene_editor::effect_asset_kind(),
                document.encode().unwrap(),
            ),
        ],
    };
    drop(
        pollster::block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: "MixedBinding".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                initial,
            ),
        )
        .unwrap(),
    );
    let mut app = crate::ui::blueprint_tests::app(&temporary);
    let opened = app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(opened));

    for (owner, entity) in [(main, host), (prefab, definition.root)] {
        let opened = app.project_controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: owner.to_string(),
            },
        );
        settle(&mut app, Some(opened));
        let selected = app.project_controller.select_scene_entity(entity);
        settle(&mut app, Some(selected));
        app.inspector_owner = InspectorOwner::Editor;
        app.refresh_scene_ui();
        queue_frame(&mut app, &Default::default(), vec![]);
        for intensity in [2., 3.] {
            let before = app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .author_revision;
            open_dialog(&mut app);
            wait_definition(&mut app, effect);
            let action = text_action(&app, "强度 0…16", &intensity.to_string());
            queue_frame(&mut app, &Default::default(), vec![action]);
            assert_eq!(
                app.project_controller
                    .scene_snapshot()
                    .unwrap()
                    .author_revision,
                before
            );
            let confirm = modal_button(&app, "确认绑定");
            press(&mut app, confirm);
            settle(&mut app, None);
            assert!(!visible(&app));
            assert_eq!(
                app.project_controller
                    .scene_snapshot()
                    .unwrap()
                    .author_revision,
                before + 1
            );
            let values = bindings(&app, entity);
            assert_eq!(values.len(), 1);
            let binding = &values[0];
            assert_eq!(binding.effect.asset, effect);
            assert_eq!(binding.effect.revision, None);
            assert_eq!(binding.intensity, intensity);
            assert!(
                binding
                    .targets()
                    .all(|target| matches!(target, EffectTarget::PrefabLocal { .. })
                        == (owner == prefab))
            );
        }
        let target = app.project_controller.scene_drop_target_id().unwrap();
        let dropped = app.project_controller.scene_drop_resource(
            &target,
            ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: effect.to_string(),
            },
        );
        settle(&mut app, Some(dropped));
        let frames = scene_samples(&app, 30.);
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|frame| !frame.particles.is_empty()
            && !frame.fire.is_empty()
            && frame.fluid.len() == 1));
    }
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let mut fixture = Fixture {
        app,
        _temporary: temporary,
        first: host,
        second: host,
    };
    reopen(
        &mut fixture,
        "MixedBinding",
        ProjectAccessMode::Writable,
        main,
    );
    let frames = scene_samples(&fixture.app, 30.);
    assert_eq!(frames.len(), 4);
    assert!(frames.iter().all(|frame| !frame.particles.is_empty()
        && !frame.fire.is_empty()
        && frame.fluid.len() == 1));
}

#[test]
fn effect_resource_drop_creates_playable_scene_instance_in_one_command() {
    let (mut fixture, effect) = fixture_with_effect("EffectResourceDrop");
    fixture.app.refresh_scene_drop_target();
    let before = author_state(&fixture.app);
    let target = fixture
        .app
        .project_controller
        .scene_drop_target_id()
        .unwrap();
    let dropped = fixture.app.project_controller.scene_drop_resource(
        &target,
        ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: effect.to_string(),
        },
    );
    settle(&mut fixture.app, Some(dropped));
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    let (entity, binding) = snapshot
        .scene
        .components
        .values()
        .find_map(|component| match &component.kind {
            SceneComponentKind::Effect(binding) if binding.effect.asset == effect => {
                Some((component.entity, binding))
            }
            _ => None,
        })
        .expect("dropped Effect must create a typed scene component");
    assert_eq!(snapshot.scene.entities[&entity].name, "Binding Test Flow");
    assert_eq!(binding.anchors.len(), 1);
    assert!(binding.enabled);
    assert_one_accepted_edit(&before, &author_state(&fixture.app));
}

fn scene_samples(app: &CellEditor, ticks: f64) -> Vec<cell_3d::effects::EffectFrame> {
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    let mut effects = cell_player::scene::scene_effects::SceneEffects::default();
    effects
        .sample(
            snapshot,
            None,
            cell_3d::runtime::TimeSample::from_ticks(ticks, 0).unwrap(),
            true,
            true,
            None,
        )
        .unwrap();
    assert!(effects.warning.is_none(), "{:?}", effects.warning);
    effects
        .inputs()
        .into_iter()
        .map(|input| input.frame.clone())
        .collect()
}

#[test]
fn external_texture_effect_supports_author_but_declines_standalone_picture() {
    use crate::ui::blueprint_tests;
    let (mut fixture, effect) = fixture_with_effect("ExternalEffect");
    let app = &mut fixture.app;
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    let opened = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: effect.to_string(),
        },
    );
    blueprint_tests::settle(app, Some(opened));
    let doc = app.editor_documents.active_effect().unwrap();
    assert!(
        doc.particle_toolbar_state().ready,
        "{}",
        doc.particle_status_summary()
    );
    app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    blueprint_tests::settle(app, None);
    let ready = app.project_controller.ensure_spatial_ready_handler();
    blueprint_tests::settle(app, Some(ready));
    let entry = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|h| h.host_event == "effect.ready" && h.target.is_none())
        .unwrap()
        .entry;
    let selected = app.project_controller.blueprint_select_node(Some(entry));
    blueprint_tests::settle(app, Some(selected));
    app.try_current_graph().unwrap();
    blueprint_tests::wait_application_trial(app);
    blueprint_tests::advance_trial(app, 0.1);
    let denied = app.set_graph_trial_canvas_visible(false).unwrap_err();
    assert!(app.application_run_ui.graph_trial_canvas_visible());
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(live.effect_presentation.is_none());
        let message = live.effect_presentation_error.as_deref().unwrap();
        assert_eq!(denied, message);
        assert!(
            message.contains("未开启画面") && message.contains("只支持内置粒子资源"),
            "{message}"
        );
    }
    app.stop_application_run();
}

#[test]
fn two_builtin_effect_instances_remain_independent_after_delete_and_reopen() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectDomainAdapter, ProjectLifecycleCommands, ProjectLocator,
    };
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    // Seed an already-bound document through the lifecycle command. This isolates
    // playback and deletion from the availability of new placement in paged editing.
    let name = "IndependentEffects";
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join(format!("{name}.cell"));
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("setup"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let scene = SystemIdGenerator.generate();
    let effect: db::AssetId = SystemIdGenerator.generate();
    let adapter = scene_editor::SceneProjectAdapter::new();
    let mut bytes = adapter.create_document(scene).unwrap();
    for revision in 0..2 {
        let request = SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: scene_editor::scene_root_ref(scene),
            operation: "scene.effect_instantiate".parse().unwrap(),
            arguments: [
                (
                    "scene.effect_asset".parse().unwrap(),
                    SemanticValue::Text(effect.to_string()),
                ),
                (
                    "scene.effect_anchors".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Text("origin".into())]),
                ),
            ]
            .into_iter()
            .collect(),
            expected_revision: Some(revision),
            dry_run: false,
        };
        bytes = adapter
            .apply_action(scene, &bytes, revision, &request)
            .unwrap()
            .bytes;
    }
    let roots = adapter.decode(&bytes).unwrap().roots;
    let [first, second] = roots[..] else {
        panic!("two effects")
    };
    let initial = |id, kind, file: &str, bytes| db::AssetImport {
        id,
        kind,
        path: db::AssetPath::new(file).unwrap(),
        display_name: file.into(),
        tags: Default::default(),
        message: "dual Effect fixture".into(),
        bytes,
    };
    let initial = ProjectDocumentInitialState {
        main: Some(scene),
        assets: vec![
            initial(scene, db::AssetKind::Scene, "Empty.scene", bytes),
            initial(
                effect,
                scene_editor::effect_asset_kind(),
                "Particle.fx",
                scene_editor::EffectAdapter::new()
                    .create_document(effect)
                    .unwrap(),
            ),
        ],
    };
    drop(
        pollster::block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: name.into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                initial,
            ),
        )
        .unwrap(),
    );
    let mut app = crate::ui::blueprint_tests::app(&temporary);
    let opened = app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(opened));
    for entity in [first, second] {
        let effect_bindings = bindings(&app, entity);
        assert_eq!(effect_bindings.len(), 1);
        let binding = &effect_bindings[0];
        assert_eq!(binding.effect.asset, effect);
        assert!(binding.enabled);
        assert_eq!(binding.phase_offset_ticks, 0);
        assert!(matches!(
            binding.clock,
            cell_3d::document::EffectClockBinding::Scene { .. }
        ));
    }
    let selected = app.project_controller.select_scene_entity(second);
    settle(&mut app, Some(selected));
    let moved = app.project_controller.scene_set_translation([10., 0., 0.]);
    settle(&mut app, Some(moved));
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.effects.len(), 1);
    assert!(
        snapshot
            .effects
            .values()
            .next()
            .unwrap()
            .attachment
            .is_none()
    );
    let frames = scene_samples(&app, 30.);
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|frame| !frame.particles.is_empty()));
    let survivor = frames
        .into_iter()
        .max_by(|a, b| a.particles[0].position[0].total_cmp(&b.particles[0].position[0]))
        .unwrap();
    let other_binding = bindings(&app, second);
    let deleted = app.project_controller.scene_delete_entities(vec![first]);
    settle(&mut app, Some(deleted));
    let check = |app: &CellEditor| {
        assert!(
            !app.project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities
                .contains_key(&first)
        );
        assert_eq!(bindings(app, second), other_binding);
        assert_eq!(scene_samples(app, 30.), vec![survivor.clone()]);
        let later = scene_samples(app, 60.);
        assert_eq!(later.len(), 1);
        assert!(!later[0].particles.is_empty());
        assert_ne!(later[0].particles, survivor.particles);
    };
    check(&app);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let mut fixture = Fixture {
        app,
        _temporary: temporary,
        first: second,
        second: first,
    };
    reopen(&mut fixture, name, ProjectAccessMode::Writable, scene);
    check(&fixture.app);
}
fn edit_draft(app: &mut CellEditor) {
    let actions = vec![
        text_action(app, "强度 0…16", "2.5"),
        text_action(app, "种子（空 = 使用文件种子）", "77"),
        text_action(app, "相位偏移 ticks（120 = 1 秒）", "4"),
        text_action(app, "  偏移 X", "1.25"),
        enabled_action(app, false),
    ];
    queue_frame(app, &eui::UiInputFrame::default(), actions);
}
fn reopen(fixture: &mut Fixture, name: &str, access: ProjectAccessMode, scene: db::AssetId) {
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let opened = fixture
        .app
        .project_controller
        .open_project_path_with_access(
            &fixture._temporary.path().join(format!("{name}.cell")),
            "FX Dialog Reopen",
            access,
        );
    settle(&mut fixture.app, Some(opened));
    let opened = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut fixture.app, Some(opened));
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(selected));
    fixture.app.inspector_owner = InspectorOwner::Editor;
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &eui::UiInputFrame::default(), vec![]);
}

#[test]
fn effect_modal_is_global_and_real_scene_creation_and_open_do_not_panic() {
    // This constructor is the exact path skipped by the earlier clock-only fixture. A Modal
    // mistakenly inserted into a Stretch/ExactSlot ViewportTool fails before this line returns.
    let mut fixture = Fixture::new("effect-modal-global-layout");
    let modal = modal_id(&fixture.app);
    let root = fixture
        .app
        .declarative
        .output()
        .id("application-layers")
        .unwrap();
    fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(root, |w| {
            let host = w
                .as_any()
                .downcast_ref::<eui::widgets::ApplicationLayerHost>()
                .unwrap();
            assert!(host.global_overlays().iter().any(|w| w.id() == modal));
            assert!(
                find(host.content(), &|w| w.id() == modal).is_none(),
                "Modal must never become a Scene tool child"
            );
        })
        .unwrap();
    assert!(!visible(&fixture.app));
    let before = author_state(&fixture.app);
    open_dialog(&mut fixture.app);
    assert!(
        !is_enabled(&fixture.app, modal_button(&fixture.app, "确认绑定")),
        "no Effect resource means no writable draft"
    );
    let bounds = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(modal, |w| {
            w.as_any()
                .downcast_ref::<eui::Modal>()
                .unwrap()
                .content_bounds()
        })
        .unwrap();
    assert!(
        bounds.width() > 300. && bounds.height() > 300.,
        "the real Modal must be arranged, not merely registered"
    );
    assert!(
        bounds.min.x >= 0.
            && bounds.min.y >= 0.
            && bounds.max.x <= SIZE.x
            && bounds.max.y <= SIZE.y
    );
    assert!(
        !fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(modal, |widget| find(widget, &|child| child
                .as_any()
                .is::<eui::Checkbox>(
            ))
            .is_some())
            .unwrap(),
        "a project without an Effect draft has no edit-only form rows"
    );
    let cancel = modal_button(&fixture.app, "取消");
    fixture.app.set_theme(eui::Theme::light()).unwrap();
    assert_eq!(modal_button(&fixture.app, "取消"), cancel);
    assert_eq!(author_state(&fixture.app), before);
    press(&mut fixture.app, cancel);
    assert!(!visible(&fixture.app));
    assert_eq!(author_state(&fixture.app), before);
}
#[test]
fn effect_binding_numbers_and_checkbox_are_draft_and_cancel_is_zero_commands() {
    let (mut fixture, effect) = fixture_with_effect("effect-binding-draft-cancel");
    let before = author_state(&fixture.app);
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    let seed = input(&fixture.app, "种子（空 = 使用文件种子）");
    fixture.app.set_theme(eui::Theme::light()).unwrap();
    assert_eq!(input(&fixture.app, "种子（空 = 使用文件种子）"), seed);
    fixture.app.set_theme(eui::Theme::dark()).unwrap();
    edit_draft(&mut fixture.app);
    assert_eq!(
        author_state(&fixture.app),
        before,
        "reader and draft input cannot write Scene, revision or history"
    );
    assert!(bindings(&fixture.app, fixture.first).is_empty());
    let cancel = modal_button(&fixture.app, "取消");
    press(&mut fixture.app, cancel);
    assert!(!visible(&fixture.app));
    assert_eq!(author_state(&fixture.app), before);
}

#[test]
fn choosing_current_effect_clock_keeps_dynamic_and_fixed_edit_widgets() {
    let (mut fixture, effect) = fixture_with_effect("effect-clock-retained-rows");
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    let before = author_state(&fixture.app);
    let seed = input(&fixture.app, "种子（空 = 使用文件种子）");
    let offset = input(&fixture.app, "  偏移 X");
    let clock = control(&fixture.app, modal_id(&fixture.app), |widget| {
        widget
            .as_any()
            .downcast_ref::<eui::Select>()
            .is_some_and(|select| {
                select
                    .options()
                    .iter()
                    .any(|option| option.label() == "场景自由时间")
            })
    });
    queue_frame(
        &mut fixture.app,
        &eui::UiInputFrame::default(),
        vec![
            UiAction::new(clock, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("0".into())),
                },
            ),
        ],
    );
    assert_eq!(input(&fixture.app, "种子（空 = 使用文件种子）"), seed);
    assert_eq!(input(&fixture.app, "  偏移 X"), offset);
    assert_eq!(author_state(&fixture.app), before);
}

#[test]
#[ignore = "renders actual Effect binding dialog through Metal to /tmp"]
fn capture_effect_binding_dialog_gpu() {
    let (mut fixture, effect) = fixture_with_effect("effect-dialog-visual");
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    super::super::visual_regression::capture_effect_dialog_gpu(
        &mut fixture.app,
        "/tmp/cell-effect-binding-dialog",
    );
    let inner = control(&fixture.app, modal_id(&fixture.app), |widget| {
        widget
            .as_any()
            .downcast_ref::<eui::widgets::ScrollView>()
            .is_some_and(|scroll| scroll.bounds().height() < 550.)
    });
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(inner, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0., 350.));
        });
    queue_frame(&mut fixture.app, &eui::UiInputFrame::default(), vec![]);
    super::super::visual_regression::capture_effect_dialog_gpu(
        &mut fixture.app,
        "/tmp/cell-effect-binding-dialog-scroll",
    );
}
#[test]
fn effect_binding_confirm_is_one_transaction_and_saved_binding_reopens_exactly() {
    let name = "effect-binding-confirm-reopen";
    let (mut fixture, effect) = fixture_with_effect(name);
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    let before = author_state(&fixture.app);
    edit_draft(&mut fixture.app);
    let confirm = modal_button(&fixture.app, "确认绑定");
    press(&mut fixture.app, confirm);
    settle(&mut fixture.app, None);
    assert!(!visible(&fixture.app));
    let after = author_state(&fixture.app);
    assert_one_accepted_edit(&before, &after);
    let effect = bindings(&fixture.app, fixture.first);
    assert_eq!(effect.len(), 1);
    let effect = effect[0].clone();
    assert!(!effect.enabled);
    assert_eq!(effect.intensity, 2.5);
    assert_eq!(effect.seed_override, Some(77));
    assert_eq!(effect.phase_offset_ticks, 4);
    let anchor = &effect.anchors[&cell_3d::asset::LocalId::new("root").unwrap()];
    assert_eq!(anchor.offset.translation, [1.25, 0.5, 0.75]);
    assert_eq!(anchor.offset.rotation, [0., 0., 0.6, 0.8]);
    assert_eq!(anchor.offset.scale, [2., 3., 4.]);
    assert!(bindings(&fixture.app, fixture.second).is_empty());
    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    reopen(&mut fixture, name, ProjectAccessMode::Writable, scene);
    assert_eq!(bindings(&fixture.app, fixture.first), vec![effect]);
}

#[test]
fn effect_binding_shared_clip_switch_retires_old_fields_and_saves_visible_mapping() {
    let name = "effect-binding-shared-clip";
    let (mut fixture, effect) = fixture_with_effect(name);
    let before_assets = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .keys()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    let imported = fixture.app.project_controller.scene_import_glb(
        crate::model_preview_fixtures::animated_fixture(),
        "shared-clock.glb".into(),
    );
    settle(&mut fixture.app, Some(imported));
    let prefab = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Prefab && !before_assets.contains(&asset.id))
        .unwrap()
        .id;
    for _ in 0..2 {
        fixture.app.refresh_scene_drop_target();
        let target = fixture
            .app
            .project_controller
            .scene_drop_target_id()
            .unwrap();
        let drop = fixture.app.project_controller.scene_drop_resource(
            &target,
            ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: prefab.to_string(),
            },
        );
        settle(&mut fixture.app, Some(drop));
    }
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(selected));
    // This test observes the complete author envelope through many real input
    // frames. Publish the imported/drop setup first: background autosave may
    // otherwise publish those earlier edits inside this confirmation window.
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    let (project, source, _, _) = fixture.app.project_controller.recovery_ui_source().unwrap();
    let cursor = source.edit_cursor().unwrap();
    assert!(source.session_is_fully_published(project, cursor).unwrap());
    drop(source);
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    let before = author_state(&fixture.app);
    let clock = control(&fixture.app, modal_id(&fixture.app), |widget| {
        widget
            .as_any()
            .downcast_ref::<eui::Select>()
            .is_some_and(|select| {
                select
                    .options()
                    .iter()
                    .any(|option| option.label() == "场景自由时间")
            })
    });
    assert_eq!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(clock, |widget| widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .options()
                .len()),
        Some(3)
    );
    let choose = |app: &mut CellEditor, index: usize| {
        queue_frame(
            app,
            &Default::default(),
            vec![
                UiAction::new(clock, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::Text(index.to_string())),
                    },
                ),
            ],
        );
    };
    let edit = |app: &mut CellEditor, name: &str, value: &str| {
        let id = input(app, name);
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text(value);
            });
        queue_frame(
            app,
            &Default::default(),
            vec![
                UiAction::new(id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(value.into())),
            ],
        );
        id
    };
    choose(&mut fixture.app, 1);
    let anchor = input(&fixture.app, "  偏移 X");
    let old_start = edit(&mut fixture.app, "  起点 ticks", "0");
    edit(&mut fixture.app, "  终点 ticks", "100");
    choose(&mut fixture.app, 2);
    let new_start = input(&fixture.app, "  起点 ticks");
    assert_ne!(
        old_start, new_start,
        "a different Animator is a different edit target"
    );
    assert_eq!(input(&fixture.app, "  偏移 X"), anchor);
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(new_start, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .is_empty())
            .unwrap()
    );
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(old_start, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("99".into())),
        ],
    );
    let confirm = modal_button(&fixture.app, "确认绑定");
    press(&mut fixture.app, confirm);
    assert!(visible(&fixture.app));
    assert_eq!(author_state(&fixture.app), before);
    edit(&mut fixture.app, "  起点 ticks", "20");
    edit(&mut fixture.app, "  终点 ticks", "120");
    press(&mut fixture.app, confirm);
    settle(&mut fixture.app, None);
    assert!(!visible(&fixture.app));
    let binding = bindings(&fixture.app, fixture.first).pop().unwrap();
    assert_eq!(binding.clip_phase_maps.len(), 1);
    assert_eq!(binding.clip_phase_maps[0].phase_start_tick, 20);
    assert_eq!(binding.clip_phase_maps[0].phase_end_tick, 120);
    assert_one_accepted_edit(&before, &author_state(&fixture.app));
    assert!(
        !fixture
            .app
            .editor_documents
            .effect_author_interaction_active(),
        "confirmation retires the form; the existing quiet interval schedules later autosave"
    );
    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    reopen(&mut fixture, name, ProjectAccessMode::Writable, scene);
    assert_eq!(bindings(&fixture.app, fixture.first), vec![binding]);
}
#[test]
fn effect_binding_stale_selection_and_changed_permissions_reject_confirmation() {
    let name = "effect-binding-stale-readonly";
    let (mut fixture, effect) = fixture_with_effect(name);
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    edit_draft(&mut fixture.app);
    let confirm = modal_button(&fixture.app, "确认绑定");
    let before = author_state(&fixture.app);
    let changed = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.second);
    settle(&mut fixture.app, Some(changed));
    press(&mut fixture.app, confirm);
    assert!(visible(&fixture.app));
    assert_eq!(author_state(&fixture.app), before);
    assert!(!is_enabled(&fixture.app, confirm));
    let back = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(back));
    press(&mut fixture.app, confirm);
    assert_eq!(
        author_state(&fixture.app),
        before,
        "returning to the former entity must not revive a stale draft"
    );
    let cancel = modal_button(&fixture.app, "取消");
    press(&mut fixture.app, cancel);
    // The permission test reopens the complete imported fixture. A Scene-only
    // save deliberately leaves other author roots unpublished and still owned.
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    open_dialog(&mut fixture.app);
    wait_definition(&mut fixture.app, effect);
    edit_draft(&mut fixture.app);
    let old_confirm = modal_button(&fixture.app, "确认绑定");
    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let (project, source, _, _) = fixture.app.project_controller.recovery_ui_source().unwrap();
    let cursor = source.edit_cursor().unwrap();
    eprintln!(
        "effect readonly boundary: cursor={cursor:?} fully_published={:?} publication={} source_refs={}",
        source.session_is_fully_published(project, cursor),
        fixture.app.project_controller.has_pending_publication(),
        std::sync::Arc::strong_count(&source),
    );
    assert!(source.session_is_fully_published(project, cursor).unwrap());
    drop(source);
    reopen(&mut fixture, name, ProjectAccessMode::ReadOnly, scene);
    let readonly = author_state(&fixture.app);
    assert!(!fixture.app.project_controller.has_project_write_access());
    press(&mut fixture.app, old_confirm);
    assert_eq!(author_state(&fixture.app), readonly);
    assert!(bindings(&fixture.app, fixture.first).is_empty());
}
