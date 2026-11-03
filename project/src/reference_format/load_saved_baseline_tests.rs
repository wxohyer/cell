//! Exercise saved_content itself after a real Full CAS opening. The parent
//! supplies the small domain fixture; no author/history validator is replaced.
use super::super::super::saved_baseline;
use super::*;
use crate::reference_format::BudgetAllowance;

async fn saved_fixture() -> (Fixture, SavedOwner) {
    let mut f = Fixture::new(false);
    let record = f.images().resolved.values().next().unwrap().record.clone();
    let mut ids = SequenceIdGenerator::new(0x5abe_1100);
    let revision = ids.generate();
    let at = f.state.catalog.updated_at;
    f.state.catalog.revisions.insert(
        revision,
        db::AssetRevision {
            id: revision,
            asset_id: f.owner,
            parent: None,
            author: ids.generate(),
            created_at: at,
            message: "Saved baseline fixture".into(),
            blobs: vec![db::BlobReference {
                role: "content".into(),
                blob: f.raw.digest,
                len: f.raw.length,
            }],
        },
    );
    let asset = f.state.catalog.assets.get_mut(&f.owner).unwrap();
    asset.current_revision = Some(revision);
    asset.updated_at = at;
    let selection = SavedOwner {
        author_revision: record.author_revision,
        owner: f.owner,
        image: record.id,
        revision,
        updated_at: at,
    };
    let mut batch = ObjectBatch::default();
    let raw = batch
        .raw(f.project, Arc::from(b"body".as_slice()), &mut Budget::cold())
        .unwrap();
    assert_eq!(raw, f.raw);
    let reference = batch
        .put(f.project, Role::Image, &record, &mut Budget::cold())
        .unwrap();
    f.index = f
        .index
        .put(record.id.to_string(), reference, &mut Budget::cold())
        .unwrap();
    batch
        .persist(&f.storage, &mut Budget::cold())
        .await
        .unwrap();
    (f, selection)
}

async fn opened_images<'a>(
    f: &'a Fixture,
    selection: &SavedOwner,
) -> Images<'a, MemoryStorage> {
    let mut images = f.images();
    images.resolved.clear();
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    let opened = images
        .get(selection.image, selection.owner, &mut budget)
        .await
        .unwrap();
    assert!(opened.body.is_materialized());
    assert_eq!(opened.body.materialize(64).unwrap(), b"body");
    assert!(before.logical_io - budget.remaining_allowance().logical_io > f.raw.length);
    assert_eq!(images.resolved.len(), 1);
    images
}

fn spent(before: BudgetAllowance, after: BudgetAllowance) -> BudgetAllowance {
    BudgetAllowance {
        visits: before.visits - after.visits,
        logical_io: before.logical_io - after.logical_io,
        work: before.work - after.work,
        stage: before.stage - after.stage,
        resident: before.resident - after.resident,
    }
}

#[test]
fn saved_content_shares_full_baseline_and_saves_exact_resident_bytes() {
    pollster::block_on(async {
        let (f, selection) = saved_fixture().await;
        let mut shared = opened_images(&f, &selection).await;
        let source = shared.resolved[&selection.image].body.clone();
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        let reused = shared
            .saved_content(&selection, &mut budget)
            .await
            .unwrap();
        let shared_cost = spent(before, budget.remaining_allowance());
        assert!(reused.body.ptr_eq(&source));
        assert_eq!(reused.body.root_identity(), source.root_identity());
        assert_eq!(reused.reference, f.raw);

        let mut fallback = opened_images(&f, &selection).await;
        let original = ProjectDocumentBytes::from_working_state(
            fallback.resolved[&selection.image]
                .body
                .working_state()
                .unwrap()
                .clone(),
        );
        fallback.resolved.get_mut(&selection.image).unwrap().body = original.clone();
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        let owned = fallback
            .saved_content(&selection, &mut budget)
            .await
            .unwrap();
        let owned_cost = spent(before, budget.remaining_allowance());
        assert!(
            !original.is_materialized(),
            "eligibility must not encode the source"
        );
        assert!(!owned.body.ptr_eq(&original));
        assert_eq!(
            owned.body.materialize(64).unwrap(),
            reused.body.materialize(64).unwrap()
        );
        assert_eq!(shared_cost.resident + f.raw.length, owned_cost.resident);
        assert_eq!(shared_cost.logical_io, f.raw.length);
        assert_eq!(shared_cost.logical_io, owned_cost.logical_io);
        assert_eq!(shared_cost.visits, 1);
        assert_eq!(shared_cost.visits, owned_cost.visits);
        assert_eq!(shared_cost.stage, owned_cost.stage);
        assert!(shared_cost.stage >= f.raw.length);
        assert!(shared_cost.work >= owned_cost.work + 2 * f.raw.length);

        // The existing non-cold route keeps its original owning baseline.
        let mut non_cold = opened_images(&f, &selection).await;
        let source = non_cold.resolved[&selection.image].body.clone();
        non_cold.index = None;
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        let fresh = non_cold
            .saved_content(&selection, &mut budget)
            .await
            .unwrap();
        let non_cold_cost = spent(before, budget.remaining_allowance());
        assert!(!fresh.body.ptr_eq(&source));
        assert_eq!(non_cold_cost.resident, owned_cost.resident);
        assert_eq!(non_cold_cost.logical_io, owned_cost.logical_io);
        assert_eq!(non_cold_cost.stage, owned_cost.stage);
    });
}

#[test]
fn saved_baseline_requires_full_reference_and_cannot_fall_back_after_borrow_admission() {
    let f = Fixture::new(false);
    let images = f.images();
    let image = images.resolved.values().next().unwrap();
    assert!(saved_baseline::can_borrow(image, &f.raw, &mut Budget::cold()).unwrap());
    for field in 0..5 {
        let mut other = f.raw.clone();
        match field {
            0 => other.role = Role::Image,
            1 => other.version += 1,
            2 => other.project = SequenceIdGenerator::new(0x5abe_1200).generate(),
            3 => other.length += 1,
            _ => other.digest = BlobId::for_bytes(b"b0dy"),
        }
        assert!(!saved_baseline::can_borrow(image, &other, &mut Budget::cold()).unwrap());
        let error = saved_baseline::finish(
            image,
            &other,
            b"body".to_vec(),
            true,
            &mut Budget::cold(),
        )
        .unwrap_err();
        assert!(
            error.message.contains("Saved baseline reuse identity changed")
        );
    }
    let mut unmaterialized = image.clone();
    unmaterialized.body =
        ProjectDocumentBytes::from_working_state(image.body.working_state().unwrap().clone());
    assert!(
        !saved_baseline::can_borrow(&unmaterialized, &f.raw, &mut Budget::cold()).unwrap()
    );
    assert!(
        saved_baseline::finish(
            &unmaterialized,
            &f.raw,
            b"body".to_vec(),
            true,
            &mut Budget::cold(),
        )
        .is_err()
    );
    assert!(!unmaterialized.body.is_materialized());

    let mut delta = image.clone();
    delta.record.representation = Representation::Delta {
        base: image.record.id,
        delta: ObjectRef {
            role: Role::Delta,
            ..f.raw.clone()
        },
        reverse: false,
    };
    assert!(!saved_baseline::can_borrow(&delta, &f.raw, &mut Budget::cold()).unwrap());
    assert!(
        saved_baseline::finish(
            &delta,
            &f.raw,
            b"body".to_vec(),
            true,
            &mut Budget::cold(),
        )
        .is_err()
    );

    let mut probe = Budget::cold();
    let before = probe.remaining_allowance();
    assert!(saved_baseline::can_borrow(image, &f.raw, &mut probe).unwrap());
    let identity_work = before.work - probe.remaining_allowance().work;
    let mut owner = Budget::cold();
    let mut limited = owner.take_allowance(0, 0, identity_work, 0, 0).unwrap();
    let error = saved_baseline::finish(image, &f.raw, b"body".to_vec(), true, &mut limited)
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
    assert!(error.message.contains("object pass work"));
    assert_eq!(limited.remaining_allowance().work, 0);
    assert_eq!(limited.remaining_allowance().resident, 0);
}

#[test]
fn saved_content_still_reads_missing_and_corrupt_raw_after_full_resolution() {
    pollster::block_on(async {
        for corrupt in [false, true] {
            let (f, selection) = saved_fixture().await;
            let mut images = opened_images(&f, &selection).await;
            let source = images.resolved[&selection.image].body.clone();
            let path = crate::publication::resource_object_path(f.raw.digest).unwrap();
            if corrupt {
                f.storage
                    .write_atomic(&path, b"b0dy", &OperationContext::default())
                    .unwrap();
            } else {
                f.storage.remove(&path).unwrap();
            }
            let mut budget = Budget::cold();
            let before = budget.remaining_allowance();
            let error = images
                .saved_content(&selection, &mut budget)
                .await
                .err()
                .unwrap();
            if corrupt {
                assert!(error.message.contains("CAS original byte identity"));
            }
            assert!(
                images.saved.is_empty(),
                "failed fresh validation installs no baseline"
            );
            assert_eq!(
                before.logical_io - budget.remaining_allowance().logical_io,
                f.raw.length
            );
            assert_eq!(source.materialize(64).unwrap(), b"body");
        }
    });
}

#[test]
fn saved_content_compares_actual_materialized_bytes_after_fresh_hash() {
    pollster::block_on(async {
        let (f, selection) = saved_fixture().await;
        let mut images = opened_images(&f, &selection).await;
        let old = &mut images.resolved.get_mut(&selection.image).unwrap().body;
        *old = ProjectDocumentBytes::with_baseline(
            old.working_state().unwrap().clone(),
            b"b0dy".to_vec(),
        );
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        let error = images
            .saved_content(&selection, &mut budget)
            .await
            .err()
            .unwrap();
        assert!(error.message.contains("Saved baseline complete bytes differ"));
        assert!(images.saved.is_empty());
        assert_eq!(
            before.logical_io - budget.remaining_allowance().logical_io,
            f.raw.length
        );
    });
}

#[test]
fn saved_content_preserves_revision_auxiliary_codec_and_current_profile_checks() {
    pollster::block_on(async {
        for case in 0..4 {
            let (mut f, selection) = saved_fixture().await;
            let expected = match case {
                0 => {
                    f.state
                        .catalog
                        .revisions
                        .get_mut(&selection.revision)
                        .unwrap()
                        .asset_id = SequenceIdGenerator::new(0x5abe_1300).generate();
                    "Saved exact revision identity"
                }
                1 => {
                    f.state
                        .catalog
                        .revisions
                        .get_mut(&selection.revision)
                        .unwrap()
                        .blobs
                        .push(db::BlobReference {
                            role: "sidecar".into(),
                            blob: f.raw.digest,
                            len: f.raw.length,
                        });
                    "Saved exact complete auxiliary roles"
                }
                2 => "codec",
                _ => {
                    f.state
                        .catalog
                        .revisions
                        .get_mut(&selection.revision)
                        .unwrap()
                        .blobs[0]
                        .len = 65;
                    "Saved content domain byte bound"
                }
            };
            let mut images = f.images();
            if case == 2 {
                images
                    .resolved
                    .get_mut(&selection.image)
                    .unwrap()
                    .record
                    .codec
                    .delta_version += 1;
            }
            let error = images
                .saved_content(&selection, &mut Budget::cold())
                .await
                .err()
                .unwrap();
            assert!(error.message.contains(expected), "case {case}: {error:?}");
            assert!(images.saved.is_empty());
        }
    });
}
