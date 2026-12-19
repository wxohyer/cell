//! Opt-in acceptance data created through the application's normal project provider.
//! The caller chooses a new project location/name; existing projects are never opened here.

use cell_id::SystemIdGenerator;
use cell_project::{
    ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest, ProjectRevision,
    ProjectSessionPort,
};
use cell_storage::OperationContext;
use db::AssetId;
use scene_editor::{SceneEditRequest, SceneEditTarget, SceneResourceSnapshot, prepare_scene_edit};

// Locally generated cube: 24 flat-normal vertices, two materials and two index ranges.
// The 1,944-byte GLB has one embedded BIN chunk and no external dependencies.
pub(crate) const CUBE_GLB: &[u8] = include_bytes!("../fixtures/two-material-cube.glb");
pub(crate) const CUBE_INSTANCES: [(&str, f64); 2] = [("Cube Left", -1.7), ("Cube Right", 1.7)];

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
    if matches!(
        result.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
    ) {
        Ok(result)
    } else {
        Err(format!(
            "Demo command was not applied: {:?}: {:?}",
            result.status, result.diagnostics
        ))
    }
}
