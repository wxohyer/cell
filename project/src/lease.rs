use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::{ProjectId, ProjectLayout};
use serde::{Deserialize, Serialize};

cell_id::define_id!(pub struct ProjectLeaseId("projectlease"));

const LEASE_FILE: &str = "session.lock";
const LEASE_FORMAT_VERSION: u32 = 1;
const ACQUIRE_ATTEMPTS: usize = 32;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
static NEXT_HEARTBEAT_TEMPORARY: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectWriteLeaseRecord {
    pub version: u32,
    pub lease_id: ProjectLeaseId,
    pub project_id: ProjectId,
    pub host: String,
    pub process_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_start_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    pub created_unix_ms: u64,
    pub heartbeat_unix_ms: u64,
}

impl ProjectWriteLeaseRecord {
    fn process_identity(&self) -> Option<ProcessIdentity> {
        if self.version != LEASE_FORMAT_VERSION || self.process_id == 0 {
            return None;
        }
        #[cfg(unix)]
        if self.process_id > i32::MAX as u32 {
            return None;
        }
        let identity = ProcessIdentity {
            start_token: self.process_start_token.clone()?,
            boot_id: self.boot_id.clone(),
        };
        identity.is_supported().then_some(identity)
    }
}

pub struct ProjectWriteLease {
    path: PathBuf,
    heartbeat_path: PathBuf,
    record: ProjectWriteLeaseRecord,
    heartbeat_worker: Option<LeaseHeartbeatWorker>,
    health_error: Arc<Mutex<Option<String>>>,
    // Ambiguous relocation must never remove an owner at a guessed path.
    cleanup_on_drop: bool,
    // acquire 时冻结的完整 owner；心跳仅更新 sidecar 和展示时间，不能改变此身份。
    creation_cleanup_identity: Option<ProjectWriteLeaseRecord>,
}

impl ProjectWriteLease {
    /// Inspect the same native process identity as acquire, without reclaiming a record.
    pub(crate) fn preview_has_no_live_writer(
        layout: &ProjectLayout,
        project: ProjectId,
    ) -> Result<bool, ProjectLeaseError> {
        match read_creation_owner_record(&layout.resource_storage_root().join(LEASE_FILE)) {
            Ok(owner) => Ok(owner.project_id == project
                && lease_is_reclaimable(&owner, &current_host_name(), &SystemProcessProbe)),
            Err(ProjectLeaseError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(true)
            }
            Err(error) => Err(error),
        }
    }

    pub fn acquire(
        layout: &ProjectLayout,
        project_id: ProjectId,
    ) -> Result<Self, ProjectLeaseError> {
        let probe = SystemProcessProbe;
        Self::acquire_with_probe(
            layout,
            project_id,
            current_host_name(),
            &probe,
            Some(HEARTBEAT_INTERVAL),
        )
    }

    fn acquire_with_probe(
        layout: &ProjectLayout,
        project_id: ProjectId,
        host: String,
        probe: &dyn ProcessProbe,
        heartbeat_interval: Option<Duration>,
    ) -> Result<Self, ProjectLeaseError> {
        let path = layout.resource_storage_root().join(LEASE_FILE);
        let identity = probe
            .current_identity()
            .map_err(ProjectLeaseError::ProcessIdentity)?;
        if !identity.is_supported() {
            return Err(ProjectLeaseError::ProcessIdentity(
                "unsupported or malformed current process identity".into(),
            ));
        }
        let timestamp = unix_ms()?;
        let record = ProjectWriteLeaseRecord {
            version: LEASE_FORMAT_VERSION,
            lease_id: SystemIdGenerator.generate(),
            project_id,
            host,
            process_id: std::process::id(),
            process_start_token: Some(identity.start_token),
            boot_id: identity.boot_id,
            created_unix_ms: timestamp,
            heartbeat_unix_ms: timestamp,
        };

        for attempt in 0..ACQUIRE_ATTEMPTS {
            match create_owner_file(&path, &record)? {
                CreateOwnerResult::Created => {
                    return Self::finish_acquire(path, record, heartbeat_interval);
                }
                CreateOwnerResult::AlreadyExists => {}
            }

            let existing = match read_record(&path) {
                Ok(existing) => existing,
                Err(ProjectLeaseError::Io(error))
                    if error.kind() == std::io::ErrorKind::NotFound =>
                {
                    std::thread::yield_now();
                    continue;
                }
                Err(ProjectLeaseError::Json(_)) if attempt + 1 < ACQUIRE_ATTEMPTS => {
                    std::thread::yield_now();
                    continue;
                }
                Err(error) => return Err(error),
            };
            if !lease_is_reclaimable(&existing, &record.host, probe) {
                return Err(ProjectLeaseError::Busy(Box::new(existing)));
            }
            if try_archive_stale_lease(layout, &path, &existing, record.lease_id)? {
                std::thread::yield_now();
            }
        }

        Err(ProjectLeaseError::Contention {
            attempts: ACQUIRE_ATTEMPTS,
        })
    }

    /// Reserve the normal writer record while already excluding contemporary
    /// backends with the OS mount lock. Reuse the same proven-dead takeover
    /// protocol but leave no heartbeat, since ownership depends on live process
    /// identity. An interrupted sweep therefore follows normal stale recovery.
    pub(crate) fn try_reserve_for_object_maintenance(
        layout: &ProjectLayout,
        project: ProjectId,
    ) -> Result<Option<Self>, ProjectLeaseError> {
        match Self::acquire_with_probe(
            layout,
            project,
            current_host_name(),
            &SystemProcessProbe,
            None,
        ) {
            Ok(lease) => Ok(Some(lease)),
            Err(ProjectLeaseError::Busy(_) | ProjectLeaseError::Contention { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn verify_object_maintenance_owner(&self) -> Result<(), ProjectLeaseError> {
        if self.creation_cleanup_identity.as_ref() == Some(&read_record(&self.path)?) {
            Ok(())
        } else {
            Err(ProjectLeaseError::ProcessIdentity(
                "project object maintenance writer owner changed".into(),
            ))
        }
    }

    fn finish_acquire(
        path: PathBuf,
        record: ProjectWriteLeaseRecord,
        heartbeat_interval: Option<Duration>,
    ) -> Result<Self, ProjectLeaseError> {
        let heartbeat_path = heartbeat_path(&path, record.lease_id);
        let health_error = Arc::new(Mutex::new(None));
        let heartbeat_worker = if let Some(interval) = heartbeat_interval {
            if let Err(error) =
                write_heartbeat_if_owner(&path, &heartbeat_path, &record, record.heartbeat_unix_ms)
            {
                remove_owner_if_matches(&path, &record);
                return Err(error);
            }
            match LeaseHeartbeatWorker::spawn(
                path.clone(),
                heartbeat_path.clone(),
                record.clone(),
                interval,
                Arc::clone(&health_error),
            ) {
                Ok(worker) => Some(worker),
                Err(error) => {
                    remove_owner_if_matches(&path, &record);
                    let _ = fs::remove_file(&heartbeat_path);
                    return Err(ProjectLeaseError::HeartbeatWorker(error.to_string()));
                }
            }
        } else {
            None
        };
        let original_owner = record.clone();
        Ok(Self {
            path,
            heartbeat_path,
            record,
            heartbeat_worker,
            health_error,
            cleanup_on_drop: true,
            creation_cleanup_identity: Some(original_owner),
        })
    }

    pub fn record(&self) -> &ProjectWriteLeaseRecord {
        &self.record
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn heartbeat(&mut self) -> Result<(), ProjectLeaseError> {
        let timestamp = unix_ms()?;
        write_heartbeat_if_owner(
            &self.path,
            &self.heartbeat_path,
            self.creation_cleanup_identity.as_ref().ok_or_else(|| {
                ProjectLeaseError::ProcessIdentity("missing immutable acquired owner".into())
            })?,
            timestamp,
        )?;
        self.record.heartbeat_unix_ms = timestamp;
        Ok(())
    }

    /// Returns the first heartbeat failure observed by the background worker.
    ///
    /// The error is sticky so a later successful retry cannot hide a period where lease health
    /// was uncertain. Session code can use this to stop accepting writes.
    pub fn health_error(&self) -> Option<String> {
        self.health_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Move only the retained creation protected by this actual lease. The
    /// owner record moves with the directory; its lease ID is never released
    /// and reacquired between staging and publication.
    pub(crate) fn publish_creation_workspace(
        &mut self,
        workspace: db::ProjectWorkspace,
        destination: &Path,
    ) -> Result<db::ProjectWorkspace, db::ProjectLayoutError> {
        let failure = |message: String| db::ProjectLayoutError::Io(std::io::Error::other(message));
        if let Some(error) = self.health_error() {
            return Err(failure(error));
        }
        if self.path != workspace.layout().resource_storage_root().join(LEASE_FILE)
            || self.record.project_id != workspace.manifest().project_id
        {
            return Err(failure("creation lease/workspace binding changed".into()));
        }
        self.heartbeat()
            .map_err(|error| failure(error.to_string()))?;
        let owner = match read_creation_owner_record(&self.path) {
            Ok(owner) => owner,
            Err(error) => {
                self.cleanup_on_drop = false;
                if let Some(mut worker) = self.heartbeat_worker.take() {
                    worker.stop();
                }
                return Err(failure(error.to_string()));
            }
        };
        // Compare against the immutable snapshot captured at acquisition,
        // including its timestamp. Manual heartbeat updates only self.record
        // and the sidecar; no field is copied from untrusted owner bytes.
        if self.creation_cleanup_identity.as_ref() != Some(&owner) {
            self.cleanup_on_drop = false;
            if let Some(mut worker) = self.heartbeat_worker.take() {
                worker.stop();
            }
            return Err(failure(
                "creation lease complete owner identity changed".into(),
            ));
        }
        if let Some(mut worker) = self.heartbeat_worker.take() {
            worker.stop();
        }
        if let Some(error) = self.health_error() {
            return Err(failure(error));
        }
        let source_root = workspace.layout().root().to_owned();
        let target = db::ProjectLayout::new(destination.to_owned())?;
        let target_path = target.resource_storage_root().join(LEASE_FILE);
        let result = workspace.publish_retained_creation(destination);
        let source_owner = read_creation_owner_record(&self.path).ok();
        let target_owner = read_creation_owner_record(&target_path).ok();
        let source_present = fs::symlink_metadata(&source_root).is_ok();
        let target_present = fs::symlink_metadata(destination).is_ok();
        let at_source = source_present && source_owner.as_ref() == Some(&owner);
        let at_target = target_present && target_owner.as_ref() == Some(&owner);
        if at_target && !source_present {
            self.path = target_path;
            self.heartbeat_path = heartbeat_path(&self.path, self.record.lease_id);
        } else if !at_source || at_target || result.is_ok() {
            self.cleanup_on_drop = false;
            let message =
                "creation lease location is ambiguous; both workspaces and owner records retained"
                    .to_owned();
            *self
                .health_error
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(message.clone());
            return Err(failure(message));
        }
        // Identity decides where the still-held lease is located. It does not
        // turn a rename/parent-sync error into a publication acknowledgement.
        self.heartbeat()
            .map_err(|error| failure(error.to_string()))?;
        self.heartbeat_worker = Some(
            LeaseHeartbeatWorker::spawn(
                self.path.clone(),
                self.heartbeat_path.clone(),
                self.creation_cleanup_identity
                    .clone()
                    .ok_or_else(|| failure("missing immutable acquired owner".into()))?,
                HEARTBEAT_INTERVAL,
                Arc::clone(&self.health_error),
            )
            .map_err(|error| failure(error.to_string()))?,
        );
        result
    }
}

impl Drop for ProjectWriteLease {
    fn drop(&mut self) {
        if let Some(mut worker) = self.heartbeat_worker.take() {
            worker.stop();
        }
        if self.cleanup_on_drop
            && let Some(expected) = &self.creation_cleanup_identity
            && read_record(&self.path).ok().as_ref() == Some(expected)
        {
            remove_owner_if_matches(&self.path, expected);
            let _ = fs::remove_file(&self.heartbeat_path);
        }
    }
}

// 读取和迁移共用有界、严格 canonical 的完整 owner，不能只凭 lease ID 认可替换记录。
fn read_creation_owner_record(path: &Path) -> Result<ProjectWriteLeaseRecord, ProjectLeaseError> {
    use std::io::Read;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 64 * 1024 {
        return Err(ProjectLeaseError::ProcessIdentity(
            "lease owner type/size".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(path)?
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 64 * 1024 {
        return Err(ProjectLeaseError::ProcessIdentity(
            "lease owner exceeds bound".into(),
        ));
    }
    let owner: ProjectWriteLeaseRecord = serde_json::from_slice(&bytes)?;
    if owner.version != LEASE_FORMAT_VERSION || serde_json::to_vec_pretty(&owner)? != bytes {
        return Err(ProjectLeaseError::ProcessIdentity(
            "lease owner version or canonical record changed".into(),
        ));
    }
    Ok(owner)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProcessIdentity {
    start_token: String,
    boot_id: Option<String>,
}

impl ProcessIdentity {
    /// 只认可本平台探测器能够产生的完整身份，畸形记录不能证明 PID 已复用。
    fn is_supported(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            time_token(&self.start_token, "macos-proc:")
                && self
                    .boot_id
                    .as_deref()
                    .is_none_or(|boot| time_token(boot, "macos-boot:"))
        }
        #[cfg(target_os = "linux")]
        {
            self.start_token
                .strip_prefix("linux-proc:")
                .is_some_and(decimal_token)
                && self.boot_id.as_deref().is_some_and(|boot| {
                    boot.len() == 36
                        && boot.bytes().enumerate().all(|(index, byte)| {
                            if matches!(index, 8 | 13 | 18 | 23) {
                                byte == b'-'
                            } else {
                                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
                            }
                        })
                })
        }
        #[cfg(windows)]
        {
            self.start_token
                .strip_prefix("windows-filetime:")
                .is_some_and(decimal_token)
                && self.boot_id.is_none()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        {
            false
        }
    }

    fn proves_different_from(&self, recorded: &Self) -> bool {
        // macOS 的绝对启动时间可独立标识进程；可选 boot 查询缺失不能证明身份不同。
        self.is_supported()
            && recorded.is_supported()
            && (self.start_token != recorded.start_token
                || matches!((&self.boot_id, &recorded.boot_id), (Some(a), Some(b)) if a != b))
    }
}

fn decimal_token(value: &str) -> bool {
    !value.is_empty()
        && (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u64>().is_ok()
}

#[cfg(target_os = "macos")]
fn time_token(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|time| {
        time.split_once(':').is_some_and(|(seconds, micros)| {
            decimal_token(seconds)
                && decimal_token(micros)
                && micros.parse::<u32>().is_ok_and(|value| value < 1_000_000)
        })
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ProcessState {
    Alive(ProcessIdentity),
    Dead,
    Unknown(String),
}

trait ProcessProbe: Send + Sync {
    fn current_identity(&self) -> Result<ProcessIdentity, String>;
    fn process_state(&self, process_id: u32) -> ProcessState;
}

struct SystemProcessProbe;

impl ProcessProbe for SystemProcessProbe {
    fn current_identity(&self) -> Result<ProcessIdentity, String> {
        match platform_process_state(std::process::id()) {
            ProcessState::Alive(identity) => Ok(identity),
            ProcessState::Dead => Err("current process was reported as dead".into()),
            ProcessState::Unknown(message) => Err(message),
        }
    }

    fn process_state(&self, process_id: u32) -> ProcessState {
        platform_process_state(process_id)
    }
}

fn lease_is_reclaimable(
    record: &ProjectWriteLeaseRecord,
    current_host: &str,
    probe: &dyn ProcessProbe,
) -> bool {
    if !same_known_host(&record.host, current_host) {
        return false;
    }
    let Some(recorded_identity) = record.process_identity() else {
        return false;
    };
    match probe.process_state(record.process_id) {
        ProcessState::Dead => true,
        ProcessState::Alive(current_identity) => {
            current_identity.proves_different_from(&recorded_identity)
        }
        ProcessState::Unknown(_) => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CreateOwnerResult {
    Created,
    AlreadyExists,
}

fn create_owner_file(
    path: &Path,
    record: &ProjectWriteLeaseRecord,
) -> Result<CreateOwnerResult, ProjectLeaseError> {
    let bytes = serde_json::to_vec_pretty(record)?;
    let temporary = path.with_extension(format!("owner-{}.tmp", record.lease_id.as_raw()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let cleanup = RemoveFileOnDrop(temporary.clone());
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    // Publish a complete record without replacing an existing owner. A crash
    // during serialization cannot leave an unreadable session.lock behind.
    let result = match fs::hard_link(&temporary, path) {
        Ok(()) => Ok(CreateOwnerResult::Created),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(CreateOwnerResult::AlreadyExists)
        }
        Err(error) => Err(error.into()),
    };
    drop(cleanup);
    result
}

fn read_record(path: &Path) -> Result<ProjectWriteLeaseRecord, ProjectLeaseError> {
    read_creation_owner_record(path)
}

fn try_archive_stale_lease(
    layout: &ProjectLayout,
    path: &Path,
    expected: &ProjectWriteLeaseRecord,
    contender: ProjectLeaseId,
) -> Result<bool, ProjectLeaseError> {
    let claim_path = path.with_extension(format!("reclaim-{}", expected.lease_id.as_raw()));
    // Keep the coordination inode: unlinking it would let contenders lock different
    // files at the same path. The OS releases the lock even if recovery crashes.
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut claim = options.open(&claim_path)?;
    let claim_metadata = claim.metadata()?;
    if !claim_metadata.is_file() {
        return Err(std::io::Error::other("lease reclaim claim is not a file").into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if claim_metadata.nlink() != 1 {
            return Err(std::io::Error::other("lease reclaim claim has multiple links").into());
        }
    }
    match claim.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(false),
        Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
    }
    claim.set_len(0)?;
    claim.write_all(contender.to_string().as_bytes())?;
    claim.sync_all()?;

    let current = match read_record(path) {
        Ok(current) => current,
        Err(ProjectLeaseError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    if &current != expected {
        return Ok(false);
    }

    let directory = layout
        .resource_storage_root()
        .join("journal")
        .join("stale-leases");
    fs::create_dir_all(&directory)?;
    let archived_path = directory.join(format!(
        "{}-{}-{}.json",
        expected.lease_id.as_raw(),
        unix_ms()?,
        contender.as_raw()
    ));
    fs::rename(path, &archived_path)?;
    let archived = read_record(&archived_path)?;
    if &archived != expected {
        return Err(ProjectLeaseError::OwnershipChanged {
            expected: expected.lease_id,
            actual: archived.lease_id,
        });
    }
    let _ = fs::remove_file(heartbeat_path(path, expected.lease_id));
    drop(claim);
    Ok(true)
}

fn heartbeat_path(owner_path: &Path, lease_id: ProjectLeaseId) -> PathBuf {
    owner_path
        .parent()
        .expect("project lease path always has a parent")
        .join("journal")
        .join("lease-heartbeats")
        .join(format!("{}.json", lease_id.as_raw()))
}

#[derive(Serialize, Deserialize)]
struct LeaseHeartbeatRecord {
    version: u32,
    lease_id: ProjectLeaseId,
    heartbeat_unix_ms: u64,
}

fn write_heartbeat_if_owner(
    owner_path: &Path,
    heartbeat_path: &Path,
    expected: &ProjectWriteLeaseRecord,
    heartbeat_unix_ms: u64,
) -> Result<(), ProjectLeaseError> {
    let owner = read_record(owner_path)?;
    if &owner != expected {
        return Err(ProjectLeaseError::OwnershipChanged {
            expected: expected.lease_id,
            actual: owner.lease_id,
        });
    }

    let parent = heartbeat_path
        .parent()
        .expect("heartbeat path always has a parent");
    fs::create_dir_all(parent)?;
    let sequence = NEXT_HEARTBEAT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
    let lease_id = expected.lease_id;
    let temporary = parent.join(format!(
        ".heartbeat-{}-{}-{sequence}.tmp",
        lease_id.as_raw(),
        std::process::id()
    ));
    let bytes = serde_json::to_vec_pretty(&LeaseHeartbeatRecord {
        version: LEASE_FORMAT_VERSION,
        lease_id,
        heartbeat_unix_ms,
    })?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let cleanup = RemoveFileOnDrop(temporary.clone());
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);

    let owner = read_record(owner_path)?;
    if &owner != expected {
        return Err(ProjectLeaseError::OwnershipChanged {
            expected: lease_id,
            actual: owner.lease_id,
        });
    }
    fs::rename(&temporary, heartbeat_path)?;
    drop(cleanup);
    Ok(())
}

fn remove_owner_if_matches(path: &Path, expected: &ProjectWriteLeaseRecord) {
    if read_record(path).is_ok_and(|current| &current == expected) {
        let _ = fs::remove_file(path);
    }
}

struct RemoveFileOnDrop(PathBuf);

impl Drop for RemoveFileOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
#[derive(Default)]
struct LeaseHeartbeatTestProgress {
    waiting: bool,
    completed: u64,
    timestamp: Option<u64>,
}

struct LeaseHeartbeatWorker {
    #[cfg(test)]
    test_progress: Arc<(Mutex<LeaseHeartbeatTestProgress>, Condvar)>,
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl LeaseHeartbeatWorker {
    fn spawn(
        owner_path: PathBuf,
        heartbeat_path: PathBuf,
        expected: ProjectWriteLeaseRecord,
        interval: Duration,
        health_error: Arc<Mutex<Option<String>>>,
    ) -> std::io::Result<Self> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_stop = Arc::clone(&stop);
        #[cfg(test)]
        let test_progress = Arc::new((
            Mutex::new(LeaseHeartbeatTestProgress::default()),
            Condvar::new(),
        ));
        #[cfg(test)]
        let worker_progress = Arc::clone(&test_progress);
        let thread = std::thread::Builder::new()
            .name("cell-project-lease-heartbeat".into())
            .spawn(move || {
                loop {
                    let guard = worker_stop
                        .0
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if *guard {
                        break;
                    }
                    #[cfg(test)]
                    {
                        let mut progress = worker_progress.0.lock().unwrap();
                        progress.waiting = true;
                        worker_progress.1.notify_all();
                    }
                    let guard = match worker_stop.1.wait_timeout(guard, interval) {
                        Ok((guard, _)) => guard,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                    if *guard {
                        break;
                    }
                    #[cfg(test)]
                    {
                        worker_progress.0.lock().unwrap().waiting = false;
                    }
                    drop(guard);

                    #[cfg(test)]
                    let mut test_timestamp = None;
                    let result = unix_ms().and_then(|timestamp| {
                        #[cfg(test)]
                        {
                            test_timestamp = Some(timestamp);
                        }
                        write_heartbeat_if_owner(&owner_path, &heartbeat_path, &expected, timestamp)
                    });
                    #[cfg(test)]
                    {
                        let mut progress = worker_progress.0.lock().unwrap();
                        progress.completed += 1;
                        progress.timestamp = result.as_ref().ok().and(test_timestamp);
                        worker_progress.1.notify_all();
                    }
                    if let Err(error) = result {
                        let ownership_lost =
                            matches!(error, ProjectLeaseError::OwnershipChanged { .. });
                        let mut health = health_error
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if health.is_none() {
                            *health = Some(error.to_string());
                        }
                        if ownership_lost {
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            #[cfg(test)]
            test_progress,
            stop,
            thread: Some(thread),
        })
    }

    fn stop(&mut self) {
        {
            let mut stop = self
                .stop
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *stop = true;
            self.stop.1.notify_all();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn current_host_name() -> String {
    platform_host_name()
        .or_else(|| std::env::var("HOSTNAME").ok().and_then(normalize_host_name))
        .or_else(|| {
            std::env::var("COMPUTERNAME")
                .ok()
                .and_then(normalize_host_name)
        })
        .unwrap_or_else(|| "unknown-host".into())
}

fn normalize_host_name(value: String) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    (!value.is_empty()).then_some(value)
}

fn same_known_host(left: &str, right: &str) -> bool {
    left != "unknown-host" && right != "unknown-host" && left.eq_ignore_ascii_case(right)
}

#[cfg(unix)]
fn platform_host_name() -> Option<String> {
    let mut bytes = [0_u8; 256];
    if unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return None;
    }
    let length = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8(bytes[..length].to_vec())
        .ok()
        .and_then(normalize_host_name)
}

#[cfg(windows)]
fn platform_host_name() -> Option<String> {
    use windows::Win32::System::WindowsProgramming::GetComputerNameW;
    use windows::core::PWSTR;

    let mut buffer = [0_u16; 256];
    let mut length = buffer.len() as u32;
    unsafe { GetComputerNameW(Some(PWSTR(buffer.as_mut_ptr())), &mut length) }.ok()?;
    String::from_utf16(&buffer[..length as usize])
        .ok()
        .and_then(normalize_host_name)
}

#[cfg(not(any(unix, windows)))]
fn platform_host_name() -> Option<String> {
    None
}

#[cfg(unix)]
fn platform_process_state(process_id: u32) -> ProcessState {
    if process_id == 0 || process_id > i32::MAX as u32 {
        return ProcessState::Dead;
    }
    let result = unsafe { libc::kill(process_id as i32, 0) };
    if result != 0 {
        return classify_unix_probe_error(std::io::Error::last_os_error());
    }
    match unix_process_identity(process_id) {
        Ok(identity) => ProcessState::Alive(identity),
        Err(message) => ProcessState::Unknown(message),
    }
}

#[cfg(unix)]
fn classify_unix_probe_error(error: std::io::Error) -> ProcessState {
    match error.raw_os_error() {
        Some(libc::ESRCH) => ProcessState::Dead,
        Some(libc::EPERM) => ProcessState::Unknown("process probe was denied with EPERM".into()),
        _ => ProcessState::Unknown(format!("process probe failed: {error}")),
    }
}

#[cfg(target_os = "linux")]
fn unix_process_identity(process_id: u32) -> Result<ProcessIdentity, String> {
    let stat = fs::read_to_string(format!("/proc/{process_id}/stat"))
        .map_err(|error| format!("read process start time: {error}"))?;
    let after_command = stat
        .rfind(')')
        .and_then(|index| stat.get(index + 1..))
        .ok_or_else(|| "process stat has no command terminator".to_owned())?;
    let start_ticks = after_command
        .split_whitespace()
        .nth(19)
        .ok_or_else(|| "process stat has no start-time field".to_owned())?;
    let boot_id = fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map_err(|error| format!("read boot id: {error}"))?
        .trim()
        .to_owned();
    if boot_id.is_empty() {
        return Err("boot id is empty".into());
    }
    Ok(ProcessIdentity {
        start_token: format!("linux-proc:{start_ticks}"),
        boot_id: Some(boot_id),
    })
}

#[cfg(target_os = "macos")]
fn unix_process_identity(process_id: u32) -> Result<ProcessIdentity, String> {
    let mut info = unsafe { std::mem::zeroed::<libc::proc_bsdinfo>() };
    let expected = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let read = unsafe {
        libc::proc_pidinfo(
            process_id as i32,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            expected,
        )
    };
    if read != expected {
        return Err(format!(
            "read process start time: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(ProcessIdentity {
        start_token: format!(
            "macos-proc:{}:{}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ),
        boot_id: macos_boot_id(),
    })
}

#[cfg(target_os = "macos")]
fn macos_boot_id() -> Option<String> {
    let mut name = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    let mut boot_time = unsafe { std::mem::zeroed::<libc::timeval>() };
    let mut length = std::mem::size_of::<libc::timeval>();
    let result = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name.len() as libc::c_uint,
            (&mut boot_time as *mut libc::timeval).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0).then(|| format!("macos-boot:{}:{}", boot_time.tv_sec, boot_time.tv_usec))
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn unix_process_identity(_process_id: u32) -> Result<ProcessIdentity, String> {
    Err("process start identity is unavailable on this Unix platform".into())
}

#[cfg(windows)]
fn platform_process_state(process_id: u32) -> ProcessState {
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, STILL_ACTIVE,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::{HRESULT, Owned};

    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }
    {
        Ok(handle) => unsafe { Owned::new(handle) },
        Err(error) if error.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) => {
            return ProcessState::Unknown("process probe was denied with AccessDenied".into());
        }
        Err(error) if error.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => {
            return ProcessState::Dead;
        }
        Err(error) => return ProcessState::Unknown(format!("open process for probing: {error}")),
    };
    let mut exit_code = 0_u32;
    if let Err(error) = unsafe { GetExitCodeProcess(*handle, &mut exit_code) } {
        return ProcessState::Unknown(format!("query process exit code: {error}"));
    }
    if exit_code != STILL_ACTIVE.0 as u32 {
        return ProcessState::Dead;
    }

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if let Err(error) =
        unsafe { GetProcessTimes(*handle, &mut creation, &mut exit, &mut kernel, &mut user) }
    {
        return ProcessState::Unknown(format!("query process creation time: {error}"));
    }
    let creation_time =
        (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    ProcessState::Alive(ProcessIdentity {
        start_token: format!("windows-filetime:{creation_time}"),
        boot_id: None,
    })
}

#[cfg(not(any(unix, windows)))]
fn platform_process_state(_process_id: u32) -> ProcessState {
    ProcessState::Unknown("process probing is unavailable on this platform".into())
}

fn unix_ms() -> Result<u64, ProjectLeaseError> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ProjectLeaseError::Clock)?
        .as_millis();
    u64::try_from(millis).map_err(|_| ProjectLeaseError::Clock)
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectLeaseError {
    #[error("project is already held by {0:?}")]
    Busy(Box<ProjectWriteLeaseRecord>),
    #[error("project lease I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("project lease JSON failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("system clock cannot represent a project lease timestamp")]
    Clock,
    #[error("current process identity is unavailable: {0}")]
    ProcessIdentity(String),
    #[error("project lease remained contended after {attempts} attempts")]
    Contention { attempts: usize },
    #[error("project lease ownership changed from {expected} to {actual}")]
    OwnershipChanged {
        expected: ProjectLeaseId,
        actual: ProjectLeaseId,
    },
    #[error("project lease heartbeat worker could not start: {0}")]
    HeartbeatWorker(String),
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Barrier, atomic::AtomicUsize};
    use std::time::Instant;

    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use db::{ProjectManifest, ProjectWorkspace};

    use super::*;

    const STALE_PID: u32 = 900_001;

    #[cfg(windows)]
    #[test]
    #[ignore = "subprocess helper for windows_stale_lease_can_be_recovered"]
    fn windows_child_owner() {
        let Ok(root) = std::env::var("CELL_LEASE_TEST_ROOT") else {
            return;
        };
        let workspace = ProjectWorkspace::open(&root).unwrap();
        let _lease =
            ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)
                .unwrap();
        fs::write(Path::new(&root).join("owner-ready"), b"ready").unwrap();
        loop {
            std::thread::park();
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_stale_lease_can_be_recovered() {
        struct ChildOwner(std::process::Child);
        impl Drop for ChildOwner {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let (_temporary, workspace, project) = fixture();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lease::tests::windows_child_owner", "--ignored"])
            .env("CELL_LEASE_TEST_ROOT", workspace.layout().root())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut owner = ChildOwner(child);
        let ready = workspace.layout().root().join("owner-ready");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            assert!(Instant::now() < deadline, "child did not acquire its lease");
            assert!(
                owner.0.try_wait().unwrap().is_none(),
                "child exited before acquiring its lease"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        owner.0.kill().unwrap();
        owner.0.wait().unwrap();
        let path = workspace.layout().resource_storage_root().join(LEASE_FILE);
        let previous = read_record(&path).unwrap();
        let recovered = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
        assert_ne!(previous.lease_id, recovered.record().lease_id);
    }

    struct FakeProcessProbe {
        current: ProcessIdentity,
        states: BTreeMap<u32, ProcessState>,
        calls: AtomicUsize,
    }

    impl FakeProcessProbe {
        fn new(states: impl IntoIterator<Item = (u32, ProcessState)>) -> Self {
            Self {
                current: identity("current"),
                states: states.into_iter().collect(),
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl ProcessProbe for FakeProcessProbe {
        fn current_identity(&self) -> Result<ProcessIdentity, String> {
            Ok(self.current.clone())
        }

        fn process_state(&self, process_id: u32) -> ProcessState {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.states
                .get(&process_id)
                .cloned()
                .unwrap_or_else(|| ProcessState::Alive(self.current.clone()))
        }
    }

    fn identity(token: &str) -> ProcessIdentity {
        let token = token.bytes().fold(0_u64, |value, byte| {
            value.wrapping_mul(31).wrapping_add(u64::from(byte))
        });
        #[cfg(target_os = "macos")]
        {
            ProcessIdentity {
                start_token: format!("macos-proc:{token}:0"),
                boot_id: Some("macos-boot:1:0".into()),
            }
        }
        #[cfg(target_os = "linux")]
        {
            ProcessIdentity {
                start_token: format!("linux-proc:{token}"),
                boot_id: Some("00000000-0000-0000-0000-000000000001".into()),
            }
        }
        #[cfg(windows)]
        {
            ProcessIdentity {
                start_token: format!("windows-filetime:{token}"),
                boot_id: None,
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        {
            ProcessIdentity {
                start_token: token.to_string(),
                boot_id: None,
            }
        }
    }

    fn fixture() -> (tempfile::TempDir, ProjectWorkspace, ProjectId) {
        let temporary = tempfile::tempdir().unwrap();
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let root = temporary.path().join("Demo.cell");
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Demo")).unwrap();
        (temporary, workspace, project)
    }

    fn record(
        ids: &mut SequenceIdGenerator,
        project: ProjectId,
        host: &str,
        process_id: u32,
        process_identity: Option<ProcessIdentity>,
    ) -> ProjectWriteLeaseRecord {
        ProjectWriteLeaseRecord {
            version: LEASE_FORMAT_VERSION,
            lease_id: ids.generate(),
            project_id: project,
            host: host.into(),
            process_id,
            process_start_token: process_identity
                .as_ref()
                .map(|identity| identity.start_token.clone()),
            boot_id: process_identity.and_then(|identity| identity.boot_id),
            created_unix_ms: 1,
            heartbeat_unix_ms: 1,
        }
    }

    fn write_record(path: &Path, record: &ProjectWriteLeaseRecord) {
        fs::write(path, serde_json::to_vec_pretty(record).unwrap()).unwrap();
    }

    fn acquire_with_fake(
        layout: &ProjectLayout,
        project: ProjectId,
        host: &str,
        probe: &FakeProcessProbe,
    ) -> Result<ProjectWriteLease, ProjectLeaseError> {
        ProjectWriteLease::acquire_with_probe(
            layout,
            project,
            host.into(),
            probe,
            Some(Duration::from_secs(60)),
        )
    }

    #[test]
    fn lease_is_exclusive_and_released_by_owner() {
        let (_temporary, workspace, project) = fixture();

        let lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
        assert!(matches!(
            ProjectWriteLease::acquire(workspace.layout(), project),
            Err(ProjectLeaseError::Busy(_))
        ));
        let path = lease.path().to_owned();
        drop(lease);
        assert!(!path.exists());
        assert!(ProjectWriteLease::acquire(workspace.layout(), project).is_ok());
    }

    #[test]
    fn confirmed_dead_same_host_lease_is_archived_and_replaced() {
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(100);
        let host = "host-a";
        let stale = record(&mut ids, project, host, STALE_PID, Some(identity("old")));
        let path = workspace.layout().resource_storage_root().join(LEASE_FILE);
        write_record(&path, &stale);
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Dead)]);

        let lease = acquire_with_fake(workspace.layout(), project, host, &probe).unwrap();

        assert_ne!(lease.record().lease_id, stale.lease_id);
        let archived = fs::read_dir(
            workspace
                .layout()
                .resource_storage_root()
                .join("journal/stale-leases"),
        )
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|entry| read_record(&entry.path()).ok())
        .collect::<Vec<_>>();
        assert_eq!(archived, vec![stale]);
    }

    #[cfg(unix)]
    #[test]
    fn unix_eperm_does_not_steal_live_lease() {
        assert!(matches!(
            classify_unix_probe_error(std::io::Error::from_raw_os_error(libc::EPERM)),
            ProcessState::Unknown(_)
        ));
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(200);
        let host = "host-a";
        let existing = record(&mut ids, project, host, STALE_PID, Some(identity("old")));
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Unknown("EPERM".into()))]);

        assert!(matches!(
            acquire_with_fake(workspace.layout(), project, host, &probe),
            Err(ProjectLeaseError::Busy(record)) if record.lease_id == existing.lease_id
        ));
    }

    #[test]
    fn unknown_process_state_keeps_lease_busy() {
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(300);
        let host = "host-a";
        let existing = record(&mut ids, project, host, STALE_PID, Some(identity("old")));
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let probe =
            FakeProcessProbe::new([(STALE_PID, ProcessState::Unknown("probe failed".into()))]);

        assert!(matches!(
            acquire_with_fake(workspace.layout(), project, host, &probe),
            Err(ProjectLeaseError::Busy(record)) if record.lease_id == existing.lease_id
        ));
    }

    #[test]
    fn lease_pid_reuse_does_not_match_old_owner() {
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(400);
        let host = "host-a";
        let existing = record(&mut ids, project, host, STALE_PID, Some(identity("old")));
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Alive(identity("reused")))]);

        let lease = acquire_with_fake(workspace.layout(), project, host, &probe).unwrap();
        assert_ne!(lease.record().lease_id, existing.lease_id);
    }

    #[test]
    fn unknown_lease_version_is_rejected_without_overwriting_it() {
        let (_temporary, workspace, project) = fixture();
        let path = workspace.layout().resource_storage_root().join(LEASE_FILE);
        let bytes=serde_json::to_vec(&serde_json::json!({"version":2,"lease_id":SequenceIdGenerator::new(500).generate::<ProjectLeaseId>(),"project_id":project,"host":"host-a","process_id":STALE_PID,"created_unix_ms":1,"heartbeat_unix_ms":1})).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(read_record(&path).is_err());
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Dead)]);
        assert!(acquire_with_fake(workspace.layout(), project, "host-a", &probe).is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(probe.calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn weak_current_identity_is_not_reclaimed() {
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(600);
        let existing = record(&mut ids, project, "host-a", STALE_PID, None);
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Dead)]);

        assert!(matches!(
            acquire_with_fake(workspace.layout(), project, "host-a", &probe),
            Err(ProjectLeaseError::Busy(record)) if record.lease_id == existing.lease_id
        ));
        assert_eq!(probe.calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn remote_host_lease_is_not_probed_locally() {
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(700);
        let existing = record(
            &mut ids,
            project,
            "remote-host",
            STALE_PID,
            Some(identity("old")),
        );
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let probe = FakeProcessProbe::new([(STALE_PID, ProcessState::Dead)]);

        assert!(matches!(
            acquire_with_fake(workspace.layout(), project, "local-host", &probe),
            Err(ProjectLeaseError::Busy(record)) if record.lease_id == existing.lease_id
        ));
        assert_eq!(probe.calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn concurrent_stale_lease_recovery_has_one_winner() {
        const CONTENDERS: usize = 8;
        let (_temporary, workspace, project) = fixture();
        let mut ids = SequenceIdGenerator::new(800);
        let host = "host-a";
        let existing = record(&mut ids, project, host, STALE_PID, Some(identity("old")));
        write_record(
            &workspace.layout().resource_storage_root().join(LEASE_FILE),
            &existing,
        );
        let layout = Arc::new(workspace.layout().clone());
        let probe = Arc::new(FakeProcessProbe::new([(STALE_PID, ProcessState::Dead)]));
        let barrier = Arc::new(Barrier::new(CONTENDERS));
        let contenders = (0..CONTENDERS)
            .map(|_| {
                let layout = Arc::clone(&layout);
                let probe = Arc::clone(&probe);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    acquire_with_fake(&layout, project, host, &probe)
                })
            })
            .collect::<Vec<_>>();
        let results = contenders
            .into_iter()
            .map(|contender| contender.join().unwrap())
            .collect::<Vec<_>>();

        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .filter(|result| result.is_err())
                .all(|result| {
                    matches!(
                        result,
                        Err(ProjectLeaseError::Busy(_) | ProjectLeaseError::Contention { .. })
                    )
                })
        );
        let archive_count = fs::read_dir(
            workspace
                .layout()
                .resource_storage_root()
                .join("journal/stale-leases"),
        )
        .unwrap()
        .filter_map(Result::ok)
        .count();
        assert_eq!(archive_count, 1);
    }

    #[test]
    fn heartbeat_worker_updates_sidecar() {
        let (_temporary, workspace, project) = fixture();
        let probe = FakeProcessProbe::new([]);
        let lease = ProjectWriteLease::acquire_with_probe(
            workspace.layout(),
            project,
            "host-a".into(),
            &probe,
            Some(Duration::from_secs(60)),
        )
        .unwrap();
        let worker = lease.heartbeat_worker.as_ref().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let stop = loop {
            let (progress, timed_out) = worker
                .test_progress
                .1
                .wait_timeout_while(
                    worker.test_progress.0.lock().unwrap(),
                    deadline.saturating_duration_since(Instant::now()),
                    |progress| !progress.waiting,
                )
                .unwrap();
            assert!(
                !timed_out.timed_out(),
                "heartbeat worker did not enter its wait"
            );
            drop(progress);
            let stop = worker.stop.0.lock().unwrap();
            if worker.test_progress.0.lock().unwrap().waiting {
                break stop;
            }
            // A spurious wake may have started a write before we acquired the
            // real gate. Wait for its next idle point, within the same bound.
            drop(stop);
        };

        // The real wait mutex now excludes an active worker write. Install a
        // known old sidecar without relying on wall-clock granularity, then
        // wake this exact worker and await its actual write completion.
        write_heartbeat_if_owner(
            &lease.path,
            &lease.heartbeat_path,
            lease.creation_cleanup_identity.as_ref().unwrap(),
            0,
        )
        .unwrap();
        let completed = worker.test_progress.0.lock().unwrap().completed;
        worker.stop.1.notify_one();
        drop(stop);
        let (progress, timed_out) = worker
            .test_progress
            .1
            .wait_timeout_while(
                worker.test_progress.0.lock().unwrap(),
                deadline.saturating_duration_since(Instant::now()),
                |progress| progress.completed == completed,
            )
            .unwrap();
        assert!(
            !timed_out.timed_out(),
            "heartbeat worker did not complete a write"
        );
        let written_timestamp = progress
            .timestamp
            .expect("worker heartbeat write must succeed");
        drop(progress);
        let latest: LeaseHeartbeatRecord =
            serde_json::from_slice(&fs::read(&lease.heartbeat_path).unwrap()).unwrap();
        assert_eq!(latest.version, LEASE_FORMAT_VERSION);
        assert_eq!(latest.lease_id, lease.record.lease_id);
        assert_eq!(latest.heartbeat_unix_ms, written_timestamp);
        assert!(latest.heartbeat_unix_ms > 0);
        assert!(lease.health_error().is_none());
    }

    #[test]
    fn heartbeat_worker_interval_completes_without_manual_notification() {
        let (_temporary, workspace, project) = fixture();
        let probe = FakeProcessProbe::new([]);
        let lease = ProjectWriteLease::acquire_with_probe(
            workspace.layout(),
            project,
            "host-a".into(),
            &probe,
            Some(Duration::from_millis(10)),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let worker = lease.heartbeat_worker.as_ref().unwrap();
        // No stop.notify here: only the worker's interval (or a permitted
        // Condvar wake) can reach this real write completion. Acquisition's
        // initial sidecar write does not increment the worker-only counter.
        let (progress, timed_out) = worker
            .test_progress
            .1
            .wait_timeout_while(
                worker.test_progress.0.lock().unwrap(),
                deadline.saturating_duration_since(Instant::now()),
                |progress| progress.completed == 0,
            )
            .unwrap();
        assert!(
            !timed_out.timed_out(),
            "heartbeat timer did not complete a write"
        );
        let written_timestamp = progress
            .timestamp
            .expect("timer heartbeat write must succeed");
        drop(progress);
        let latest: LeaseHeartbeatRecord =
            serde_json::from_slice(&fs::read(&lease.heartbeat_path).unwrap()).unwrap();
        assert_eq!(latest.version, LEASE_FORMAT_VERSION);
        assert_eq!(latest.lease_id, lease.record.lease_id);
        // A subsequent genuine timer tick may replace the sidecar before this
        // read; both records still belong to this exact lease.
        assert!(latest.heartbeat_unix_ms >= written_timestamp);
        assert!(written_timestamp > 0);
        assert!(lease.health_error().is_none());
    }

    #[test]
    fn heartbeat_and_drop_do_not_overwrite_or_delete_replaced_owner() {
        let (_temporary, workspace, project) = fixture();
        let probe = FakeProcessProbe::new([]);
        let lease = ProjectWriteLease::acquire_with_probe(
            workspace.layout(),
            project,
            "host-a".into(),
            &probe,
            Some(Duration::from_millis(10)),
        )
        .unwrap();
        let mut ids = SequenceIdGenerator::new(10_000);
        let replacement = record(
            &mut ids,
            project,
            "host-a",
            std::process::id(),
            Some(identity("replacement")),
        );
        write_record(lease.path(), &replacement);

        let deadline = Instant::now() + Duration::from_secs(2);
        while lease.health_error().is_none() {
            assert!(Instant::now() < deadline, "ownership loss was not reported");
            std::thread::yield_now();
        }
        assert_eq!(read_record(lease.path()).unwrap(), replacement);
        let owner_path = lease.path().to_owned();
        drop(lease);
        assert_eq!(read_record(&owner_path).unwrap(), replacement);
        fs::remove_file(owner_path).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "lease_process_tests.rs"]
mod process_tests;
