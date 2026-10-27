//! Native 真实子进程租约验收。子进程仅由本测试启动、停止；所有证据保留在专用目录。
use super::*;
use cell_id::SequenceIdGenerator;
use db::{ProjectManifest, ProjectWorkspace};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const ROOT_ENV: &str = "CELL_R3D_LEASE_PROCESS_ROOT";
const EVIDENCE_ROOT: &str =
    "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3d-core-faults";

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn write_json(path: &Path, value: &impl Serialize) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

#[test]
#[ignore = "仅由 native_process_owner_takeover_and_stale_handle_fencing 启动"]
fn native_process_owner_child() {
    let root = PathBuf::from(std::env::var_os(ROOT_ENV).expect("controlled child root"));
    let workspace = ProjectWorkspace::open(root.join("Process.cell")).unwrap();
    let mut lease =
        ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id).unwrap();
    // 只暂停本实例的 worker，保留正式 acquire 生成的完整 owner 与心跳。
    // 父进程将等待超过默认心跳间隔，证明进程身份优先于慢心跳。
    lease.heartbeat_worker.take().unwrap().stop();
    write_json(&root.join("child-owner.json"), lease.record());
    fs::write(
        root.join("child-ready"),
        b"worker stopped; actual owner alive",
    )
    .unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
fn native_process_owner_takeover_and_stale_handle_fencing() {
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let root = PathBuf::from(EVIDENCE_ROOT).join(format!(
        "lease-process-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    fs::create_dir_all(&root).unwrap();
    let workspace = ProjectWorkspace::create(
        root.join("Process.cell"),
        ProjectManifest::new(project, "Process"),
    )
    .unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "lease::process_tests::native_process_owner_child",
            "--ignored",
            "--nocapture",
        ])
        .env(ROOT_ENV, &root)
        .stdout(Stdio::from(
            fs::File::create(root.join("child.stdout.log")).unwrap(),
        ))
        .stderr(Stdio::from(
            fs::File::create(root.join("child.stderr.log")).unwrap(),
        ))
        .spawn()
        .unwrap();
    let mut child = OwnedChild(child);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !root.join("child-ready").exists() {
        assert!(
            Instant::now() < deadline,
            "child ready timeout; evidence: {}",
            root.display()
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "controlled child exited early"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let path = workspace.layout().resource_storage_root().join(LEASE_FILE);
    let original_bytes = fs::read(&path).unwrap();
    let old = read_record(&path).unwrap();
    let child_receipt: ProjectWriteLeaseRecord =
        serde_json::from_slice(&fs::read(root.join("child-owner.json")).unwrap()).unwrap();
    assert_eq!(old, child_receipt);
    assert_eq!(old.version, LEASE_FORMAT_VERSION);
    assert_eq!(old.project_id, project);
    assert_eq!(old.process_id, child.0.id());
    assert!(same_known_host(&old.host, &current_host_name()));
    assert!(old.created_unix_ms > 0);
    assert_eq!(old.created_unix_ms, old.heartbeat_unix_ms);
    match platform_process_state(child.0.id()) {
        ProcessState::Alive(identity) => assert_eq!(old.process_identity(), Some(identity)),
        other => panic!("actual child identity unavailable: {other:?}"),
    }
    let old_heartbeat_path = heartbeat_path(&path, old.lease_id);
    let heartbeat_before = fs::read(&old_heartbeat_path).unwrap();
    std::thread::sleep(HEARTBEAT_INTERVAL + Duration::from_millis(100));
    assert!(child.0.try_wait().unwrap().is_none());
    assert_eq!(fs::read(&old_heartbeat_path).unwrap(), heartbeat_before);
    match ProjectWriteLease::acquire(workspace.layout(), project) {
        Err(ProjectLeaseError::Busy(owner)) => assert_eq!(*owner, old),
        _ => panic!("alive actual owner must remain Busy despite stopped heartbeat"),
    }
    assert_eq!(fs::read(&path).unwrap(), original_bytes);
    fs::write(
        root.join("alive-busy-confirmed"),
        b"actual child alive; unchanged heartbeat and complete owner",
    )
    .unwrap();

    // 只终止此测试持有的 Child；wait 后才请求正式接管，绝不手删 session.lock。
    child.0.kill().unwrap();
    let status = child.0.wait().unwrap();
    fs::write(root.join("child-exit.txt"), status.to_string()).unwrap();
    assert!(matches!(
        platform_process_state(old.process_id),
        ProcessState::Dead
    ));
    let mut replacement = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    assert_ne!(replacement.record().lease_id, old.lease_id);
    assert_eq!(replacement.record().process_id, std::process::id());
    let replacement_owner = read_record(&path).unwrap();
    assert_eq!(replacement_owner, *replacement.record());
    write_json(&root.join("replacement-owner.json"), &replacement_owner);
    let archives = fs::read_dir(
        workspace
            .layout()
            .resource_storage_root()
            .join("journal/stale-leases"),
    )
    .unwrap()
    .map(|entry| read_record(&entry.unwrap().path()).unwrap())
    .collect::<Vec<_>>();
    assert_eq!(archives, vec![old.clone()]);
    replacement.heartbeat().unwrap();
    assert!(replacement.health_error().is_none());
    assert!(
        matches!(ProjectWriteLease::acquire(workspace.layout(), project), Err(ProjectLeaseError::Busy(owner)) if *owner == replacement_owner)
    );

    // 被杀进程无法再运行 Drop；以其原真实 token 构造无 worker 的测试句柄，
    // 单独验 heartbeat/Drop fence，不声称这是被杀子进程继续执行。
    let mut stale = ProjectWriteLease {
        path: path.clone(),
        heartbeat_path: old_heartbeat_path,
        record: old.clone(),
        heartbeat_worker: None,
        health_error: Arc::new(Mutex::new(None)),
        cleanup_on_drop: true,
        creation_cleanup_identity: Some(old),
    };
    assert!(
        matches!(stale.heartbeat(), Err(ProjectLeaseError::OwnershipChanged { expected, actual })
        if expected == stale.record().lease_id && actual == replacement_owner.lease_id)
    );
    drop(stale);
    assert_eq!(read_record(&path).unwrap(), replacement_owner);
    replacement.heartbeat().unwrap();
    assert!(replacement.health_error().is_none());
    fs::write(
        root.join("stale-fence-confirmed"),
        b"old token heartbeat refused; Drop preserved complete replacement owner",
    )
    .unwrap();
    drop(replacement);
    assert!(!path.exists());
    fs::write(
        root.join("completed"),
        b"real child ownership / alive Busy / killed takeover / stale handle fencing",
    )
    .unwrap();
}

/// 活 PID 上的损坏记录负例；只注入非法持久字段，不声称发生真实 PID reuse。
#[test]
fn native_live_pid_malformed_identity_is_not_takeover_evidence() {
    let root = PathBuf::from(EVIDENCE_ROOT).join(format!(
        "lease-malformed-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    fs::create_dir_all(&root).unwrap();
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace = ProjectWorkspace::create(
        root.join("Malformed.cell"),
        ProjectManifest::new(project, "Malformed"),
    )
    .unwrap();
    let mut lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    lease.heartbeat_worker.take().unwrap().stop();
    let original = lease.record().clone();
    write_json(&root.join("actual-owner.json"), &original);
    let mut variants = Vec::new();
    for token in [
        None,
        Some(""),
        Some("not-a-process-start-token"),
        Some("macos-proc:not-a-number:0"),
        Some("macos-proc:1:1000000"),
        Some("linux-proc:not-a-number"),
        Some("windows-filetime:not-a-number"),
    ] {
        let mut invalid = original.clone();
        invalid.process_start_token = token.map(str::to_owned);
        variants.push(invalid);
    }
    let mut invalid_boot = original.clone();
    invalid_boot.boot_id = Some("not-a-boot-identity".into());
    variants.push(invalid_boot);
    for (index, invalid) in variants.iter().enumerate() {
        let bytes = serde_json::to_vec_pretty(invalid).unwrap();
        fs::write(lease.path(), &bytes).unwrap();
        fs::write(root.join(format!("invalid-{index}.json")), &bytes).unwrap();
        match ProjectWriteLease::acquire(workspace.layout(), project) {
            Err(ProjectLeaseError::Busy(owner)) => assert_eq!(owner.as_ref(), invalid),
            _ => panic!("malformed identity variant {index} must not prove dead/reused owner"),
        }
        assert_eq!(fs::read(lease.path()).unwrap(), bytes);
    }
    // 恢复原测试对象身份，避免把故意损坏的 owner 留给正常 Drop。
    write_json(lease.path(), &original);
    let path = lease.path().to_owned();
    drop(lease);
    assert!(!path.exists());
    assert!(
        !workspace
            .layout()
            .resource_storage_root()
            .join("journal/stale-leases")
            .exists()
    );
    fs::write(
        root.join("completed"),
        b"8 malformed actual-live-PID variants retained; no actual PID reuse claimed",
    )
    .unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn macos_same_start_optional_boot_loss_is_not_pid_reuse() {
    let actual = SystemProcessProbe.current_identity().unwrap();
    let mut without_boot = actual.clone();
    without_boot.boot_id = None;
    assert!(actual.is_supported());
    assert!(without_boot.is_supported());
    assert!(!actual.proves_different_from(&without_boot));
    assert!(!without_boot.proves_different_from(&actual));
    let mut different_start = without_boot.clone();
    different_start.start_token = "macos-proc:1:0".into();
    assert_ne!(different_start.start_token, actual.start_token);
    assert!(different_start.proves_different_from(&actual));
}

/// 同 lease ID 不足以证明完整 owner 未被替换；此处为确定性的字段损坏注入。
#[test]
fn same_lease_id_changed_owner_cannot_heartbeat_archive_or_cleanup() {
    let root = PathBuf::from(EVIDENCE_ROOT).join(format!(
        "lease-full-owner-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    fs::create_dir_all(&root).unwrap();
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace = ProjectWorkspace::create(
        root.join("FullOwner.cell"),
        ProjectManifest::new(project, "FullOwner"),
    )
    .unwrap();
    let mut lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    lease.heartbeat_worker.take().unwrap().stop();
    let original = lease.record().clone();
    let heartbeat_before = fs::read(&lease.heartbeat_path).unwrap();
    let mut variants = Vec::new();
    let mut changed = original.clone();
    changed.host.push_str("-changed");
    variants.push(changed);
    let mut changed = original.clone();
    changed.process_id = original.process_id.saturating_add(1);
    variants.push(changed);
    let mut changed = original.clone();
    changed.process_start_token = Some("malformed-injected-token".into());
    variants.push(changed);
    let mut changed = original.clone();
    changed.boot_id = Some("malformed-injected-boot".into());
    variants.push(changed);
    let mut changed = original.clone();
    changed.created_unix_ms += 1;
    variants.push(changed);
    let mut changed = original.clone();
    changed.heartbeat_unix_ms += 1;
    variants.push(changed);
    let mut changed = original.clone();
    changed.project_id = ids.generate();
    variants.push(changed);
    for (index, changed) in variants.iter().enumerate() {
        assert_eq!(changed.lease_id, original.lease_id);
        write_json(lease.path(), changed);
        write_json(&root.join(format!("changed-{index}.json")), changed);
        assert!(matches!(
            lease.heartbeat(),
            Err(ProjectLeaseError::OwnershipChanged { .. })
        ));
        assert_eq!(fs::read(&lease.heartbeat_path).unwrap(), heartbeat_before);
        assert!(
            !try_archive_stale_lease(workspace.layout(), lease.path(), &original, ids.generate())
                .unwrap()
        );
        assert_eq!(read_record(lease.path()).unwrap(), *changed);
    }
    let retained = variants.last().unwrap();
    let path = lease.path().to_owned();
    drop(lease);
    assert_eq!(read_record(&path).unwrap(), *retained);
    assert!(
        !workspace
            .layout()
            .resource_storage_root()
            .join("journal/stale-leases")
            .exists()
    );
    fs::write(
        root.join("completed"),
        b"7 same-ID full-owner mutations: heartbeat/archive/Drop refused",
    )
    .unwrap();
}
