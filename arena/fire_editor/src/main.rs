//! 火焰工作台组合预设、场景层级、属性投影和营火预览宿主。

mod collider_page;
mod emitter_page;
mod emitter_wireframe;
mod force_page;
mod hierarchy_edit;
mod hierarchy_icons;
mod inspector;
mod personal_presets;
mod petrol;
#[cfg(not(target_arch = "wasm32"))]
mod preset_audit;
mod preset_catalog;
mod preset_data;
mod preset_exchange;
mod simulation_pages;
mod viewport_tools;

use std::collections::BTreeMap;

use hierarchy_edit::{HierarchyEdit, ObjectKey, ObjectKind};
use inspector::{FireInspector, Selection};

use cell_fire_lab::{FireLab, PreviewScene, library::handles::ObjectId};
use eui::{
    DeclarativeUi, FontAtlas, ListView, ThemeDefinition, TreeNode, TreeView, UiAction,
    UiActionKind, UiActionValue, UiFrame, UiInputFrame, UiRuntime, UiSelectionKey,
    WidgetFactoryRegistry, WidgetId, widgets::tree::TreeNodeIcon,
};
use eui_components::{Workbench, WorkbenchStylePatch};
use eui_winit::{
    EuiApplication, FrameOutput, FramePolicy, GpuRequirements, HostFrameStats,
    PlatformCapabilities, UiGpuFrame, WindowChromeHitTest, WindowSpec,
};
use math::{Rect, Vec2};
use viewport_tools::ViewportTools;

const DRAFT_PRESET_PREFIX: &str = "fire-draft-";

fn main() -> anyhow::Result<()> {
    let mut spec = WindowSpec::new("Cell · 火焰编辑器", (1320, 800)).with_min_size(980, 560);
    if PlatformCapabilities::current().supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    eui_winit::run_app::<FireEditor>(spec)
}

struct FireEditor {
    lab: FireLab,
    preset: String,
    preset_name: String,
    recipe: String,
    petrol_emitters: Vec<(ObjectId, petrol::PetrolRole)>,
    petrol_intake: Option<petrol::IntakeAnimation>,
    sky: bool,
    lights: WidgetId,
    lights_tooltip: WidgetId,
    personal: personal_presets::PersonalPresets,
    emitters: Vec<(ObjectId, String)>,
    forces: Vec<(ObjectId, String)>,
    colliders: Vec<(ObjectId, String)>,
    emitter: usize,
    force: usize,
    workbench: WidgetId,
    toggle_left: WidgetId,
    toggle_right: WidgetId,
    presets: WidgetId,
    new_simulation: WidgetId,
    reload: WidgetId,
    hierarchy: WidgetId,
    hierarchy_edit: HierarchyEdit,
    tools: ViewportTools,
    inspector: FireInspector,
    numeric_source: Option<WidgetId>,
    selection: Selection,
    #[cfg(not(target_arch = "wasm32"))]
    audit: Option<preset_audit::PresetAudit>,
    #[cfg(not(target_arch = "wasm32"))]
    audit_focused: bool,
    viewport: WidgetId,
}

impl FireEditor {
    fn open_preset(&mut self, key: &str) -> anyhow::Result<()> {
        if key.starts_with(DRAFT_PRESET_PREFIX) {
            return self.install_preset(
                key.to_owned(),
                "未命名模拟".to_owned(),
                preset_data::empty()?,
            );
        }
        if let Some(preset) = preset_catalog::find(key) {
            return self.install_preset(
                key.to_owned(),
                preset.name.to_owned(),
                preset_data::load(key)?,
            );
        }
        let document = self
            .personal
            .get(key)
            .ok_or_else(|| anyhow::anyhow!("未知预设 {key}"))?;
        self.install_preset(
            key.to_owned(),
            preset_exchange::name(document).to_owned(),
            preset_data::imported(document)?,
        )
    }

    fn install_preset(
        &mut self,
        key: String,
        name: String,
        mut loaded: preset_data::LoadedPreset,
    ) -> anyhow::Result<()> {
        let emitter = loaded.emitters.first().map_or(0, |value| value.0);
        let force = loaded.forces.first().map_or(0, |value| value.0);
        let is_petrol = loaded.recipe == preset_catalog::PETROL;
        let (script, petrol_intake) = if is_petrol {
            let runtime = petrol::PetrolRuntime::new(
                &mut loaded.scene,
                preset_catalog::PETROL_ASSETS.stages,
                loaded.petrol_emitters.clone(),
            )?;
            let intake = runtime.intake;
            (
                Some(Box::new(runtime) as Box<dyn cell_fire_lab::PreviewScript>),
                intake,
            )
        } else {
            (None, None)
        };
        self.lab.load_preview(PreviewScene {
            simulation: loaded.scene,
            emitter,
            force,
            recipe: preset_catalog::stage_recipe(loaded.recipe.as_str())?,
            sky: loaded.sky,
            assets: Some(if is_petrol {
                preset_catalog::PETROL_ASSETS
            } else {
                preset_catalog::STAGE_ASSETS
            }),
            script,
            resolution: is_petrol.then_some([900, 650]),
            eye: loaded.camera_eye,
            target: loaded.camera_target,
        })?;
        self.preset = key;
        self.preset_name = name;
        self.recipe = loaded.recipe;
        self.petrol_emitters = loaded.petrol_emitters;
        self.petrol_intake = petrol_intake;
        self.project_lights(loaded.sky);
        (self.emitters, self.forces, self.colliders) =
            (loaded.emitters, loaded.forces, loaded.colliders);
        self.close_hierarchy_overlays();
        self.tools.reset_history();
        self.numeric_source = None;
        (self.emitter, self.force) = (0, 0);
        self.selection = Selection::Simulation;
        self.project_preset_selection();
        self.project_hierarchy(None, false);
        self.project_objects();
        self.inspector.reset(&mut self.lab);
        Ok(())
    }

    fn project_lights(&mut self, enabled: bool) {
        self.sky = enabled;
        self.lab.set_preview_sky(enabled);
        let text = if enabled {
            "灯光开启"
        } else {
            "灯光关闭"
        };
        let icon = if enabled {
            "fire-editor/toolbar/lightbulb"
        } else {
            "fire-editor/toolbar/lightbulb-off"
        };
        let id = self.lights;
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let button = widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .expect("灯光开关");
                button.set_semantics_label(Some(text.into()));
                button.set_icon_ref(Some(cell_icons::IconRef::from_static(icon)));
                button.style_mut().normal.text_color = if enabled {
                    math::Color32::from_rgb(255, 199, 96)
                } else {
                    math::Color32::from_rgb(228, 235, 243)
                };
            });
        let tooltip = self.lights_tooltip;
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(tooltip, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Tooltip>()
                    .expect("灯光提示")
                    .set_title(if enabled {
                        "灯光已开启，点击关闭"
                    } else {
                        "灯光已关闭，点击开启"
                    });
            });
    }

    fn project_preset_selection(&mut self) {
        self.lab
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.presets, |widget| {
                let list = widget
                    .as_any_mut()
                    .downcast_mut::<ListView>()
                    .expect("预设列表");
                let selected = list
                    .items()
                    .iter()
                    .find(|item| item.key == self.preset)
                    .map(|item| item.id);
                list.set_selected(selected);
            });
    }

    fn project_hierarchy(&mut self, selected: Option<ObjectKey>, preserve_expansion: bool) {
        let mut root = TreeNode::new("模拟")
            .with_key("simulation")
            .with_icon(TreeNodeIcon::reference(hierarchy_icons::BOX));
        for kind in ObjectKind::ALL {
            let objects = self.hierarchy_objects(kind);
            if objects.is_empty() {
                continue;
            }
            let mut folder = TreeNode::new(kind.label())
                .with_key(kind.group())
                .with_icon(TreeNodeIcon::reference(hierarchy_icons::FOLDER));
            folder.children = objects
                .iter()
                .map(|(id, name)| {
                    TreeNode::new(name)
                        .with_key(ObjectKey { kind, id: *id }.tree_key())
                        .with_icon(TreeNodeIcon::reference(kind.icon()))
                        .with_row_action(
                            cell_icons::builtin::navigation::MORE,
                            format!("{name}的操作"),
                            true,
                        )
                })
                .collect();
            root.children.push(folder);
        }
        self.lab
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.hierarchy, |widget| {
                let tree = widget
                    .as_any_mut()
                    .downcast_mut::<TreeView>()
                    .expect("层级树");
                let previous = tree.state();
                tree.set_roots(vec![root]);
                let mut state = if preserve_expansion {
                    previous
                } else {
                    tree.state()
                };
                state.selected_key =
                    Some(selected.map_or_else(|| "simulation".into(), ObjectKey::tree_key));
                if let Some(object) = selected {
                    state
                        .expanded_keys
                        .extend(["simulation".into(), object.kind.group().into()]);
                }
                tree.restore_state(&state);
            });
    }

    fn project_objects(&mut self) {
        let emitter = self
            .emitters
            .get(self.emitter)
            .map_or("—", |(_, name)| name);
        let force = self.forces.get(self.force).map_or("—", |(_, name)| name);
        self.inspector
            .set_object_names(&mut self.lab, emitter, force);
    }

    fn select_hierarchy(&mut self, key: &str) -> bool {
        if let Some(object) = ObjectKey::parse(key) {
            let Some(index) = self
                .hierarchy_objects(object.kind)
                .iter()
                .position(|(id, _)| *id == object.id)
            else {
                return false;
            };
            self.selection = match object.kind {
                ObjectKind::Emitter if self.lab.select_preview_emitter(object.id) => {
                    self.emitter = index;
                    Selection::Emitter
                }
                ObjectKind::Force if self.lab.select_preview_force(object.id) => {
                    self.force = index;
                    Selection::Wind
                }
                ObjectKind::Collider => {
                    self.inspector.collider.project(
                        &mut self.lab,
                        object.id,
                        &self.colliders[index].1,
                    );
                    Selection::Collider
                }
                _ => return false,
            };
            self.project_objects();
            self.inspector.reset(&mut self.lab);
            return true;
        }
        if let Some(selection) = Selection::from_key(key) {
            self.selection = selection;
            return true;
        }
        false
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

    fn route(&mut self, action: &UiAction) -> bool {
        if self.route_personal_presets(action) || self.route_hierarchy_edit(action) {
            return true;
        }
        let preset =
            if action.kind == UiActionKind::Activated && action.source == self.new_simulation {
                // 每次新建都有独立标识，异步保存回执仍归属于发起保存的场景。
                Some(format!("{DRAFT_PRESET_PREFIX}{}", WidgetId::new_v4()))
            } else if action.kind == UiActionKind::Activated && action.source == self.reload {
                Some(self.preset.clone())
            } else if action.source == self.presets
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Item { key: Some(key), .. } = &action.value
                && key != &self.preset
            {
                Some(key.clone())
            } else {
                None
            };
        if let Some(key) = preset {
            if let Err(error) = self.open_preset(&key) {
                self.lab.report_preview_error(error);
                self.project_preset_selection();
            }
            return true;
        }
        if action.source == self.hierarchy
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
        {
            return self.select_hierarchy(key);
        }
        if let Some(object) = self
            .current_object()
            .filter(|object| object.kind == ObjectKind::Collider)
            && self
                .inspector
                .collider
                .route(&mut self.lab, object.id, action)
        {
            return true;
        }
        self.inspector.apply_preview_edit(&mut self.lab, action)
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
        icons
            .register_pack(hierarchy_icons::pack())
            .expect("注册 Fire Pro 层级图标");
        let atlas = eui::image::UiTextureAtlas::default_shared();
        let items =
            preset_catalog::list_items(&mut atlas.borrow_mut()).expect("读取本地预设缩略图");
        let resources = eui::DeclarativeUiResources::new(FontAtlas::default_shared(), atlas)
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
            new_simulation: id("new-simulation"),
            reload: id("reload-preset"),
            hierarchy: id("hierarchy"),
            hierarchy_edit: HierarchyEdit::new(id),
            tools: ViewportTools::new(id),
            inspector: FireInspector::new(id),
            numeric_source: None,
            preset: String::new(),
            preset_name: String::new(),
            recipe: String::new(),
            petrol_emitters: Vec::new(),
            petrol_intake: None,
            sky: false,
            lights: id("preview-lights"),
            lights_tooltip: id("preview-lights-tooltip"),
            personal: personal_presets::PersonalPresets::new(id),
            emitters: Vec::new(),
            forces: Vec::new(),
            colliders: Vec::new(),
            emitter: 0,
            force: 0,
            selection: Selection::Simulation,
            #[cfg(not(target_arch = "wasm32"))]
            audit: preset_audit::PresetAudit::from_env().unwrap_or_else(|error| {
                eprintln!("启动预设验收失败：{error}");
                None
            }),
            #[cfg(not(target_arch = "wasm32"))]
            audit_focused: std::env::var_os("CELL_FIRE_EDITOR_AUDIT_ANY_FOCUS").is_some(),
            viewport: id("viewport"),
            lab: FireLab::with_ui(ui, [700, 500]),
        };
        editor
            .runtime_mut()
            .scene_mut()
            .set_surface_cache_enabled(true);
        let viewport = editor.viewport;
        editor
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(viewport, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::ImageViewport>()
                    .expect("火焰视口")
                    .set_emit_gestures(true);
            });
        editor.project_viewport_tools();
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
        let presets = editor.presets;
        editor
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(presets, |widget| {
                let list = widget
                    .as_any_mut()
                    .downcast_mut::<ListView>()
                    .expect("预设列表");
                for item in items {
                    list.add_item(item);
                }
            });
        editor
            .open_preset(preset_catalog::CAMPFIRE)
            .expect("载入默认营火");
        #[cfg(not(test))]
        editor.load_personal_presets();
        editor.inspector.project(&mut editor.lab, editor.selection);
        editor
    }

    fn runtime(&self) -> &UiRuntime {
        self.lab.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.lab.runtime_mut()
    }

    fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.personal.wake = Some(wake);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn attach_host_window(&mut self, window: eui_winit::NativeHostWindow) {
        self.personal.window = Some(window);
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        self.poll_personal_presets();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(audit) = &mut self.audit {
            if std::env::var_os("CELL_FIRE_EDITOR_AUDIT_ANY_FOCUS").is_none()
                && let Some(focused) = input.window_focused()
            {
                self.audit_focused = focused;
                if !focused {
                    audit.lose_focus();
                }
            }
            if self.audit_focused
                && let Some(key) = audit.next_preset()
                && let Err(error) = self.open_preset(key)
                && let Some(audit) = &mut self.audit
            {
                audit.fail(&error.to_string());
            }
        }
        self.lab.update(input, size)
    }

    fn process_frame(&mut self, mut frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut layout_changed = false;
        frame.actions.retain(|action| {
            if self.route_viewport_tool(action) {
                layout_changed |= action.kind == UiActionKind::Activated;
                return false;
            }
            layout_changed |= self.toggle_sidebar(action);
            layout_changed |= self.route_recorded_edit(action);
            true
        });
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
        layout_changed |= self.poll_personal_presets();
        let output = self.lab.process_frame(frame, size);
        layout_changed |= self.project_viewport_tools();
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
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(audit) = &mut self.audit
            && let Some(image) = self
                .lab
                .runtime()
                .scene()
                .with_widget(self.viewport, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui_components::ImageViewport>()
                        .map(|view| view.image_id())
                })
                .flatten()
        {
            audit.encode(frame, image);
        }
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        self.lab.observe_host_frame(stats);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(audit) = &mut self.audit {
            let (tick, error) = self.lab.preview_timing_state();
            audit.observe(
                self.audit_focused,
                tick,
                self.lab.preview_is_playing(),
                error,
            );
        }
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
    fn petrol_cycle_roles_survive_previews_and_preset_exchange() {
        let mut editor = FireEditor::init();
        editor.open_preset(preset_catalog::PETROL).unwrap();
        let mut document = preset_exchange::snapshot(&editor, "petrol-qa", "四冲程验收").unwrap();
        let _intake = document["emitters"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|emitter| emitter["cycleRole"] == "intake_disk")
            .unwrap();

        let loaded = preset_data::imported(&document).unwrap();
        assert_eq!(loaded.petrol_emitters.len(), 9);
        assert_eq!(
            loaded
                .petrol_emitters
                .iter()
                .filter(|(_, role)| { *role == crate::petrol::PetrolRole::Ignition })
                .count(),
            1
        );
        assert!(loaded.colliders.is_empty(), "演示碰撞体由舞台创建");
    }

    #[test]
    fn all_thumbnail_rows_activate_their_native_scenes() {
        let mut editor = FireEditor::init();
        let items = editor
            .runtime()
            .scene()
            .with_widget(editor.presets, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ListView>()
                    .unwrap()
                    .items()
                    .to_vec()
            })
            .unwrap();
        assert_eq!(items.len(), preset_catalog::PRESETS.len());
        for (index, item) in items.into_iter().enumerate() {
            assert!(item.thumbnail.is_some());
            let action = UiAction::new(editor.presets, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Item {
                    index,
                    id: item.id,
                    key: Some(item.key.clone()),
                },
            );
            editor.route(&action);
            assert_eq!(editor.preset, item.key);
            assert!(!editor.emitters.is_empty());
            assert!(!editor.forces.is_empty());
        }
        editor.open_preset("fire-tornado").unwrap();
        assert_eq!(editor.emitters.len(), 3);
        assert!(
            editor.select_hierarchy(
                &ObjectKey {
                    kind: ObjectKind::Emitter,
                    id: editor.emitters[2].0
                }
                .tree_key()
            )
        );
        assert_eq!(editor.emitter, 2);
    }

    #[test]
    fn preview_lights_toggle_is_included_in_preset_snapshots() {
        let mut editor = FireEditor::init();
        editor.open_preset("industrial-smoke").unwrap();
        assert!(editor.sky);
        let tooltip_title = |editor: &FireEditor| {
            editor
                .runtime()
                .scene()
                .with_widget(editor.lights_tooltip, |widget| {
                    let tooltip = widget.as_any().downcast_ref::<eui::Tooltip>().unwrap();
                    assert_eq!(tooltip.enter_delay(), 1.);
                    let button = tooltip
                        .child()
                        .as_any()
                        .downcast_ref::<eui::Button>()
                        .unwrap();
                    assert!(button.label().is_empty());
                    assert!(button.icon_ref().is_some());
                    tooltip.title().to_owned()
                })
                .unwrap()
        };
        assert_eq!(tooltip_title(&editor), "灯光已开启，点击关闭");
        let camera = editor.lab.preview_camera();
        let lights = UiAction::new(editor.lights, UiActionKind::Activated);
        assert!(editor.route_viewport_tool(&lights));
        assert!(!editor.sky);
        assert_eq!(tooltip_title(&editor), "灯光已关闭，点击开启");
        assert_eq!(editor.lab.preview_camera(), camera);
        let saved = preset_exchange::snapshot(&editor, "test", "灯光").unwrap();
        assert_eq!(saved["scene"]["sky"], false);
    }

    #[test]
    fn preset_header_creates_a_reloadable_empty_simulation() {
        let mut editor = FireEditor::init();
        editor.open_preset("industrial-smoke").unwrap();
        let new = UiAction::new(editor.new_simulation, UiActionKind::Activated);
        assert!(editor.route_recorded_edit(&new));
        let first = editor.preset.clone();
        assert!(first.starts_with(DRAFT_PRESET_PREFIX));
        assert_eq!(editor.preset_name, "未命名模拟");
        assert_eq!(editor.recipe, "empty");
        assert!(!editor.sky);
        assert!(
            editor.emitters.is_empty() && editor.forces.is_empty() && editor.colliders.is_empty()
        );
        assert!(editor.selection == Selection::Simulation);
        assert_eq!(editor.lab.preview_camera().1, [0.0, 1.7, 0.0]);
        assert_eq!(editor.lab.preview_scene().grid(), Default::default());
        assert_eq!(editor.lab.preview_scene().options(), Default::default());
        let selected = editor
            .runtime()
            .scene()
            .with_widget(editor.presets, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ListView>()
                    .unwrap()
                    .selected()
            });
        assert_eq!(selected, Some(None));
        let saved = preset_exchange::snapshot(&editor, "saved-empty", &editor.preset_name).unwrap();
        assert_eq!(preset_data::imported(&saved).unwrap().recipe, "empty");

        let reload = UiAction::new(editor.reload, UiActionKind::Activated);
        assert!(editor.route_recorded_edit(&reload));
        assert_eq!(editor.preset, first);
        assert!(editor.route_recorded_edit(&new));
        assert_ne!(editor.preset, first);
        editor.open_preset(preset_catalog::CAMPFIRE).unwrap();
        assert!(!editor.emitters.is_empty());
    }

    #[test]
    fn workbench_layout_and_hierarchy_use_the_campfire() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let frame = editor.update(&UiInputFrame::default(), size);
        editor.process_frame(frame, size);
        assert_eq!(editor.runtime().scene().surface_plans().len(), 2);
        let scene = editor.runtime().scene();
        let bounds = |id| scene.with_widget(id, |widget| widget.bounds()).unwrap();
        assert_eq!(bounds(editor.workbench).size(), size);
        let list = bounds(editor.presets);
        let tree = bounds(editor.hierarchy);
        let tabs = bounds(editor.inspector.pages.tabs);
        let rail = bounds(editor.inspector.pages.rail);
        assert_eq!(list.min.y, tree.min.y);
        assert_eq!(tabs.min.x, rail.max.x);
        assert_eq!(rail.width(), 40.0);
        let root = scene.root();
        assert!(!contains(root, &|widget| {
            widget
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .is_some_and(|input| !input.drag_to_adjust())
        }));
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
                key: Some(UiSelectionKey::Text(
                    ObjectKey {
                        kind: ObjectKind::Emitter,
                        id: editor.emitters[0].0,
                    }
                    .tree_key(),
                )),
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
        assert_eq!(title.as_deref(), Some(editor.emitters[0].1.as_str()));
    }

    #[test]
    fn inspector_switches_pages_and_only_confirms_numeric_edits() {
        let mut editor = FireEditor::init();
        let rail = editor.inspector.pages.rail;
        let tabs = editor.inspector.pages.tabs;
        for (index, key) in [
            "flame",
            "smoke",
            "fuel",
            "lighting",
            "rendering",
            "quality",
            "simulation",
        ]
        .into_iter()
        .enumerate()
        {
            let action = UiAction::new(rail, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::Text(key.into())),
                },
            );
            assert!(editor.route(&action));
            assert_eq!(
                editor
                    .runtime()
                    .scene()
                    .with_widget(tabs, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::TabView>()
                            .unwrap()
                            .active_key()
                            .unwrap()
                            .to_owned()
                    })
                    .as_deref(),
                Some(key)
            );
        }
        let field = editor.inspector.pages.buoyancy;
        let initial = editor.lab.campfire_settings().1.motion.buoyancy;
        let edit = |kind| UiAction::new(field, kind).with_value(UiActionValue::Number(0.5));
        editor.route(&edit(UiActionKind::ValueChanged));
        assert_eq!(editor.lab.campfire_settings().1.motion.buoyancy, initial);
        editor.route(&edit(UiActionKind::EditConfirmed));
        assert_eq!(editor.lab.campfire_settings().1.motion.buoyancy, 0.5);
        editor.open_preset(preset_catalog::CAMPFIRE).unwrap();
        assert_eq!(editor.lab.campfire_settings().1.motion.buoyancy, initial);
    }

    #[test]
    fn wind_preview_changes_only_after_field_confirmation() {
        let mut editor = FireEditor::init();
        let wind = editor.inspector.force.wind_id();
        let initial = editor.lab.campfire_settings().4;
        let action = |kind| UiAction::new(wind, kind).with_value(UiActionValue::Number(0.5));
        editor.route(&action(UiActionKind::ValueChanged));
        editor.route(&action(UiActionKind::EditCancelled));
        assert_eq!(editor.lab.campfire_settings().4, initial);
        editor.route(&action(UiActionKind::EditConfirmed));
        assert_eq!(editor.lab.campfire_settings().4, 0.5);
        editor.open_preset(preset_catalog::CAMPFIRE).unwrap();
        assert_eq!(editor.lab.campfire_settings().4, initial);
    }

    #[test]
    fn force_type_replaces_parameters_and_reload_restores_wind() {
        use cell_fire::library::options::ForceField;
        let mut editor = FireEditor::init();
        let kind = editor.inspector.force.kind_id();
        for index in 1..=3 {
            let action = UiAction::new(kind, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Selection { index, key: None });
            assert!(editor.route(&action));
            let field = editor.lab.preview_force().0.field;
            assert!(match index {
                1 => matches!(field, ForceField::Turbulence { .. }),
                2 => matches!(field, ForceField::Vortex { .. }),
                3 => matches!(field, ForceField::Radial { .. }),
                _ => false,
            });
        }
        editor.open_preset(preset_catalog::CAMPFIRE).unwrap();
        assert!(matches!(
            editor.lab.preview_force().0.field,
            ForceField::Wind { .. }
        ));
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
                WindowChromeHitTest::InteractiveTitleBar
            );
            assert_eq!(
                editor.window_chrome_hit_test(Vec2::new(700.0, 18.0), size),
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
