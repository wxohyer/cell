//! Current Blueprint declaration view. The form holds only a disposable Draft;
//! accepted edits use the same Project Command path as the declaration page.
use super::*;
use blueprint_editor::GraphTarget;
use blueprint_editor_frontend::author_members::{
    BlueprintAuthorForm, DeclarationContext, MemberFormEvent,
};
use blueprint_editor_frontend::member_variables::{
    MemberVariablesAuthor, MemberVariablesEvent, MemberVariablesOutcome, MemberVariablesPanel,
    MemberVariablesSubmission,
};

/// The stacked view is independent of the optional, full declaration editor.
/// Keep the original panel token until the shared command handler identifies its receipt.
pub(super) struct VariableTree {
    panel: MemberVariablesPanel,
    generation: u64,
    submission: Option<MemberVariablesSubmission>,
}

impl VariableTree {
    pub(super) fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        self.panel.outputs_mut()
    }

    pub(super) fn has_draft(&self, scene: &eui::UiScene) -> bool {
        self.panel.has_draft(scene)
    }

    pub(super) fn cancel_unconfirmed_draft(&mut self, ui: &mut eui::DeclarativeUi) {
        self.panel.cancel_unconfirmed_draft(ui);
    }
}

impl CellEditor {
    fn variable_drop_geometry(&self) -> Option<crate::blueprint_surface::CanvasGeometry> {
        let tree = self.variable_tree.as_ref()?;
        self.member_drop_geometry(
            "blueprint-variables",
            tree.generation,
            tree.panel.context()?,
        )
    }

    pub(super) fn member_drop_geometry(
        &self,
        view: &str,
        generation: u64,
        source: DeclarationContext,
    ) -> Option<crate::blueprint_surface::CanvasGeometry> {
        let controller = &self.project_controller;
        if generation != controller.application_session_generation()
            || !self.tool_view_visible(view)
            || !controller.standalone_blueprint_document()
            || !self.editor_area_visible()
            || self.application_run_ui.running()
            || self.application_run_ui.graph_trial_canvas.is_some()
            || self.has_blueprint_member_draft()
            || self.blueprint_member_submission.is_some()
            || !controller.can_modify_project()
            || controller.blueprint_author_admission_pending()
        {
            return None;
        }
        let context = controller.blueprint_edit_context()?;
        self.blueprint_views.canvas_geometry().filter(|geometry| {
            geometry.context == context && source.graph_context() == Some(context)
        })
    }

    pub(super) fn member_drop_point_available(&self, point: math::Vec2) -> bool {
        self.editor_documents
            .canvas_point_available(&self.declarative, point)
            && self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .topmost_blocking(point)
                .is_none()
    }

    pub(super) fn sync_variable_drop_geometry(&mut self, focused: bool) {
        let geometry = if focused {
            self.variable_drop_geometry()
        } else {
            None
        };
        if let Some(tree) = &mut self.variable_tree {
            tree.panel
                .set_drop_geometry(&mut self.declarative, geometry);
        }
    }

    pub(super) fn process_blueprint_variable_drops(&mut self) -> bool {
        let Some(tree) = &mut self.variable_tree else {
            return false;
        };
        for drop in tree.panel.take_variable_drops() {
            if self.variable_drop_geometry() == Some(drop.geometry)
                && self.member_drop_point_available(drop.point)
                && self
                    .blueprint_views
                    .drop_variable(drop, self.declarative.runtime_mut().scene_mut())
            {
                // Only one gesture may start a command or open a chooser per frame.
                return true;
            }
        }
        false
    }

    fn variable_default_edit_mode(&self) -> bool {
        !self.application_run_ui.running() && self.application_run_ui.graph_trial_canvas.is_none()
    }

    pub(super) fn sync_variable_tree(&mut self, slot: WidgetId) {
        let visible = self.tool_view_visible("blueprint-variables");
        let generation = self.project_controller.application_session_generation();
        if self.variable_tree.is_none() {
            if !visible || !self.author_surface_is_blueprint() {
                return;
            }
            let (root, mut panel) = MemberVariablesPanel::new(&self.declarative.theme());
            panel.enable_reference_navigation();
            let mounted =
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(slot, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::OverlayPanel>()
                            .expect("blueprint variable tree slot")
                            .add_child(
                                root,
                                eui::OverlaySlot {
                                    horizontal: eui::Align::Stretch,
                                    vertical: eui::Align::Stretch,
                                    ..Default::default()
                                },
                            )
                    });
            match mounted {
                Some(Ok(_)) => {
                    self.variable_tree = Some(VariableTree {
                        panel,
                        generation,
                        submission: None,
                    })
                }
                Some(Err(error)) => return self.set_status_left(error.to_string()),
                None => return,
            }
        }

        let active = self
            .author_surface_is_blueprint()
            .then(|| {
                self.project_controller
                    .active_document()
                    .map(|(asset, _)| asset)
            })
            .flatten();
        let edit_mode = self.variable_default_edit_mode();
        let controller = &mut self.project_controller;
        let tree = self.variable_tree.as_mut().unwrap();
        tree.panel
            .set_default_editing_enabled(&mut self.declarative, edit_mode);
        let target = controller.blueprint_graph_target();
        if tree.generation != generation
            || tree.panel.context().is_some_and(|context| {
                Some(context.asset) != active
                    || controller.current_project_id() != Some(context.project)
                    || target.is_none_or(|GraphTarget::Definition { definition, .. }| {
                        definition != context.definition
                    })
            })
        {
            // A reopened project can have exactly the same asset and revision.
            if let Err(error) = tree.panel.set_author(&mut self.declarative, None) {
                return self.set_status_left(error);
            }
            tree.generation = generation;
            tree.submission = None;
        } else if tree
            .panel
            .context()
            .is_some_and(|old| old.graph_context().map(|scope| scope.graph) != target)
        {
            // Selection and search belong to the definition. The form belongs
            // to its original graph, including during an asynchronous read.
            if let Err(error) = tree.panel.suspend_for_graph_change(&mut self.declarative) {
                return self.set_status_left(error);
            }
            if controller.blueprint_snapshot().is_none() {
                return;
            }
        }
        if !visible || active.is_none() {
            return;
        }
        let state = controller.blueprint_presentation_state();
        if state.is_suspended() {
            tree.panel.suspend(&mut self.declarative);
            return;
        }
        let source = state.context().filter(|context| {
            controller.current_project_id() == Some(context.project)
                && active == Some(context.asset)
                && target == Some(context.graph)
        });
        let author = source.and_then(|context| {
            let definition = controller.blueprint_snapshot()?.author_definition.clone()?;
            let mut availability = controller.blueprint_member_availability();
            if self.blueprint_member_submission.is_some() || controller.has_pending_operation() {
                availability.pending = true;
            }
            Some(MemberVariablesAuthor {
                context: DeclarationContext::from_graph(context, definition.id),
                definition,
                availability,
            })
        });
        let result = match author {
            Some(author) => tree.panel.set_author(&mut self.declarative, Some(author)),
            None => tree.panel.clear_for_read_gap(&mut self.declarative),
        };
        if let Err(error) = result {
            self.set_status_left(error);
        }
    }

    pub(super) fn process_variable_declaration_navigation(&mut self) -> bool {
        let Some((context, node)) = self.blueprint_views.take_variable_declaration() else {
            return false;
        };
        if !self.author_surface_is_blueprint()
            || self.project_controller.blueprint_edit_context() != Some(context)
        {
            return false;
        }
        if self.blueprint_maximize_project.is_some() {
            self.restore_blueprint_maximize();
        }
        self.show_blueprint_sidebar_view("blueprint-variables");
        self.sync_variable_tree(self.ids.blueprint_variables_panel);
        let result = self
            .variable_tree
            .as_mut()
            .ok_or_else(|| "变量面板未打开".to_string())
            .and_then(|tree| {
                tree.panel
                    .reveal_declaration(&mut self.declarative, context, node)
            });
        if let Err(message) = result {
            self.set_status_left(message);
        }
        true
    }

    fn locate_variable_reference(&mut self) {
        let Some(context) = self
            .project_controller
            .blueprint_edit_context()
            .filter(|context| {
                self.author_surface_is_blueprint()
                    && self.editor_area_visible()
                    && self
                        .variable_tree
                        .as_ref()
                        .and_then(|tree| tree.panel.context())
                        .and_then(|source| source.graph_context())
                        == Some(*context)
            })
        else {
            self.set_status_left("当前蓝图已变化，请重新选择变量".into());
            return;
        };
        let selected = self.project_controller.blueprint_selected_node();
        let Some((node, index, count)) = self
            .variable_tree
            .as_ref()
            .and_then(|tree| tree.panel.next_reference(context, selected))
        else {
            self.set_status_left("当前图没有此变量的引用".into());
            return;
        };
        if self.blueprint_views.focus_variable_reference(
            self.declarative.runtime_mut().scene_mut(),
            context,
            node,
        ) {
            let outcome = self.project_controller.blueprint_select_node(Some(node));
            self.apply_project_outcome(outcome);
            self.set_status_left(format!("当前图变量引用 {index}/{count}"));
        } else {
            self.set_status_left("当前画布无法定位该引用".into());
        }
    }

    pub(super) fn handle_variable_tree_action(&mut self, action: &eui::UiAction) -> bool {
        if self.variable_tree.is_none() || !self.tool_view_visible("blueprint-variables") {
            return false;
        }
        let edit_mode = self.variable_default_edit_mode();
        let tree = self.variable_tree.as_mut().unwrap();
        if tree.generation != self.project_controller.application_session_generation() {
            return false;
        }
        if action.kind == eui::UiActionKind::Activated
            && tree.panel.control_id("member-references") == Some(action.source)
        {
            self.locate_variable_reference();
            return true;
        }
        // A run can start between projection and activation/confirmation in one frame.
        tree.panel
            .set_default_editing_enabled(&mut self.declarative, edit_mode);
        let submission = match tree.panel.action(&mut self.declarative, action) {
            MemberVariablesEvent::Ignored => return false,
            MemberVariablesEvent::Handled => return true,
            MemberVariablesEvent::Submit(submission) => submission,
        };
        let context = submission.context;
        let controller = &mut self.project_controller;
        let valid = self.blueprint_member_submission.is_none()
            && controller.can_modify_project()
            && controller.blueprint_edit_context() == context.graph_context()
            && controller
                .active_document()
                .is_some_and(|(asset, _)| asset == context.asset)
            && controller
                .blueprint_member_availability()
                .reason(
                    context.graph_context(),
                    submission.request.operation.as_str(),
                )
                .is_none();
        let request = submission.request.clone();
        tree.submission = Some(submission);
        if valid && self.author_surface_is_blueprint() {
            self.submit_blueprint_member(
                super::blueprint_functions::MemberPage::VariableTree,
                context,
                request,
            );
            if self.blueprint_member_submission.is_some() {
                return true;
            }
        }
        // Preflight can fail before the host starts a command. A synchronous
        // terminal result has already consumed its token and is left untouched.
        self.finish_variable_tree_submission(Err("变量编辑来源或权限已改变，请核对后重试".into()));
        true
    }

    pub(super) fn finish_variable_tree_submission(&mut self, result: Result<(), String>) {
        if let Some(tree) = &mut self.variable_tree
            && let Some(submission) = tree.submission.take()
        {
            tree.panel.finish_submission(
                &mut self.declarative,
                &submission,
                result.map(|()| MemberVariablesOutcome::Changed),
            );
        }
    }
}

impl CellEditor {
    pub(super) fn show_blueprint_sidebar_view(&mut self, key: &str) {
        let Some((region, host_id, container)) = self.tool_view_owner(key) else {
            return;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(host_id, |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                host.set_active_key(&container);
                host.set_view_expanded(&container, key, true);
            });
        self.with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
    }

    pub(super) fn leave_blueprint_sidebar(&mut self) {
        // A collapsed view or hidden dock can still own the selected tab.
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.secondary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                if matches!(
                    host.active_key(),
                    Some(
                        "blueprint-variables"
                            | "blueprint-functions"
                            | "variable-declarations"
                            | "function-declarations"
                    )
                ) {
                    host.set_active_key("properties");
                }
            },
        );
    }

    pub(super) fn blueprint_declaration_visible(&self, key: &str) -> bool {
        self.tool_view_visible(key)
    }

    pub(super) fn poll_blueprint_declarations(&mut self) {
        // Receipts belong to the author session, even if both pages are hidden.
        self.finish_blueprint_member_submission();
        if self.blueprint_declaration_visible("variable-declarations") {
            let _ = self.refresh_blueprint_variables(false);
        }
        if self.blueprint_declaration_visible("function-declarations") {
            let _ = self.refresh_blueprint_functions(false);
        }
    }

    pub(super) fn open_blueprint_variables(&mut self) -> Result<(), String> {
        self.refresh_blueprint_variables(self.blueprint_variables.is_none())
    }

    pub(super) fn refresh_blueprint_variables(&mut self, force: bool) -> Result<(), String> {
        if !force && self.blueprint_variables.is_none() {
            return Ok(());
        }
        if !self.author_surface_is_blueprint() {
            self.sync_blueprint_variables();
            return Err("请先打开蓝图资源或进入资源 Logic 视图".into());
        }
        let Some(context) = self.project_controller.blueprint_edit_context() else {
            self.sync_blueprint_variables();
            return Err("当前蓝图尚未加载".into());
        };
        if !self
            .project_controller
            .active_document()
            .is_some_and(|(asset, _)| asset == context.asset)
        {
            self.sync_blueprint_variables();
            return Err("当前资源与蓝图作者读取未对齐".into());
        }
        let Some(definition) = self
            .project_controller
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.author_definition.as_ref())
        else {
            self.sync_blueprint_variables();
            return Err("当前蓝图没有可编辑定义".into());
        };
        let definition = definition.clone();
        let declaration = DeclarationContext::from_graph(context, definition.id);
        let mut changed = self
            .blueprint_variables
            .as_ref()
            .is_none_or(|form| form.context() != declaration);
        if changed
            && !force
            && let Some(form) = self.blueprint_variables.as_mut()
        {
            match form.refresh_unchanged_context(declaration, definition.clone()) {
                Ok(true) => changed = false,
                Ok(false) => {}
                Err(error) => {
                    if form.has_draft(self.declarative.runtime().scene()) {
                        return Err(error);
                    }
                }
            }
        }
        if force || changed {
            let (root, mut form) = BlueprintAuthorForm::new_variables_shared(
                declaration,
                definition.clone(),
                &self.declarative.theme(),
            );
            self.install_blueprint_variables(root)?;
            form.install_rows(&mut self.declarative);
            self.blueprint_variables = Some(form);
        }
        self.sync_blueprint_variables();
        Ok(())
    }

    fn install_blueprint_variables(&mut self, root: eui::WidgetRef) -> Result<(), String> {
        self.attach_declaration_editor("variable-declarations");
        let mut result = Ok(());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.variable_declarations_panel,
            |widget| {
                let panel = widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .expect("blueprint variables slot");
                let old_ids = panel.children().map(|child| child.id()).collect::<Vec<_>>();
                for id in old_ids {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map(|_| ())
                    .map_err(|error| error.to_string());
            },
        );
        result
    }

    fn sync_blueprint_variables(&mut self) {
        let availability = self.project_controller.blueprint_member_availability();
        let context = self.project_controller.blueprint_edit_context();
        if let Some(form) = &self.blueprint_variables {
            let unavailable = availability.reason(context, form.declaration_operation(false));
            let enabled = unavailable.is_none()
                && self.project_controller.can_modify_project()
                && self.blueprint_member_submission.is_none()
                && !self.project_controller.has_pending_operation()
                && self.project_controller.blueprint_edit_context()
                    == form.context().graph_context()
                && self
                    .project_controller
                    .active_document()
                    .is_some_and(|(asset, _)| asset == form.context().asset)
                && self.author_surface_is_blueprint();
            form.sync(
                &mut self.declarative,
                enabled,
                unavailable
                    .as_deref()
                    .unwrap_or("修改只保存在当前表单；确认后提交一次作品事务。"),
            );
        }
    }

    pub(super) fn handle_blueprint_variables_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(form) = self.blueprint_variables.as_ref() else {
            return false;
        };
        let context = form.context();
        let navigation = form.is_navigation(action);
        let same_scope = self
            .project_controller
            .blueprint_edit_context()
            .is_some_and(|current| {
                current.project == context.project
                    && current.asset == context.asset
                    && context
                        .graph_context()
                        .is_some_and(|original| original.graph == current.graph)
            });
        if (self.project_controller.blueprint_edit_context() != context.graph_context()
            && !(navigation && same_scope))
            || !self
                .project_controller
                .active_document()
                .is_some_and(|(asset, _)| asset == context.asset)
            || !self.author_surface_is_blueprint()
            || self.project_controller.has_pending_operation()
            || (!self.project_controller.can_modify_project() && !form.is_navigation(action))
        {
            return false;
        }
        match self.blueprint_variables.as_mut().unwrap().action(action) {
            Ok(None) => false,
            Ok(Some(MemberFormEvent::OpenGraph(graph))) => {
                if self.project_controller.select_blueprint_graph_target(graph) {
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = "正在打开蓝图函数图".into()
                    });
                }
                true
            }
            Ok(Some(MemberFormEvent::Changed)) => true,
            Ok(Some(MemberFormEvent::Rebuild)) => {
                let root = self
                    .blueprint_variables
                    .as_mut()
                    .unwrap()
                    .rebuild(&self.declarative.theme());
                if let Err(error) = self.install_blueprint_variables(root) {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                } else {
                    self.blueprint_variables
                        .as_mut()
                        .unwrap()
                        .install_rows(&mut self.declarative);
                }
                self.sync_blueprint_variables();
                true
            }
            Err(error) => {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                self.sync_blueprint_variables();
                true
            }
            Ok(Some(MemberFormEvent::Submit(intent))) => {
                if self
                    .blueprint_variables
                    .as_ref()
                    .unwrap()
                    .has_composition(self.declarative.runtime().scene())
                {
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = "请先结束输入法组合再确认声明".into()
                    });
                    return true;
                }
                self.submit_blueprint_member(
                    super::blueprint_functions::MemberPage::Variables,
                    context,
                    intent,
                );
                self.sync_blueprint_variables();
                true
            }
        }
    }
}
