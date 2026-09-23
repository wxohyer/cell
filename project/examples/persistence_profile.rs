//! Reproducible per-process Desktop publication profile; writes only a fresh temporary directory.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    use cell_storage::*;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
        time::Instant,
    };

    #[derive(Default)]
    struct Counters {
        read_bytes: AtomicU64,
        reads: AtomicU64,
        write_bytes: AtomicU64,
        writes: AtomicU64,
        journal_write_bytes: AtomicU64,
    }
    struct CountingStorage {
        inner: DesktopFsStorage,
        counters: Arc<Counters>,
    }
    impl Storage for CountingStorage {
        fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
            self.inner.capabilities(scheme)
        }
        fn read(
            &self,
            path: &VirtualPath,
            context: &OperationContext,
        ) -> Result<Vec<u8>, StorageError> {
            let bytes = self.inner.read(path, context)?;
            self.counters.reads.fetch_add(1, Ordering::Relaxed);
            self.counters
                .read_bytes
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            Ok(bytes)
        }
        fn read_range(
            &self,
            path: &VirtualPath,
            range: ByteRange,
            context: &OperationContext,
        ) -> Result<Vec<u8>, StorageError> {
            let bytes = self.inner.read_range(path, range, context)?;
            self.counters.reads.fetch_add(1, Ordering::Relaxed);
            self.counters
                .read_bytes
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            Ok(bytes)
        }
        fn write_atomic(
            &self,
            path: &VirtualPath,
            bytes: &[u8],
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.write_atomic(path, bytes, context)?;
            self.counters.writes.fetch_add(1, Ordering::Relaxed);
            self.counters
                .write_bytes
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            if path.path().contains("/journal/") {
                self.counters
                    .journal_write_bytes
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Ok(())
        }
        fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
            self.inner.metadata(path)
        }
        fn list(&self, path: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
            self.inner.list(path)
        }
        fn copy(
            &self,
            source: &VirtualPath,
            destination: &VirtualPath,
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.copy(source, destination, context)
        }
        fn move_path(
            &self,
            source: &VirtualPath,
            destination: &VirtualPath,
            context: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.move_path(source, destination, context)
        }
        fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
            self.inner.remove(path)
        }
        fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
            self.inner.flush(scheme)
        }
    }
    struct Adapter;
    impl ProjectDomainAdapter for Adapter {
        fn domain(&self) -> cell_semantics::SemanticName {
            "profile.bytes".parse().unwrap()
        }
        fn supports(&self, kind: &db::AssetKind) -> bool {
            *kind == db::AssetKind::Binary
        }
        fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            unreachable!("profile starts with an explicit draft")
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            Ok(())
        }
        fn apply_action(
            &self,
            _: db::AssetId,
            bytes: &[u8],
            revision: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            let mut bytes = bytes.to_vec();
            bytes[..8].copy_from_slice(&(revision + 1).to_le_bytes());
            Ok(ProjectDomainApplyResult {
                bytes,
                diff: Default::default(),
                reverse_diff: Default::default(),
            })
        }
    }
    fn disk_metrics(root: &std::path::Path) -> (u64, u64, u64, u64, u64, u64) {
        let mut stack = vec![root.to_owned()];
        let (mut total, mut journals, mut journal_bytes, mut files) = (0, 0, 0, 0);
        let (mut archives, mut archive_bytes) = (0, 0);
        while let Some(path) = stack.pop() {
            for entry in std::fs::read_dir(path).unwrap() {
                let entry = entry.unwrap();
                let metadata = entry.metadata().unwrap();
                if metadata.is_dir() {
                    stack.push(entry.path());
                } else {
                    total += metadata.len();
                    files += 1;
                    if entry.path().to_string_lossy().contains("/journal/") {
                        journals += 1;
                        journal_bytes += metadata.len();
                    }
                    if entry.path().to_string_lossy().contains("/archive/") {
                        archives += 1;
                        archive_bytes += metadata.len();
                    }
                }
            }
        }
        (
            total,
            journals,
            journal_bytes,
            files,
            archives,
            archive_bytes,
        )
    }
    fn peak_rss_bytes() -> Option<u64> {
        #[cfg(unix)]
        {
            // getrusage fills the allocated platform rusage structure; RUSAGE_SELF is read-only.
            let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
            if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
                return None;
            }
            let usage = unsafe { usage.assume_init() };
            let scale = if cfg!(target_os = "macos") { 1 } else { 1024 };
            Some(usage.ru_maxrss as u64 * scale)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }
    pub fn run() {
        let args: Vec<_> = std::env::args().collect();
        let size: usize = args
            .get(1)
            .expect("usage: persistence_profile <document-bytes> <edits> [deadline-seconds]")
            .parse()
            .unwrap();
        let edits: u64 = args.get(2).unwrap().parse().unwrap();
        let deadline: f64 = args
            .get(3)
            .map(|value| value.parse().unwrap())
            .unwrap_or(120.0);
        let mode = args.get(4).map(String::as_str).unwrap_or("durable");
        assert!(mode == "durable" || mode == "session");
        #[cfg(not(feature = "memory-first-authoring"))]
        assert_eq!(
            mode, "durable",
            "session mode requires memory-first-authoring"
        );
        assert!(
            (8..=1024 * 1024).contains(&size)
                && (1..=1000).contains(&edits)
                && (1.0..=3600.0).contains(&deadline)
        );
        let directory = tempfile::Builder::new()
            .prefix("cell-persistence-profile-")
            .tempdir()
            .unwrap();
        let counters = Arc::new(Counters::default());
        let storage = CountingStorage {
            inner: DesktopFsStorage::builder()
                .mount(StorageScheme::Project, directory.path())
                .build()
                .unwrap(),
            counters: counters.clone(),
        };
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(900_000);
            let principal = PrincipalContext::new(ids.generate());
            let asset = ids.generate();
            let mut catalog = db::ResourceCatalog::new(ids.generate(), "Persistence profile");
            for capability in ["project.domain.edit", "project.domain.commit", "asset.view"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let now = chrono::Utc::now();
            catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind: db::AssetKind::Binary,
                    path: db::AssetPath::new("profile.bin").unwrap(),
                    display_name: "Profile".into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "profile.bytes".into(),
                    revision: 0,
                    bytes: vec![b'x'; size].into(),
                    dirty: true,
                },
            );
            let mut session = ProjectResourceSession::create(
                storage,
                state,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(2_000_000),
                Default::default(),
            )
            .await
            .unwrap();
            session.register_domain_adapter(Arc::new(Adapter)).unwrap();
            let initial_write_bytes = counters.write_bytes.load(Ordering::Relaxed);
            let start = Instant::now();
            let mut completed = 0;
            let mut edit_samples_ms = Vec::with_capacity(edits as usize);
            for _ in 0..edits {
                if start.elapsed().as_secs_f64() > deadline {
                    break;
                }
                let edit_start = Instant::now();
                let request = ProjectCommandRequest {
                    command_id: ids.generate(),
                    expected_revision: session.revision(),
                    principal: principal.clone(),
                    label: "Profile edit".into(),
                    merge_key: None,
                    dry_run: false,
                    command: ProjectCommand::ApplySemanticAction {
                        asset,
                        request: cell_semantics::SemanticActionRequest {
                            request_id: ids.generate(),
                            target: cell_semantics::SemanticRef::persistent(
                                "profile.document".parse().unwrap(),
                                *asset.as_raw(),
                            ),
                            operation: "profile.edit".parse().unwrap(),
                            arguments: Default::default(),
                            expected_revision: Some(completed),
                            dry_run: false,
                        },
                    },
                };
                if mode == "session" {
                    #[cfg(feature = "memory-first-authoring")]
                    {
                        let expected = session.edit_cursor();
                        let result = session
                            .accept_in_session(&ProjectSessionEditRequest {
                                command: request,
                                expected,
                            })
                            .await;
                        assert_eq!(
                            result.status,
                            ProjectSessionEditStatus::AcceptedInSession,
                            "{result:?}"
                        );
                    }
                } else {
                    let result = session.execute(&request).await;
                    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
                }
                edit_samples_ms.push(edit_start.elapsed().as_secs_f64() * 1000.0);
                completed += 1;
            }
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            edit_samples_ms.sort_by(f64::total_cmp);
            let percentile = |fraction: f64| -> f64 {
                if edit_samples_ms.is_empty() {
                    0.0
                } else {
                    let index = ((edit_samples_ms.len() - 1) as f64 * fraction).ceil() as usize;
                    edit_samples_ms[index]
                }
            };
            let accept_write_bytes = counters.write_bytes.load(Ordering::Relaxed);
            let recovery_start = Instant::now();
            #[cfg(feature = "memory-first-authoring")]
            if mode == "session" && completed > 0 {
                assert_eq!(session.flush_recovery().await.unwrap(), completed);
            }
            let recovery_flush_ms = if mode == "session" {
                recovery_start.elapsed().as_secs_f64() * 1000.0
            } else {
                0.0
            };
            let recovery_write_bytes = counters.write_bytes.load(Ordering::Relaxed);
            let save_start = Instant::now();
            #[cfg(feature = "memory-first-authoring")]
            if mode == "session" && completed > 0 {
                let saved = session
                    .save_all_in_session(
                        &ProjectCommandRequest {
                            command_id: ids.generate(),
                            expected_revision: session.revision(),
                            principal: principal.clone(),
                            label: "Profile save all".into(),
                            merge_key: None,
                            dry_run: false,
                            command: ProjectCommand::SaveAll,
                        },
                        session.edit_cursor(),
                    )
                    .await;
                assert_eq!(
                    saved.command.status,
                    ProjectCommandStatus::Applied,
                    "{saved:?}"
                );
            }
            let save_ms = if mode == "session" {
                save_start.elapsed().as_secs_f64() * 1000.0
            } else {
                0.0
            };
            let writes = counters.writes.load(Ordering::Relaxed);
            let written = counters.write_bytes.load(Ordering::Relaxed);
            let reads = counters.reads.load(Ordering::Relaxed);
            let read_bytes = counters.read_bytes.load(Ordering::Relaxed);
            let journal_written = counters.journal_write_bytes.load(Ordering::Relaxed);
            let retained_history = session.history_state().undo_len;
            let reopen = Instant::now();
            let reopened = ProjectResourceSession::open(
                session.into_storage(),
                ProjectAccessMode::ReadOnly,
                SequenceIdGenerator::new(4_000_000),
                Default::default(),
            )
            .await
            .unwrap();
            let reopen_ms = reopen.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(reopened.state().working_copies[&asset].revision, completed);
            let (disk_bytes, journal_files, journal_bytes, files, archive_files, archive_bytes) =
                disk_metrics(directory.path());
            println!(
                "{}",
                serde_json::json!({"schema":1,"mode":mode,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"document_bytes":size,"requested_edits":edits,"completed_edits":completed,"deadline_seconds":deadline,"budget_exhausted":completed<edits,"edit_ms":elapsed_ms,"edit_p50_ms":percentile(0.50),"edit_p95_ms":percentile(0.95),"edit_p99_ms":percentile(0.99),"edit_max_ms":percentile(1.0),"recovery_flush_ms":recovery_flush_ms,"save_ms":save_ms,"reopen_ms":reopen_ms,"peak_rss_bytes":peak_rss_bytes(),"initial_write_bytes":initial_write_bytes,"write_bytes":written,"edit_write_bytes":accept_write_bytes-initial_write_bytes,"recovery_write_bytes":recovery_write_bytes-accept_write_bytes,"save_write_bytes":written-recovery_write_bytes,"writes":writes,"reads":reads,"read_bytes":read_bytes,"journal_write_bytes":journal_written,"journal_files":journal_files,"journal_disk_bytes":journal_bytes,"archive_files":archive_files,"archive_disk_bytes":archive_bytes,"total_disk_bytes":disk_bytes,"files":files,"retained_undo":retained_history})
            );
        });
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run();
}
#[cfg(target_arch = "wasm32")]
fn main() {}
