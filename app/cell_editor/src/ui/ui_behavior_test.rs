//! Current UI tests mount a transient EUI Window above the original Workbench.
use super::*;
pub(super) use crate::application_run_control::RunPurpose;
use eui::Widget;

impl CellEditor {
    pub(super) fn ui_behavior_test_asset(&self) -> Option<db::AssetId> {
        match self.application_run_ui.purpose {
            RunPurpose::UiTest(asset) => Some(asset),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(super) fn ui_behavior_test_running(&self) -> bool {
        self.ui_behavior_test_asset().is_some() && self.application_run_ui.running()
    }
    pub(super) fn ui_behavior_test_active(&self) -> bool {
        self.ui_behavior_test_asset().is_some()
            && (self.application_run_ui.preparing.is_some()
                || self.application_run_ui.shared.borrow().is_some()
                || self.application_run_ui.ui_test_window.is_some())
    }
    pub(super) fn ui_behavior_test_view_visible(&self) -> bool {
        if self.application_run_ui.ui_test_window.is_none() {
            return true;
        }
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.ui_test_layer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                    .and_then(|layer| layer.window())
                    .is_some_and(|window| {
                        window.is_open()
                            && window.content_bounds().width() > 0.
                            && window.content_bounds().height() > 0.
                    })
            })
            .unwrap_or(false)
    }
    pub(super) fn show_run_output(&mut self) {
        if let Some((region, host, container)) = self.tool_view_owner("run-output") {
            self.remember_graph_trial_auxiliary(region, host);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap()
                        .set_active_key(&container);
                });
            self.with_workbench_mut(|workbench| {
                workbench.set_region_visible(region, true);
                if workbench.has_exclusive_body() {
                    workbench.set_exclusive_auxiliary_region(Some(region));
                }
            });
            self.sync_run_output();
        }
    }
    pub(super) fn run_output_visible(&self) -> bool {
        let Some((region, host, container)) = self.tool_view_owner("run-output") else {
            return false;
        };
        let selected = self
            .declarative
            .runtime()
            .scene()
            .with_widget(host, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap()
                    .active_key()
                    == Some(container.as_str())
            })
            .unwrap_or(false);
        selected
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(self.ids.workbench, |widget| {
                    let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                    let bounds = workbench.region_bounds(region);
                    if workbench.has_exclusive_body() {
                        workbench.exclusive_auxiliary_region() == Some(region)
                    } else {
                        bounds.width() > 0. && bounds.height() > 0.
                    }
                })
                .unwrap_or(false)
    }

    pub(super) fn toggle_output_console(&mut self) {
        if self.run_output_visible() {
            let Some((region, ..)) = self.tool_view_owner("run-output") else {
                return;
            };
            self.with_workbench_mut(|workbench| {
                if workbench.has_exclusive_body() {
                    workbench.set_exclusive_auxiliary_region(None);
                } else {
                    workbench.set_region_visible(region, false);
                }
            });
        } else {
            self.show_run_output();
        }
        self.refresh_ui_test_layer_context();
    }
    /// Arrange changed host geometry before reading sibling rectangles for input fences.
    /// The regular scene pass then indexes the final overlay before dispatching input.
    pub(super) fn prepare_ui_test_geometry(&mut self, size: Vec2) {
        if size.x <= 0. || size.y <= 0. {
            return;
        }
        let changed = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                widget.bounds().size() != size || widget.invalidation().needs_layout()
            })
            .unwrap_or(false);
        if changed {
            let scene = self.declarative.runtime_mut().scene_mut();
            let origin = scene.root().bounds().min;
            scene
                .root_mut()
                .arrange(math::Rect::from_min_max(origin, origin + size));
        }
    }
    pub(super) fn refresh_ui_test_layer_context(&mut self) {
        let size = self.declarative.runtime().scene().root().bounds().size();
        self.prepare_ui_test_geometry(size);
        let body = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let bounds = workbench.bounds();
                math::Rect::from_min_max(
                    bounds.min
                        + Vec2::new(0., workbench.style().title_bar_height.min(bounds.height())),
                    bounds.max,
                )
            })
            .unwrap_or_else(|| math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        let console = self
            .tool_view_owner("run-output")
            .and_then(|(region, host, container)| {
                let selected = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(host, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui_components::SideBarHost>()
                            .unwrap()
                            .active_key()
                            == Some(container.as_str())
                    })
                    .unwrap_or(false);
                if !selected {
                    return None;
                }
                let region_bounds = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(self.ids.workbench, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Workbench>()
                            .unwrap()
                            .region_bounds(region)
                    })
                    .unwrap_or(body);
                if region_bounds.width() <= 0. || region_bounds.height() <= 0. {
                    return None;
                }
                self.declarative
                    .runtime()
                    .scene()
                    .with_widget(self.run_output.root_id(), |widget| widget.bounds())
            });
        let mut roots = vec![self.run_output.root_id(), self.ids.title_menu];
        if let Some((id, _)) = self.editor_titlebar.as_ref() {
            let buttons = self
                .declarative
                .runtime()
                .scene()
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                        .map(|toolbar| {
                            use crate::titlebar_toolbar::PrimaryAction;
                            [
                                PrimaryAction::UiTestStop,
                                PrimaryAction::ApplicationStop,
                                PrimaryAction::UiDesign,
                                PrimaryAction::UiLogic,
                            ]
                            .into_iter()
                            .filter_map(|action| toolbar.action_id(action))
                            .collect::<Vec<_>>()
                        })
                })
                .flatten()
                .unwrap_or_default();
            roots.extend(buttons);
        }
        let same = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.ui_test_layer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap()
                    .has_context(body, console, &roots)
            })
            .unwrap_or(false);
        if !same {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.ui_test_layer,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::ui_test_layer::UiTestLayer>()
                        .unwrap()
                        .set_context(body, console, roots);
                },
            );
        }
        if let Some(id) = self.declarative.output().id("single-event-messages")
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap()
                        .viewport
                        != Some(body)
                })
                == Some(true)
        {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                        .unwrap()
                        .viewport = Some(body);
                });
        }
    }
    pub(super) fn install_ui_behavior_test_view(
        &mut self,
        surface: eui::WidgetRef,
        asset: db::AssetId,
        run: ::blueprint::RunId,
    ) -> Result<(), String> {
        self.refresh_ui_test_layer_context();
        let title = self
            .editor_documents
            .active_titlebar_document(&self.declarative)
            .filter(|(_, current, ..)| *current == asset)
            .map(|(_, _, _, _, _, name)| name)
            .unwrap_or_else(|| "当前界面".into());
        if let Some(focused) = self.declarative.runtime().scene().focused_widget() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(focused, true);
        }
        let sequence = self.application_run_ui.next_sequence;
        let window = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.ui_test_layer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap()
                    .install(surface, &title, run, sequence)
            })
            .ok_or("测试窗口宿主已失效")?;
        self.application_run_ui.ui_test_window = Some(window);
        Ok(())
    }
    pub(super) fn close_ui_behavior_test_view(&mut self, restore_focus: bool) {
        self.application_run_ui.ui_test_window = None;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.ui_test_layer,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap()
                    .close();
            },
        );
        if restore_focus {
            let canvas = if self.author_surface_is_blueprint() {
                self.editor_documents
                    .active_blueprint_views()
                    .and_then(|views| views.canvas_widget_id(self.declarative.runtime().scene()))
            } else {
                self.editor_documents
                    .active_ui_views()
                    .and_then(|views| views.canvas_widget_id(self.declarative.runtime().scene()))
            };
            if let Some(canvas) = canvas {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .request_focus(canvas);
            }
        }
    }
    pub(super) fn handle_ui_test_window_action(&mut self, action: &eui::UiAction) -> bool {
        if Some(action.source) != self.application_run_ui.ui_test_window
            || action.kind != eui::UiActionKind::Closed
        {
            return false;
        }
        let sequence = self.application_run_ui.next_sequence;
        let valid = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.ui_test_layer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap()
                    .sequence()
                    == sequence
            })
            .unwrap_or(false);
        if valid {
            self.stop_application_run();
        }
        true
    }
}

impl CellEditor {
    pub(super) fn trigger_event_once(
        &mut self,
        request: crate::blueprint_surface::EventOnceRequest,
    ) -> Result<(), String> {
        if !self.author_surface_is_blueprint()
            || self.project_controller.blueprint_edit_context() != Some(request.context)
        {
            return Err("事件测试来源已变化，请重新打开事件菜单".into());
        }
        if !self
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot
                    .document
                    .node(request.node)
                    .is_some_and(|node| node.template.is_event_entry())
            })
        {
            return Err("此节点不是可触发的事件入口".into());
        }
        self.explicit_run_start_guard()?;
        self.start_application_event_once(request.context, request.node)
    }
}
