//! Cold admission probes over a real accepted and flushed single-frame project.
//! These are test-only CAS/HEAD mutations, not GUI authoring or a publication plan.
use super::*;
use crate::reference_format as refs;
use std::{fs, path::Path};

struct OriginalHeartbeatSampling {
    temporary_prefix: String,
}
impl OriginalHeartbeatSampling {
    fn for_owner(lease: crate::lease::ProjectLeaseId, process_id: u32) -> Self {
        Self {
            temporary_prefix: format!(".heartbeat-{}-{process_id}-", lease.as_raw()),
        }
    }
    fn read_active(root: &Path) -> Self {
        let owner: crate::lease::ProjectWriteLeaseRecord =
            serde_json::from_slice(&fs::read(root.join(".cell/session.lock")).unwrap()).unwrap();
        assert_eq!(owner.version, 1);
        assert_eq!(owner.process_id, std::process::id());
        Self::for_owner(owner.lease_id, owner.process_id)
    }
    fn matches(&self, relative: &Path) -> bool {
        if relative.parent() != Some(Path::new(".cell/journal/lease-heartbeats")) {
            return false;
        }
        let Some(sequence) = relative
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(&self.temporary_prefix))
            .and_then(|n| n.strip_suffix(".tmp"))
        else {
            return false;
        };
        sequence
            .parse::<u64>()
            .is_ok_and(|n| n.to_string() == sequence)
    }
    fn skip_entry(&self, root: &Path, entry: &fs::DirEntry) -> bool {
        if !self.matches(entry.path().strip_prefix(root).unwrap()) {
            return false;
        }
        // 正式原子写临时文件可能在枚举后即rename；不读取partial JSON，也不吞掉其它错误。
        match entry.file_type() {
            Ok(kind) => assert!(kind.is_file(), "heartbeat temporary must be a regular file"),
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
        }
        true
    }
}

fn copy_original_tree(source: &Path, destination: &Path) {
    fn copy(root: &Path, source: &Path, destination: &Path, sampling: &OriginalHeartbeatSampling) {
        fs::create_dir_all(destination).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            if sampling.skip_entry(root, &entry) {
                continue;
            }
            let kind = entry.file_type().unwrap();
            let target = destination.join(entry.file_name());
            if kind.is_dir() {
                copy(root, &entry.path(), &target, sampling);
            } else if kind.is_file() {
                fs::copy(entry.path(), target).unwrap();
            } else {
                panic!("unexpected non-file fixture entry: {:?}", entry.path());
            }
        }
    }
    copy(
        source,
        source,
        destination,
        &OriginalHeartbeatSampling::read_active(source),
    );
}

fn snapshot_tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    snapshot_tree_with_original_sampling(root, None)
}
fn snapshot_original_tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    snapshot_tree_with_original_sampling(root, Some(&OriginalHeartbeatSampling::read_active(root)))
}
fn snapshot_tree_with_original_sampling(
    root: &Path,
    sampling: Option<&OriginalHeartbeatSampling>,
) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(
        root: &Path,
        dir: &Path,
        files: &mut BTreeMap<PathBuf, Vec<u8>>,
        sampling: Option<&OriginalHeartbeatSampling>,
    ) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if sampling.is_some_and(|s| s.skip_entry(root, &entry)) {
                continue;
            }
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                visit(root, &entry.path(), files, sampling);
            } else if kind.is_file() {
                files.insert(
                    entry.path().strip_prefix(root).unwrap().to_owned(),
                    fs::read(entry.path()).unwrap(),
                );
            } else {
                panic!("unexpected non-file fixture entry: {:?}", entry.path());
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files, sampling);
    files
}

#[test]
fn heartbeat_temporary_sampling_accepts_only_exact_active_source_name() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(0x716e1000);
    let lease: crate::lease::ProjectLeaseId = ids.generate();
    let other: crate::lease::ProjectLeaseId = ids.generate();
    let pid = std::process::id();
    let sampling = OriginalHeartbeatSampling::for_owner(lease, pid);
    let name = format!(".heartbeat-{}-{pid}-42.tmp", lease.as_raw());
    let valid = Path::new(".cell/journal/lease-heartbeats").join(&name);
    assert!(sampling.matches(&valid));
    for wrong in [
        PathBuf::from(&name),
        Path::new("Assets").join(&name),
        Path::new(".cell/journal/lease-heartbeats")
            .join(format!(".heartbeat-{}-{pid}-42.tmp", other.as_raw())),
        Path::new(".cell/journal/lease-heartbeats").join(format!(
            ".heartbeat-{}-{}-42.tmp",
            lease.as_raw(),
            pid + 1
        )),
    ] {
        assert!(!sampling.matches(&wrong));
    }
    for sequence in [
        "",
        "-1",
        "+1",
        "042",
        "1.tmp",
        "18446744073709551616",
        "text",
    ] {
        let wrong = Path::new(".cell/journal/lease-heartbeats").join(format!(
            ".heartbeat-{}-{pid}-{sequence}.tmp",
            lease.as_raw()
        ));
        assert!(!sampling.matches(&wrong));
    }
}

// 原fixture仍持有活writer；其租约心跳是运行投影，不是作者修改。
// 路径集合、完整lease身份与其余所有文件仍严格比较，只允许同lease时间前进。
fn assert_original_author_files_unchanged(
    before: &BTreeMap<PathBuf, Vec<u8>>,
    after: &BTreeMap<PathBuf, Vec<u8>>,
) {
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (path, original) in before {
        let actual = &after[path];
        if path.parent() == Some(Path::new(".cell/journal/lease-heartbeats"))
            && path.extension() == Some(std::ffi::OsStr::new("json"))
        {
            let mut original: serde_json::Value = serde_json::from_slice(original).unwrap();
            let mut actual: serde_json::Value = serde_json::from_slice(actual).unwrap();
            assert_eq!(original["version"], serde_json::json!(1));
            let lease: crate::lease::ProjectLeaseId =
                serde_json::from_value(original["lease_id"].clone()).unwrap();
            assert_eq!(
                path.file_stem().unwrap().to_str().unwrap(),
                lease.as_raw().to_string()
            );

            let before_ms = original
                .as_object_mut()
                .unwrap()
                .remove("heartbeat_unix_ms")
                .unwrap()
                .as_u64()
                .unwrap();
            let after_ms = actual
                .as_object_mut()
                .unwrap()
                .remove("heartbeat_unix_ms")
                .unwrap()
                .as_u64()
                .unwrap();
            assert!(
                after_ms >= before_ms,
                "lease heartbeat must be monotonic: {path:?}"
            );
            assert_eq!(
                actual, original,
                "complete heartbeat identity must stay fixed: {path:?}"
            );
        } else {
            assert_eq!(
                actual, original,
                "test tamper must not touch original author file: {path:?}"
            );
        }
    }
}

async fn open_readonly(root: &Path) -> Result<Session, ProjectResourceSessionError> {
    ProjectResourceSession::open_with_domains(
        FaultFs::new(root),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(Adapter)],
        None,
    )
    .await
}

#[derive(Clone, Copy)]
enum Tamper {
    OmitAll,
    ExtraMissingDiff,
}

async fn probe(tamper: Tamper) {
    let mut fixture = Fixture::new().await;
    let request = fixture.request(fixture.a, 1).await;
    fixture.accept(&request).await;
    fixture.session.flush_recovery().await.unwrap();
    let runtime = fixture.session.reference.as_ref().unwrap();
    let mut head = runtime.head.head.clone();
    assert_eq!(
        head.root_view.last_sequence,
        head.root_view.covered_sequence + 1
    );
    let original_ref = head.root_view.wal_tip.clone().unwrap();
    let mut frame: refs::WalFrame = refs::read_mixed(
        &fixture.session.storage,
        &refs::ObjectBatch::default(),
        &original_ref,
        head.project,
        refs::Role::WalFrame,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    assert!(!frame.new_objects.is_empty());
    assert_eq!(frame.sequence, head.root_view.last_sequence);
    assert_eq!(frame.epoch, head.root_view.wal_epoch);

    let artifact_root =
        Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r2b-closure/tests");
    fs::create_dir_all(artifact_root).unwrap();
    let copies = tempfile::tempdir_in(artifact_root).unwrap().keep();
    let normal = copies.join("normal.cell");
    let altered = copies.join("tampered.cell");
    println!("R2b cold admission artifacts: {}", copies.display());
    let original_files = snapshot_original_tree(&fixture.root);
    copy_original_tree(&fixture.root, &normal);
    copy_original_tree(&fixture.root, &altered);
    let baseline = open_readonly(&normal)
        .await
        .expect("unmodified clone must cold-open");
    assert_eq!(baseline.edit_cursor(), fixture.session.edit_cursor());
    drop(baseline);

    match tamper {
        Tamper::OmitAll => frame.new_objects.clear(),
        Tamper::ExtraMissingDiff => {
            // Full, syntactically valid identity, with no corresponding CAS object.
            let digest = BlobId::for_bytes(b"R2b missing orphan Diff test object");
            let hex = digest.hex();
            assert!(
                !altered
                    .join(".cell/objects")
                    .join(&hex[..2])
                    .join(&hex)
                    .exists()
            );
            frame.new_objects.push(refs::ObjectRef {
                role: refs::Role::Diff,
                version: refs::VERSION,
                project: head.project,
                digest,
                length: 37,
            });
        }
    }
    let mut batch = refs::ObjectBatch::default();
    let replacement = batch
        .put(
            head.project,
            refs::Role::WalFrame,
            &frame,
            &mut refs::Budget::cold(),
        )
        .unwrap();
    batch
        .persist(&FaultFs::new(&altered), &mut refs::Budget::cold())
        .await
        .unwrap();
    let info = format!(
        "case={case}\noriginal_frame={original_ref:?}\nmutated_frame={replacement:?}\n",
        case = match tamper {
            Tamper::OmitAll => "omit_all",
            Tamper::ExtraMissingDiff => "extra_missing_diff",
        },
    );
    fs::write(copies.join("mutation-info.txt"), info).unwrap();
    head.root_view.wal_tip = Some(replacement);
    head.validate().unwrap();
    let encoded_head = refs::encode(&head, refs::CONTROL_BYTES, &mut refs::Budget::cold()).unwrap();
    fs::write(
        altered.join(crate::publication::PROJECT_HEAD_PATH),
        encoded_head,
    )
    .unwrap();
    let before_open = snapshot_tree(&altered);
    let result = open_readonly(&altered).await;
    let rejected = result.is_err();
    drop(result);
    assert_eq!(
        snapshot_tree(&altered),
        before_open,
        "cold open must not modify tampered project"
    );
    assert_original_author_files_unchanged(&original_files, &snapshot_original_tree(&fixture.root));
    assert!(
        rejected,
        "malformed new_objects must be rejected before any Session is returned"
    );
}

#[test]
fn cold_open_rejects_frame_omitting_actual_objects() {
    pollster::block_on(probe(Tamper::OmitAll));
}

#[test]
fn cold_open_rejects_frame_declaring_missing_orphan() {
    pollster::block_on(probe(Tamper::ExtraMissingDiff));
}

/// 从正式StateRoot或Entry/Effect精确选必要叶，保留CAS与所有其它声明。
async fn selective_required_leaf_probe(index_root: bool) {
    let mut fixture = Fixture::new().await;
    let request = fixture.request(fixture.a, 1).await;
    fixture.accept(&request).await;
    fixture.session.flush_recovery().await.unwrap();
    let mut head = fixture
        .session
        .reference
        .as_ref()
        .unwrap()
        .head
        .head
        .clone();
    assert_eq!(
        head.root_view.last_sequence,
        head.root_view.covered_sequence + 1
    );
    let original_ref = head.root_view.wal_tip.clone().unwrap();
    let mut frame: refs::WalFrame = refs::read_mixed(
        &fixture.session.storage,
        &refs::ObjectBatch::default(),
        &original_ref,
        head.project,
        refs::Role::WalFrame,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let delta = if index_root {
        let state: refs::StateRoot = refs::read_mixed(
            &fixture.session.storage,
            &refs::ObjectBatch::default(),
            &frame.state,
            head.project,
            refs::Role::StateRoot,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let root = state
            .images
            .tree
            .expect("edited state must have images Index root");
        assert_eq!(root.role, refs::Role::IndexNode);
        let source: refs::StateRoot = refs::read_mixed(
            &fixture.session.storage,
            &refs::ObjectBatch::default(),
            &frame.source,
            head.project,
            refs::Role::StateRoot,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        assert_ne!(
            source.images.tree.as_ref(),
            Some(&root),
            "selected images root must actually be introduced by this edit"
        );
        root
    } else {
        let entry: refs::Entry = refs::read_mixed(
            &fixture.session.storage,
            &refs::ObjectBatch::default(),
            frame.entry.as_ref().unwrap(),
            head.project,
            refs::Role::HistoryEntry,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let effect: refs::Effect = refs::read_mixed(
            &fixture.session.storage,
            &refs::ObjectBatch::default(),
            &entry.effect,
            head.project,
            refs::Role::Effect,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let refs::Effect::Domain { delta, .. } = effect else {
            panic!("ordinary edit needs Domain effect")
        };
        assert_eq!(delta.role, refs::Role::Delta);
        delta
    };
    let removed = frame
        .new_objects
        .iter()
        .filter(|reference| **reference == delta)
        .count();
    assert_eq!(
        removed, 1,
        "selected fresh strong leaf must be declared exactly once"
    );
    frame.new_objects.retain(|reference| *reference != delta);
    assert!(
        !frame.new_objects.is_empty(),
        "selective omission must preserve other D"
    );
    let artifact_root =
        Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r2b-closure/tests");
    fs::create_dir_all(artifact_root).unwrap();
    let copies = tempfile::tempdir_in(artifact_root).unwrap().keep();
    let normal = copies.join("normal.cell");
    let altered = copies.join("tampered.cell");
    let original_files = snapshot_original_tree(&fixture.root);
    copy_original_tree(&fixture.root, &normal);
    copy_original_tree(&fixture.root, &altered);
    let normal_before = snapshot_tree(&normal);
    let baseline = open_readonly(&normal)
        .await
        .expect("normal selective-leaf clone must cold-open");
    assert_eq!(baseline.edit_cursor(), fixture.session.edit_cursor());
    drop(baseline);
    assert_eq!(snapshot_tree(&normal), normal_before);
    let mut batch = refs::ObjectBatch::default();
    let replacement = batch
        .put(
            head.project,
            refs::Role::WalFrame,
            &frame,
            &mut refs::Budget::cold(),
        )
        .unwrap();
    batch
        .persist(&FaultFs::new(&altered), &mut refs::Budget::cold())
        .await
        .unwrap();
    fs::write(copies.join("mutation-info.txt"), format!("case=omit_required_leaf\nindex_root={index_root}\noriginal_frame={original_ref:?}\nmutated_frame={replacement:?}\nrequired_leaf={delta:?}\n")).unwrap();
    head.root_view.wal_tip = Some(replacement);
    head.validate().unwrap();
    fs::write(
        altered.join(crate::publication::PROJECT_HEAD_PATH),
        refs::encode(&head, refs::CONTROL_BYTES, &mut refs::Budget::cold()).unwrap(),
    )
    .unwrap();
    let before_open = snapshot_tree(&altered);
    let result = open_readonly(&altered).await;
    if index_root {
        let error = match &result {
            Err(ProjectResourceSessionError::Command(error)) => error,
            Err(error) => panic!("expected closure coverage Command rejection, got {error:?}"),
            Ok(_) => panic!("missing strong IndexNode declaration unexpectedly cold-opened"),
        };
        println!("R2b missing IndexNode coverage rejection: {error:?}");
        assert!(
            error.message.contains("omitted an actual required object"),
            "must fail specifically at closure coverage: {error:?}"
        );
    }
    let rejected = result.is_err();
    drop(result);
    assert_eq!(snapshot_tree(&altered), before_open);
    assert_original_author_files_unchanged(&original_files, &snapshot_original_tree(&fixture.root));
    println!(
        "R2b selective required Delta artifacts: {}",
        copies.display()
    );
    assert!(
        rejected,
        "required Delta omitted from D must reject before returning Session"
    );
}

#[test]
fn cold_open_rejects_frame_omitting_only_required_delta_leaf() {
    pollster::block_on(selective_required_leaf_probe(false));
}

#[test]
fn cold_open_rejects_frame_omitting_only_required_images_index_root() {
    pollster::block_on(selective_required_leaf_probe(true));
}

/// Save已被CP覆盖后仍必须审计latest proof的原来源，不能借after-CP库存豁免漏报。
async fn covered_save_required_effect_probe() {
    let mut fixture = Fixture::new().await;
    let request = fixture.request(fixture.a, 1).await;
    fixture.accept(&request).await;
    let save_request = source_save_request(&fixture);
    let plan = fixture
        .session
        .prepare_session_save(&save_request, fixture.session.edit_cursor())
        .await
        .unwrap();
    let frozen = fixture.session.freeze_prepared_session_save(plan).unwrap();
    let storage = fixture.session.storage.clone();
    let completed = frozen.publish(&storage).await;
    let saved = fixture.session.complete_session_save(completed);
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{saved:?}"
    );
    let mut head = fixture
        .session
        .reference
        .as_ref()
        .unwrap()
        .head
        .head
        .clone();
    assert_eq!(
        head.root_view.last_sequence,
        head.root_view.covered_sequence
    );
    let original_cp = head.root_view.checkpoint.clone();
    let mut checkpoint: refs::Checkpoint = refs::read_mixed(
        &storage,
        &refs::ObjectBatch::default(),
        &original_cp,
        head.project,
        refs::Role::Checkpoint,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let original_checkpoint_value = serde_json::to_value(&checkpoint).unwrap();
    let original_proof = checkpoint
        .save_proof
        .clone()
        .expect("manual Save must retain latest proof");
    let mut proof: refs::WalFrame = refs::read_mixed(
        &storage,
        &refs::ObjectBatch::default(),
        &original_proof,
        head.project,
        refs::Role::WalFrame,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let original_proof_value = serde_json::to_value(&proof).unwrap();
    let completion = proof.save.as_ref().unwrap();
    let checkpoint_entry = completion
        .checkpoint_entry
        .clone()
        .expect("manual Save must create checkpoint entry");
    assert_eq!(proof.entry.as_ref(), Some(&checkpoint_entry));
    let entry: refs::Entry = refs::read_mixed(
        &storage,
        &refs::ObjectBatch::default(),
        &checkpoint_entry,
        head.project,
        refs::Role::HistoryEntry,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let effect: refs::Effect = refs::read_mixed(
        &storage,
        &refs::ObjectBatch::default(),
        &entry.effect,
        head.project,
        refs::Role::Effect,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    assert!(matches!(effect, refs::Effect::SavedSelection { .. }));
    assert_eq!(
        proof
            .new_objects
            .iter()
            .filter(|r| **r == entry.effect)
            .count(),
        1
    );
    proof.new_objects.retain(|r| *r != entry.effect);
    assert!(!proof.new_objects.is_empty());
    let artifact_root =
        Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r2b-closure/tests");
    fs::create_dir_all(artifact_root).unwrap();
    let copies = tempfile::tempdir_in(artifact_root).unwrap().keep();
    let normal = copies.join("normal.cell");
    let altered = copies.join("tampered.cell");
    let original_files = snapshot_original_tree(&fixture.root);
    copy_original_tree(&fixture.root, &normal);
    copy_original_tree(&fixture.root, &altered);
    let normal_before = snapshot_tree(&normal);
    let baseline = open_readonly(&normal)
        .await
        .expect("unmodified covered-Save clone must cold-open");
    assert_eq!(baseline.edit_cursor(), fixture.session.edit_cursor());
    drop(baseline);
    assert_eq!(snapshot_tree(&normal), normal_before);
    let mut batch = refs::ObjectBatch::default();
    let replacement_proof = batch
        .put(
            head.project,
            refs::Role::WalFrame,
            &proof,
            &mut refs::Budget::cold(),
        )
        .unwrap();
    assert_eq!(checkpoint.covered_frame_id, Some(original_proof.digest));
    assert_eq!(head.root_view.covered_frame_id, Some(original_proof.digest));
    checkpoint.save_proof = Some(replacement_proof.clone());
    checkpoint.covered_frame_id = Some(replacement_proof.digest);
    head.root_view.covered_frame_id = Some(replacement_proof.digest);
    let replacement_cp = batch
        .put(
            head.project,
            refs::Role::Checkpoint,
            &checkpoint,
            &mut refs::Budget::cold(),
        )
        .unwrap();
    batch
        .persist(&FaultFs::new(&altered), &mut refs::Budget::cold())
        .await
        .unwrap();
    let reread_proof: refs::WalFrame = refs::read_mixed(
        &FaultFs::new(&altered),
        &refs::ObjectBatch::default(),
        &replacement_proof,
        head.project,
        refs::Role::WalFrame,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let reread_cp: refs::Checkpoint = refs::read_mixed(
        &FaultFs::new(&altered),
        &refs::ObjectBatch::default(),
        &replacement_cp,
        head.project,
        refs::Role::Checkpoint,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let mut expected_proof = original_proof_value;
    let original_d = expected_proof["new_objects"].as_array_mut().unwrap();
    let effect_value = serde_json::to_value(&entry.effect).unwrap();
    let old_count = original_d.len();
    original_d.retain(|r| *r != effect_value);
    assert_eq!(original_d.len() + 1, old_count);
    assert_eq!(serde_json::to_value(&reread_proof).unwrap(), expected_proof);
    let mut expected_cp = original_checkpoint_value;
    expected_cp["save_proof"] = serde_json::to_value(&replacement_proof).unwrap();
    expected_cp["covered_frame_id"] = serde_json::to_value(replacement_proof.digest).unwrap();
    assert_eq!(serde_json::to_value(&reread_cp).unwrap(), expected_cp);
    fs::write(copies.join("mutation-info.txt"), format!("case=covered_save_omit_required_effect\noriginal_checkpoint={original_cp:?}\noriginal_proof={original_proof:?}\nmutated_proof={replacement_proof:?}\nrequired_effect={:?}\n", entry.effect)).unwrap();
    head.root_view.checkpoint = replacement_cp;
    head.validate().unwrap();
    fs::write(
        altered.join(crate::publication::PROJECT_HEAD_PATH),
        refs::encode(&head, refs::CONTROL_BYTES, &mut refs::Budget::cold()).unwrap(),
    )
    .unwrap();
    let before_open = snapshot_tree(&altered);
    let result = open_readonly(&altered).await;
    let diagnostic = match &result {
        Err(ProjectResourceSessionError::Command(error)) => format!(
            "cold_open_error_code={:?}\ncold_open_error_message={}\n",
            error.code, error.message
        ),
        Err(error) => format!("cold_open_error={error:?}\n"),
        Ok(_) => "cold_open_unexpected_success=true\n".to_owned(),
    };
    println!("{diagnostic}");
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(copies.join("mutation-info.txt"))
        .unwrap()
        .write_all(diagnostic.as_bytes())
        .unwrap();
    let rejected = result.is_err();
    drop(result);
    assert_eq!(snapshot_tree(&altered), before_open);
    assert_original_author_files_unchanged(&original_files, &snapshot_original_tree(&fixture.root));
    println!(
        "R2b covered Save required Effect artifacts: {}",
        copies.display()
    );
    assert!(
        rejected,
        "covered latest Save proof omitting required Effect must reject before returning Session"
    );
}
#[test]
fn cold_open_rejects_covered_save_proof_omitting_required_selection_effect() {
    pollster::block_on(covered_save_required_effect_probe());
}

#[test]
fn exhausted_original_compatibility_budget_returns_error_without_maintenance() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        assert!(f.session.reference.as_ref().unwrap().pending_count > 0);
        let second = f.request(f.a, 2).await;
        let plan = f.session.prepare_session_edit(&second).await.unwrap();
        // 同一真实PreparedEvent持有原剩余额度；每次真实兼容比较累计消费，不注入预算。
        let event = plan.reference_event_for_test().unwrap();
        // 每次receipt核对首先收取固定正work；免重复hash后不能沿用任意调用次数。
        // 用与私有receipt布局无关的最保守下界1；原余量不超过Hot总work，故Hot+1次必耗尽。
        let hot_work = refs::Budget::hot().remaining_allowance().work;
        let minimum_work_per_check = 1u64;
        assert!(minimum_work_per_check > 0);
        let maximum_checks = hot_work
            .checked_div(minimum_work_per_check)
            .and_then(|n| n.checked_add(1))
            .expect("finite original Hot compatibility work bound");
        println!(
            "R2b compatibility bound: hot_work={hot_work}, min_work_per_check={minimum_work_per_check}, max_checks={maximum_checks}"
        );
        let mut exhausted_at = None;
        for attempt in 1..=maximum_checks {
            match f
                .session
                .reference
                .as_ref()
                .unwrap()
                .check_prepared_event_compatibility(event)
            {
                Ok(()) => {}
                Err(error) => {
                    assert_eq!(error.code, ProjectErrorCode::BudgetExceeded, "{error:?}");
                    println!(
                        "R2b original compatibility budget exhausted after {attempt} checks: {error:?}"
                    );
                    exhausted_at = Some(attempt);
                    break;
                }
            }
        }
        assert!(
            exhausted_at.is_some(),
            "bounded real checks must exhaust the original finite budget"
        );
        let files_before = snapshot_tree(&f.root);
        let author_before = serde_json::to_value(&f.session.state).unwrap();
        let history_before = f.session.history.clone();
        let cursor_before = f.session.edit_cursor();
        let runtime = f.session.reference.as_ref().unwrap();
        let head_before = runtime.head.head.clone();
        let pending_before = runtime.pending.clone();
        let counters_before = (
            runtime.pending_count,
            runtime.pending_bytes,
            runtime.sequence,
            runtime.maintenance_requested,
        );
        let result = f.session.continue_reference_prepared(plan);
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!(
                "compatibility budget exhaustion must return Err, never Ready/Project/Maintenance"
            ),
        };
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded, "{error:?}");
        assert_eq!(
            snapshot_tree(&f.root),
            files_before,
            "no CP or other publication may occur"
        );
        assert_eq!(
            serde_json::to_value(&f.session.state).unwrap(),
            author_before
        );
        assert_same_history(&history_before, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor_before);
        let runtime = f.session.reference.as_ref().unwrap();
        assert_eq!(runtime.head.head, head_before);
        assert_eq!(runtime.pending.refs, pending_before.refs);
        assert_eq!(runtime.pending.objects, pending_before.objects);
        assert_eq!(
            runtime.pending.ledger_facts.len(),
            pending_before.ledger_facts.len()
        );
        assert_eq!(
            runtime.pending.index_node_count(),
            pending_before.index_node_count()
        );
        assert_eq!(
            (
                runtime.pending_count,
                runtime.pending_bytes,
                runtime.sequence,
                runtime.maintenance_requested
            ),
            counters_before
        );
    });
}
