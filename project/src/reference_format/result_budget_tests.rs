use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn diff(
    project: db::ProjectId,
    asset: db::AssetId,
    label: &str,
    b: &mut Budget,
) -> (ObjectBatch, ObjectRef) {
    let data = vec![crate::ProjectChange::Semantic {
        asset,
        diff: cell_semantics::SemanticDiff {
            changes: vec![cell_semantics::SemanticChange::PropertyChanged {
                target: cell_semantics::SemanticRef::persistent(
                    "budget.node".parse().unwrap(),
                    asset.into_raw(),
                ),
                property: "budget.value".parse().unwrap(),
                before: None,
                after: Some(cell_semantics::SemanticValue::Text(format!(
                    "{label}{}",
                    "x".repeat(4 * 1024 * 1024)
                ))),
            }],
        },
        before_author_revision: Some(0),
        after_author_revision: Some(1),
    }];
    let mut objects = ObjectBatch::default();
    let reference = objects.put(project, Role::Diff, &data, b).unwrap();
    assert_eq!(
        objects.objects[&reference.digest].len() as u64,
        reference.length
    );
    assert_eq!(
        db::BlobId::for_bytes(&objects.objects[&reference.digest]),
        reference.digest
    );
    (objects, reference)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn result_detail_admission_deduplicates_exact_objects_and_rejects_before_install() {
    let mut ids = SequenceIdGenerator::new(0x742000);
    let project = ids.generate();
    let asset = ids.generate();
    let mut budget = Budget::cold();
    let mut ledger = QuotaSet::default();
    let retained = ledger.clone();
    let (_, a) = diff(project, asset, "a", &mut budget);
    ledger = admit_result_details(&ledger, project, &[a.clone(), a.clone()], &mut budget).unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger.logical_bytes(), a.length as u128);
    let mut wrong_role = a.clone();
    wrong_role.role = Role::RawBody;
    assert!(admit_result_details(&ledger, project, &[wrong_role], &mut budget).is_err());
    let mut wrong_length = a.clone();
    wrong_length.length += 1;
    assert!(admit_result_details(&ledger, project, &[wrong_length], &mut budget).is_err());
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger.logical_bytes(), a.length as u128);
    assert_eq!(retained.len(), 0);
    for label in ["b", "c"] {
        let (_, r) = diff(project, asset, label, &mut budget);
        ledger = admit_result_details(&ledger, project, &[r], &mut budget).unwrap();
    }
    let before = ledger.clone();
    let (_, d) = diff(project, asset, "d", &mut budget);
    assert!(admit_result_details(&ledger, project, &[d], &mut budget).is_err());
    assert_eq!(ledger.len(), before.len());
    assert_eq!(ledger.logical_bytes(), before.logical_bytes());
    assert!(ledger.logical_bytes() < 16 * 1024 * 1024);
}
