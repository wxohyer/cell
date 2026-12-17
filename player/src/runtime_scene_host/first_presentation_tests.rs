//! 运行时场景宿主首帧呈现与静态预制体可见性单元测试。

use super::*;
use crate::prepared::{PlayerResourceDirectory, RunEntryKind};
use cell_3d::projection::{Versioned, project_static_scene};
use cell_resources::scene::SceneSourceIdentity;

#[test]
fn mounted_static_prefab_is_visible_before_first_tick_and_zero_time_preserves_presentation_gate()
 {
    let fixture = crate::scene::test_support::fixture(true, true);
    let animator = ProjectedComponentId::Author(fixture.animator.unwrap());
    let mut source = fixture.snapshot;
    let renderer = source
        .scene
        .components
        .values()
        .find_map(|component| {
            matches!(component.kind, SceneComponentKind::MeshRenderer { .. })
                .then_some(component.kind.clone())
        })
        .unwrap();
    let prefab_version = ResourceVersion {
        asset: SystemIdGenerator.generate(),
        revision: SystemIdGenerator.generate(),
    };
    let mut prefab = PrefabDocument::new(prefab_version.asset, "Static model");
    prefab
        .scene
        .add_component(&mut SystemIdGenerator, prefab.root, renderer)
        .unwrap();
    let prefab_hash = db::BlobId::for_bytes(&serde_json::to_vec(&prefab).unwrap());
    source
        .scene
        .instantiate_prefab(
            &mut SystemIdGenerator,
            None,
            prefab_version.asset,
            "Static instance",
        )
        .unwrap();
    source.resources.prefabs.insert(
        prefab_version.asset,
        Arc::new(Versioned {
            version: prefab_version,
            document: prefab,
        }),
    );
    source
        .current_versions
        .insert(prefab_version.asset, prefab_version);
    source.projection = project_static_scene(
        &source.scene,
        &source.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    assert_eq!(source.projection.draws.len(), 2);
    let root_hash = db::BlobId::for_bytes(&serde_json::to_vec(&source.scene).unwrap());
    source.source_identity = Some(SceneSourceIdentity {
        root: None,
        content_hash: root_hash,
        source_stamp: root_hash,
    });
    let root = FrozenAssetKey {
        asset: source.scene_asset,
        pinned: None,
    };
    let prefab_key = FrozenAssetKey {
        asset: prefab_version.asset,
        pinned: Some(prefab_version.revision),
    };
    let root_ref = FrozenResourceRef {
        project: source.project.into_raw(),
        resource: root.asset.into_raw(),
        kind: ResourceKind::Scene,
        version: blueprint::ResourceVersion::Published {
            revision: SystemIdGenerator
                .generate::<db::AssetRevisionId>()
                .into_raw(),
        },
    };
    let prefab_ref = FrozenResourceRef {
        project: source.project.into_raw(),
        resource: prefab_key.asset.into_raw(),
        kind: ResourceKind::Prefab,
        version: blueprint::ResourceVersion::Published {
            revision: prefab_version.revision.into_raw(),
        },
    };
    let prepared = Arc::new(PreparedSceneRuntimeInput {
        key: root,
        source: Arc::new(source),
        versions: BTreeMap::from([(prefab_version, prefab_key)]),
    });
    let input = Arc::new(PreparedRunInput {
        published_content_id: None,
        installation: None,
        library_catalog: Arc::default(),
        function_libraries: Arc::default(),
        sync_functions: Arc::default(),
        frozen: Arc::new(PlayerResourceDirectory {
            project: prepared.source.project,
            root,
            assets: BTreeMap::from([
                (
                    root,
                    FrozenRunAsset {
                        key: root,
                        path: db::AssetPath::new("Main.scene").unwrap(),
                        kind: db::AssetKind::Scene,
                        fingerprint: root_hash,
                        source: Some(root_ref),
                        logical_bytes: 0,
                        audio: None,
                    },
                ),
                (
                    prefab_key,
                    FrozenRunAsset {
                        key: prefab_key,
                        path: db::AssetPath::new("Static.prefab").unwrap(),
                        kind: db::AssetKind::Prefab,
                        fingerprint: prefab_hash,
                        source: Some(prefab_ref),
                        logical_bytes: 0,
                        audio: None,
                    },
                ),
            ]),
            floating: BTreeMap::new(),
        }),
        entry: RunEntryKind::Scene,
        entry_policy: RuntimeEntryPolicy::ProjectMain,
        programs: BTreeMap::new(),
        binding_plans: BTreeMap::new(),
        resources: vec![root_ref, prefab_ref],
        library_types: Vec::new(),
        scenes: BTreeMap::from([(root, prepared.clone())]),
        effects: BTreeMap::new(),
        ui_documents: BTreeMap::new(),
        constructor_overrides: BTreeMap::new(),
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: None,
        resource_retention: Vec::new(),
    });
    let mut host = RuntimeSceneHost::new(input.clone());
    host.gate_effect_presentation = true;
    host.supply_snapshot(prepared.as_ref().clone()).unwrap();
    let mut run = crate::ApplicationRun::start(input.clone(), &mut host).unwrap();
    let owner = run.root_owner();
    let plans = host.static_child_plans(owner).unwrap();
    assert_eq!(plans.len(), 1);
    let child = run
        .session_mut()
        .create_owner(OwnerKind::Prefab, Some(owner))
        .unwrap();
    host.stage_static_child(child, owner, plans[0].clone())
        .unwrap();
    crate::application::prepare_runtime_instance(
        input.as_ref(),
        prefab_key,
        run.session_mut(),
        &mut host,
        child,
    )
    .unwrap();
    run.session_mut().mount_owner(child, &mut host).unwrap();
    host.children_ready(owner).unwrap();
    assert!(
        host.records[&child].state.is_none(),
        "Static child borrows parent expanded state"
    );
    assert_eq!(host.active_scene(), Some(owner));
    let before = {
        let render = host.render_source(owner).unwrap();
        assert_eq!(render.waiting_animators(), 1);
        let snapshot = render
            .render_snapshot()
            .expect("First frame exists before ordinary tick");
        assert_eq!(snapshot.projection.draws.len(), 2);
        assert!(snapshot.projection.bounds.is_some());
        assert!(
            snapshot
                .projection
                .entities
                .iter()
                .any(|entity| matches!(entity.id, ProjectedEntityId::Prefab { .. }))
        );
        snapshot.projection.clone()
    };
    let epoch = host.render_epoch;
    let sample = host.state(owner).unwrap().sample();
    assert!(!host.advance(run.session(), 0.).unwrap());
    assert_eq!(host.render_epoch, epoch);
    assert_eq!(host.state(owner).unwrap().sample(), sample);
    assert_eq!(
        host.render_source(owner)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection,
        &before
    );
    run.pause().unwrap();
    assert!(!host.advance(run.session(), 0.).unwrap());
    assert!(!host.state(owner).unwrap().is_playing());
    run.resume().unwrap();
    assert!(!host.advance(run.session(), 0.).unwrap());
    assert!(
        !host.state(owner).unwrap().is_playing(),
        "Zero-time service turn does not publish resume candidate"
    );
    assert_eq!(
        host.render_source(owner)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection,
        &before
    );
    assert!(host.advance(run.session(), 0.25).unwrap());
    assert_eq!(
        host.state(owner)
            .unwrap()
            .animator(animator)
            .unwrap()
            .sample()
            .seconds,
        0.
    );
    let receipt = {
        let render = host.render_source(owner).unwrap();
        assert_eq!(render.waiting_animators(), 1);
        assert_eq!(render.render_snapshot().unwrap().projection.draws.len(), 2);
        render.presentation_receipt()
    };
    host.effects_presented(receipt);
    assert_eq!(host.render_source(owner).unwrap().waiting_animators(), 0);
    assert!(host.advance(run.session(), 0.25).unwrap());
    assert!(
        host.state(owner)
            .unwrap()
            .animator(animator)
            .unwrap()
            .sample()
            .seconds
            > 0.
    );
    assert_eq!(
        host.render_source(owner)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection
            .draws
            .len(),
        2
    );
    run.stop(&mut host);
    assert!(host.active_scene().is_none());
}
