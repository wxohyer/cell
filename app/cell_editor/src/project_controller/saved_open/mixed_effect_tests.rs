use super::*;
use cell_3d::{
    asset::{AssetData, AssetRef, LocalId},
    document::*,
    effects::ops::{self, SystemTemplate},
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectDocumentInitialState, ProjectDomainAdapter, ProjectLifecycleCommands,
    ProjectStoreProvider,
};
use db::{AssetImport, AssetPath};
use scene_editor::{
    EffectAdapter, PrefabProjectAdapter, SceneProjectAdapter, SceneSourceProvenance,
};

/// Create a small project with one floating Effect used both directly and
/// through a Prefab. The shared dependency must resolve to one version.
fn initial_state() -> ProjectDocumentInitialState {
    let mut ids = SystemIdGenerator;
    let main = ids.generate();
    let prefab_id = ids.generate();
    let effect_id = ids.generate();
    let adapter = EffectAdapter::new();
    let mut document = adapter
        .decode(&adapter.create_document(effect_id).unwrap())
        .unwrap();
    let AssetData::Effect(definition) = &mut document.data else {
        unreachable!()
    };
    ops::add_system(definition, SystemTemplate::FireSimulation).unwrap();
    let binding = |target| {
        SceneComponentKind::Effect(EffectComponent {
            effect: AssetRef {
                asset: effect_id,
                revision: None,
            },
            enabled: true,
            seed_override: None,
            tint: [1.; 4],
            intensity: 1.,
            anchors: BTreeMap::from([(
                definition.anchors[0].id.clone(),
                EffectAnchorBinding {
                    target,
                    offset: Default::default(),
                },
            )]),
            clock: EffectClockBinding::Scene {
                group: LocalId::new("scene").unwrap(),
            },
            clip_phase_maps: vec![],
            phase_offset_ticks: 0,
        })
    };
    let mut prefab = PrefabDocument::new(prefab_id, "Campfire");
    let root = prefab.root;
    let component = prefab.scene.entities[&root].components[0];
    prefab
        .scene
        .add_component(
            &mut ids,
            root,
            binding(EffectTarget::PrefabLocal {
                entity: root,
                component,
                model_node: None,
            }),
        )
        .unwrap();
    let mut scene = SceneDocument::new("Main");
    let entity = scene.create_entity(&mut ids, None, "Direct").unwrap();
    let component = scene.entities[&entity].components[0];
    scene
        .add_component(
            &mut ids,
            entity,
            binding(EffectTarget::Scene {
                scene: main,
                entity,
                component,
                instance_path: vec![],
                model_node: None,
            }),
        )
        .unwrap();
    scene
        .instantiate_prefab(&mut ids, None, prefab_id, "Instance")
        .unwrap();
    let asset = |id, path: &str, kind, bytes| AssetImport {
        id,
        kind,
        path: AssetPath::new(path).unwrap(),
        display_name: path.into(),
        tags: Default::default(),
        message: "Mixed Effect regression".into(),
        bytes,
    };
    ProjectDocumentInitialState {
        main: Some(main),
        assets: vec![
            asset(
                main,
                "Main.scene",
                AssetKind::Scene,
                SceneProjectAdapter::new().encode(&scene).unwrap(),
            ),
            asset(
                prefab_id,
                "Campfire.prefab",
                AssetKind::Prefab,
                PrefabProjectAdapter::new().encode(&prefab).unwrap(),
            ),
            asset(
                effect_id,
                "Campfire.fx",
                scene_editor::effect_asset_kind(),
                document.encode().unwrap(),
            ),
        ],
    }
}

fn assert_mixed(scene: &SceneResourceSnapshot, count: usize, published: bool) {
    assert_eq!(scene.effects.len(), 1);
    let (version, definition) = scene.effects.first_key_value().unwrap();
    assert!(definition.fire_count() > 0 && definition.emitter_count() > 0);
    let instances = scene.effect_instances().unwrap();
    assert_eq!(instances.len(), count);
    assert!(instances.iter().all(|instance| instance.effect == *version));
    let source = scene.resource_provenance(*version).unwrap();
    assert_eq!(
        matches!(source, SceneSourceProvenance::Published { .. }),
        published
    );
}

fn wait_for_scene(controller: &mut ProjectController, id: AssetId) -> Arc<SceneResourceSnapshot> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{}", result.status);
        }
        if let Ok(scene) = controller.scene_execution_source()
            && scene.scene_asset == id
            && !controller.document_directory.needs_poll()
        {
            return scene;
        }
        assert!(Instant::now() < deadline, "{}", controller.scene_status());
        std::thread::yield_now();
    }
}

#[test]
fn document_scene_mixed_effect_previews_and_run() {
    let temp = tempfile::tempdir().unwrap();
    let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
        temp.path().join("state"),
    ));
    crate::session_api::configure_product_provider(provider.as_ref()).unwrap();
    let path = if let Some(root) = std::env::var_os("CELL_SCENE_FIRE_PROJECT_FIXTURE") {
        std::path::PathBuf::from(root).join("Scene Fire.cell")
    } else {
        let path = temp.path().join("Mixed.cell");
        let request = ProjectCreateRequest {
            name: "Mixed Effect".into(),
            locator: Some(ProjectLocator::DesktopPath(path.clone())),
        };
        drop(
            pollster::block_on(
                ProjectLifecycleCommands::trusted_local(provider.as_ref())
                    .create_document_project(request, initial_state()),
            )
            .unwrap(),
        );
        path
    };
    let documents = pollster::block_on(provider.open_document_project(
        ProjectLocator::DesktopPath(path.clone()),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let preview = pollster::block_on(NativeOpen::document_preview(&documents, 1, Instant::now()))
        .map_err(|error| match error {
            ProjectTaskFailure::Session(cause) => cause.to_string(),
            ProjectTaskFailure::Store(cause) => cause.to_string(),
            ProjectTaskFailure::Internal(message) => message,
        })
        .unwrap();
    assert!(preview.proof.valid());
    let SavedOpenDocument::Scene(snapshot) = &preview.document else {
        panic!("Scene expected")
    };
    assert_mixed(snapshot, 2, true);
    let saved_effect = *snapshot.effects.keys().next().unwrap();
    let project = preview.project;
    let main = preview.asset;
    let prefab = *snapshot.resources.prefabs.keys().next().unwrap();
    assert!(documents.current_open_document(main).is_err());
    drop(preview);
    drop(documents);

    let open = NativeOpen::new(provider, &path, ProjectAccessMode::ReadOnly, "Open");
    let mut controller = ProjectController::new();
    controller.open_preview_generation = 1;
    let result = controller.apply_task_event(pollster::block_on(open.start(1, Instant::now())));
    assert!(result.error_code.is_none(), "{}", result.status);
    let scene = wait_for_scene(&mut controller, main);
    assert_mixed(&scene, 2, false);
    let session = controller.session.as_ref().unwrap().clone();
    let input = pollster::block_on(crate::run_input::resolve_asset(
        session.as_ref(),
        main,
        scene.project_revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        OperationContext::default(),
    ))
    .unwrap();
    let prepared = pollster::block_on(crate::frozen_scene_input::prepare_scene(
        &input,
        session.as_ref(),
        input.root,
        OperationContext::default(),
    ))
    .unwrap();
    assert_mixed(&prepared.source, 2, false);
    assert_eq!(
        prepared.source.effects.keys().next(),
        scene.effects.keys().next()
    );

    let author_effect = *scene.effects.keys().next().unwrap();
    assert_ne!(saved_effect, author_effect);
    for (revision, expected) in [
        (Some(saved_effect.revision), saved_effect),
        (None, author_effect),
    ] {
        let reference = AssetRef {
            asset: saved_effect.asset,
            revision,
        };
        controller.request_binding_preview(reference);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            controller.poll_async();
            assert_eq!(controller.model_preview_error(reference.asset), None);
            if let Some(preview) = controller.binding_preview_data(reference) {
                assert_eq!(preview.root, expected);
                break;
            }
            assert!(Instant::now() < deadline, "Effect preview stalled");
            std::thread::yield_now();
        }
    }

    controller.request_model_preview(prefab);
    let deadline = Instant::now() + Duration::from_secs(10);
    let preview = loop {
        controller.poll_async();
        assert_eq!(controller.model_preview_error(prefab), None);
        if let Some(data) = controller.model_preview_data(prefab) {
            break data;
        }
        assert!(Instant::now() < deadline, "Prefab preview stalled");
        std::thread::yield_now();
    };
    let ModelPreviewData::Prefab(saved) = preview.as_ref() else {
        panic!("Prefab expected")
    };
    assert_mixed(saved, 1, true);
    controller.clear_model_preview();
    let opened = controller.open_document(project, prefab);
    assert!(opened.error_code.is_none(), "{}", opened.status);
    assert_mixed(&wait_for_scene(&mut controller, prefab), 1, false);
    assert!(!session.document_session().unwrap().state().unwrap().dirty);
}
