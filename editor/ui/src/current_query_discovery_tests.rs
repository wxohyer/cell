//! Independent all-kind current-root discovery oracle. Permission/publication
//! fences remain Project contracts; the Adapter never grants source access.
use super::*;
use crate::project_adapter::domain_full_oracle_tests::allocation_meter;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectDomainAdapter, ProjectDomainPreparationBudget, ProjectDomainPrepareContext,
    ProjectEditCursor,
};
#[derive(Default)]
struct Meter {
    work: u64,
    stage: u64,
    resident: u64,
    limit: Option<[u64; 3]>,
}
impl ProjectDomainPreparationBudget for Meter {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        let next = [
            self.work.checked_add(w),
            self.stage.checked_add(s),
            self.resident.checked_add(r),
        ]
        .map(Option::unwrap);
        if self.limit.is_some_and(|m| (0..3).any(|i| next[i] > m[i])) {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::BudgetExceeded,
                "discovery test denied before projection",
            ));
        }
        self.work = next[0];
        self.stage = next[1];
        self.resident = next[2];
        Ok(())
    }
}
fn fixture(
    count: usize,
) -> (
    db::ProjectId,
    AssetId,
    crate::UiProjectAdapter,
    Arc<dyn ProjectDomainWorkingState>,
    UiNodeId,
) {
    let mut ids = SequenceIdGenerator::new(0x3dc911);
    let project = ids.generate();
    let asset = ids.generate();
    let adapter = crate::UiProjectAdapter::new();
    let mut env = Meter {
        limit: Some([256 << 20, 64 << 20, 64 << 20]),
        ..Default::default()
    };
    adapter.prepare_environment(&mut env).unwrap();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    let slot = cell_ui_eui::with_author_registry(|r| doc.default_slot(doc.root, r)).unwrap();
    let target = if count == 1 {
        doc.root
    } else {
        let mut target = doc.root;
        for i in 1..count {
            let id = ids.generate();
            let mut row = UiLayoutNode::new_with_id(if i == 1 { "TextInput" } else { "Label" }, id);
            row.name = format!("before-{i}");
            row.text = format!("before text {i}");
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .children
                .push(cell_ui::ChildLink {
                    child: id,
                    slot,
                    public_slot: None,
                });
            doc.nodes.insert(id, row);
            if i == 1 {
                target = id;
            }
        }
        target
    };
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    (project, asset, adapter, root, target)
}
fn change(
    root: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    target: UiNodeId,
    revision: u64,
) -> Arc<dyn ProjectDomainWorkingState> {
    let mut ids = SequenceIdGenerator::new(0x3dc912 + u128::from(revision) * 10);
    let plan = crate::author_commands::UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![
            crate::author_commands::UiPropertyEdit {
                node: target,
                property: "name".into(),
                value: SemanticValue::Text("latest current node".into()),
            },
            crate::author_commands::UiPropertyEdit {
                node: target,
                property: "text".into(),
                value: SemanticValue::Text("latest current field".into()),
            },
        ],
    )
    .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: crate::widget_ref(asset, target),
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: revision,
        },
    );
    let prepared = root
        .prepare_action_with_context(asset, revision, &request, Some(&context))
        .unwrap()
        .unwrap();
    root.transition(&prepared.delta, false).unwrap()
}
#[test]
fn no_attachment_all_kind_discovery_uses_latest_root_full_host_inventory_and_paid_pages() {
    for count in [1, 700] {
        let (project, asset, adapter, before, target) = fixture(count);
        let root = change(&before, asset, target, 0);
        let bytes = root.encode();
        let complete = adapter
            .query_snapshot_with_project(project, asset, &bytes, 1)
            .unwrap();
        assert!(
            complete
                .nodes
                .iter()
                .any(|row| row.properties.contains_key("behavior.host_operations")),
            "full oracle contains the complete Host discovery row"
        );
        for (offset, limit) in [(0, 4096), (0, 1), (1, 2), (3, 7)] {
            let query = SemanticQuery {
                limit: Some(limit as u32),
                ..Default::default()
            };
            let mut expected = complete.clone();
            cell_project::filter_domain_snapshot(&mut expected, &query).unwrap();
            let total = expected.nodes.len();
            let mut meter = Meter {
                limit: Some([256 << 20, 64 << 20, 64 << 20]),
                ..Default::default()
            };
            reset_author_work_stats();
            let (result, actual_alloc) = allocation_meter::measure(|| {
                adapter
                    .query_working_page(
                        project,
                        asset,
                        1,
                        root.as_ref(),
                        &query,
                        offset,
                        limit,
                        None,
                        &mut meter,
                    )
                    .unwrap()
                    .unwrap()
            });
            let work = author_work_stats();
            stop_author_work_stats();
            assert_eq!(
                (work.full_decodes, work.full_encodes, work.materializations),
                (0, 0, 0)
            );
            assert!(
                meter.stage >= actual_alloc.allocated,
                "count={count} offset={offset} budget={} actual={actual_alloc:?}",
                meter.stage
            );
            assert!(
                meter.resident >= actual_alloc.peak,
                "current query peak must be prepaid"
            );
            let (mut actual, matched) = result;
            actual.canonicalize_metadata();
            assert_eq!(matched, total);
            assert_eq!(
                actual.nodes,
                expected
                    .nodes
                    .into_iter()
                    .skip(offset)
                    .take(limit)
                    .collect::<Vec<_>>(),
                "all-kind current discovery, not baseline window at {count}/{offset}"
            );
        }
        // Authorization is never conferred by an Adapter root. A foreign asset
        // cannot use the fast source path even when it reuses a live NodeId.
        let foreign = SequenceIdGenerator::new(0x3dc913).generate();
        assert!(!adapter.supports_independent_working_read(foreign, root.as_ref()));
        let mut meter = Meter::default();
        assert!(
            adapter
                .query_working_page(
                    project,
                    foreign,
                    1,
                    root.as_ref(),
                    &SemanticQuery::default(),
                    0,
                    4096,
                    None,
                    &mut meter
                )
                .unwrap()
                .is_none()
        );
    }
}
#[test]
fn all_kind_discovery_low_axis_budgets_reject_before_host_or_widget_payload_allocation() {
    let (project, asset, adapter, before, target) = fixture(700);
    let root = change(&before, asset, target, 0);
    let query = SemanticQuery::default();
    for axis in 0..3 {
        let mut limit = [64 << 20; 3];
        limit[axis] = 0;
        let mut meter = Meter {
            limit: Some(limit),
            ..Default::default()
        };
        let (result, actual) = allocation_meter::measure(|| {
            adapter.query_working_page(
                project,
                asset,
                1,
                root.as_ref(),
                &query,
                0,
                4096,
                None,
                &mut meter,
            )
        });
        assert!(result.is_err());
        assert!(
            actual.allocated <= 4096,
            "axis={axis}, no expensive Host inventory or page may precede admission: {actual:?}"
        );
    }
}
