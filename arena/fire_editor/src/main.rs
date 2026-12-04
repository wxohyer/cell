//! 火焰工作台组合预设、场景层级、属性投影和营火预览宿主。

use std::collections::BTreeMap;

use cell_fire_lab::{FireLab, library::options::ReconstructionFilter};
use eui::{
    DeclarativeUi, FontAtlas, Label, ThemeDefinition, TreeView, UiAction, UiActionKind,
    UiActionValue, UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, WidgetFactoryRegistry,
    WidgetId,
};
use eui_winit::{
    EuiApplication, FrameOutput, FramePolicy, GpuRequirements, HostFrameStats, UiGpuFrame,
    WindowSpec,
};
use math::Vec2;

fn main() -> anyhow::Result<()> {
    eui_winit::run_app::<FireEditor>(
        WindowSpec::new("Cell · 火焰编辑器", (1320, 800)).with_min_size(980, 560),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Simulation,
    Emitters,
    Emitter,
    Forces,
    Wind,
}

impl Selection {
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "simulation" => Self::Simulation,
            "emitters" => Self::Emitters,
            "emitter" => Self::Emitter,
            "forces" => Self::Forces,
            "wind" => Self::Wind,
            _ => return None,
        })
    }
}

struct FireEditor {
    lab: FireLab,
    presets: WidgetId,
    reload: WidgetId,
    hierarchy: WidgetId,
    details: [WidgetId; 5],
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
    }

    fn route(&mut self, action: &UiAction) {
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

    fn project_properties(&mut self) -> bool {
        let (grid, options, emitter, [x, y, z], wind) = self.lab.campfire_settings();
        let (title, rows): (&str, [String; 4]) = match self.selection {
            Selection::Simulation => (
                "模拟",
                [
                    format!("体素大小     {:.2} m", grid.voxel_size),
                    format!("体素预算     {}", options.grid.max_voxels),
                    format!("火焰寿命     {:.2} s", options.flame.lifespan),
                    format!("射线步数     {}", options.rendering.ray_steps),
                ],
            ),
            Selection::Emitter => (
                "营火发射器",
                [
                    format!(
                        "状态     {}",
                        if emitter.active {
                            "正在发射"
                        } else {
                            "已熄火"
                        }
                    ),
                    format!("半径     {:.2} m", emitter.radius),
                    format!("位置     {x:.2} / {y:.2} / {z:.2} m"),
                    format!("热量发射     {:.2}", emitter.emission.heat),
                ],
            ),
            Selection::Wind => (
                "横风",
                [
                    format!("带符号强度     {wind:+.2}"),
                    format!("方向     {}", if wind < 0.0 { "−X" } else { "+X" }),
                    "作用范围     全场".into(),
                    String::new(),
                ],
            ),
            Selection::Emitters => (
                "发射器",
                [
                    "持续发射器     1".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            ),
            Selection::Forces => (
                "力场",
                [
                    "横风     1".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            ),
        };
        let scene = self.lab.runtime_mut().scene_mut();
        let mut changed = false;
        for (id, text) in self
            .details
            .into_iter()
            .zip(std::iter::once(title.to_owned()).chain(rows))
        {
            let same = scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .expect("属性标签")
                    .text()
                    == text
            });
            if same != Some(true) {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Label>()
                        .expect("属性标签")
                        .set_text(text);
                });
                changed = true;
            }
        }
        changed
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
            include_str!("../ui/editor.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("解析深色主题"),
            resources,
        )
        .expect("创建火焰工作台");
        let id = |name| ui.output().id(name).expect("火焰工作台控件");
        let mut editor = Self {
            presets: id("presets"),
            reload: id("reload-preset"),
            hierarchy: id("hierarchy"),
            details: [
                "selection-title",
                "property-1",
                "property-2",
                "property-3",
                "property-4",
            ]
            .map(id),
            lab: FireLab::with_ui(ui, [700, 500]),
            selection: Selection::Simulation,
        };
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
        editor.project_properties();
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
        for action in &frame.actions {
            self.route(action);
        }
        let inspect = frame.actions.iter().any(|action| {
            action.source == self.hierarchy
                || action.source == self.reload
                || action.source == self.presets
                || matches!(
                    action.kind,
                    UiActionKind::Activated | UiActionKind::ValueChanged
                )
        });
        let output = self.lab.process_frame(frame, size);
        if inspect && self.project_properties() {
            FrameOutput::new(self.runtime_mut().render(size), true)
        } else {
            output
        }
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
    use eui_components::{ImageViewport, Workbench};

    #[test]
    fn workbench_layout_and_hierarchy_use_the_campfire() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let frame = editor.update(&UiInputFrame::default(), size);
        editor.process_frame(frame, size);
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
        assert!(editor.project_properties());
        let title = editor
            .runtime()
            .scene()
            .with_widget(editor.details[0], |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            });
        assert_eq!(title.as_deref(), Some("营火发射器"));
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
