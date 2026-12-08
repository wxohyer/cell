//! UI 延迟投影与异步交付边界单元测试。

use super::*;
use crate::project_controller::tests::{
    controller_fixture, create_asset_for_test, drain_scene_tasks, fixture_author_reads,
};

fn fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
    let (temporary, mut controller) = controller_fixture(name);
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    (temporary, controller)
}

#[test]
fn retired_session_loaded_cannot_clear_deferred_or_another_pending_owner_read() {
    let (_temporary, mut controller) = fixture("UiRetiredDelivery");
    let key = controller.ui_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let snapshot = controller.ui_author.snapshot.as_ref().unwrap().clone();
    let before = source.history_state().unwrap();
    fixture_author_reads::install_observed(&mut controller);
    controller.ui_author.pending = Some(key);
    controller.ui_author.deferred_projection =
        Some(UiDeferredProjection::AwaitingActivation(key));
    controller.ui_author.error = Some("Deferred owner".into());
    let result = controller.apply_ui_event(UiTaskEvent::Loaded {
        key,
        session: source.clone(),
        result: Ok(snapshot.clone()),
    });
    assert!(result.error_code.is_none());
    assert_eq!(controller.ui_author.pending, Some(key));
    assert_eq!(
        controller.ui_author.deferred_projection,
        Some(UiDeferredProjection::AwaitingActivation(key))
    );
    assert_eq!(controller.ui_error(), Some("Deferred owner"));
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &snapshot
    ));
    assert_eq!(source.history_state().unwrap(), before);
}

#[test]
fn same_session_retired_generation_completes_its_read_and_resumes_new_deferred_owner() {
    let (_temporary, mut controller) = fixture("UiRetiredGenerationDelivery");
    let old_key = controller.ui_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let old = controller.ui_author.snapshot.as_ref().unwrap().clone();
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    // This real complete image was acquired before the scalar-deferral
    // generation retired its reader; retain the original pending key.
    controller.ui_author.pending = Some(old_key);
    controller.defer_session_ui_projection(old.asset);
    let current_key = controller.ui_request_key().unwrap();
    assert_ne!(old_key, current_key);
    let result = controller.apply_ui_event(UiTaskEvent::Loaded {
        key: old_key,
        session: source.clone(),
        result: Ok(old.clone()),
    });
    assert!(result.error_code.is_none());
    assert!(controller.ui_author.pending.is_none());
    assert_eq!(
        controller.ui_author.deferred_projection,
        Some(UiDeferredProjection::AwaitingActivation(current_key))
    );
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &old
    ));
    let resumed = controller
        .resume_deferred_ui_projection()
        .expect("retired same-source read must unblock current activation");
    assert!(
        controller.resume_deferred_ui_projection().is_none(),
        "resumption is scheduled once"
    );
    assert!(
        drain_scene_tasks(&mut controller, resumed)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    assert!(controller.ui_author.deferred_projection.is_none());
    assert!(controller.ui_error().is_none());
    assert_eq!(controller.ui_snapshot().unwrap().document, old.document);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
}

#[test]
fn old_cursor_loaded_cannot_replace_a_newer_accepted_ui_projection() {
    let (_temporary, mut controller) = fixture("UiOldCursorDelivery");
    let key = controller.ui_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let old = controller.ui_author.snapshot.as_ref().unwrap().clone();
    let edited = controller.ui_create_widget("Label", None);
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let current = controller.ui_author.snapshot.as_ref().unwrap().clone();
    assert_ne!(old.edit_cursor, current.edit_cursor);
    assert!(current.document_revision > old.document_revision);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    let result = controller.apply_ui_event(UiTaskEvent::Loaded {
        key,
        session: source.clone(),
        result: Ok(old),
    });
    assert!(result.error_code.is_none());
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &current
    ));
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let installed = controller.ui_snapshot().unwrap();
    assert_eq!(installed.document_revision, current.document_revision);
    assert_eq!(installed.edit_cursor, current.edit_cursor);
    assert_eq!(installed.document, current.document);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
}

#[test]
fn enabled_ui_consumer_checks_full_ref_old_value_current_lease_and_duplicates() {
    use cell_semantics::SemanticChange;
    fn enabled_change(
        result: &mut cell_project::ProjectSessionEditResult,
    ) -> &mut SemanticChange {
        result
            .changes
            .iter_mut()
            .find_map(|change| match change {
                cell_project::ProjectChange::Semantic { diff, .. } => diff
                    .changes
                    .iter_mut()
                    .find(|change| matches!(change, SemanticChange::NodeEnabledChanged { .. })),
                _ => None,
            })
            .expect("真实 UI visible 命令必须携带 enabled 状态差量")
    }
    let (_temporary, mut controller) = fixture("UiEnabledConsumer");
    let key = controller.ui_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    // 保留旧的可丢弃投影，但不额外保留其 Arc；成功消费需要唯一可变缓存。
    let baseline = controller
        .ui_author
        .snapshot
        .as_ref()
        .unwrap()
        .as_ref()
        .clone();
    let root = baseline.document.as_ref().unwrap().root;
    assert!(baseline.document.as_ref().unwrap().nodes[&root].visible);
    let command = ProjectCommand::ApplySemanticAction {
        asset: key.asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: ui_editor::widget_ref(key.asset, root),
            operation: name("ui.property_set"),
            arguments: BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text("visible".into()),
                ),
                (name("ui.property_value"), SemanticValue::Bool(false)),
            ]),
            expected_revision: Some(baseline.document_revision),
            dry_run: false,
        },
    };
    let accepted = pollster::block_on(source.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command,
        "UI enabled consumer".into(),
        baseline.project_revision,
        baseline.edit_cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert!(accepted.changes.iter().any(|change| matches!(change,
        cell_project::ProjectChange::Semantic { diff, .. }
            if matches!(diff.changes.as_slice(), [SemanticChange::NodeEnabledChanged { before: true, after: false, .. }, SemanticChange::PropertyChanged { property, .. }] if property.as_str() == "ui.visible")
    )));
    let history = source.history_state().unwrap();
    // 每个负例仍对照同一份真正已接受的 current root，不能用伪造作者状态兜底。
    for case in [
        "duplicate",
        "wrong_kind",
        "foreign_owner",
        "unknown_widget",
        "wrong_before",
        "same_value",
        "current_lease",
    ] {
        controller.ui_author.snapshot = Some(Arc::new(baseline.clone()));
        controller.ui_author.property_receipt = None;
        let mut forged = accepted.clone();
        if case == "duplicate" {
            let duplicate = enabled_change(&mut forged).clone();
            let cell_project::ProjectChange::Semantic { diff, .. } = forged
                .changes
                .iter_mut()
                .find(|change| matches!(change, cell_project::ProjectChange::Semantic { .. }))
                .unwrap()
            else {
                unreachable!()
            };
            diff.changes.push(duplicate);
        } else {
            let SemanticChange::NodeEnabledChanged {
                target,
                before,
                after,
            } = enabled_change(&mut forged)
            else {
                unreachable!()
            };
            match case {
                "wrong_kind" => target.kind = name("ui.wrong_kind"),
                "foreign_owner" => {
                    let cell_semantics::SemanticIdentity::DocumentPath { document, .. } =
                        &mut target.identity
                    else {
                        unreachable!()
                    };
                    *document = cell_id::SystemIdGenerator.generate::<AssetId>().into_raw();
                }
                "unknown_widget" => {
                    *target =
                        ui_editor::widget_ref(key.asset, cell_id::SystemIdGenerator.generate())
                }
                "wrong_before" => {
                    *before = false;
                    *after = true;
                }
                "same_value" => *after = *before,
                "current_lease" => {
                    // 让旧缓存恰好匹配伪造 before，必须再由 current lease 拒绝错误 after。
                    *before = false;
                    *after = true;
                    Arc::get_mut(controller.ui_author.snapshot.as_mut().unwrap())
                        .unwrap()
                        .document
                        .as_mut()
                        .unwrap()
                        .nodes
                        .get_mut(&root)
                        .unwrap()
                        .visible = false;
                }
                _ => unreachable!(),
            }
        }
        let old_document = controller
            .ui_author
            .snapshot
            .as_ref()
            .unwrap()
            .document
            .clone();
        assert!(
            !controller
                .project_accepted_ui_fields(key, source.as_ref(), &forged)
                .unwrap(),
            "accepted {case}"
        );
        assert_eq!(
            controller.ui_author.snapshot.as_ref().unwrap().document,
            old_document,
            "partial cache mutation: {case}"
        );
        assert!(controller.ui_author.property_receipt.is_none());
        assert_eq!(source.author_cursor().unwrap(), Some(accepted.to));
        assert_eq!(source.history_state().unwrap(), history);
    }
    controller.ui_author.snapshot = Some(Arc::new(baseline.clone()));
    assert!(
        controller
            .project_accepted_ui_fields(key, source.as_ref(), &accepted)
            .unwrap()
    );
    let projected = controller.ui_author.snapshot.as_ref().unwrap();
    assert!(!projected.document.as_ref().unwrap().nodes[&root].visible);
    assert_eq!(projected.edit_cursor, Some(accepted.to));
    let receipt = controller.ui_author.property_receipt.as_ref().unwrap();
    assert_eq!(receipt.before_cursor, accepted.from);
    assert_eq!(receipt.after_cursor, accepted.to);
    assert_eq!(receipt.nodes.len(), 1);
    assert_eq!(receipt.nodes[0].before.id, root);
    assert!(receipt.nodes[0].before.visible);
    assert!(!receipt.nodes[0].after.visible);
    let lease = controller.ui_author.root_lease.as_ref().unwrap();
    assert_eq!(lease.cursor(), accepted.to);
    assert_eq!(lease.author_revision(), projected.document_revision);
    assert_eq!(source.history_state().unwrap(), history);
}
