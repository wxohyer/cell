//! Exact quota-helper boundaries only. Synthetic weights are not decoded CAS
//! facts and do not certify runtime, Native or browser acceptance.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fact(project: db::ProjectId, n: usize, length: u64) -> ObjectRef {
    ObjectRef {
        role: Role::TerminalResult,
        version: VERSION,
        project,
        digest: db::BlobId::for_bytes(format!("r3c-quota-fact-{n}").as_bytes()),
        length,
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn fact_quota_backpressure_survives_detail_retirement() {
    let project = SequenceIdGenerator::new(0x733c01).generate();
    let original = fact(project, 0, 128);
    let mut count = QuotaSet::default();
    for chunk in 0..32 {
        let refs: Vec<_> = (chunk * 128..(chunk + 1) * 128)
            .map(|n| fact(project, n, 128))
            .collect();
        count = admit_result_facts(&count, project, &refs, &mut Budget::cold()).unwrap();
    }
    assert_eq!(count.len(), 4096);
    assert_eq!(count.logical_bytes(), 4096 * 128);
    let before = count.clone();
    let overflow = fact(project, 4096, 128);
    assert_eq!(
        admit_result_facts(&count, project, &[overflow.clone()], &mut Budget::cold())
            .err()
            .unwrap()
            .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    let repeated = admit_result_facts(&count, project, &[original], &mut Budget::cold()).unwrap();
    assert_eq!(
        (repeated.len(), repeated.logical_bytes()),
        (before.len(), before.logical_bytes())
    );

    // A detail's independent lifetime cannot refund a fact's bill.
    let detail = ObjectRef {
        role: Role::Diff,
        ..overflow.clone()
    };
    let details = admit_result_details(
        &QuotaSet::default(),
        project,
        &[detail],
        &mut Budget::cold(),
    )
    .unwrap();
    assert_eq!(details.len(), 1);
    drop(details);
    let retired_details = QuotaSet::default();
    assert_eq!(retired_details.len(), 0);
    assert!(admit_result_facts(&count, project, &[overflow], &mut Budget::cold()).is_err());
    assert_eq!(
        (count.len(), count.logical_bytes()),
        (before.len(), before.logical_bytes())
    );

    // Role::TerminalResult has a 1 MiB object cap. Sixteen legal-size weights
    // reach the independent 16 MiB union without lifting any production cap.
    let refs: Vec<_> = (0..16).map(|n| fact(project, n + 5000, 1 << 20)).collect();
    let bytes =
        admit_result_facts(&QuotaSet::default(), project, &refs, &mut Budget::cold()).unwrap();
    assert_eq!(bytes.logical_bytes(), 16 << 20);
    assert_eq!(bytes.len(), 16);
    assert_eq!(
        admit_result_facts(
            &bytes,
            project,
            &[fact(project, 6000, 1)],
            &mut Budget::cold()
        )
        .err()
        .unwrap()
        .code,
        crate::ProjectErrorCode::BudgetExceeded
    );
    let mut wrong_role = refs[0].clone();
    wrong_role.role = Role::Diff;
    assert!(admit_result_facts(&bytes, project, &[wrong_role], &mut Budget::cold()).is_err());
    let mut wrong_length = refs[0].clone();
    wrong_length.length -= 1;
    assert!(admit_result_facts(&bytes, project, &[wrong_length], &mut Budget::cold()).is_err());
    let mut exhausted = Budget::hot();
    while exhausted.visit().is_ok() {}
    assert!(
        admit_result_facts(&bytes, project, &[fact(project, 6001, 1)], &mut exhausted).is_err()
    );
    assert_eq!((bytes.len(), bytes.logical_bytes()), (16, 16 << 20));
    let still_original =
        admit_result_facts(&bytes, project, &[refs[0].clone()], &mut Budget::cold()).unwrap();
    assert_eq!(
        (still_original.len(), still_original.logical_bytes()),
        (16, 16 << 20)
    );
}
