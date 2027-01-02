//! Fluids Studio — 基于 EUI Workbench 的流体模拟与可视化工作台。

use std::collections::BTreeMap;

use eui::{
    AutoComplete, AutoCompleteOption, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{
    ImageViewport, Workbench, WorkbenchPanelPosition, WorkbenchRegion, WorkbenchSide,
    WorkbenchStylePatch,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, PlatformCapabilities,
    WindowChromeHitTest, WindowSpec,
};
use math::{Rect, Vec2};

const STUDIO_XML: &str = include_str!("../ui/studio.eui.xml");
const STUDIO_CSS: &str = include_str!("../ui/studio.eui.css");

fn main() -> anyhow::Result<()> {
    let mut spec = WindowSpec::new("Cell · Fluids Studio", (1360, 840)).with_min_size(960, 600);
    if PlatformCapabilities::current().supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    eui_winit::run_app::<FluidsStudio>(spec)
}

struct FluidsStudio {
    ui: DeclarativeUi,
    workbench: WidgetId,
    command_input: WidgetId,
    view_grid: WidgetId,
    panel_tabs: WidgetId,
    viewport: WidgetId,
    platform: PlatformCapabilities,
}

impl FluidsStudio {
    fn with_workbench(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        let mut changed = false;
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.workbench, |widget| {
                if let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() {
                    apply(workbench);
                    changed = true;
                }
            });
        changed
    }

    fn set_status(&mut self, left: impl Into<String>) {
        let text = left.into();
        self.with_workbench(|workbench| {
            workbench.chrome_mut().status_left = text;
        });
    }

    fn configure_workbench(&mut self) {
        let leading_inset = self.platform.title_bar_leading_inset();
        self.with_workbench(|workbench| {
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(leading_inset),
                ..WorkbenchStylePatch::default()
            });
            let chrome = workbench.chrome_mut();
            chrome.application_name = "Fluids Studio".into();
            chrome.command_center_text = "Fluids Studio · 搜索或执行命令".into();
            chrome.status_left = "就绪 · Workbench".into();
            chrome.status_right = "3D Viewport · Idle".into();
        });

        let options = layout_command_groups()
            .into_iter()
            .flat_map(|group| {
                group.items.into_iter().map(move |item| {
                    AutoCompleteOption::new(format!("command:{}", item.command), item.title)
                        .with_secondary(group.title.clone())
                })
            })
            .collect::<Vec<_>>();
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.command_input, |widget| {
                if let Some(search) = widget.as_any_mut().downcast_mut::<AutoComplete>() {
                    search.set_options(options);
                }
            });
    }

    fn execute(&mut self, command: &str) -> bool {
        let mut status = None;
        let changed = self.with_workbench(|workbench| match command {
            "toggle-primary" => {
                workbench.toggle_primary_side_bar();
                status = Some("已切换主侧栏".to_owned());
            }
            "toggle-secondary" => {
                workbench.toggle_secondary_side_bar();
                status = Some("已切换辅助侧栏".to_owned());
            }
            "toggle-panel" => {
                workbench.toggle_panel();
                status = Some("已切换底部面板".to_owned());
            }
            "toggle-activity" => {
                let visible = !workbench.layout_state().activity_bar_visible;
                workbench.set_region_visible(WorkbenchRegion::ActivityBar, visible);
                status = Some("已切换活动栏".to_owned());
            }
            "move-primary" => {
                let side = match workbench.layout_state().primary_side {
                    WorkbenchSide::Left => WorkbenchSide::Right,
                    WorkbenchSide::Right => WorkbenchSide::Left,
                };
                workbench.set_primary_side(side);
                status = Some(format!("主侧栏已移动到 {side:?}"));
            }
            "panel-bottom" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Bottom);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至底部".to_owned());
            }
            "panel-left" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Left);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至左侧".to_owned());
            }
            "panel-right" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Right);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至右侧".to_owned());
            }
            "maximize-panel" => {
                let maximized = !workbench.layout_state().panel_maximized;
                workbench.set_panel_maximized(maximized);
                status = Some(if maximized {
                    "面板已最大化".to_owned()
                } else {
                    "面板已还原".to_owned()
                });
            }
            "reset-layout" => {
                workbench.reset_layout();
                status = Some("工作台布局已重置".to_owned());
            }
            _ => {}
        });
        if let Some(status) = status {
            self.set_status(status);
        }
        changed
    }
}

impl EuiApplication for FluidsStudio {
    fn init() -> Self {
        let platform = PlatformCapabilities::current();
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
        let view_model = BTreeMap::from([("studio.command".into(), UiValue::Text(String::new()))]);
        let ui = DeclarativeUi::with_shared_resources_and_theme(
            STUDIO_XML,
            STUDIO_CSS,
            &factories,
            view_model,
            ThemeDefinition::dark().resolve().expect("解析深色主题"),
            resources,
        )
        .expect("创建 Fluids Studio Workbench");
        let id = |name: &str| ui.output().id(name).expect("Fluids Studio 控件");
        let mut studio = Self {
            workbench: id("workbench"),
            command_input: id("studio-command"),
            view_grid: id("view-grid"),
            panel_tabs: id("panel-tabs"),
            viewport: id("viewport"),
            ui,
            platform,
        };
        let viewport = studio.viewport;
        studio
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(viewport, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ImageViewport>()
                    .expect("流体视口")
                    .set_emit_gestures(true);
            });
        let _ = (studio.view_grid, studio.panel_tabs);
        studio.configure_workbench();
        studio
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            layout_command_groups()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute(command)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        for action in &frame.actions {
            if action.source == self.command_input {
                match (&action.kind, &action.value) {
                    (UiActionKind::Submitted, UiActionValue::Text(value)) => {
                        if let Some(command) = value.strip_prefix("command:") {
                            changed |= self.execute(command);
                        }
                    }
                    (
                        UiActionKind::SelectionChanged,
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::Text(value)),
                            ..
                        },
                    ) => {
                        if let Some(command) = value.strip_prefix("command:") {
                            changed |= self.execute(command);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mesh_changed = changed || frame.mesh_changed;
        let (mesh, overlay_mesh) = if changed {
            self.ui.apply_bindings();
            self.ui.runtime_mut().render_split(size)
        } else {
            (frame.mesh, frame.overlay_mesh)
        };
        FrameOutput::with_overlay(mesh, overlay_mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, window_size: Vec2) -> WindowChromeHitTest {
        if !self.platform.supports_title_bar_overlay() {
            return WindowChromeHitTest::Client;
        }
        if self
            .window_chrome_interactive_regions(window_size)
            .into_iter()
            .any(|bounds| {
                position.x >= bounds.min.x
                    && position.x <= bounds.max.x
                    && position.y >= bounds.min.y
                    && position.y <= bounds.max.y
            })
        {
            return WindowChromeHitTest::InteractiveTitleBar;
        }
        self.ui
            .runtime()
            .scene()
            .with_widget(self.workbench, |widget| {
                let Some(workbench) = widget.as_any().downcast_ref::<Workbench>() else {
                    return WindowChromeHitTest::Client;
                };
                if workbench.is_title_bar_drag_region(position) {
                    WindowChromeHitTest::DragRegion
                } else {
                    WindowChromeHitTest::Client
                }
            })
            .unwrap_or(WindowChromeHitTest::Client)
    }

    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<Rect> {
        if !self.platform.supports_title_bar_overlay() {
            return Vec::new();
        }
        let scene = self.ui.runtime().scene();
        scene
            .with_widget(self.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .map(|workbench| {
                        workbench
                            .title_bar_interactive_regions_with_overlays(scene.overlay_manager())
                    })
            })
            .flatten()
            .unwrap_or_default()
    }
}

fn layout_command_groups() -> Vec<NativeMenuGroup> {
    vec![
        NativeMenuGroup::new(
            "Side Bars",
            [
                NativeMenuItem::new("toggle-primary", "Toggle Primary Side Bar"),
                NativeMenuItem::new("toggle-secondary", "Toggle Secondary Side Bar"),
                NativeMenuItem::new("move-primary", "Move Primary Side Bar"),
                NativeMenuItem::new("toggle-activity", "Toggle Activity Bar"),
            ],
        ),
        NativeMenuGroup::new(
            "Panel",
            [
                NativeMenuItem::new("toggle-panel", "Toggle Panel"),
                NativeMenuItem::new("panel-bottom", "Move Panel to Bottom"),
                NativeMenuItem::new("panel-left", "Move Panel to Left"),
                NativeMenuItem::new("panel-right", "Move Panel to Right"),
                NativeMenuItem::new("maximize-panel", "Maximize Panel"),
                NativeMenuItem::new("reset-layout", "Reset Workbench Layout"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::UiInputFrame;
    use eui_components::{SideBarHost, WorkbenchViewGrid};

    #[test]
    fn builds_full_workbench_topology_and_executes_layout_commands() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        let scene = studio.runtime().scene();
        assert!(
            scene
                .with_widget(studio.workbench, |w| w.as_any().is::<Workbench>())
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(studio.view_grid, |w| w.as_any().is::<WorkbenchViewGrid>())
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(studio.panel_tabs, |w| w.as_any().is::<SideBarHost>())
                .unwrap_or(false)
        );

        let bounds = scene
            .with_widget(studio.workbench, |w| w.bounds())
            .expect("工作台边界");
        assert_eq!(bounds.size(), size);
        let viewport_bounds = scene
            .with_widget(studio.viewport, |w| w.bounds())
            .expect("视口边界");
        assert!(viewport_bounds.size().x >= 360.0);
        assert!(viewport_bounds.size().y >= 200.0);

        assert!(studio.execute("toggle-primary"));
        assert!(studio.execute("toggle-secondary"));
        assert!(studio.execute("toggle-panel"));
        let snapshot = studio
            .runtime()
            .scene()
            .with_widget(studio.workbench, |w| {
                w.as_any().downcast_ref::<Workbench>().unwrap().snapshot()
            })
            .unwrap();
        assert!(!snapshot.primary_side_bar_visible);
        assert!(!snapshot.secondary_side_bar_visible);
        assert!(!snapshot.panel_visible);

        assert!(studio.execute("reset-layout"));
        let reset = studio
            .runtime()
            .scene()
            .with_widget(studio.workbench, |w| {
                w.as_any().downcast_ref::<Workbench>().unwrap().snapshot()
            })
            .unwrap();
        assert!(reset.primary_side_bar_visible);
        assert!(reset.secondary_side_bar_visible);
        assert!(reset.panel_visible);
    }
}
