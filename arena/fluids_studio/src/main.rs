//! Fluids Studio — 基于 EUI Workbench 与 wgpu 计算管线的统一粒子物理工作台。
//! 完整实现 threejs-particle-fluids 的全部 13 个交互式物理预设与求解器管线。

mod gpu;
mod inspect_tool;
mod presets;
mod render;
mod sim;

use std::collections::BTreeMap;
use std::sync::Arc;

use ::render::core::device_profile::GpuRequirements;
use ::render::ui::external_image::ExternalImageTarget;
use eui::{
    AutoComplete, AutoCompleteOption, Button, DeclarativeUi, Drawer, ExternalImageId, FontAtlas,
    ListView, Message, MessageConfig, MessageKind, SegmentedControl, Select, SharedFontAtlas,
    SharedUiMesh, SizeBox, Slider, Switch, ThemeDefinition, UiActionKind, UiActionValue, UiFrame,
    UiInputFrame, UiRuntime, UiSelectionKey, UiValue, Visibility, Widget, WidgetFactoryRegistry,
    WidgetId, WidgetVisibility,
};
use eui_components::{
    ImageViewport, ImageViewportAction, Workbench, WorkbenchPanelPosition, WorkbenchRegion,
    WorkbenchSide, WorkbenchStylePatch,
};
use eui_winit::{
    EuiApplication, FrameOutput, HostFrameStats, NativeMenuGroup, NativeMenuItem,
    PlatformCapabilities, UiDebugMode, UiGpuFrame, WindowChromeHitTest, WindowSpec,
};
use input::{InputConfig, InputFrame, UiInputEventKind, UiInputKey};
use math::{Rect, Vec2};

use crate::gpu::camera::OrbitCamera;
use crate::gpu::viewport_renderer::{VIEWPORT_FORMAT, ViewportRenderer};
use crate::presets::{ControlValues, PresetId, build_preset, default_values, preset_spec, update_preset_frame};
use crate::sim::simulation::{RenderMode, Simulation};

const STUDIO_XML: &str = include_str!("../ui/studio.eui.xml");
const STUDIO_CSS: &str = include_str!("../ui/studio.eui.css");

fn main() -> anyhow::Result<()> {
    let mut spec = WindowSpec::new("Cell · Fluids Studio", (1360, 840)).with_min_size(960, 600);
    if PlatformCapabilities::current().supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    eui_winit::run_app::<FluidsStudio>(spec)
}

#[derive(Clone, Copy, Debug)]
struct PendingImpulse {
    mode: u32,
    origin: [f32; 3],
    radius: f32,
    dir: [f32; 3],
    strength: f32,
}

struct GpuState {
    device: Arc<wgpu::Device>,
    viewport_renderer: ViewportRenderer,
    target: Option<Arc<ExternalImageTarget>>,
    target_size: (u32, u32),
    sim: Option<Simulation>,
}

struct FluidsStudio {
    ui: DeclarativeUi,
    font_atlas: SharedFontAtlas,
    workbench: WidgetId,
    command_input: WidgetId,
    view_grid: WidgetId,
    panel_tabs: WidgetId,
    viewport: WidgetId,
    scene_list: WidgetId,
    viewport_image_id: ExternalImageId,
    platform: PlatformCapabilities,
    last_size: Option<Vec2>,
    clipboard_pending: Option<String>,
    suppress_shortcut_text: bool,
    mesh_wireframe: bool,
    inspect_picking: bool,
    inspect_drawer_open: bool,
    inspect_hovered: Option<inspect_tool::WidgetInspectInfo>,
    inspect_selected: Option<inspect_tool::WidgetInspectInfo>,
    inspect_overlay_key: Option<(WidgetId, Rect, bool, Vec2)>,
    inspect_overlay_mesh: Option<SharedUiMesh>,

    // 物理仿真状态
    active_preset: PresetId,
    control_values: ControlValues,
    particle_budget: u32,
    render_mode: RenderMode,
    reflections_enabled: bool,
    ao_enabled: bool,
    loop_enabled: bool,
    substeps_override: Option<u32>,
    param_slider_ids: [Option<WidgetId>; 5],
    param_row_ids: [Option<WidgetId>; 5],
    playing: bool,
    pending_step: bool,
    needs_rebuild: bool,
    gpu_dirty: bool,
    pending_impulse: Option<PendingImpulse>,
    camera: OrbitCamera,
    gpu: Option<GpuState>,
    last_frame_ms: f64,
    telemetry_frames: u32,
    last_log: String,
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

    fn set_status_right(&mut self, right: impl Into<String>) {
        let text = right.into();
        self.with_workbench(|workbench| {
            workbench.chrome_mut().status_right = text;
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
            chrome.command_center_text = "Fluids Studio · 搜索场景或执行命令".into();
            chrome.status_left = "就绪 · 03 Dam Break".into();
            chrome.status_right = "3D Viewport · Surface".into();
        });

        let mut options = layout_command_groups()
            .into_iter()
            .flat_map(|group| {
                group.items.into_iter().map(move |item| {
                    AutoCompleteOption::new(format!("command:{}", item.command), item.title)
                        .with_secondary(group.title.clone())
                })
            })
            .collect::<Vec<_>>();
        for &preset in PresetId::ALL {
            let spec = preset_spec(preset);
            options.push(
                AutoCompleteOption::new(
                    format!("command:preset:{}", preset.slug()),
                    format!("{} {}", spec.number, spec.name),
                )
                .with_secondary(format!("Preset · {}", spec.group)),
            );
        }
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.command_input, |widget| {
                if let Some(search) = widget.as_any_mut().downcast_mut::<AutoComplete>() {
                    search.set_options(options);
                }
            });
    }

    fn push_message(&mut self, text: impl Into<String>, kind: MessageKind) {
        let text = text.into();
        self.last_log = text.clone();
        if let Some(msg_id) = self.ui.output().id("studio-message") {
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(msg_id, |w| {
                    if let Some(messages) = w.as_any_mut().downcast_mut::<Message>() {
                        messages.open(MessageConfig::new(text.clone(), kind).closable(true));
                    }
                });
        }
    }

    fn sync_sim_view_model(&mut self) {
        let spec = preset_spec(self.active_preset);
        let mode_str = match self.render_mode {
            RenderMode::Surface => "3D Surface (Ray-March)",
            RenderMode::Particles => "Particles (Spheres)",
            RenderMode::Velocity => "Velocity Heatmap",
        };
        let state_str = if self.playing { "运行中" } else { "已暂停" };
        let (active_particles, step_count, modules, vp_size) = if let Some(gpu) = &self.gpu {
            if let Some(sim) = &gpu.sim {
                let mut mods = Vec::new();
                if sim.fluid.is_some() {
                    mods.push("Fluid");
                }
                if sim.softbody.is_some() {
                    mods.push("Softbody");
                }
                if sim.cloth.is_some() {
                    mods.push("Cloth");
                }
                if sim.gas.is_some() {
                    mods.push("Gas");
                }
                if !sim.sdf_colliders.is_empty() {
                    mods.push("SDF");
                }
                (
                    sim.particles.capacity,
                    sim.step_count,
                    if mods.is_empty() {
                        "—".to_string()
                    } else {
                        mods.join(" + ")
                    },
                    gpu.target_size,
                )
            } else {
                (self.particle_budget, 0, "初始化中".to_string(), gpu.target_size)
            }
        } else {
            (self.particle_budget, 0, "等待 GPU".to_string(), (0, 0))
        };

        let fps = if self.last_frame_ms > 0.01 {
            1000.0 / self.last_frame_ms
        } else {
            0.0
        };

        let vm = self.ui.view_model_mut();
        vm.insert(
            "sim.preset".into(),
            UiValue::Text(format!("{} {}", spec.number, spec.name)),
        );
        vm.insert(
            "sim.category".into(),
            UiValue::Text(format!("{} · {}", spec.group, spec.category)),
        );
        vm.insert("sim.description".into(), UiValue::Text(spec.description.into()));
        vm.insert(
            "sim.particles".into(),
            UiValue::Text(format!("{} (预算 {})", active_particles, self.particle_budget)),
        );
        vm.insert("sim.render_mode".into(), UiValue::Text(mode_str.into()));
        vm.insert("sim.state".into(), UiValue::Text(state_str.into()));

        for idx in 0..4 {
            let key = format!("sim.param{idx}");
            let text = if let Some(ctrl) = spec.controls.get(idx) {
                let v = self
                    .control_values
                    .get(ctrl.key)
                    .copied()
                    .unwrap_or(ctrl.default);
                if ctrl.unit.is_empty() {
                    format!("{}: {:.3}", ctrl.label, v)
                } else {
                    format!("{}: {:.2} {}", ctrl.label, v, ctrl.unit)
                }
            } else {
                "—".into()
            };
            vm.insert(key, UiValue::Text(text));
        }

        vm.insert(
            "diag.fps".into(),
            UiValue::Text(format!("{fps:.1} FPS · {step_count} steps")),
        );
        vm.insert(
            "diag.particles".into(),
            UiValue::Text(format!("{active_particles} / {}", self.particle_budget)),
        );
        vm.insert("diag.modules".into(), UiValue::Text(modules));
        vm.insert(
            "diag.viewport".into(),
            UiValue::Text(format!("{}×{}", vp_size.0, vp_size.1)),
        );
        vm.insert("diag.log".into(), UiValue::Text(self.last_log.clone()));

        if let Some(btn_id) = self.ui.output().id("sim-play-btn") {
            let playing = self.playing;
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(btn_id, |w| {
                    if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                        btn.set_label(if playing { "暂停" } else { "播放" });
                    }
                });
        }
        self.ui.apply_bindings();
        self.sync_inspector_panel();
        self.set_status(format!("{} {} · {}", spec.number, spec.name, state_str));
        self.set_status_right(format!("{mode_str} · {active_particles} pts"));
    }

    fn sync_inspector_panel(&mut self) {
        let id = self.active_preset;
        let spec = preset_spec(id);
        let (zh_title, zh_desc, _) = preset_zh_meta(id);
        let vm = self.ui.view_model_mut();
        vm.insert("panel.index".into(), UiValue::Text(format!("{} / 13", spec.number)));
        vm.insert("panel.title".into(), UiValue::Text(zh_title.into()));
        vm.insert("panel.desc".into(), UiValue::Text(zh_desc.into()));

        for idx in 0..5 {
            if let Some(ctrl) = spec.controls.get(idx) {
                let v = self
                    .control_values
                    .get(ctrl.key)
                    .copied()
                    .unwrap_or(ctrl.default);
                let label_zh = control_zh_label(id, ctrl.key);
                let unit_zh = ctrl.unit;
                let formatted = format_param_value(v, ctrl.step, unit_zh);
                vm.insert(format!("panel.p{idx}.label"), UiValue::Text(label_zh.into()));
                vm.insert(format!("panel.p{idx}.value"), UiValue::Text(formatted));
            } else {
                vm.insert(format!("panel.p{idx}.label"), UiValue::Text(String::new()));
                vm.insert(format!("panel.p{idx}.value"), UiValue::Text(String::new()));
            }
        }
        self.ui.apply_bindings();

        for idx in 0..5 {
            let ctrl_opt = spec.controls.get(idx);
            if let Some(row_id) = self.param_row_ids[idx] {
                let vis = if ctrl_opt.is_some() {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                };
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(row_id, |w| {
                        if let Some(v) = w.as_any_mut().downcast_mut::<Visibility>() {
                            v.set_visibility(vis);
                        }
                    });
            }
            if let (Some(ctrl), Some(slider_id)) = (ctrl_opt, self.param_slider_ids[idx]) {
                let cur = self
                    .control_values
                    .get(ctrl.key)
                    .copied()
                    .unwrap_or(ctrl.default);
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(slider_id, |w| {
                        if let Some(sl) = w.as_any_mut().downcast_mut::<Slider>() {
                            sl.set_bounds(ctrl.min, ctrl.max);
                            sl.set_step(Some(ctrl.step));
                            sl.set_value(cur);
                        }
                    });
            }
        }

        if let Some(seg_id) = self.ui.output().id("insp-appearance") {
            let seg_idx = if self.render_mode == RenderMode::Particles { 1 } else { 0 };
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(seg_id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>() {
                        let _ = seg.set_selected_index(seg_idx);
                    }
                });
        }
        for (widget_name, checked) in [
            ("insp-reflections", self.reflections_enabled),
            ("insp-ao", self.ao_enabled),
            ("insp-loop", self.loop_enabled),
        ] {
            if let Some(sw_id) = self.ui.output().id(widget_name) {
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(sw_id, |w| {
                        if let Some(sw) = w.as_any_mut().downcast_mut::<Switch>() {
                            sw.set_checked(checked);
                        }
                    });
            }
        }
        if let Some(sel_id) = self.ui.output().id("insp-substeps") {
            let val_str = self
                .substeps_override
                .map(|n| n.to_string())
                .unwrap_or_else(|| "auto".into());
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(sel_id, |w| {
                    if let Some(sel) = w.as_any_mut().downcast_mut::<Select>() {
                        sel.set_value(Some(&val_str));
                    }
                });
        }
        if let Some(sel_id) = self.ui.output().id("insp-budget") {
            let val_str = self.particle_budget.to_string();
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(sel_id, |w| {
                    if let Some(sel) = w.as_any_mut().downcast_mut::<Select>() {
                        sel.set_value(Some(&val_str));
                    }
                });
        }
    }

    fn set_param_value(&mut self, index: usize, raw_value: f32) -> bool {
        let spec = preset_spec(self.active_preset);
        let Some(ctrl) = spec.controls.get(index) else {
            return false;
        };
        let snapped = if ctrl.step > 0.0 {
            (raw_value / ctrl.step).round() * ctrl.step
        } else {
            raw_value
        };
        let next = snapped.clamp(ctrl.min, ctrl.max);
        let prev = self
            .control_values
            .get(ctrl.key)
            .copied()
            .unwrap_or(ctrl.default);
        if (next - prev).abs() < 1e-6 {
            return false;
        }
        self.control_values.insert(ctrl.key.to_string(), next);
        if ctrl.restart {
            self.needs_rebuild = true;
        }
        self.gpu_dirty = true;
        self.sync_sim_view_model();
        true
    }

    fn select_preset(&mut self, id: PresetId) {
        self.active_preset = id;
        self.control_values = default_values(id);
        let spec = preset_spec(id);
        let slug = id.slug();
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.scene_list, |w| {
                if let Some(list) = w.as_any_mut().downcast_mut::<ListView>() {
                    let target = list.items().iter().find(|it| it.key == slug).map(|it| it.id);
                    if target.is_some() && list.selected() != target {
                        list.set_selected(target);
                    }
                }
            });
        self.camera = OrbitCamera::look_at(spec.camera_pos, spec.camera_target);
        self.needs_rebuild = true;
        self.gpu_dirty = true;
        self.last_log = format!("已切换预设：{} {}", spec.number, spec.name);
        self.sync_sim_view_model();
    }

    fn adjust_param(&mut self, index: usize, dir: f32) -> bool {
        let spec = preset_spec(self.active_preset);
        let Some(ctrl) = spec.controls.get(index) else {
            return false;
        };
        let cur = self
            .control_values
            .get(ctrl.key)
            .copied()
            .unwrap_or(ctrl.default);
        let step = (ctrl.step * 2.0).max((ctrl.max - ctrl.min) * 0.08);
        let next = (cur + dir * step).clamp(ctrl.min, ctrl.max);
        self.control_values.insert(ctrl.key.to_string(), next);
        if ctrl.restart {
            self.needs_rebuild = true;
        }
        self.gpu_dirty = true;
        self.sync_sim_view_model();
        true
    }

    fn trigger_center_burst(&mut self) {
        let (origin, radius, strength) = if self.active_preset == PresetId::LiquidMarble {
            ([0.0, 0.51, 0.0], 0.42, 3.2)
        } else {
            (self.camera.target, 0.75, 5.5)
        };
        self.pending_impulse = Some(PendingImpulse {
            mode: 1,
            origin,
            radius,
            dir: [0.0, 1.0, 0.0],
            strength,
        });
        self.gpu_dirty = true;
        self.push_message("已触发中心径向脉冲", MessageKind::Info);
    }

    fn handle_viewport_action(&mut self, action: ImageViewportAction) -> bool {
        match action {
            ImageViewportAction::PrimaryDrag(_)
            | ImageViewportAction::Orbit(_)
            | ImageViewportAction::SecondaryDrag(_)
            | ImageViewportAction::Pan(_)
            | ImageViewportAction::Wheel(_) => {
                if self.camera.navigate(action.intent()) {
                    self.gpu_dirty = true;
                    return true;
                }
                false
            }
            ImageViewportAction::Activate(local_pos)
            | ImageViewportAction::ActivateToggle(local_pos)
            | ImageViewportAction::ActivateAdd(local_pos) => {
                if self.active_preset == PresetId::LiquidMarble {
                    self.trigger_center_burst();
                    return true;
                }
                if let Some(bounds) = self.widget_screen_bounds("viewport") {
                    let w = bounds.width().max(1.0);
                    let h = bounds.height().max(1.0);
                    let (ro, rd) = self.camera.ray_from_viewport(local_pos.x, local_pos.y, w, h);
                    self.pending_impulse = Some(PendingImpulse {
                        mode: 0,
                        origin: ro,
                        radius: 0.24,
                        dir: rd,
                        strength: 5.0,
                    });
                    self.gpu_dirty = true;
                }
                true
            }
            ImageViewportAction::Cancel => false,
        }
    }

    fn widget_screen_bounds(&self, dom_id: &str) -> Option<Rect> {
        fn walk(widget: &dyn Widget, target: WidgetId, offset: Vec2) -> Option<Rect> {
            if widget.id() == target {
                let b = widget.bounds();
                if b.width() > 0.0 && b.height() > 0.0 {
                    return Some(Rect::from_min_max(b.min + offset, b.max + offset));
                }
                return None;
            }
            let child_offset = offset + widget.children_translation();
            let mut found = None;
            widget.visit_children(&mut |child| {
                if found.is_none() {
                    found = walk(child, target, child_offset);
                }
            });
            found
        }
        let target = self.ui.output().id(dom_id)?;
        walk(self.ui.runtime().scene().root(), target, Vec2::ZERO)
    }

    fn pointer_inside_widget(&self, dom_id: &str, pos: Vec2) -> bool {
        self.widget_screen_bounds(dom_id).is_some_and(|b| {
            pos.x >= b.min.x && pos.x <= b.max.x && pos.y >= b.min.y && pos.y <= b.max.y
        })
    }

    fn set_mesh_wireframe(&mut self, enabled: bool) {
        if self.mesh_wireframe == enabled {
            return;
        }
        self.mesh_wireframe = enabled;
        self.sync_wireframe_toggle_button();
        if enabled {
            self.push_message("网格渲染已开启：已叠加绘制 UI 网格线", MessageKind::Info);
        } else {
            self.push_message("网格渲染已关闭", MessageKind::Info);
        }
    }

    fn sync_wireframe_toggle_button(&mut self) {
        let Some(btn_id) = self.ui.output().id("wireframe-toggle-btn") else {
            return;
        };
        let enabled = self.mesh_wireframe;
        let palette = self.ui.theme().palette;
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(btn_id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    let style = btn.style_mut();
                    if enabled {
                        style.normal.background = palette.accent;
                        style.normal.text_color = palette.on_accent;
                        style.normal.border_color = Some(palette.accent);
                        style.hover.background = palette.accent;
                        style.hover.text_color = palette.on_accent;
                        style.hover.border_color = Some(palette.accent);
                    } else {
                        style.normal.background = [0, 0, 0, 0].into();
                        style.normal.text_color = palette.muted;
                        style.normal.border_color = None;
                        style.hover.background = palette.elevated;
                        style.hover.text_color = palette.text;
                        style.hover.border_color = None;
                    }
                }
            });
    }

    fn set_inspect_picking(&mut self, picking: bool) {
        if self.inspect_picking == picking {
            return;
        }
        self.inspect_picking = picking;
        if !picking {
            self.inspect_hovered = None;
        }
        self.sync_inspect_toggle_button();
        if picking {
            self.push_message(
                "Inspect 模式已开启：悬停预览，单击检查，Esc 取消",
                MessageKind::Info,
            );
        }
    }

    fn sync_inspect_toggle_button(&mut self) {
        let Some(btn_id) = self.ui.output().id("inspect-toggle-btn") else {
            return;
        };
        let picking = self.inspect_picking;
        let palette = self.ui.theme().palette;
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(btn_id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    btn.set_label(if picking { "拾取中…" } else { "检查" });
                    let style = btn.style_mut();
                    if picking {
                        style.normal.background = palette.accent;
                        style.normal.text_color = palette.on_accent;
                        style.normal.border_color = Some(palette.accent);
                    } else {
                        style.normal.background = [0, 0, 0, 0].into();
                        style.normal.text_color = palette.muted;
                        style.normal.border_color = None;
                    }
                }
            });
    }

    fn set_inspector_drawer_open(&mut self, open: bool) {
        self.inspect_drawer_open = open;
        if let Some(id) = self.ui.output().id("studio-inspector-drawer") {
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(drawer) = w.as_any_mut().downcast_mut::<Drawer>() {
                        drawer.set_open(open);
                    }
                });
        }
    }

    fn select_inspected_widget(&mut self, info: inspect_tool::WidgetInspectInfo) {
        let vm = self.ui.view_model_mut();
        vm.insert("inspect.selector".into(), UiValue::Text(info.selector()));
        vm.insert("inspect.uuid".into(), UiValue::Text(info.id.to_string()));
        vm.insert(
            "inspect.bounds".into(),
            UiValue::Text(format!(
                "x={:.1} y={:.1} · {:.1}×{:.1}",
                info.bounds.min.x,
                info.bounds.min.y,
                info.bounds.width(),
                info.bounds.height()
            )),
        );
        vm.insert(
            "inspect.layout".into(),
            UiValue::Text(format!("{} · {}", info.layout_support, info.visibility)),
        );
        vm.insert(
            "inspect.focus".into(),
            UiValue::Text(format!("{} · {}", info.focus_policy, info.invalidation)),
        );
        vm.insert("inspect.path".into(), UiValue::Text(info.path_string()));
        vm.insert(
            "inspect.sem_role".into(),
            UiValue::Text(info.role.clone().unwrap_or_else(|| "—".into())),
        );
        vm.insert(
            "inspect.sem_label".into(),
            UiValue::Text(info.label.clone().unwrap_or_else(|| "—".into())),
        );
        vm.insert(
            "inspect.sem_value".into(),
            UiValue::Text(info.value.clone().unwrap_or_else(|| "—".into())),
        );
        let mut states = Vec::new();
        states.push(if info.enabled { "enabled" } else { "disabled" }.to_owned());
        if info.focused {
            states.push("focused".to_owned());
        }
        if let Some(exp) = info.expanded {
            states.push(if exp { "expanded" } else { "collapsed" }.to_owned());
        }
        if let Some(chk) = &info.checked {
            states.push(format!("checked={chk}"));
        }
        vm.insert("inspect.sem_state".into(), UiValue::Text(states.join(" · ")));
        vm.insert(
            "inspect.sem_actions".into(),
            UiValue::Text(if info.actions.is_empty() {
                "—".into()
            } else {
                info.actions.join(", ")
            }),
        );
        self.inspect_selected = Some(info);
        self.set_inspector_drawer_open(true);
        self.ui.apply_bindings();
    }

    fn handle_inspect_command(&mut self, sub: &str) -> bool {
        match sub {
            "toggle" => {
                self.set_inspect_picking(!self.inspect_picking);
                true
            }
            "pick" => {
                self.set_inspect_picking(true);
                true
            }
            "close" => {
                self.set_inspect_picking(false);
                self.inspect_selected = None;
                self.set_inspector_drawer_open(false);
                true
            }
            "copy-id" => {
                if let Some(info) = &self.inspect_selected {
                    let text = info
                        .test_id
                        .clone()
                        .unwrap_or_else(|| info.id.to_string());
                    self.clipboard_pending = Some(text.clone());
                    self.push_message(format!("已复制节点 ID：{text}"), MessageKind::Success);
                } else {
                    self.push_message("请先拾取一个节点", MessageKind::Warning);
                }
                true
            }
            "copy-json" => {
                if let Some(info) = &self.inspect_selected {
                    self.clipboard_pending = Some(info.to_json_pretty());
                    self.push_message("已复制节点诊断 JSON", MessageKind::Success);
                } else {
                    self.push_message("请先拾取一个节点", MessageKind::Warning);
                }
                true
            }
            _ => false,
        }
    }

    fn process_ui_input(&mut self, ui_input: &UiInputFrame) {
        let mods = ui_input.modifiers();
        let cmd_shift_c = ui_input.events().iter().any(|ev| {
            let has_cmd = ev.modifiers.command || ev.modifiers.control || mods.command || mods.control;
            let has_shift = ev.modifiers.shift || mods.shift;
            has_cmd
                && has_shift
                && matches!(
                    ev.kind,
                    UiInputEventKind::Key {
                        key: UiInputKey::Character(ref c),
                        pressed: true,
                        ..
                    } if c.eq_ignore_ascii_case("c")
                )
        });
        if cmd_shift_c {
            self.suppress_shortcut_text = true;
            self.set_inspect_picking(!self.inspect_picking);
        }

        if ui_input.cancel_requested() && self.inspect_picking {
            self.set_inspect_picking(false);
        }
    }

    fn execute(&mut self, command: &str) -> bool {
        if command == "debug:wireframe-toggle" {
            self.set_mesh_wireframe(!self.mesh_wireframe);
            return true;
        }
        if let Some(insp_cmd) = command.strip_prefix("inspect:") {
            return self.handle_inspect_command(insp_cmd);
        }
        if let Some(slug) = command.strip_prefix("preset:") {
            if let Some(id) = PresetId::from_slug(slug) {
                self.select_preset(id);
                return true;
            }
            return false;
        }
        if let Some(budget_str) = command.strip_prefix("budget:") {
            if let Ok(b) = budget_str.parse::<u32>() {
                self.particle_budget = b.clamp(1500, 45000);
                self.needs_rebuild = true;
                self.gpu_dirty = true;
                self.push_message(format!("粒子预算已切换为 {}", self.particle_budget), MessageKind::Info);
                self.sync_sim_view_model();
                return true;
            }
            return false;
        }
        match command {
            "sim:toggle-play" => {
                self.playing = !self.playing;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            "sim:step" => {
                self.playing = false;
                self.pending_step = true;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            "sim:reset" => {
                self.needs_rebuild = true;
                self.gpu_dirty = true;
                self.push_message("当前仿真已重置", MessageKind::Info);
                self.sync_sim_view_model();
                return true;
            }
            "sim:burst" => {
                self.trigger_center_burst();
                return true;
            }
            "render:surface" => {
                self.render_mode = RenderMode::Surface;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            "render:particles" => {
                self.render_mode = RenderMode::Particles;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            "render:velocity" => {
                self.render_mode = RenderMode::Velocity;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            "camera:reset" => {
                let spec = preset_spec(self.active_preset);
                self.camera = OrbitCamera::look_at(spec.camera_pos, spec.camera_target);
                self.gpu_dirty = true;
                return true;
            }
            "param:0:dec" => return self.adjust_param(0, -1.0),
            "param:0:inc" => return self.adjust_param(0, 1.0),
            "param:1:dec" => return self.adjust_param(1, -1.0),
            "param:1:inc" => return self.adjust_param(1, 1.0),
            "param:reset" => {
                self.control_values = default_values(self.active_preset);
                self.needs_rebuild = true;
                self.gpu_dirty = true;
                self.sync_sim_view_model();
                return true;
            }
            _ => {}
        }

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
    fn gpu_requirements() -> GpuRequirements {
        GpuRequirements {
            required_compute_storage_buffers: 10,
            preferred_compute_storage_buffers: 12,
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.playing || self.pending_step || self.gpu_dirty || self.needs_rebuild
    }

    fn init() -> Self {
        let platform = PlatformCapabilities::current();
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).expect("注册编辑器组件");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("读取 Cell 图标包"))
            .expect("注册 Cell 图标包");
        let font_atlas = FontAtlas::default_shared();
        let resources = eui::DeclarativeUiResources::new(
            font_atlas.clone(),
            eui::image::UiTextureAtlas::default_shared(),
        )
        .with_icons(eui::IconResourceContext::shared(icons));
        let view_model = BTreeMap::from([
            ("studio.command".into(), UiValue::Text(String::new())),
            ("sim.preset".into(), UiValue::Text("03 Dam Break".into())),
            ("sim.category".into(), UiValue::Text("Liquids · FLOOD & OBSTACLE".into())),
            ("sim.description".into(), UiValue::Text("—".into())),
            ("sim.particles".into(), UiValue::Text("10000".into())),
            ("sim.render_mode".into(), UiValue::Text("3D Surface".into())),
            ("sim.state".into(), UiValue::Text("运行中".into())),
            ("sim.param0".into(), UiValue::Text("—".into())),
            ("sim.param1".into(), UiValue::Text("—".into())),
            ("sim.param2".into(), UiValue::Text("—".into())),
            ("sim.param3".into(), UiValue::Text("—".into())),
            ("diag.fps".into(), UiValue::Text("0.0 FPS · 0 steps".into())),
            ("diag.particles".into(), UiValue::Text("10000 / 10000".into())),
            ("diag.modules".into(), UiValue::Text("等待 GPU".into())),
            ("diag.viewport".into(), UiValue::Text("0×0".into())),
            ("diag.log".into(), UiValue::Text("Fluids Studio · 就绪".into())),
            ("inspect.selector".into(), UiValue::Text("—".into())),
            ("inspect.uuid".into(), UiValue::Text("—".into())),
            ("inspect.bounds".into(), UiValue::Text("—".into())),
            ("inspect.layout".into(), UiValue::Text("—".into())),
            ("inspect.focus".into(), UiValue::Text("—".into())),
            ("inspect.path".into(), UiValue::Text("—".into())),
            ("inspect.sem_role".into(), UiValue::Text("—".into())),
            ("inspect.sem_label".into(), UiValue::Text("—".into())),
            ("inspect.sem_value".into(), UiValue::Text("—".into())),
            ("inspect.sem_state".into(), UiValue::Text("—".into())),
            ("inspect.sem_actions".into(), UiValue::Text("—".into())),
        ]);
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
        let active_preset = PresetId::DamBreak;
        let spec = preset_spec(active_preset);
        let viewport_image_id = ExternalImageId::new();

        let param_slider_ids = [
            ui.output().id("param-slider-0"),
            ui.output().id("param-slider-1"),
            ui.output().id("param-slider-2"),
            ui.output().id("param-slider-3"),
            ui.output().id("param-slider-4"),
        ];
        let param_row_ids = [
            ui.output().id("param-row-0"),
            ui.output().id("param-row-1"),
            ui.output().id("param-row-2"),
            ui.output().id("param-row-3"),
            ui.output().id("param-row-4"),
        ];
        let mut studio = Self {
            workbench: id("workbench"),
            command_input: id("studio-command"),
            view_grid: id("view-grid"),
            panel_tabs: id("panel-tabs"),
            viewport: id("viewport"),
            scene_list: id("scene-list"),
            viewport_image_id,
            ui,
            font_atlas,
            platform,
            last_size: None,
            clipboard_pending: None,
            suppress_shortcut_text: false,
            mesh_wireframe: false,
            inspect_picking: false,
            inspect_drawer_open: false,
            inspect_hovered: None,
            inspect_selected: None,
            inspect_overlay_key: None,
            inspect_overlay_mesh: None,
            active_preset,
            control_values: default_values(active_preset),
            particle_budget: 10000,
            render_mode: RenderMode::Surface,
            reflections_enabled: true,
            ao_enabled: true,
            loop_enabled: false,
            substeps_override: None,
            param_slider_ids,
            param_row_ids,
            playing: true,
            pending_step: false,
            needs_rebuild: true,
            gpu_dirty: true,
            pending_impulse: None,
            camera: OrbitCamera::look_at(spec.camera_pos, spec.camera_target),
            gpu: None,
            last_frame_ms: 16.6,
            telemetry_frames: 0,
            last_log: "Fluids Studio · 统一 XPBD-PBF 物理引擎已就绪".into(),
        };
        let viewport = studio.viewport;
        let img_id = studio.viewport_image_id;
        studio
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(viewport, |widget| {
                let vp = widget
                    .as_any_mut()
                    .downcast_mut::<ImageViewport>()
                    .expect("流体视口");
                vp.set_emit_gestures(true);
                vp.set_image_id(img_id);
            });
        let _ = (studio.view_grid, studio.panel_tabs);
        studio.configure_workbench();
        studio.sync_sim_view_model();
        studio
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_pending.take()
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        if self.mesh_wireframe {
            UiDebugMode::Overlay
        } else {
            UiDebugMode::Normal
        }
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        if stats.frame_interval_ms > 0.0 && stats.frame_interval_ms < 500.0 {
            self.last_frame_ms = self.last_frame_ms * 0.9 + stats.frame_interval_ms * 0.1;
        }
        self.telemetry_frames = self.telemetry_frames.wrapping_add(1);
        if self.telemetry_frames % 20 == 0 {
            self.sync_sim_view_model();
        }
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        let device = frame.context.shared_device();
        let queue = frame.context.queue();

        // 计算 3D 视口物理像素尺寸
        let (vp_w, vp_h) = if let Some(b) = self.widget_screen_bounds("viewport") {
            let pw = ((b.width() * frame.scale_factor).round() as u32).clamp(64, 2560);
            let ph = ((b.height() * frame.scale_factor).round() as u32).clamp(64, 1600);
            (pw, ph)
        } else {
            (
                frame.physical_size.0.clamp(64, 1600),
                frame.physical_size.1.clamp(64, 1200),
            )
        };

        // 如果设备变更或尚未初始化，创建 GPU 状态
        let need_init = self
            .gpu
            .as_ref()
            .is_none_or(|g| !Arc::ptr_eq(&g.device, &device));
        if need_init {
            let viewport_renderer = ViewportRenderer::new(device.clone());
            self.gpu = Some(GpuState {
                device: device.clone(),
                viewport_renderer,
                target: None,
                target_size: (0, 0),
                sim: None,
            });
            self.needs_rebuild = true;
        }

        let gpu = self.gpu.as_mut().expect("gpu state initialized");

        // 创建或调整 ExternalImageTarget 尺寸
        if gpu.target.is_none() || gpu.target_size != (vp_w, vp_h) {
            match frame
                .images
                .create_target(self.viewport_image_id, vp_w, vp_h, VIEWPORT_FORMAT)
            {
                Ok(target) => {
                    gpu.target = Some(target);
                    gpu.target_size = (vp_w, vp_h);
                    self.gpu_dirty = true;
                }
                Err(_) => return,
            }
        }

        let Some(target) = gpu.target.as_ref() else {
            return;
        };
        if target.pin_frame(frame.pins).is_err() {
            return;
        }

        // 重建预设仿真
        if self.needs_rebuild || gpu.sim.is_none() {
            gpu.sim = Some(build_preset(
                self.active_preset,
                device.clone(),
                queue,
                &gpu.viewport_renderer,
                self.particle_budget,
                &self.control_values,
            ));
            self.needs_rebuild = false;
            self.gpu_dirty = true;
        }

        let Some(sim) = gpu.sim.as_mut() else {
            return;
        };

        // 处理待施加的交互脉冲
        if let Some(imp) = self.pending_impulse.take() {
            sim.impulse.encode(
                frame.encoder,
                queue,
                sim.particles.capacity,
                imp.mode,
                imp.origin,
                imp.radius,
                imp.dir,
                imp.strength,
            );
            self.gpu_dirty = true;
        }

        // 推进物理仿真
        gpu.viewport_renderer.ao_enabled = self.ao_enabled;
        gpu.viewport_renderer.reflections_enabled = self.reflections_enabled;
        if let Some(ss) = self.substeps_override {
            sim.substeps = ss;
        }
        let do_step = self.playing || self.pending_step;
        self.pending_step = false;
        if do_step {
            let dt = 1.0 / 60.0;
            update_preset_frame(self.active_preset, sim, queue, dt, &self.control_values);
            sim.step(frame.encoder, queue, dt, self.render_mode);
            self.gpu_dirty = true;
            let (_, _, duration) = preset_zh_meta(self.active_preset);
            if self.loop_enabled && sim.sim_time >= duration {
                self.needs_rebuild = true;
            }
        }

        // 渲染 3D 视口到 ExternalImageTarget
        sim.render(
            frame.encoder,
            queue,
            &mut gpu.viewport_renderer,
            target,
            &self.camera,
            self.render_mode,
        );
        self.gpu_dirty = false;
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                schema_id: "cell.input_config",
                schema_version: 1,
                contexts: [],
            )"#,
        )
        .expect("fluids studio input config")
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

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        self.process_ui_input(input.ui());
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        if self.last_size != Some(size) {
            self.last_size = Some(size);
            if let Some(root_id) = self.ui.output().id("studio-root") {
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(root_id, |w| {
                        if let Some(root) = w.as_any_mut().downcast_mut::<SizeBox>() {
                            root.set_width(Some(size.x));
                            root.set_height(Some(size.y));
                        }
                    });
            }
        }
        let suppress_shortcut = std::mem::take(&mut self.suppress_shortcut_text);
        let mut suppress_pointer_click = false;
        if self.inspect_picking
            && let Some(pos) = input.pointer_position()
        {
            let over_controls = self.pointer_inside_widget("inspect-toggle-btn", pos)
                || (self.inspect_drawer_open
                    && self.pointer_inside_widget("studio-inspector-drawer", pos));
            if !over_controls {
                let mut exclude = Vec::with_capacity(3);
                if let Some(id) = self.ui.output().id("inspect-toggle-btn") {
                    exclude.push(id);
                }
                if let Some(id) = self.ui.output().id("studio-inspector-drawer") {
                    exclude.push(id);
                }
                if let Some(id) = self.ui.output().id("studio-message") {
                    exclude.push(id);
                }
                let hit = inspect_tool::inspect_widget_at(
                    self.ui.runtime().scene(),
                    pos,
                    &exclude,
                );
                self.inspect_hovered = hit.clone();
                if input.pointer_pressed() {
                    suppress_pointer_click = true;
                    if let Some(info) = hit {
                        self.select_inspected_widget(info);
                    }
                    self.set_inspect_picking(false);
                }
            } else {
                self.inspect_hovered = None;
            }
        }
        let neutral = UiInputFrame::default();
        let effective_input = if suppress_pointer_click || suppress_shortcut {
            &neutral
        } else {
            input
        };
        self.ui
            .runtime_mut()
            .update_with_input(size, effective_input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        let inspect_drawer_id = self.ui.output().id("studio-inspector-drawer");
        for action in &frame.actions {
            if Some(action.source) == inspect_drawer_id
                && matches!(action.kind, UiActionKind::Dismissed | UiActionKind::Closed)
            {
                self.inspect_drawer_open = false;
                self.inspect_selected = None;
                changed = true;
                continue;
            }
            if let Some(vp_act) = ImageViewportAction::from_ui(action, self.viewport) {
                changed |= self.handle_viewport_action(vp_act);
                continue;
            }
            if action.source == self.scene_list {
                if matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Activated
                ) {
                    let slug = match &action.value {
                        UiActionValue::Item {
                            key: Some(slug), ..
                        } => Some(slug.as_str()),
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::Text(slug)),
                            ..
                        } => Some(slug.as_str()),
                        _ => None,
                    };
                    if let Some(id) = slug.and_then(PresetId::from_slug) {
                        if id != self.active_preset {
                            self.select_preset(id);
                            changed = true;
                        }
                    }
                }
                continue;
            }
            // 右侧 1:1 参数面板事件：滑块、分段切换、开关、子步数与粒子预算
            if let Some(idx) = self
                .param_slider_ids
                .iter()
                .position(|&sid| sid == Some(action.source))
            {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Number(v) = action.value
                {
                    changed |= self.set_param_value(idx, v as f32);
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-appearance") {
                if action.kind == UiActionKind::SelectionChanged {
                    let mode = match &action.value {
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::Text(k)),
                            ..
                        } if k == "particles" => Some(RenderMode::Particles),
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::Text(k)),
                            ..
                        } if k == "surface" => Some(RenderMode::Surface),
                        UiActionValue::Selection { index: 1, .. } => Some(RenderMode::Particles),
                        UiActionValue::Selection { index: 0, .. } => Some(RenderMode::Surface),
                        _ => None,
                    };
                    if let Some(m) = mode && m != self.render_mode {
                        self.render_mode = m;
                        self.gpu_dirty = true;
                        self.sync_sim_view_model();
                        changed = true;
                    }
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-reflections") {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Bool(v) = action.value
                {
                    self.reflections_enabled = v;
                    self.gpu_dirty = true;
                    changed = true;
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-ao") {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Bool(v) = action.value
                {
                    self.ao_enabled = v;
                    self.gpu_dirty = true;
                    changed = true;
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-loop") {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Bool(v) = action.value
                {
                    self.loop_enabled = v;
                    changed = true;
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-substeps") {
                if action.kind == UiActionKind::SelectionChanged
                    && let UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(k)),
                        ..
                    } = &action.value
                {
                    self.substeps_override = if k == "auto" {
                        None
                    } else {
                        k.parse::<u32>().ok().map(|n| n.clamp(1, 12))
                    };
                    self.gpu_dirty = true;
                    changed = true;
                }
                continue;
            }
            if Some(action.source) == self.ui.output().id("insp-budget") {
                if action.kind == UiActionKind::SelectionChanged
                    && let UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(k)),
                        ..
                    } = &action.value
                    && let Ok(b) = k.parse::<u32>()
                {
                    self.particle_budget = b.clamp(1500, 45000);
                    self.needs_rebuild = true;
                    self.gpu_dirty = true;
                    self.sync_sim_view_model();
                    changed = true;
                }
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(cmd) = self.ui.command_for(action.source).map(str::to_owned)
            {
                changed |= self.execute(&cmd);
                continue;
            }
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
        let mut mesh_changed = changed || frame.mesh_changed;
        let (mesh, mut overlay_mesh) = if changed {
            self.ui.apply_bindings();
            self.ui.runtime_mut().render_split(size)
        } else {
            (frame.mesh, frame.overlay_mesh)
        };

        let highlight_target = if self.inspect_picking {
            self.inspect_hovered.as_ref().map(|info| (info, true))
        } else if self.inspect_drawer_open {
            self.inspect_selected.as_ref().map(|info| (info, false))
        } else {
            None
        };
        if let Some((target, is_picking)) = highlight_target {
            let key = Some((target.id, target.bounds, is_picking, size));
            if mesh_changed
                || self.inspect_overlay_key != key
                || self.inspect_overlay_mesh.is_none()
            {
                let composed = inspect_tool::compose_inspect_overlay(
                    overlay_mesh,
                    &self.font_atlas,
                    size,
                    target,
                    is_picking,
                );
                self.inspect_overlay_key = key;
                self.inspect_overlay_mesh = Some(composed.clone());
                overlay_mesh = Some(composed);
                mesh_changed = true;
            } else {
                overlay_mesh = self.inspect_overlay_mesh.clone();
            }
        } else if self.inspect_overlay_key.take().is_some() {
            self.inspect_overlay_mesh = None;
            mesh_changed = true;
        }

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
        let mut regions = scene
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
            .unwrap_or_default();
        for dom_id in ["wireframe-toggle-btn", "inspect-toggle-btn"] {
            if let Some(btn_bounds) = self.widget_screen_bounds(dom_id) {
                regions.push(btn_bounds);
            }
        }
        regions
    }
}

fn preset_zh_meta(id: PresetId) -> (&'static str, &'static str, f32) {
    match id {
        PresetId::WaveChamber => (
            "波浪腔体",
            "密封水箱前后缓慢翻转，驱动水流越过交错挡板来回翻涌。",
            14.0,
        ),
        PresetId::CrownImpact => (
            "水滴撞击",
            "高处落下的水球砸入浅水池，激起对称的皇冠浪花与飞溅。",
            9.0,
        ),
        PresetId::DamBreak => (
            "溃坝冲刷",
            "水柱从高处坠落并迅速坍塌，在玻璃水槽中冲刷真实的斯坦福兔。",
            12.0,
        ),
        PresetId::LiquidMarble => (
            "零重力液球",
            "向心引力聚合液球；点击视口触发中心爆裂，观察表面张力拉回。",
            20.0,
        ),
        PresetId::HoneyBunny => (
            "蜂蜜浇兔",
            "顶部喷嘴将高粘性琥珀蜂蜜淋在斯坦福兔上，缓慢裹覆并堆积。",
            40.0,
        ),
        PresetId::Buoyancy => (
            "橡皮鸭浮力",
            "底部配重的橡皮鸭随波起伏，调节相对密度观察上浮或下沉。",
            15.0,
        ),
        PresetId::ElasticStudies => (
            "软体挤压",
            "20 个带孔洞与曲面的柔性模型在双板夹击下弯曲、压扁并弹性恢复。",
            18.0,
        ),
        PresetId::BunnyLineup => (
            "果冻兔阵列",
            "五只果冻兔并排坠落，从左侧硬橡胶平滑过渡到右侧超软果冻。",
            6.0,
        ),
        PresetId::BananaBlender => (
            "香蕉搅拌器",
            "八根等密度软体香蕉在旋转搅拌桨带动下随青色液体翻滚变形。",
            20.0,
        ),
        PresetId::SilkInMotion => (
            "丝绒幕布",
            "镜面金属球往复穿过深酒红丝绒幕布，呈现褶皱与掠射丝绒光泽。",
            30.0,
        ),
        PresetId::VelvetDrape => (
            "丝绒垂坠",
            "一整块深酒红丝绒落向斯坦福兔表面，自然贴合并垂出柔和折痕。",
            12.0,
        ),
        PresetId::TarpRunoff => (
            "篷布冲刷",
            "深红液体浇在四角固定的倾斜黄篷布上，沿坡面分流并倾泻入池。",
            30.0,
        ),
        PresetId::VortexPlume => (
            "热羽流烟雾",
            "加热格栅驱动浮力旋涡上升气流，烟雾示踪粒子随热羽流翻卷扩散。",
            30.0,
        ),
    }
}

fn control_zh_label(preset: PresetId, key: &str) -> &'static str {
    match (preset, key) {
        (PresetId::LiquidMarble, "gravity") => "向心引力",
        (PresetId::DamBreak, "height") => "水柱高度",
        (PresetId::SilkInMotion, "speed") => "球体速度",
        (PresetId::VortexPlume, "density") => "烟雾密度",
        (_, "gravity") => "重力",
        (_, "viscosity") => "粘度",
        (_, "tension") => "表面张力",
        (_, "speed") => "旋转速度",
        (_, "height") => "下落高度",
        (_, "friction") => "兔体摩擦",
        (_, "density") => "相对密度",
        (_, "compression") => "压缩程度",
        (_, "softness") => "柔软度",
        (_, "rpm") => "搅拌转速",
        (_, "wind") => "风速",
        (_, "bend") => "垂坠柔软度",
        (_, "damping") => "阻尼",
        (_, "slope") => "篷布坡度",
        (_, "heat") => "热量",
        (_, "swirl") => "旋涡强度",
        (_, "emission") => "发射速率",
        _ => "参数",
    }
}

fn format_param_value(v: f32, step: f32, unit: &str) -> String {
    let num = if step >= 1.0 {
        format!("{v:.0}")
    } else if step >= 0.1 {
        format!("{v:.1}")
    } else if step >= 0.01 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    };
    if unit.is_empty() {
        num
    } else {
        format!("{num} {unit}")
    }
}

fn layout_command_groups() -> Vec<NativeMenuGroup> {
    vec![
        NativeMenuGroup::new(
            "Simulation",
            [
                NativeMenuItem::new("sim:toggle-play", "Play / Pause Simulation"),
                NativeMenuItem::new("sim:step", "Single Step"),
                NativeMenuItem::new("sim:reset", "Reset Simulation"),
                NativeMenuItem::new("sim:burst", "Center Burst Impulse"),
                NativeMenuItem::new("render:surface", "Render: 3D Surface"),
                NativeMenuItem::new("render:particles", "Render: Particles"),
                NativeMenuItem::new("render:velocity", "Render: Velocity Heatmap"),
                NativeMenuItem::new("camera:reset", "Reset Camera"),
            ],
        ),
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
    use eui_components::{SideBarHost, WorkbenchViewGrid};
    use input::{UiInputCollector, UiModifiers};

    #[test]
    fn chinese_inspector_panel_syncs_sliders_toggles_and_substeps() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let init_frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(init_frame, size);

        // 切到 Wave Chamber（4 项参数）
        assert!(studio.execute("preset:wave-chamber"));
        assert_eq!(
            studio.ui.view_model().get("panel.title"),
            Some(&UiValue::Text("波浪腔体".into()))
        );
        assert_eq!(
            studio.ui.view_model().get("panel.index"),
            Some(&UiValue::Text("01 / 13".into()))
        );
        assert_eq!(
            studio.ui.view_model().get("panel.p3.label"),
            Some(&UiValue::Text("旋转速度".into()))
        );

        // 拖动第 4 个滑块（旋转速度 → 1.05）
        let s3 = studio.param_slider_ids[3].expect("param-slider-3");
        let mut f = studio.update(&UiInputFrame::default(), size);
        f.actions.push(
            eui::UiAction::new(s3, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(1.04)),
        );
        studio.process_frame(f, size);
        let speed = studio.control_values.get("speed").copied().unwrap_or(0.0);
        assert!((speed - 1.05).abs() < 1e-4, "expected snapped 1.05, got {speed}");

        // 切换表面/粒子分段控件
        let seg = studio.ui.output().id("insp-appearance").expect("insp-appearance");
        let mut f2 = studio.update(&UiInputFrame::default(), size);
        f2.actions.push(
            eui::UiAction::new(seg, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("particles".into())),
                },
            ),
        );
        studio.process_frame(f2, size);
        assert_eq!(studio.render_mode, RenderMode::Particles);

        // 切换环境反射 / AO / 循环演示开关 + 子步数下拉
        let refl_sw = studio.ui.output().id("insp-reflections").expect("insp-reflections");
        let ao_sw = studio.ui.output().id("insp-ao").expect("insp-ao");
        let loop_sw = studio.ui.output().id("insp-loop").expect("insp-loop");
        let sub_sel = studio.ui.output().id("insp-substeps").expect("insp-substeps");
        let mut f3 = studio.update(&UiInputFrame::default(), size);
        f3.actions.push(
            eui::UiAction::new(refl_sw, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
        );
        f3.actions.push(
            eui::UiAction::new(ao_sw, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
        );
        f3.actions.push(
            eui::UiAction::new(loop_sw, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(true)),
        );
        f3.actions.push(
            eui::UiAction::new(sub_sel, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 4,
                    key: Some(UiSelectionKey::Text("6".into())),
                },
            ),
        );
        studio.process_frame(f3, size);
        assert!(!studio.reflections_enabled);
        assert!(!studio.ao_enabled);
        assert!(studio.loop_enabled);
        assert_eq!(studio.substeps_override, Some(6));

        // 切到 Velvet Drape（5 项参数）核对第 5 项标签与索引
        assert!(studio.execute("preset:velvet-drape"));
        assert_eq!(
            studio.ui.view_model().get("panel.p4.label"),
            Some(&UiValue::Text("阻尼".into()))
        );
    }

    #[test]
    fn clicking_scene_list_switches_active_preset_and_ignores_hover() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let init_frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(init_frame, size);
        assert_eq!(studio.active_preset, PresetId::DamBreak);

        let (item_index, item_id, item_key) = studio
            .runtime()
            .scene()
            .with_widget(studio.scene_list, |w| {
                let list = w.as_any().downcast_ref::<ListView>().expect("scene-list");
                let idx = list
                    .items()
                    .iter()
                    .position(|it| it.key == "velvet-drape")
                    .expect("velvet-drape item");
                (idx, list.items()[idx].id, list.items()[idx].key.clone())
            })
            .expect("scene_list exists");

        // 悬停 Highlighted 不得切换预设
        let mut hover_frame = studio.update(&UiInputFrame::default(), size);
        hover_frame.actions.push(
            eui::UiAction::new(studio.scene_list, UiActionKind::Highlighted).with_value(
                UiActionValue::Item {
                    index: item_index,
                    id: item_id,
                    key: Some(item_key.clone()),
                },
            ),
        );
        studio.process_frame(hover_frame, size);
        assert_eq!(studio.active_preset, PresetId::DamBreak);

        // 点击 SelectionChanged 必须切换预设并标记重建
        let mut click_frame = studio.update(&UiInputFrame::default(), size);
        click_frame.actions.push(
            eui::UiAction::new(studio.scene_list, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Item {
                    index: item_index,
                    id: item_id,
                    key: Some(item_key),
                },
            ),
        );
        studio.process_frame(click_frame, size);
        assert_eq!(studio.active_preset, PresetId::VelvetDrape);
        assert!(studio.needs_rebuild);

        // 通过命令栏切换 preset 时，左侧列表选中项同步更新
        assert!(studio.execute("preset:buoyancy"));
        let selected_key = studio
            .runtime()
            .scene()
            .with_widget(studio.scene_list, |w| {
                let list = w.as_any().downcast_ref::<ListView>().expect("scene-list");
                let sel = list.selected()?;
                list.items().iter().find(|it| it.id == sel).map(|it| it.key.clone())
            })
            .flatten();
        assert_eq!(selected_key.as_deref(), Some("buoyancy"));
    }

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

    #[test]
    fn inspect_tool_picks_widget_populates_drawer_and_copies_clipboard() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        let toggle_bounds = studio
            .widget_screen_bounds("inspect-toggle-btn")
            .expect("检查按钮应已布局");
        assert!(toggle_bounds.min.y < 35.0);
        assert!(toggle_bounds.max.x > size.x * 0.5);
        if studio.platform.supports_title_bar_overlay() {
            let center = Vec2::new(
                (toggle_bounds.min.x + toggle_bounds.max.x) * 0.5,
                (toggle_bounds.min.y + toggle_bounds.max.y) * 0.5,
            );
            assert_eq!(
                studio.window_chrome_hit_test(center, size),
                WindowChromeHitTest::InteractiveTitleBar
            );
        }

        let mut collector = UiInputCollector::default();
        collector.modifiers_input(UiModifiers {
            command: true,
            shift: true,
            ..UiModifiers::default()
        });
        collector.key_input(UiInputKey::Character("c".into()), true, false);
        let cmd_shift_c = collector.next_frame_with_delta(None, 0.0);
        studio.process_ui_input(&cmd_shift_c);
        assert!(studio.inspect_picking);

        collector.modifiers_input(UiModifiers::default());
        collector.key_input(UiInputKey::Escape, true, false);
        let esc = collector.next_frame_with_delta(None, 0.0);
        studio.process_ui_input(&esc);
        assert!(!studio.inspect_picking);

        assert!(studio.execute("inspect:toggle"));
        assert!(studio.inspect_picking);

        let vp_bounds = studio
            .widget_screen_bounds("viewport")
            .expect("视口应已布局");
        let vp_center = Vec2::new(
            (vp_bounds.min.x + vp_bounds.max.x) * 0.5,
            (vp_bounds.min.y + vp_bounds.max.y) * 0.5,
        );

        collector.pointer_moved(vp_center);
        let hover_input = collector.next_frame_with_delta(Some(vp_center), 0.0);
        let hover_frame = studio.update(&hover_input, size);
        let hover_out = studio.process_frame(hover_frame, size);
        assert!(studio.inspect_hovered.is_some());
        assert!(hover_out.overlay_mesh.is_some());

        collector.primary_pressed();
        let click_input = collector.next_frame_with_delta(Some(vp_center), 0.0);
        let click_frame = studio.update(&click_input, size);
        let click_out = studio.process_frame(click_frame, size);
        assert!(!studio.inspect_picking);
        assert!(studio.inspect_drawer_open);
        assert!(studio.inspect_selected.is_some());
        assert!(click_out.overlay_mesh.is_some());
        assert!(matches!(
            studio.ui.view_model().get("inspect.selector"),
            Some(UiValue::Text(text)) if text.contains("viewport")
        ));

        assert!(studio.execute("inspect:copy-id"));
        assert_eq!(studio.take_clipboard_text().as_deref(), Some("viewport"));
        assert!(studio.execute("inspect:copy-json"));
        let json = studio.take_clipboard_text().expect("应输出 JSON");
        assert!(json.contains("\"test_id\": \"viewport\""));

        assert!(studio.execute("inspect:close"));
        assert!(!studio.inspect_drawer_open);
        assert!(studio.inspect_selected.is_none());
    }

    #[test]
    fn wireframe_toggle_switches_ui_debug_mode_and_registers_title_bar_hit_region() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
        let btn_bounds = studio
            .widget_screen_bounds("wireframe-toggle-btn")
            .expect("网格渲染按钮应已布局");
        assert!(btn_bounds.min.y < 35.0);
        assert!(btn_bounds.max.x > size.x * 0.5);
        if studio.platform.supports_title_bar_overlay() {
            let center = Vec2::new(
                (btn_bounds.min.x + btn_bounds.max.x) * 0.5,
                (btn_bounds.min.y + btn_bounds.max.y) * 0.5,
            );
            assert_eq!(
                studio.window_chrome_hit_test(center, size),
                WindowChromeHitTest::InteractiveTitleBar
            );
        }

        assert!(studio.execute("debug:wireframe-toggle"));
        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Overlay);
        assert!(studio.execute("debug:wireframe-toggle"));
        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
    }

    fn create_headless_gpu() -> Option<(Arc<wgpu::Device>, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = match pollster::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        )) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("request_adapter failed: {e:?}");
                return None;
            }
        };
        let limits = adapter.limits();
        let (device, queue) = match pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("fluids_studio.headless_test"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            },
        )) {
            Ok(dq) => dq,
            Err(e) => {
                eprintln!("request_device failed: {e:?}");
                return None;
            }
        };
        Some((Arc::new(device), queue))
    }

    fn readback_positions(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buf: &wgpu::Buffer,
        count: u32,
    ) -> Vec<[f32; 4]> {
        let bytes = (count as u64) * 16;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test.readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_buffer_to_buffer(buf, 0, &staging, 0, bytes);
        queue.submit(Some(enc.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let result: Vec<[f32; 4]> = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        staging.unmap();
        result
    }

    fn readback_f32(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buf: &wgpu::Buffer,
        count: u32,
    ) -> Vec<f32> {
        let bytes = (count as u64) * 4;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test.readback_f32"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_buffer_to_buffer(buf, 0, &staging, 0, bytes);
        queue.submit(Some(enc.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let result: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        staging.unmap();
        result
    }

    #[test]
    fn gpu_boundary_volume_matches_cpu_poly6_when_shuffled() {
        use crate::sim::core::{
            hash_grid::HashGrid,
            particles::{ParticleInit, ParticleRange, ParticleSystem},
        };
        use crate::sim::softbody::{ShapeMatchingMode, SoftbodySystem};
        use std::f32::consts::PI;

        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let r = 0.05f32;
        let spacing = 2.0 * r;
        let h = 4.0 * r;
        let h2 = h * h;
        let poly6 = 315.0 / (64.0 * PI * h.powi(9));

        // 前 16 个是非边界干扰粒子（放在远处且坐标打乱），确保 sorted_idx[j] != j。
        let mut init = Vec::new();
        for k in 0..16 {
            init.push(ParticleInit {
                position: [2.0 - k as f32 * 0.25, 0.5 + (k % 3) as f32 * 0.3, -1.5 + k as f32 * 0.17],
                velocity: [0.0; 3],
                inv_mass: 1.0,
                collision_group: 0,
            });
        }
        // 后 8 个是边界粒子（2x2x2 晶格，倒序插入进一步打乱）。
        let bnd_start = init.len() as u32;
        let mut bnd_pts = Vec::new();
        for iy in 0..2 {
            for iz in 0..2 {
                for ix in 0..2 {
                    bnd_pts.push([
                        (ix as f32) * spacing,
                        0.5 + (iy as f32) * spacing,
                        (iz as f32) * spacing,
                    ]);
                }
            }
        }
        bnd_pts.reverse();
        for &p in &bnd_pts {
            init.push(ParticleInit {
                position: p,
                velocity: [0.0; 3],
                inv_mass: 0.0,
                collision_group: 1,
            });
        }

        let cap = init.len() as u32;
        let mut particles = ParticleSystem::new(device.clone(), cap, r);
        particles.upload_particles(&queue, &init, 0);
        let grid = HashGrid::new(&particles, h, [0.0; 3]);
        let neighbors = grid.create_neighbor_list(&device, ParticleRange::new(0, cap), h);
        let sb = SoftbodySystem::new(
            &mut particles,
            &queue,
            &grid,
            &neighbors,
            Vec::new(),
            ShapeMatchingMode::Global,
            &[ParticleRange::new(bnd_start, bnd_pts.len() as u32)],
        );
        grid.upload_uniform(&queue);
        grid.upload_neighbor_uniform(&queue, &neighbors);
        sb.upload_uniform(&queue, &particles, 1.0 / 120.0);

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        grid.encode_rebuild(&mut enc);
        grid.encode_build_neighbors(&mut enc, &neighbors);
        sb.encode_boundary_volume(&mut enc, cap);
        queue.submit(Some(enc.finish()));

        let bvol = readback_f32(&device, &queue, &particles.boundary_volume, cap);
        for k in 0..bnd_start as usize {
            assert_eq!(bvol[k], 0.0, "non-boundary particle {k} should have zero boundary_volume");
        }
        for (bi, &xi) in bnd_pts.iter().enumerate() {
            let mut w_sum = 0.0f32;
            for &xj in &bnd_pts {
                let dx = xi[0] - xj[0];
                let dy = xi[1] - xj[1];
                let dz = xi[2] - xj[2];
                let r2 = dx * dx + dy * dy + dz * dz;
                if r2 < h2 {
                    let diff = h2 - r2;
                    w_sum += poly6 * diff * diff * diff;
                }
            }
            let expected = 1.0 / w_sum;
            let actual = bvol[bnd_start as usize + bi];
            let rel_err = (actual - expected).abs() / expected;
            assert!(
                rel_err < 1e-3,
                "boundary particle {bi}: actual V_b={actual}, expected={expected}, rel_err={rel_err}"
            );
        }
    }

    #[test]
    fn gpu_softbody_contact_separates_overlapping_groups_when_shuffled() {
        use crate::sim::core::{
            hash_grid::HashGrid,
            particles::{ParticleInit, ParticleRange, ParticleSystem},
        };
        use crate::sim::softbody::{ShapeMatchingMode, SoftbodyDef, SoftbodySystem};

        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let r = 0.05f32;
        let h = 4.0 * r;
        // 混合远处干扰粒子，打乱 HashGrid slot 顺序。
        let mut init = Vec::new();
        for k in 0..10 {
            init.push(ParticleInit {
                position: [-2.0 + k as f32 * 0.13, 0.2 + (k % 2) as f32 * 0.4, 2.0 - k as f32 * 0.11],
                velocity: [0.0; 3],
                inv_mass: 1.0,
                collision_group: 0,
            });
        }
        let body_a_idx = init.len() as u32;
        init.push(ParticleInit {
            position: [0.0, 0.5, 0.0],
            velocity: [0.0; 3],
            inv_mass: 1.0,
            collision_group: 1,
        });
        let body_b_idx = init.len() as u32;
        init.push(ParticleInit {
            position: [0.06, 0.5, 0.0], // 重叠：间距 0.06 < 2*r = 0.10
            velocity: [0.0; 3],
            inv_mass: 1.0,
            collision_group: 2,
        });

        let cap = init.len() as u32;
        let mut particles = ParticleSystem::new(device.clone(), cap, r);
        particles.upload_particles(&queue, &init, 0);
        let grid = HashGrid::new(&particles, h, [0.0; 3]);
        let neighbors = grid.create_neighbor_list(&device, ParticleRange::new(0, cap), h);
        let sb = SoftbodySystem::new(
            &mut particles,
            &queue,
            &grid,
            &neighbors,
            vec![
                SoftbodyDef {
                    range: ParticleRange::new(body_a_idx, 1),
                    surface_count: 1,
                    compliance: 1.0, // 高柔顺度，让接触推力清晰可见
                    edges: Vec::new(),
                },
                SoftbodyDef {
                    range: ParticleRange::new(body_b_idx, 1),
                    surface_count: 1,
                    compliance: 1.0,
                    edges: Vec::new(),
                },
            ],
            ShapeMatchingMode::Global,
            &[],
        );
        grid.upload_uniform(&queue);
        grid.upload_neighbor_uniform(&queue, &neighbors);
        sb.upload_uniform(&queue, &particles, 1.0 / 120.0);

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        grid.encode_rebuild(&mut enc);
        grid.encode_build_neighbors(&mut enc, &neighbors);
        sb.encode_solve_iteration(&mut enc, cap);
        queue.submit(Some(enc.finish()));

        let pos = readback_positions(&device, &queue, &particles.predicted_positions, cap);
        let pa = pos[body_a_idx as usize];
        let pb = pos[body_b_idx as usize];
        assert!(pa[0] < 0.0, "body A should be pushed left, got {pa:?}");
        assert!(pb[0] > 0.06, "body B should be pushed right, got {pb:?}");
        assert!(pb[0] - pa[0] > 0.08, "distance should increase from 0.06 toward 0.10, got {}", pb[0] - pa[0]);
        assert!((pa[1] - 0.5).abs() < 1e-4 && (pb[1] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn gpu_free_fall_and_buoyancy_reaction() {
        use crate::sim::core::{
            accumulator::Accumulator,
            hash_grid::HashGrid,
            particles::{ParticleInit, ParticleRange, ParticleSystem},
            primitives::{IntegratorAndColliders, StepUniform},
        };
        use crate::sim::fluid::{FluidConfig, FluidSolver};
        use crate::sim::simulation::{ImpulsePass, Simulation};
        use crate::sim::softbody::{ShapeMatchingMode, SoftbodyDef, SoftbodySystem};

        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let viewport = ViewportRenderer::new(device.clone());

        // 1. 自由落体数值检验（无流体，无容器限制）
        let cap_ff = 1u32;
        let mut particles_ff = ParticleSystem::new(device.clone(), cap_ff, 0.025);
        let y0 = 2.0f32;
        particles_ff.upload_particles(
            &queue,
            &[ParticleInit {
                position: [0.0, y0, 0.0],
                velocity: [0.0; 3],
                inv_mass: 1.0,
                collision_group: 0,
            }],
            0,
        );
        let grid_ff = HashGrid::new(&particles_ff, 0.1, [0.0; 3]);
        let nl_ff = grid_ff.create_neighbor_list(&device, ParticleRange::new(0, cap_ff), 0.1);
        let integ_ff = IntegratorAndColliders::new(&particles_ff);
        let dt = 1.0 / 60.0f32;
        let g = 9.81f32;
        let u = StepUniform {
            count: cap_ff,
            collider_count: 0,
            dt,
            particle_radius: 0.025,
            gravity: [0.0, -g, 0.0, 0.0],
            radial_center: [0.0; 4],
            container_min: [0.0; 4],
            container_max: [0.0; 4],
            container_friction: [0.0, 0.0, 100.0, 0.0],
        };
        integ_ff.upload(&queue, &u, &[]);
        let steps = 20u32;
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for _ in 0..steps {
            integ_ff.encode_predict(&mut enc);
            integ_ff.encode_advect(&mut enc);
        }
        queue.submit(Some(enc.finish()));
        let p_ff = readback_positions(&device, &queue, &particles_ff.positions, 1)[0];
        // 半隐式欧拉精确解：y_n = y0 - g * dt^2 * n * (n + 1) / 2
        let expected_y = y0 - g * dt * dt * (steps * (steps + 1)) as f32 * 0.5;
        assert!(
            (p_ff[1] - expected_y).abs() < 1e-3,
            "free fall mismatch: actual={}, expected={expected_y}",
            p_ff[1]
        );
        let _ = (grid_ff, nl_ff);

        // 2. 双向浮力检验：轻质固体粒子置于高密度压缩水体上方时，应获得向上反作用力（高于真空自由落体）
        let spacing = 0.05f32;
        let r = spacing * 0.5;
        let mut init = Vec::new();
        for iy in 0..3 {
            for iz in 0..3 {
                for ix in 0..3 {
                    init.push(ParticleInit {
                        position: [
                            (ix as f32 - 1.0) * spacing * 0.8,
                            0.1 + (iy as f32) * spacing * 0.8,
                            (iz as f32 - 1.0) * spacing * 0.8,
                        ],
                        velocity: [0.0; 3],
                        inv_mass: 1.0 / (1000.0 * spacing.powi(3)),
                        collision_group: 0,
                    });
                }
            }
        }
        let fluid_n = init.len() as u32;
        let solid_idx = fluid_n;
        let solid_y0 = 0.18f32;
        let solid_mass = 250.0 * spacing.powi(3); // 0.25x 水密度
        init.push(ParticleInit {
            position: [0.0, solid_y0, 0.0],
            velocity: [0.0; 3],
            inv_mass: 1.0 / solid_mass,
            collision_group: 1,
        });
        let cap = init.len() as u32;
        let mut particles = ParticleSystem::new(device.clone(), cap, r);
        particles.upload_particles(&queue, &init, 0);
        let grid = HashGrid::new(&particles, 4.0 * r, [0.0; 3]);
        let neighbors = grid.create_neighbor_list(&device, ParticleRange::new(0, cap), 4.0 * r);
        let integrator = IntegratorAndColliders::new(&particles);
        let reaction_accum = Accumulator::new(&device, cap, 10.0, "test.reaction");
        let reaction_bg = reaction_accum.create_bind_group(&device, &particles.predicted_positions);
        let impulse = ImpulsePass::new(&particles);
        let particle_bg = viewport.create_particle_bind_group(&particles.positions, &particles.velocities);
        let bnd_range = ParticleRange::new(solid_idx, 1);
        let sb = SoftbodySystem::new(
            &mut particles,
            &queue,
            &grid,
            &neighbors,
            vec![SoftbodyDef {
                range: bnd_range,
                surface_count: 1,
                compliance: 0.0,
                edges: Vec::new(),
            }],
            ShapeMatchingMode::Global,
            &[],
        );
        let fluid = FluidSolver::new(
            &particles,
            &grid,
            &neighbors,
            &reaction_accum,
            ParticleRange::new(0, fluid_n),
            bnd_range,
            FluidConfig {
                xsph_viscosity: 0.0,
                vorticity: 0.0,
                surface_tension: 0.0,
                ..Default::default()
            },
        );
        let mut sim = Simulation {
            particles,
            grid,
            neighbors,
            integrator,
            reaction_accum,
            reaction_bg,
            impulse,
            fluid: Some(fluid),
            softbody: Some(sb),
            cloth: None,
            gas: None,
            sdf_colliders: Vec::new(),
            colliders: Vec::new(),
            surface_field: None,
            fluid_surface: None,
            gas_volume: None,
            meshes: Vec::new(),
            softbody_meshes: Vec::new(),
            cloth_mesh_idx: None,
            cloth_mesh_bg: None,
            particle_bg,
            step_uniform: StepUniform {
                count: cap,
                collider_count: 0,
                dt: 1.0 / 120.0,
                particle_radius: r,
                gravity: [0.0, -g, 0.0, 0.0],
                radial_center: [0.0; 4],
                container_min: [-0.2, 0.0, -0.2, 1.0],
                container_max: [0.2, 1.0, 0.2, 0.0],
                container_friction: [0.0, 0.0, 16.0, 0.0],
            },
            stage_uniform: Default::default(),
            fluid_appearance: Default::default(),
            fluid_color: [0.2, 0.6, 0.9, 1.0],
            softbody_color: [0.9, 0.8, 0.2, 1.0],
            substeps: 2,
            iterations: 4,
            sim_time: 0.0,
            step_count: 0,
            custom_phase: 0.0,
            container_wireframe: None,
        };
        for _ in 0..8 {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            sim.step(&mut enc, &queue, dt, RenderMode::Particles);
            queue.submit(Some(enc.finish()));
        }
        let pos = readback_positions(&device, &queue, &sim.particles.positions, cap);
        let solid_y = pos[solid_idx as usize][1];
        let sub_dt = dt / 2.0;
        let sub_steps = 16u32;
        let vacuum_y = solid_y0 - g * sub_dt * sub_dt * (sub_steps * (sub_steps + 1)) as f32 * 0.5;
        assert!(
            solid_y.is_finite() && solid_y > vacuum_y + 0.01,
            "light solid should receive upward buoyancy reaction: solid_y={solid_y}, vacuum_y={vacuum_y}"
        );
    }

    #[test]
    fn gpu_vorticity_xsph_and_surface_tension_stay_finite() {
        use crate::sim::core::{
            accumulator::Accumulator,
            hash_grid::HashGrid,
            particles::{ParticleInit, ParticleRange, ParticleSystem},
            primitives::{IntegratorAndColliders, StepUniform},
        };
        use crate::sim::fluid::{FluidConfig, FluidSolver};
        use crate::sim::simulation::{ImpulsePass, Simulation};

        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let viewport = ViewportRenderer::new(device.clone());
        let spacing = 0.05f32;
        let r = spacing * 0.5;
        let mut init = Vec::new();
        for iy in 0..4 {
            for iz in 0..4 {
                for ix in 0..4 {
                    let x = (ix as f32 - 1.5) * spacing;
                    let y = 0.5 + (iy as f32 - 1.5) * spacing;
                    let z = (iz as f32 - 1.5) * spacing;
                    // 对称剪切速度场：验证 ωx = ωy = ωz 附近无 normalize(0) NaN
                    init.push(ParticleInit {
                        position: [x, y, z],
                        velocity: [y - z, z - x, x - y],
                        inv_mass: 1.0 / (1000.0 * spacing.powi(3)),
                        collision_group: 0,
                    });
                }
            }
        }
        let n = init.len() as u32;
        let mut particles = ParticleSystem::new(device.clone(), n, r);
        particles.upload_particles(&queue, &init, 0);
        let grid = HashGrid::new(&particles, 4.0 * r, [0.0; 3]);
        let neighbors = grid.create_neighbor_list(&device, ParticleRange::new(0, n), 4.0 * r);
        let integrator = IntegratorAndColliders::new(&particles);
        let reaction_accum = Accumulator::new(&device, n, 10.0, "test.reaction");
        let reaction_bg = reaction_accum.create_bind_group(&device, &particles.predicted_positions);
        let impulse = ImpulsePass::new(&particles);
        let particle_bg = viewport.create_particle_bind_group(&particles.positions, &particles.velocities);
        let fluid = FluidSolver::new(
            &particles,
            &grid,
            &neighbors,
            &reaction_accum,
            ParticleRange::new(0, n),
            ParticleRange::default(),
            FluidConfig {
                xsph_viscosity: 0.15,
                vorticity: 0.2,
                surface_tension: 0.12,
                ..Default::default()
            },
        );
        let mut sim = Simulation {
            particles,
            grid,
            neighbors,
            integrator,
            reaction_accum,
            reaction_bg,
            impulse,
            fluid: Some(fluid),
            softbody: None,
            cloth: None,
            gas: None,
            sdf_colliders: Vec::new(),
            colliders: Vec::new(),
            surface_field: None,
            fluid_surface: None,
            gas_volume: None,
            meshes: Vec::new(),
            softbody_meshes: Vec::new(),
            cloth_mesh_idx: None,
            cloth_mesh_bg: None,
            particle_bg,
            step_uniform: StepUniform {
                count: n,
                collider_count: 0,
                dt: 1.0 / 120.0,
                particle_radius: r,
                gravity: [0.0; 4], // 零重力液滴
                radial_center: [0.0; 4],
                container_min: [0.0; 4],
                container_max: [0.0; 4],
                container_friction: [0.0, 0.0, 16.0, 0.0],
            },
            stage_uniform: Default::default(),
            fluid_appearance: Default::default(),
            fluid_color: [0.2, 0.6, 0.9, 1.0],
            softbody_color: [0.9, 0.8, 0.2, 1.0],
            substeps: 2,
            iterations: 3,
            sim_time: 0.0,
            step_count: 0,
            custom_phase: 0.0,
            container_wireframe: None,
        };
        for _ in 0..12 {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            sim.step(&mut enc, &queue, 1.0 / 60.0, RenderMode::Particles);
            queue.submit(Some(enc.finish()));
        }
        let pos = readback_positions(&device, &queue, &sim.particles.positions, n);
        let vel = readback_positions(&device, &queue, &sim.particles.velocities, n);
        for i in 0..n as usize {
            assert!(
                pos[i][0].is_finite() && pos[i][1].is_finite() && pos[i][2].is_finite(),
                "position {i} non-finite: {:?}",
                pos[i]
            );
            assert!(
                vel[i][0].is_finite() && vel[i][1].is_finite() && vel[i][2].is_finite(),
                "velocity {i} non-finite: {:?}",
                vel[i]
            );
        }
        // XSPH + 表面张力应抑制零重力液滴发散
        let mean_dist: f32 = pos
            .iter()
            .map(|p| {
                let dx = p[0];
                let dy = p[1] - 0.5;
                let dz = p[2];
                (dx * dx + dy * dy + dz * dz).sqrt()
            })
            .sum::<f32>()
            / n as f32;
        assert!(mean_dist < 0.25, "droplet exploded under surface tension/vorticity: mean_dist={mean_dist}");
    }

    #[test]
    #[ignore]
    fn ab_snapshot_presets() {
        use ::render::ui::external_image::ExternalImageRegistry;
        use std::io::Write;
        use std::path::PathBuf;

        let Some((device, queue)) = create_headless_gpu() else {
            panic!("no GPU adapter available for AB snapshot");
        };
        let out_dir = PathBuf::from(
            std::env::var("AB_OUT_DIR")
                .unwrap_or_else(|_| "/tmp/fluids_studio_ab".to_string()),
        );
        std::fs::create_dir_all(&out_dir).unwrap();
        let budget: u32 = std::env::var("AB_BUDGET")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(6000);
        let frames: u32 = std::env::var("AB_FRAMES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(90);
        let filter: Option<Vec<String>> = std::env::var("AB_PRESETS").ok().map(|s| {
            s.split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        });
        let (w, h) = (960u32, 540u32);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ab.img_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ab.img_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut mgr = ExternalImageRegistry::new(device.clone(), &bgl, &sampler);
        let target = mgr
            .create_target(ExternalImageId::new(), w, h, VIEWPORT_FORMAT)
            .unwrap();
        let mut viewport = ViewportRenderer::new(device.clone());

        let row_bytes = w * 4;
        let padded_row = row_bytes.div_ceil(256) * 256;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ab.readback"),
            size: (padded_row as u64) * (h as u64),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        for &preset in PresetId::ALL {
            let slug = preset.slug();
            if let Some(f) = &filter {
                if !f.iter().any(|x| x == slug) {
                    continue;
                }
            }
            let spec = preset_spec(preset);
            let vals = default_values(preset);
            let camera = OrbitCamera::look_at(spec.camera_pos, spec.camera_target);
            let mut sim = build_preset(preset, device.clone(), &queue, &viewport, budget, &vals);
            let burst_frame: Option<u32> = std::env::var("AB_BURST_FRAME")
                .ok()
                .and_then(|s| s.parse().ok());
            for frame_i in 0..frames {
                let mut enc =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                if burst_frame == Some(frame_i) {
                    let (origin, radius, strength) = if preset == PresetId::LiquidMarble {
                        ([0.0, 0.51, 0.0], 0.42, 3.2)
                    } else {
                        (spec.camera_target, 0.55, 4.5)
                    };
                    sim.impulse.encode(
                        &mut enc,
                        &queue,
                        sim.particles.capacity,
                        1,
                        origin,
                        radius,
                        [0.0, 1.0, 0.0],
                        strength,
                    );
                }
                update_preset_frame(preset, &mut sim, &queue, 1.0 / 60.0, &vals);
                sim.step(&mut enc, &queue, 1.0 / 60.0, RenderMode::Surface);
                queue.submit(Some(enc.finish()));
            }
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            sim.render(&mut enc, &queue, &mut viewport, &target, &camera, RenderMode::Surface);
            enc.copy_texture_to_buffer(
                target.texture().as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(Some(enc.finish()));

            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            rx.recv().unwrap().unwrap();
            let mapped = slice.get_mapped_range().unwrap();
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h as usize {
                let row = &mapped[y * padded_row as usize..y * padded_row as usize + row_bytes as usize];
                for px in row.chunks_exact(4) {
                    rgb.push(px[0]);
                    rgb.push(px[1]);
                    rgb.push(px[2]);
                }
            }
            drop(mapped);
            staging.unmap();

            let ppm_path = out_dir.join(format!("{}-{slug}.ppm", spec.number));
            let png_path = out_dir.join(format!("{}-{slug}.png", spec.number));
            let mut f = std::fs::File::create(&ppm_path).unwrap();
            write!(f, "P6\n{w} {h}\n255\n").unwrap();
            f.write_all(&rgb).unwrap();
            drop(f);
            let _ = std::process::Command::new("sips")
                .args(["-s", "format", "png"])
                .arg(&ppm_path)
                .args(["--out"])
                .arg(&png_path)
                .output();
            let _ = std::fs::remove_file(&ppm_path);
            eprintln!("saved {}", png_path.display());
        }
    }

    #[test]
    fn gpu_all_13_presets_compile_step_and_stay_finite() {
        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let viewport = ViewportRenderer::new(device.clone());
        let mut timings = Vec::new();

        for &preset in PresetId::ALL {
            let spec = preset_spec(preset);
            let vals = default_values(preset);
            let mut sim = build_preset(preset, device.clone(), &queue, &viewport, 2400, &vals);
            let t0 = std::time::Instant::now();
            for _ in 0..6 {
                let mut enc =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                update_preset_frame(preset, &mut sim, &queue, 1.0 / 60.0, &vals);
                sim.step(&mut enc, &queue, 1.0 / 60.0, RenderMode::Surface);
                queue.submit(Some(enc.finish()));
            }
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            let ms_per_step = t0.elapsed().as_secs_f64() * 1000.0 / 6.0;
            timings.push((spec.number, spec.name, sim.particles.capacity, ms_per_step));

            // 验证所有粒子位置均为有限值（无 NaN / Inf 爆炸）
            let check_n = sim.particles.capacity.min(512);
            let pos = readback_positions(&device, &queue, &sim.particles.positions, check_n);
            for (i, p) in pos.iter().enumerate() {
                assert!(
                    p[0].is_finite() && p[1].is_finite() && p[2].is_finite(),
                    "Preset {} ({}) particle {i} became non-finite: {:?}",
                    spec.number,
                    spec.name,
                    p
                );
                assert!(
                    p[0].abs() < 20.0 && p[1].abs() < 20.0 && p[2].abs() < 20.0,
                    "Preset {} ({}) particle {i} exploded out of bounds: {:?}",
                    spec.number,
                    spec.name,
                    p
                );
            }
        }
        eprintln!("=== Headless GPU 13-Preset Verification ===");
        for (num, name, pts, ms) in timings {
            eprintln!("  [{num}] {name:<20} | {pts:>5} pts | {ms:>6.2} ms/frame");
        }
    }

    #[test]
    fn validate_all_16_wgsl_shaders_with_naga() {
        use wgpu::naga::front::wgsl;
        use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

        let shaders: &[(&str, &str, &[&str])] = &[
            (
                "stage.wgsl",
                include_str!("shaders/stage.wgsl"),
                &["vs_sky", "fs_sky", "vs_floor", "fs_floor", "vs_line", "fs_line"],
            ),
            ("mesh.wgsl", include_str!("shaders/mesh.wgsl"), &["vs_main", "fs_main"]),
            ("particles.wgsl", include_str!("shaders/particles.wgsl"), &["vs_main", "fs_main"]),
            ("accumulator.wgsl", include_str!("shaders/accumulator.wgsl"), &["reset", "apply"]),
            (
                "hash_grid.wgsl",
                include_str!("shaders/hash_grid.wgsl"),
                &[
                    "clear_counts",
                    "histogram",
                    "block_scan",
                    "scan_block_sums",
                    "finalize_ranges",
                    "scatter",
                    "reset_nl_overflow",
                    "build_neighbor_list",
                ],
            ),
            (
                "integrate_collide.wgsl",
                include_str!("shaders/integrate_collide.wgsl"),
                &["predict", "solve_colliders", "advect"],
            ),
            (
                "pbf.wgsl",
                include_str!("shaders/pbf.wgsl"),
                &[
                    "compute_lambda",
                    "compute_position_delta",
                    "apply_delta",
                    "compute_color_normal",
                    "apply_surface_tension",
                    "xsph_and_vorticity",
                    "copy_vel_out",
                    "apply_vorticity_confinement",
                ],
            ),
            ("viscosity.wgsl", include_str!("shaders/viscosity.wgsl"), &["jacobi_step"]),
            (
                "surface_field.wgsl",
                include_str!("shaders/surface_field.wgsl"),
                &["splat", "expand_bricks", "blur_x", "blur_y", "blur_z_and_finalize"],
            ),
            ("fluid_surface.wgsl", include_str!("shaders/fluid_surface.wgsl"), &["vs_main", "fs_main"]),
            ("sdf_collide.wgsl", include_str!("shaders/sdf_collide.wgsl"), &["solve_sdf"]),
            (
                "softbody.wgsl",
                include_str!("shaders/softbody.wgsl"),
                &[
                    "solve_body_frames",
                    "apply_global_match",
                    "solve_local_match",
                    "copy_local_out",
                    "solve_particle_contacts",
                    "apply_contact_delta",
                    "compute_boundary_volume",
                ],
            ),
            (
                "cloth.wgsl",
                include_str!("shaders/cloth.wgsl"),
                &[
                    "solve_distance",
                    "solve_bending",
                    "solve_tethers",
                    "apply_aero",
                    "damp_velocity",
                    "copy_damped_vel",
                    "update_cloth_mesh",
                ],
            ),
            (
                "gas.wgsl",
                include_str!("shaders/gas.wgsl"),
                &["spawn_tracers", "update_air_heat", "advect_tracers"],
            ),
            (
                "gas_volume.wgsl",
                include_str!("shaders/gas_volume.wgsl"),
                &[
                    "clear_ticks",
                    "splat_tracers",
                    "blur_x_from_ticks",
                    "blur_y",
                    "blur_z",
                    "bake_lighting",
                    "vs_main",
                    "fs_main",
                ],
            ),
            ("pick_impulse.wgsl", include_str!("shaders/pick_impulse.wgsl"), &["apply_impulse"]),
            ("softbody_mesh.wgsl", include_str!("shaders/softbody_mesh.wgsl"), &["vs_main", "vs_shadow", "fs_main"]),
            ("post_fx.wgsl", include_str!("shaders/post_fx.wgsl"), &["vs_main", "fs_ssao", "fs_ao_denoise", "fs_main"]),
        ];

        assert_eq!(shaders.len(), 18);
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        let mut failures = Vec::new();
        for &(name, src, expected_entries) in shaders {
            match wgsl::parse_str(src) {
                Err(err) => {
                    failures.push(format!("PARSE {name}:\n{}", err.emit_to_string(src)));
                }
                Ok(module) => {
                    if let Err(err) = validator.validate(&module) {
                        failures.push(format!("VALIDATE {name}:\n{err:?}"));
                        continue;
                    }
                    let actual_entries: Vec<&str> =
                        module.entry_points.iter().map(|e| e.name.as_str()).collect();
                    for &entry in expected_entries {
                        if !actual_entries.contains(&entry) {
                            failures.push(format!(
                                "ENTRY {name}: missing `{entry}` (found: {actual_entries:?})"
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "WGSL validation found {} issue(s):\n\n{}",
            failures.len(),
            failures.join("\n---\n")
        );
        eprintln!(
            "Validated all {} WGSL shaders ({} entry points) with Naga OK",
            shaders.len(),
            shaders.iter().map(|s| s.2.len()).sum::<usize>()
        );
    }

    #[test]
    fn verify_all_13_presets_and_cpu_geometry_parity() {
        use crate::sim::cloth::ClothGraph;
        use crate::sim::sdf::{bake_mesh_to_sdf, make_bunny_mesh, make_duck_mesh};
        use crate::sim::softbody::voxelize_mesh;
        use std::collections::HashSet;

        // 1. 验证 13 个预设元数据、slug 往返与默认控制值
        assert_eq!(PresetId::ALL.len(), 13);
        let mut slugs = HashSet::new();
        for &id in PresetId::ALL {
            let spec = preset_spec(id);
            let slug = id.slug();
            assert!(slugs.insert(slug), "Duplicate preset slug: {slug}");
            assert_eq!(PresetId::from_slug(slug), Some(id));
            assert!(!spec.controls.is_empty());
            let defaults = default_values(id);
            for c in &spec.controls {
                let v = defaults[c.key];
                assert!(v >= c.min && v <= c.max, "Default out of bounds for {slug}.{}", c.key);
            }
        }

        // 2. 验证 Stanford Bunny 网格烘焙 SDF：内部为负、外部为正、无 NaN
        let mut bunny = make_bunny_mesh();
        bunny.normalize_grounded(0.68);
        let sdf = bake_mesh_to_sdf(&bunny, 20, 0.12);
        let expected_voxels = (sdf.resolution[0] * sdf.resolution[1] * sdf.resolution[2]) as usize;
        assert_eq!(sdf.data.len(), expected_voxels);
        assert!(sdf.data.iter().all(|v| v.is_finite()));
        let min_d = sdf.data.iter().copied().fold(f32::INFINITY, f32::min);
        let max_d = sdf.data.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(min_d < -0.01, "Bunny SDF should have negative interior values, got min={min_d}");
        assert!(max_d > 0.05, "Bunny SDF should have positive exterior values, got max={max_d}");

        // 3. 验证体素化：表面粒子优先且邻接边索引合法
        let mut duck = make_duck_mesh();
        duck.normalize_centered(0.32);
        let vox = voxelize_mesh(&duck, 0.025);
        assert!(vox.positions.len() >= 20);
        assert!(vox.surface_count > 0 && vox.surface_count <= vox.positions.len());
        for &[a, b] in &vox.edges {
            assert!((a as usize) < vox.positions.len() && (b as usize) < vox.positions.len());
            assert!(a < b);
        }

        // 4. 验证布料图构建：顶点、固定点零逆质量、三角形索引完整
        let cloth = ClothGraph::from_grid(16, 16, 0.35, &[0, 15], 0.02, |_c, _r, u, v| {
            [u - 0.5, 1.0, v - 0.5]
        });
        assert_eq!(cloth.positions.len(), 256);
        assert_eq!(cloth.inv_mass[0], 0.0);
        assert_eq!(cloth.inv_mass[15], 0.0);
        assert!(cloth.inv_mass[1] > 0.0);
        assert_eq!(cloth.indices.len(), 15 * 15 * 6);
        assert!(cloth.indices.iter().all(|&idx| (idx as usize) < 256));
    }

    #[test]
    fn wave_chamber_wraps_past_tau_without_omega_spike_and_uses_1_6x_voxels() {
        let Some((device, queue)) = create_headless_gpu() else {
            eprintln!("Skipping headless GPU test: no adapter available");
            return;
        };
        let viewport = ViewportRenderer::new(device.clone());
        let vals = default_values(PresetId::WaveChamber);
        let mut sim = build_preset(PresetId::WaveChamber, device.clone(), &queue, &viewport, 10_000, &vals);

        // 1. 验证 1.6x 体素预算生效（10k 粒子下基准 600k * 1.6 = 960k）
        let sf = sim.surface_field.as_ref().expect("wave-chamber should have surface_field");
        let total_voxels = sf.dims[0] * sf.dims[1] * sf.dims[2];
        assert!(
            total_voxels >= 750_000,
            "wave-chamber expected 1.6x voxel budget (>= 750k voxels), got {} ({:?})",
            total_voxels,
            sf.dims,
        );

        // 2. 验证连续旋转跨过 2π（speed=0.4 约 15.71s，共推 960 帧 = 16.0s）无 omega 负尖峰
        let dt = 1.0 / 60.0;
        let mut wrapped = false;
        let mut prev_phase = sim.custom_phase;
        for _ in 0..960 {
            update_preset_frame(PresetId::WaveChamber, &mut sim, &queue, dt, &vals);
            if sim.custom_phase < prev_phase {
                wrapped = true;
            }
            prev_phase = sim.custom_phase;
            for (i, c) in sim.colliders.iter().enumerate() {
                assert!(
                    (c.ang_vel[2] - 0.4).abs() < 1e-4,
                    "collider {i} omega spike detected: {}",
                    c.ang_vel[2]
                );
            }
        }
        assert!(wrapped, "wave-chamber should have wrapped past 2π over 16s");
    }
}
