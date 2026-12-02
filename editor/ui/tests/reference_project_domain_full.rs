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
            let directory = std::env::var_os("CELL_UI_QA_PROJECTS")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    "/Volumes/App/codex/cell-r4d-domain-full-20261029/qa/projects".into()
                })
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
    s.flush_session_recovery().await.unwrap();
    let full_before = effect_digests(&b, s.manifest().project_id, "domain_full").await;
    // 保留正式 Adapter 的 typed 优先；只用它真实返回 None 的大文本转入 Full。
    for text in ["x".repeat(65 * 1024), "M 未保存 tail".into()] {
        let command = action(
            &s,
            asset,
            label,
            "ui.property_set",
            prop("text", SemanticValue::Text(text)),
        )
        .await;
        assert_real_typed_none(&s, asset, &command).await;
        edit(&s, command).await;
    }
    s.flush_session_recovery().await.unwrap();
    let full_after = effect_digests(&b, s.manifest().project_id, "domain_full").await;
    assert_eq!(
        full_after.difference(&full_before).count(),
        2,
        "mixed typed/Full/typed history must persist two actual Full effects"
    );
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
            prop(
                "attribute.on-click",
                SemanticValue::Text("unbound_action".into()),
            ),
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

async fn render_surface_case() {
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    const FIELD: &str = "attribute.render-surface";
    const KEY: &str = "render-surface";
    let backend = Backend::new();
    let provider = backend.provider().await;
    let session = backend.create(&provider).await;
    let project = session.manifest().project_id;
    let asset = create_ui(&session).await;
    let root = UiProjectAdapter::initial_root(asset);
    let plot = create_node(&session, asset, root, "Plot").await;
    let label = create_node(&session, asset, root, "Label").await;
    let before = document(&session, asset).await;
    let batch = |targets: [NodeId; 2]| {
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            targets
                .into_iter()
                .map(|node| UiPropertyEdit {
                    node,
                    property: FIELD.into(),
                    value: SemanticValue::Text("cached".into()),
                })
                .collect(),
        )
        .unwrap()
    };
    let invalid = batch([root, label]);
    let rejection = action(
        &session,
        asset,
        invalid.target,
        invalid.operation,
        invalid.arguments,
    )
    .await;
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            rejection,
            "Invalid surface batch".into(),
            session.current_project_revision().unwrap(),
            cursor,
        )
        .await;
    assert!(
        !result
            .as_ref()
            .is_ok_and(|result| result.status == ProjectSessionEditStatus::AcceptedInSession)
    );
    assert_eq!(cursor, session.edit_cursor().unwrap());
    assert_eq!(history, session.history_state().unwrap());
    assert_eq!(before, document(&session, asset).await);

    let plan = batch([root, plot]);
    let command = action(&session, asset, plan.target, plan.operation, plan.arguments).await;
    let accepted = edit(&session, command).await;
    assert_eq!(accepted.history.undo_len, history.undo_len + 1);
    let cached = document(&session, asset).await;
    assert_eq!(cached.nodes[&root].attributes[KEY], "cached");
    assert_eq!(cached.nodes[&plot].attributes[KEY], "cached");
    assert_eq!(cached.nodes[&label], before.nodes[&label]);
    save(&session, ProjectSessionSaveHistory::Preserve).await;
    let cached_revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    drop(session);
    drop(provider);

    let provider = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(document(&session, asset).await, cached);
    let clear = action(
        &session,
        asset,
        plot,
        "ui.property_set",
        prop(FIELD, SemanticValue::Null),
    )
    .await;
    edit(&session, clear).await;
    let cleared = document(&session, asset).await;
    assert!(!cleared.nodes[&plot].attributes.contains_key(KEY));
    assert_eq!(cleared.nodes[&root].attributes[KEY], "cached");
    save(&session, ProjectSessionSaveHistory::Preserve).await;
    let previous = saved(&session, asset, cached_revision).await;
    assert_eq!(
        UiProjectAdapter::new().decode_layout(&previous).unwrap(),
        cached
    );
    drop(session);
    drop(provider);

    let provider = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(document(&session, asset).await, cleared);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn render_surface_author_command_survives_exact_save_and_reopen() {
    pollster::block_on(render_surface_case());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn render_surface_author_command_survives_exact_save_and_reopen() {
    render_surface_case().await;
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
async fn assert_real_typed_none(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    command: &ProjectCommand,
) {
    let ProjectCommand::ApplySemanticAction { request, .. } = command else {
        panic!("expected semantic request")
    };
    let before = author(s, asset).await;
    // 正式 author read 返回授权完整字节投影，不保证暴露内部 owning Arc。
    // 从这些精确字节用原正式 Adapter 重开，独立核对同 revision 的真实 typed 行为；
    // 随后的正式 Session 命令及实际 CAS Effect 仍单独证明运行路由。
    let body = UiProjectAdapter::new()
        .open_working_state(asset, before.document.bytes.materialize(8 << 20).unwrap())
        .unwrap()
        .expect("real adapter owning source");
    assert!(
        body.prepare_action(asset, before.document.revision, request)
            .unwrap()
            .is_none(),
        "the production typed reducer must return legal None, not Err or an injected test fallback"
    );
}

#[derive(Clone, Debug, PartialEq)]
struct PhysicalHistory {
    undo: Vec<serde_json::Value>,
    redo: Vec<serde_json::Value>,
    charged_bytes: u64,
}

async fn cas_payload(
    backend: &Backend,
    project: db::ProjectId,
    reference: &serde_json::Value,
) -> serde_json::Value {
    assert_eq!(reference["version"], 3);
    assert_eq!(reference["project"], serde_json::to_value(project).unwrap());
    let hex = reference["digest"]
        .as_str()
        .unwrap()
        .strip_prefix("blob:")
        .unwrap();
    assert_eq!(hex.len(), 64);
    assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let length = reference["length"].as_u64().unwrap();
    assert!(length <= 8 << 20);
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = std::fs::read(
        backend
            .directory
            .join(format!("ui.cell/.cell/objects/{}/{hex}", &hex[..2])),
    )
    .unwrap();
    #[cfg(target_arch = "wasm32")]
    let bytes = {
        use cell_storage::AsyncStorage;
        let _ = backend;
        let storage =
            cell_storage::WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
                .await
                .unwrap();
        let path = cell_storage::VirtualPath::new(
            cell_storage::StorageScheme::Project,
            format!(".cell/objects/{}/{hex}", &hex[..2]),
        )
        .unwrap();
        storage
            .read_async(&path, &OperationContext::default().with_budget(8 << 20))
            .await
            .unwrap()
    };
    assert_eq!(bytes.len() as u64, length);
    assert_eq!(
        reference["digest"],
        serde_json::to_value(db::BlobId::for_bytes(&bytes)).unwrap()
    );
    let envelope: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for field in ["version", "project", "role"] {
        assert_eq!(envelope[field], reference[field]);
    }
    envelope["payload"].clone()
}

async fn history_stack(
    backend: &Backend,
    project: db::ProjectId,
    root: &serde_json::Value,
) -> Vec<serde_json::Value> {
    let mut pending = vec![root.clone()];
    let mut entries = Vec::new();
    let mut nodes = std::collections::BTreeSet::new();
    while let Some(reference) = pending.pop() {
        if reference.is_null() {
            continue;
        }
        assert_eq!(reference["role"], "history_node");
        assert!(
            nodes.insert(reference["digest"].as_str().unwrap().to_owned()),
            "one history stack cannot cycle or duplicate a leaf"
        );
        assert!(nodes.len() <= 2 * db::HistoryLimits::default().max_operations());
        let node = cas_payload(backend, project, &reference).await;
        match node["kind"].as_str().unwrap() {
            "leaf" => {
                assert_eq!(node["entry"]["role"], "history_entry");
                entries.push(node["entry"].clone());
            }
            "branch" => {
                pending.push(node["right"].clone());
                pending.push(node["left"].clone());
            }
            other => panic!("unexpected history node kind {other}"),
        }
    }
    entries
}

async fn physical_history(
    backend: &Backend,
    project: db::ProjectId,
    head: &serde_json::Value,
) -> PhysicalHistory {
    assert_eq!(head["phase"], "ready");
    let state = if head["root_view"]["wal_tip"].is_null() {
        let checkpoint = cas_payload(backend, project, &head["root_view"]["checkpoint"]).await;
        cas_payload(backend, project, &checkpoint["state"]).await
    } else {
        let frame = cas_payload(backend, project, &head["root_view"]["wal_tip"]).await;
        cas_payload(backend, project, &frame["state"]).await
    };
    let history = cas_payload(backend, project, &state["history"]).await;
    let undo = history_stack(backend, project, &history["undo"]).await;
    let redo = history_stack(backend, project, &history["redo"]).await;
    assert_eq!(undo.len() as u64, history["undo_count"].as_u64().unwrap());
    assert_eq!(redo.len() as u64, history["redo_count"].as_u64().unwrap());
    let charged_bytes = history["charged_bytes"].as_u64().unwrap();
    let limits = db::HistoryLimits::default();
    assert!(undo.len() + redo.len() <= limits.max_operations());
    assert!(
        charged_bytes <= limits.max_bytes() as u64,
        "physical retained history must stay within the original byte policy"
    );
    PhysicalHistory {
        undo,
        redo,
        charged_bytes,
    }
}

async fn producer_cids(
    backend: &Backend,
    project: db::ProjectId,
    entries: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    let mut cids = Vec::new();
    for reference in entries {
        let entry = cas_payload(backend, project, reference).await;
        assert_eq!(entry["origin"]["kind"], "single");
        let request = cas_payload(backend, project, &entry["origin"]["request"]).await;
        let cid = match request["kind"].as_str().unwrap() {
            "author" => request["value"]["command"]["command_id"].clone(),
            "save" => request["value"]["command_id"].clone(),
            other => panic!("unexpected producer input {other}"),
        };
        assert!(cid.is_string());
        cids.push(cid);
    }
    cids
}

fn settled_fact(
    s: &ProjectSessionHandle,
    query: &ProjectCommandResultQuery,
    expired: bool,
) -> ProjectSettledCommandFact {
    match s
        .query_command_result(query, &OperationContext::default())
        .unwrap()
    {
        ProjectCommandResultState::Settled { fact, details } => {
            assert_eq!(fact.outcome, ProjectSettledCommandOutcome::AuthorAccepted);
            if expired {
                assert!(
                    matches!(details, ProjectCommandResultDetails::Expired),
                    "a confirmed Preserve Save retires old details"
                );
            }
            fact
        }
        other => panic!("original CID fact lost: {other:?}"),
    }
}

async fn edit_with_fact(
    s: &ProjectSessionHandle,
    command: ProjectCommand,
) -> (ProjectCommandResultQuery, ProjectSettledCommandFact) {
    let cid = SystemIdGenerator.generate();
    let cursor = s.edit_cursor().unwrap();
    let plan = s
        .prepare_session_edit(
            cid,
            command,
            "QA DomainFull".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    let query = plan
        .result_query(1 << 20)
        .expect("the original bounded prepared input provides its exact fact query");
    let applied = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(applied.command_id, cid);
    assert_eq!(
        applied.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{applied:?}"
    );
    assert_eq!(applied.from, cursor);
    assert_eq!(applied.to.seq, cursor.seq + 1);
    let fact = settled_fact(s, &query, false);
    assert_eq!(fact.command_id, cid);
    assert_eq!(fact.from, applied.from);
    assert_eq!(fact.to, applied.to);
    (query, fact)
}

async fn assert_appended_history(
    backend: &Backend,
    project: db::ProjectId,
    before: &PhysicalHistory,
    after: &PhysicalHistory,
    appended_cids: &[serde_json::Value],
    allow_old_prefix_trim: bool,
) -> usize {
    assert!(before.redo.is_empty() && after.redo.is_empty());
    assert!(
        after.undo.len() >= appended_cids.len(),
        "newest accepted entries must remain available"
    );
    let retained = after.undo.len() - appended_cids.len();
    assert!(retained <= before.undo.len());
    assert_eq!(
        after.undo[..retained],
        before.undo[before.undo.len() - retained..],
        "normal bounded admission may only remove the oldest prefix, never rewrite or reorder retained entries"
    );
    assert_eq!(
        producer_cids(backend, project, &after.undo[retained..]).await,
        appended_cids,
        "every newest entry keeps its actual original CID"
    );
    let trimmed = before.undo.len() - retained;
    if !allow_old_prefix_trim {
        assert_eq!(
            trimmed, 0,
            "small typed workload must retain the complete original history"
        );
    }
    trimmed
}

async fn preserve_details_after_natural_cp(
    backend: &Backend,
    s: &ProjectSessionHandle,
    before: &PhysicalHistory,
    facts: &[(ProjectCommandResultQuery, ProjectSettledCommandFact)],
) -> serde_json::Value {
    let project = s.manifest().project_id;
    let cids_before = producer_cids(backend, project, &before.undo).await;
    let live_history_before = s.history_state().unwrap();
    save(s, ProjectSessionSaveHistory::Preserve).await;
    let head = actual_head(backend, project).await;
    let after = physical_history(backend, project, &head).await;
    assert_eq!(
        &after, before,
        "Preserve must keep complete remaining EntryRefs and charges"
    );
    assert_eq!(s.history_state().unwrap(), live_history_before);
    assert_eq!(
        producer_cids(backend, project, &after.undo).await,
        cids_before,
        "Preserve adds no new producer and keeps exact original CID order"
    );
    for (query, expected) in facts {
        assert_eq!(settled_fact(s, query, true), *expected);
    }
    println!(
        "formal_preserve_retired_details original_facts={} retained_undo={} charged_bytes={} excluded_save_checkpoint={}",
        facts.len(),
        after.undo.len(),
        after.charged_bytes,
        head["root_view"]["checkpoint"]["digest"]
    );
    head
}

async fn natural_checkpoint_case(full_properties: bool) {
    let b = Backend::new();
    let p = b.provider().await;
    let s = b.create(&p).await;
    let asset = create_ui(&s).await;
    let root = UiProjectAdapter::initial_root(asset);
    let label = create_node(&s, asset, root, "Label").await;
    save(&s, ProjectSessionSaveHistory::Checkpoint).await;
    let sibling = create_node(&s, asset, root, "Label").await;
    assert_ne!(sibling, label);
    // 已确认 sibling 先落盘，再冻结 CAS 基线；不放宽每轮260的精确差集。
    s.flush_session_recovery().await.unwrap();
    let project = s.manifest().project_id;
    let kind = if full_properties {
        "domain_full"
    } else {
        "domain"
    };
    let other = if full_properties {
        "domain"
    } else {
        "domain_full"
    };
    let mut comparison_head = actual_head(&b, project).await;
    let mut history = physical_history(&b, project, &comparison_head).await;
    let initial_history_len = history.undo.len();
    let mut before_effects = effect_digests(&b, project, kind).await;
    let unchanged = effect_digests(&b, project, other).await;
    let mut original_facts = Vec::new();
    let mut appended_cids = Vec::new();
    let mut natural_cps = 0usize;
    let mut trimmed_prefix = 0usize;
    let long = "x".repeat(65 * 1024);
    for round in 0..2 {
        let prior_natural = natural_cps;
        for index in 0..260 {
            let command = if full_properties {
                let text = if index % 2 == 0 {
                    long.clone()
                } else {
                    String::new()
                };
                let command = action(
                    &s,
                    asset,
                    label,
                    "ui.property_set",
                    prop("text", SemanticValue::Text(text)),
                )
                .await;
                assert_real_typed_none(&s, asset, &command).await;
                command
            } else {
                let to = if index % 2 == 0 { 1 } else { 0 };
                action(
                    &s,
                    asset,
                    label,
                    "ui.widget_reorder",
                    BTreeMap::from([("ui.index".parse().unwrap(), SemanticValue::Integer(to))]),
                )
                .await
            };
            let (query, fact) = edit_with_fact(&s, command).await;
            appended_cids.push(serde_json::to_value(fact.command_id).unwrap());
            original_facts.push((query, fact));
            if (index + 1) % 4 == 0 {
                // 这是普通恢复同步，不是显式 checkpoint。生产按 COUNT>=256 或
                // WAL>=8MiB 自然触发；小段观察避免先撞既有16MiB详情背压。
                s.flush_session_recovery().await.unwrap();
                let head = actual_head(&b, project).await;
                let current_history = physical_history(&b, project, &head).await;
                trimmed_prefix += assert_appended_history(
                    &b,
                    project,
                    &history,
                    &current_history,
                    &appended_cids,
                    full_properties,
                )
                .await;
                appended_cids.clear();
                history = current_history;
                let changed =
                    head["root_view"]["checkpoint"] != comparison_head["root_view"]["checkpoint"];
                if changed {
                    let covered = head["root_view"]["covered_sequence"].as_u64().unwrap();
                    let prior = comparison_head["root_view"]["covered_sequence"]
                        .as_u64()
                        .unwrap();
                    let last = head["root_view"]["last_sequence"].as_u64().unwrap();
                    assert!(
                        covered > prior && covered <= last,
                        "Save-free ordinary recovery must publish a real new covered prefix"
                    );
                    natural_cps += 1;
                    println!(
                        "observed_natural_checkpoint round={round} edits={} actual_kind={kind} prior_covered={prior} covered={covered} physical_last={last} checkpoint={}",
                        original_facts.len(),
                        head["root_view"]["checkpoint"]["digest"]
                    );
                    comparison_head = if full_properties {
                        // 仅在 Save 前独立观察自然 CP 后才正式 Preserve 退休 details。
                        // Save 自己必建 CP，因此其 HEAD 只作为下一段基线，绝不计自然。
                        preserve_details_after_natural_cp(&b, &s, &history, &original_facts).await
                    } else {
                        head
                    };
                } else {
                    comparison_head = head;
                }
            }
        }
        assert!(appended_cids.is_empty());
        assert!(
            natural_cps > prior_natural,
            "each 260-edit window must contain an independently observed natural checkpoint"
        );
        let after_effects = effect_digests(&b, project, kind).await;
        assert_eq!(
            after_effects.difference(&before_effects).count(),
            260,
            "all 260 edits keep their actual persisted effect kind"
        );
        assert_eq!(
            effect_digests(&b, project, other).await,
            unchanged,
            "Preserve, typed precedence and Full fallback cannot silently switch producer kinds"
        );
        println!(
            "completed_natural_cp_window round={round} actual_kind={kind} effects_added=260 natural_cps={natural_cps} retained_undo={} trimmed_old_prefix={trimmed_prefix} history_charge={}",
            history.undo.len(),
            history.charged_bytes
        );
        before_effects = after_effects;
    }
    assert_eq!(original_facts.len(), 520);
    assert_eq!(
        original_facts
            .iter()
            .map(|(_, fact)| fact.command_id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        520,
        "all 520 original CIDs must remain distinct"
    );
    assert!(natural_cps >= 2);
    if !full_properties {
        assert_eq!(history.undo.len(), initial_history_len + 520);
    }
    let final_head = preserve_details_after_natural_cp(&b, &s, &history, &original_facts).await;
    let final_history = physical_history(&b, project, &final_head).await;
    let final_producers = producer_cids(&b, project, &final_history.undo).await;
    let expected = author(&s, asset)
        .await
        .document
        .bytes
        .materialize(8 << 20)
        .unwrap()
        .to_vec();
    let expected_ids = document(&s, asset)
        .await
        .nodes
        .keys()
        .copied()
        .collect::<Vec<_>>();
    let expected_history = s.history_state().unwrap();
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
        "latest proof accepts exact remaining history after two real natural checkpoints and explicit Preserve boundaries"
    );
    assert_eq!(
        document(&s, asset)
            .await
            .nodes
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        expected_ids
    );
    assert_eq!(s.history_state().unwrap(), expected_history);
    let cold_head = actual_head(&b, project).await;
    let cold_history = physical_history(&b, project, &cold_head).await;
    assert_eq!(cold_history, final_history);
    assert_eq!(
        producer_cids(&b, project, &cold_history.undo).await,
        final_producers
    );
    for (query, expected) in &original_facts {
        assert_eq!(
            settled_fact(&s, query, true),
            *expected,
            "all original CIDs survive detail retirement, bounded history trimming and cold reopen"
        );
    }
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
fn typed_structure_two_natural_checkpoints_latest_proof_and_cold_continue() {
    pollster::block_on(natural_checkpoint_case(false));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn typed_structure_two_natural_checkpoints_latest_proof_and_cold_continue() {
    natural_checkpoint_case(false).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn domain_full_two_natural_checkpoints_latest_proof_and_cold_continue() {
    pollster::block_on(natural_checkpoint_case(true));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn domain_full_two_natural_checkpoints_latest_proof_and_cold_continue() {
    natural_checkpoint_case(true).await;
}

// 独立只读枚举实际CAS Effect envelope；不以operation名字猜typed/Full。
async fn effect_digests(
    backend: &Backend,
    project: db::ProjectId,
    kind: &str,
) -> std::collections::BTreeSet<db::BlobId> {
    fn observe(bytes: &[u8], kind: &str, out: &mut std::collections::BTreeSet<db::BlobId>) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) {
            if v["role"] == "effect" && v["payload"]["kind"] == kind {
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
                    observe(&bytes, kind, &mut found);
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
                    observe(&bytes, kind, &mut found);
                }
            }
        }
    }
    found
}

// Diagnostic only: replay the preserved Native QA input without repeating 520 warm edits.
// A pass here is not a fresh long-flow/Native+Chrome acceptance result.
#[cfg(not(target_arch = "wasm32"))]
fn replay_project_inventory(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, db::BlobId> {
    fn visit(
        root: &std::path::Path,
        path: &std::path::Path,
        output: &mut BTreeMap<std::path::PathBuf, db::BlobId>,
    ) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            assert!(
                !metadata.file_type().is_symlink(),
                "replay inventory rejects symlinks: {}",
                path.display()
            );
            if metadata.is_dir() {
                visit(root, &path, output);
            } else {
                assert!(
                    metadata.is_file(),
                    "replay inventory requires ordinary files: {}",
                    path.display()
                );
                output.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    db::BlobId::for_bytes(&std::fs::read(&path).unwrap()),
                );
            }
        }
    }
    let mut output = BTreeMap::new();
    visit(root, root, &mut output);
    output
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "diagnostic only; requires CELL_D1_REPLAY_PROJECT_PATH inside this task's preserved QA projects"]
fn native_retained_project_readonly_cold_replay_diagnostic() {
    let supplied = std::env::var_os("CELL_D1_REPLAY_PROJECT_PATH").expect(
        "explicit CELL_D1_REPLAY_PROJECT_PATH is required; no input is never a successful replay",
    );
    let project_root = std::path::PathBuf::from(supplied)
        .canonicalize()
        .expect("replay input must be an existing directory");
    let allowed_root =
        std::path::Path::new("/Volumes/App/codex/cell-r4d-domain-full-20261029/qa/projects")
            .canonicalize()
            .expect("this task's preserved QA root must already exist");
    let relative = project_root
        .strip_prefix(&allowed_root)
        .expect("resolved replay input must stay inside this task's codex QA project subtree");
    assert!(
        relative.components().count() >= 2,
        "replay input must belong to one QA case"
    );
    assert_eq!(
        project_root.file_name().and_then(std::ffi::OsStr::to_str),
        Some("ui.cell")
    );
    assert!(std::fs::symlink_metadata(&project_root).unwrap().is_dir());
    let b = Backend {
        directory: project_root.parent().unwrap().to_owned(),
    };
    let before = replay_project_inventory(&project_root);
    assert!(!before.is_empty());
    println!(
        "native_readonly_cold_replay_begin path={} files={}",
        project_root.display(),
        before.len()
    );
    let replay = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pollster::block_on(async {
            let provider = b.provider().await;
            let session = provider
                .open_project(
                    ProjectLocator::DesktopPath(project_root.clone()),
                    ProjectAccessMode::ReadOnly,
                )
                .await
                .map_err(|error| format!("formal Native ReadOnly open failed: {error:?}"))?;
            let project = session.manifest().project_id;
            let revision = session
                .current_project_revision()
                .map_err(|error| format!("revision read failed: {error:?}"))?;
            let catalog = session
                .current_catalog()
                .map_err(|error| format!("catalog read failed: {error:?}"))?;
            let mut ui_count = 0usize;
            for record in catalog
                .assets
                .values()
                .filter(|asset| matches!(&asset.kind, db::AssetKind::Custom(kind) if kind == "ui"))
            {
                let author = session
                    .read_author_document(
                        ProjectAuthorDocumentRequest {
                            project,
                            asset: record.id,
                            expected_project_revision: revision,
                            max_bytes: 8 << 20,
                        },
                        OperationContext::default(),
                    )
                    .await
                    .map_err(|error| format!("complete author read failed: {error:?}"))?;
                let bytes = author
                    .document
                    .bytes
                    .materialize(8 << 20)
                    .map_err(|error| format!("author materialize failed: {error:?}"))?;
                let model = UiProjectAdapter::new()
                    .decode_layout(bytes)
                    .map_err(|error| format!("current UI decode failed: {error:?}"))?;
                ui_count += 1;
                println!(
                    "native_readonly_replay_author asset={} revision={} bytes={} nodes={} digest={}",
                    record.id,
                    author.document.revision,
                    bytes.len(),
                    model.nodes.len(),
                    db::BlobId::for_bytes(bytes)
                );
            }
            if ui_count == 0 {
                return Err("preserved replay project has no UI author input".into());
            }
            let head = actual_head(&b, project).await;
            let history = physical_history(&b, project, &head).await;
            let public_history = session
                .history_state()
                .map_err(|error| format!("public history read failed: {error:?}"))?;
            assert_eq!(public_history.undo_len, history.undo.len());
            assert_eq!(public_history.redo_len, history.redo.len());
            let mut entries = history.undo.clone();
            entries.extend(history.redo.iter().cloned());
            let cids = producer_cids(&b, project, &entries).await;
            let (mut available, mut expired) = (0usize, 0usize);
            for cid in &cids {
                let cid: ProjectCommandId = serde_json::from_value(cid.clone())
                    .map_err(|error| format!("original CID decode failed: {error:?}"))?;
                match session
                    .command_result_availability(cid, &OperationContext::default())
                    .map_err(|error| format!("original CID availability failed: {error:?}"))?
                {
                    ProjectCommandResultAvailability::Available => available += 1,
                    ProjectCommandResultAvailability::Expired => expired += 1,
                    state => {
                        return Err(format!(
                            "original retained history CID {cid} has unexpected availability {state:?}"
                        ));
                    }
                }
            }
            println!(
                "native_readonly_replay_observed project={project} published_revision={} ui_authors={ui_count} undo={} redo={} charge={} producer_cids={} available={available} expired={expired} covered={} physical_last={}",
                revision.value(),
                history.undo.len(),
                history.redo.len(),
                history.charged_bytes,
                cids.len(),
                head["root_view"]["covered_sequence"],
                head["root_view"]["last_sequence"]
            );
            drop(session);
            drop(provider);
            Ok::<(), String>(())
        })
    }));
    // The formal ReadOnly branch acquires no writer lease and mounts project storage read-only.
    // No metadata glob is excluded. A changed lease/file must be reported, not silently waived.
    let after = replay_project_inventory(&project_root);
    let changed = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .collect::<std::collections::BTreeSet<_>>();
    println!(
        "native_readonly_cold_replay_inventory files_before={} files_after={} changed={changed:?} result={replay:?}",
        before.len(),
        after.len()
    );
    assert!(
        after == before,
        "all project file hashes must remain unchanged, including lease metadata; changed={changed:?}"
    );
    match replay {
        Ok(result) => result.expect("retained ReadOnly diagnostic preserves the original cold failure; it does not replace a fresh long-flow gate"),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
