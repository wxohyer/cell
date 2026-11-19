//! Derived-account regression only. Weights/adversarial routes do not prove
//! CAS bytes, domain admission, or the completeness of a cold new_objects list.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn item(project: db::ProjectId, n: usize) -> ObjectRef {
    ObjectRef {
        role: Role::Diff,
        version: VERSION,
        project,
        digest: db::BlobId::for_bytes(format!("quota-item-{n}").as_bytes()),
        length: (n % 97 + 1) as u64,
    }
}
fn spent(mut b: Budget) -> u64 {
    let mut left = 0;
    while b.visit().is_ok() {
        left += 1;
    }
    256 - left
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn quota_batch_deduplicates_exact_bindings_and_rejections_keep_old_root() {
    let mut ids = SequenceIdGenerator::new(0x713000);
    let project = ids.generate();
    let a = item(project, 1);
    let b = item(project, 2);
    let empty = QuotaSet::default();
    let set = empty
        .admit(
            project,
            [a.clone(), a.clone(), b.clone()],
            &mut Budget::hot(),
        )
        .unwrap();
    assert_eq!(set.len(), 2);
    assert_eq!(set.logical_bytes(), a.length as u128 + b.length as u128);
    assert_eq!(empty.len(), 0);
    let retained = set.clone();
    assert!(Arc::ptr_eq(
        set.root.as_ref().unwrap(),
        retained.root.as_ref().unwrap()
    ));
    let repeated = set
        .admit(project, [b.clone(), a.clone()], &mut Budget::hot())
        .unwrap();
    assert!(Arc::ptr_eq(
        set.root.as_ref().unwrap(),
        repeated.root.as_ref().unwrap()
    ));
    let mut conflict = a.clone();
    conflict.length += 1;
    assert!(
        set.admit(project, [conflict.clone()], &mut Budget::hot())
            .is_err()
    );
    assert!(
        empty
            .admit(project, [a.clone(), conflict], &mut Budget::hot())
            .is_err()
    );
    let mut version = a.clone();
    version.version += 1;
    assert!(set.admit(project, [version], &mut Budget::hot()).is_err());
    let other = ids.generate();
    assert!(set.admit(other, Vec::new(), &mut Budget::hot()).is_err());
    let mut role = a.clone();
    role.role = Role::Request;
    let separate = set
        .admit(project, [role.clone()], &mut Budget::hot())
        .unwrap();
    assert_eq!(
        separate.len(),
        3,
        "same hash, distinct typed role remains distinct"
    );
    assert_eq!(
        separate.logical_bytes(),
        set.logical_bytes() + role.length as u128
    );
    assert_eq!(set.len(), 2);
    assert_eq!(retained.logical_bytes(), set.logical_bytes());
    let mut exhausted_work = Budget::hot();
    exhausted_work.work(Budget::HOT_WORK_UNITS).unwrap();
    assert!(
        set.admit(project, [item(project, 50)], &mut exhausted_work)
            .is_err()
    );
    let mut exhausted_stage = Budget::hot();
    exhausted_stage.stage(64 << 20).unwrap();
    assert!(
        set.admit(project, [item(project, 50)], &mut exhausted_stage)
            .is_err()
    );
    assert!(Arc::ptr_eq(
        set.root.as_ref().unwrap(),
        retained.root.as_ref().unwrap()
    ));
    let wide = ObjectRef {
        length: 33 << 20,
        ..a
    };
    let wide2 = ObjectRef {
        digest: b.digest,
        ..wide.clone()
    };
    assert!(
        crate::reference_format::admit_wal_refs(
            &QuotaSet::default(),
            project,
            [wide, wide2],
            &mut Budget::hot()
        )
        .is_err()
    );
    assert_eq!(set.len(), 2);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn quota_small_batch_visits_changed_paths_with_large_accumulated_set() {
    let mut ids = SequenceIdGenerator::new(0x714000);
    let project = ids.generate();
    let mut set = QuotaSet::default();
    let mut cold = Budget::cold();
    for chunk in 0..16 {
        set = set
            .admit(
                project,
                (chunk * 512..(chunk + 1) * 512).map(|n| item(project, n)),
                &mut cold,
            )
            .unwrap();
    }
    assert_eq!(set.len(), 8192);
    let before = set.clone();
    let incoming: Vec<_> = (10_000..10_016).map(|n| item(project, n)).collect();
    let mut hot = Budget::hot();
    let after = set.admit(project, incoming.clone(), &mut hot).unwrap();
    let visits = spent(hot);
    assert!(
        visits <= 64,
        "small batch consumed {visits} node visits with 8192 prior entries"
    );
    let sum: u128 = incoming.iter().map(|r| r.length as u128).sum();
    assert_eq!(after.logical_bytes(), before.logical_bytes() + sum);
    assert_eq!(before.len(), 8192);
    assert_eq!(after.len(), 8208);
    // Actual prior Index API represents the old two-traversal hot path. This
    // checks measured charged visits, rather than mirroring its tree shape.
    let mut old_index = Index::default();
    for n in 0..2048 {
        let r = item(project, n);
        old_index = old_index
            .put(format!("{:?}/{}", r.role, r.digest), r, &mut cold)
            .unwrap();
    }
    let mut old_hot = Budget::hot();
    let mut old_failed = false;
    for r in &incoming {
        let key = format!("{:?}/{}", r.role, r.digest);
        if old_index.get(&key, &mut old_hot).is_err() {
            old_failed = true;
            break;
        }
        match old_index.put(key, r.clone(), &mut old_hot) {
            Ok(next) => old_index = next,
            Err(_) => {
                old_failed = true;
                break;
            }
        }
    }
    let old_visits = spent(old_hot);
    assert!(
        old_failed || old_visits > visits * 2,
        "legacy={old_visits}, batched={visits}"
    );
    // A single route update shares every unaffected first-byte branch.
    let one = item(project, 20_000);
    let changed = route(&one, 0).unwrap();
    let single = before.admit(project, [one], &mut Budget::hot()).unwrap();
    let (Body::Branch(a), Body::Branch(b)) = (
        &before.root.as_ref().unwrap().body,
        &single.root.as_ref().unwrap().body,
    ) else {
        panic!("fixture must contain radix branches")
    };
    let (key, original) = a.iter().find(|(key, _)| *key != changed).unwrap();
    let retained = &b.iter().find(|(k, _)| k == key).unwrap().1;
    assert!(Arc::ptr_eq(original, retained));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn quota_adversarial_prefix_and_same_hash_roles_are_bounded() {
    let mut ids = SequenceIdGenerator::new(0x715000);
    let project = ids.generate();
    let empty = QuotaSet::default();
    // Synthetic digest distribution, not a claim of practical SHA collisions.
    let clustered: Vec<_> = (0..256)
        .map(|n| ObjectRef {
            digest: format!("blob:{:062x}{n:02x}", 0u8).parse().unwrap(),
            length: 1,
            ..item(project, n)
        })
        .collect();
    assert!(
        empty
            .admit(project, clustered.clone(), &mut Budget::hot())
            .is_err()
    );
    assert!(empty.root.is_none());
    let cold = empty
        .admit(project, clustered, &mut Budget::cold())
        .unwrap();
    assert_eq!(cold.len(), 256);
    assert_eq!(cold.logical_bytes(), 256);
    let base = item(project, 999);
    let roles = [
        Role::RawBody,
        Role::Catalog,
        Role::Settings,
        Role::PublishedCommit,
        Role::Image,
        Role::IndexNode,
        Role::AuthorOwner,
        Role::SavedOwner,
        Role::HistoryEntry,
        Role::Effect,
        Role::Delta,
        Role::Diff,
        Role::Request,
        Role::HistoryNode,
        Role::HistoryRoot,
        Role::TerminalResult,
        Role::StateRoot,
        Role::WalFrame,
        Role::Checkpoint,
        Role::PublicationPlan,
    ];
    let all = roles.into_iter().map(|role| ObjectRef {
        role,
        ..base.clone()
    });
    let set = empty.admit(project, all, &mut Budget::hot()).unwrap();
    assert_eq!(set.len(), 20);
    assert_eq!(set.logical_bytes(), 20 * base.length as u128);
    assert!(empty.root.is_none());
}
