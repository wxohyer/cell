//! Scene 属性展示与可丢弃交互草稿；Host 提供授权只读帧并执行类型化决策。
use crate::{
    inspector_material::{
        MaterialActionGate, MaterialDecision, MaterialEditState, MaterialOption, MaterialTextStatus,
    },
    inspector_transform::{
        SceneInspectorVersion, TransformDraft, TransformEditState, TransformSync,
    },
    inspector_widgets::{SceneInspectorWidgetState, SceneInspectorWidgets, TransformInspectorWork},
    scene_document_view::SceneCanvasIds,
};
use cell_3d::document::{SceneEntityId, SceneTransform};
use db::{AssetId, ProjectId};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use scene_editor::SceneResourceSnapshot;

#[path = "inspector_section.rs"]
pub mod section;

type Version = SceneInspectorVersion;

/// Host 授权的单帧属性输入，汇总 Scene 来源、选择、权限及加载/提交状态。
pub struct SceneUiFrame<'a> {
    pub active: bool,
    pub snapshot: Option<&'a SceneResourceSnapshot>,
    pub project: Option<ProjectId>,
    pub scene_asset: Option<AssetId>,
    pub selected: Option<SceneEntityId>,
    pub selected_entities: &'a [SceneEntityId],
    pub has_scene_error: bool,
    pub edit_ready: bool,
    pub pending_author: bool,
    pub write_access: bool,
    pub residency_loading: bool,
    pub selected_prefab: bool,
    pub inspector_is_editor: bool,
    pub viewport_transform: Option<SceneTransform>,
    pub preview_error: Option<&'a str>,
    pub scene_status: String,
}

#[derive(Clone, Copy, Debug, Default)]
/// Host 收集的帧内指针、取消与窗口焦点状态，供窄界面适配路径消费。
pub struct SceneFrameInput {
    pub primary_pressed: bool,
    pub primary_released: bool,
    pub primary_down: bool,
    pub cancel_requested: bool,
    pub window_focused: Option<bool>,
}

/// 协调 Scene 属性面板、组件编辑及本地草稿，产生类型化决策，正式命令由 Host 执行。
pub struct SceneUi {
    pub viewport: WidgetId,
    pub hierarchy: WidgetId,
    widgets: SceneInspectorWidgets,
    section: section::SectionInspector,
    components: crate::inspector_components::ComponentInspectors,
    material: MaterialEditState,
    transform: TransformEditState,
    accepted_transform: Option<TransformDraft>,
    transform_open: bool,
    pointer_down: bool,
    cancelled: bool,
    parameter_edit: Option<(WidgetId, crate::inspector_components::ParameterAction)>,
    parameter_commit: bool,
    preview_blocked: bool,
    transform_rejection: Option<&'static str>,
    rejected_transform_axis: Option<usize>,
    entity_target: Option<(Version, SceneEntityId)>,
    entity_targets: Vec<SceneEntityId>,
}

impl SceneUi {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneUi".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            viewport: WidgetId::new_v4(),
            hierarchy: id("scene-hierarchy")?,
            widgets: SceneInspectorWidgets::new(output)?,
            section: section::SectionInspector::new(output)?,
            components: crate::inspector_components::ComponentInspectors::new(output)?,
            material: MaterialEditState::default(),
            transform: TransformEditState::default(),
            accepted_transform: None,
            transform_open: false,
            pointer_down: false,
            cancelled: false,
            parameter_edit: None,
            parameter_commit: false,
            preview_blocked: false,
            transform_rejection: None,
            rejected_transform_axis: None,
            entity_target: None,
            entity_targets: Vec::new(),
        })
    }

    pub fn set_canvas_ids(&mut self, ids: SceneCanvasIds) {
        self.viewport = ids.viewport;
        self.widgets.set_canvas_ids(ids);
    }

    /// 已授权目录选项；不加载资源，也不修改作者状态。
    pub fn set_audio_options(&mut self, options: Vec<crate::inspector_audio::AudioClipOption>) {
        self.components.set_audio_options(options);
    }
    pub fn set_surface_sources(
        &mut self,
        sources: Vec<crate::inspector_ui_surface::SurfaceSourceOption>,
    ) {
        self.components.set_surface_sources(sources);
    }
    pub fn ui_surface_action(
        &self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<(
        crate::inspector_components::ParameterAction,
        Result<Option<cell_3d::ui_surface::UiSurface>, String>,
    )> {
        self.components.ui_surface_action(ui, action)
    }

    pub fn inspector_outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs = self.components.outputs_mut();
        outputs.extend(self.widgets.outputs_mut());
        outputs
    }

    pub fn transform_control_id(&self, name: &str) -> Option<WidgetId> {
        self.widgets.transform_control_id(name)
    }

    pub fn transform_inspector_work(&self) -> &TransformInspectorWork {
        self.widgets.transform_work()
    }

    pub fn material_summary_label_ids(&self) -> Option<(WidgetId, WidgetId)> {
        self.components.label_ids()
    }
    pub fn material_pin_status_id(&self) -> Option<WidgetId> {
        self.components.pin_status_id()
    }

    pub fn material_control_id(&self, name: &str) -> Option<WidgetId> {
        self.components.control_id(None, name)
    }
    pub fn component_control_id(
        &self,
        component: cell_3d::document::SceneComponentId,
        name: &str,
    ) -> Option<WidgetId> {
        self.components.control_id(Some(component), name)
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: SceneUiFrame<'_>,
        options: impl FnOnce() -> Result<Vec<MaterialOption>, String>,
    ) {
        let editing_axis = self.transform.editing_axis();
        self.preview_blocked = frame.preview_error.is_some();
        if self.preview_blocked {
            self.transform.block_preview();
            self.components.block_preview(self.pointer_down);
        }
        let active = frame.active;
        // 待处理写入不应使上次接受的值消失。展示与编辑权限分离；
        // 保留快照不是写入凭据。
        let snapshot = frame.snapshot.filter(|s| {
            Some(s.project) == frame.project && Some(s.scene_asset) == frame.scene_asset
        });
        let current = snapshot.filter(|_| !frame.has_scene_error);
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        let selected = frame.selected;
        self.entity_target = version.zip(selected);
        self.entity_targets = if version.is_some() {
            frame.selected_entities.to_vec()
        } else {
            Vec::new()
        };
        let accepted_basis = self
            .accepted_transform
            .map(|draft| (draft.version, draft.entity));
        self.accepted_transform = snapshot.and_then(|s| {
            let entity = selected?;
            let version = version?;
            let transform = *s.scene.transform(entity)?;
            self.accepted_transform
                .filter(|cached| {
                    cached.version == version
                        && cached.entity == entity
                        && cached.transform == transform
                })
                .or_else(|| Some(TransformDraft::new(version, entity, transform)))
        });
        let accepted = self.accepted_transform;
        let transform_basis_changed =
            accepted.map(|draft| (draft.version, draft.entity)) != accepted_basis;
        let ready = current.is_some() && frame.edit_ready && !self.preview_blocked;
        let show_transform = active && frame.inspector_is_editor && accepted.is_some();
        self.transform_open =
            show_transform && self.widgets.transform_expanded(ui.runtime().scene());
        let transform_ready = ready && frame.write_access && frame.viewport_transform.is_none();
        if !self.transform_open || !transform_ready {
            self.transform.cancel_edit();
        }
        let projection = self.transform.sync(TransformSync {
            accepted,
            version,
            current: current.is_some(),
            author_pending: frame.pending_author,
            inspector_is_editor: show_transform,
            ready: transform_ready,
        });
        if let Some(axis) = editing_axis
            && (projection.owner_changed
                || projection.basis_changed
                || !self.transform_open
                || !transform_ready)
        {
            self.widgets.retire_transform_edit(ui, axis);
        }
        let mixed = snapshot.and_then(|s| {
            crate::inspector_transform::MixedTransformSummary::from_selection(
                &s.scene,
                frame.selected_entities,
            )
        });
        let name = snapshot
            .and_then(|snapshot| selected.and_then(|id| snapshot.scene.entities.get(&id)))
            .map(|entity| {
                if let Some(mixed) = mixed {
                    let suffix = if mixed.has_mixed_axes() || mixed.mixed_active {
                        " · 含混合值"
                    } else {
                        ""
                    };
                    format!("{} 个对象（主：{}）{suffix}", mixed.count, entity.name)
                } else {
                    entity.name.clone()
                }
            })
            .unwrap_or_else(|| "请选择场景对象".into());
        self.widgets.sync(
            ui,
            SceneInspectorWidgetState {
                transform: projection.visible,
                viewport_transform: frame.viewport_transform,
                show_transform,
                transform_open: self.transform_open,
                transform_basis_changed,
                enabled: show_transform && frame.write_access && !self.preview_blocked,
                ready,
                submitted: self.transform.submitted.is_some(),
                linked_scale: self.transform.linked_scale,
                write_enabled: [
                    ready,
                    ready && frame.selected_prefab,
                    ready && selected.is_some(),
                    ready && current.is_some_and(|snapshot| snapshot.author_dirty),
                ],
                import_enabled: active
                    && frame.write_access
                    && !frame.pending_author
                    && !frame.residency_loading,
                selected_name: name,
                entity_active: snapshot.and_then(|s| {
                    selected
                        .and_then(|entity| s.scene.entities.get(&entity).map(|owner| owner.active))
                }),
                entity_active_mixed: mixed.is_some_and(|summary| summary.mixed_active),
                mixed_axes: mixed.map_or([false; 9], |summary| summary.mixed_axes),
                status: frame
                    .preview_error
                    .map_or_else(|| frame.scene_status.clone(), preview_failure_status),
            },
        );
        self.section.sync(
            ui,
            snapshot
                .zip(selected)
                .filter(|_| active && frame.inspector_is_editor)
                .and_then(|(s, entity)| {
                    Some(section::SectionApplyRequest {
                        version: version?,
                        entity,
                        plane: s.scene.entities.get(&entity)?.section_plane,
                    })
                }),
            ready && frame.write_access && frame.inspector_is_editor,
            frame.pending_author,
        );
        self.sync_components(ui, snapshot, version, frame, ready, options);
    }

    fn sync_components(
        &mut self,
        ui: &mut DeclarativeUi,
        snapshot: Option<&SceneResourceSnapshot>,
        version: Option<Version>,
        frame: SceneUiFrame<'_>,
        ready: bool,
        options: impl FnOnce() -> Result<Vec<MaterialOption>, String>,
    ) {
        let entity = frame.selected;
        let (context, failure) = self.material.context(
            snapshot,
            version,
            entity,
            frame.inspector_is_editor,
            ready,
            options,
        );
        self.components
            .sync(
                ui,
                crate::inspector_components::ComponentInspectorFrame {
                    snapshot: snapshot.filter(|_| frame.inspector_is_editor),
                    selected: entity,
                    context: context.as_ref(),
                    status: MaterialTextStatus {
                        preview_blocked: self.preview_blocked,
                        author_pending: frame.pending_author,
                        has_snapshot: snapshot.is_some(),
                        writable: frame.write_access,
                        entity,
                        failure: failure.as_deref(),
                    },
                    pointer_down: self.pointer_down,
                    author_ready: ready,
                },
            )
            .expect("mounted per-component Inspector");
    }

    /// 排队动作须保留用户当时看到的精确 Owner、槽和目录选项；
    /// UI 选择键只在展示作用域有效，持久写入只使用类型化目标。
    pub fn material_decision(
        &mut self,
        action: &UiAction,
        mut gate: MaterialActionGate,
    ) -> Option<MaterialDecision> {
        gate.preview_blocked = self.preview_blocked;
        gate.cancelled = self.cancelled;
        self.components.action(action, gate)
    }
    pub fn sync_parametric_preview(
        &mut self,
        ui: &mut DeclarativeUi,
        component: cell_3d::document::SceneComponentId,
        kind: &cell_3d::document::SceneComponentKind,
    ) {
        self.components.sync_parametric_preview(ui, component, kind);
    }
    pub fn set_curve_control_mode(
        &mut self,
        component: cell_3d::document::SceneComponentId,
        enabled: bool,
    ) {
        self.components.set_curve_control_mode(component, enabled);
    }
    pub fn select_curve_control_point(
        &mut self,
        component: cell_3d::document::SceneComponentId,
        point: cell_3d::parametric::CurvePointId,
    ) {
        self.components.select_curve_control_point(component, point);
    }
    pub fn selected_curve_control_point(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::parametric::CurvePointId,
    )> {
        self.components.selected_curve_control_point()
    }
    pub fn parameter_action(
        &mut self,
        action: &UiAction,
    ) -> Option<crate::inspector_components::ParameterAction> {
        use crate::inspector_parameters::ParameterIntent;
        if matches!(
            action.kind,
            UiActionKind::EditStarted | UiActionKind::EditConfirmed | UiActionKind::EditCancelled
        ) {
            let mut target = if action.kind == UiActionKind::EditStarted {
                self.components.parameter_edit_target(action.source)?
            } else {
                self.parameter_edit
                    .as_ref()
                    .filter(|(source, _)| *source == action.source)?
                    .1
                    .clone()
            };
            match action.kind {
                UiActionKind::EditStarted => {
                    self.parameter_edit = Some((action.source, target.clone()));
                    target.intent = ParameterIntent::BeginEdit;
                }
                UiActionKind::EditConfirmed => {
                    target.intent = ParameterIntent::CommitEdit;
                }
                _ => {
                    self.parameter_edit = None;
                    target.intent = ParameterIntent::CancelEdit;
                }
            }
            return Some(target);
        }
        let target = self.components.parameter_action(action)?;
        // 调色板、预设和文本输入都发出相同的明确编辑生命周期；
        // 无论展示来源标记如何，候选都必须保留冻结作者租约。
        if matches!(
            action.value,
            UiActionValue::Number(_) | UiActionValue::Color { .. }
        ) {
            let (_, lease) = self
                .parameter_edit
                .as_ref()
                .filter(|(source, _)| *source == action.source)?;
            if target.version != lease.version
                || target.entity != lease.entity
                || target.component != lease.component
                || target.kind != lease.kind
            {
                return None;
            }
        }
        Some(target)
    }
    pub fn cancel_parameter_widgets(&mut self, ui: &mut DeclarativeUi) {
        self.components.cancel_parameter_edits(ui);
    }
    pub fn parameter_editing(&self) -> bool {
        self.parameter_edit.is_some()
    }
    pub fn mark_parameter_commit(&mut self) {
        self.parameter_commit = true;
    }
    pub fn take_parameter_commit(&mut self) -> bool {
        std::mem::take(&mut self.parameter_commit)
    }
    pub fn cancel_parameter_interaction(&mut self) {
        self.parameter_edit = None;
        self.parameter_commit = false;
    }
    pub fn entity_active_action(
        &self,
        action: &UiAction,
    ) -> Option<(Version, SceneEntityId, bool)> {
        if action.source != self.widgets.entity_active_id()
            || action.kind != UiActionKind::ValueChanged
        {
            return None;
        }
        let UiActionValue::Bool(active) = action.value else {
            return None;
        };
        let (version, entity) = self.entity_target?;
        Some((version, entity, active))
    }

    /// 返回当前属性面板启用开关触发时的完整多选目标列表（若仅单选则仅含主实体）。
    pub fn entity_active_batch_action(
        &self,
        action: &UiAction,
    ) -> Option<(Version, SceneEntityId, Vec<SceneEntityId>, bool)> {
        let (version, entity, active) = self.entity_active_action(action)?;
        let entities = if self.entity_targets.len() > 1 && self.entity_targets.contains(&entity) {
            self.entity_targets.clone()
        } else {
            vec![entity]
        };
        Some((version, entity, entities, active))
    }

    pub fn parameter_pointer_down(&self) -> bool {
        self.pointer_down
    }
    pub fn parameter_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn submitted_transform(&self) -> Option<TransformDraft> {
        self.transform.submitted
    }

    pub fn draft_transform(&self) -> Option<TransformDraft> {
        self.transform.draft
    }

    pub fn reject_submitted_transform(&mut self) {
        self.transform.submitted = None;
    }

    pub fn section_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<section::SectionDecision> {
        self.section.action(ui, action)
    }
    pub fn reject_section(&mut self, message: String) {
        self.section.reject(message);
    }

    pub fn cancel_for_execution(&mut self) {
        self.section.cancel_draft();
        self.transform.cancel_for_execution();
        self.components.cancel_for_execution();
        self.cancelled = true;
    }
    pub fn cancel_author_drafts(&mut self, ui: &mut DeclarativeUi) {
        self.section.cancel_input_draft(ui);
        let editing_axis = self.transform.editing_axis();
        self.transform.cancel_author_drafts();
        self.material.cancel_for_execution();
        self.components.cancel_for_execution();
        self.widgets.cancel_author_drafts(ui, editing_axis);
        self.components.cancel_parameter_edits(ui);
        self.cancelled = true;
    }
    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.section.has_unconfirmed_draft(scene)
            || self
                .transform
                .draft
                .is_some_and(|draft| draft.transform != draft.original)
            || self.widgets.has_unconfirmed_author_draft(scene)
            || self.components.has_unconfirmed_parameter_edit(scene)
    }

    pub fn begin_input(&mut self, input: SceneFrameInput) {
        // 异步结果或同帧其他动作改变选择前，先捕获用户实际看到的目标；
        // 失焦动作不得取得新 Owner。
        let previously_down = self.pointer_down;
        self.pointer_down = input.primary_down;
        self.cancelled = input.cancel_requested || input.window_focused == Some(false);
        self.components.begin_frame(
            previously_down,
            input.primary_down,
            input.primary_released,
            input.primary_pressed,
            self.cancelled,
        );
        // TRS 使用控件有序编辑生命周期；聚合 Escape 或指针状态
        // 可能属于后续片段，不能取消此前已确认的修改。
        self.transform.begin_frame();
        self.section.begin_frame();
    }

    pub fn transform_action(&mut self, action: &UiAction) -> bool {
        if action.source == self.widgets.scale_link && action.kind == UiActionKind::Activated {
            if self.transform.presented.is_some() && !self.preview_blocked {
                self.transform.linked_scale = !self.transform.linked_scale;
            }
            return true;
        }
        if action.source == self.widgets.transform_menu && action.kind == UiActionKind::Activated {
            if let UiActionValue::Text(part) = &action.value
                && !self.transform.reset(part, self.preview_blocked)
            {
                self.reject_transform_start(None);
            }
            return true;
        }
        let Some(axis) = self.widgets.axis_for(action.source) else {
            return false;
        };
        if !self.transform_open {
            return true;
        }
        match action.kind {
            UiActionKind::EditStarted => {
                if !self.transform.begin_edit(axis, self.preview_blocked) {
                    self.reject_transform_start(Some(axis));
                }
            }
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented => {
                if let UiActionValue::Number(value) = action.value
                    && !self.transform.update_axis(axis, value)
                {
                    self.widgets.restore_transform_axis(axis);
                }
            }
            UiActionKind::EditConfirmed => {
                let value = if let UiActionValue::Number(value) = action.value {
                    Some(value)
                } else {
                    None
                };
                self.transform.confirm_axis(axis, value);
                self.widgets.restore_transform_axis(axis);
            }
            UiActionKind::EditCancelled => {
                self.transform.cancel_axis(axis);
                self.widgets.restore_transform_axis(axis);
            }
            // Enter 面向运行端的事件不是第二次作者确认。
            UiActionKind::Submitted => {}
            _ => return false,
        }
        true
    }

    pub fn transform_group_action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> bool {
        let Some(expanded) = self.widgets.transform_group_action(action) else {
            return false;
        };
        self.transform_open = expanded;
        if !expanded {
            let axis = self.transform.editing_axis();
            self.transform.cancel_edit();
            self.widgets.cancel_author_drafts(ui, axis);
        }
        true
    }

    fn reject_transform_start(&mut self, axis: Option<usize>) {
        self.rejected_transform_axis = axis;
        self.transform_rejection = Some(if self.transform.submitted.is_some() {
            "上一段变换正在提交，请等待完成后重新编辑"
        } else {
            "场景或选择已改变或暂不可编辑，请重新输入变换"
        });
    }

    pub fn take_transform_rejection(&mut self) -> Option<&'static str> {
        self.transform_rejection.take()
    }

    pub fn cancel_transform_widgets(&mut self, ui: &mut DeclarativeUi) {
        let axis = self
            .rejected_transform_axis
            .take()
            .or(self.transform.editing_axis());
        self.widgets.cancel_author_drafts(ui, axis);
    }

    pub fn take_confirmed_transform(&mut self) -> Option<TransformDraft> {
        self.transform.take_confirmed()
    }

    pub fn mark_transform_submitted(&mut self, draft: TransformDraft) {
        self.transform.submitted = Some(draft);
    }

    pub fn hierarchy_action(&self, action: &UiAction) -> Option<SceneEntityId> {
        if action.source != self.hierarchy || action.kind != UiActionKind::SelectionChanged {
            return None;
        }
        if let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        {
            key.parse().ok()
        } else {
            None
        }
    }
}

pub fn preview_failure_status(error: &str) -> String {
    format!("场景预览未更新：{error} · 画面保留上次成功结果，场景暂不可编辑")
}
