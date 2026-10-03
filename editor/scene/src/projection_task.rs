//! Read-only frozen geometry preparation. Project and Storage calls stay on the authorized port;
//! only the pure author/descriptor projection is moved to a cancellable Native worker.
use super::*;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
};
#[cfg(not(target_arch = "wasm32"))]
struct State {
    result: Option<Result<SceneProjection, Error>>,
    waker: Option<Waker>,
}
#[cfg(not(target_arch = "wasm32"))]
struct Preparation {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Future for Preparation {
    type Output = Result<SceneProjection, Error>;
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.state.lock().unwrap();
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Preparation {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub(super) async fn prepare(
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    limits: ProjectionLimits,
    context: &OperationContext,
) -> Result<SceneProjection, Error> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let scene = scene.clone();
        let resources = resources.clone();
        let context = context.clone();
        let state = Arc::new(Mutex::new(State {
            result: None,
            waker: None,
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_state = state.clone();
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("cell-scene-projection".into())
            .spawn(move || {
                let result = project_static_scene(&scene, &resources, limits, &|| {
                    worker_cancel.load(Ordering::Acquire) || context.check(0).is_err()
                })
                .map_err(projection_error);
                let waker = {
                    let mut state = worker_state.lock().unwrap();
                    state.result = Some(result);
                    state.waker.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            })
            .map_err(|error| {
                super::error(
                    Code::Internal,
                    format!("could not start frozen scene projection: {error}"),
                )
            })?;
        Preparation { state, cancel }.await
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Browsers have no Native worker here. Admit a deterministic bounded batch before any
        // generated allocation; retain the caller's prior snapshot on a rejected large candidate.
        let mut fingerprints = std::collections::BTreeSet::new();
        let mut vertices = 0usize;
        let mut triangles = 0usize;
        let mut segments = 0usize;
        let mut bytes = 0u64;
        for document in std::iter::once(scene).chain(
            resources
                .prefabs
                .values()
                .map(|prefab| &prefab.document.scene),
        ) {
            for component in document.components.values() {
                if let Some(estimate) =
                    cell_3d::parametric::component_estimate(&component.kind).map_err(invalid)?
                {
                    if let Some(fingerprint) =
                        cell_3d::parametric::component_fingerprint(&component.kind)
                            .map_err(invalid)?
                    {
                        let key = GeneratedGeometryKey {
                            generator_version: cell_3d::parametric::PARAMETRIC_GENERATOR_VERSION,
                            fingerprint,
                        };
                        if resources.generated.contains_key(&key)
                            || !fingerprints.insert(fingerprint)
                        {
                            continue;
                        }
                    }
                    vertices = vertices
                        .checked_add(estimate.vertices)
                        .ok_or_else(|| error(Code::BudgetExceeded, "Web本轮单批准备上限"))?;
                    triangles = triangles
                        .checked_add(estimate.triangles)
                        .ok_or_else(|| error(Code::BudgetExceeded, "Web本轮单批准备上限"))?;
                    segments = segments
                        .checked_add(estimate.line_segments)
                        .ok_or_else(|| error(Code::BudgetExceeded, "Web本轮单批准备上限"))?;
                    bytes = bytes
                        .checked_add(estimate.resident_bytes)
                        .ok_or_else(|| error(Code::BudgetExceeded, "Web本轮单批准备上限"))?;
                    if vertices > 65_536
                        || triangles > 131_072
                        || segments > 4096
                        || bytes > 6 * 1024 * 1024
                        || cell_3d::parametric::ParametricCurve::from_component(&component.kind)
                            .is_some_and(|curve| curve.point_ids().len() > 16)
                    {
                        return Err(error(
                            Code::BudgetExceeded,
                            "Web本轮单批准备上限为65536顶点/131072三角形/4096线段/6MiB；保留旧快照，请降低细分或使用Desktop",
                        ));
                    }
                }
            }
        }
        project_static_scene(scene, resources, limits, &|| context.check(0).is_err())
            .map_err(projection_error)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_3d::parametric::{GridMesh, ParametricMesh};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn frozen_large_projection_yields_and_cooperates_with_read_cancellation() {
        let mut ids = SequenceIdGenerator::new(766);
        let mut scene = SceneDocument::new_parametric("Large read");
        let entity = scene.create_entity(&mut ids, None, "Grid").unwrap();
        let component = ids.generate();
        scene
            .entities
            .get_mut(&entity)
            .unwrap()
            .components
            .push(component);
        scene.components.insert(
            component,
            SceneComponent {
                id: component,
                entity,
                kind: ParametricMesh::Grid(GridMesh {
                    x_segments: 512,
                    z_segments: 512,
                    ..Default::default()
                })
                .into_component(),
            },
        );
        let resources = SceneProjectionResources::default();
        let context = OperationContext::default();
        let mut task = std::pin::pin!(prepare(&scene, &resources, Default::default(), &context));
        let mut polling = Context::from_waker(Waker::noop());
        let began = std::time::Instant::now();
        assert!(task.as_mut().poll(&mut polling).is_pending());
        assert!(
            began.elapsed() < std::time::Duration::from_millis(50),
            "read port must yield before large pure generation"
        );
        context.cancellation.cancel();
        let cancelled = std::time::Instant::now();
        loop {
            if let Poll::Ready(result) = task.as_mut().poll(&mut polling) {
                assert_eq!(result.unwrap_err().code(), Code::Cancelled);
                break;
            }
            assert!(
                cancelled.elapsed() < std::time::Duration::from_millis(100),
                "snapshot worker must stop at a bounded generation checkpoint"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
