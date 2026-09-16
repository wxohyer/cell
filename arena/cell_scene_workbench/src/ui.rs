use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{
    ActivityBar, ImageViewport, ImageViewportAction, ProjectExplorer, ProjectExplorerAction,
    ProjectExplorerExternalDropTarget, ProjectExplorerItemKind, Workbench, WorkbenchStylePatch,
    register_declarative_factories,
};
use eui_winit::{EuiApplication, FrameOutput, PlatformCapabilities, WindowChromeHitTest};
use math::Vec2;

use crate::project_controller::{ProjectController, ProjectControllerOutcome};

pub const APPLICATION_NAME: &str = "Cell Scene Workbench";
const LAYOUT_XML: &str = include_str!("../ui/cell_scene_workbench.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/cell_scene_workbench.eui.css");

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy)]
struct SceneWorkbenchIds {
    workbench: WidgetId,
    activity_bar: WidgetId,
    primary_side_bar: WidgetId,
    secondary_side_bar: WidgetId,
    panel: WidgetId,
    project_explorer: WidgetId,
    viewport: WidgetId,
    hierarchy: WidgetId,
    position: [WidgetId; 3],
    editor_dock: WidgetId,
}

pub struct CellSceneWorkbench {
    declarative: DeclarativeUi,
    ids: SceneWorkbenchIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
    preview: crate::preview::ScenePreview,
    preview_error: Option<String>,
    pending_preview_status: Option<String>,
    last_layout_size: Option<Vec2>,
}

impl CellSceneWorkbench {
    pub fn new() -> Self {
        Self::with_project_controller(ProjectController::new())
    }

    fn with_project_controller(project_controller: ProjectController) -> Self {
        let platform = PlatformCapabilities::current();
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register Scene Workbench factories");
        let theme = ThemeDefinition::dark()
            .resolve()
            .expect("Cell Scene Workbench theme must remain valid");
        let mut declarative = DeclarativeUi::new_with_theme(
            LAYOUT_XML,
            LAYOUT_CSS,
            &factories,
            BTreeMap::from([
                (
                    "scene.workspace-caption".into(),
                    UiValue::Text("3D Scene 编辑器".into()),
                ),
                (
                    "scene.properties-empty".into(),
                    UiValue::Text("请选择一个对象".into()),
                ),
                (
                    "scene.document-status".into(),
                    UiValue::Text("Scene 工作副本尚未创建".into()),
                ),
            ]),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Cell Scene Workbench layout");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("embedded Cell icon manifest"))
            .expect("validated Cell icon package");
        declarative
            .runtime_mut()
            .scene_mut()
            .set_icon_resources(eui::IconResourceContext::shared(icons));
        let ids = SceneWorkbenchIds::from_output(declarative.output())
            .expect("Cell Scene Workbench layout is missing required ids");
        declarative.view_model_mut().insert(
            "scene.document-status".into(),
            UiValue::Text(project_controller.scene_status()),
        );
        declarative.apply_bindings();
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.project_explorer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer")
                    .set_model(project_controller.model().clone())
                    .expect("project session projection must form a valid explorer model");
                if let Some(state) = project_controller.restored_tree_state() {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .restore_tree_state(&state);
                }
            });
        let mut app = Self {
            declarative,
            ids,
            platform,
            project_controller,
            preview: Default::default(),
            preview_error: None,
            pending_preview_status: None,
            last_layout_size: None,
        };
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "3D Scene 编辑器".into();
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
        });
        app.refresh_scene_controls();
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

    fn explorer_actions(&mut self, action: &eui::UiAction) -> Vec<ProjectExplorerAction> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_explorer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer")
                    .actions_from_ui(action)
            })
            .unwrap_or_default()
    }

    fn handle_explorer_action(&mut self, action: ProjectExplorerAction) {
        if let ProjectExplorerAction::DropOnTarget { keys, target, .. } = &action {
            if target == "scene-viewport" && keys.len() == 1 {
                let selected = self
                    .project_controller
                    .handle(ProjectExplorerAction::Select {
                        key: keys[0].clone(),
                    });
                let matched = selected.model_changed
                    && self
                        .project_controller
                        .selected_prefab()
                        .is_some_and(|id| id.to_string() == keys[0]);
                self.apply_project_outcome(selected);
                if matched {
                    self.handle_scene_command("scene-instantiate-prefab");
                } else {
                    self.apply_project_outcome(eui_project::outcome(
                        "拖入的 Prefab 已不可用，请刷新资源列表",
                    ));
                }
            } else if target == "scene-viewport" {
                self.apply_project_outcome(eui_project::outcome("请每次拖入一个 Prefab"));
            }
            return;
        }
        let outcome = self.project_controller.handle(action);
        self.apply_project_outcome(outcome);
    }

    fn apply_project_outcome(&mut self, outcome: ProjectControllerOutcome) {
        if outcome.model_changed || outcome.finish_rename {
            let model = self.project_controller.model().clone();
            let prefab_key = self
                .project_controller
                .selected_prefab()
                .map(|id| id.to_string());
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer");
                    if outcome.model_changed {
                        explorer
                            .set_model(model.clone())
                            .expect("project diff must form a valid explorer model");
                        if let Some(key) = &prefab_key {
                            let mut state = explorer.tree_state();
                            state.selected_key = Some(key.clone());
                            let mut cursor = Some(key.clone());
                            while let Some(key) = cursor {
                                cursor = model
                                    .items
                                    .iter()
                                    .find(|item| item.key == key)
                                    .and_then(|item| item.parent_key.clone());
                                if let Some(parent) = &cursor {
                                    state.expanded_keys.push(parent.clone());
                                }
                            }
                            state.expanded_keys.sort();
                            state.expanded_keys.dedup();
                            explorer.restore_tree_state(&state);
                        }
                    }
                    if outcome.finish_rename {
                        explorer.finish_rename();
                    }
                },
            );
        }
        let status = self.project_controller.scene_status();
        self.declarative.view_model_mut().insert(
            "scene.document-status".into(),
            UiValue::Text(status.clone()),
        );
        self.declarative
            .view_model_mut()
            .insert("scene.properties-empty".into(), UiValue::Text(status));
        self.with_workbench_mut(|workbench| {
            workbench.chrome_mut().status_left = outcome.status;
        });
        // Keyboard history runs before process_frame and may emit no UI action.
        // Apply bindings now so the next runtime update sees the new Label text.
        self.declarative.apply_bindings();
        self.refresh_scene_controls();
    }

    fn handle_scene_command(&mut self, command: &str) {
        if command == "scene-fit" {
            self.preview.fit_requested = true;
            return;
        }
        if command == "scene-import" {
            self.import_glb();
            return;
        }
        let outcome = self.project_controller.execute_scene_demo(command);
        self.apply_project_outcome(outcome);
    }

    fn refresh_scene_controls(&mut self) {
        let snapshot = self.project_controller.snapshot().filter(|s| {
            self.project_controller.snapshot_error().is_none()
                && Some(s.scene_asset) == self.project_controller.scene_asset_id()
        });
        let selected = self.project_controller.selected_entity();
        // The hierarchy is only a projection of the currently selected Scene document.
        let roots = snapshot
            .map(|s| {
                s.scene
                    .roots
                    .iter()
                    .map(|id| hierarchy_node(&s.scene, *id))
                    .collect()
            })
            .unwrap_or_default();
        let translation = snapshot
            .and_then(|s| selected.and_then(|id| s.scene.transform(id)))
            .map(|t| t.translation);
        let properties = snapshot
            .and_then(|s| selected.and_then(|id| s.scene.entities.get(&id)))
            .map(|entity| entity.name.clone())
            .unwrap_or_else(|| "请选择一个场景对象".into());
        let summary = if self.project_controller.snapshot_error().is_some()
            && self.project_controller.snapshot().is_some()
        {
            "预览未更新，当前画面保留上次成功结果；请检查底部状态".into()
        } else if let Some(snapshot) = snapshot {
            let key = snapshot.scene_asset.to_string();
            let name = self
                .project_controller
                .model()
                .items
                .iter()
                .find(|item| item.key == key)
                .map_or("场景", |item| item.label.as_str());
            format!(
                "{name} · {} 实体 · {}",
                snapshot.scene.entities.len(),
                if snapshot.author_dirty {
                    "未保存"
                } else {
                    "已保存"
                }
            )
        } else {
            "打开项目并选择 Scene 后，可导入和放置模型".into()
        };
        self.declarative
            .view_model_mut()
            .insert("scene.document-status".into(), UiValue::Text(summary));
        self.declarative
            .view_model_mut()
            .insert("scene.properties-empty".into(), UiValue::Text(properties));
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.hierarchy, |widget| {
                let tree = widget.as_any_mut().downcast_mut::<eui::TreeView>().unwrap();
                let mut state = tree.state();
                state.selected_key = selected.map(|id| id.to_string());
                tree.set_roots(roots);
                tree.restore_state(&state);
            });
        for (axis, id) in self.ids.position.into_iter().enumerate() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    input.set_enabled(translation.is_some());
                    input.set_value(translation.map_or(0., |t| t[axis]));
                });
        }
        self.declarative.apply_bindings();
    }

    fn refresh_drop_target(&mut self) {
        let bounds = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.viewport, |widget| widget.bounds());
        let accepted_keys = self
            .project_controller
            .model()
            .items
            .iter()
            .filter(|item| item.kind == ProjectExplorerItemKind::Prefab)
            .map(|item| item.key.clone())
            .collect();
        let targets = bounds
            .filter(|b| {
                b.width() > 0.
                    && b.height() > 0.
                    && self.project_controller.scene_asset_id().is_some()
            })
            .map(|bounds| {
                vec![ProjectExplorerExternalDropTarget {
                    key: "scene-viewport".into(),
                    bounds,
                    accepted_keys,
                }]
            })
            .unwrap_or_default();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_explorer,
            |widget| {
                let explorer = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .unwrap();
                if explorer.set_external_drop_targets(targets).is_err() {
                    let _ = explorer.set_external_drop_targets(Vec::new());
                }
            },
        );
    }

    fn reflow_toolbar(&mut self, size: Vec2) {
        let requested = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.editor_dock, |widget| {
                let dock = widget.as_any().downcast_ref::<eui::DockPanel>().unwrap();
                let top = dock.top()?;
                let height = top
                    .measure(eui::LayoutConstraints::loose(Vec2::new(
                        widget.bounds().width(),
                        f32::INFINITY,
                    )))
                    .y
                    .max(28.)
                    + 8.;
                ((top.bounds().height() - height).abs() > 0.5).then_some(height)
            })
            .flatten();
        if let Some(height) = requested {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.editor_dock,
                |widget| {
                    let dock = widget
                        .as_any_mut()
                        .downcast_mut::<eui::DockPanel>()
                        .unwrap();
                    if let Some(toolbar) = dock.remove(eui::DockRegion::Top) {
                        dock.set_top(
                            eui::DockItem::with_widget(toolbar, eui::DockSize::Pixels(height))
                                .min_size(0.),
                        );
                    }
                },
            );
            self.declarative.runtime_mut().render(size);
        }
    }

    fn import_glb(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::io::Read;
            let Some(path) = rfd::FileDialog::new()
                .set_title("导入静态 GLB 模型")
                .add_filter("glTF Binary", &["glb"])
                .pick_file()
            else {
                return;
            };
            let source_name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let bytes = (|| -> Result<Vec<u8>, String> {
                let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                let mut bytes = Vec::new();
                file.take(crate::project_controller::MAX_GLB_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > crate::project_controller::MAX_GLB_BYTES {
                    return Err("模型文件超过 64 MiB 导入限制".into());
                }
                Ok(bytes)
            })();
            let result = match bytes {
                Ok(bytes) => self.project_controller.import_glb(bytes, source_name),
                Err(error) => eui_project::outcome(error),
            };
            self.apply_project_outcome(result);
        }
        #[cfg(target_arch = "wasm32")]
        self.apply_project_outcome(eui_project::outcome("Web 文件导入尚未接入"));
    }

    fn persist_explorer_state(&mut self) {
        if let Some(state) =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_explorer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .tree_state()
                })
            && let Err(message) = self.project_controller.save_tree_state(&state)
        {
            self.apply_project_outcome(crate::project_controller::ProjectControllerOutcome {
                status: format!("项目树视图状态保存失败：{message}"),
                ..Default::default()
            });
        }
    }
}

impl Default for CellSceneWorkbench {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for CellSceneWorkbench {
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
        if let Some(status) = self.pending_preview_status.take() {
            self.apply_project_outcome(eui_project::outcome(status));
        }
        if self.last_layout_size != Some(size) {
            self.declarative.runtime_mut().render(size);
            self.last_layout_size = Some(size);
        }
        self.reflow_toolbar(size);
        self.refresh_drop_target();
        let focused = self.declarative.runtime().scene().focused_widget();
        let explorer_focused = focused.is_some_and(|focused| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_explorer, |widget| {
                    contains_widget(widget, focused)
                })
                .unwrap_or(false)
        });
        if input.undo_requested() {
            self.handle_explorer_action(ProjectExplorerAction::Undo);
        } else if input.redo_requested() {
            self.handle_explorer_action(ProjectExplorerAction::Redo);
        }
        if input.delete_count() > 0
            && focused.is_some_and(|id| id == self.ids.hierarchy || id == self.ids.viewport)
        {
            self.handle_scene_command("scene-delete-entity");
        }
        let shortcut_action = if explorer_focused && input.rename_requested() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .begin_selected_rename_action()
                },
            )
        } else if explorer_focused && input.duplicate_requested() {
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_explorer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .selected_duplicate_action()
                })
        } else if explorer_focused && input.delete_count() > 0 {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer");
                    (explorer.rename_target().is_none())
                        .then(|| explorer.request_selected_delete_action())
                        .flatten()
                },
            )
        } else {
            None
        }
        .flatten();
        if let Some(action) = shortcut_action {
            self.handle_explorer_action(action);
        }
        if input.cancel_requested() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .cancel_rename();
                },
            );
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame);
        for action in &frame.actions {
            if let Some(value) = ImageViewportAction::from_ui(action, self.ids.viewport) {
                let viewport_size = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.viewport, |widget| widget.bounds().size())
                    .unwrap_or(size);
                let result = match value {
                    ImageViewportAction::PrimaryDrag(delta) => self.preview.orbit.rotate(delta),
                    ImageViewportAction::SecondaryDrag(delta) => {
                        self.preview.orbit.pan(delta, viewport_size)
                    }
                    ImageViewportAction::Wheel(delta) => self.preview.orbit.zoom(delta.y),
                    ImageViewportAction::Activate(_)
                    | ImageViewportAction::ActivateToggle(_)
                    | ImageViewportAction::ActivateAdd(_)
                    | ImageViewportAction::Cancel => Ok(()),
                };
                if let Err(error) = result {
                    self.apply_project_outcome(eui_project::outcome(error.to_string()));
                }
                changed = true;
            }
            if action.source == self.ids.hierarchy
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                && let Ok(entity) = key.parse()
            {
                if let Err(error) = self.project_controller.select_entity(entity) {
                    self.apply_project_outcome(eui_project::outcome(error));
                }
                self.refresh_scene_controls();
                changed = true;
            }
            if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
            ) && let UiActionValue::Number(value) = action.value
                && let Some(axis) = self.ids.position.iter().position(|id| *id == action.source)
            {
                let result = self.project_controller.set_translation_axis(axis, value);
                self.apply_project_outcome(result);
                changed = true;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("scene-")
            {
                self.handle_scene_command(&command);
                changed = true;
            }
            for explorer_action in self.explorer_actions(action) {
                let persist_state = matches!(
                    explorer_action,
                    ProjectExplorerAction::Select { .. }
                        | ProjectExplorerAction::Expanded { .. }
                        | ProjectExplorerAction::Collapsed { .. }
                        | ProjectExplorerAction::CollapseAll
                );
                self.handle_explorer_action(explorer_action);
                if persist_state {
                    self.persist_explorer_state();
                }
                changed = true;
            }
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

    fn encode_gpu_frame(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        let viewport =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.viewport, |widget| {
                    let view = widget.as_any().downcast_ref::<ImageViewport>().unwrap();
                    (view.image_id(), widget.bounds().size())
                });
        if let Some((image, size)) = viewport {
            let error = self
                .preview
                .encode(frame, image, size, self.project_controller.snapshot())
                .err();
            if error != self.preview_error {
                if let Some(message) = &error {
                    eprintln!("Scene preview: {message}");
                    self.pending_preview_status = Some(format!("视口预览失败：{message}"));
                } else {
                    self.pending_preview_status = Some("视口预览已恢复".into());
                }
                self.preview_error = error;
            }
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.pending_preview_status.is_some()
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        if self.platform.supports_title_bar_overlay() && self.title_bar_drag_region(position) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }
}

fn hierarchy_node(
    scene: &cell_3d::document::SceneDocument,
    id: cell_3d::document::SceneEntityId,
) -> eui::TreeNode {
    // Only called for the validated, depth-budgeted immutable snapshot.
    let entity = &scene.entities[&id];
    let mut node = eui::TreeNode::new(&entity.name)
        .with_key(id.to_string())
        .with_secondary(if entity.prefab_source.is_some() {
            "Prefab 实例"
        } else {
            "实体"
        });
    node.children = entity
        .children
        .iter()
        .map(|child| hierarchy_node(scene, *child))
        .collect();
    node
}

fn contains_widget(widget: &dyn eui::Widget, id: WidgetId) -> bool {
    if widget.id() == id {
        return true;
    }
    let mut found = false;
    widget.visit_children(&mut |child| {
        found |= contains_widget(child, id);
    });
    found
}

impl SceneWorkbenchIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellSceneWorkbench".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("panel-host")?,
            project_explorer: id("project-explorer")?,
            viewport: id("scene-viewport")?,
            hierarchy: id("scene-hierarchy")?,
            position: [
                id("scene-position-x")?,
                id("scene-position-y")?,
                id("scene-position-z")?,
            ],
            editor_dock: id("scene-editor-dock")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_components::{ActivityGroup, SideBarHost};

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn explorer_history_refreshes_document_summary() {
        let (root, controller) = crate::project_controller::test_controller(None);
        let mut app = CellSceneWorkbench::with_project_controller(controller);
        app.handle_scene_command("scene-create-entity");
        app.handle_scene_command("scene-create-entity");
        app.handle_scene_command("scene-save");
        app.declarative.apply_bindings();
        let saved = app.declarative.view_model()["scene.document-status"].clone();
        app.handle_scene_command("scene-delete-entity");
        assert!(matches!(&saved, UiValue::Text(text) if text.contains("已保存")));
        let deleted = app.declarative.view_model()["scene.document-status"].clone();
        app.declarative.apply_bindings();
        assert_ne!(saved, deleted);
        let label_id = app
            .declarative
            .output()
            .bindings()
            .iter()
            .find(|binding| binding.path == "scene.document-status")
            .unwrap()
            .widget;
        let label_text = |app: &CellSceneWorkbench| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label_id, |widget| {
                    UiValue::Text(
                        widget
                            .as_any()
                            .downcast_ref::<eui::Label>()
                            .unwrap()
                            .text()
                            .to_owned(),
                    )
                })
                .unwrap()
        };
        assert_eq!(label_text(&app), deleted);

        app.handle_explorer_action(ProjectExplorerAction::Undo);
        // Keyboard history runs before update/process_frame and emits no button action.
        let size = Vec2::new(1440.0, 900.0);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        assert_eq!(label_text(&app), saved);
        assert_eq!(app.declarative.view_model()["scene.document-status"], saved);
        app.handle_explorer_action(ProjectExplorerAction::Redo);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        assert_eq!(label_text(&app), deleted);
        assert_eq!(
            app.declarative.view_model()["scene.document-status"],
            deleted
        );
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scene_layout_owns_the_requested_workbench_structure() {
        let app = CellSceneWorkbench::new();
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
                .with_widget(app.ids.project_explorer, |widget| {
                    widget.as_any().downcast_ref::<ProjectExplorer>().is_some()
                })
                .unwrap()
        );
        assert!(
            scene
                .with_widget(app.ids.panel, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<SideBarHost>()
                        .is_some_and(|host| host.pages().is_empty())
                })
                .unwrap()
        );
    }

    #[test]
    fn scene_layout_renders_a_visible_first_frame() {
        let mut app = CellSceneWorkbench::new();
        let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
        let (image, bounds) = app
            .runtime()
            .scene()
            .with_widget(app.ids.viewport, |widget| {
                (
                    widget
                        .as_any()
                        .downcast_ref::<ImageViewport>()
                        .unwrap()
                        .image_id(),
                    widget.bounds(),
                )
            })
            .unwrap();
        assert!(
            bounds.width() > 400. && bounds.height() > 350.,
            "{bounds:?}"
        );
        assert!(
            bounds.min.x >= 0.
                && bounds.max.x <= 1440.
                && bounds.min.y >= 0.
                && bounds.max.y <= 900.
        );
        assert!(mesh.paint_images.iter().any(|paint| matches!(paint, cell_graphics::paint_image::PaintImage::External(id) if *id == image)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn inspector_actions_commit_selected_coordinates_and_share_project_undo() {
        let (root, controller) = crate::project_controller::test_controller(None);
        let mut app = CellSceneWorkbench::with_project_controller(controller);
        app.handle_scene_command("scene-create-entity");
        let entity = app.project_controller.selected_entity().unwrap();
        let size = Vec2::new(1440., 900.);
        for (kind, value) in [
            (UiActionKind::Incremented, 0.1),
            (UiActionKind::Decremented, 0.),
            (UiActionKind::ValueChanged, 3.),
        ] {
            let mut frame = app.update(&eui::UiInputFrame::default(), size);
            frame.actions.push(
                eui::UiAction::new(app.ids.position[0], kind)
                    .with_value(UiActionValue::Number(value)),
            );
            app.process_frame(frame, size);
            assert_eq!(
                app.project_controller
                    .snapshot()
                    .unwrap()
                    .scene
                    .transform(entity)
                    .unwrap()
                    .translation,
                [value, 0., 0.]
            );
        }
        app.handle_explorer_action(ProjectExplorerAction::Undo);
        assert_eq!(
            app.project_controller
                .snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation,
            [0.; 3]
        );
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn toolbar_wraps_at_minimum_window_size_and_save_remains_inside_editor() {
        let mut app = CellSceneWorkbench::new();
        for size in [Vec2::new(1440., 900.), Vec2::new(900., 620.)] {
            let frame = app.update(&eui::UiInputFrame::default(), size);
            app.process_frame(frame, size);
            let scene = app.runtime().scene();
            let save = scene
                .with_widget(
                    app.declarative.output().id("scene-save-button").unwrap(),
                    |w| w.bounds(),
                )
                .unwrap();
            let editor = scene
                .with_widget(app.ids.editor_dock, |w| w.bounds())
                .unwrap();
            let viewport = scene.with_widget(app.ids.viewport, |w| w.bounds()).unwrap();
            assert!(
                save.min.x >= editor.min.x && save.max.x <= editor.max.x,
                "save={save:?}, editor={editor:?}"
            );
            assert!(
                save.max.y <= viewport.min.y,
                "save={save:?}, viewport={viewport:?}"
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn stale_drop_key_cannot_instantiate_previously_selected_prefab() {
        let (root, mut controller) = crate::project_controller::test_controller(None);
        let imported = controller.import_glb(
            crate::project_controller::controller_tests::triangle_glb(false),
            "triangle.glb".into(),
        );
        assert!(imported.model_changed, "{}", imported.status);
        assert!(controller.selected_prefab().is_some());
        let revision = controller.snapshot().unwrap().project_revision;
        let mut app = CellSceneWorkbench::with_project_controller(controller);
        app.handle_explorer_action(ProjectExplorerAction::DropOnTarget {
            keys: vec!["removed-prefab".into()],
            target: "scene-viewport".into(),
            position: Vec2::new(500., 300.),
        });
        let snapshot = app.project_controller.snapshot().unwrap();
        assert_eq!(snapshot.project_revision, revision);
        assert!(snapshot.scene.entities.is_empty());
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
}
