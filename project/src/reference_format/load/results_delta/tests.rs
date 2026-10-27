//! Results Index比较的独立oracle；合成引用只证明全字段索引关系，不代表CAS验证。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::collections::BTreeMap;

fn reference(project: db::ProjectId, label: &str) -> ObjectRef {
    ObjectRef {
        project,
        role: Role::TerminalResult,
        version: VERSION,
        digest: db::BlobId::for_bytes(label.as_bytes()),
        length: 120 + label.len() as u64,
    }
}
fn fixture(
    n: usize,
) -> (
    db::ProjectId,
    Index,
    BTreeMap<String, ObjectRef>,
    String,
    ObjectRef,
) {
    let mut ids = SequenceIdGenerator::new(0x7a3100);
    let project = ids.generate();
    let mut expected = BTreeMap::new();
    for i in 0..n {
        let cid: crate::ProjectCommandId = ids.generate();
        expected.insert(
            cid.to_string(),
            reference(project, &format!("old-terminal-{i}")),
        );
    }
    // CID生成顺序不等于Index有序枚举；明确逆序插入。
    let mut index = Index::default();
    let mut b = Budget::cold();
    for (key, value) in expected.iter().rev() {
        index = index.put(key.clone(), value.clone(), &mut b).unwrap();
    }
    let cid: crate::ProjectCommandId = ids.generate();
    (
        project,
        index,
        expected,
        cid.to_string(),
        reference(project, "new-terminal"),
    )
}
fn enumerate(index: &Index) -> BTreeMap<String, ObjectRef> {
    index
        .entries(&mut Budget::cold())
        .unwrap()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect()
}
fn unchanged(
    before: &Index,
    expected: &BTreeMap<String, ObjectRef>,
    after: &Index,
    after_expected: &BTreeMap<String, ObjectRef>,
) {
    assert_eq!(&enumerate(before), expected);
    assert_eq!(&enumerate(after), after_expected);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn result_append_reverse_cids_preserves_all_old_full_refs_and_exact_new_pair() {
    let (_project, before, old, key, terminal) = fixture(31);
    let after = before
        .put(key.clone(), terminal.clone(), &mut Budget::cold())
        .unwrap();
    let mut expected = old.clone();
    expected.insert(key.clone(), terminal.clone());
    let entries = after.entries(&mut Budget::cold()).unwrap();
    assert_eq!(
        entries.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        expected.keys().map(String::as_str).collect::<Vec<_>>()
    );
    verify_result_append(&before, &after, &key, &terminal, &mut Budget::cold()).unwrap();
    unchanged(&before, &old, &after, &expected);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn result_append_rejects_each_changed_old_reference_field() {
    let (project, before, old, key, terminal) = fixture(9);
    let old_key = old.keys().next().unwrap();
    let original = old[old_key].clone();
    for field in 0..6 {
        let mut changed = original.clone();
        match field {
            0 => changed.role = Role::Diff,
            1 => changed.version = VERSION + 1,
            2 => changed.project = SequenceIdGenerator::new(0x7a3200).generate(),
            3 => changed.length += 1,
            4 => changed.digest = db::BlobId::for_bytes(b"different-old-digest"),
            _ => changed = reference(project, "another-valid-terminal"),
        }
        let after = before
            .put(old_key.clone(), changed.clone(), &mut Budget::cold())
            .unwrap()
            .put(key.clone(), terminal.clone(), &mut Budget::cold())
            .unwrap();
        let mut expected = old.clone();
        expected.insert(old_key.clone(), changed);
        expected.insert(key.clone(), terminal.clone());
        assert!(
            verify_result_append(&before, &after, &key, &terminal, &mut Budget::cold()).is_err(),
            "changed old reference field {field} was accepted"
        );
        unchanged(&before, &old, &after, &expected);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn result_append_rejects_count_plus_one_substitution_wrong_key_existing_cid_and_extra_item() {
    let (project, before, old, key, terminal) = fixture(13);
    let old_key = old.keys().next().unwrap().clone();
    let mut ids = SequenceIdGenerator::new(0x7a3300);
    let extra: crate::ProjectCommandId = ids.generate();
    let extra = extra.to_string();
    let other = reference(project, "extra-terminal");
    let added = before
        .put(key.clone(), terminal.clone(), &mut Budget::cold())
        .unwrap();
    let substituted = added
        .remove(&old_key, &mut Budget::cold())
        .unwrap()
        .put(extra.clone(), other.clone(), &mut Budget::cold())
        .unwrap();
    assert_eq!(substituted.len(), before.len() + 1);
    let existing = before
        .put(old_key.clone(), terminal.clone(), &mut Budget::cold())
        .unwrap();
    let excessive = added
        .put(extra.clone(), other, &mut Budget::cold())
        .unwrap();
    for (after, claimed) in [
        (&substituted, key.as_str()),
        (&added, extra.as_str()),
        (&existing, old_key.as_str()),
        (&excessive, key.as_str()),
    ] {
        let snapshot = enumerate(after);
        assert!(
            verify_result_append(&before, after, claimed, &terminal, &mut Budget::cold()).is_err()
        );
        unchanged(&before, &old, after, &snapshot);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn result_append_charges_original_budget_and_bounds_index_visits_linearly() {
    let mut usages = Vec::new();
    for n in [512, 1024] {
        let (_project, before, old, key, terminal) = fixture(n);
        let after = before
            .put(key.clone(), terminal.clone(), &mut Budget::cold())
            .unwrap();
        let mut expected = old.clone();
        expected.insert(key.clone(), terminal.clone());
        let mut b = Budget::cold();
        let initial = b.remaining_allowance();
        verify_result_append(&before, &after, &key, &terminal, &mut b).unwrap();
        let first = b.remaining_allowance();
        let visits = initial.visits - first.visits;
        assert!(
            visits > 0 && visits <= 4 * n as u64 + 64,
            "N={n}, charged visits={visits}"
        );
        assert!(
            first.stage < initial.stage || first.work < initial.work,
            "comparison must charge temporary work/storage"
        );
        assert!(first.logical_io <= initial.logical_io && first.resident <= initial.resident);
        verify_result_append(&before, &after, &key, &terminal, &mut b).unwrap();
        let second = b.remaining_allowance();
        assert!(
            second.visits < first.visits,
            "second comparison must continue the original budget"
        );
        assert!(
            second.stage <= first.stage
                && second.work <= first.work
                && second.logical_io <= first.logical_io
                && second.resident <= first.resident
        );
        usages.push(visits);
        unchanged(&before, &old, &after, &expected);
    }
    assert!(usages[1] <= 3 * usages[0] + 64);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn image_append_preserves_full_old_refs_and_rejects_wrong_new_role_or_old_replacement() {
    let mut ids = SequenceIdGenerator::new(0x7a3400);
    let project = ids.generate();
    let mut before = Index::default();
    let mut old = BTreeMap::new();
    for n in (0..7).rev() {
        let key = format!("image-{n:02}");
        let mut value = reference(project, &format!("old-image-{n}"));
        value.role = Role::Image;
        before = before
            .put(key.clone(), value.clone(), &mut Budget::cold())
            .unwrap();
        old.insert(key, value);
    }
    let key = "image-03-new";
    let mut image = reference(project, "new-image");
    image.role = Role::Image;
    let after = before
        .put(key.to_owned(), image.clone(), &mut Budget::cold())
        .unwrap();
    let mut expected = old.clone();
    expected.insert(key.to_owned(), image.clone());
    verify_image_append(&before, &after, key, &image, &mut Budget::cold()).unwrap();
    unchanged(&before, &old, &after, &expected);

    let mut wrong_role = image.clone();
    wrong_role.role = Role::TerminalResult;
    let invalid = before
        .put(key.to_owned(), wrong_role.clone(), &mut Budget::cold())
        .unwrap();
    let invalid_snapshot = enumerate(&invalid);
    assert!(
        verify_image_append(&before, &invalid, key, &wrong_role, &mut Budget::cold()).is_err(),
        "an exact new reference with the wrong role must still be refused"
    );
    unchanged(&before, &old, &invalid, &invalid_snapshot);

    let old_key = old.keys().next().unwrap();
    let mut replacement = old[old_key].clone();
    replacement.length += 1;
    let replaced = after
        .put(old_key.clone(), replacement, &mut Budget::cold())
        .unwrap();
    let replaced_snapshot = enumerate(&replaced);
    assert!(
        verify_image_append(&before, &replaced, key, &image, &mut Budget::cold()).is_err(),
        "same digest and Image role cannot conceal an old full-reference change"
    );
    unchanged(&before, &old, &replaced, &replaced_snapshot);
}
