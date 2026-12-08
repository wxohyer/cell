//! UI 资源编辑面板的反馈状态、元数据解码与槽位布局单元测试。

use super::*;
#[test]
fn busy_selection_feedback_keeps_identity_and_permission_denials_retired() {
    let busy = Err(cell_project::ProjectSessionPortError::new(
        cell_project::ProjectSessionErrorCode::Busy,
        "qualification",
        "temporarily unavailable",
    ));
    assert_eq!(
        resource_selection_unavailable(Some(&busy)),
        "来源暂时忙，请稍后重试本次选择"
    );
    for code in [
        cell_project::ProjectSessionErrorCode::PermissionDenied,
        cell_project::ProjectSessionErrorCode::RevisionConflict,
        cell_project::ProjectSessionErrorCode::InvalidTarget,
    ] {
        let rejected = Err(cell_project::ProjectSessionPortError::new(
            code,
            "qualification",
            "source is not eligible",
        ));
        assert_eq!(
            resource_selection_unavailable(Some(&rejected)),
            "表单来源已退休，请刷新"
        );
    }
    assert_eq!(
        resource_selection_unavailable(Some(&Ok(false))),
        "表单来源已退休，请刷新"
    );
    assert_eq!(
        resource_selection_unavailable(None),
        "表单来源已退休，请刷新"
    );
}
#[test]
fn metadata_decoder_rejects_duplicate_keys_and_nonfinite_values() {
    let pair = |v| SemanticValue::List(vec![SemanticValue::Text("name".into()), v]);
    assert!(
        query_json(
            &SemanticValue::List(vec![
                pair(SemanticValue::Text("a".into())),
                pair(SemanticValue::Text("b".into()))
            ]),
            0,
            &mut 0
        )
        .is_err()
    );
    assert!(query_json(&SemanticValue::Number(f64::NAN), 0, &mut 0).is_err());
}
#[test]
fn slot_form_uses_actual_layout_and_rejects_invalid_geometry() {
    assert!(matches!(
        public_slot_layout(UiSlotLayout::Content, "x", "x", 0, "NaN").unwrap(),
        StoredSlot::Content {}
    ));
    assert!(public_slot_layout(UiSlotLayout::Grid, "-1", "0", 0, "160").is_err());
    assert!(public_slot_layout(UiSlotLayout::Dock, "0", "0", 0, "NaN").is_err());
    assert!(matches!(
        public_slot_layout(UiSlotLayout::Dock, "0", "0", 4, "NaN").unwrap(),
        StoredSlot::Dock {
            region: StoredDockRegion::Center,
            size: StoredDockSize::Pixels(0.),
            ..
        }
    ));
}
