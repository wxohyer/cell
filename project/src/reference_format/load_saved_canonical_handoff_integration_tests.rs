//! Actual Preserve Delta -> Full publication. Count the domain encoder and
//! inject faults at observed reads; no test can manufacture a handoff receipt.
use super::*;

fn acted_reads(reads: &Reads) -> [ReadWitness; 3] {
    let mut rows = reads
        .raw
        .iter()
        .filter(|read| read.n_seen && read.causes == 16);
    [
        *rows.next().expect("acted current Image fresh RawBody"),
        *rows.next().expect("acted Saved content fresh RawBody"),
        *rows.next().expect("acted final independent fresh RawBody"),
    ]
}

fn after_saved_read(reads: &Reads, owner: AssetId, read: ReadWitness) -> Vec<CanonicalWitness> {
    reads
        .canonical
        .iter()
        .copied()
        .filter(|call| {
            call.owner == owner
                && call.n_seen
                && call.causes == 16
                && call.raw_reads == read.ordinal
        })
        .collect()
}

#[test]
fn saved_canonical_handoff_moves_exact_delta_result_and_preserves_fallback_and_comparison() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        let materials = materials(&f).await;
        let files = full_tree_hashes(&f.root);
        let expected = f
            .session
            .storage
            .read(&materials.raw, &OperationContext::default())
            .unwrap();
        let expected = db::BlobId::for_bytes(&expected);
        let off = SavedFs::new(&f, &materials, None);
        let original = open(&off, false).await.unwrap();
        assert_eq!(refs::saved_image_reuse_probe(), 0);
        let on = SavedFs::new(&f, &materials, None);
        let reused = open(&on, true).await.unwrap();
        assert_eq!(refs::saved_image_reuse_probe(), 5);
        assert_same(&original, &reused);
        assert_eq!(reused.state, f.session.state);
        assert_eq!(reducer_invocations() - on.start_calls, 16);
        let off_reads = off.reads.lock().unwrap();
        let on_reads = on.reads.lock().unwrap();
        let off_acted = acted_reads(&off_reads);
        let on_acted = acted_reads(&on_reads);
        for target in [Target::Raw, Target::OriginalDelta] {
            let events = |reads: &Reads| {
                reads
                    .target(target)
                    .iter()
                    .map(|read| (read.ordinal, read.n_seen, read.causes))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                events(&on_reads),
                events(&off_reads),
                "handoff must preserve every actual RawBody and original Delta read"
            );
        }
        let acted = on_reads
            .canonical
            .iter()
            .filter(|call| {
                call.owner == f.a && call.n_seen && call.causes == 16 && call.saved_hits == 2
            })
            .collect::<Vec<_>>();
        assert_eq!(
            acted.len(),
            2,
            "the actual old Delta and current Full are encoded once each; the third encoder is gone"
        );
        for call in acted {
            assert_eq!(call.input, expected);
            assert_eq!(call.output, expected);
            assert_eq!(call.raw_reads, on_acted[0].ordinal);
        }
        assert!(after_saved_read(&on_reads, f.a, on_acted[1]).is_empty());
        let fallback = after_saved_read(&off_reads, f.a, off_acted[1]);
        assert_eq!(
            fallback.len(),
            1,
            "a non-opt-in adapter must retain the original third canonical encoder"
        );
        assert_eq!(fallback[0].input, expected);
        assert_eq!(fallback[0].output, expected);
        let independent = on_reads
            .canonical
            .iter()
            .filter(|call| {
                call.owner == f.a && call.n_seen && call.causes == 16 && call.saved_hits == 3
            })
            .collect::<Vec<_>>();
        assert_eq!(
            independent.len(),
            1,
            "the separate frozen body comparison must still invoke its own canonical encoder"
        );
        assert_eq!(independent[0].output, expected);
        assert!(independent[0].raw_reads > on_acted[2].ordinal);
        assert_eq!(full_tree_hashes(&f.root), files);
    });
}

#[test]
fn saved_canonical_handoff_rechecks_opt_in_and_profile_after_saved_content_read() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        let materials = materials(&f).await;
        let files = full_tree_hashes(&f.root);
        let control = SavedFs::new(&f, &materials, None);
        open(&control, true).await.unwrap();
        let read = acted_reads(&control.reads.lock().unwrap())[1];
        assert_eq!(read.saved_hits, 2);
        for fault in [Fault::NarrowBody, Fault::RevokeCap] {
            let fs = SavedFs::new(
                &f,
                &materials,
                Some(Trigger {
                    target: Target::Raw,
                    read,
                    fault,
                }),
            );
            let error = open(&fs, true)
                .await
                .err()
                .expect("revoked handoff must fail");
            assert!(fs.fired.load(Ordering::SeqCst));
            let ProjectResourceSessionError::Command(command) = &error else {
                panic!("expected current handoff admission failure: {error:?}");
            };
            assert!(command.message.contains(Phase::Acted.prefix()), "{error:?}");
            assert!(
                command
                    .message
                    .contains("Saved canonical current reuse rules changed"),
                "the post-read handoff guard itself must reject {fault:?}: {error:?}"
            );
            let reads = fs.reads.lock().unwrap();
            assert_eq!(reads.raw.len(), read.ordinal);
            assert!(after_saved_read(&reads, f.a, read).is_empty());
            assert_eq!(full_tree_hashes(&f.root), files);
        }
    });
}

#[test]
fn saved_canonical_handoff_keeps_final_fresh_raw_hash_validation() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        let materials = materials(&f).await;
        let files = full_tree_hashes(&f.root);
        let control = SavedFs::new(&f, &materials, None);
        open(&control, true).await.unwrap();
        let read = acted_reads(&control.reads.lock().unwrap())[2];
        assert_eq!(read.saved_hits, 2);
        let original = f
            .session
            .storage
            .read(&materials.raw, &OperationContext::default())
            .unwrap();
        for fault in [Fault::Missing, Fault::Corrupt] {
            let fs = SavedFs::new(
                &f,
                &materials,
                Some(Trigger {
                    target: Target::Raw,
                    read,
                    fault,
                }),
            );
            let restore = Restore {
                fs: fs.clone(),
                path: materials.raw.clone(),
                bytes: original.clone(),
            };
            let error = open(&fs, true)
                .await
                .err()
                .expect("even an accepted handoff cannot replace a fresh content read/hash");
            assert!(fs.fired.load(Ordering::SeqCst));
            let ProjectResourceSessionError::Command(command) = &error else {
                panic!("expected final raw read/hash failure: {error:?}");
            };
            assert!(command.message.contains(Phase::Acted.prefix()), "{error:?}");
            restore.restore();
            assert_eq!(full_tree_hashes(&f.root), files);
        }
    });
}
