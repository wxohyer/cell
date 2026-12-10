//! UI 作者视图（`author_view`）的单元测试套件。

use super::*;
use eui::BoundedSemanticsWidget;
use eui::{UiInput, UiKey};

mod canvas_interactions;
mod canvas_viewport;
mod hierarchy_and_preview;
mod inline_edit_and_reorder;
mod inspector_and_palette;
mod layout_and_slots;

fn text_preview_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
    let (views, mut scene, node) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    doc.nodes.get_mut(&node).unwrap().text = "original".into();
    views.set_document(Some(Arc::new(doc)), 9);
    views.state.borrow_mut().mode = UiAuthorMode::Preview;
    // 独立夹具显式模拟 Host 激活状态观察。
    views.set_preview_host_window_focused(scene.is_window_focused());
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), true, false),
    );
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), false, true),
    );
    (views, scene, node)
}
fn preview_text(views: &UiAuthorViews, node: UiNodeId) -> String {
    let s = views.state.borrow();
    let preview = s.preview.as_ref().unwrap();
    let widget = preview.geometry().unwrap().nodes[&node].widget;
    preview
        .scene()
        .with_widget(widget, |w| {
            w.as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}

fn preview_command(
    views: &UiAuthorViews,
    scene: &mut eui::UiScene,
    command: eui::UiCommand,
) -> eui::UiFrame {
    let mut frame = scene.update_with_event(
        Vec2::new(600., 400.),
        eui::UiInput::default(),
        UiEventKind::Command(eui::UiCommandEvent {
            command,
            text: None,
        }),
    );
    views.merge_platform_frame(&mut frame);
    frame
}

fn canvas_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
    use ui_editor::layout_document::{ChildLink, UiLayoutNode};
    let views = UiAuthorViews::new();
    {
        let mut state = views.state.borrow_mut();
        state.canvas.size_mode = UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        };
        state.canvas.pan = Vec2::new(24., 24.);
    }
    let mut doc = LayoutDocument::new("测试", UiLayoutNode::new("AnchorPanel"));
    let button = UiLayoutNode::new("Button");
    let id = button.id;
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: id,
            slot: StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(100.),
                    height: StoredLength::Pixels(40.),
                    ..Default::default()
                },
                x: StoredAnchorAxis::default(),
                y: StoredAnchorAxis::default(),
                pivot: [0., 0.],
            },
        });
    doc.nodes.insert(id, button);
    views.set_document(Some(Arc::new(doc)), 7);
    assert!(
        views.state.borrow().error.is_none(),
        "{:?}",
        views.state.borrow().error
    );
    let scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    (views, scene, id)
}


fn pointer(position: Vec2, down: bool, up: bool) -> eui::UiInput {
    eui::UiInput {
        pointer: Some(eui::PointerState {
            position,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        ..Default::default()
    }
}

fn inspector_lease(views: &UiAuthorViews) -> UiInspectorLease {
    let snapshot = views.inspector_snapshot().unwrap();
    UiInspectorLease {
        revision: snapshot.revision,
        selected: snapshot.selected,
        selected_nodes: snapshot.selected_nodes,
        geometry: snapshot.geometry,
    }
}

