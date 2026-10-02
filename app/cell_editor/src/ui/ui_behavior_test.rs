//! Current UI behavior tests are transient runtime views, never author documents.
use super::*;
pub(super) use crate::application_run_control::RunPurpose;
use eui_components::{ViewDropDirection, WorkbenchView, WorkbenchViewGrid};

impl CellEditor {
    pub(super) fn ui_behavior_test_asset(&self) -> Option<db::AssetId> {
        match self.application_run_ui.purpose {
            RunPurpose::UiTest(asset) => Some(asset),
            _ => None,
        }
    }

    pub(super) fn ui_behavior_test_running(&self) -> bool {
        self.ui_behavior_test_asset().is_some() && self.application_run_ui.running()
    }

    pub(super) fn ui_behavior_test_active(&self) -> bool {
        self.ui_behavior_test_asset().is_some()
            && (self.application_run_ui.preparing.is_some()
                || self.application_run_ui.shared.borrow().is_some()
                || self.application_run_ui.ui_test_view_key.is_some())
    }

    pub(super) fn ui_behavior_test_view_visible(&self) -> bool {
        let Some(key) = self.application_run_ui.ui_test_view_key.as_deref() else {
            return true;
        };
        self.editor_area_visible()
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(self.ids.editor_focus_target, |widget| {
                    let Some(grid) = widget.as_any().downcast_ref::<WorkbenchViewGrid>() else {
                        return false;
                    };
                    grid.snapshot().groups.iter().any(|group| {
                        group.active_view.as_deref() == Some(key)
                            && grid
                                .group_bounds(&group.key)
                                .is_some_and(|bounds| bounds.width() > 0. && bounds.height() > 0.)
                    })
                })
                .unwrap_or(false)
    }

    pub(super) fn show_run_output(&mut self) {
        if let Some((region, host, container)) = self.tool_view_owner("run-output") {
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
        }
    }
    pub(super) fn toggle_output_console(&mut self) {
        let Some((region, host, container)) = self.tool_view_owner("run-output") else {
            return;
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
        let mut visible = false;
        self.with_workbench_mut(|workbench| {
            let bounds = workbench.region_bounds(region);
            visible = if workbench.has_exclusive_body() {
                workbench.exclusive_auxiliary_region() == Some(region)
            } else {
                bounds.width() > 0. && bounds.height() > 0.
            };
        });
        if selected && visible {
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
    }
    pub(super) fn install_ui_behavior_test_view(
        &mut self,
        surface: eui::WidgetRef,
        asset: db::AssetId,
    ) -> Result<(), String> {
        let project = self
            .project_controller
            .current_project_id()
            .ok_or("测试项目已关闭")?;
        let author_key = format!("{project}/{asset}");
        let sequence = self.application_run_ui.next_sequence;
        let group_key = format!("ui-test-{sequence}");
        let view_key = format!("ui-test/{project}/{asset}/{sequence}");
        let title = self
            .editor_documents
            .titlebar_document_with_auxiliary(&self.declarative, None)
            .filter(|(_, current, ..)| *current == asset)
            .map(|(_, _, _, _, _, name)| name)
            .unwrap_or_else(|| "当前界面".into());
        let inserted = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.editor_focus_target, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                let state = grid.snapshot();
                let target = state
                    .groups
                    .iter()
                    .find(|group| group.view_order.contains(&author_key))
                    .or_else(|| state.groups.first())
                    .map(|group| group.key.clone());
                let Some(target) = target else { return false };
                if !grid.split_group(&target, &group_key, ViewDropDirection::Right, 0.6) {
                    return false;
                }
                grid.add_view(
                    &group_key,
                    WorkbenchView::new(&view_key, format!("测试界面 · {title}"), surface)
                        .with_icon(cell_icons::builtin::actions::PLAY)
                        .closable(false),
                )
            })
            .unwrap_or(false);
        if !inserted {
            return Err("无法安装当前界面的测试视图".into());
        }
        self.application_run_ui.ui_test_view_key = Some(view_key);
        if self.project_controller.active_document() == Some((asset, EditorKind::Ui)) {
            if let Some(views) = self.editor_documents.active_ui_views() {
                views.activate_titlebar_mode(ui_editor_frontend::author_view::UiAuthorMode::Design);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            }
        }
        self.show_run_output();
        Ok(())
    }

    pub(super) fn close_ui_behavior_test_view(&mut self, restore_focus: bool) {
        if let Some(key) = self.application_run_ui.ui_test_view_key.take() {
            let author = self
                .project_controller
                .current_project_id()
                .zip(
                    self.project_controller
                        .active_document()
                        .map(|(asset, _)| asset),
                )
                .map(|(project, asset)| format!("{project}/{asset}"));
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.editor_focus_target,
                |widget| {
                    let grid = widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap();
                    grid.close_view(&key);
                    // Removing the focused test group can leave no active group.
                    // Restore a surviving author tab without replacing the user layout.
                    if grid.active_view_key().is_none() {
                        let state = grid.snapshot();
                        let target = author
                            .as_ref()
                            .and_then(|author| {
                                state
                                    .groups
                                    .iter()
                                    .find(|group| group.view_order.contains(author))
                                    .map(|group| (group.key.clone(), author.clone()))
                            })
                            .or_else(|| {
                                state.groups.iter().find_map(|group| {
                                    group
                                        .active_view
                                        .as_ref()
                                        .map(|view| (group.key.clone(), view.clone()))
                                })
                            });
                        if let Some((group, view)) = target {
                            grid.set_active_view(&group, &view);
                        }
                    }
                },
            );
            // A draft in the author pane keeps its current focus. Only the removed
            // runtime surface needs a replacement target, never the pre-run field.
            if restore_focus {
                let canvas = if self.author_surface_is_blueprint() {
                    self.editor_documents
                        .active_blueprint_views()
                        .and_then(|views| {
                            views.canvas_widget_id(self.declarative.runtime().scene())
                        })
                } else {
                    self.editor_documents.active_ui_views().and_then(|views| {
                        views.canvas_widget_id(self.declarative.runtime().scene())
                    })
                };
                if let Some(canvas) = canvas {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(canvas);
                }
            }
        }
    }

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
                    .is_some_and(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
            })
        {
            return Err("此节点不是可触发的事件入口".into());
        }
        self.explicit_run_start_guard()?;
        self.start_application_event_once(request.context, request.node)
    }
}
