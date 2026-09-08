#![cfg(target_arch = "wasm32")]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ImportBudget, ProjectAccessMode, ProjectResourceSession, ProjectResourceState, ProjectRevision,
};
use cell_storage::{AsyncStorage, OperationContext, VirtualPath, WebHybridStorage};
use db::{HistoryLimits, ProjectId, ResourceCatalog};
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn browser_staging_seals_cancels_and_reopens_without_publishing() {
    let database = format!(
        "cell-import-test-{}-{}",
        js_sys::Date::now(),
        js_sys::Math::random()
    );
    let storage = WebHybridStorage::open(&database).await.unwrap();
    let mut ids = SequenceIdGenerator::new(100_000);
    let project: ProjectId = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Import staging");
    catalog
        .policies
        .insert(PolicyRule::new(
            ids.generate(),
            SubjectSelector::Principal(principal.principal()),
            "project.resource.import".parse().unwrap(),
            "project"
                .parse::<ScopePath>()
                .unwrap()
                .child(project.to_string())
                .unwrap(),
            Effect::Allow,
        ))
        .unwrap();
    let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    let mut session = ProjectResourceSession::create(
        storage,
        state,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(200_000),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    let context = OperationContext::default();
    let head_path: VirtualPath = "project://.cell/HEAD.json".parse().unwrap();
    let head = session
        .storage()
        .read_async(&head_path, &context)
        .await
        .unwrap();
    let run = session
        .begin_import(
            &principal,
            ProjectRevision::INITIAL,
            ImportBudget {
                chunk_bytes: 1024 * 1024,
                total_bytes: 2 * 1024 * 1024,
                chunks: 2,
            },
            &context,
        )
        .await
        .unwrap();
    let bytes = vec![7; 1024 * 1024];
    let blob = session
        .stage_import_blob(&run, &principal, &bytes, &context)
        .await
        .unwrap();
    session
        .stage_import_blob(&run, &principal, &bytes, &context)
        .await
        .unwrap();
    assert!(
        session
            .stage_import_blob(&run, &principal, b"over budget", &context)
            .await
            .is_err()
    );
    let seal = session
        .seal_import(&run, &principal, &context)
        .await
        .unwrap();
    assert!(seal.contains(&blob));
    assert_eq!(seal.stats().unique_chunks, 1);
    assert_eq!(seal.stats().submitted_bytes, 2 * 1024 * 1024);
    session
        .cancel_import(&run, &principal, &context)
        .await
        .unwrap();
    assert!(
        session
            .seal_import(&run, &principal, &context)
            .await
            .is_err()
    );
    assert_eq!(
        session
            .storage()
            .read_async(&head_path, &context)
            .await
            .unwrap(),
        head
    );
    drop(session);
    let storage = WebHybridStorage::open(&database).await.unwrap();
    let mut reopened = ProjectResourceSession::open(
        storage,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(300_000),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    assert!(reopened.state().catalog.assets.is_empty());
    assert_eq!(reopened.revision(), ProjectRevision::INITIAL);
    assert!(
        reopened
            .stage_import_blob(&run, &principal, b"old handle", &context)
            .await
            .is_err()
    );
    reopened
        .begin_import(
            &principal,
            ProjectRevision::INITIAL,
            ImportBudget::default(),
            &context,
        )
        .await
        .unwrap();
}
