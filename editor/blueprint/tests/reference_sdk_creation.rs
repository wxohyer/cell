//! The same unregistered Rust SDK archive as the Native/new-PID G2 receipt,
//! executed against the actual browser provider. Reconnect is not a new browser.
#![cfg(all(feature = "memory-first-authoring", target_arch = "wasm32"))]
use blueprint_editor::{function_library::*, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::sync::Arc;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.g2.web-sdk-create.v1";
const LIMIT: usize = 32 << 20;
const ARCHIVE: &[u8] = include_bytes!("fixtures/g2-sdk/affine.cellfn");
async fn provider() -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle =
        std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
    p.register_domain_adapters(vec![
        Arc::new(BlueprintProjectAdapter::new()),
        Arc::new(FunctionPackageProjectAdapter),
    ])
    .unwrap();
    p.register_creation_template(Arc::new(
        BlueprintCreationTemplate::new(
            PROFILE,
            vec![ProjectTemplateAsset {
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new("Empty.bp").unwrap(),
                display_name: "Empty SDK caller".into(),
            }],
        )
        .unwrap(),
    ))
    .unwrap();
    p
}
async fn author(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn bytes(a: &ProjectAuthorDocument) -> Vec<u8> {
    a.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let r = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "Browser real SDK create".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    r
}
async fn saved(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectSavedAuthorDocument {
    let revision = s.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            revision,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn save(s: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let a = bytes(&author(s, asset).await);
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Browser SDK Preserve".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let r = s.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(
        r.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        r.command.diagnostics
    );
    assert_eq!(saved(s, asset).await.bytes, a);
    assert_eq!(bytes(&author(s, asset).await), a);
    assert_eq!(
        s.flush_session_recovery().await.unwrap(),
        s.edit_cursor().unwrap().seq
    );
    a
}
async fn create(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    entry: LibraryCatalogEntry,
    first: bool,
) {
    let before = author(s, asset).await;
    let old = bytes(&before);
    let doc = decode_program(&old).unwrap();
    let target = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let (_, editor) = BlueprintProjectAdapter::new()
        .decode_graph(&old, Some(target))
        .unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        target,
        &editor,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(300., 90.),
        },
    )
    .unwrap()
    .unwrap();
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(before.document.revision),
        dry_run: false,
    };
    let history = s.history_state().unwrap();
    let r = edit(s, ProjectCommand::ApplySemanticAction { asset, request }).await;
    assert_eq!(r.to.seq, r.from.seq + 1);
    assert_eq!(r.history.undo_len, history.undo_len + 1);
    let after = bytes(&author(s, asset).await);
    let next = decode_program(&after).unwrap();
    let d = next.attachment.inline_definition().unwrap();
    let n = d.graph(next.main_graph).unwrap().nodes.last().unwrap();
    assert_eq!(n.template, NodeTemplate::LibraryCall);
    assert_eq!(n.pins.len(), n.dynamic_pins.len());
    assert_eq!(
        blueprint_definition::node_signature(d, next.main_graph, n, &[]).unwrap(),
        n.dynamic_pins
    );
    let source = d.library_imports[0].package_source.unwrap();
    let catalog = s.current_catalog().unwrap();
    let dependencies: Vec<_> = catalog
        .dependencies
        .iter()
        .filter(|e| e.source == asset && e.role == "domain:cell.blueprint")
        .collect();
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].target.into_raw(), source.asset);
    assert_eq!(
        dependencies[0].pinned_revision.unwrap().into_raw(),
        source.revision
    );
    let text = serde_json::to_string(&r.changes).unwrap();
    if first {
        assert!(text.contains("behavior.attachment_record"));
    } else {
        assert!(
            !text.contains("behavior.graph_record") && !text.contains("behavior.attachment_record")
        );
        assert!(text.contains("behavior.node_order_anchor"));
    }
    edit(s, ProjectCommand::Undo).await;
    assert_eq!(bytes(&author(s, asset).await), old);
    edit(s, ProjectCommand::Redo).await;
    assert_eq!(bytes(&author(s, asset).await), after);
    println!(
        "G2_WEB_CREATE first={first} pins={} author_revision={} history={}",
        n.pins.len(),
        author(s, asset).await.document.revision,
        s.history_state().unwrap().undo_len
    );
}
#[wasm_bindgen_test(async)]
async fn browser_real_sdk_first_repeat_save_reconnect_and_continue() {
    assert_eq!(ARCHIVE.len(), 159792);
    assert_eq!(
        db::BlobId::for_bytes(ARCHIVE).hex(),
        "9475756ccfd1c1dc0fcb56a09dfabddd86f62747b89bc4002df31ae9bcf4c730"
    );
    let p = provider().await;
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: format!("G2 external SDK {}", js_sys::Date::now()),
                locator: None,
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let project = s.manifest().project_id;
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let empty = bytes(&author(&s, asset).await);
    let package = prepare_function_package_import_retained(
        s.as_ref(),
        ARCHIVE,
        ProjectEntryRef::Project { id: project },
        db::AssetPath::new("External.cellfunclib").unwrap(),
        "Rust SDK affine".into(),
        s.current_project_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let imported = *package
        .prepared
        .preview()
        .imported_assets
        .values()
        .next()
        .unwrap();
    let r = s.apply_prepared(package.prepared).await.unwrap();
    assert_eq!(
        r.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    save(&s, asset).await;
    assert_eq!(bytes(&author(&s, asset).await), empty);
    let descriptor = FunctionPackageDocument::from_archive(ARCHIVE).unwrap();
    let source = blueprint_definition::LibraryPackageSource {
        project: project.into_raw(),
        asset: imported.asset.into_raw(),
        revision: saved(&s, imported.asset).await.revision.into_raw(),
    };
    let entry = descriptor
        .catalog_entries(source)
        .unwrap()
        .into_iter()
        .find(|e| e.reference.identity.function_id == "affine_mix")
        .unwrap();
    create(&s, asset, entry.clone(), true).await;
    create(&s, asset, entry.clone(), false).await;
    let exact = save(&s, asset).await;
    let history = s.history_state().unwrap();
    let cursor = s.edit_cursor().unwrap();
    drop(s);
    drop(p);
    let cold = provider().await;
    let reopened = cold
        .open_project(
            ProjectLocator::BrowserProject(project),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(bytes(&author(&reopened, asset).await), exact);
    assert_eq!(saved(&reopened, asset).await.bytes, exact);
    assert_eq!(reopened.history_state().unwrap(), history);
    assert_eq!(reopened.edit_cursor().unwrap(), cursor);
    create(&reopened, asset, entry, false).await;
    let final_bytes = save(&reopened, asset).await;
    println!(
        "G2_WEB_REAL_SDK project={project} archive_bytes={} saved_bytes={} provider_reconnected=true history_preserved=true",
        ARCHIVE.len(),
        final_bytes.len()
    );
}
