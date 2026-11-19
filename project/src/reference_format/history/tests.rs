use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::MemoryStorage;

type History = OperationHistory<ProjectChangeSet>;

fn reference(project: db::ProjectId, role: Role, seed: u64) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project,
        digest: db::BlobId::for_bytes(&seed.to_le_bytes()),
        length: 8,
    }
}

// Only node and root bytes are exercised here. Entry refs stand in for
// the typed entry proofs supplied by the semantic history loader.
fn change(project: db::ProjectId, seed: u64) -> ProjectChangeSet {
    let r = |role| reference(project, role, seed);
    ProjectChangeSet::from_reference_selection(
        SequenceIdGenerator::new(u128::from(seed)).generate(),
        "history cache fixture",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .with_reference_entry(StoredEntry {
        reference: r(Role::HistoryEntry),
        effect: Effect::Folders {
            before_settings: r(Role::Settings),
            before_archive: r(Role::ResourceArchive),
            before_catalog: r(Role::Catalog),
            before: r(Role::Folders),
            after: r(Role::Folders),
            forward_diff: r(Role::Diff),
            reverse_diff: r(Role::Diff),
        },
        request: r(Role::Request),
    })
}

fn single(change: ProjectChangeSet) -> History {
    History::from_entries::<crate::ProjectResourceState>(
        vec![change],
        Vec::new(),
        db::HistoryLimits::default(),
    )
    .unwrap()
}

fn root_key(history: &History) -> NodeKey {
    history.root_views().0.unwrap().weak_key()
}

fn project_history(
    projection: &HistoryProjection,
    history: &History,
    context: &ObjectRef,
) -> (ObjectRef, ObjectBatch) {
    let mut objects = ObjectBatch::default();
    let root = projection
        .project(
            history,
            context.project,
            context.clone(),
            &mut objects,
            &mut Budget::cold(),
        )
        .unwrap();
    (root, objects)
}

fn fill_with_expired_history(
    projection: &HistoryProjection,
    history: &History,
    reference: &ObjectRef,
) {
    let mut nodes = projection.nodes.lock().unwrap();
    let operation = history.iter_undo().next().unwrap();
    for _ in nodes.len()..CACHE_LIMIT {
        let previous = single(operation.clone());
        confirm_node(&mut nodes, &root_key(&previous), reference);
    }
    assert_eq!(nodes.len(), CACHE_LIMIT);
}

#[test]
fn history_projection_cache_pressure_allows_rolling_confirmed_history_past_old_limit() {
    let project = SequenceIdGenerator::new(713_000).generate();
    let context = reference(project, Role::PublishedCommit, 1);
    let projection = HistoryProjection::default();
    let limit = 64;
    let mut history = History::new(db::HistoryLimits::new(limit, HISTORY_BYTES as usize).unwrap());
    let mut registrations = 0;
    let mut snapshot = None;
    let mut last_root = None;
    for index in 0..4000 {
        let prepared = history
            .prepare_record::<crate::ProjectResourceState>(change(project, 713_001 + index))
            .unwrap();
        history.commit_prepared::<crate::ProjectResourceState>(prepared);
        let (root, objects) = project_history(&projection, &history, &context);
        registrations += objects.history_nodes.len();
        projection.confirm_verified_graph(&objects).unwrap();
        if index == (limit - 1) as u64 {
            let key = root_key(&history);
            let reference = projection.nodes.lock().unwrap()[&key].clone();
            snapshot = Some((history.clone(), key, reference));
        }
        last_root = Some(root);
        if registrations > CACHE_LIMIT {
            break;
        }
    }
    assert!(registrations > CACHE_LIMIT);
    assert_eq!(history.undo_len(), limit);
    let (expected, _) = project_history(&HistoryProjection::default(), &history, &context);
    assert_eq!(last_root.unwrap(), expected);
    let (snapshot, key, reference) = snapshot.unwrap();
    assert_eq!(projection.nodes.lock().unwrap().get(&key), Some(&reference));
    let (_, objects) = project_history(&projection, &snapshot, &context);
    assert!(
        objects.history_nodes.is_empty(),
        "retained snapshot root reused"
    );
}

#[test]
fn history_projection_cache_pressure_reclaims_expired_nodes_and_keeps_live_proofs() {
    let project = SequenceIdGenerator::new(711_000).generate();
    let context = reference(project, Role::PublishedCommit, 1);
    let projection = HistoryProjection::default();
    let live = single(change(project, 711_001));
    let (_, live_objects) = project_history(&projection, &live, &context);
    projection.confirm_verified_graph(&live_objects).unwrap();
    let (_, live_key, live_ref) = &live_objects.history_nodes[0];
    fill_with_expired_history(&projection, &live, live_ref);

    let prepared = live
        .prepare_record::<crate::ProjectResourceState>(change(project, 711_002))
        .unwrap();
    let candidate = prepared.candidate_history();
    let mut original = Budget::cold();
    let mut no_work = original.take_allowance(10, 0, 0, 0, 0).unwrap();
    assert!(
        projection
            .project(
                &candidate,
                project,
                context.clone(),
                &mut ObjectBatch::default(),
                &mut no_work
            )
            .unwrap_err()
            .message
            .contains("object pass work")
    );
    assert_eq!(projection.nodes.lock().unwrap().len(), CACHE_LIMIT);

    let (expected, _) = project_history(&HistoryProjection::default(), &candidate, &context);
    let (root, objects) = project_history(&projection, &candidate, &context);
    assert_eq!(root, expected);
    assert_eq!(objects.history_nodes.len(), 2, "unchanged leaf reused");
    assert!(!objects.objects.contains_key(&live_ref.digest));
    let nodes = projection.nodes.lock().unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes.get(live_key), Some(live_ref));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn history_projection_cache_pressure_restarts_stepper_and_skips_late_dead_confirmation() {
    pollster::block_on(cache_pressure_restarts_stepper_and_skips_late_dead_confirmation());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn history_projection_cache_pressure_restarts_stepper_and_skips_late_dead_confirmation() {
    cache_pressure_restarts_stepper_and_skips_late_dead_confirmation().await;
}

async fn cache_pressure_restarts_stepper_and_skips_late_dead_confirmation() {
    let project = SequenceIdGenerator::new(712_000).generate();
    let context = reference(project, Role::PublishedCommit, 1);
    let projection = HistoryProjection::default();
    let storage = MemoryStorage::default();
    let live = single(change(project, 712_001));
    let (_, live_objects) = project_history(&projection, &live, &context);
    live_objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    let (_, live_key, live_ref) = &live_objects.history_nodes[0];
    let late = single(change(project, 712_002));
    let (_, late_objects) = project_history(&projection, &late, &context);
    let (_, late_key, late_ref) = &late_objects.history_nodes[0];
    fill_with_expired_history(&projection, &live, live_ref);
    late_objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    assert_eq!(projection.nodes.lock().unwrap().len(), CACHE_LIMIT);
    assert!(!projection.nodes.lock().unwrap().contains_key(late_key));
    drop(late);
    assert!(!late_key.is_alive());

    let mut prepared = live
        .prepare_record::<crate::ProjectResourceState>(change(project, 712_003))
        .unwrap();
    let mut b = Budget::cold();
    let mut stepper = projection
        .stepper(
            &prepared.candidate_history(),
            project,
            context.clone(),
            PendingReservations::default(),
            &mut b,
        )
        .unwrap();
    let mut objects = ObjectBatch::default();
    while stepper.step(&mut objects, &mut b).unwrap() == ProjectionStep::More {}
    let (expected, _) = project_history(
        &HistoryProjection::default(),
        &prepared.candidate_history(),
        &context,
    );
    assert_eq!(stepper.result().unwrap(), expected);
    assert_eq!(stepper.encoded_nodes(), 2);
    assert!(!objects.objects.contains_key(&live_ref.digest));

    assert!(prepared.trim_oldest_undo_for_admission());
    let trimmed = prepared.candidate_history();
    let (expected, expected_objects) =
        project_history(&HistoryProjection::default(), &trimmed, &context);
    stepper.restart(&trimmed, &mut b).unwrap();
    let mut objects = ObjectBatch::default();
    while stepper.step(&mut objects, &mut b).unwrap() == ProjectionStep::More {}
    assert_eq!(stepper.result().unwrap(), expected);
    assert_eq!(stepper.encoded_nodes(), 2, "surviving leaf memo replayed");
    assert_eq!(objects.objects, expected_objects.objects);

    late_objects
        .persist(&storage, &mut Budget::cold())
        .await
        .unwrap();
    projection.confirm_verified_graph(&late_objects).unwrap();
    let nodes = projection.nodes.lock().unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes.get(live_key), Some(live_ref));
    assert!(!nodes.contains_key(late_key));
    drop(nodes);
    let bytes = super::super::codec::read_raw(
        &storage,
        late_ref,
        project,
        Role::HistoryNode,
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    assert_eq!(db::BlobId::for_bytes(&bytes), late_ref.digest);
}
