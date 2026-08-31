use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ActivityBar, Workbench, WorkbenchStylePatch, register_declarative_factories};
use eui_winit::{EuiApplication, FrameOutput, PlatformCapabilities, WindowChromeHitTest};
use math::Vec2;

pub const APPLICATION_NAME: &str = "Cell Blueprint Workbench";
const LAYOUT_XML: &str = include_str!("../ui/cell_blueprint_workbench.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/cell_blueprint_workbench.eui.css");

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy)]
struct BlueprintWorkbenchIds {
    workbench: WidgetId,
    activity_bar: WidgetId,
    primary_side_bar: WidgetId,
    secondary_side_bar: WidgetId,
    panel: WidgetId,
}

pub struct CellBlueprintWorkbench {
    declarative: DeclarativeUi,
    ids: BlueprintWorkbenchIds,
    platform: PlatformCapabilities,
}

impl CellBlueprintWorkbench {
    pub fn new() -> Self {
        let platform = PlatformCapabilities::current();
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register Blueprint Workbench factories");
        let theme = ThemeDefinition::dark()
            .resolve()
            .expect("Cell Blueprint Workbench theme must remain valid");
        let declarative = DeclarativeUi::new_with_theme(
            LAYOUT_XML,
            LAYOUT_CSS,
            &factories,
            BTreeMap::from([
                (
                    "blueprint.workspace-caption".into(),
                    UiValue::Text("Blueprint 编辑器".into()),
                ),
                (
                    "blueprint.project-empty".into(),
                    UiValue::Text("暂无打开的项目".into()),
                ),
                (
                    "blueprint.properties-empty".into(),
                    UiValue::Text("请选择一个对象".into()),
                ),
            ]),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Cell Blueprint Workbench layout");
        let ids = BlueprintWorkbenchIds::from_output(declarative.output())
            .expect("Cell Blueprint Workbench layout is missing required ids");
        let mut app = Self {
            declarative,
            ids,
            platform,
        };
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "Blueprint 编辑器".into();
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
        });
        app
    }

    fn with_workbench_mut(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.workbench, |widget| {
                let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() else {
                    return false;
                };
                apply(workbench);
                true
            })
            .unwrap_or(false)
    }

    fn reset_global_activity(&mut self) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.activity_bar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .is_some_and(|activity| activity.set_active_key(Some("project")))
            })
            .unwrap_or(false)
    }

    fn title_bar_drag_region(&self, position: Vec2) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.is_title_bar_drag_region(position))
            })
            .unwrap_or(false)
    }
}

impl Default for CellBlueprintWorkbench {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for CellBlueprintWorkbench {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame);
        for action in &frame.actions {
            if action.source == self.ids.activity_bar
                && action.kind == UiActionKind::SelectionChanged
                && matches!(
                    &action.value,
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(value)),
                        ..
                    } if value == "user" || value == "settings"
                )
            {
                changed |= self.reset_global_activity();
            }
        }
        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        if self.platform.supports_title_bar_overlay() && self.title_bar_drag_region(position) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }
}

impl BlueprintWorkbenchIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellBlueprintWorkbench".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("empty-panel")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_components::{ActivityGroup, SideBarHost};

    #[test]
    fn blueprint_layout_owns_the_requested_workbench_structure() {
        let app = CellBlueprintWorkbench::new();
        let scene = app.declarative.runtime().scene();
        let activity = scene
            .with_widget(app.ids.activity_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .items()
                    .iter()
                    .map(|item| (item.key.clone(), item.group))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            activity,
            vec![
                ("project".into(), ActivityGroup::Primary),
                ("user".into(), ActivityGroup::Global),
                ("settings".into(), ActivityGroup::Global),
            ]
        );
        let primary = scene
            .with_widget(app.ids.primary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let secondary = scene
            .with_widget(app.ids.secondary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(primary, vec!["project".to_owned()]);
        assert_eq!(secondary, vec!["properties".to_owned()]);
        assert!(
            scene
                .with_widget(app.ids.panel, |widget| {
                    widget.as_any().downcast_ref::<SideBarHost>().is_none()
                })
                .unwrap()
        );
    }

    #[test]
    fn blueprint_layout_renders_a_visible_first_frame() {
        let mut app = CellBlueprintWorkbench::new();
        let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }
}
