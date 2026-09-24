//! Isolated process-kill acceptance fixture. A parent supervisor kills this process at a marker.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    use cell_storage::*;
    use db::{AssetKind, AssetPath, BlobId};
    use std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };
    fn path(value: &str) -> VirtualPath {
        VirtualPath::new(StorageScheme::Project, value).unwrap()
    }
    fn principal() -> PrincipalContext {
        PrincipalContext::new(SequenceIdGenerator::new(77).generate())
    }
    struct PausingStorage {
        inner: DesktopFsStorage,
        boundary: String,
        occurrence: usize,
        seen: AtomicUsize,
        marker: Option<PathBuf>,
    }
    impl PausingStorage {
        fn after(&self, operation: &str, p: &VirtualPath) {
            let key = match (operation, p.path()) {
                ("write", ".cell/HEAD.json") => "head",
                ("write", ".cell/migrations/draft-refs/intent.json") => "draft-intent",
                ("write", ".cell/catalog.json") => "fixed-barrier",
                ("write", s) if s.starts_with("Content/") => "content",
                ("write", s) if s.starts_with(".cell/publication/archive/") => "archive",
                ("remove", s) if s.starts_with(".cell/publication/journal/") => "remove-journal",
                _ => return,
            };
            if key != self.boundary {
                return;
            }
            if self.seen.fetch_add(1, Ordering::SeqCst) + 1 != self.occurrence {
                return;
            }
            let Some(marker) = &self.marker else {
                return;
            };
            std::fs::write(marker,serde_json::to_vec(&serde_json::json!({"pid":std::process::id(),"boundary":key,"occurrence":self.occurrence,"path":p.path()})).unwrap()).unwrap();
            // This deliberate suspension exists only in the example. The parent sends SIGKILL;
            // it is not an exception unwinding or a simulated failed Storage result.
            loop {
                std::thread::park();
            }
        }
    }
    impl Storage for PausingStorage {
        fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
            self.inner.capabilities(s)
        }
        fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
            self.inner.read(p, c)
        }
        fn read_range(
            &self,
            p: &VirtualPath,
            r: ByteRange,
            c: &OperationContext,
        ) -> Result<Vec<u8>, StorageError> {
            self.inner.read_range(p, r, c)
        }
        fn write_atomic(
            &self,
            p: &VirtualPath,
            b: &[u8],
            c: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.write_atomic(p, b, c)?;
            self.after("write", p);
            Ok(())
        }
        fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
            self.inner.metadata(p)
        }
        fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
            self.inner.list(p)
        }
        fn copy(
            &self,
            s: &VirtualPath,
            d: &VirtualPath,
            c: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.copy(s, d, c)
        }
        fn move_path(
            &self,
            s: &VirtualPath,
            d: &VirtualPath,
            c: &OperationContext,
        ) -> Result<(), StorageError> {
            self.inner.move_path(s, d, c)
        }
        fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
            self.inner.remove(p)?;
            self.after("remove", p);
            Ok(())
        }
        fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
            self.inner.flush(s)
        }
    }
    struct BytesAdapter;
    impl ProjectDomainAdapter for BytesAdapter {
        fn domain(&self) -> cell_semantics::SemanticName {
            "acceptance.bytes".parse().unwrap()
        }
        fn supports(&self, kind: &AssetKind) -> bool {
            *kind == AssetKind::Binary
        }
        fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            Ok(b"draft".to_vec())
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            Ok(())
        }
        fn apply_action(
            &self,
            _: db::AssetId,
            _: &[u8],
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "fixture uses Save only",
            ))
        }
    }
    async fn seed(root: &std::path::Path, epoch: u32) {
        assert!((2..=3).contains(&epoch));
        let mut ids = SequenceIdGenerator::new(100);
        let project = ids.generate();
        let asset = ids.generate();
        let revision = ids.generate();
        let mut manifest = db::ProjectManifest::new(project, "Process recovery");
        manifest.format_version = 2;
        let workspace = db::ProjectWorkspace::create(root, manifest).unwrap();
        let _lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root)
            .build()
            .unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Process recovery");
        let now = chrono::Utc::now();
        let baseline = b"saved baseline";
        let hash = BlobId::for_bytes(baseline);
        for capability in ["project.domain.commit", "project.domain.edit", "asset.view"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal().principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("sample.bin").unwrap(),
                display_name: "sample".into(),
                tags: Default::default(),
                current_revision: Some(revision),
                created_at: now,
                updated_at: now,
            },
        );
        catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author: principal().principal(),
                created_at: now,
                message: "saved".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: baseline.len() as u64,
                }],
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "acceptance.bytes".into(),
                revision: 7,
                bytes: b"dirty draft".to_vec().into(),
                dirty: true,
            },
        );
        let session=serde_json::to_vec(&serde_json::json!({"schema_version":2,"revision":0,"folders":state.folders,"tombstones":state.tombstones,"entrypoints":state.entrypoints,"working_copies":state.working_copies})).unwrap();
        let publisher = publication::ProjectPublisher::new(storage);
        let ready = publisher
            .prepare(
                ids.generate(),
                None,
                0,
                &serde_json::to_vec(&state.catalog).unwrap(),
                &session,
                &[
                    StorageMutation::Write {
                        path: path("Content/sample.bin"),
                        bytes: baseline.to_vec(),
                    },
                    StorageMutation::Write {
                        path: path(&format!(
                            ".cell/objects/{}/{}",
                            &hash.hex()[..2],
                            hash.hex()
                        )),
                        bytes: baseline.to_vec(),
                    },
                ],
            )
            .await
            .unwrap();
        // Freeze a historical Head 2/3 + Session 2 publication before any Head is visible.
        let journal_path = path(&format!(
            ".cell/publication/journal/{}.json",
            ready.0.as_raw()
        ));
        let mut journal: serde_json::Value = serde_json::from_slice(
            &publisher
                .storage()
                .read(&journal_path, &OperationContext::default())
                .unwrap(),
        )
        .unwrap();
        journal["after"]["schema_version"] = epoch.into();
        publisher
            .storage()
            .write_atomic(
                &journal_path,
                &serde_json::to_vec(&journal).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        for name in [".cell/catalog.json", ".cell/session/resource-state.json"] {
            publisher
                .storage()
                .write_atomic(
                    &path(name),
                    br#"{"schema_version":0,"managed_format":2,"authority":"HEAD.json"}"#,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        publisher.publish(ready).await.unwrap();
        println!("{}", serde_json::json!({"seed_epoch":epoch}));
    }
    pub fn run() {
        let args: Vec<_> = std::env::args().collect();
        let mode = &args[1];
        let root = PathBuf::from(&args[2]);
        if mode == "seed2" || mode == "seed3" {
            pollster::block_on(seed(&root, if mode == "seed2" { 2 } else { 3 }));
            return;
        }
        let spec = args.get(3).map(String::as_str).unwrap_or("none:1");
        let (boundary, n) = spec.split_once(':').unwrap_or((spec, "1"));
        let workspace = db::ProjectWorkspace::open_for_migration(&root).unwrap();
        let _lease =
            ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)
                .unwrap();
        let storage = PausingStorage {
            inner: DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &root)
                .build()
                .unwrap(),
            boundary: boundary.into(),
            occurrence: n.parse().unwrap(),
            seen: AtomicUsize::new(0),
            marker: args.get(4).map(PathBuf::from),
        };
        pollster::block_on(async {
            let mut session = ProjectResourceSession::open(
                storage,
                ProjectAccessMode::Writable,
                SystemIdGenerator,
                Default::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(BytesAdapter))
                .unwrap();
            if mode == "commit" {
                let asset = *session.state().working_copies.keys().next().unwrap();
                let request = ProjectCommandRequest {
                    command_id: SystemIdGenerator.generate(),
                    expected_revision: session.revision(),
                    principal: principal(),
                    label: "Save acceptance draft".into(),
                    merge_key: None,
                    dry_run: false,
                    command: ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save".into(),
                    },
                };
                let result = session.execute(&request).await;
                assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            }
            let drafts:Vec<_>=session.state().working_copies.values().map(|copy|serde_json::json!({"revision":copy.revision,"dirty":copy.dirty,"bytes":String::from_utf8_lossy(&copy.bytes)})).collect();
            let publisher = publication::ProjectPublisher::new(session.into_storage());
            let (head, _, body) = publisher.load_state().await.unwrap().unwrap();
            let content = publisher
                .storage()
                .read(&path("Content/sample.bin"), &OperationContext::default())
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
            println!(
                "{}",
                serde_json::json!({"generation":head.generation,"epoch":head.schema_version,"session_schema":serde_json::from_slice::<serde_json::Value>(&body).unwrap()["schema_version"],"drafts":drafts,"content":content})
            );
        });
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run()
}
#[cfg(target_arch = "wasm32")]
fn main() {}
