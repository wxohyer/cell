//! 独立role/profile回归：同1MiB总cap不能把Diff或Request误认Control。
use super::*;

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn data_role_small_cap_keeps_long_strings_and_control_profile_stays_closed() {
    let text = "x".repeat(65 * 1024);
    let canonical = serde_json::to_vec(&text).unwrap();
    for role in [Role::Diff, Role::Delta, Role::Request] {
        let bytes = encode_for_role(&text, role, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        assert_eq!(
            bytes, canonical,
            "profile choice cannot rewrite canonical bytes or original hash"
        );
    }
    assert!(encode(&text, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert!(encode_for_role(&text, Role::Image, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert!(encode_for_role(&text, Role::StateRoot, CONTROL_BYTES, &mut Budget::hot()).is_err());
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn explicit_role_does_not_raise_the_total_cap_or_change_batch_on_rejection() {
    let text = "x".repeat(CONTROL_BYTES as usize + 1);
    struct Counted<'a> {
        text: &'a str,
        calls: std::cell::Cell<usize>,
    }
    impl Serialize for Counted<'_> {
        fn serialize<S: serde::Serializer>(
            &self,
            serializer: S,
        ) -> std::result::Result<S::Ok, S::Error> {
            self.calls.set(self.calls.get() + 1);
            serializer.serialize_str(self.text)
        }
    }
    let counted = Counted {
        text: &text,
        calls: std::cell::Cell::new(0),
    };
    assert!(encode_for_role(&counted, Role::Diff, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert_eq!(
        counted.calls.get(),
        1,
        "native preflight rejects before count/format/output allocation passes"
    );
    assert!(encode_for_role(&0, Role::Image, CONTROL_BYTES + 1, &mut Budget::hot()).is_err());
    let mut batch = ObjectBatch::default();
    let project = db::ProjectId::from_raw(cell_id::CellId::from_bytes([1; 16]).unwrap());
    // 正式batch Control角色仍拒绝长string且失败不留下半个对象/引用。
    let result = batch.put(
        project,
        Role::Image,
        &"x".repeat(65 * 1024),
        &mut Budget::hot(),
    );
    assert!(result.is_err());
    assert!(batch.objects.is_empty());
    assert!(batch.refs.is_empty());
    assert!(batch.ledger_facts.is_empty());
}
