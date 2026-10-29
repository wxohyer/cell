//! 正式 Native/真实 Chrome IndexedDB 共用 DomainFull 作者与持久化门。
#![cfg(feature = "memory-first-authoring")]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{
    NodeId, UiProjectAdapter,
    layout_document::{LayoutDocument, StoredSlot},
};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new(
                "/Volumes/App/codex/cell-r4d-domain-full-20261029/qa/projects",
            )
            .join(id.to_string());
            std::fs::create_dir_all(&directory).unwrap();
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        Self {}
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        #[cfg(not(target_arch = "wasm32"))]
        let p: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let p: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        p.register_domain_adapters(vec![Arc::new(UiProjectAdapter::new())])
            .unwrap();
        p
    }
    fn locator(&self, project: db::ProjectId) -> ProjectLocator {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = project;
            ProjectLocator::DesktopPath(self.directory.join("ui.cell"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            ProjectLocator::BrowserProject(project)
        }
    }
    async fn create(&self, p: &ProjectStoreProviderHandle) -> ProjectSessionHandle {
        let request = ProjectCreateRequest {
            name: "DomainFull formal UI".into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(self.directory.join("ui.cell"))),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        };
        match ProjectLifecycleCommands::trusted_local(p.as_ref())
            .execute(ProjectLifecycleRequest::create(request))
            .await
            .outcome
        {
            ProjectLifecycleOutcome::Created(s) => s,
            _ => panic!("formal empty create failed"),
        }
    }
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let cursor = s.edit_cursor().unwrap();
    let r = s
        .accept_session_edit(
            cid,
            command,
            "QA DomainFull".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(r.command_id, cid);
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{r:?}"
    );
    assert_eq!(r.to.seq, cursor.seq + 1);
    r
}
async fn create_ui(s: &ProjectSessionHandle) -> db::AssetId {
    edit(
        s,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: s.manifest().project_id,
            },
            name: "Full.eui".into(),
            kind: db::AssetKind::Custom("ui".into()),
        },
    )
    .await;
    let catalog = s.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 1);
    *catalog.assets.keys().next().unwrap()
}
async fn author(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn document(s: &ProjectSessionHandle, asset: db::AssetId) -> LayoutDocument {
    let a = author(s, asset).await;
    UiProjectAdapter::new()
        .decode_layout(a.document.bytes.materialize(8 << 20).unwrap())
        .unwrap()
}
async fn action(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    node: NodeId,
    op: &str,
    args: BTreeMap<SemanticName, SemanticValue>,
) -> ProjectCommand {
    let a = author(s, asset).await;
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: UiProjectAdapter::widget_reference(asset, node),
            operation: op.parse().unwrap(),
            arguments: args,
            expected_revision: Some(a.document.revision),
            dry_run: false,
        },
    }
}
fn prop(name: &str, value: SemanticValue) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (
            "ui.property_name".parse().unwrap(),
            SemanticValue::Text(name.into()),
        ),
        ("ui.property_value".parse().unwrap(), value),
    ])
}
async fn create_node(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    parent: NodeId,
    tag: &str,
) -> NodeId {
    let before = document(s, asset).await;
    edit(
        s,
        action(
            s,
            asset,
            parent,
            "ui.widget_create",
            BTreeMap::from([(
                "ui.widget_kind".parse().unwrap(),
                SemanticValue::Text(tag.into()),
            )]),
        )
        .await,
    )
    .await;
    let after = document(s, asset).await;
    assert_eq!(
        after.nodes[&parent].children.len(),
        before.nodes[&parent].children.len() + 1
    );
    after.nodes[&parent].children.last().unwrap().child
}
async fn save(s: &ProjectSessionHandle, history: ProjectSessionSaveHistory) {
    let id = SystemIdGenerator.generate();
    let r = s
        .save_all_session_edits_with_history(
            id,
            "QA Save exact source".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
            history,
        )
        .await
        .unwrap();
    assert_eq!(r.command.command_id, id);
    assert_eq!(r.command.status, ProjectCommandStatus::Applied);
}
async fn saved(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    revision: db::AssetRevisionId,
) -> Vec<u8> {
    s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            revision,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
    .bytes
}
#[cfg(not(target_arch = "wasm32"))]
fn file_hashes(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, db::BlobId> {
    fn walk(
        root: &std::path::Path,
        p: &std::path::Path,
        out: &mut BTreeMap<std::path::PathBuf, db::BlobId>,
    ) {
        for item in std::fs::read_dir(p).unwrap() {
            let p = item.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_owned(),
                    db::BlobId::for_bytes(&std::fs::read(p).unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
async fn history_case() {
    let b = Backend::new();
    let p = b.provider().await;
    let s = b.create(&p).await;
    let asset = create_ui(&s).await;
    let root = UiProjectAdapter::initial_root(asset);
    assert!(
        s.current_catalog().unwrap().assets[&asset]
            .current_revision
            .is_none(),
        "born has no fake Saved"
    );
    let frame = create_node(&s, asset, root, "Frame").await;
    let doc = document(&s, asset).await;
    let content = doc.nodes[&frame].children[0].child;
    assert_eq!(doc.nodes[&content].tag, "AnchorPanel");
    assert_eq!(doc.nodes[&frame].children[0].slot, StoredSlot::Content {});
    let label = create_node(&s, asset, content, "Label").await;
    let creation = document(&s, asset).await;
    let created_ids = creation.nodes.keys().copied().collect::<Vec<_>>();
    for (key, value) in [
        ("text", SemanticValue::Text("N 完整树🙂".into())),
        ("name", SemanticValue::Text("saved_label".into())),
        ("visible", SemanticValue::Bool(false)),
    ] {
        edit(
            &s,
            action(&s, asset, label, "ui.property_set", prop(key, value)).await,
        )
        .await;
    }
    let no_op_before = (
        s.edit_cursor().unwrap(),
        s.history_state().unwrap(),
        author(&s, asset).await.document.revision,
    );
    let no_op = action(
        &s,
        asset,
        label,
        "ui.property_set",
        prop("visible", SemanticValue::Bool(false)),
    )
    .await;
    let no_op_result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            no_op,
            "QA exact same value".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        no_op_result.status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(
        no_op_before,
        (
            s.edit_cursor().unwrap(),
            s.history_state().unwrap(),
            author(&s, asset).await.document.revision
        )
    );
    assert!(no_op_result.changes.is_empty());
    let n = document(&s, asset).await;
    edit(&s, ProjectCommand::Undo).await;
    assert!(document(&s, asset).await.nodes[&label].visible);
    edit(&s, ProjectCommand::Redo).await;
    assert_eq!(
        UiProjectAdapter::new()
            .encode_layout(&document(&s, asset).await)
            .unwrap(),
        UiProjectAdapter::new().encode_layout(&n).unwrap()
    );
    assert_eq!(
        document(&s, asset)
            .await
            .nodes
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        created_ids
    );
    save(&s, ProjectSessionSaveHistory::Checkpoint).await;
    let cat = s.current_catalog().unwrap();
    let revision_n = cat.assets[&asset].current_revision.unwrap();
    let bytes_n = saved(&s, asset, revision_n).await;
    assert_eq!(
        db::BlobId::for_bytes(&bytes_n),
        cat.revisions[&revision_n]
            .blobs
            .iter()
            .find(|r| r.role == "content")
            .unwrap()
            .blob
    );
    edit(
        &s,
        action(
            &s,
            asset,
            label,
            "ui.property_set",
            prop("text", SemanticValue::Text("M 未保存 tail".into())),
        )
        .await,
    )
    .await;
    assert_eq!(saved(&s, asset, revision_n).await, bytes_n);
    let full_tail = create_node(&s, asset, content, "Label").await;
    assert_ne!(full_tail, label);
    let final_ids = document(&s, asset)
        .await
        .nodes
        .keys()
        .copied()
        .collect::<Vec<_>>();
    save(&s, ProjectSessionSaveHistory::Preserve).await;
    let revision_m = s.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    assert_ne!(revision_m, revision_n);
    assert_eq!(saved(&s, asset, revision_n).await, bytes_n);
    s.flush_session_recovery().await.unwrap();
    let expected = author(&s, asset)
        .await
        .document
        .bytes
        .materialize(8 << 20)
        .unwrap()
        .to_vec();
    let project = s.manifest().project_id;
    drop(s);
    drop(p);
    // Provider/backend 重开与外部CLI新进程冷开分别计门。
    let p = b.provider().await;
    let s = p
        .open_project(b.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(
        author(&s, asset)
            .await
            .document
            .bytes
            .materialize(8 << 20)
            .unwrap(),
        expected
    );
    let doc = document(&s, asset).await;
    assert_eq!(doc.nodes[&label].text, "M 未保存 tail");
    assert_eq!(doc.nodes.keys().copied().collect::<Vec<_>>(), final_ids);
    edit(
        &s,
        action(
            &s,
            asset,
            label,
            "ui.property_set",
            prop("text", SemanticValue::Text("cold continued".into())),
        )
        .await,
    )
    .await;
    save(&s, ProjectSessionSaveHistory::Checkpoint).await;
    assert_eq!(
        document(&s, asset).await.nodes[&label].text,
        "cold continued"
    );
}
async fn rejection_case() {
    let b = Backend::new();
    let p = b.provider().await;
    let s = b.create(&p).await;
    let asset = create_ui(&s).await;
    let root = UiProjectAdapter::initial_root(asset);
    let label = create_node(&s, asset, root, "Label").await;
    for (op, args) in [
        (
            "ui.property_set",
            prop("attribute.width", SemanticValue::Text("200".into())),
        ),
        (
            "ui.property_set",
            prop("visible", SemanticValue::Text("false".into())),
        ),
        ("ui.widget_delete", BTreeMap::new()),
        ("ui.properties_set", BTreeMap::new()),
        ("ui.widget_paste", BTreeMap::new()),
    ] {
        let target = if op == "ui.widget_delete" {
            root
        } else {
            label
        };
        let command = action(&s, asset, target, op, args).await;
        let before = (
            author(&s, asset)
                .await
                .document
                .bytes
                .materialize(8 << 20)
                .unwrap()
                .to_vec(),
            s.edit_cursor().unwrap(),
            s.history_state().unwrap(),
            s.current_catalog().unwrap(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        let files = file_hashes(&b.directory.join("ui.cell"));
        let result = s
            .accept_session_edit(
                SystemIdGenerator.generate(),
                command,
                "QA pure refusal".into(),
                s.current_project_revision().unwrap(),
                s.edit_cursor().unwrap(),
            )
            .await;
        assert!(
            !result
                .as_ref()
                .is_ok_and(|r| r.status == ProjectSessionEditStatus::AcceptedInSession),
            "invalid command cannot be accepted: {result:?}"
        );
        assert_eq!(
            before,
            (
                author(&s, asset)
                    .await
                    .document
                    .bytes
                    .materialize(8 << 20)
                    .unwrap()
                    .to_vec(),
                s.edit_cursor().unwrap(),
                s.history_state().unwrap(),
                s.current_catalog().unwrap()
            )
        );
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(file_hashes(&b.directory.join("ui.cell")), files);
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn domain_full_ui_tree_history_saved_and_reopen() {
    pollster::block_on(history_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn domain_full_ui_tree_history_saved_and_reopen() {
    history_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn domain_full_ui_rejections_preserve_author_history_and_files() {
    pollster::block_on(rejection_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn domain_full_ui_rejections_preserve_author_history_and_files() {
    rejection_case().await;
}

async fn actual_head(backend: &Backend, project: db::ProjectId) -> serde_json::Value {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = project;
        serde_json::from_slice(
            &std::fs::read(backend.directory.join("ui.cell/.cell/HEAD.json")).unwrap(),
        )
        .unwrap()
    }
    #[cfg(target_arch = "wasm32")]
    {
        use cell_storage::AsyncStorage;
        // 同一正式项目的原数据库名；仅观察 HEAD，不取得会话 writer 或发布。
        let storage =
            cell_storage::WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
                .await
                .unwrap();
        let path =
            cell_storage::VirtualPath::new(cell_storage::StorageScheme::Project, ".cell/HEAD.json")
                .unwrap();
        serde_json::from_slice(
            &storage
                .read_async(&path, &OperationContext::default().with_budget(4096))
                .await
                .unwrap(),
        )
        .unwrap()
    }
}
async fn natural_checkpoint_case() {
    let b = Backend::new();
    let p = b.provider().await;
    let s = b.create(&p).await;
    let asset = create_ui(&s).await;
    let root = UiProjectAdapter::initial_root(asset);
    let label = create_node(&s, asset, root, "Label").await;
    save(&s, ProjectSessionSaveHistory::Checkpoint).await;
    let sibling = create_node(&s, asset, root, "Label").await;
    assert_ne!(sibling, label);
    let mut previous = actual_head(&b, s.manifest().project_id).await;
    let mut observed = Vec::new();
    let mut full_before = full_effect_digests(&b, s.manifest().project_id).await;
    for round in 0..2 {
        for index in 0..260 {
            let to = if index % 2 == 0 { 1 } else { 0 };
            edit(
                &s,
                action(
                    &s,
                    asset,
                    label,
                    "ui.widget_reorder",
                    BTreeMap::from([("ui.index".parse().unwrap(), SemanticValue::Integer(to))]),
                )
                .await,
            )
            .await;
        }
        s.flush_session_recovery().await.unwrap();
        let current = actual_head(&b, s.manifest().project_id).await;
        let covered = current["root_view"]["covered_sequence"].as_u64().unwrap();
        let prior = previous["root_view"]["covered_sequence"].as_u64().unwrap();
        assert!(
            covered >= prior + 256,
            "real natural checkpoint must advance covered sequence, not merely flush WAL"
        );
        assert_ne!(
            current["root_view"]["checkpoint"],
            previous["root_view"]["checkpoint"]
        );
        let full_after = full_effect_digests(&b, s.manifest().project_id).await;
        assert!(
            full_after.difference(&full_before).count() >= 260,
            "each forced structural reorder must create actual DomainFull effect"
        );
        println!(
            "round={round} covered={covered} full_effects_added={}",
            full_after.difference(&full_before).count()
        );
        full_before = full_after;
        observed.push(covered);
        previous = current;
    }
    assert_eq!(observed.len(), 2);
    save(&s, ProjectSessionSaveHistory::Preserve).await;
    let expected = author(&s, asset)
        .await
        .document
        .bytes
        .materialize(8 << 20)
        .unwrap()
        .to_vec();
    let project = s.manifest().project_id;
    drop(s);
    drop(p);
    let p = b.provider().await;
    let s = p
        .open_project(b.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(
        author(&s, asset)
            .await
            .document
            .bytes
            .materialize(8 << 20)
            .unwrap(),
        expected,
        "latest proof cold validation must accept Full after two real checkpoints"
    );
    edit(
        &s,
        action(
            &s,
            asset,
            label,
            "ui.property_set",
            prop(
                "text",
                SemanticValue::Text("after two CP cold write".into()),
            ),
        )
        .await,
    )
    .await;
    save(&s, ProjectSessionSaveHistory::Checkpoint).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn domain_full_two_natural_checkpoints_latest_proof_and_cold_continue() {
    pollster::block_on(natural_checkpoint_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn domain_full_two_natural_checkpoints_latest_proof_and_cold_continue() {
    natural_checkpoint_case().await;
}

// 独立只读枚举实际CAS Effect envelope；不以operation名字猜typed/Full。
async fn full_effect_digests(
    backend: &Backend,
    project: db::ProjectId,
) -> std::collections::BTreeSet<db::BlobId> {
    fn observe(bytes: &[u8], out: &mut std::collections::BTreeSet<db::BlobId>) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) {
            if v["role"] == "effect" && v["payload"]["kind"] == "domain_full" {
                assert_eq!(v["version"], 3);
                out.insert(db::BlobId::for_bytes(bytes));
            }
        }
    }
    let mut found = std::collections::BTreeSet::new();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = project;
        let mut dirs = vec![backend.directory.join("ui.cell/.cell/objects")];
        while let Some(dir) = dirs.pop() {
            for item in std::fs::read_dir(dir).unwrap() {
                let p = item.unwrap().path();
                if p.is_dir() {
                    dirs.push(p)
                } else {
                    let bytes = std::fs::read(&p).unwrap();
                    assert_eq!(
                        p.file_name().unwrap().to_str().unwrap(),
                        db::BlobId::for_bytes(&bytes).hex()
                    );
                    observe(&bytes, &mut found);
                }
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        use cell_storage::AsyncStorage;
        let _ = backend;
        let storage =
            cell_storage::WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
                .await
                .unwrap();
        let mut dirs = vec![
            cell_storage::VirtualPath::new(cell_storage::StorageScheme::Project, ".cell/objects")
                .unwrap(),
        ];
        while let Some(dir) = dirs.pop() {
            for item in storage.list_async(&dir).await.unwrap() {
                if item.is_directory {
                    dirs.push(item.path)
                } else {
                    assert!(item.len <= 8 << 20);
                    let bytes = storage
                        .read_async(
                            &item.path,
                            &OperationContext::default().with_budget(8 << 20),
                        )
                        .await
                        .unwrap();
                    assert_eq!(
                        item.path.path().rsplit('/').next().unwrap(),
                        db::BlobId::for_bytes(&bytes).hex()
                    );
                    observe(&bytes, &mut found);
                }
            }
        }
    }
    found
}
