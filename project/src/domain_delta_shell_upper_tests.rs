//! Public preflight versus the owning constructor's existing private post-meter.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::mem::{align_of, size_of};

fn owning_change(domain: &str, schema: &str, label: &str) -> ProjectChangeSet {
    let mut ids = SequenceIdGenerator::new(0x3dc907);
    let catalog = db::ResourceCatalog::new(ids.generate(), "shell golden");
    let asset = ids.generate();
    let meta = |revision, dirty| crate::resource_operation::RecoveryCopyMeta {
        domain: domain.into(),
        revision,
        dirty,
    };
    ProjectChangeSet::from_domain_delta(
        ids.generate(),
        label,
        &catalog,
        ProjectResourceOperation::ApplyDomainDelta {
            asset,
            schema: schema.into(),
            before: meta(0, false),
            after: meta(1, true),
            delta: serde_json::Value::Null,
            reversed: false,
        },
        asset,
        crate::ProjectDomainDeltaResult {
            delta: serde_json::Value::Null,
            diff: Default::default(),
            reverse_diff: Default::default(),
        },
    )
}

#[test]
fn fresh_owning_shell_is_bounded_for_empty_ascii_and_utf8_byte_labels() {
    let unicode = format!("{}a", "界".repeat(1365));
    assert_eq!(unicode.len(), 4096);
    let labels = [String::new(), "x".repeat(4096), unicode];
    let domains = [
        "".to_string(),
        "cell.blueprint".to_string(),
        "领域".repeat(79),
    ];
    let schemas = [
        "".to_string(),
        "cell.blueprint.program-working.v1".to_string(),
        "schema.".repeat(173),
    ];
    for label in labels {
        for domain in &domains {
            for schema in &schemas {
                let change = owning_change(domain, schema, &label);
                let actual = change.domain_replay_shell_allocation().unwrap();
                let upper =
                    project_domain_delta_shell_upper_bound(domain, schema, label.len()).unwrap();
                assert!(
                    actual <= upper,
                    "shell actual={actual} upper={upper} label={} domain={} schema={}",
                    label.len(),
                    domain.len(),
                    schema.len()
                );
                assert_eq!(change.forward_changes.len(), 2);
                assert_eq!(change.reverse_changes.len(), 2);
                for requirements in [&change.forward_requirements, &change.reverse_requirements] {
                    assert_eq!(requirements.len(), 1);
                    assert!(requirements.capacity() <= 4);
                    let requirement = &requirements[0];
                    assert_eq!(requirement.capability.as_str(), "project.domain.edit");
                    let segments = requirement.scope.segments().collect::<Vec<_>>();
                    assert_eq!(segments.len(), 4);
                    assert_eq!(segments[0], "project");
                    assert_eq!(segments[1].len(), db::ProjectId::PREFIX.len() + 1 + 36);
                    assert_eq!(segments[2], "asset");
                    assert_eq!(segments[3].len(), AssetId::PREFIX.len() + 1 + 36);
                }
            }
        }
    }
}

#[test]
fn shell_bound_is_byte_based_and_counts_two_labels_two_domains_one_schema() {
    let baseline = project_domain_delta_shell_upper_bound("", "", 0).unwrap();
    assert_eq!(
        project_domain_delta_shell_upper_bound("", "", 4096).unwrap() - baseline,
        8192
    );
    assert_eq!(
        project_domain_delta_shell_upper_bound("域", "格式", 0).unwrap() - baseline,
        2 * "域".len() as u64 + "格式".len() as u64
    );
}

#[test]
fn empty_shell_golden_uses_real_private_sizes_and_explicit_allocation_guards() {
    // New String/Arc guard is 64 per concrete allocation. Existing Native Vec
    // and root projections retain their reviewed 256; do not reinterpret that
    // policy as four mallocs or reduce the existing post-meter to fit preflight.
    let guard = 64u64;
    let vec = |element: usize, slots: usize| -> u64 {
        (element * slots + size_of::<Vec<()>>()) as u64 + 256
    };
    let ops = if size_of::<ProjectResourceOperation>() <= 1024 {
        4
    } else {
        1
    };
    let root = (size_of::<ProjectChangeSet>()
        + size_of::<ProjectChangeSetData>()
        + 2 * size_of::<usize>()) as u64
        + 256;
    let operation = vec(size_of::<ProjectResourceOperation>(), ops);
    let labels_and_capability = guard * 2 + "project.domain.edit".len() as u64 + guard;
    let assets = vec(size_of::<AssetId>(), 1) * 2 + vec(size_of::<AssetId>(), 0);
    let diff_owners = (vec(size_of::<ProjectChange>(), 2)
        + (2 * size_of::<usize>() + align_of::<Vec<ProjectChange>>()) as u64
        + guard)
        * 2;
    let requirement = vec(size_of::<crate::AuthorizationRequirement>(), 4)
        + "project.domain.edit".len() as u64
        + guard
        + vec(size_of::<String>(), 8)
        + "project".len() as u64
        + guard
        + 2 * (db::ProjectId::PREFIX.len() + 1 + 36) as u64
        + guard
        + "asset".len() as u64
        + guard
        + 2 * (AssetId::PREFIX.len() + 1 + 36) as u64
        + guard;
    let maps = (size_of::<BTreeMap<db::BlobId, Vec<u8>>>()
        + size_of::<BTreeMap<db::BlobId, u64>>()
        + 4 * size_of::<usize>()) as u64
        + guard * 2;
    let schema_and_domains = guard * 3;
    assert_eq!(
        project_domain_delta_shell_upper_bound("", "", 0).unwrap(),
        root + operation
            + labels_and_capability
            + assets
            + diff_owners
            + requirement * 2
            + maps
            + schema_and_domains
    );
    // This relationship is why private sizeof belongs to Core, not its Adapter.
    assert!(size_of::<ProjectChangeSetData>() > size_of::<ProjectChangeSet>());
    assert!(size_of::<crate::AuthorizationRequirement>() <= 1024);
}

#[test]
#[cfg(target_pointer_width = "64")]
fn shell_bound_checked_overflow_is_rejected() {
    let error = project_domain_delta_shell_upper_bound("cell.blueprint", "working.v2", usize::MAX)
        .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
}
