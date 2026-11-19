//! 公有 Lifecycle 与真实 Native 权限故障；外部 fixture 生成不算恢复验收。
#![cfg(all(unix, feature = "memory-first-authoring"))]
use blueprint_editor::{BlueprintCreationTemplate, BlueprintProjectAdapter, decode_program};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
const BASE: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/host/blueprint-public";
const PROFILE: &str = "qa.r3b.public-blueprint-pair.v1";
struct ParentPermissions {
    path: PathBuf,
    original: std::fs::Permissions,
}
impl ParentPermissions {
    fn new(path: PathBuf) -> Self {
        let original = std::fs::metadata(&path).unwrap().permissions();
        Self { path, original }
    }
    fn restore(&self) {
        std::fs::set_permissions(&self.path, self.original.clone()).unwrap();
    }
}
impl Drop for ParentPermissions {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.path, self.original.clone());
    }
}
struct CountedTemplate {
    inner: BlueprintCreationTemplate,
    generated: Mutex<Vec<(db::AssetId, Vec<u8>)>>,
    parent: PathBuf,
}
impl ProjectCreationTemplate for CountedTemplate {
    fn profile_id(&self) -> &'static str {
        self.inner.profile_id()
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        self.inner.asset_specs()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        self.inner.domain_adapters()
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let bytes = self.inner.create_document(index, asset)?;
        let mut generated = self.generated.lock().unwrap();
        generated.push((asset, bytes.clone()));
        assert!(generated.len() <= 2, "factory replayed during recovery");
        if generated.len() == 2 {
            std::fs::set_permissions(&self.parent, std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        Ok(bytes)
    }
}
fn packed_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out)
            } else {
                out.insert(
                    path.strip_prefix(base).unwrap().to_path_buf(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let base = root.join(".cell");
    let mut out = BTreeMap::new();
    for kind in ["segments", "pack-index", "creation-plans"] {
        walk(&base, &base.join(kind), &mut out);
    }
    assert!(!out.is_empty());
    out
}
fn provider(state: &Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(state.to_path_buf());
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
}
async fn verify(
    session: &ProjectSessionHandle,
    generated: &[(db::AssetId, Vec<u8>)],
) -> serde_json::Value {
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    for (asset, expected) in generated {
        let record = &catalog.assets[asset];
        let revision = record.current_revision.unwrap();
        let actual = session
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset: *asset,
                    revision,
                    expected_project_revision: session.current_project_revision().unwrap(),
                    max_bytes: 32 << 20,
                },
                OperationContext::default(),
            )
            .await
            .unwrap()
            .bytes;
        assert_eq!(&actual, expected);
        decode_program(&actual).unwrap();
    }
    serde_json::to_value(catalog).unwrap()
}
struct Fixture {
    case: PathBuf,
    target: PathBuf,
    state: PathBuf,
    original: DesktopProjectStoreProvider,
    template: Arc<CountedTemplate>,
    context: ProjectCreationRecoveryContext,
    head: Vec<u8>,
    cas: BTreeMap<PathBuf, Vec<u8>>,
    generated: Vec<(db::AssetId, Vec<u8>)>,
}
async fn fault_fixture() -> Fixture {
    std::fs::create_dir_all(BASE).unwrap();
    let unique: ProjectCommandId = SystemIdGenerator.generate();
    let case = Path::new(BASE).join(unique.to_string());
    std::fs::create_dir(&case).unwrap();
    let parent = case.join("workspace");
    std::fs::create_dir(&parent).unwrap();
    let permissions = ParentPermissions::new(parent.clone());
    let target = parent.join("Original.cell");
    let state = case.join("user-state");
    let template = Arc::new(CountedTemplate {
        inner: BlueprintCreationTemplate::new(
            PROFILE,
            vec![
                ProjectTemplateAsset {
                    kind: db::AssetKind::Blueprint,
                    path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                    display_name: "A".into(),
                },
                ProjectTemplateAsset {
                    kind: db::AssetKind::Blueprint,
                    path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                    display_name: "B".into(),
                },
            ],
        )
        .unwrap(),
        generated: Mutex::new(vec![]),
        parent,
    });
    let original = provider(&state);
    original
        .register_creation_template(template.clone())
        .unwrap();
    let create = ProjectLifecycleRequest::create_with_profile(
        ProjectCreateRequest {
            name: "Original".into(),
            locator: Some(ProjectLocator::DesktopPath(target.clone())),
        },
        PROFILE.into(),
    );
    let old_create_correlation = create.command_id;
    let outcome = ProjectLifecycleCommands::trusted_local(&original)
        .execute(create)
        .await;
    permissions.restore();
    let error = match outcome.outcome {
        ProjectLifecycleOutcome::Unknown(error) => error,
        _ => panic!("real chmod rename fault did not yield Unknown; no synthetic context fallback"),
    };
    let context = error
        .creation_recovery()
        .expect("real Native recovery context")
        .clone();
    assert_eq!(
        context.stage(),
        &ProjectCreationRecoveryStage::WorkspaceRename
    );
    assert!(!context.rename_confirmed());
    assert_ne!(old_create_correlation, context.publication().publication());
    assert!(!target.exists());
    let retained = match context.retained_locator().unwrap() {
        ProjectLocator::DesktopPath(path) => path.clone(),
        _ => panic!("Native locator required"),
    };
    let head = std::fs::read(retained.join(".cell/HEAD.json")).unwrap();
    assert_eq!(
        db::BlobId::for_bytes(&head),
        context.publication().final_head()
    );
    let cas = packed_files(&retained);
    let generated = template.generated.lock().unwrap().clone();
    assert_eq!(generated.len(), 2);
    // 此处导出的真实 context 与原 CAS 可由独立验收读取。
    std::fs::write(
        case.join("recovery-context.json"),
        serde_json::to_vec_pretty(&serde_json::json!({"context":context})).unwrap(),
    )
    .unwrap();
    println!("genuine creation context case={}", case.display());

    // Read the source receipt from its separately stored creation address.
    // Resolve its promised StateRoot through the selected physical pack index.
    let selected: serde_json::Value = serde_json::from_slice(&head).unwrap();
    let index: db::BlobId = serde_json::from_value(selected["pack_index"].clone()).unwrap();
    let artifact_path = |kind: &str, id: db::BlobId| {
        let hex = id.hex();
        PathBuf::from(kind).join(&hex[..2]).join(hex)
    };
    let index_bytes = &cas[&artifact_path("pack-index", index)];
    assert!(index_bytes.starts_with(b"CPI1"));
    assert_eq!(db::BlobId::for_bytes(index_bytes), index);
    let plan_digest = context.publication().plan();
    let plan_bytes = &cas[&artifact_path("creation-plans", plan_digest)];
    assert_eq!(db::BlobId::for_bytes(plan_bytes), plan_digest);
    let envelope = cell_project::inspect_packed_object_for_test(plan_bytes).unwrap();
    assert_eq!(
        envelope["project"],
        serde_json::json!(context.publication().project())
    );
    assert_eq!(envelope["role"], "publication_plan");
    let plan = &envelope["payload"];
    assert_eq!(
        plan["operation"],
        serde_json::json!(context.publication().publication())
    );
    assert!(plan["source"].is_null() && plan["source_digest"].is_null());
    assert_eq!(
        plan["final_digest"],
        serde_json::json!(context.publication().final_head())
    );
    assert_eq!(
        serde_json::from_value::<Vec<u8>>(plan["final_head"].clone()).unwrap(),
        head
    );
    let roots = plan["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["role"], "state_root");
    let storage = DesktopFsStorage::builder()
        .mount_read_only(StorageScheme::Project, &retained)
        .build()
        .unwrap();
    for reference in [
        &selected["root_view"]["published_commit"],
        &selected["root_view"]["checkpoint"],
        &roots[0],
    ] {
        let digest = serde_json::from_value(reference["digest"].clone()).unwrap();
        let length = reference["length"].as_u64().unwrap();
        let bytes =
            read_packed_object_for_test(&storage, context.publication().project(), digest, length)
                .await
                .unwrap();
        let value = cell_project::inspect_packed_object_for_test(&bytes).unwrap();
        assert_eq!(value["role"], reference["role"]);
        assert_eq!(value["project"], reference["project"]);
    }
    Fixture {
        case,
        target,
        state,
        original,
        template,
        context,
        head,
        cas,
        generated,
    }
}
#[test]
fn original_blueprint_pair_recovers_without_factory_replay_or_identity_change() {
    pollster::block_on(async {
        let Fixture {
            case: _,
            target,
            state,
            original,
            template,
            context,
            head,
            cas,
            generated,
        } = fault_fixture().await;
        let recovered = ProjectLifecycleCommands::trusted_local(&original)
            .execute(ProjectLifecycleRequest::recover_creation(
                ProjectCreationRecoveryRequest::new(context.clone()),
            ))
            .await;
        assert_eq!(recovered.command_id, context.publication().publication());
        let session = match recovered.outcome {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("public original recovery failed"),
        };
        assert_eq!(
            session.manifest().project_id,
            context.publication().project()
        );
        let catalog = verify(&session, &generated).await;
        assert_eq!(std::fs::read(target.join(".cell/HEAD.json")).unwrap(), head);
        assert_eq!(packed_files(&target), cas);
        assert_eq!(template.generated.lock().unwrap().len(), 2);
        drop(session);
        drop(original);
        // A new Provider has no creation template: recovery cannot invoke producer code.
        let fresh = provider(&state);
        let repeated = ProjectLifecycleCommands::trusted_local(&fresh)
            .execute(ProjectLifecycleRequest::recover_creation(
                ProjectCreationRecoveryRequest::new(context.clone()),
            ))
            .await;
        let session = match repeated.outcome {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("fresh Provider idempotent recovery failed"),
        };
        assert_eq!(verify(&session, &generated).await, catalog);
        drop(session);
        drop(fresh);
        let reopened_provider = provider(&state);
        let reopened = reopened_provider
            .open_project(
                ProjectLocator::DesktopPath(target.clone()),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap();
        assert_eq!(verify(&reopened, &generated).await, catalog);
        assert_eq!(std::fs::read(target.join(".cell/HEAD.json")).unwrap(), head);
        assert_eq!(packed_files(&target), cas);
        assert_eq!(template.generated.lock().unwrap().len(), 2);
        drop(reopened);
    });
}

#[test]
fn generate_independent_first_recovery_fixtures_for_actual_cli_and_gui() {
    pollster::block_on(async {
        let mut exports = Vec::new();
        for consumer in ["CLI", "GUI"] {
            let Fixture {
                case,
                target,
                state,
                original,
                template,
                context,
                head,
                cas,
                generated,
            } = fault_fixture().await;
            assert!(!target.exists());
            assert_eq!(template.generated.lock().unwrap().len(), 2);
            let evidence = case.join("original-evidence");
            std::fs::create_dir(&evidence).unwrap();
            std::fs::write(evidence.join("HEAD.json"), &head).unwrap();
            for (relative, bytes) in &cas {
                let path = evidence.join(".cell").join(relative);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            }
            let mut documents = Vec::new();
            for (asset, bytes) in generated {
                decode_program(&bytes).unwrap();
                let path = evidence.join(format!("{asset}.bp"));
                std::fs::write(&path, &bytes).unwrap();
                documents.push(serde_json::json!({"asset":asset,"bytes_file":path,"digest":db::BlobId::for_bytes(&bytes)}));
            }
            let manifest = serde_json::json!({"purpose":"EXTERNAL_FIXTURE_ONLY","consumer":consumer,"recovery_pass":false,"target":target,"user_state_root":state,"context_file":case.join("recovery-context.json"),"context":context,"factory_count":2,"original_evidence":evidence,"documents":documents});
            let manifest_path = case.join("manifest.json");
            std::fs::write(
                &manifest_path,
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .unwrap();
            assert!(
                !target.exists(),
                "fixture must remain unrecovered for first external consumer"
            );
            println!(
                "EXTERNAL_FIXTURE_ONLY consumer={consumer} manifest={}",
                manifest_path.display()
            );
            exports.push((target, context.publication().project()));
            drop(original);
            drop(template);
        }
        assert_ne!(exports[0].0, exports[1].0);
        assert_ne!(exports[0].1, exports[1].1);
    });
}
