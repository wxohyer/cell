//! 宿主层回归测试：验证蓝图 Timeline 曲线编辑器在瞬态重读、动态引脚轨道编辑、
//! 撤销/重做、保存以及删除节点或切换文档时的存活与关闭行为。

use super::*;
use crate::blueprint_actions::BlueprintPresentationState;
use blueprint_editor::{TimelineDefinition, TimelineTrack};
use eui_components::SideBarHost;

fn has_timeline_page(app: &CellEditor) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.panel, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            host.pages()
                .iter()
                .any(|page| page.key == "blueprint-timeline")
        })
        .unwrap_or(false)
}

#[test]
fn timeline_dock_survives_transient_invalid_dynamic_pin_edits_undo_and_save() {
    let (_temporary, mut app, _) = published_fixture();
    let timeline = create_node(&mut app, NodeTemplate::Timeline);
    let context = app.project_controller.blueprint_edit_context().unwrap();

    app.open_blueprint_timeline(context, timeline);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert!(has_timeline_page(&app), "打开 Timeline 后底部页签应已挂载");

    // 1. 模拟瞬态 BlueprintPresentationState::Invalid（例如动态引脚重读、Busy 或出错瞬间）
    app.blueprint_views
        .set_presentation_state(BlueprintPresentationState::Invalid, false, false);
    assert!(
        app.blueprint_views
            .timeline_node_snapshot(context.view_key(), timeline)
            .is_none()
    );
    app.sync_blueprint_timeline();
    assert!(
        has_timeline_page(&app),
        "同一张蓝图瞬态 Invalid 时曲线编辑器不应被关闭"
    );

    // 恢复正常帧刷新后应保持打开并重新同步
    settle(&mut app, None);
    assert!(has_timeline_page(&app));

    // 2. 通过真实宿主路径添加 Vector 轨道（会新增动态引脚并触发 reload_accepted_blueprint_owner）
    let mut def = TimelineDefinition::default();
    let (id, name) = def.next_track_identity("VectorTrack");
    def.tracks
        .push(TimelineTrack::new_vector(id, name, def.length));
    property(
        &mut app,
        timeline,
        "blueprint.timeline",
        SemanticValue::Text(def.encode()),
    );
    assert!(
        has_timeline_page(&app),
        "添加动态引脚轨道后曲线编辑器不应退出"
    );

    // 3. 撤销 / 重做 / 保存期间曲线编辑器应保持打开
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert!(has_timeline_page(&app), "撤销后曲线编辑器不应退出");

    app.handle_blueprint_command("blueprint-redo");
    settle(&mut app, None);
    assert!(has_timeline_page(&app), "重做后曲线编辑器不应退出");

    app.handle_blueprint_command("blueprint-save");
    settle(&mut app, None);
    assert!(has_timeline_page(&app), "保存后曲线编辑器不应退出");
}

#[test]
fn timeline_dock_closes_when_target_node_deleted_or_document_switched() {
    let (_temporary, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, first);

    let timeline = create_node(&mut app, NodeTemplate::Timeline);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.open_blueprint_timeline(context, timeline);
    settle(&mut app, None);
    assert!(has_timeline_page(&app));

    // 删除目标 Timeline 节点后应自动关闭曲线编辑器
    edit(&mut app, BlueprintEditKind::Delete { node: timeline });
    assert!(
        !has_timeline_page(&app),
        "目标 Timeline 节点被删除后曲线编辑器应自动关闭"
    );

    // 重新创建 Timeline 节点并打开曲线编辑器，切换至另一份蓝图文档后应自动关闭
    let timeline2 = create_node(&mut app, NodeTemplate::Timeline);
    let context2 = app.project_controller.blueprint_edit_context().unwrap();
    app.open_blueprint_timeline(context2, timeline2);
    settle(&mut app, None);
    assert!(has_timeline_page(&app));

    open(&mut app, second);
    assert!(
        !has_timeline_page(&app),
        "切换到其他蓝图文档后曲线编辑器应自动关闭"
    );
}
