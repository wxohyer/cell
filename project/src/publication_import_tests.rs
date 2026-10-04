// Included by publication::tests to exercise the private journal and CAS boundary.
async fn staged_blocks<S: AsyncStorage>(
    p: &ProjectPublisher<S>,
    count: u8,
    len: usize,
) -> BTreeMap<BlobId, u64> {
    let mut blocks = BTreeMap::new();
    for value in 1..=count {
        let bytes = vec![value; len];
        let hash = p.store_object(&bytes).await.unwrap();
        blocks.insert(hash, len as u64);
    }
    blocks
}

#[test]
fn imported_blocks_stay_out_of_atomic_batch_and_all_reads_are_bounded() {
    pollster::block_on(async {
        let p = ProjectPublisher::new(CrashStorage::default());
        p.storage.atomic_batch.store(true, Ordering::SeqCst);
        let mut ids = SequenceIdGenerator::default();
        let base = initial(&p, &mut ids).await;
        let blocks = staged_blocks(&p, 8, 1024 * 1024).await;
        p.storage
            .require_bounded_objects
            .store(true, Ordering::SeqCst);
        let prepared = p
            .prepare_checked_with_objects(
                ids.generate(),
                Some(&base),
                1,
                b"catalog1",
                b"session1",
                &content(b"one"),
                &BTreeMap::new(),
                &blocks,
            )
            .await
            .unwrap();
        let journal = p.journal(prepared.0).await.unwrap();
        assert_eq!(journal.schema_version, 1);
        for hash in blocks.keys() {
            assert!(
                p.optional(&resource_object_path(*hash).unwrap())
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        let head = p.publish(prepared).await.unwrap();
        assert_eq!(head.generation, 1);
        p.verify_installed_objects(&journal).await.unwrap();
        assert_eq!(p.storage.max_read_bytes.load(Ordering::SeqCst), 1024 * 1024);
        assert!(p.storage.max_batch_bytes.load(Ordering::SeqCst) < 32 * 1024);
        // A duplicate reply is idempotent and still verifies installed resources.
        assert_eq!(p.publish(prepared).await.unwrap(), head);
    });
}

#[test]
fn every_import_publication_boundary_recovers_complete_old_or_new_generation() {
    pollster::block_on(async {
        for atomic in [false, true] {
            let mut total = 1;
            let mut fault = 0;
            while fault <= total {
                let p = ProjectPublisher::new(CrashStorage::default());
                p.storage.atomic_batch.store(atomic, Ordering::SeqCst);
                let mut ids = SequenceIdGenerator::default();
                let base = initial(&p, &mut ids).await;
                let blocks = staged_blocks(&p, 3, 64).await;
                p.storage.writes.store(0, Ordering::SeqCst);
                p.storage.fail_at.store(fault, Ordering::SeqCst);
                let result = async {
                    let prepared = p
                        .prepare_checked_with_objects(
                            ids.generate(),
                            Some(&base),
                            1,
                            b"catalog1",
                            b"session1",
                            &content(b"one"),
                            &BTreeMap::new(),
                            &blocks,
                        )
                        .await?;
                    p.publish(prepared).await
                }
                .await;
                if fault == 0 {
                    total = p.storage.writes.load(Ordering::SeqCst);
                    assert!(total > 10);
                    assert!(result.is_ok());
                } else {
                    assert!(result.is_err(), "atomic={atomic}, fault={fault}");
                }
                p.storage.fail_at.store(0, Ordering::SeqCst);
                p.recover().await.unwrap();
                let (head, catalog, session) = p.load_state().await.unwrap().unwrap();
                let actual = p
                    .optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap();
                match head.generation {
                    0 => {
                        assert_eq!(catalog, b"catalog0");
                        assert_eq!(session, b"session0");
                        assert_eq!(actual, b"zero");
                    }
                    1 => {
                        assert_eq!(catalog, b"catalog1");
                        assert_eq!(session, b"session1");
                        assert_eq!(actual, b"one");
                        for hash in blocks.keys() {
                            let bytes = p
                                .optional(&resource_object_path(*hash).unwrap())
                                .await
                                .unwrap()
                                .unwrap();
                            assert_eq!(BlobId::for_bytes(&bytes), *hash);
                        }
                    }
                    _ => panic!("unexpected generation"),
                }
                p.recover().await.unwrap();
                assert_eq!(p.head().await.unwrap(), Some(head));
                fault += 1;
            }
        }
    });
}

#[test]
fn missing_or_corrupt_import_input_blocks_preparation_or_recovery_without_advancing_head() {
    pollster::block_on(async {
        for applying in [false, true] {
            for remove in [false, true] {
                let p = ProjectPublisher::new(CrashStorage::default());
                let mut ids = SequenceIdGenerator::default();
                let base = initial(&p, &mut ids).await;
                let blocks = staged_blocks(&p, 2, 64).await;
                let prepared = p
                    .prepare_checked_with_objects(
                        ids.generate(),
                        Some(&base),
                        1,
                        b"catalog1",
                        b"session1",
                        &content(b"one"),
                        &BTreeMap::new(),
                        &blocks,
                    )
                    .await
                    .unwrap();
                if applying {
                    let mut journal = p.journal(prepared.0).await.unwrap();
                    journal.phase = Phase::Applying;
                    p.write_journal(&journal).await.unwrap();
                }
                let source = object_path(*blocks.keys().next_back().unwrap()).unwrap();
                if remove {
                    p.storage.inner.remove(&source).unwrap();
                } else {
                    p.storage
                        .inner
                        .write_atomic(&source, &[9; 64], &OperationContext::default())
                        .unwrap();
                }
                if applying {
                    assert!(p.recover().await.is_err());
                    assert_eq!(p.journal(prepared.0).await.unwrap().phase, Phase::Applying);
                } else {
                    assert!(p.publish(prepared).await.is_err());
                    assert_eq!(p.journal(prepared.0).await.unwrap().phase, Phase::Prepared);
                    p.recover().await.unwrap();
                    assert_eq!(p.journal(prepared.0).await.unwrap().phase, Phase::Aborted);
                }
                assert_eq!(p.head().await.unwrap(), Some(base));
                assert_eq!(
                    p.optional(&path("Content/test.cellui").unwrap())
                        .await
                        .unwrap()
                        .unwrap(),
                    b"zero"
                );
            }
        }
    });
}

#[test]
fn import_installation_does_not_overwrite_external_content_or_publish_damaged_blocks() {
    pollster::block_on(async {
        for atomic in [false, true] {
            for damage_block in [false, true] {
                let p = ProjectPublisher::new(CrashStorage::default());
                p.storage.atomic_batch.store(atomic, Ordering::SeqCst);
                let mut ids = SequenceIdGenerator::default();
                let base = initial(&p, &mut ids).await;
                let blocks = staged_blocks(&p, 2, 64).await;
                let prepared = p
                    .prepare_checked_with_objects(
                        ids.generate(),
                        Some(&base),
                        1,
                        b"catalog1",
                        b"session1",
                        &content(b"one"),
                        &BTreeMap::new(),
                        &blocks,
                    )
                    .await
                    .unwrap();
                let installed = resource_object_path(*blocks.keys().next().unwrap()).unwrap();
                let target = if damage_block {
                    installed.clone()
                } else {
                    path("Content/test.cellui").unwrap()
                };
                let external = if damage_block {
                    vec![9; 64]
                } else {
                    b"external".to_vec()
                };
                *p.storage.after_write.lock().unwrap() =
                    Some((installed, target.clone(), external.clone()));
                assert!(p.publish(prepared).await.is_err());
                assert_eq!(p.head().await.unwrap(), Some(base));
                assert_eq!(p.optional(&target).await.unwrap().unwrap(), external);
                assert!(p.recover().await.is_err());
                assert_eq!(p.optional(&target).await.unwrap().unwrap(), external);
            }
        }
    });
}

#[test]
fn imported_object_journal_rejects_noncanonical_targets_and_reads_current_schema_one() {
    pollster::block_on(async {
        let p = ProjectPublisher::new(MemoryStorage::default());
        let mut ids = SequenceIdGenerator::default();
        let base = initial(&p, &mut ids).await;
        let current = p.journal(base.commit_id).await.unwrap();
        assert_eq!(current.schema_version, 1);
        assert!(
            !String::from_utf8(serde_json::to_vec(&current).unwrap())
                .unwrap()
                .contains("immutable_bytes")
        );
        p.validate_journal(&current).unwrap();
        let blocks = staged_blocks(&p, 1, 64).await;
        let prepared = p
            .prepare_checked_with_objects(
                ids.generate(),
                Some(&base),
                1,
                b"catalog1",
                b"session1",
                &[],
                &BTreeMap::new(),
                &blocks,
            )
            .await
            .unwrap();
        let original = p.journal(prepared.0).await.unwrap();
        for invalid_case in 0..5 {
            let mut journal = original.clone();
            match invalid_case {
                0 => journal.schema_version = 2,
                1 => journal.targets[0].path = path("Content/not-immutable").unwrap(),
                2 => journal.targets[0].after = None,
                3 => journal.targets[0].before = Some(BlobId::for_bytes(b"different")),
                4 => journal.targets[0].immutable_bytes = Some(MAX_IMPORTED_OBJECT_BYTES + 1),
                _ => unreachable!(),
            }
            assert!(
                p.validate_journal(&journal).is_err(),
                "invalid case {invalid_case}"
            );
        }
        let hash = *blocks.keys().next().unwrap();
        assert!(
            p.prepare_checked_with_objects(
                ids.generate(),
                Some(&base),
                1,
                b"c",
                b"s",
                &[],
                &BTreeMap::new(),
                &BTreeMap::from([(hash, MAX_IMPORTED_OBJECT_BYTES + 1)])
            )
            .await
            .is_err()
        );
        assert!(
            p.prepare_checked_with_objects(
                ids.generate(),
                Some(&base),
                1,
                b"c",
                b"s",
                &[StorageMutation::Write {
                    path: resource_object_path(hash).unwrap(),
                    bytes: vec![1; 64]
                }],
                &BTreeMap::new(),
                &blocks
            )
            .await
            .is_err()
        );
        assert_eq!(p.head().await.unwrap(), Some(base));
    });
}

#[test]
fn committed_import_retry_and_pending_recovery_detect_missing_installed_block() {
    pollster::block_on(async {
        let p = ProjectPublisher::new(MemoryStorage::default());
        let mut ids = SequenceIdGenerator::default();
        let base = initial(&p, &mut ids).await;
        let blocks = staged_blocks(&p, 1, 64).await;
        let prepared = p
            .prepare_checked_with_objects(
                ids.generate(),
                Some(&base),
                1,
                b"catalog1",
                b"session1",
                &content(b"one"),
                &BTreeMap::new(),
                &blocks,
            )
            .await
            .unwrap();
        let mut journal = p.journal(prepared.0).await.unwrap();
        let head = p.publish(prepared).await.unwrap();
        let next = p
            .prepare(
                ids.generate(),
                Some(&head),
                2,
                b"catalog2",
                b"session2",
                &content(b"two"),
            )
            .await
            .unwrap();
        let later = p.publish(next).await.unwrap();
        assert_eq!(p.publish(prepared).await.unwrap(), head);
        p.storage
            .remove(&resource_object_path(*blocks.keys().next().unwrap()).unwrap())
            .unwrap();
        assert!(p.publish(prepared).await.is_err());
        journal.phase = Phase::Applying;
        p.write_journal(&journal).await.unwrap();
        assert!(p.recover().await.is_err());
        assert_eq!(p.head().await.unwrap(), Some(later));
        assert_eq!(
            p.optional(&path("Content/test.cellui").unwrap())
                .await
                .unwrap()
                .unwrap(),
            b"two"
        );
    });
}

#[test]
fn retained_dependencies_need_no_staging_cas_and_survive_recovery_as_read_only_guards() {
    pollster::block_on(async {
        for damage in [false, true] {
            let p = ProjectPublisher::new(CrashStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let bytes = vec![7; 128];
            let hash = BlobId::for_bytes(&bytes);
            let canonical = resource_object_path(hash).unwrap();
            p.storage
                .inner
                .write_atomic(&canonical, &bytes, &OperationContext::default())
                .unwrap();
            assert!(
                p.optional(&object_path(hash).unwrap())
                    .await
                    .unwrap()
                    .is_none()
            );
            let prepared = p
                .prepare_checked_with_object_dependencies(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::from([(hash, bytes.len() as u64)]),
                )
                .await
                .unwrap();
            let mut journal = p.journal(prepared.0).await.unwrap();
            assert!(
                journal
                    .targets
                    .iter()
                    .any(|target| target.existing_only && target.before == target.after)
            );
            journal.phase = Phase::Applying;
            p.write_journal(&journal).await.unwrap();
            if damage {
                p.storage
                    .inner
                    .write_atomic(&canonical, &[8; 128], &OperationContext::default())
                    .unwrap();
                assert!(p.recover().await.is_err());
                assert_eq!(p.head().await.unwrap(), Some(base.clone()));
                assert_eq!(
                    p.optional(&path("Content/test.cellui").unwrap())
                        .await
                        .unwrap()
                        .unwrap(),
                    b"zero"
                );
                p.storage
                    .inner
                    .write_atomic(&canonical, &bytes, &OperationContext::default())
                    .unwrap();
            }
            p.recover().await.unwrap();
            assert_eq!(p.head().await.unwrap().unwrap().generation, 1);
            assert!(
                p.optional(&object_path(hash).unwrap())
                    .await
                    .unwrap()
                    .is_none()
            );
            assert_eq!(p.optional(&canonical).await.unwrap().unwrap(), bytes);
        }
    });
}
