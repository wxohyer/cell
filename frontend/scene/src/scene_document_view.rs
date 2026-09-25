//! Retained Scene document toolbar and anchored view presentation, without author ownership.
use cell_graphics::paint_image::ExternalImageId;
use eui::{Widget, WidgetId, WidgetRef};
use eui_components::ImageViewport;
use math::Vec2;

use crate::scene_display;

#[derive(Clone, Copy, Debug)]
pub struct SceneCanvasIds {
    pub viewport: WidgetId,
    pub tools: WidgetId,
    pub import_button: WidgetId,
    pub write_buttons: [WidgetId; 4],
    pub transform_tools: WidgetId,
    pub navigation: WidgetId,
    pub timeline: WidgetId,
    pub time_label: WidgetId,
    pub playback_speed: WidgetId,
    pub playback_loop: WidgetId,
}

pub struct SceneViewParts {
    pub root: WidgetRef,
    pub image: ExternalImageId,
    pub ids: SceneCanvasIds,
    pub commands: Vec<(WidgetId, &'static str)>,
    pub toolbar: WidgetId,
    pub display_controls: scene_display::DisplayControls,
}

impl SceneViewParts {
    pub fn new() -> Self {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_emit_gestures(true);
        let mut toolbar = eui::WrapBox::new();
        toolbar.set_spacing(Vec2::new(4., 4.));
        toolbar.set_padding(Vec2::new(4., 4.));
        let mut commands = Vec::new();
        for (label, command, icon) in [
            ("导入模型", "scene-import", "cell/resources/model"),
            ("取消导入", "scene-import-cancel", "cell/actions/close"),
            ("创建实体", "scene-create", "cell/actions/add"),
            ("放置 Prefab", "scene-place", "cell/resources/prefab"),
            ("适应场景", "scene-fit", "cell/editor/axis"),
            (
                "Edit Fast",
                "scene-display-fast",
                "cell/navigation/layout-grid",
            ),
            (
                "Edit Preview",
                "scene-display-preview",
                "cell/resources/material",
            ),
            ("刷新", "scene-refresh", "cell/navigation/refresh"),
            ("删除选中", "scene-delete", "cell/actions/trash"),
            ("保存场景", "scene-save", "cell/actions/save"),
            ("片段：无", "scene-next-clip", "cell/actions/step-over"),
            ("播放动画", "scene-play", "cell/actions/play"),
            ("暂停动画", "scene-pause", "cell/actions/pause"),
            ("后一帧", "scene-step", "cell/actions/step-over"),
            ("前一帧", "scene-step-back", "cell/actions/step-over"),
            ("停止", "scene-stop", "cell/actions/stop"),
            ("导入特效", "effect-import", "cell/actions/add"),
            ("升级特效格式", "effect-enable", "cell/navigation/refresh"),
            ("特效绑定", "effect-bindings", "cell/resources/model"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), command));
            toolbar.push(button);
        }
        let mut timeline = eui::Slider::new(0., 1.);
        timeline.style_mut().preferred_size = Vec2::new(180., 28.);
        let timeline_id = timeline.id();
        toolbar.push(timeline);
        let mut time_label = eui::Label::new("0.000 s · 60fps");
        time_label.style_mut().font_size = 11.;
        let time_label_id = time_label.id();
        toolbar.push(time_label);
        let mut speed = eui::Select::from_options(
            [("0.25", "0.25×"), ("0.5", "0.5×"), ("1", "1×"), ("2", "2×")]
                .into_iter()
                .map(|(k, l)| eui::SelectOption::new(k, l))
                .collect(),
        );
        speed.set_value(Some("1"));
        speed.style_mut().size = Vec2::new(72., 28.);
        let playback_speed = speed.id();
        toolbar.push(speed);
        let mut looping = eui::Checkbox::new("循环");
        looping.set_checked(true);
        let playback_loop = looping.id();
        toolbar.push(looping);
        let viewport_id = viewport.id();
        let reset = eui_components::edit_toolbar_button("重置位置", "cell/navigation/refresh");
        commands.push((reset.id(), "scene-tools-reset"));
        toolbar.push(reset);
        let toolbar = eui_components::EditToolbar::new(Box::new(toolbar));
        let toolbar_id = toolbar.id();
        let mut tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("valid scene tools");
        let transform_tools = crate::scene_tools::add_strips(&mut tools, &mut commands);
        let navigation = eui_components::ViewNavigation::new(crate::scene_tools::navigation_model(
            &render::three_d::OrbitCamera::default(),
        ));
        let navigation = tools
            .add_anchored_tool(
                Box::new(navigation),
                crate::scene_tools::fixed_slot(Vec2::splat(104.), true, 14.),
            )
            .expect("valid navigation region");
        let (display_panel, display_controls) = scene_display::DisplayControls::new();
        let mut display_slot = crate::scene_tools::fixed_slot(Vec2::new(296., 28.), true, 132.);
        display_slot.item.size.height = eui::layout::LayoutLength::Auto;
        let mut display_host = eui_components::EditToolbar::new(display_panel);
        display_host.set_width(296.);
        tools
            .add_anchored_tool(Box::new(display_host), display_slot)
            .expect("display settings region");
        let ids = SceneCanvasIds {
            viewport: viewport_id,
            tools: tools.id(),
            import_button: commands[0].0,
            write_buttons: ["scene-create", "scene-place", "scene-delete", "scene-save"].map(
                |name| {
                    commands
                        .iter()
                        .find(|(_, command)| *command == name)
                        .expect("scene write command is registered")
                        .0
                },
            ),
            transform_tools,
            navigation,
            timeline: timeline_id,
            time_label: time_label_id,
            playback_speed,
            playback_loop,
        };
        Self {
            root: Box::new(tools),
            image,
            ids,
            commands,
            toolbar: toolbar_id,
            display_controls,
        }
    }
}

impl Default for SceneViewParts {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scene_document_owns_distinct_tool_ids() {
        let first = SceneViewParts::new();
        let second = SceneViewParts::new();
        assert_ne!(first.root.id(), second.root.id());
        assert_ne!(first.ids.viewport, second.ids.viewport);
        assert_ne!(first.toolbar, second.toolbar);
        assert_eq!(first.commands.len(), 28);
        for id in first.ids.write_buttons {
            assert!(first.commands.iter().any(|(button, _)| *button == id));
            assert!(!second.commands.iter().any(|(button, _)| *button == id));
        }
    }
}
