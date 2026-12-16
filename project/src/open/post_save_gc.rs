//! Native maintenance has its own lifetime. No task holds the author Session, a
//! writer lease, or a mount while waiting for a previous view to retire.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::Duration,
};

use cell_storage::{DesktopFsStorage, DesktopProjectMountIdentity, StorageError, StorageScheme};
use db::{BlobId, HistoryLimits, ProjectId};

use crate::{
    ProjectDomainAdapter,
    project_object_lease::{ProjectObjectLeaseError, ProjectObjectMaintenance},
    retention::{
        plan_packed_collection, reference_collection_head, validate_reference_collection_source,
    },
};

const BATCH_OBJECTS: usize = 256;

pub(crate) struct CollectionRequest {
    pub(crate) project: ProjectId,
    pub(crate) mount: DesktopProjectMountIdentity,
    pub(crate) head: BlobId,
    pub(crate) generation: u64,
    pub(crate) adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    pub(crate) limits: HistoryLimits,
}

impl CollectionRequest {
    fn same_source(&self, other: &Self) -> bool {
        self.head == other.head && self.mount.same_mount(&other.mount)
    }
}

struct WorkerState {
    latest: Arc<CollectionRequest>,
    draining: bool,
    finished: bool,
}

struct Worker {
    // Never held during inventory, backoff or while waiting for a live reader.
    mount_handoff: Mutex<()>,
    state: Mutex<WorkerState>,
    changed: Condvar,
}

impl Worker {
    fn replan(&self, request: &CollectionRequest, retried_on_exit: &mut bool) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.latest.same_source(request)
            && (!state.draining || !std::mem::replace(retried_on_exit, true))
    }

    fn wait_for_access(&self, request: &CollectionRequest, retried_on_exit: &mut bool) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.draining {
            return state.latest.same_source(request) && !std::mem::replace(retried_on_exit, true);
        }
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(1), |s| {
                !s.draining && s.latest.same_source(request)
            })
            .unwrap_or_else(|e| e.into_inner());
        state.latest.same_source(request)
    }
}

type Workers = Mutex<BTreeMap<PathBuf, Arc<Worker>>>;

fn workers() -> &'static Workers {
    static WORKERS: OnceLock<Workers> = OnceLock::new();
    WORKERS.get_or_init(Default::default)
}

pub(crate) fn schedule(root: &Path, request: CollectionRequest) {
    let request = Arc::new(request);
    let mut active = workers().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(worker) = active.get(root) {
        let mut state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        let latest = &mut state.latest;
        if request.mount.same_mount(&latest.mount) && request.generation < latest.generation {
            return;
        }
        if !request.same_source(latest) {
            *latest = request;
            worker.changed.notify_one();
        }
        return;
    }
    let root = root.to_owned();
    let worker = Arc::new(Worker {
        mount_handoff: Mutex::new(()),
        state: Mutex::new(WorkerState {
            latest: request,
            draining: false,
            finished: false,
        }),
        changed: Condvar::new(),
    });
    active.insert(root.clone(), worker.clone());
    let path = root.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("project-object-collection".into())
        .spawn(move || run(path, worker))
    {
        active.remove(&root);
        eprintln!("Project object collection could not start: {error}");
    }
}

fn run(root: PathBuf, worker: Arc<Worker>) {
    loop {
        let request = worker
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .latest
            .clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collect(&root, &request, &worker)
        }))
        .unwrap_or_else(|_| Err("maintenance worker panicked".into()));
        if let Err(error) = result {
            eprintln!(
                "Project object collection deferred for {}: {error}",
                root.display()
            );
        }
        // Same lock order as schedule. A Save arriving as the job retires either
        // updates this worker or starts a new one after removal.
        let mut active = workers().lock().unwrap_or_else(|e| e.into_inner());
        let mut state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        if Arc::ptr_eq(&request, &state.latest) {
            state.finished = true;
            worker.changed.notify_all();
            active.remove(&root);
            return;
        }
    }
}

/// A just-closed session may have handed its directory to our collector.
/// Synchronize only a contended mount, never a writer claim or a project command.
pub(super) fn open_mount(
    root: &Path,
    mount: impl Fn() -> Result<DesktopFsStorage, StorageError>,
) -> Result<DesktopFsStorage, StorageError> {
    let canonical = match mount() {
        Err(error @ StorageError::MountBusy(StorageScheme::Project)) => {
            root.canonicalize().map_err(|_| error)?
        }
        result => return result,
    };
    let worker = workers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&canonical)
        .cloned();
    // The worker may already have retired since the failed mount. In either
    // case make one nonblocking OS lock attempt, preserving external contention.
    let _handoff = worker
        .as_ref()
        .map(|w| w.mount_handoff.lock().unwrap_or_else(|e| e.into_inner()));
    mount()
}

// Field order releases the writer and exclusive mount before waking openers.
struct CollectionAccess<'a> {
    maintenance: ProjectObjectMaintenance,
    _handoff: std::sync::MutexGuard<'a, ()>,
}

fn exclusive_access<'a>(
    root: &Path,
    request: &CollectionRequest,
    worker: &'a Worker,
) -> Result<Option<CollectionAccess<'a>>, String> {
    let mut retried_on_exit = false;
    loop {
        let state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.latest.same_source(request) {
            return Ok(None);
        }
        drop(state);
        let access = {
            let handoff = worker
                .mount_handoff
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            ProjectObjectMaintenance::try_acquire(root, &request.mount).map(|maintenance| {
                CollectionAccess {
                    maintenance,
                    _handoff: handoff,
                }
            })
        };
        match access {
            Ok(guard) => return Ok(Some(guard)),
            Err(ProjectObjectLeaseError::Busy)
                if worker.wait_for_access(request, &mut retried_on_exit) =>
            {
                continue;
            }
            Err(ProjectObjectLeaseError::Busy) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn collect(root: &Path, request: &CollectionRequest, worker: &Worker) -> Result<(), String> {
    let mut retried_on_exit = false;
    let mut retried_after_quiescence = None;
    'plan: loop {
        let inventory = {
            let mut retried_on_exit = false;
            let reader = loop {
                match DesktopFsStorage::builder()
                    .mount_read_only(StorageScheme::Project, root)
                    .build()
                {
                    Ok(reader) => break reader,
                    Err(StorageError::MountBusy(_))
                        if worker.wait_for_access(request, &mut retried_on_exit) =>
                    {
                        continue;
                    }
                    Err(StorageError::MountBusy(_)) => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                }
            };
            if !reader.same_project_mount(&request.mount) {
                return Err("project directory replaced before inventory".into());
            }
            let planned = pollster::block_on(async {
                let head =
                    reference_collection_head(&reader, request.project, request.generation).await?;
                plan_packed_collection(&reader, &request.adapters, request.limits, head).await
            });
            match planned {
                Ok(inventory) => inventory,
                Err(error) if error.code == crate::ProjectErrorCode::BudgetExceeded => {
                    return Err(error.to_string());
                }
                Err(error) => {
                    // A live writer may be between a CAS write and HEAD publication.
                    // Wait for a quiet boundary before retrying once per observed HEAD.
                    drop(reader);
                    let Some(guard) = exclusive_access(root, request, worker)? else {
                        return Ok(());
                    };
                    let head = pollster::block_on(reference_collection_head(
                        guard.maintenance.storage(),
                        request.project,
                        request.generation,
                    ))
                    .map_err(|e| e.to_string())?;
                    if retried_after_quiescence == Some(head) {
                        return Err(error.to_string());
                    }
                    retried_after_quiescence = Some(head);
                    continue 'plan;
                }
            }
        };
        let Some(mut access) = exclusive_access(root, request, worker)? else {
            return Ok(());
        };
        let protected = &mut access.maintenance;
        let published = protected
            .with_publication_storage(|storage| pollster::block_on(inventory.publish(storage)))
            .map_err(|e| e.to_string())?;
        let head = match published {
            Ok(head) => head,
            Err(error) if error.code == crate::ProjectErrorCode::RevisionConflict => {
                drop(access);
                if worker.replan(request, &mut retried_on_exit) {
                    continue 'plan;
                }
                return Ok(());
            }
            Err(error) => return Err(error.to_string()),
        };
        for directory in inventory.sweep_directories() {
            let shards = pollster::block_on(directory.shards(protected.storage()))
                .map_err(|e| e.to_string())?;
            for shard in shards {
                let candidates =
                    pollster::block_on(directory.candidates(protected.storage(), &shard))
                        .map_err(|e| e.to_string())?;
                for batch in candidates.chunks(BATCH_OBJECTS) {
                    let project = pollster::block_on(validate_reference_collection_source(
                        protected.storage(),
                        head,
                    ))
                    .map_err(|e| e.to_string())?;
                    if project != request.project {
                        return Err("project identity changed".into());
                    }
                    protected
                        .remove_objects(batch.iter())
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        return Ok(());
    }
}

/// Called after the host releases its Sessions on orderly process exit. Wait for
/// an eligible job to finish, but never wait on another process holding a view.
pub(crate) fn finish_idle() {
    let active: Vec<_> = workers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    for worker in &active {
        let mut state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        state.draining = true;
        worker.changed.notify_all();
    }
    for worker in active {
        let state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            worker
                .changed
                .wait_while(state, |s| !s.finished)
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
