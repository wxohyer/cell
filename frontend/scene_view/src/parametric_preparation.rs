//! View-owned derived preparation. No author revision, Command, history or storage is changed.
//! At most one Native worker runs; later requests replace the desired candidate and cancel it.
use cell_3d::{document::*, projection::*};
use scene_editor::SceneResourceSnapshot;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Clone, PartialEq)]
struct Key {
    project: db::ProjectId,
    asset: db::AssetId,
    project_revision: cell_project::ProjectRevision,
    author_revision: u64,
    residency_generation: u64,
    demand: cell_3d::display::ResourceDemand,
    component: SceneComponentId,
    kind: SceneComponentKind,
}
#[derive(Clone)]
struct Request {
    key: Key,
    source: Arc<SceneResourceSnapshot>,
}
#[cfg(not(target_arch = "wasm32"))]
struct Worker {
    key: Key,
    cancel: Arc<AtomicBool>,
    receiver: std::sync::mpsc::Receiver<Result<Arc<SceneResourceSnapshot>, String>>,
}
#[derive(Default)]
pub(crate) struct ParametricPreparation {
    desired: Option<Request>,
    ready: Option<(Key, Result<Arc<SceneResourceSnapshot>, String>)>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
}
impl Drop for ParametricPreparation {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl ParametricPreparation {
    pub fn cancel(&mut self) {
        self.desired = None;
        self.ready = None;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = &self.worker {
            worker.cancel.store(true, Ordering::Release);
            if !matches!(
                worker.receiver.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            ) {
                self.worker = None;
            }
        }
    }
    pub fn pending(&self) -> bool {
        let desired = self.desired.as_ref().is_some_and(|request| {
            self.ready
                .as_ref()
                .is_none_or(|(key, _)| key != &request.key)
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            desired || self.worker.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            desired
        }
    }
    pub fn prepare(
        &mut self,
        source: &Arc<SceneResourceSnapshot>,
        component: SceneComponentId,
        kind: &SceneComponentKind,
    ) -> Result<Option<Arc<SceneResourceSnapshot>>, String> {
        let request = Request {
            key: Key {
                project: source.project,
                asset: source.scene_asset,
                project_revision: source.project_revision,
                author_revision: source.author_revision,
                residency_generation: source.residency_generation,
                demand: source.demand,
                component,
                kind: kind.clone(),
            },
            source: source.clone(),
        };
        if self
            .desired
            .as_ref()
            .is_none_or(|old| old.key != request.key)
        {
            self.desired = Some(request.clone());
            self.ready = None;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(worker) = &self.worker {
                worker.cancel.store(true, Ordering::Release);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = &self.worker {
            match worker.receiver.try_recv() {
                Ok(result) => {
                    let key = worker.key.clone();
                    self.worker = None;
                    if self
                        .desired
                        .as_ref()
                        .is_some_and(|request| request.key == key)
                    {
                        self.ready = Some((key, result));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let key = worker.key.clone();
                    self.worker = None;
                    if self
                        .desired
                        .as_ref()
                        .is_some_and(|request| request.key == key)
                    {
                        self.ready = Some((key, Err("参数几何准备任务已中断".into())));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some((key, result)) = &self.ready {
            if key == &request.key {
                return result.clone().map(Some);
            }
        }
        let estimate = cell_3d::parametric::component_estimate(kind)
            .map_err(|error| error.to_string())?
            .ok_or("非参数化组件不能生成几何候选")?;
        let reusable = cell_3d::parametric::component_fingerprint(kind)
            .map_err(|error| error.to_string())?
            .is_some_and(|fingerprint| {
                source.projection.generated.keys().any(|key| {
                    key.fingerprint == fingerprint
                        && key.generator_version
                            == cell_3d::parametric::PARAMETRIC_GENERATOR_VERSION
                })
            });
        #[cfg(not(target_arch = "wasm32"))]
        let small = reusable
            || estimate.vertices <= 2048
                && estimate.line_segments <= 256
                && estimate.resident_bytes <= 256 * 1024
                && cell_3d::parametric::ParametricCurve::from_component(kind)
                    .is_none_or(|curve| curve.point_ids().len() <= 16);
        #[cfg(target_arch = "wasm32")]
        let small = reusable
            || estimate.vertices <= 65_536
                && estimate.triangles <= 131_072
                && estimate.line_segments <= 4096
                && estimate.resident_bytes <= 6 * 1024 * 1024
                && cell_3d::parametric::ParametricCurve::from_component(kind)
                    .is_none_or(|curve| curve.point_ids().len() <= 16);
        #[cfg(target_arch = "wasm32")]
        if !small {
            let error="参数预览超出Web本轮单批准备上限（65536顶点／131072三角形／4096线段／6MiB）；保留上次显示，请降低细分或在桌面准备".to_string();
            self.ready = Some((request.key, Err(error.clone())));
            return Err(error);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.worker.is_some() {
            return Ok(None);
        }
        if small {
            let result = build(&request, &|| false);
            self.ready = Some((request.key, result.clone()));
            return result.map(Some);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = cancel.clone();
            let key = request.key.clone();
            std::thread::Builder::new()
                .name("cell-parametric-preview".into())
                .spawn(move || {
                    let result = build(&request, &|| worker_cancel.load(Ordering::Acquire));
                    let _ = sender.send(result);
                })
                .map_err(|error| format!("无法启动参数几何准备: {error}"))?;
            self.worker = Some(Worker {
                key,
                cancel,
                receiver,
            });
            Ok(None)
        }
        #[cfg(target_arch = "wasm32")]
        {
            unreachable!("browser large request rejected above")
        }
    }
}
fn build(
    request: &Request,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<SceneResourceSnapshot>, String> {
    if cancelled() {
        return Err("参数几何准备已取消".into());
    }
    let source = &request.source;
    let mut candidate = source.as_ref().clone();
    let target = candidate
        .scene
        .components
        .get_mut(&request.key.component)
        .ok_or("参数预览组件已不存在")?;
    target.kind = request.key.kind.clone();
    candidate.resources.generated = source.projection.generated.clone();
    let projection = project_static_scene(
        &candidate.scene,
        &candidate.resources,
        Default::default(),
        cancelled,
    )
    .map_err(|error| error.to_string())?;
    let extras = projection
        .generated
        .values()
        .filter(|value| {
            !source
                .projection
                .generated
                .values()
                .any(|old| Arc::ptr_eq(old, value))
        })
        .map(|value| value.resident_bytes())
        .sum::<u64>();
    if extras > 64 * 1024 * 1024
        || source
            .projection
            .generated
            .values()
            .map(|value| value.resident_bytes())
            .sum::<u64>()
            + extras
            > 128 * 1024 * 1024
    {
        return Err("参数预览新旧几何超过128MiB驻留／64MiB候选预算".into());
    }
    if cancelled() {
        return Err("参数几何准备已取消".into());
    }
    candidate
        .prepared
        .prepare_generated_with_cancel(&projection, cancelled)
        .map_err(|error| error.to_string())?;
    if cancelled() {
        return Err("参数几何准备已取消".into());
    }
    candidate.resources.generated = projection.generated.clone();
    candidate.projection = projection;
    Ok(Arc::new(candidate))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cell_3d::parametric::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::collections::BTreeMap;
    pub(crate) fn source() -> (Arc<SceneResourceSnapshot>, SceneComponentId) {
        let mut ids = SequenceIdGenerator::new(8899);
        let mut scene = SceneDocument::new("Worker");
        let entity = scene.create_entity(&mut ids, None, "Grid").unwrap();
        let id = ids.generate();
        scene.entities.get_mut(&entity).unwrap().components.push(id);
        scene.components.insert(
            id,
            SceneComponent {
                id,
                entity,
                kind: ParametricMeshKind::Grid.default_mesh().into_component(),
            },
        );
        let projection =
            project_static_scene(&scene, &Default::default(), Default::default(), &|| false)
                .unwrap();
        let mut prepared = editor_resources::PreparedResources::default();
        prepared.prepare_generated(&projection).unwrap();
        (
            Arc::new(SceneResourceSnapshot {
                project: ids.generate(),
                project_revision: cell_project::ProjectRevision::new(1),
                scene_asset: ids.generate(),
                author_revision: 1,
                author_dirty: false,
                provenance: None,
                scene,
                resources: SceneProjectionResources {
                    generated: projection.generated.clone(),
                    ..Default::default()
                },
                effects: BTreeMap::new(),
                effect_models: BTreeMap::new(),
                materials: BTreeMap::new(),
                textures: BTreeMap::new(),
                animations: BTreeMap::new(),
                gaussians: BTreeMap::new(),
                audios: Default::default(),
                blocks: BTreeMap::new(),
                current_versions: BTreeMap::new(),
                projection,
                stats: Default::default(),
                demand: cell_3d::display::ResourceDemand::FULL,
                prepared,
                residency_generation: 0,
                readiness: BTreeMap::new(),
            }),
            id,
        )
    }
    #[test]
    fn small_candidate_is_temporary_and_does_not_change_author_revision() {
        let (source, id) = source();
        let mut manager = ParametricPreparation::default();
        let kind = ParametricMesh::Grid(GridMesh {
            length: 15.,
            ..Default::default()
        })
        .into_component();
        let output = manager.prepare(&source, id, &kind).unwrap().unwrap();
        assert_eq!(output.author_revision, source.author_revision);
        assert_eq!(output.project_revision, source.project_revision);
        assert_ne!(output.projection, source.projection);
        assert!(
            matches!(source.scene.components[&id].kind,SceneComponentKind::GridMesh(ref value) if value.length==10.)
        );
        manager.cancel();
        assert!(!manager.pending());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn latest_request_cancels_large_native_generation_and_keeps_release_value() {
        let (source, id) = source();
        let mut manager = ParametricPreparation::default();
        let large = ParametricMesh::Grid(GridMesh {
            x_segments: 512,
            z_segments: 512,
            ..Default::default()
        })
        .into_component();
        assert!(manager.prepare(&source, id, &large).unwrap().is_none());
        assert!(manager.pending());
        let final_value = ParametricMesh::Grid(GridMesh {
            length: 17.,
            ..Default::default()
        })
        .into_component();
        let start = std::time::Instant::now();
        loop {
            if let Some(result) = manager.prepare(&source, id, &final_value).unwrap() {
                assert!(
                    matches!(result.scene.components[&id].kind,SceneComponentKind::GridMesh(ref value) if value.length==17.)
                );
                assert!(!manager.pending());
                break;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_millis(100),
                "old Native task must cooperate with cancellation"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
