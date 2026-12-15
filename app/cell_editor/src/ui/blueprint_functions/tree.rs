//! Production host for the reusable function tree. Only the project controller
//! may accept edits. The frontend correlates the original submission and projection.
use super::*;
use blueprint_editor::GraphTarget;
use blueprint_editor_frontend::member_functions::{
    MemberFunctionsAuthor, MemberFunctionsEvent, MemberFunctionsOutcome, MemberFunctionsPanel,
    MemberFunctionsSubmission,
};

pub(in crate::ui) struct FunctionTree {
    panel: MemberFunctionsPanel,
    generation: u64,
    pending: Option<MemberFunctionsSubmission>,
}

impl FunctionTree {
    pub(in crate::ui) fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        self.panel.outputs_mut()
    }

    pub(in crate::ui) fn has_draft(&self, scene: &eui::UiScene) -> bool {
        self.panel.has_draft(scene)
    }

    pub(in crate::ui) fn cancel_unconfirmed_draft(&mut self, ui: &mut eui::DeclarativeUi) -> bool {
        self.panel.cancel_unconfirmed_draft(ui)
    }
}

impl CellEditor {
    fn function_drop_geometry(&self) -> Option<crate::blueprint_surface::CanvasGeometry> {
        let tree = self.function_tree.as_ref()?;
        if !self
            .project_controller
            .blueprint_declaration_semantics_current()
        {
            return None;
        }
        self.member_drop_geometry(
            "blueprint-functions",
            tree.generation,
            tree.panel.context()?,
        )
    }

    pub(in crate::ui) fn sync_function_drop_geometry(&mut self, focused: bool) {
        let geometry = focused.then(|| self.function_drop_geometry()).flatten();
        if let Some(tree) = &mut self.function_tree {
            tree.panel
                .set_drop_geometry(&mut self.declarative, geometry);
        }
    }

    pub(in crate::ui) fn process_blueprint_function_drops(&mut self) -> bool {
        let Some(tree) = &mut self.function_tree else {
            return false;
        };
        for drop in tree.panel.take_drops() {
            if self.function_drop_geometry() == Some(drop.geometry)
                && self.member_drop_point_available(drop.point)
                && self
                    .blueprint_views
                    .drop_function(drop, self.declarative.runtime_mut().scene_mut())
            {
                return true;
            }
        }
        false
    }

    pub(in crate::ui) fn sync_function_tree(&mut self, host: WidgetId) {
        let visible = self.tool_view_visible("blueprint-functions");
        let generation = self.project_controller.application_session_generation();
        if self.function_tree.is_none() {
            if !visible || !self.author_surface_is_blueprint() {
                return;
            }
            let (root, panel) = MemberFunctionsPanel::new(&self.declarative.theme());
            let mounted =
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(host, |widget| {
                        let slot = widget.as_any_mut().downcast_mut::<eui::OverlayPanel>()?;
                        slot.add_child(
                            root,
                            eui::OverlaySlot {
                                horizontal: eui::Align::Stretch,
                                vertical: eui::Align::Stretch,
                                ..Default::default()
                            },
                        )
                        .ok()
                    });
            if mounted.flatten().is_none() {
                self.set_status_left("无法挂载函数树".into());
                return;
            }
            self.function_tree = Some(FunctionTree {
                panel,
                generation,
                pending: None,
            });
        }
        let active = self
            .author_surface_is_blueprint()
            .then(|| {
                self.project_controller
                    .active_document()
                    .map(|(asset, _)| asset)
            })
            .flatten();
        let controller = &mut self.project_controller;
        let tree = self.function_tree.as_mut().unwrap();
        let target = controller.blueprint_graph_target();
        if generation != tree.generation
            || tree.panel.context().is_some_and(|old| {
                Some(old.asset) != active
                    || controller.current_project_id() != Some(old.project)
                    || target.is_none_or(|GraphTarget::Definition { definition, .. }| {
                        definition != old.definition
                    })
            })
        {
            if let Err(error) = tree.panel.set_author(&mut self.declarative, None) {
                return self.set_status_left(error);
            }
            tree.generation = generation;
            tree.pending = None;
        } else if tree
            .panel
            .context()
            .is_some_and(|old| old.graph_context().map(|scope| scope.graph) != target)
        {
            // Changing graph retires the old snapshot before its replacement
            // arrives. Keep the definition's navigation, never its edit token.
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
        let current = controller.blueprint_declaration_semantics_current();
        let pending =
            self.blueprint_member_submission.is_some() || controller.has_pending_operation();
        let author = source.and_then(|context| {
            let definition = controller.blueprint_snapshot()?.author_definition.clone()?;
            let mut availability = controller.blueprint_member_availability();
            availability.pending |= !current || pending;
            Some(MemberFunctionsAuthor {
                context: DeclarationContext::from_graph(context, definition.id),
                definition,
                availability,
            })
        });
        if let Err(error) = tree.panel.set_author(&mut self.declarative, author) {
            return self.set_status_left(error);
        }
        if !current
            && !pending
            && tree.panel.context().is_some()
            && !tree.has_draft(self.declarative.runtime().scene())
        {
            controller.request_blueprint_declaration_read();
        }
    }

    pub(in crate::ui) fn handle_function_tree_action(&mut self, action: &eui::UiAction) -> bool {
        if self.function_tree.is_none() || !self.tool_view_visible("blueprint-functions") {
            return false;
        }
        let tree = self.function_tree.as_mut().unwrap();
        if tree.generation != self.project_controller.application_session_generation() {
            return false;
        }
        match tree.panel.action(&mut self.declarative, action) {
            MemberFunctionsEvent::Ignored => return false,
            MemberFunctionsEvent::Handled => {}
            MemberFunctionsEvent::Navigate(context, graph) => {
                if self.project_controller.blueprint_edit_context() == context.graph_context()
                    && self.author_surface_is_blueprint()
                    && self
                        .project_controller
                        .active_document()
                        .is_some_and(|(asset, _)| asset == context.asset)
                    && !self.project_controller.has_pending_operation()
                {
                    self.project_controller.select_blueprint_graph_target(
                        GraphTarget::Definition {
                            definition: context.definition,
                            graph,
                        },
                    );
                }
            }
            MemberFunctionsEvent::Submit(submission) => {
                let context = submission.context;
                let request = submission.request.clone();
                tree.pending = Some(submission);
                if self.blueprint_member_submission.is_some()
                    || self.project_controller.has_pending_operation()
                    || !self.project_controller.can_modify_project()
                    || self
                        .project_controller
                        .blueprint_member_availability()
                        .reason(context.graph_context(), request.operation.as_str())
                        .is_some()
                {
                    self.finish_function_tree_submission(
                        Err("当前无法修改函数，请稍后再试".into()),
                    );
                    return true;
                }
                self.submit_blueprint_member(MemberPage::FunctionTree, context, request);
                if self.blueprint_member_submission.is_none() {
                    // A preflight rejection never reached the command port. A synchronous
                    // terminal receipt, if any, already consumed this submission token.
                    self.finish_function_tree_submission(Err(
                        "函数来源已变化，请重新核对声明".into()
                    ));
                }
            }
        }
        true
    }

    pub(super) fn finish_function_tree_submission(&mut self, result: Result<(), String>) {
        if let Some(tree) = self.function_tree.as_mut()
            && let Some(submission) = tree.pending.take()
        {
            tree.panel.finish_submission(
                &mut self.declarative,
                &submission,
                result.map(|_| MemberFunctionsOutcome::Changed),
            );
        }
    }
}
