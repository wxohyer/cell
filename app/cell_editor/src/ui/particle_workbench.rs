//! 粒子编辑器 5 区工作台集成宿主（`ParticleWorkbenchDock`）。
//!
//! 当解析型粒子文档（`.celleffect` 且非实时烟火模式）激活时，自动向工作台挂载 4 个专属页签：
//! - 左侧主侧边栏（`primary_side_bar`）：`粒子层级`（`particle-hierarchy`）
//! - 右侧副侧边栏（`secondary_side_bar`）：`粒子属性`（`particle-inspector`）
//! - 底部面板（`panel`）：`粒子时间轴`（`particle-timeline`）与 `粒子曲线`（`particle-curves`）两个独立页签
//!
//! 切离粒子文档时自动卸载上述页签并恢复原先的侧边栏/底部面板页签与可见性，不与实时烟火模式耦合。

use super::CellEditor;
use crate::editor_registry::EditorKind;
use crate::titlebar_toolbar::PrimaryAction;
use asset_preview::effect_author_inspector::{EffectAuthorDecision, EffectSubmissionResult};
use asset_preview::effect_document::ParticleCommand;
use asset_preview::particle_editor::{
    ParticleCurvePanel, ParticleHierarchyAction, ParticleHierarchyPanel, ParticleInspector,
    ParticleTimelineAction, ParticleTimelineWidget, ParticleVisibilityFilter,
};
use asset_preview::project_port::PreviewProjectPort;
use eui::{UiAction, Widget, WidgetId};
use eui_components::{ActivityIcon, SideBarHost, SideBarPage, Workbench, WorkbenchRegion};

const PARTICLE_HIERARCHY_PAGE: &str = "particle-hierarchy";
const PARTICLE_INSPECTOR_PAGE: &str = "particle-inspector";
const PARTICLE_TIMELINE_PAGE: &str = "particle-timeline";
const PARTICLE_CURVES_PAGE: &str = "particle-curves";

pub(super) struct ParticleWorkbenchDock {
    hierarchy: ParticleHierarchyPanel,
    inspector: ParticleInspector,
    timeline_id: WidgetId,
    curve_panel: ParticleCurvePanel,
    visibility: ParticleVisibilityFilter,
    attached: bool,
    detached_hierarchy: Option<SideBarPage>,
    detached_inspector: Option<SideBarPage>,
    detached_timeline: Option<SideBarPage>,
    detached_curves: Option<SideBarPage>,
    prev_primary_key: Option<String>,
    prev_secondary_key: Option<String>,
    prev_secondary_visible: bool,
    prev_panel_key: Option<String>,
    active_asset: Option<db::AssetId>,
}

impl ParticleWorkbenchDock {
    pub(super) fn new() -> Self {
        let (hierarchy_root, hierarchy) = ParticleHierarchyPanel::new();
        let (inspector_root, inspector) = ParticleInspector::new();
        let timeline_widget = ParticleTimelineWidget::new();
        let timeline_id = Widget::id(&timeline_widget);
        let (curve_root, curve_panel) = ParticleCurvePanel::new();

        let hierarchy_page = SideBarPage::new(PARTICLE_HIERARCHY_PAGE, "粒子层级", hierarchy_root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::resources::MESH_BOX,
            ))
            .with_movable(false);
        let inspector_page = SideBarPage::new(PARTICLE_INSPECTOR_PAGE, "粒子属性", inspector_root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::resources::MESH_BOX,
            ))
            .with_movable(false);
        let timeline_page = SideBarPage::new(
            PARTICLE_TIMELINE_PAGE,
            "粒子时间轴",
            Box::new(timeline_widget),
        )
        .with_icon(ActivityIcon::reference(cell_icons::builtin::editor::DELAY))
        .with_movable(false);
        let curves_page = SideBarPage::new(PARTICLE_CURVES_PAGE, "粒子曲线", curve_root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::editor::PREVIEW,
            ))
            .with_movable(false);

        Self {
            hierarchy,
            inspector,
            timeline_id,
            curve_panel,
            visibility: ParticleVisibilityFilter::default(),
            attached: false,
            detached_hierarchy: Some(hierarchy_page),
            detached_inspector: Some(inspector_page),
            detached_timeline: Some(timeline_page),
            detached_curves: Some(curves_page),
            prev_primary_key: None,
            prev_secondary_key: None,
            prev_secondary_visible: true,
            prev_panel_key: None,
            active_asset: None,
        }
    }

    pub(super) fn titlebar_inspector_state(&self) -> (bool, bool, bool, bool, Option<String>) {
        (
            self.inspector.can_apply(),
            self.inspector.can_undo(),
            self.inspector.can_redo(),
            self.inspector.can_cancel(),
            self.inspector.diff_summary(),
        )
    }
}

impl CellEditor {
    fn particle_secondary_visible(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |w| {
                let layout = w
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state();
                layout.secondary_side_bar_visible && !layout.panel_maximized
            })
            .unwrap_or(false)
    }

    fn set_particle_workbench_context(&mut self, active: bool) {
        if active == self.particle_workbench.attached {
            return;
        }
        if active {
            self.particle_workbench.prev_secondary_visible = self.particle_secondary_visible();
        }
        let dock = &mut self.particle_workbench;
        let scene = self.declarative.runtime_mut().scene_mut();

        // 1. 左侧主侧边栏：粒子层级
        scene.with_widget_mut(self.ids.primary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            if active {
                dock.prev_primary_key = host.active_key().map(str::to_owned);
                if let Some(page) = dock.detached_hierarchy.take() {
                    host.insert_page(0, page);
                }
                host.set_active_key(PARTICLE_HIERARCHY_PAGE);
            } else {
                let restore = host.active_key() == Some(PARTICLE_HIERARCHY_PAGE);
                if let Some(page) = host.remove_page(PARTICLE_HIERARCHY_PAGE) {
                    dock.detached_hierarchy = Some(page);
                }
                if restore && let Some(prev) = dock.prev_primary_key.as_deref() {
                    host.set_active_key(prev);
                }
                dock.prev_primary_key = None;
            }
        });

        // 2. 右侧副侧边栏：粒子属性
        scene.with_widget_mut(self.ids.secondary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            if active {
                dock.prev_secondary_key = host.active_key().map(str::to_owned);
                if let Some(page) = dock.detached_inspector.take() {
                    host.insert_page(0, page);
                }
                host.set_active_key(PARTICLE_INSPECTOR_PAGE);
            } else {
                let restore = host.active_key() == Some(PARTICLE_INSPECTOR_PAGE);
                if let Some(page) = host.remove_page(PARTICLE_INSPECTOR_PAGE) {
                    dock.detached_inspector = Some(page);
                }
                if restore && let Some(prev) = dock.prev_secondary_key.as_deref() {
                    host.set_active_key(prev);
                }
                dock.prev_secondary_key = None;
            }
        });

        // 3. 底部面板：粒子时间轴 + 粒子曲线 两个独立页签
        scene.with_widget_mut(self.ids.panel, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            if active {
                dock.prev_panel_key = host.active_key().map(str::to_owned);
                let index = host.pages().len();
                if let Some(page) = dock.detached_timeline.take() {
                    host.insert_page(index, page);
                }
                let curve_index = host.pages().len();
                if let Some(page) = dock.detached_curves.take() {
                    host.insert_page(curve_index, page);
                }
                host.set_active_key(PARTICLE_TIMELINE_PAGE);
            } else {
                let restore = matches!(
                    host.active_key(),
                    Some(PARTICLE_TIMELINE_PAGE | PARTICLE_CURVES_PAGE)
                );
                if let Some(page) = host.remove_page(PARTICLE_TIMELINE_PAGE) {
                    dock.detached_timeline = Some(page);
                }
                if let Some(page) = host.remove_page(PARTICLE_CURVES_PAGE) {
                    dock.detached_curves = Some(page);
                }
                if restore && let Some(prev) = dock.prev_panel_key.as_deref() {
                    host.set_active_key(prev);
                }
                dock.prev_panel_key = None;
            }
        });

        dock.attached = active;
        let prev_secondary_visible = dock.prev_secondary_visible;

        if active {
            self.set_project_panel_collapsed(false);
            self.with_workbench_mut(|w| {
                w.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
                w.set_region_visible(WorkbenchRegion::Panel, true);
            });
        } else {
            self.particle_workbench.inspector.retire(&mut self.declarative);
            self.particle_workbench.visibility = ParticleVisibilityFilter::default();
            self.particle_workbench.active_asset = None;
            if !prev_secondary_visible {
                self.with_workbench_mut(|w| {
                    w.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
                });
            }
        }
    }

    pub(super) fn sync_particle_workbench(&mut self) {
        let active_asset = match self.project_controller.active_document() {
            Some((asset, EditorKind::Effect))
                if self
                    .editor_documents
                    .active_effect()
                    .is_some_and(|effect| effect.is_particle_mode()) =>
            {
                Some(asset)
            }
            _ => None,
        };

        let Some(asset) = active_asset else {
            self.set_particle_workbench_context(false);
            return;
        };

        if self.particle_workbench.active_asset != Some(asset) {
            self.particle_workbench.visibility = ParticleVisibilityFilter::default();
            self.particle_workbench.active_asset = Some(asset);
        }
        self.set_particle_workbench_context(true);

        if let Some((version, lease, result)) =
            self.project_controller.take_effect_author_receipt()
        {
            self.particle_workbench
                .inspector
                .complete(&mut self.declarative, version, lease, result);
        }
        let frame = self.project_controller.effect_author_frame(asset);
        self.particle_workbench
            .inspector
            .sync(&mut self.declarative, frame);

        let visibility = self.particle_workbench.visibility.clone();
        let selected = self.particle_workbench.inspector.selected().clone();
        let has_draft = self.particle_workbench.inspector.has_unconfirmed_draft();
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            let candidate = self.particle_workbench.inspector.preview_candidate();
            effect.sync_particle_preview(visibility, selected, candidate, has_draft);
        }

        let phase = self
            .editor_documents
            .active_effect()
            .map_or(0., |effect| effect.particle_phase());
        let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
            self.editor_documents
                .active_effect()
                .and_then(|effect| effect.particle_preview_asset())
        });
        let writable = self.particle_workbench.inspector.is_writable();
        let selected = self.particle_workbench.inspector.selected();
        let visibility = &self.particle_workbench.visibility;
        let size_key_idx = self.particle_workbench.inspector.size_key_index();
        let color_key_idx = self.particle_workbench.inspector.color_key_index();
        let timeline_id = self.particle_workbench.timeline_id;

        let scene = self.declarative.runtime_mut().scene_mut();
        self.particle_workbench
            .hierarchy
            .sync(scene, asset_ref, selected, visibility, writable);
        scene.with_widget_mut_preserving_structure(timeline_id, |w| {
            if let Some(tl) = w.as_any_mut().downcast_mut::<ParticleTimelineWidget>() {
                tl.sync_state(asset_ref, selected, visibility, phase);
            }
        });
        self.particle_workbench.curve_panel.sync(
            scene,
            asset_ref,
            selected,
            size_key_idx,
            color_key_idx,
            writable,
        );
    }

    /// 粒子播放期间仅同步底部时间轴播放头，避免每帧重建完整属性与层级。
    pub(super) fn sync_particle_timeline_playhead(&mut self) {
        if !self.particle_workbench.attached {
            return;
        }
        let Some(effect) = self.editor_documents.active_effect() else {
            return;
        };
        if !effect.is_particle_mode() {
            return;
        }
        let phase = effect.particle_phase();
        let asset_ref = self
            .particle_workbench
            .inspector
            .draft()
            .or_else(|| effect.particle_preview_asset());
        let selected = self.particle_workbench.inspector.selected();
        let visibility = &self.particle_workbench.visibility;
        let timeline_id = self.particle_workbench.timeline_id;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(timeline_id, |w| {
                if let Some(tl) = w.as_any_mut().downcast_mut::<ParticleTimelineWidget>() {
                    tl.sync_state(asset_ref, selected, visibility, phase);
                }
            });
    }

    pub(super) fn cancel_particle_unconfirmed_draft(&mut self) {
        if self.particle_workbench.attached {
            self.particle_workbench
                .inspector
                .cancel_unconfirmed_draft(&mut self.declarative);
        }
    }

    fn dispatch_particle_author_decision(
        &mut self,
        asset: db::AssetId,
        decision: EffectAuthorDecision,
    ) {
        match decision {
            EffectAuthorDecision::Retry => {
                if let Err(error) =
                    PreviewProjectPort::retry_effect_author(&mut self.project_controller, asset)
                {
                    self.particle_workbench
                        .inspector
                        .report_error(&mut self.declarative, error);
                }
            }
            EffectAuthorDecision::Verify => {
                if let Err(error) =
                    PreviewProjectPort::verify_effect_write(&mut self.project_controller)
                {
                    self.particle_workbench
                        .inspector
                        .report_error(&mut self.declarative, error);
                }
            }
            EffectAuthorDecision::Updated => {}
            EffectAuthorDecision::Apply(request) => {
                let version = request.version;
                let lease = request.lease;
                if let Err(error) = PreviewProjectPort::apply_effect_author(
                    &mut self.project_controller,
                    *request,
                ) {
                    self.particle_workbench.inspector.complete(
                        &mut self.declarative,
                        version,
                        lease,
                        EffectSubmissionResult::Rejected(error),
                    );
                }
            }
        }
    }

    pub(super) fn handle_particle_workbench_action(&mut self, action: &UiAction) -> bool {
        if !self.particle_workbench.attached {
            return false;
        }
        let Some((asset, EditorKind::Effect)) = self.project_controller.active_document() else {
            return false;
        };
        if !self
            .editor_documents
            .active_effect()
            .is_some_and(|effect| effect.is_particle_mode())
        {
            return false;
        }

        // 1. 左侧粒子层级动作
        let hierarchy_action = {
            let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
                self.editor_documents
                    .active_effect()
                    .and_then(|effect| effect.particle_preview_asset())
            });
            self.particle_workbench.hierarchy.action(asset_ref, action)
        };
        if let Some(h_act) = hierarchy_action {
            match h_act {
                ParticleHierarchyAction::Select(sel) => {
                    self.particle_workbench
                        .inspector
                        .set_selected(&mut self.declarative, sel);
                }
                ParticleHierarchyAction::ToggleVisibility(key) => {
                    self.particle_workbench.visibility.toggle_key(&key);
                }
                ParticleHierarchyAction::ToggleSolo => {
                    self.particle_workbench.visibility.solo =
                        !self.particle_workbench.visibility.solo;
                }
                ParticleHierarchyAction::ShowAll => {
                    self.particle_workbench.visibility = ParticleVisibilityFilter::default();
                }
                ParticleHierarchyAction::AddEmitter => {
                    self.particle_workbench
                        .inspector
                        .add_emitter(&mut self.declarative);
                }
                ParticleHierarchyAction::AddPath => {
                    self.particle_workbench
                        .inspector
                        .add_path(&mut self.declarative);
                }
                ParticleHierarchyAction::AddAnchor => {
                    self.particle_workbench
                        .inspector
                        .add_anchor(&mut self.declarative);
                }
                ParticleHierarchyAction::SetQuery(query) => {
                    self.particle_workbench.hierarchy.set_query(query);
                }
                ParticleHierarchyAction::Handled => {}
            }
            self.sync_particle_workbench();
            return true;
        }

        // 2. 底部粒子时间轴动作
        let timeline_action = {
            let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
                self.editor_documents
                    .active_effect()
                    .and_then(|effect| effect.particle_preview_asset())
            });
            ParticleTimelineWidget::parse_action(
                self.particle_workbench.timeline_id,
                asset_ref,
                action,
            )
        };
        if let Some(tl_act) = timeline_action {
            match tl_act {
                ParticleTimelineAction::Scrub(phase) => {
                    if let Some(effect) = self.editor_documents.active_effect_mut() {
                        effect.seek_particle_phase(phase);
                    }
                }
                ParticleTimelineAction::Select(sel) => {
                    self.particle_workbench
                        .inspector
                        .set_selected(&mut self.declarative, sel);
                }
            }
            self.sync_particle_workbench();
            return true;
        }

        // 3. 底部粒子曲线面板动作
        if let Some(curve_act) = self.particle_workbench.curve_panel.action(action) {
            self.particle_workbench
                .inspector
                .apply_curve_action(&mut self.declarative, curve_act);
            self.sync_particle_workbench();
            return true;
        }

        // 4. 右侧粒子属性检视器动作
        if let Some(decision) = self
            .particle_workbench
            .inspector
            .action(&mut self.declarative, action)
        {
            self.dispatch_particle_author_decision(asset, decision);
            self.sync_particle_workbench();
            return true;
        }

        false
    }

    pub(super) fn handle_particle_titlebar_action(
        &mut self,
        command: PrimaryAction,
    ) -> Result<(), String> {
        let Some((asset, EditorKind::Effect)) = self.project_controller.active_document() else {
            return Ok(());
        };
        let Some(effect) = self.editor_documents.active_effect() else {
            return Ok(());
        };
        if !effect.is_particle_mode() {
            return Ok(());
        }

        let viewport_cmd = match command {
            PrimaryAction::ParticlePlayPause => Some(ParticleCommand::TogglePlay),
            PrimaryAction::ParticleStop => Some(ParticleCommand::StopReset),
            PrimaryAction::ParticlePrevFrame => Some(ParticleCommand::StepPrevious),
            PrimaryAction::ParticleNextFrame => Some(ParticleCommand::StepNext),
            PrimaryAction::ParticleLoop => Some(ParticleCommand::ToggleLoop),
            PrimaryAction::ParticleGuides => Some(ParticleCommand::ToggleGuides),
            PrimaryAction::ParticleGround => Some(ParticleCommand::ToggleGround),
            PrimaryAction::ParticleWhiteBg => Some(ParticleCommand::ToggleWhiteBackground),
            PrimaryAction::ParticleFitView => Some(ParticleCommand::FitView),
            _ => None,
        };

        if let Some(cmd) = viewport_cmd {
            if let Some(effect) = self.editor_documents.active_effect_mut() {
                effect.apply_particle_command(&mut self.project_controller, asset, cmd);
            }
            self.sync_particle_workbench();
            return Ok(());
        }

        match command {
            PrimaryAction::ParticleApply => {
                if let Some(decision) = self
                    .particle_workbench
                    .inspector
                    .apply(&mut self.declarative)
                {
                    self.dispatch_particle_author_decision(asset, decision);
                }
            }
            PrimaryAction::ParticleUndo => {
                self.particle_workbench
                    .inspector
                    .undo(&mut self.declarative);
            }
            PrimaryAction::ParticleRedo => {
                self.particle_workbench
                    .inspector
                    .redo(&mut self.declarative);
            }
            PrimaryAction::ParticleCancelDraft => {
                self.particle_workbench
                    .inspector
                    .cancel(&mut self.declarative);
            }
            _ => {}
        }
        self.sync_particle_workbench();
        Ok(())
    }
}
