//! Opt-in acceptance data created through the application's normal project provider.
//! The caller chooses a new project location/name; existing projects are never opened here.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use cell_id::SystemIdGenerator;
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    ProjectCommand, ProjectDomainAdapter, ProjectEntryRef, ProjectSessionHandle,
    ProjectStoreProvider,
};
use cell_project::{
    ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest, ProjectRevision,
    ProjectSessionPort,
};
use cell_storage::OperationContext;
use db::AssetId;
#[cfg(not(target_arch = "wasm32"))]
use db::{AssetKind, AssetPath};
#[cfg(not(target_arch = "wasm32"))]
use scene_editor::{
    ImportRecordAdapter, PrefabProjectAdapter, SceneProjectAdapter, SceneSnapshotLimits,
    ThreeDResourceAdapter, created_scene_entity, import_self_contained_glb,
};
use scene_editor::{SceneEditRequest, SceneEditTarget, SceneResourceSnapshot, prepare_scene_edit};

// Locally generated cube: 24 flat-normal vertices, two materials and two index ranges.
// The 1,944-byte GLB has one embedded BIN chunk and no external dependencies.
pub(crate) const CUBE_GLB: &[u8] = include_bytes!("../fixtures/two-material-cube.glb");
pub(crate) const CUBE_INSTANCES: [(&str, f64); 2] = [("Cube Left", -1.7), ("Cube Right", 1.7)];

#[cfg(not(target_arch = "wasm32"))]
pub struct DemoScene {
    pub session: ProjectSessionHandle,
    pub scene: AssetId,
}

/// Explicit opt-in startup input, compiled out of ordinary application builds.
pub fn startup_request() -> Option<ProjectCreateRequest> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::PathBuf::from(std::env::var_os("CELL_SCENE_DEMO_PATH")?);
        if path.as_os_str().is_empty() {
            return None;
        }
        Some(ProjectCreateRequest {
            name: "Cell Scene Demo".into(),
            locator: Some(cell_project::ProjectLocator::DesktopPath(path)),
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let search = web_sys::window()?.location().search().ok()?;
        let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
        if params.get("cell-scene-demo").as_deref() != Some("create") {
            return None;
        }
        Some(ProjectCreateRequest {
            name: format!("Cell Scene Demo {}", js_sys::Date::now() as u64),
            locator: None,
        })
    }
}

/// Create a new saved Scene with two instances of one imported two-material cube.
///
/// This never lists, opens, overwrites or deletes an existing project. The provider's create
/// operation rejects occupied desktop locations. If a later step fails, its newly created
/// project remains available for inspection; this helper does not perform destructive cleanup.
#[cfg(not(target_arch = "wasm32"))]
pub async fn create_demo(
    provider: &dyn ProjectStoreProvider,
    request: ProjectCreateRequest,
) -> Result<DemoScene, String> {
    let session = cell_project::ProjectLifecycleCommands::trusted_local(provider)
        .execute(cell_project::ProjectLifecycleRequest::create(request))
        .await
        .into_session()
        .map_err(|error| error.to_string())?;
    let port = session.as_ref();
    for adapter in [
        Arc::new(SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(PrefabProjectAdapter::new()),
        Arc::new(ThreeDResourceAdapter::new()),
        Arc::new(ImportRecordAdapter::new()),
    ] {
        port.register_domain_adapter(adapter)
            .map_err(|error| error.to_string())?;
    }

    let project = port.manifest().project_id;
    applied(
        port.execute_command(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
            "Create demo Scene".into(),
        )
        .await
        .map_err(|error| error.to_string())?,
    )?;
    let scene = port
        .current_catalog()
        .map_err(|error| error.to_string())?
        .asset_by_path(&AssetPath::new("Main.scene").map_err(|error| error.to_string())?)
        .ok_or("Demo Scene was not published")?
        .id;
    let mut ids = SystemIdGenerator;
    let imported = import_self_contained_glb(
        port,
        project,
        revision(port)?,
        CUBE_GLB,
        "two-material-cube.glb",
        &mut ids,
        OperationContext::default(),
    )
    .await
    .map_err(|error| error.to_string())?;

    let mut instances = Vec::with_capacity(2);
    for (name, x) in CUBE_INSTANCES {
        let result = edit(
            port,
            scene,
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: imported.prefab,
                name: name.into(),
            },
            &mut ids,
        )
        .await?;
        let entity = created_scene_entity(&result, scene)
            .ok_or("Demo import did not create exactly one Scene instance")?;
        edit(
            port,
            scene,
            SceneEditRequest::SetTranslation {
                entity,
                translation: [x, 0., 0.],
            },
            &mut ids,
        )
        .await?;
        instances.push((entity, x));
    }
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "Save two-cube demo Scene".into(),
        },
        &mut ids,
    )
    .await?;

    let snapshot = SceneResourceSnapshot::load(
        port,
        scene,
        scene_editor::SceneSnapshotRequest {
            project: project,
            revision: revision(port)?,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        None,
    )
    .await
    .map_err(|error| error.to_string())?;
    validate_demo_snapshot(&snapshot, &instances)?;
    Ok(DemoScene { session, scene })
}

pub(crate) fn validate_demo_snapshot(
    snapshot: &SceneResourceSnapshot,
    instances: &[(cell_3d::document::SceneEntityId, f64)],
) -> Result<(), String> {
    if snapshot.author_dirty
        || snapshot.scene.roots.len() != 2
        || snapshot.projection.draws.len() != 4
        || snapshot.projection.unique_primitives != 2
        || snapshot.resources.models.len() != 1
        || snapshot.materials.len() != 2
    {
        return Err("Demo verification failed: expected a saved Scene with two roots, four draws, two shared primitives, one Model and two Materials".into());
    }
    for &(entity, x) in instances {
        if !snapshot.scene.roots.contains(&entity)
            || snapshot
                .scene
                .transform(entity)
                .map(|transform| transform.translation)
                != Some([x, 0., 0.])
        {
            return Err("Demo verification failed: instance position did not persist".into());
        }
    }
    Ok(())
}

fn revision(port: &dyn ProjectSessionPort) -> Result<ProjectRevision, String> {
    port.current_explorer_snapshot()
        .map(|snapshot| ProjectRevision::new(snapshot.generation))
        .map_err(|error| error.to_string())
}

pub(crate) async fn edit(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    request: SceneEditRequest,
    ids: &mut SystemIdGenerator,
) -> Result<ProjectCommandResult, String> {
    let prepared = prepare_scene_edit(
        port,
        SceneEditTarget {
            project: port.manifest().project_id,
            scene,
            expected_project_revision: revision(port)?,
        },
        request,
        "Prepare demo Scene",
        ids,
        OperationContext::default(),
    )
    .await
    .map_err(|error| error.to_string())?
    .ok_or("Demo edit unexpectedly made no change")?;
    let result = port
        .apply_prepared(prepared)
        .await
        .map_err(|error| error.to_string())?;
    if port.document_session().is_some() && result.status == ProjectCommandStatus::AcceptedInSession
    {
        return Ok(result);
    }
    applied(result)
}

fn applied(result: ProjectCommandResult) -> Result<ProjectCommandResult, String> {
    if result.status == ProjectCommandStatus::Applied {
        Ok(result)
    } else {
        Err(format!(
            "Demo command was not applied: {:?}: {:?}",
            result.status, result.diagnostics
        ))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    use cell_3d::projection::ProjectedEntityId;
    use cell_project::{DesktopProjectStoreProvider, ProjectAccessMode, ProjectLocator};

    fn request(path: &Path) -> ProjectCreateRequest {
        ProjectCreateRequest {
            name: "Two Cube Acceptance".into(),
            locator: Some(ProjectLocator::DesktopPath(path.to_owned())),
        }
    }

    fn register_adapters(session: &dyn ProjectSessionPort) {
        for adapter in [
            Arc::new(SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
            Arc::new(PrefabProjectAdapter::new()),
            Arc::new(ThreeDResourceAdapter::new()),
            Arc::new(ImportRecordAdapter::new()),
        ] {
            session.register_domain_adapter(adapter).unwrap();
        }
    }

    async fn snapshot(session: &dyn ProjectSessionPort, scene: AssetId) -> SceneResourceSnapshot {
        SceneResourceSnapshot::load(
            session,
            scene,
            scene_editor::SceneSnapshotRequest {
                project: session.manifest().project_id,
                revision: revision(session).unwrap(),
                limits: SceneSnapshotLimits::default(),
                context: OperationContext::default(),
            },
            None,
        )
        .await
        .unwrap()
    }

    fn assert_shared_two_cube_scene(snapshot: &SceneResourceSnapshot) {
        assert!(!snapshot.author_dirty, "the demo must already be saved");
        assert_eq!(snapshot.scene.roots.len(), 2);
        assert_eq!(snapshot.scene.entities.len(), 2);
        assert_eq!(snapshot.resources.prefabs.len(), 1);
        assert_eq!(snapshot.resources.models.len(), 1);
        assert_eq!(snapshot.materials.len(), 2);
        assert_eq!(snapshot.projection.draws.len(), 4);
        assert_eq!(snapshot.projection.unique_primitives, 2);

        let mut instances = BTreeSet::new();
        let prefab = *snapshot.resources.prefabs.keys().next().unwrap();
        for (name, x) in [("Cube Left", -1.7), ("Cube Right", 1.7)] {
            let entity = snapshot
                .scene
                .roots
                .iter()
                .map(|id| &snapshot.scene.entities[id])
                .find(|entity| entity.name == name)
                .unwrap();
            let source = entity.prefab_source.as_ref().unwrap();
            assert_eq!(source.prefab, prefab);
            assert!(
                instances.insert(source.instance),
                "instance IDs must be distinct"
            );
            assert_eq!(
                snapshot.scene.transform(entity.id).unwrap().translation,
                [x, 0., 0.]
            );
        }

        let model = snapshot.resources.models.values().next().unwrap().version;
        let materials: BTreeSet<_> = snapshot.materials.keys().map(|key| key.asset).collect();
        let mut per_instance = BTreeMap::new();
        for draw in &snapshot.projection.draws {
            let ProjectedEntityId::Prefab { instance, .. } = draw.entity else {
                panic!("demo draws must come from the two Prefab instances");
            };
            assert!(instances.contains(&instance));
            assert_eq!(draw.geometry.model().expect("Model draw").model, model);
            let material = draw.material.expect("each cube half has a material");
            assert!(materials.contains(&material.asset));
            per_instance
                .entry(instance)
                .or_insert_with(Vec::new)
                .push((draw.geometry.clone(), material));
        }
        assert_eq!(per_instance.len(), 2);
        for draws in per_instance.values_mut() {
            draws.sort_by(|left, right| left.0.cmp(&right.0));
            assert_eq!(draws.len(), 2);
            assert_eq!(
                draws
                    .iter()
                    .map(|(_, material)| material.asset)
                    .collect::<BTreeSet<_>>(),
                materials
            );
        }
        let mut groups = per_instance.values();
        assert_eq!(
            groups.next().unwrap(),
            groups.next().unwrap(),
            "both instances must reference the same primitive and material identities"
        );
    }

    /// Capture the closed project's complete file set, including arbitrary user files.
    /// Closing first avoids mistaking the writable lease heartbeat for author changes.
    fn project_bytes(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(root: &Path, directory: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(directory).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    visit(root, &path, files);
                } else {
                    assert!(entry.file_type().unwrap().is_file());
                    files.insert(
                        path.strip_prefix(root).unwrap().to_owned(),
                        std::fs::read(path).unwrap(),
                    );
                }
            }
        }
        let mut files = BTreeMap::new();
        visit(root, root, &mut files);
        files
    }

    #[test]
    fn desktop_demo_is_saved_and_reopens_with_two_instances_sharing_model_and_materials() {
        pollster::block_on(async {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("TwoCubes.cell");
            let user_state = temporary.path().join("user-state");
            let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
            let demo = create_demo(&provider, request(&root)).await.unwrap();
            let scene = demo.scene;
            let project = demo.session.manifest().project_id;
            let catalog = demo.session.current_catalog().unwrap();
            let original = snapshot(demo.session.as_ref(), scene).await;
            assert_shared_two_cube_scene(&original);

            // A new provider and released writable session force a disk-backed reopen.
            drop(demo);
            drop(provider);
            let provider = DesktopProjectStoreProvider::with_user_state_root(user_state);
            let reopened = provider
                .open_project(
                    ProjectLocator::DesktopPath(root),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            register_adapters(reopened.as_ref());
            let restored = snapshot(reopened.as_ref(), scene).await;
            assert_shared_two_cube_scene(&restored);
            assert_eq!(reopened.manifest().project_id, project);
            assert_eq!(reopened.current_catalog().unwrap(), catalog);
            assert_eq!(restored.scene, original.scene);
            assert_eq!(restored.projection, original.projection);
            assert_eq!(restored.current_versions, original.current_versions);
        });
    }

    #[test]
    fn duplicate_demo_creation_preserves_the_existing_project_and_all_saved_bytes() {
        pollster::block_on(async {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("Existing.cell");
            let user_state = temporary.path().join("user-state");
            let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
            let demo = create_demo(&provider, request(&root)).await.unwrap();
            let scene = demo.scene;
            let original = snapshot(demo.session.as_ref(), scene).await;
            let catalog = demo.session.current_catalog().unwrap();
            let history = demo.session.history_state().unwrap();
            let before_revision = revision(demo.session.as_ref()).unwrap();

            assert!(create_demo(&provider, request(&root)).await.is_err());
            assert_eq!(revision(demo.session.as_ref()).unwrap(), before_revision);
            assert_eq!(demo.session.history_state().unwrap(), history);
            assert_eq!(demo.session.current_catalog().unwrap(), catalog);
            assert_eq!(
                snapshot(demo.session.as_ref(), scene).await.scene,
                original.scene
            );
            drop(demo);
            drop(provider);

            std::fs::write(root.join("keep-user-note.txt"), b"existing user bytes\n").unwrap();
            let before = project_bytes(&root);
            assert!(!before.is_empty());
            let provider = DesktopProjectStoreProvider::with_user_state_root(user_state);
            assert!(create_demo(&provider, request(&root)).await.is_err());
            assert_eq!(
                project_bytes(&root),
                before,
                "failed create must not alter any existing file"
            );

            let reopened = provider
                .open_project(
                    ProjectLocator::DesktopPath(root),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            register_adapters(reopened.as_ref());
            let restored = snapshot(reopened.as_ref(), scene).await;
            assert_shared_two_cube_scene(&restored);
            assert_eq!(reopened.current_catalog().unwrap(), catalog);
            assert_eq!(restored.scene, original.scene);
            assert_eq!(restored.projection, original.projection);
        });
    }
}
