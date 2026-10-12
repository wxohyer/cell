use super::*;
#[test]
fn hdr_import_menu_and_picker_cancel_do_not_mutate_project() {
    let (_dir, controller) =
        crate::project_controller::tests::controller_fixture("HdrPickerCancel");
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.apply_project_outcome(crate::scene_ui::status("项目就绪"));
    assert_eq!(
        CellEditorCommand::ImportHdrTexture.title(),
        "导入 HDR 纹理…"
    );
    assert!(crate::command::FILE_COMMANDS.contains(&CellEditorCommand::ImportHdrTexture));
    app.hdr_texture_picker.complete_cancel_for_test();
    let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
    assert_eq!(session.history_state().unwrap(), before);
    assert!(session.current_catalog().unwrap().assets.is_empty());
    assert!(!app.hdr_texture_picker.is_pending());
}
