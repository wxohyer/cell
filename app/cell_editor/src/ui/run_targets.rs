//! Explicit execution targets. These intents never rewrite main or publish author state.
use super::*;
use crate::application_run_control::{GraphTrialAuxiliary, GraphTrialCanvas, RunPurpose};
use crate::blueprint_actions::BlueprintEditContext;
use eui_components::SideBarHost;
use ui_editor_frontend::author_view::{UiAuthorMode, UiAuthorSurface};
impl CellEditor {
    pub(super) fn build_graph_trial_canvas(
        &self,
        input: &crate::run_compile::PreparedRunInput,
    ) -> Result<Option<(eui::WidgetRef, GraphTrialCanvas)>, String> {
        // 允许纯蓝图以及场景、预制体、UI 内嵌蓝图在图试跑时打开可视化调试画布
        if !matches!(self.application_run_ui.purpose, RunPurpose::GraphTrial(_))
            || !input.frozen.assets.get(&input.frozen.root).is_some_and(|asset| {
                matches!(
                    &asset.kind,
                    db::AssetKind::Blueprint
                        | db::AssetKind::Scene
                        | db::AssetKind::Prefab
                        | db::AssetKind::Effect
                ) || matches!(&asset.kind, db::AssetKind::Custom(kind) if kind == "ui" || kind == "cell.effect")
            })
        {
            return Ok(None);
        }
        let effect_targets = if input.entry == crate::run_compile::RunEntryKind::Effect {
            let root = &input.frozen.assets[&input.frozen.root];
            let cell_3d::asset::AssetData::Effect(effect) =
                cell_3d::asset::AssetDocument::decode(&root.bytes)
                    .map_err(|error| error.to_string())?
                    .data
            else {
                return Err("冻结来源不是特效".into());
            };
            effect
                .attachment
                .map(|attachment| std::sync::Arc::new(attachment.slot.targets))
        } else {
            None
        };
        let selection = input.trial_graph.ok_or("缺少冻结试跑图身份")?;
        let source = input
            .programs
            .get(&input.frozen.root)
            .and_then(|program| program.definition_source)
            .filter(|source| source.definition == selection.definition)
            .ok_or("缺少试跑图的冻结代码来源")?;
        let definition = super::blueprint_navigation::frozen_blueprint_definition(input, source)?;
        let graph = definition
            .graphs
            .iter()
            .find(|graph| graph.id == selection.graph)
            .ok_or("冻结试跑图不存在")?;
        let editor = blueprint_editor::BlueprintEditor::from_graph_data(&graph.data)
            .map_err(|error| error.to_string())?;
        let (canvas, document) =
            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                &self.declarative.theme(),
            );
        document.views.sync(
            Some(std::sync::Arc::new(editor)),
            None,
            "图试跑 · 只读".into(),
        );
        document.views.configure_graph_trial();
        document.views.sync_input_event_icons(&definition);
        // A bound resource can be mounted later by a handler. Keep its real host
        // available for the whole trial, even while no visual instance is mounted.
        let visual = input.frozen.assets.values().any(|asset| match &asset.kind {
            db::AssetKind::Scene | db::AssetKind::Prefab | db::AssetKind::Effect => true,
            db::AssetKind::Custom(kind) => kind == "ui" || kind == "cell.effect",
            _ => false,
        });
        let alternate_view = visual.then(|| {
            crate::application_run_surface::ApplicationRunSurface::widget(
                self.application_run_ui.shared.clone(),
            )
        });
        Ok(Some((
            canvas,
            GraphTrialCanvas {
                effect_targets,
                views: document.views,
                source,
                graph: graph.id,
                alternate_view,
                last_trace: None,
                input_focus_generation: None,
                pointer_click: Default::default(),
                auxiliary: Vec::new(),
            },
        )))
    }

    pub(super) fn set_graph_trial_canvas_visible(
        &mut self,
        show_canvas: bool,
    ) -> Result<(), String> {
        use crate::application_run_surface::ApplicationRunSurface;

        if !show_canvas
            && let Some(error) = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .and_then(|live| live.effect_presentation_error.clone())
        {
            return Err(error);
        }
        let showing_canvas = self.application_run_ui.graph_trial_canvas_visible();
        let canvas = self
            .application_run_ui
            .graph_trial_canvas
            .as_mut()
            .ok_or("当前没有图试跑")?;
        if showing_canvas == show_canvas {
            return Ok(());
        }
        if canvas.alternate_view.is_none() {
            return Err("图试跑没有可切换的画面".into());
        }
        let scene = self.declarative.runtime_mut().scene_mut();
        if showing_canvas {
            canvas.views.cancel_input_drafts(scene);
        } else if let Some(view) = self.application_run_ui.view {
            scene.with_widget_mut_preserving_structure(view, |widget| {
                if let Some(surface) = widget.as_any_mut().downcast_mut::<ApplicationRunSurface>() {
                    surface.retire_input();
                }
            });
        }
        let view = scene
            .with_widget_mut(self.ids.workbench, |widget| {
                let workbench = widget.as_any_mut().downcast_mut::<Workbench>()?;
                if !workbench.has_exclusive_body() {
                    return None;
                }
                let next = canvas.alternate_view.take()?;
                let id = next.id();
                canvas.alternate_view = workbench.set_exclusive_body(Some(next));
                Some(id)
            })
            .flatten()
            .ok_or("图试跑没有可切换的画面")?;
        canvas.pointer_click.cancel();
        canvas.input_focus_generation = None;
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.run.blueprint_input_parts().1.retire();
            live.surface_visible = false; // The next layout admits the newly visible host.
        }
        self.application_run_ui.view = Some(view);
        self.declarative.runtime_mut().focus_widget(view);
        self.application_run_ui.request_runtime_progress();
        Ok(())
    }

    pub(super) fn remember_graph_trial_auxiliary(
        &mut self,
        region: WorkbenchRegion,
        host: WidgetId,
    ) {
        let Some(canvas) = &self.application_run_ui.graph_trial_canvas else {
            return;
        };
        if canvas.auxiliary.iter().any(|saved| saved.host == host) {
            return;
        }
        let scene = self.declarative.runtime().scene();
        let visible = scene.with_widget(self.ids.workbench, |widget| {
            let state = widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state();
            match region {
                WorkbenchRegion::PrimarySideBar => state.primary_side_bar_visible,
                WorkbenchRegion::SecondarySideBar => state.secondary_side_bar_visible,
                WorkbenchRegion::Panel => state.panel_visible,
                _ => false,
            }
        });
        let tools = ["debugger", "run-output"].into_iter().filter_map(|key| {
            self.tool_view_owner(key)
                .filter(|(_, owner, _)| *owner == host)
                .map(|(_, _, container)| (key, container))
        });
        let selection = scene.with_widget(host, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            let expanded = tools.filter_map(|(key, container)| {
                host.view_expanded(&container, key)
                    .map(|expanded| (key, container, expanded))
            });
            (host.active_key().map(str::to_owned), expanded.collect())
        });
        if let (Some(visible), Some((active_key, tool_expansion))) = (visible, selection)
            && let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas
        {
            canvas.auxiliary.push(GraphTrialAuxiliary {
                region,
                host,
                visible,
                active_key,
                tool_expansion,
            });
        }
    }

    pub(super) fn restore_graph_trial_auxiliary(&mut self, auxiliary: Vec<GraphTrialAuxiliary>) {
        for saved in auxiliary {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(saved.host, |widget| {
                    let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                    if let Some(key) = saved.active_key {
                        host.set_active_key(&key);
                    }
                    for (key, container, expanded) in saved.tool_expansion {
                        host.set_view_expanded(&container, key, expanded);
                    }
                });
            self.with_workbench_mut(|workbench| {
                workbench.set_region_visible(saved.region, saved.visible);
            });
        }
    }

    pub(super) fn current_graph_trial(&self) -> Option<(BlueprintEditContext, u64)> {
        let current = self.project_controller.blueprint_edit_context()?;
        self.application_graph_target().filter(|(frozen, _)| {
            current.project == frozen.project
                && current.asset == frozen.asset
                && current.graph == frozen.graph
        })
    }
    pub(super) fn explicit_run_start_guard(&self) -> Result<(), String> {
        if !self.editor_area_visible() {
            return Err("请先显示当前资源的编辑区".into());
        }

        if self.project_settings.blocks_author_action() {
            return Err("请先完成或关闭项目设置".into());
        }
        match self.author_start_gate() {
            super::application_run::AuthorStartGate::Ready => {}
            super::application_run::AuthorStartGate::DraftActive => {
                return Err("请先确认或取消当前编辑，再启动运行".into());
            }
            super::application_run::AuthorStartGate::Pending => {
                return Err("请等待作者操作的确切回执，再启动运行".into());
            }
        }
        if self.application_run_ui.running() || self.application_run_ui.tasks.is_pending() {
            return Err("请先终止当前项目运行或图试跑".into());
        }
        Ok(())
    }
    pub(super) fn try_current_graph(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        if !self.author_surface_is_blueprint() {
            return Err("请先打开要试跑的逻辑图".into());
        }
        let context = self
            .project_controller
            .blueprint_edit_context()
            .ok_or("当前逻辑图尚未就绪")?;
        self.start_application_graph(context)
    }
    pub(super) fn test_current_ui(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        let (_, asset, kind, ..) = self
            .editor_documents
            .titlebar_document_with_auxiliary(&self.declarative, None)
            .ok_or("请先打开要测试的界面")?;
        if kind != EditorKind::Ui
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return Err("测试当前界面只适用于当前UI资源".into());
        }
        self.start_application_ui_test(asset)
    }
    pub(super) fn stop_current_graph_trial(&mut self) -> Result<(), String> {
        self.current_graph_trial()
            .ok_or("当前图没有正在进行的试跑")?;
        self.stop_application_run();
        Ok(())
    }
    pub(super) fn restartable_graph_trial(&self) -> Option<BlueprintEditContext> {
        let RunPurpose::GraphTrial(graph) = self.application_run_ui.purpose else {
            return None;
        };
        (self.application_run_ui.graph_trial_canvas.is_some()
            && self.application_run_ui.bound_session_generation
                == Some(self.project_controller.application_session_generation())
            && self.project_controller.blueprint_edit_context() == Some(graph)
            && self.author_start_gate() == super::application_run::AuthorStartGate::Ready
            && !self.application_run_ui.tasks.is_pending()
            && !self.function_libraries.is_visible())
        .then_some(graph)
    }
    pub(super) fn reset_graph_trial(&mut self) -> Result<(), String> {
        let graph = self.restartable_graph_trial().ok_or("当前图试跑无法重启")?;
        self.stop_application_run();
        self.start_application_graph(graph)
    }
    pub(super) fn preview_current_resource(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        let (project, asset, kind, ..) = self
            .editor_documents
            .active_titlebar_document(&self.declarative)
            .ok_or("请先打开要预览的资源")?;
        if self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return Err("资源预览目标已经改变".into());
        }
        match kind {
            EditorKind::Ui => {
                if self.ui_author_surface() != Some(UiAuthorSurface::Layout) {
                    self.set_ui_author_surface(UiAuthorSurface::Layout)?;
                }
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or("界面资源视图已关闭")?;
                views.activate_titlebar_mode(UiAuthorMode::Preview);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                self.sync_editor_titlebar();
                Ok(())
            }
            EditorKind::Scene => self.start_scene_behavior_preview(asset),
            EditorKind::Prefab | EditorKind::Effect => self.set_spatial_author_surface(
                crate::spatial_author_document::SceneAuthorSurface::Layout,
            ),
            _ => Err("此资源没有独立预览，请使用试跑当前图".into()),
        }
    }
    pub(super) fn handle_explicit_run_command(
        &mut self,
        command: CellEditorCommand,
    ) -> Option<Result<(), String>> {
        match command {
            CellEditorCommand::TestCurrentUi => Some(self.test_current_ui()),
            CellEditorCommand::PreviewCurrentResource => Some(self.preview_current_resource()),
            CellEditorCommand::TryCurrentGraph => Some(self.try_current_graph()),
            _ => None,
        }
    }
    pub(super) fn explicit_run_command_enabled(&self, command: CellEditorCommand) -> Option<bool> {
        self.explicit_run_command_enabled_with_gate(command, &std::cell::OnceCell::new())
    }

    /// A menu projection may share this read-only gate for one synchronous pass.
    /// Actual execution still rechecks `explicit_run_start_guard` at action time.
    pub(super) fn explicit_run_command_enabled_with_gate(
        &self,
        command: CellEditorCommand,
        ready: &std::cell::OnceCell<bool>,
    ) -> Option<bool> {
        let applicable = match command {
            CellEditorCommand::TestCurrentUi => self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Ui),
            CellEditorCommand::PreviewCurrentResource => matches!(
                self.project_controller.active_document(),
                Some((
                    _,
                    EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                ))
            ),
            CellEditorCommand::TryCurrentGraph => {
                self.author_surface_is_blueprint()
                    && self.project_controller.blueprint_edit_context().is_some()
            }
            _ => return None,
        };
        Some(applicable && *ready.get_or_init(|| self.explicit_run_start_guard().is_ok()))
    }
}
