//! 火焰工作台组合预设、场景层级、属性投影和营火预览宿主。

mod inspector;

use std::collections::BTreeMap;

use inspector::{FireInspector, Selection};

use cell_fire_lab::{FireLab, library::options::ReconstructionFilter};
use eui::{
    DeclarativeUi, FontAtlas, ThemeDefinition, TreeView, UiAction, UiActionKind, UiActionValue,
    UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{Workbench, WorkbenchStylePatch};
use eui_winit::{
    EuiApplication, FrameOutput, FramePolicy, GpuRequirements, HostFrameStats,
    PlatformCapabilities, UiGpuFrame, WindowChromeHitTest, WindowSpec,
};
use math::{Rect, Vec2};

fn main() -> anyhow::Result<()> {
    let mut spec = WindowSpec::new("Cell · 火焰编辑器", (1320, 800)).with_min_size(980, 560);
    if PlatformCapabilities::current().supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    eui_winit::run_app::<FireEditor>(spec)
}

struct FireEditor {
    lab: FireLab,
    workbench: WidgetId,
    toggle_left: WidgetId,
    toggle_right: WidgetId,
    presets: WidgetId,
    reload: WidgetId,
    hierarchy: WidgetId,
    inspector: FireInspector,
    selection: Selection,
}

impl FireEditor {
    fn open_campfire(&mut self) {
        // 保留试炼的网格预算，使用原营火的火焰曲线参数和预览采样上限。
        let (_, mut options, _, _, _) = self.lab.campfire_settings();
        options.flame.lifespan = 0.65;
        options.flame.heat_rate = 3.0;
        options.flame.smoke_rate = 1.2;
        options.flame.expansion_rate = 0.30;
        options.flame.brightness = 0.90;
        options.rendering.filter = ReconstructionFilter::Quadratic;
        options.rendering.ray_steps = 128;
        self.lab.reload_campfire(options).expect("营火预设参数有效");
        self.inspector.reset(&mut self.lab);
    }

    // 使用工作台的布局结果区分原生拖动区和 EUI 控件。
    fn title_bar_geometry(&self) -> Option<(Rect, Vec<Rect>)> {
        if !PlatformCapabilities::current().supports_title_bar_overlay() {
            return None;
        }
        let scene = self.runtime().scene();
        scene.with_widget(self.workbench, |widget| {
            let workbench = widget
                .as_any()
                .downcast_ref::<Workbench>()
                .expect("火焰工作台");
            let chrome = workbench.title_bar_custom_chrome_bounds();
            // 保留原生窗口按钮的命中区，独立于左侧栏按钮的布局留白。
            let chrome = Rect::from_min_max(
                Vec2::new(chrome.min.x.max(70.0).min(chrome.max.x), chrome.min.y),
                chrome.max,
            );
            (
                chrome,
                workbench.title_bar_interactive_regions_with_overlays(scene.overlay_manager()),
            )
        })
    }

    fn toggle_sidebar(&mut self, action: &UiAction) -> bool {
        if action.kind != UiActionKind::Activated
            || (action.source != self.toggle_left && action.source != self.toggle_right)
        {
            return false;
        }
        let id = self.workbench;
        let left = action.source == self.toggle_left;
        let scene = self.runtime_mut().scene_mut();
        let expanded = scene.with_widget_mut_preserving_structure(id, |widget| {
            let workbench = widget
                .as_any_mut()
                .downcast_mut::<Workbench>()
                .expect("火焰工作台");
            if left {
                workbench.toggle_primary_side_bar();
                workbench.snapshot().primary_side_bar_visible
            } else {
                workbench.toggle_secondary_side_bar();
                workbench.snapshot().secondary_side_bar_visible
            }
        });
        let Some(expanded) = expanded else {
            return false;
        };
        let icon = match (left, expanded) {
            (true, true) => "cell/navigation/sidebar-left",
            (true, false) => "cell/navigation/sidebar-left-closed",
            (false, true) => "cell/navigation/sidebar-right",
            (false, false) => "cell/navigation/sidebar-right-closed",
        };
        scene.with_widget_mut_preserving_structure(action.source, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Button>()
                .expect("侧栏按钮")
                .set_icon_ref(Some(eui::IconRef::parse(icon).expect("侧栏图标")));
        });
        true
    }

    fn route(&mut self, action: &UiAction) {
        self.inspector.apply_preview_edit(&mut self.lab, action);
        if action.kind == UiActionKind::Activated
            && (action.source == self.reload || action.source == self.presets)
        {
            self.open_campfire();
        }
        if action.source == self.hierarchy
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            && let Some(selection) = Selection::from_key(key)
        {
            self.selection = selection;
        }
    }
}

impl EuiApplication for FireEditor {
    fn gpu_requirements() -> GpuRequirements {
        FireLab::gpu_requirements()
    }

    fn optional_gpu_features() -> wgpu::Features {
        FireLab::optional_gpu_features()
    }

    fn init() -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).expect("注册编辑器组件");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("读取 Cell 图标包"))
            .expect("注册 Cell 图标包");
        let resources = eui::DeclarativeUiResources::new(
            FontAtlas::default_shared(),
            eui::image::UiTextureAtlas::default_shared(),
        )
        .with_icons(eui::IconResourceContext::shared(icons));
        let ui = DeclarativeUi::with_shared_resources_and_theme(
            include_str!("../ui/editor.eui.xml"),
            eui_components::inspector_styles!(include_str!("../ui/editor.eui.css")),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("解析深色主题"),
            resources,
        )
        .expect("创建火焰工作台");
        let id = |name: &str| ui.output().id(name).expect("火焰工作台控件");
        let mut editor = Self {
            workbench: id("workbench"),
            toggle_left: id("toggle-left"),
            toggle_right: id("toggle-right"),
            presets: id("presets"),
            reload: id("reload-preset"),
            hierarchy: id("hierarchy"),
            inspector: FireInspector::new(id),
            lab: FireLab::with_ui(ui, [700, 500]),
            selection: Selection::Simulation,
        };
        editor
            .runtime_mut()
            .scene_mut()
            .set_surface_cache_enabled(true);
        if cfg!(target_os = "macos") {
            let id = editor.workbench;
            editor
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Workbench>()
                        .expect("火焰工作台")
                        .apply_style_patch(WorkbenchStylePatch {
                            // 系统按钮中心横向间隔 23 点，侧栏按钮沿用同一节距。
                            title_bar_leading_inset: Some(59.0),
                            title_bar_height: Some(32.0),
                            ..Default::default()
                        });
                });
        }
        let hierarchy = editor.hierarchy;
        editor
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(hierarchy, |widget| {
                let tree = widget
                    .as_any_mut()
                    .downcast_mut::<TreeView>()
                    .expect("层级树");
                tree.set_selected_keys(&["simulation".into()], Some("simulation"));
            });
        editor.open_campfire();
        editor.inspector.project(&mut editor.lab, editor.selection);
        editor
    }

    fn runtime(&self) -> &UiRuntime {
        self.lab.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.lab.runtime_mut()
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        self.lab.update(input, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut layout_changed = false;
        for action in &frame.actions {
            layout_changed |= self.toggle_sidebar(action);
            self.route(action);
        }
        let inspect = frame.actions.iter().any(|action| {
            action.source == self.hierarchy
                || action.source == self.reload
                || action.source == self.presets
                || matches!(
                    action.kind,
                    UiActionKind::Activated
                        | UiActionKind::ValueChanged
                        | UiActionKind::EditConfirmed
                )
        });
        let output = self.lab.process_frame(frame, size);
        if (inspect && self.inspector.project(&mut self.lab, self.selection)) || layout_changed {
            FrameOutput::new(self.runtime_mut().render(size), true)
        } else {
            output
        }
    }

    fn window_chrome_hit_test(&self, position: Vec2, _: Vec2) -> WindowChromeHitTest {
        let Some((chrome, interactive)) = self.title_bar_geometry() else {
            return WindowChromeHitTest::Client;
        };
        let contains = |rect: Rect| {
            position.x >= rect.min.x
                && position.x <= rect.max.x
                && position.y >= rect.min.y
                && position.y <= rect.max.y
        };
        if interactive.into_iter().any(contains) {
            WindowChromeHitTest::InteractiveTitleBar
        } else if chrome.width() > 0.0 && chrome.height() > 0.0 && contains(chrome) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }

    fn window_chrome_interactive_regions(&self, _: Vec2) -> Vec<Rect> {
        self.title_bar_geometry()
            .map(|(_, regions)| regions)
            .unwrap_or_default()
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        self.lab.encode_gpu_frame(frame);
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        self.lab.observe_host_frame(stats);
    }

    fn frame_policy(&self) -> FramePolicy {
        self.lab.frame_policy()
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.lab.needs_continuous_redraw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Label;
    use eui_components::{ImageViewport, Workbench};

    #[test]
    fn workbench_layout_and_hierarchy_use_the_campfire() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let frame = editor.update(&UiInputFrame::default(), size);
        editor.process_frame(frame, size);
        assert_eq!(editor.runtime().scene().surface_plans().len(), 2);
        let root = editor.runtime().scene().root();
        assert!(contains(root, &|widget| {
            widget.as_any().is::<Workbench>()
                && contains(widget, &|child| {
                    child.as_any().is::<ImageViewport>() && child.bounds().size().x >= 440.0
                })
        }));
        let tree_height = editor
            .runtime()
            .scene()
            .with_widget(editor.hierarchy, |widget| widget.bounds().size().y);
        assert!(
            tree_height.is_some_and(|height| height >= 120.0),
            "层级树高度：{tree_height:?}"
        );
        let action = UiAction::new(editor.hierarchy, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 2,
                key: Some(UiSelectionKey::Text("emitter".into())),
            },
        );
        editor.route(&action);
        assert!(editor.inspector.project(&mut editor.lab, editor.selection));
        let title = editor
            .runtime()
            .scene()
            .with_widget(editor.inspector.title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            });
        assert_eq!(title.as_deref(), Some("营火发射器"));
    }

    #[test]
    fn wind_preview_changes_only_after_field_confirmation() {
        let mut editor = FireEditor::init();
        let wind = editor.inspector.wind;
        let initial = editor.lab.campfire_settings().4;
        let action = |kind| UiAction::new(wind, kind).with_value(UiActionValue::Number(-0.5));
        editor.route(&action(UiActionKind::ValueChanged));
        editor.route(&action(UiActionKind::EditCancelled));
        assert_eq!(editor.lab.campfire_settings().4, initial);
        editor.route(&action(UiActionKind::EditConfirmed));
        assert_eq!(editor.lab.campfire_settings().4, -0.5);
        editor.open_campfire();
        assert_eq!(editor.lab.campfire_settings().4, initial);
    }

    #[test]
    fn sidebar_buttons_and_window_chrome_use_arranged_bounds() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let frame = editor.update(&UiInputFrame::default(), size);
        editor.process_frame(frame, size);
        for id in [editor.toggle_left, editor.toggle_right] {
            assert!(editor.toggle_sidebar(&UiAction::new(id, UiActionKind::Activated)));
        }
        let scene = editor.runtime().scene();
        let state = scene
            .with_widget(editor.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap();
        assert!(!state.primary_side_bar_visible);
        assert!(!state.secondary_side_bar_visible);
        if PlatformCapabilities::current().supports_title_bar_overlay() {
            let button = scene
                .with_widget(editor.toggle_left, |widget| {
                    let bounds = widget.bounds();
                    (bounds.min + bounds.max) * 0.5
                })
                .unwrap();
            assert_eq!(
                editor.window_chrome_hit_test(button, size),
                WindowChromeHitTest::InteractiveTitleBar
            );
            assert_eq!(
                editor.window_chrome_hit_test(Vec2::new(350.0, 18.0), size),
                WindowChromeHitTest::DragRegion
            );
        }
    }

    fn contains(widget: &dyn eui::Widget, predicate: &dyn Fn(&dyn eui::Widget) -> bool) -> bool {
        if predicate(widget) {
            return true;
        }
        let mut found = false;
        widget.visit_children(&mut |child| found |= contains(child, predicate));
        found
    }
}
