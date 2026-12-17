//! Effect 工作台共用层级、属性、时间轴和曲线。蓝图表面保留层级和只读对象属性。

use super::CellEditor;
use crate::editor_registry::EditorKind;
use crate::titlebar_toolbar::PrimaryAction;
use asset_preview::effect_author_inspector::{
    EffectAuthorDecision, EffectAuthorVersion, EffectSubmissionResult, EffectViewLease,
};
use asset_preview::effect_document::ParticleCommand;
use asset_preview::particle_editor::{
    ParticleCurvePanel, ParticleHierarchyAction, ParticleHierarchyPanel, ParticleInspector,
    ParticleTimelineAction, ParticleTimelineWidget, ParticleTransformTarget,
    ParticleVisibilityFilter,
};
use asset_preview::project_port::PreviewProjectPort;
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::SceneTransform,
    effects::{DEFAULT_SOUND_ID, EffectAsset, EffectSound, EffectTransform, MAX_EFFECT_SOUNDS},
};
use eui::{UiAction, Widget, WidgetId};
use eui_components::{
    ActivityBar, ActivityIcon, ImageViewportAction, ImageViewportGestureAction, SideBarHost,
    SideBarPage, ViewportIntent, ViewportNavigationAction, ViewportTransformAction,
    ViewportTransformAxis, ViewportTransformKind, Workbench, WorkbenchRegion,
};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};

type EffectTargets = BTreeMap<blueprint_editor::BindingId, cell_3d::effects::EffectBehaviorTarget>;
use scene_editor_frontend::{
    parametric_gizmo::{CurveModalOp, CurveModalSolver},
    scene_transform::ModalTransform,
};

pub(super) const PARTICLE_HIERARCHY_PAGE: &str = "particle-hierarchy";
const PARTICLE_INSPECTOR_PAGE: &str = "particle-inspector";
const PARTICLE_TIMELINE_PAGE: &str = "particle-timeline";
const PARTICLE_CURVES_PAGE: &str = "particle-curves";

pub(super) struct ParticleWorkbenchDock {
    pub(super) logic: super::effect_logic_preview::LogicPreview,
    hierarchy: ParticleHierarchyPanel,
    pub(super) resource_drop_rows: Vec<(String, String, math::Rect)>,
    inspector: ParticleInspector,
    timeline_id: WidgetId,
    curve_panel: ParticleCurvePanel,
    pub(super) visibility: ParticleVisibilityFilter,
    attached: bool,
    hierarchy_attached: bool,
    detached_hierarchy: Option<SideBarPage>,
    detached_inspector: Option<SideBarPage>,
    detached_timeline: Option<SideBarPage>,
    detached_curves: Option<SideBarPage>,
    prev_primary_key: Option<String>,
    prev_secondary_key: Option<String>,
    prev_secondary_visible: bool,
    prev_panel_key: Option<String>,
    active_asset: Option<db::AssetId>,
    spatial_draft: Option<ParticleSpatialDraft>,
    pointer: Option<Vec2>,
    handle_press: bool,
    last_synced_blueprint_binding: Option<blueprint_editor::BindingId>,
}

struct ParticleSpatialDraft {
    generation: u64,
    pointer_drag: bool,
    curve_modal: Option<(CurveModalSolver, Vec2, usize)>,
    curve_drag: Option<(scene_editor_frontend::parametric_gizmo::ParameterDrag, Vec2)>,
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    target: ParticleTransformTarget,
    definition: EffectAsset,
    size: Vec2,
    transform: ModalTransform,
}

impl ParticleSpatialDraft {
    fn write_candidate(&mut self) -> Result<(), String> {
        let curve_candidate = if let Some((solver, pixel, _)) = &self.curve_modal {
            Some(solver.solve(*pixel)?)
        } else if let Some((drag, pixel)) = &self.curve_drag {
            Some(drag.update(*pixel)?)
        } else {
            None
        };
        if let Some(candidate) = curve_candidate {
            let ParticleTransformTarget::PathPoint { path, .. } = &self.target else {
                return Err("曲线目标失效".into());
            };
            let i = self
                .definition
                .paths
                .iter()
                .position(|p| p.id == *path)
                .ok_or("曲线目标失效")?;
            let cell_3d::document::SceneComponentKind::Curve(next) = candidate else {
                return Err("曲线类型无效".into());
            };
            let original = self.definition.paths[i].curve.replace(next);
            if let Err(e) = cell_3d::effects::ops::sync_scene_path(&mut self.definition, i) {
                self.definition.paths[i].curve = original;
                return Err(e);
            }
            return Ok(());
        }
        let transform = self.transform.value()?;
        let pose = EffectTransform {
            translation: transform.translation,
            rotation: transform.rotation,
            scale: transform.scale,
        };
        if !self.target.is_collider(&self.definition) {
            pose.validate().map_err(|error| error.to_string())?;
        }
        if !self.target.write_pose(&mut self.definition, pose) {
            return Err("特效对象已失效或变换超出范围".into());
        }
        Ok(())
    }
}

impl ParticleWorkbenchDock {
    pub(super) fn selected_sound_id(&self) -> Option<&LocalId> {
        match self.inspector.selected() {
            asset_preview::particle_editor::ParticleSelection::AudioTrack(id) => Some(id),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn filter_hierarchy_for_test(&mut self, query: &str) {
        self.hierarchy.set_query(query.to_owned());
    }

    #[cfg(test)]
    pub(super) fn hierarchy_tree_id_for_test(&self) -> WidgetId {
        self.hierarchy.tree_id()
    }

    #[cfg(test)]
    pub(super) fn selection_for_test(&self) -> &asset_preview::particle_editor::ParticleSelection {
        self.inspector.selected()
    }

    pub(super) fn has_open_draft(&self) -> bool {
        self.attached && (self.spatial_draft.is_some() || self.inspector.has_unconfirmed_draft())
    }

    pub(super) fn new() -> Self {
        let (hierarchy_root, hierarchy) = ParticleHierarchyPanel::new();
        let (inspector_root, inspector) = ParticleInspector::new();
        let timeline_widget = ParticleTimelineWidget::new();
        let timeline_id = Widget::id(&timeline_widget);
        let (curve_root, curve_panel) = ParticleCurvePanel::new();

        let hierarchy_page = SideBarPage::new(PARTICLE_HIERARCHY_PAGE, "特效层级", hierarchy_root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::resources::MESH_BOX,
            ))
            .with_movable(false);
        let inspector_page = SideBarPage::new(PARTICLE_INSPECTOR_PAGE, "特效属性", inspector_root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::resources::MESH_BOX,
            ))
            .with_movable(false);
        let timeline_page = SideBarPage::new(
            PARTICLE_TIMELINE_PAGE,
            "特效时间轴",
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
            logic: Default::default(),
            hierarchy,
            resource_drop_rows: Vec::new(),
            inspector,
            timeline_id,
            curve_panel,
            visibility: ParticleVisibilityFilter::default(),
            attached: false,
            hierarchy_attached: false,
            detached_hierarchy: Some(hierarchy_page),
            detached_inspector: Some(inspector_page),
            detached_timeline: Some(timeline_page),
            detached_curves: Some(curves_page),
            prev_primary_key: None,
            prev_secondary_key: None,
            prev_secondary_visible: true,
            prev_panel_key: None,
            active_asset: None,
            spatial_draft: None,
            pointer: None,
            handle_press: false,
            last_synced_blueprint_binding: None,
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

    pub(super) fn particle_scope_asset(&self) -> Option<db::AssetId> {
        match self.project_controller.active_document() {
            Some((asset, EditorKind::Effect))
                if self.editor_documents.active_particle_asset_is(asset) =>
            {
                Some(asset)
            }
            _ => None,
        }
    }

    pub(super) fn show_particle_hierarchy(&mut self) -> bool {
        if self.particle_scope_asset().is_none() {
            return false;
        }
        self.set_particle_hierarchy_context(true);
        self.select_particle_hierarchy();
        self.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::PrimarySideBar, true));
        true
    }

    fn select_particle_hierarchy(&mut self) {
        let scene = self.declarative.runtime_mut().scene_mut();
        scene.with_widget_mut(self.ids.activity_bar, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ActivityBar>()
                .unwrap()
                .set_active_key(Some(PARTICLE_HIERARCHY_PAGE));
        });
        scene.with_widget_mut(self.ids.primary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            host.set_active_key(PARTICLE_HIERARCHY_PAGE);
        });
    }

    fn set_particle_hierarchy_context(&mut self, active: bool) {
        if self.particle_workbench.hierarchy_attached == active {
            return;
        }
        let dock = &mut self.particle_workbench;
        let scene = self.declarative.runtime_mut().scene_mut();
        let restore_activity = (!active).then(|| dock.prev_primary_key.clone()).flatten();
        // 1. 左侧主侧边栏：特效层级
        scene.with_widget_mut(self.ids.primary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            if active {
                dock.prev_primary_key = host.active_key().map(str::to_owned);
                if let Some(page) = dock.detached_hierarchy.take() {
                    host.insert_page(0, page);
                }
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

        scene.with_widget_mut(self.ids.activity_bar, |widget| {
            let bar = widget.as_any_mut().downcast_mut::<ActivityBar>().unwrap();
            let was_selected = bar.active_key() == Some(PARTICLE_HIERARCHY_PAGE);
            bar.set_visible(PARTICLE_HIERARCHY_PAGE, active);
            if !active
                && was_selected
                && let Some(key) = restore_activity.as_deref()
            {
                bar.set_active_key(Some(key));
            }
        });
        dock.hierarchy_attached = active;
        self.sync_command_states();
    }

    fn set_particle_inspector_context(&mut self, active: bool) {
        self.set_particle_inspector_context_inner(active, true);
    }

    fn set_particle_inspector_context_inner(&mut self, active: bool, refresh_on_attach: bool) {
        if active == self.particle_workbench.detached_inspector.is_none() {
            return;
        }
        if active {
            self.particle_workbench.prev_secondary_visible = self.particle_secondary_visible();
        }
        let dock = &mut self.particle_workbench;
        let scene = self.declarative.runtime_mut().scene_mut();

        // 2. 右侧副侧边栏：特效属性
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

        if active && dock.detached_inspector.is_none() {
            // Selection and write access can both change while the page is detached.
            if refresh_on_attach {
                dock.inspector.refresh(&mut self.declarative);
            }
        } else if !active && !dock.prev_secondary_visible {
            self.with_workbench_mut(|w| {
                w.set_region_visible(WorkbenchRegion::SecondarySideBar, false)
            });
        }
    }

    fn show_particle_inspector(&mut self) {
        self.set_particle_inspector_context(true);
        self.show_blueprint_sidebar_view(PARTICLE_INSPECTOR_PAGE);
        if self.particle_trial().is_some() {
            self.with_workbench_mut(|w| {
                w.set_exclusive_auxiliary_region(Some(WorkbenchRegion::SecondarySideBar));
            });
        }
    }

    pub(super) fn open_particle_trial_panels(&mut self) {
        if self.particle_trial().is_none() {
            return;
        }
        self.remember_graph_trial_auxiliary(
            WorkbenchRegion::PrimarySideBar,
            self.ids.primary_side_bar,
        );
        self.remember_graph_trial_auxiliary(
            WorkbenchRegion::SecondarySideBar,
            self.ids.secondary_side_bar,
        );
        self.with_workbench_mut(|w| w.set_exclusive_primary_sidebar(true));
        self.show_particle_hierarchy();
        self.show_particle_inspector();
        self.sync_particle_workbench();
    }

    fn set_particle_workbench_context(&mut self, active: bool) {
        self.set_particle_workbench_context_inner(active, true);
    }

    fn set_particle_workbench_context_inner(&mut self, active: bool, refresh_on_attach: bool) {
        if active == self.particle_workbench.attached {
            return;
        }
        self.set_particle_inspector_context_inner(active, refresh_on_attach);
        let dock = &mut self.particle_workbench;
        let scene = self.declarative.runtime_mut().scene_mut();

        // 3. 底部面板：特效时间轴 + 粒子曲线 两个独立页签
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

        if active {
            self.show_particle_inspector();
            self.select_particle_hierarchy();
            self.set_project_panel_collapsed(false);
            self.with_workbench_mut(|w| {
                w.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
                w.set_region_visible(WorkbenchRegion::Panel, true);
            });
        }
    }

    fn particle_trial(&self) -> Option<&crate::application_run_control::GraphTrialCanvas> {
        let asset = self.particle_scope_asset()?;
        self.application_run_ui
            .graph_trial_canvas
            .as_ref()
            .filter(|trial| {
                trial.effect_targets.is_some()
                    && trial.source.resource.resource == asset.into_raw()
                    && Some(db::ProjectId::from_raw(trial.source.resource.project))
                        == self.project_controller.current_project_id()
            })
    }

    fn particle_binding_targets(&self) -> Option<Arc<EffectTargets>> {
        if let Some(trial) = self.particle_trial() {
            return trial.effect_targets.clone();
        }
        let asset = self.particle_scope_asset()?;
        let snapshot = self.project_controller.blueprint_snapshot()?;
        (snapshot.asset == asset
            && Some(snapshot.project) == self.project_controller.current_project_id())
        .then(|| snapshot.effect_targets.clone())
    }

    fn particle_canvas(&self) -> blueprint_editor_frontend::blueprint_surface::BlueprintViews {
        self.particle_trial()
            .map_or(&self.blueprint_views, |trial| &trial.views)
            .clone()
    }

    fn park_particle_panel(&mut self) {
        let inspector = &mut self.particle_workbench.inspector;
        if let Some(effect) = inspector
            .owner()
            .and_then(|owner| self.editor_documents.effect_by_viewport_mut(owner))
        {
            effect.park_particle_panel(inspector, &mut self.declarative);
        } else {
            inspector.retire(&mut self.declarative);
        }
    }

    pub(super) fn sync_particle_workbench(&mut self) {
        let Some(asset) = self.particle_scope_asset() else {
            self.cancel_particle_spatial_draft();
            self.particle_workbench.pointer = None;
            self.particle_workbench.handle_press = false;
            self.set_particle_workbench_context(false);
            self.set_particle_inspector_context(false);
            if self.particle_workbench.hierarchy_attached {
                self.particle_workbench
                    .hierarchy
                    .dismiss_context(self.declarative.runtime_mut().scene_mut());
            }
            self.set_particle_hierarchy_context(false);
            if self.particle_workbench.active_asset.take().is_some() {
                self.park_particle_panel();
                self.particle_workbench.visibility = ParticleVisibilityFilter::default();
            }
            return;
        };

        if self.particle_workbench.active_asset != Some(asset) {
            self.cancel_particle_spatial_draft();
            self.particle_workbench.pointer = None;
            self.particle_workbench.handle_press = false;
            self.park_particle_panel();
            self.particle_workbench.visibility = ParticleVisibilityFilter::default();
            self.particle_workbench.active_asset = Some(asset);
            self.particle_workbench.last_synced_blueprint_binding = None;
        }
        let trial = self.particle_trial().is_some();
        let visual = !trial && !self.author_surface_is_blueprint();
        self.set_particle_hierarchy_context(true);
        self.set_particle_workbench_context_inner(
            visual,
            self.editor_documents.active_effect().is_none(),
        );
        if !visual {
            self.cancel_particle_spatial_draft();
            self.particle_workbench.pointer = None;
            self.particle_workbench.handle_press = false;
        }

        if let Some((version, lease, result)) = self.project_controller.take_effect_author_receipt()
        {
            if !matches!(result, EffectSubmissionResult::Applied)
                && let Some(effect) = self.editor_documents.active_effect_mut()
                && effect.particle_author_lease() == lease
            {
                effect.cancel_transform_handoff();
            }
            self.particle_workbench.inspector.complete(
                &mut self.declarative,
                version,
                lease,
                result,
            );
        }
        let frame = self.project_controller.effect_author_frame(asset);
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            effect.sync_particle_panel(
                &mut self.particle_workbench.inspector,
                &mut self.declarative,
                frame,
                visual,
            );
        }
        if self.particle_workbench.spatial_draft.is_some() && !self.particle_spatial_session_valid()
        {
            self.cancel_particle_spatial_draft();
        }

        let targets = self.particle_binding_targets();
        let canvas_binding = (!visual)
            .then(|| self.particle_canvas().selected_binding_id())
            .flatten();
        let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
            self.editor_documents
                .active_effect()
                .and_then(|effect| effect.particle_preview_asset())
        });
        let mut pending_synced_sel = None;
        if canvas_binding != self.particle_workbench.last_synced_blueprint_binding {
            self.particle_workbench.last_synced_blueprint_binding = canvas_binding;
            if let (Some(binding_id), Some(effect_asset)) = (canvas_binding, asset_ref)
                && let Some(target) = targets
                    .as_deref()
                    .and_then(|targets| targets.get(&binding_id))
            {
                let synced_sel = match target {
                    cell_3d::effects::EffectBehaviorTarget::Sound { id } => effect_asset
                        .sound(id)
                        .map(|s| asset_preview::particle_editor::ParticleSelection::AudioTrack(s.id)),
                    cell_3d::effects::EffectBehaviorTarget::Anchor { id } => effect_asset
                        .anchors
                        .iter()
                        .position(|a| &a.id == id)
                        .map(asset_preview::particle_editor::ParticleSelection::Anchor),
                    cell_3d::effects::EffectBehaviorTarget::Emitter { id } => effect_asset
                        .emitters()
                        .position(|e| &e.id == id)
                        .map(asset_preview::particle_editor::ParticleSelection::Emitter),
                    cell_3d::effects::EffectBehaviorTarget::ParticleSystem { id }
                    | cell_3d::effects::EffectBehaviorTarget::FireSimulation { id } => effect_asset
                        .systems
                        .iter()
                        .position(|sys| &sys.id == id)
                        .map(asset_preview::particle_editor::ParticleSelection::System),
                    cell_3d::effects::EffectBehaviorTarget::FireEmitter { system, object } => {
                        effect_asset
                            .systems
                            .iter()
                            .position(|sys| &sys.id == system)
                            .and_then(|si| {
                                effect_asset.systems[si]
                                    .fire()?
                                    .objects
                                    .iter()
                                    .position(|o| &o.id == object)
                                    .map(|oi| {
                                        asset_preview::particle_editor::ParticleSelection::FireObject(
                                            si, oi,
                                        )
                                    })
                            })
                    }
                };
                if let Some(sel) = synced_sel {
                    pending_synced_sel = Some(sel);
                }
            }
        }
        if let Some(sel) = pending_synced_sel {
            self.show_particle_inspector();
            self.particle_workbench
                .inspector
                .set_selected(&mut self.declarative, sel);
        }

        let visibility = self.particle_workbench.visibility.clone();
        let selected = self.particle_workbench.inspector.selected().clone();
        let has_draft = self.particle_workbench.inspector.has_unconfirmed_draft();
        if visual && let Some(effect) = self.editor_documents.active_effect_mut() {
            let candidate = self.particle_workbench.inspector.preview_candidate();
            effect.sync_particle_preview(visibility, selected, candidate, has_draft);
            self.particle_workbench
                .inspector
                .sync_texture_preview(&mut self.declarative, effect.texture_preview_image());
        }

        if visual && let Some(sound) = self.particle_workbench.inspector.selected_sound() {
            let panel = &self.particle_workbench.inspector;
            let scope = self
                .project_controller
                .audio_asset_version(sound.clip.asset);
            let auditioning = self.audio_preview.auditioning_effect()
                && self
                    .effect_audio
                    .audition
                    .as_ref()
                    .is_some_and(|(id, key)| *id == sound.id && Some(*key) == scope);
            if self.audio_preview.auditioning_effect() && !auditioning {
                self.audio_preview.stop(&self.audio_device);
            }
            let (name, clip) = self.effect_audio.effect_track(scope);
            panel.sync_audio_track(
                &mut self.declarative,
                name,
                clip.is_some() && !self.application_run_ui.running(),
                auditioning,
            );
        } else if self.audio_preview.auditioning_effect() {
            self.audio_preview.stop(&self.audio_device);
        }
        if visual {
            self.sync_particle_handles();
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
        let writable = visual && self.particle_workbench.inspector.is_writable();
        let selected = self.particle_workbench.inspector.selected();
        let visibility = &self.particle_workbench.visibility;
        let size_key_idx = self.particle_workbench.inspector.size_key_index();
        let color_key_idx = self.particle_workbench.inspector.color_key_index();
        let timeline_id = self.particle_workbench.timeline_id;

        let fire_state = asset_ref
            .filter(|_| visual)
            .and_then(|a| selected.system_index(a))
            .and_then(|i| {
                let (lit, bricks, debug) =
                    self.editor_documents.active_effect()?.fire_view_state(i)?;
                let warmup = self
                    .editor_documents
                    .active_effect()?
                    .fire_warmup_label(i)?;
                Some((i, lit, bricks, debug, warmup))
            });
        let primary_sound = asset_ref
            .and_then(|a| a.preview_audio)
            .and_then(|a| self.project_controller.effect_sound_label(a.asset));
        let scene = self.declarative.runtime_mut().scene_mut();
        let diagnostic = asset_ref
            .filter(|_| visual)
            .and_then(|a| selected.system_index(a))
            .and_then(|i| {
                let effect = self.editor_documents.active_effect()?;
                effect
                    .fluid_diagnostics(i)
                    .or_else(|| effect.fire_diagnostics(i))
            });
        let blueprint_drop_geometry = (!visual && !trial)
            .then(|| self.blueprint_views.canvas_geometry())
            .flatten()
            .filter(|g| {
                g.context.asset == asset && g.bounds.width() > 0. && g.bounds.height() > 0.
            });
        let binding_object_kinds = blueprint_drop_geometry.map(|g| {
            let mut kinds = std::collections::BTreeMap::new();
            for (binding_id, target) in targets.as_deref().into_iter().flatten() {
                kinds.insert(*binding_id, target.object_kind());
            }
            (g.context, kinds)
        });
        let hierarchy = &mut self.particle_workbench.hierarchy;
        hierarchy.set_primary_audio_name(primary_sound);
        hierarchy.sync_source(scene, &self.particle_workbench.inspector);
        hierarchy.sync(scene, asset_ref, selected, visibility, writable);
        hierarchy.sync_fire_controls(scene, fire_state);
        hierarchy.set_blueprint_drop_geometry(
            scene,
            blueprint_drop_geometry.map(|g| (g.bounds, g.widget, g.lease)),
        );
        if let Some((ctx, kinds)) = binding_object_kinds {
            self.blueprint_views
                .set_binding_object_kinds(Some(ctx), kinds);
        }
        if visual {
            scene.with_widget_mut_preserving_structure(timeline_id, |w| {
                if let Some(tl) = w.as_any_mut().downcast_mut::<ParticleTimelineWidget>() {
                    tl.set_diagnostics(diagnostic);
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
        self.sync_particle_override_note();
    }

    pub(super) fn sync_particle_trial_selection(&mut self) {
        let Some(trial) = self.particle_trial() else {
            return;
        };
        if trial.views.selected_binding_id()
            != self.particle_workbench.last_synced_blueprint_binding
        {
            self.sync_particle_workbench();
        } else {
            self.sync_particle_override_note();
        }
    }

    fn sync_particle_override_note(&mut self) {
        let Some(asset) = self.particle_scope_asset() else {
            return;
        };
        let selected = self.particle_workbench.inspector.selected();
        let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
            self.editor_documents
                .active_effect()
                .and_then(|effect| effect.particle_preview_asset())
        });
        let override_note = asset_ref.and_then(|effect_asset| {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref()?;
            let root = live.run.root_owner();
            if live.host.effect_host.owner_asset(root).ok()?.asset != asset {
                return None;
            }
            let controls = live.host.effect_host.control_overrides(root)?;
            let overridden = match selected {
                asset_preview::particle_editor::ParticleSelection::Emitter(i) => effect_asset
                    .emitter(*i)
                    .is_some_and(|e| controls.is_emitter_overridden(&e.id)),
                asset_preview::particle_editor::ParticleSelection::Anchor(i) => effect_asset
                    .anchors
                    .get(*i)
                    .is_some_and(|a| controls.is_anchor_overridden(&a.id)),
                asset_preview::particle_editor::ParticleSelection::System(i) => {
                    effect_asset.systems.get(*i).is_some_and(|sys| {
                        controls.is_particle_system_overridden(&sys.id)
                            || controls.is_fire_simulation_overridden(&sys.id)
                    })
                }
                asset_preview::particle_editor::ParticleSelection::FireObject(i, j) => {
                    effect_asset.systems.get(*i).is_some_and(|sys| {
                        sys.fire()
                            .and_then(|f| f.objects.get(*j))
                            .is_some_and(|obj| {
                                controls.is_fire_emitter_overridden(&sys.id, &obj.id)
                            })
                    })
                }
                _ => false,
            };
            overridden.then(|| "⚡ 蓝图控制中 · 运行期覆写优先于当前静态属性".to_owned())
        });
        self.particle_workbench
            .inspector
            .set_blueprint_override_note(self.declarative.runtime_mut().scene_mut(), override_note);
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
        let diagnostic = asset_ref
            .and_then(|a| selected.system_index(a))
            .and_then(|i| {
                effect
                    .fluid_diagnostics(i)
                    .or_else(|| effect.fire_diagnostics(i))
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(timeline_id, |w| {
                if let Some(tl) = w.as_any_mut().downcast_mut::<ParticleTimelineWidget>() {
                    tl.set_diagnostics(diagnostic);
                    tl.sync_state(asset_ref, selected, visibility, phase);
                }
            });
    }

    /// 失焦只中断正在进行的交互，不等同于“取消草稿”。
    pub(super) fn interrupt_particle_input(&mut self) {
        self.cancel_particle_spatial_draft();
        self.particle_workbench.pointer = None;
        self.particle_workbench.handle_press = false;
        if self.particle_workbench.attached {
            if let Some(effect) = self.editor_documents.active_effect_mut() {
                effect.finish_particle_scrub(true);
            }
            self.particle_workbench
                .curve_panel
                .retire_inputs(self.declarative.runtime_mut().scene_mut());
            self.particle_workbench
                .inspector
                .interrupt_input(&mut self.declarative);
        }
    }

    pub(super) fn cancel_particle_unconfirmed_draft(&mut self) {
        if self.cancel_particle_spatial_draft() {
            return;
        }
        if self.particle_workbench.attached {
            self.particle_workbench
                .inspector
                .cancel_unconfirmed_draft(&mut self.declarative);
        }
    }

    fn particle_spatial_session_valid(&self) -> bool {
        self.particle_workbench
            .spatial_draft
            .as_ref()
            .is_some_and(|draft| {
                let inspector = &self.particle_workbench.inspector;
                inspector.transform_source().is_some_and(
                    |(version, lease, definition, generation)| {
                        generation == draft.generation
                            && version == draft.version
                            && lease == draft.lease
                            && inspector.transform_target(definition).as_ref()
                                == Some(&draft.target)
                            && self.particle_viewport_size(lease.owner) == Some(draft.size)
                    },
                )
            })
    }

    fn particle_viewport_size(&self, viewport: WidgetId) -> Option<Vec2> {
        self.declarative
            .runtime()
            .scene()
            .with_widget(viewport, |widget| widget.bounds().size())
            .filter(|size| size.x > 0. && size.y > 0.)
    }

    fn begin_particle_spatial_draft(
        &mut self,
        kind: ViewportTransformKind,
    ) -> Result<bool, String> {
        let Some(effect) = self.editor_documents.active_effect() else {
            return Ok(false);
        };
        if !effect.particle_toolbar_state().ready {
            return Ok(false);
        }
        let inspector = &self.particle_workbench.inspector;
        let Some(target) = inspector
            .draft()
            .and_then(|asset| inspector.transform_target(asset))
        else {
            return Ok(false);
        };
        let (version, lease, baseline, generation) = inspector
            .transform_source()
            .ok_or("请确认特效资源可写，并先应用或取消属性面板的草稿")?;
        if matches!(target, ParticleTransformTarget::PathPoint { .. })
            && kind != ViewportTransformKind::Move
        {
            return Err("曲线控制点仅支持移动".into());
        }
        if matches!(target, ParticleTransformTarget::FluidBaffle(_))
            && kind == ViewportTransformKind::Rotate
        {
            return Err("矩形挡板仅可在水池 XZ 平面移动或缩放".into());
        }
        if matches!(
            target,
            ParticleTransformTarget::FireObject { .. }
                | ParticleTransformTarget::Collider(_)
                | ParticleTransformTarget::Force(_)
        ) {
            if kind == ViewportTransformKind::Scale && !target.can_scale(baseline) {
                return Err("请在烟火对象属性中调整尺寸或半径".into());
            }
            if kind == ViewportTransformKind::Rotate && !target.can_rotate(baseline) {
                return Err("该力场没有可旋转的姿态".into());
            }
        }
        let (transform, parent) = effect
            .particle_transform_pose(&target, baseline)
            .ok_or("所选对象没有可编辑的空间位置")?;
        let size = self
            .particle_viewport_size(lease.owner)
            .ok_or("特效视口当前不可见")?;
        let position = self.particle_workbench.pointer.unwrap_or(size * 0.5);
        let mut transform = ModalTransform::new(
            kind,
            SceneTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            },
            parent,
            effect.particle_transform_camera(version, size)?,
            size,
            position,
        )
        .map_err(|error| error.to_string())?;
        if matches!(target, ParticleTransformTarget::FluidBaffle(_)) {
            transform.constrain(ViewportTransformAxis::Y, true);
        }
        self.particle_workbench.spatial_draft = Some(ParticleSpatialDraft {
            generation,
            pointer_drag: false,
            curve_drag: None,
            curve_modal: None,
            version,
            lease,
            target,
            definition: baseline.clone(),
            size,
            transform,
        });
        self.preview_particle_spatial_draft();
        Ok(true)
    }

    fn preview_particle_spatial_draft(&mut self) {
        let Some(draft) = &mut self.particle_workbench.spatial_draft else {
            return;
        };
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            let feedback = draft
                .curve_modal
                .as_ref()
                .map(|(solver, _, _)| solver.feedback())
                .unwrap_or_else(|| draft.transform.feedback().to_string())
                .replace('\n', " · ");
            let result = draft.write_candidate().and_then(|()| {
                effect.preview_particle_transform(Some(&draft.definition), Some(feedback.clone()))
            });
            // 输入中的数值校验由变换工具提示，保留最近一次有效画面。
            if let Err(error) = result {
                effect.set_particle_transform_feedback(feedback);
                if draft.transform.value().is_ok() {
                    self.show_project_message(
                        "editor-operation",
                        error,
                        eui::MessageKind::Warning,
                        false,
                    );
                }
            }
        }
        self.sync_particle_handles();
    }

    fn cancel_particle_spatial_draft(&mut self) -> bool {
        if self.particle_workbench.spatial_draft.take().is_none() {
            return false;
        }
        if let Some(effect) = self.editor_documents.active_effect_mut() {
            let _ = effect.preview_particle_transform(None, None);
        }
        self.sync_particle_handles();
        true
    }

    fn confirm_particle_spatial_draft(&mut self, asset: db::AssetId) -> bool {
        if !self.particle_spatial_session_valid() {
            return self.cancel_particle_spatial_draft();
        }
        let draft = self.particle_workbench.spatial_draft.as_mut().unwrap();
        let result = draft.write_candidate().and_then(|()| {
            self.particle_workbench.inspector.submit_spatial_edit(
                &mut self.declarative,
                draft.version,
                draft.lease,
                &draft.definition,
            )
        });
        match result {
            Ok(decision) => {
                if let Some(decision) = decision {
                    if let Some((_, _, index)) = self
                        .particle_workbench
                        .spatial_draft
                        .take()
                        .and_then(|d| d.curve_modal)
                    {
                        self.particle_workbench.inspector.select_path_point(
                            &mut self.declarative,
                            index,
                            0,
                        );
                    }
                    if let Some(effect) = self.editor_documents.active_effect_mut() {
                        if let EffectAuthorDecision::Apply(request) = &decision {
                            effect.begin_transform_handoff(request.version);
                        }
                        let _ = effect.preview_particle_transform(
                            self.particle_workbench
                                .inspector
                                .preview_candidate()
                                .map(|(_, _, d)| d),
                            None,
                        );
                    }
                    self.dispatch_particle_author_decision(asset, decision);
                    self.sync_particle_handles();
                } else {
                    self.cancel_particle_spatial_draft();
                }
            }
            Err(error) => self.apply_editor_warning(error),
        }
        true
    }

    fn sync_particle_handles(&mut self) {
        let dock = &self.particle_workbench;
        let panel = &dock.inspector;

        let Some(effect) = self.editor_documents.active_effect_mut() else {
            return;
        };
        let definition = dock
            .spatial_draft
            .as_ref()
            .map(|d| &d.definition)
            .or_else(|| panel.preview_candidate().map(|(_, _, d)| d));
        if definition.is_none() && panel.path_edit_mode() {
            return;
        }
        let definition = definition.filter(|def| {
            dock.visibility
                .is_visible(panel.selected(), panel.selected(), def)
        });
        if panel.path_edit_mode() {
            let target = definition
                .and_then(|def| panel.transform_target(def))
                .map(|mut t| {
                    if let Some((_, _, i)) = dock
                        .spatial_draft
                        .as_ref()
                        .and_then(|d| d.curve_modal.as_ref())
                        && let ParticleTransformTarget::PathPoint { segment, point, .. } = &mut t
                    {
                        *segment = *i;
                        *point = 0;
                    }
                    (t, dock.pointer)
                });
            effect.set_particle_curve_gizmo(target);
        } else {
            let pose = definition.and_then(|def| match panel.transform_target(def)? {
                t @ (ParticleTransformTarget::Path(_)
                | ParticleTransformTarget::Anchor(_)
                | ParticleTransformTarget::ModelReference(_)
                | ParticleTransformTarget::Collider(_)
                | ParticleTransformTarget::Force(_)) => t.pose(def),
                t @ ParticleTransformTarget::FireObject { .. } if t.can_scale(def) => t.pose(def),
                _ => None,
            });
            effect.set_particle_gizmo(&mut self.declarative, pose);
        }
    }

    fn begin_particle_curve_modal(&mut self, extrude: bool) -> Result<(), String> {
        let panel = &self.particle_workbench.inspector;
        let asset_preview::particle_editor::ParticleSelection::Path(index) = *panel.selected()
        else {
            return Ok(());
        };
        let (version, lease, asset, _) = panel.transform_source().ok_or("曲线暂不可编辑")?;
        let Some(mut curve) = asset.paths[index].curve.clone() else {
            return Err("请选择原生曲线".into());
        };
        let id = panel
            .transform_target(asset)
            .and_then(|t| t.active_handle(asset))
            .and_then(|h| h.point_id())
            .ok_or("请选择控制点")?;
        let size = self
            .particle_viewport_size(lease.owner)
            .ok_or("视口不可见")?;
        let camera = self
            .editor_documents
            .active_effect()
            .ok_or("特效未打开")?
            .particle_transform_camera(version, size)?;
        let geometry = ParticleTransformTarget::curve_geometry(asset, index, camera, size)
            .ok_or("无法投影曲线")?
            .with_curve_controls(true);
        let start = self.particle_workbench.pointer.unwrap_or(size * 0.5);
        let id = if extrude {
            curve
                .extrude(&[id].into(), &mut cell_id::SystemIdGenerator)
                .map_err(|e| e.to_string())?
                .first()
                .copied()
                .ok_or("请选择开放曲线的端点再挤出")?
        } else {
            id
        };
        let point = curve
            .point_ids()
            .iter()
            .position(|p| *p == id)
            .ok_or("曲线控制点已失效")?;
        let solver = geometry.begin_curve_modal(curve, CurveModalOp::Grab, [id].into(), start)?;
        if !self.begin_particle_spatial_draft(ViewportTransformKind::Move)? {
            return Err("曲线预览未就绪".into());
        }
        let draft = self.particle_workbench.spatial_draft.as_mut().unwrap();
        draft.curve_modal = Some((solver, start, point));
        // Scene initially offsets the new point along its tangent. Long aligned
        // handles can temporarily fold that segment back on itself. Keep the
        // solver alive until the pointer moves to a valid position.
        if draft.write_candidate().is_ok() {
            self.preview_particle_spatial_draft();
        } else if let Some(effect) = self.editor_documents.active_effect_mut() {
            effect.set_particle_transform_feedback("移动新端点 · Enter 确认 · Esc 取消".into());
        }
        Ok(())
    }

    /// The same editor.delete intent is shared with Scene and Project Browser.
    /// Only the focused effect tree or viewport may consume it.
    pub(super) fn handle_particle_delete(&mut self) -> bool {
        let scene = self.declarative.runtime().scene();
        let Some(focus) = scene.focused_widget() else {
            return false;
        };
        let dock = &self.particle_workbench;
        if !dock.attached
            || self.particle_scope_asset().is_none()
            || self.author_surface_is_blueprint()
            || !self.editor_area_visible()
            || self.application_run_ui.running()
            || self.preview_error.is_some()
            || scene.overlay_keyboard_owned()
            || (focus != dock.hierarchy.tree_id() && Some(focus) != dock.inspector.owner())
        {
            return false;
        }
        // Backspace edits the transform's numeric input while a modal tool owns it.
        if dock.spatial_draft.is_none()
            && dock.inspector.is_writable()
            && self
                .particle_workbench
                .inspector
                .delete_selection(&mut self.declarative)
        {
            self.sync_particle_workbench();
        }
        true
    }

    pub(super) fn handle_particle_curve_shortcuts(&mut self, input: &eui::UiInputFrame) -> bool {
        use input::{UiInputEventKind, UiInputKey};
        let panel = &self.particle_workbench.inspector;
        let Some(asset) = self.particle_scope_asset() else {
            return false;
        };
        let focus = self.declarative.runtime().scene().focused_widget();
        if self.author_surface_is_blueprint()
            || !self.editor_area_visible()
            || self.application_run_ui.running()
            || self.preview_error.is_some()
            || self.declarative.runtime().scene().overlay_keyboard_owned()
            || (focus.is_some()
                && focus != panel.owner()
                && focus != Some(self.particle_workbench.hierarchy.tree_id()))
        {
            return false;
        }
        let mut handled = false;
        for event in input.events() {
            let UiInputEventKind::Key {
                key,
                pressed: true,
                repeat: false,
            } = &event.kind
            else {
                continue;
            };
            let mods = event.modifiers;
            if mods.command || mods.control || mods.alt {
                continue;
            }
            if !mods.shift
                && matches!(key, UiInputKey::Character(ch) if ch == "/")
                && self.particle_workbench.spatial_draft.is_none()
            {
                self.particle_workbench.visibility.toggle_solo();
                self.sync_particle_workbench();
                return true;
            }
            let panel = &self.particle_workbench.inspector;
            if !panel.is_writable()
                || !matches!(
                    panel.selected(),
                    asset_preview::particle_editor::ParticleSelection::Path(_)
                )
            {
                continue;
            }
            if *key == UiInputKey::Tab && !mods.shift {
                self.cancel_particle_spatial_draft();
                if self
                    .particle_workbench
                    .inspector
                    .toggle_path_edit_mode(&mut self.declarative)
                {
                    self.sync_particle_workbench();
                    handled = true;
                }
                continue;
            }
            if !self.particle_workbench.inspector.path_edit_mode() {
                continue;
            }
            if let Some((solver, _, _)) = self
                .particle_workbench
                .spatial_draft
                .as_mut()
                .and_then(|d| d.curve_modal.as_mut())
            {
                match key {
                    UiInputKey::Escape => return self.cancel_particle_spatial_draft(),
                    UiInputKey::Enter => return self.confirm_particle_spatial_draft(asset),
                    UiInputKey::Backspace => {
                        solver.pop_numeric_char();
                    }
                    UiInputKey::Character(ch) => {
                        if let Some(axis) = ["x", "y", "z"]
                            .iter()
                            .position(|a| ch.eq_ignore_ascii_case(a))
                        {
                            if mods.shift {
                                solver.toggle_plane(axis)
                            } else {
                                solver.toggle_axis(axis)
                            }
                        } else if let Some(c) = ch.chars().next() {
                            solver.push_numeric_char(c);
                        }
                    }
                    _ => continue,
                }
                self.preview_particle_spatial_draft();
                handled = true;
            } else if self.particle_workbench.spatial_draft.is_none()
                && !mods.shift
                && let UiInputKey::Character(ch) = key
                && (ch.eq_ignore_ascii_case("e") || ch.eq_ignore_ascii_case("g"))
            {
                if let Err(error) = self.begin_particle_curve_modal(ch.eq_ignore_ascii_case("e")) {
                    #[cfg(test)]
                    eprintln!("curve modal: {error}");
                    self.apply_editor_warning(error);
                }
                handled = true;
            }
        }
        handled
    }

    fn begin_particle_handle_drag(&mut self, position: Vec2) -> bool {
        if self.particle_workbench.spatial_draft.is_some() {
            return false;
        }
        let inspector = &self.particle_workbench.inspector;
        if !inspector.path_edit_mode() {
            let Some(axis) = self
                .editor_documents
                .active_effect()
                .and_then(|e| e.pick_particle_gizmo(position))
            else {
                return false;
            };
            if let Ok(true) = self.begin_particle_spatial_draft(ViewportTransformKind::Move)
                && let Some(draft) = &mut self.particle_workbench.spatial_draft
            {
                // Scene 的同轴第二次约束为局部坐标。
                draft.transform.constrain(axis, false);
                draft.transform.constrain(axis, false);
                draft.pointer_drag = true;
                return true;
            }
            return false;
        }
        let asset_preview::particle_editor::ParticleSelection::Path(index) = *inspector.selected()
        else {
            return false;
        };
        let Some((version, lease, asset, _)) = inspector.transform_source() else {
            return false;
        };
        if !self.particle_workbench.visibility.is_visible(
            inspector.selected(),
            inspector.selected(),
            asset,
        ) {
            return false;
        }
        let Some(size) = self.particle_viewport_size(lease.owner) else {
            return false;
        };
        let Some(camera) = self
            .editor_documents
            .active_effect()
            .and_then(|effect| effect.particle_transform_camera(version, size).ok())
        else {
            return false;
        };
        let Some((segment, point)) =
            ParticleTransformTarget::pick_path_point(asset, index, camera, size, position)
        else {
            return false;
        };
        let curve_drag = if asset.paths[index].curve.is_some() {
            let Some(drag) = ParticleTransformTarget::curve_geometry(asset, index, camera, size)
                .and_then(|g| {
                    let g = g.with_curve_controls(true);
                    g.begin(g.hit(position)?, position).ok()
                })
            else {
                return false;
            };
            Some((drag, position))
        } else {
            None
        };
        self.particle_workbench
            .inspector
            .select_path_point(&mut self.declarative, segment, point);
        match self.begin_particle_spatial_draft(ViewportTransformKind::Move) {
            Ok(true) => {
                if let Some(draft) = &mut self.particle_workbench.spatial_draft {
                    draft.pointer_drag = true;
                    draft.curve_drag = curve_drag;
                }
            }
            Ok(false) => return false,
            Err(error) => self.apply_editor_warning(error),
        }
        true
    }

    fn handle_particle_viewport_action(&mut self, asset: db::AssetId, action: &UiAction) -> bool {
        let Some(viewport) = self
            .editor_documents
            .active_effect()
            .map(|effect| effect.viewport)
        else {
            return false;
        };
        if let Some(gesture) = ImageViewportGestureAction::from_ui(action, viewport) {
            match gesture {
                ImageViewportGestureAction::Hover(point)
                | ImageViewportGestureAction::Update {
                    position: point, ..
                }
                | ImageViewportGestureAction::End {
                    position: point, ..
                } => {
                    self.particle_workbench.pointer = Some(point);
                    if let Some(draft) = &mut self.particle_workbench.spatial_draft {
                        let confirm = draft.pointer_drag
                            && matches!(
                                gesture,
                                ImageViewportGestureAction::End {
                                    button: eui::PointerButton::Primary,
                                    ..
                                }
                            );
                        draft.transform.update(point);
                        if let Some((_, pixel)) = &mut draft.curve_drag {
                            *pixel = point;
                        }
                        if let Some((_, pixel, _)) = &mut draft.curve_modal {
                            *pixel = point;
                        }
                        if confirm {
                            return self.confirm_particle_spatial_draft(asset);
                        }
                        self.preview_particle_spatial_draft();
                        return true;
                    }
                    if self.particle_workbench.inspector.path_edit_mode() {
                        self.sync_particle_handles();
                    }
                }
                ImageViewportGestureAction::Begin { position, button } => {
                    self.particle_workbench.pointer = Some(position);
                    self.particle_workbench.handle_press =
                        self.particle_workbench.spatial_draft.is_some();
                    if let Some(draft) = self.particle_workbench.spatial_draft.as_mut()
                        && let Some((_, pixel, _)) = &mut draft.curve_modal
                    {
                        if button == eui::PointerButton::Primary {
                            *pixel = position;
                            return self.confirm_particle_spatial_draft(asset);
                        }
                        if button == eui::PointerButton::Secondary {
                            return self.cancel_particle_spatial_draft();
                        }
                    }
                    if button == eui::PointerButton::Primary
                        && self.begin_particle_handle_drag(position)
                    {
                        self.particle_workbench.handle_press = true;
                        return true;
                    }
                }
                ImageViewportGestureAction::Cancel => {
                    self.particle_workbench.pointer = None;
                    self.particle_workbench.handle_press = false;
                    return self.cancel_particle_spatial_draft();
                }
            }
            return false;
        }
        if let Some(action) = ViewportTransformAction::from_ui(action, viewport) {
            use ViewportTransformAction::*;
            let result = match action {
                Cancel => return self.cancel_particle_spatial_draft(),
                Begin(_) if self.particle_workbench.spatial_draft.is_some() => Ok(true),
                Begin(kind) => self.begin_particle_spatial_draft(kind),
                Confirm => return self.confirm_particle_spatial_draft(asset),
                action => {
                    let Some(draft) = &mut self.particle_workbench.spatial_draft else {
                        return false;
                    };
                    match action {
                        Constrain(axis, plane) => {
                            if matches!(draft.target, ParticleTransformTarget::FluidBaffle(_))
                                && axis == ViewportTransformAxis::Y
                                && !plane
                            {
                                return true;
                            }
                            draft.transform.constrain(axis, plane);
                        }
                        Numeric(ch) => {
                            draft.transform.numeric(ch);
                        }
                        Backspace => {
                            draft.transform.backspace();
                        }
                        _ => unreachable!(),
                    }
                    self.preview_particle_spatial_draft();
                    Ok(true)
                }
            };
            return result.unwrap_or_else(|error| {
                self.apply_editor_warning(error);
                true
            });
        }
        // Use the viewport's click intent so orbit drags never select through a model.
        // A handle may have committed on release just before this activation.
        if let Some(ViewportIntent::Activate(position)) =
            ImageViewportAction::from_ui(action, viewport).map(|a| a.intent())
        {
            if std::mem::take(&mut self.particle_workbench.handle_press)
                || self.particle_workbench.spatial_draft.is_some()
                || self.particle_workbench.inspector.path_edit_mode()
            {
                return true;
            }
            if let Some(selection) = self.editor_documents.active_effect().and_then(|effect| {
                effect.pick_particle_resource(position, self.particle_viewport_size(viewport)?)
            }) {
                self.particle_workbench
                    .inspector
                    .set_selected(&mut self.declarative, selection);
                self.show_particle_inspector();
                self.sync_particle_workbench();
                return true;
            }
        }
        // 变换冻结视角；小键盘输入数值时产生的同批导航意图也在此消费。
        self.particle_workbench.spatial_draft.is_some()
            && (ViewportNavigationAction::from_ui(action, viewport).is_some()
                || ImageViewportAction::from_ui(action, viewport).is_some_and(|action| {
                    matches!(
                        action.intent(),
                        ViewportIntent::Orbit(_) | ViewportIntent::Pan(_) | ViewportIntent::Zoom(_)
                    )
                }))
    }

    fn binding_for_particle_selection(
        &self,
        sel: &asset_preview::particle_editor::ParticleSelection,
    ) -> Option<blueprint_editor::BindingId> {
        let effect_asset = self.particle_workbench.inspector.draft().or_else(|| {
            self.editor_documents
                .active_effect()
                .and_then(|effect| effect.particle_preview_asset())
        })?;
        let target = match sel {
            asset_preview::particle_editor::ParticleSelection::AudioTrack(id) => effect_asset
                .sound(id)
                .map(|s| cell_3d::effects::EffectBehaviorTarget::Sound { id: s.id }),
            asset_preview::particle_editor::ParticleSelection::Anchor(i) => effect_asset
                .anchors
                .get(*i)
                .map(|a| cell_3d::effects::EffectBehaviorTarget::Anchor { id: a.id.clone() }),
            asset_preview::particle_editor::ParticleSelection::Emitter(i) => effect_asset
                .emitter(*i)
                .map(|e| cell_3d::effects::EffectBehaviorTarget::Emitter { id: e.id.clone() }),
            asset_preview::particle_editor::ParticleSelection::System(i) => {
                effect_asset.systems.get(*i).and_then(|sys| {
                    if sys.particles().is_some() {
                        Some(cell_3d::effects::EffectBehaviorTarget::ParticleSystem {
                            id: sys.id.clone(),
                        })
                    } else if sys.fire().is_some() {
                        Some(cell_3d::effects::EffectBehaviorTarget::FireSimulation {
                            id: sys.id.clone(),
                        })
                    } else {
                        None
                    }
                })
            }
            asset_preview::particle_editor::ParticleSelection::FireObject(i, j) => {
                effect_asset.systems.get(*i).and_then(|sys| {
                    let obj = sys.fire()?.objects.get(*j)?;
                    Some(cell_3d::effects::EffectBehaviorTarget::FireEmitter {
                        system: sys.id.clone(),
                        object: obj.id.clone(),
                    })
                })
            }
            _ => None,
        }?;
        self.particle_binding_targets()?
            .iter()
            .find_map(|(bid, t)| (t == &target).then_some(*bid))
    }

    fn jump_to_selected_effect_blueprint_node(&mut self) {
        let sel = self.particle_workbench.inspector.selected().clone();
        let Some(binding_id) = self.binding_for_particle_selection(&sel) else {
            self.show_project_message(
                "editor-operation",
                "当前对象尚未在蓝图画布中建立绑定节点",
                eui::MessageKind::Info,
                false,
            );
            return;
        };
        if self.particle_trial().is_some() {
            if let Err(error) = self.set_graph_trial_canvas_visible(true) {
                self.show_project_message("effect-jump", &error, eui::MessageKind::Warning, false);
                return;
            }
        } else if !self.author_surface_is_blueprint() {
            let _ = self.set_spatial_author_surface(
                crate::spatial_author_document::SceneAuthorSurface::Logic,
            );
        }
        self.particle_workbench.last_synced_blueprint_binding = Some(binding_id);
        let views = self.particle_canvas();
        let scene = self.declarative.runtime_mut().scene_mut();
        if let Some(node_id) = views.select_nodes_for_binding(scene, binding_id) {
            views.focus_node_if_outside_viewport(scene, node_id);
        }
    }

    fn apply_effect_blueprint_reference(&mut self, asset: db::AssetId, key: &str, point: Vec2) {
        let result = (|| -> Result<crate::project_controller::ProjectControllerOutcome, String> {
            let geometry = self
                .blueprint_views
                .canvas_geometry()
                .filter(|g| {
                    g.context.asset == asset && g.bounds.width() > 0. && g.bounds.height() > 0.
                })
                .ok_or("请先打开当前特效的内嵌蓝图画布")?;
            let effect = self
                .particle_workbench
                .inspector
                .draft()
                .or_else(|| {
                    self.editor_documents
                        .active_effect()
                        .and_then(|e| e.particle_preview_asset())
                })
                .ok_or("当前特效文档尚未就绪")?;
            let selection =
                asset_preview::particle_editor::ParticleSelection::from_key(key, effect)
                    .ok_or("拖入的特效对象已不存在")?;
            let (semantic_target, label) = match selection {
                asset_preview::particle_editor::ParticleSelection::AudioTrack(id) => {
                    let sound = effect.sound(&id).ok_or("声音对象已不存在")?;
                    let label = if sound.name.is_empty() {
                        self.project_controller
                            .effect_sound_label(sound.clip.asset)
                            .unwrap_or("声音")
                            .to_owned()
                    } else {
                        sound.name
                    };
                    (scene_editor::effect_sound_ref(asset, &id), label)
                }
                asset_preview::particle_editor::ParticleSelection::Emitter(i) => {
                    let emitter = effect.emitter(i).ok_or("粒子发射器已不存在")?;
                    (
                        scene_editor::effect_emitter_ref(asset, &emitter.id),
                        emitter
                            .display_name
                            .as_deref()
                            .unwrap_or(emitter.id.as_str())
                            .to_owned(),
                    )
                }
                asset_preview::particle_editor::ParticleSelection::Anchor(i) => {
                    let anchor = effect.anchors.get(i).ok_or("特效锚点已不存在")?;
                    (
                        scene_editor::effect_anchor_ref(asset, &anchor.id),
                        anchor
                            .display_name
                            .as_deref()
                            .unwrap_or(anchor.id.as_str())
                            .to_owned(),
                    )
                }
                asset_preview::particle_editor::ParticleSelection::System(i) => {
                    let system = effect.systems.get(i).ok_or("特效系统已不存在")?;
                    if system.particles().is_some() {
                        (
                            scene_editor::effect_particle_system_ref(asset, &system.id),
                            system.name.clone(),
                        )
                    } else if system.fire().is_some() {
                        (
                            scene_editor::effect_fire_simulation_ref(asset, &system.id),
                            system.name.clone(),
                        )
                    } else {
                        return Err("该系统暂不支持作为蓝图控制目标".into());
                    }
                }
                asset_preview::particle_editor::ParticleSelection::FireObject(i, j) => {
                    let system = effect.systems.get(i).ok_or("烟火模拟系统已不存在")?;
                    let fire = system.fire().ok_or("目标系统不是烟火模拟")?;
                    let obj = fire.objects.get(j).ok_or("烟火对象已不存在")?;
                    if !matches!(obj.kind, cell_3d::effects::FireObjectKind::Emitter(_)) {
                        return Err("仅烟火发射器支持直接拖入蓝图控制".into());
                    }
                    (
                        scene_editor::effect_fire_emitter_ref(asset, &system.id, &obj.id),
                        obj.name.clone(),
                    )
                }
                _ => return Err("该节点暂不支持作为蓝图控制目标".into()),
            };
            let position = geometry
                .binding_drop_origin(point, &label)
                .ok_or("请将特效对象拖放到右侧蓝图画布内")?;
            let context = geometry.context;
            let request = cell_semantics::SemanticActionRequest {
                request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
                target: blueprint_editor::graph_semantic_ref(
                    context.asset.into_raw(),
                    context.graph,
                ),
                operation: "behavior.local_reference_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([
                    (
                        "behavior.name".parse().unwrap(),
                        cell_semantics::SemanticValue::Text(label),
                    ),
                    (
                        "behavior.target".parse().unwrap(),
                        cell_semantics::SemanticValue::Reference(Box::new(semantic_target)),
                    ),
                    (
                        "blueprint.position_x".parse().unwrap(),
                        cell_semantics::SemanticValue::Number(f64::from(position.x)),
                    ),
                    (
                        "blueprint.position_y".parse().unwrap(),
                        cell_semantics::SemanticValue::Number(f64::from(position.y)),
                    ),
                ]),
                expected_revision: Some(context.document_revision),
                dry_run: false,
            };
            Ok(self.project_controller.apply_behavior_author_request(
                context,
                request,
                "添加特效对象引用",
            ))
        })();
        match result {
            Ok(outcome) => self.apply_project_outcome(outcome),
            Err(message) => self.show_project_message(
                "editor-operation",
                message,
                eui::MessageKind::Warning,
                false,
            ),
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
                if let Err(error) =
                    PreviewProjectPort::apply_effect_author(&mut self.project_controller, *request)
                {
                    if let Some(effect) = self.editor_documents.active_effect_mut() {
                        effect.cancel_transform_handoff();
                    }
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
        let Some(asset) = self.particle_scope_asset() else {
            return false;
        };
        if !self.particle_workbench.hierarchy_attached
            || self.particle_workbench.active_asset != Some(asset)
        {
            return false;
        }
        if self
            .particle_workbench
            .inspector
            .is_blueprint_jump_action(action)
        {
            self.jump_to_selected_effect_blueprint_node();
            return true;
        }
        let visual = self.particle_workbench.attached && !self.author_surface_is_blueprint();
        if visual
            && let Some(play) = self
                .particle_workbench
                .inspector
                .audio_audition_action(action)
        {
            if let Err(error) = self.audition_effect_track(asset, play) {
                self.apply_editor_warning(error);
            }
            self.sync_particle_workbench();
            return true;
        }
        if visual && self.handle_particle_viewport_action(asset, action) {
            return true;
        }

        // 1. 左侧特效层级动作
        let hierarchy_action = {
            let asset_ref = self.particle_workbench.inspector.draft().or_else(|| {
                self.editor_documents
                    .active_effect()
                    .and_then(|effect| effect.particle_preview_asset())
            });
            let panel = &self.particle_workbench.hierarchy;
            asset_ref
                .and_then(|asset| {
                    panel.context_action(self.declarative.runtime_mut().scene_mut(), asset, action)
                })
                .or_else(|| panel.action(asset_ref, action))
        };
        if let Some(h_act) = hierarchy_action {
            match h_act {
                ParticleHierarchyAction::ToggleIgnition(i)
                | ParticleHierarchyAction::ToggleBricks(i)
                | ParticleHierarchyAction::SetWarmup(i, _)
                | ParticleHierarchyAction::SetDebug(i, _) => {
                    if visual && let Some(effect) = self.editor_documents.active_effect_mut() {
                        match h_act {
                            ParticleHierarchyAction::ToggleIgnition(_) => {
                                effect.toggle_fire_ignition(i)
                            }
                            ParticleHierarchyAction::ToggleBricks(_) => {
                                effect.toggle_fire_bricks(i)
                            }
                            ParticleHierarchyAction::SetWarmup(_, choice) => {
                                effect.set_fire_warmup(i, choice)
                            }
                            ParticleHierarchyAction::SetDebug(_, choice) => {
                                effect.set_fire_debug(i, choice)
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                ParticleHierarchyAction::Select(sel) => {
                    self.particle_workbench
                        .inspector
                        .set_selected(&mut self.declarative, sel.clone());
                    self.show_particle_inspector();
                    if !visual {
                        let binding = self.binding_for_particle_selection(&sel);
                        let views = self.particle_canvas();
                        let scene = self.declarative.runtime_mut().scene_mut();
                        self.particle_workbench.last_synced_blueprint_binding = binding;
                        let node = binding.and_then(|id| views.select_nodes_for_binding(scene, id));
                        if node.is_none() {
                            views.clear_selection(scene);
                        }
                        if self.particle_trial().is_none() {
                            let outcome = self.project_controller.blueprint_select_node(node);
                            self.apply_project_outcome(outcome);
                        }
                    }
                }
                ParticleHierarchyAction::ToggleVisibility(key) => {
                    self.particle_workbench.visibility.toggle_key(&key);
                }
                ParticleHierarchyAction::ToggleSolo => {
                    self.particle_workbench.visibility.toggle_solo();
                }
                ParticleHierarchyAction::ShowAll => {
                    self.particle_workbench.visibility.show_all_objects();
                }
                ParticleHierarchyAction::JumpToBlueprint(target) => {
                    self.particle_workbench
                        .inspector
                        .set_selected(&mut self.declarative, target);
                    self.jump_to_selected_effect_blueprint_node();
                }
                ParticleHierarchyAction::ClearAudio(id) if visual => {
                    self.set_effect_audio(Some(&id), None);
                }
                ParticleHierarchyAction::RenameNode(target, name) if visual => {
                    self.particle_workbench.inspector.rename_hierarchy_node(
                        &mut self.declarative,
                        target,
                        &name,
                    );
                }
                ParticleHierarchyAction::DeleteNode(target) if visual => {
                    self.particle_workbench
                        .inspector
                        .delete_hierarchy_node(&mut self.declarative, target);
                }
                ParticleHierarchyAction::AddEmitterTo(target) if visual => {
                    let inspector = &mut self.particle_workbench.inspector;
                    inspector.set_selected(&mut self.declarative, target);
                    inspector.add_emitter(&mut self.declarative);
                }
                ParticleHierarchyAction::AddFireObjectTo(target, kind) if visual => {
                    let inspector = &mut self.particle_workbench.inspector;
                    inspector.set_selected(&mut self.declarative, target);
                    inspector.add_fire_object(&mut self.declarative, kind);
                }
                ParticleHierarchyAction::AddSystem(template) if visual => {
                    self.particle_workbench
                        .inspector
                        .add_system(&mut self.declarative, template);
                }
                ParticleHierarchyAction::AddFireObject(kind) if visual => {
                    self.particle_workbench
                        .inspector
                        .add_fire_object(&mut self.declarative, kind);
                }
                ParticleHierarchyAction::CreateCollider(kind) if visual => {
                    self.particle_workbench
                        .inspector
                        .create_collider(&mut self.declarative, kind);
                }
                ParticleHierarchyAction::CreateForce(index) if visual => {
                    self.particle_workbench
                        .inspector
                        .create_force(&mut self.declarative, index);
                }
                ParticleHierarchyAction::AddEmitter if visual => {
                    self.particle_workbench
                        .inspector
                        .add_emitter(&mut self.declarative);
                }
                ParticleHierarchyAction::AddPath if visual => {
                    self.particle_workbench
                        .inspector
                        .add_scene_path(&mut self.declarative, false);
                }
                ParticleHierarchyAction::AddNurbs if visual => {
                    self.particle_workbench
                        .inspector
                        .add_scene_path(&mut self.declarative, true);
                }
                ParticleHierarchyAction::AddAnchor if visual => {
                    self.particle_workbench
                        .inspector
                        .add_anchor(&mut self.declarative);
                }
                ParticleHierarchyAction::SetQuery(query) => {
                    self.particle_workbench.hierarchy.set_query(query);
                }
                ParticleHierarchyAction::BlueprintReference { key, point } => {
                    if self.particle_trial().is_none() {
                        self.apply_effect_blueprint_reference(asset, &key, point);
                    }
                    return true;
                }
                ParticleHierarchyAction::ClearAudio(_)
                | ParticleHierarchyAction::RenameNode(..)
                | ParticleHierarchyAction::DeleteNode(_)
                | ParticleHierarchyAction::AddEmitterTo(_)
                | ParticleHierarchyAction::AddFireObjectTo(..)
                | ParticleHierarchyAction::AddSystem(_)
                | ParticleHierarchyAction::AddFireObject(_)
                | ParticleHierarchyAction::AddEmitter
                | ParticleHierarchyAction::CreateCollider(_)
                | ParticleHierarchyAction::CreateForce(_)
                | ParticleHierarchyAction::AddPath
                | ParticleHierarchyAction::AddNurbs
                | ParticleHierarchyAction::AddAnchor
                | ParticleHierarchyAction::Handled => {}
            }
            self.sync_particle_workbench();
            return true;
        }

        if !visual {
            return false;
        }

        // 2. 底部特效时间轴动作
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
                ParticleTimelineAction::BeginScrub => {
                    if let Some(effect) = self.editor_documents.active_effect_mut() {
                        effect.begin_particle_scrub();
                    }
                }
                ParticleTimelineAction::FinishScrub { cancel } => {
                    if let Some(effect) = self.editor_documents.active_effect_mut() {
                        effect.finish_particle_scrub(cancel);
                    }
                }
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

        // 4. 右侧特效属性检视器动作
        let was_editing_path = self.particle_workbench.inspector.path_edit_mode();
        if let Some(decision) = self
            .particle_workbench
            .inspector
            .action(&mut self.declarative, action)
        {
            self.dispatch_particle_author_decision(asset, decision);
            self.sync_particle_workbench();
            let panel = &self.particle_workbench.inspector;
            if !was_editing_path
                && panel.path_edit_mode()
                && let Some(viewport) = panel.owner()
            {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .request_focus(viewport);
            }
            return true;
        }

        false
    }

    pub(super) fn toggle_particle_overlay(
        &mut self,
        option: crate::titlebar_toolbar::OverlayOption,
    ) {
        use crate::titlebar_toolbar::OverlayOption::*;
        let Some((asset, EditorKind::Effect)) = self.project_controller.active_document() else {
            return;
        };
        let Some(effect) = self
            .editor_documents
            .active_effect_mut()
            .filter(|e| e.is_particle_mode())
        else {
            return;
        };
        let v = &mut self.particle_workbench.visibility;
        let command = match option {
            Grid => Some(ParticleCommand::ToggleGround),
            Floor => Some(ParticleCommand::ToggleFloor),
            Shadows => Some(ParticleCommand::ToggleShadows),
            Axes => Some(ParticleCommand::ToggleAxes),
            WhiteBackground => Some(ParticleCommand::ToggleWhiteBackground),
            _ => None,
        };
        if let Some(cmd) = command {
            effect.apply_particle_command(&mut self.project_controller, asset, cmd);
        } else {
            let flag = match option {
                Emitters => &mut v.hide_emitters,
                Colliders => &mut v.hide_colliders,
                Curves => &mut v.hide_curves,
                Forces => &mut v.hide_forces,
                Anchors => &mut v.hide_anchors,
                FireGrid => &mut v.show_fire_grid,
                _ => unreachable!(),
            };
            *flag = !*flag;
        }
        self.sync_particle_workbench();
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

impl CellEditor {
    pub(super) fn particle_resource_drop_rows(&self) -> Vec<(String, String, math::Rect)> {
        let dock = &self.particle_workbench;
        if !dock.attached
            || dock.spatial_draft.is_some()
            || self.author_surface_is_blueprint()
            || self.particle_trial().is_some()
        {
            return vec![];
        }
        let Some((version, lease, current)) = dock.inspector.spatial_edit_source() else {
            return vec![];
        };
        let scene = self.declarative.runtime().scene();
        if self.particle_scope_asset() != Some(version.asset) || !self.editor_area_visible() {
            return vec![];
        }
        let show_tree = dock.hierarchy_attached
            && scene.with_widget(self.ids.primary_side_bar, |w| {
                w.as_any()
                    .downcast_ref::<SideBarHost>()
                    .and_then(|host| host.active_key())
                    == Some(PARTICLE_HIERARCHY_PAGE)
            }) == Some(true)
            && scene.with_widget(self.ids.workbench, |w| {
                w.as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .primary_side_bar_visible
            }) == Some(true);
        [
            "group:models",
            "group:textures",
            "group:audio",
            "group:resources",
            "view",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain(
            current
                .sound_objects()
                .map(|s| format!("audio:{}", s.id.as_str())),
        )
        .filter_map(|key| {
            let bounds = if key == "view" {
                self.visible_viewport_bounds(self.editor_documents.active_effect()?.viewport)?
            } else if show_tree {
                dock.hierarchy.resource_row_bounds(scene, &key)?
            } else {
                return None;
            };
            let id = format!(
                "fx-drop:{}:{}:{}:{}:{}:{key}",
                version.project,
                version.asset,
                version.project_revision.value(),
                version.author_revision,
                lease.generation
            );
            Some((key, id, bounds))
        })
        .collect()
    }

    fn audition_effect_track(&mut self, asset: db::AssetId, play: bool) -> Result<(), String> {
        if !play {
            if self.audio_preview.auditioning_effect() {
                self.audio_preview.stop(&self.audio_device);
            }
            return Ok(());
        }
        if self.application_run_ui.running() || !self.editor_area_visible() {
            return Ok(());
        }
        let sound = self
            .particle_workbench
            .inspector
            .selected_sound()
            .ok_or("声音对象已不存在")?;
        let scope = self
            .project_controller
            .audio_asset_version(sound.clip.asset)
            .ok_or("特效音轨来源已变化")?;
        let (_, Some(clip)) = self.effect_audio.effect_track(Some(scope)) else {
            return Err("声音尚未就绪".into());
        };
        self.project_controller
            .audio_asset_session(scope)
            .ok_or("声音来源已变化")?
            .authorize_asset_views(scope.project, &[scope.asset], scope.revision)
            .map_err(|error| error.to_string())?;
        let effect = self
            .editor_documents
            .active_effect_mut()
            .ok_or("特效已关闭")?;
        if effect.is_playing() {
            effect.apply_particle_command(
                &mut self.project_controller,
                asset,
                ParticleCommand::TogglePlay,
            );
        }
        let clip = clip.clone();
        self.effect_audio.stop(&self.audio_device);
        self.effect_audio.audition = Some((sound.id, scope));
        self.audio_preview.audition_effect(
            &self.audio_device,
            scope,
            clip,
            sound.volume,
            sound.looping,
        )
    }

    fn set_effect_audio(&mut self, target: Option<&LocalId>, audio: Option<(AssetRef, String)>) {
        let inspector = &mut self.particle_workbench.inspector;
        let Some((version, lease, current)) = inspector.spatial_edit_source() else {
            return;
        };
        let mut definition = current.clone();
        let audio = audio.map(|(clip, label)| {
            // Same-source objects must remain distinguishable in the tree and
            // in newly dragged references. Reserve space for a numeric suffix.
            let primary = current
                .preview_audio
                .and_then(|clip| self.project_controller.effect_sound_label(clip.asset));
            let used = |candidate: &str| {
                primary == Some(candidate)
                    || current
                        .sounds
                        .iter()
                        .any(|s| Some(&s.id) != target && s.name == candidate)
            };
            let short = label.trim();
            let mut name = short[..short.floor_char_boundary(128)].to_owned();
            let mut index = 2;
            while used(&name) {
                let suffix = format!(" ({index})");
                name = format!(
                    "{}{suffix}",
                    &short[..short.floor_char_boundary(128 - suffix.len())]
                );
                index += 1;
            }
            (clip, name)
        });
        match (target, audio) {
            (Some(id), None) => {
                if current.attachment.as_ref().is_some_and(|a| a.slot.targets.values().any(|t|
                    matches!(t, cell_3d::effects::EffectBehaviorTarget::Sound { id: bound } if bound == id))) {
                    self.apply_editor_warning("声音仍被蓝图引用，请先移除绑定，或直接拖入新资源替换声音");
                    return;
                }
                if id.as_str() == DEFAULT_SOUND_ID {
                    definition.preview_audio = None;
                    definition.audio_volume = 1.;
                    definition.audio_looping = false;
                } else {
                    definition.sounds.retain(|s| &s.id != id);
                }
            }
            (Some(id), Some((clip, name))) => {
                if current.sound(id).is_none_or(|s| s.clip == clip) {
                    return;
                }
                if id.as_str() == DEFAULT_SOUND_ID {
                    definition.preview_audio = Some(clip);
                } else if let Some(sound) = definition.sounds.iter_mut().find(|s| &s.id == id) {
                    sound.clip = clip;
                    sound.name = name;
                }
            }
            (None, Some((clip, name))) => {
                if current.sound_objects().count() >= MAX_EFFECT_SOUNDS {
                    self.apply_editor_warning(format!(
                        "每个特效最多支持 {MAX_EFFECT_SOUNDS} 个声音对象"
                    ));
                    return;
                }
                // Object identity survives clip replacement and is never reused after deletion.
                let id: db::AssetId =
                    cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
                definition.sounds.push(EffectSound {
                    id: LocalId::new(format!("sound_{}", id.into_raw()))
                        .expect("generated local id"),
                    clip,
                    name,
                    volume: 1.,
                    looping: false,
                });
            }
            (None, None) => return,
        }
        match inspector.submit_spatial_edit(&mut self.declarative, version, lease, &definition) {
            Ok(Some(decision)) => self.dispatch_particle_author_decision(version.asset, decision),
            Ok(None) => (),
            Err(error) => self.apply_editor_warning(error),
        }
    }

    pub(super) fn handle_particle_resource_drop(
        &mut self,
        source_id: String,
        keys: Vec<String>,
        target: String,
        position: Vec2,
    ) {
        use cell_3d::effects::{
            EffectResource, EffectResourceSource, ResourceKind, ops::next_unique_local_id,
        };
        let row = self
            .particle_resource_drop_rows()
            .into_iter()
            .find(|(_, id, r)| {
                *id == target
                    && position.x >= r.min.x
                    && position.y >= r.min.y
                    && position.x < r.max.x
                    && position.y < r.max.y
            });
        let (Some((folder, _, _)), "project", [key]) = (row, source_id.as_str(), keys.as_slice())
        else {
            self.apply_editor_warning("请将单个项目模型、贴图或声音拖入当前特效的资源槽");
            return;
        };
        let entry = eui_components::ProjectBrowserEntryRef {
            source_id,
            entry_key: key.clone(),
        };
        let (asset, kind, name) = match self.project_controller.effect_drop_resource(&entry) {
            Ok(item) => item,
            Err(error) => {
                self.apply_project_outcome(error);
                return;
            }
        };
        let folder = folder.as_str();
        let kind = match kind {
            db::AssetKind::Audio
                if matches!(folder, "view" | "group:resources" | "group:audio")
                    || folder.starts_with("audio:") =>
            {
                let id = folder
                    .strip_prefix("audio:")
                    .map(|id| LocalId::new(id).expect("validated drop row"));
                self.set_effect_audio(
                    id.as_ref(),
                    Some((
                        AssetRef {
                            asset,
                            revision: None,
                        },
                        name,
                    )),
                );
                return;
            }
            db::AssetKind::Model
                if matches!(folder, "view" | "group:resources" | "group:models") =>
            {
                ResourceKind::Model
            }
            db::AssetKind::Texture if matches!(folder, "group:textures" | "group:resources") => {
                ResourceKind::Texture
            }
            _ => {
                self.apply_editor_warning("资源类型与目录不匹配");
                return;
            }
        };
        let inspector = &mut self.particle_workbench.inspector;
        let Some((version, lease, current)) = inspector.spatial_edit_source() else {
            return;
        };
        let source = EffectResourceSource::Asset(cell_3d::asset::AssetRef {
            asset,
            revision: None,
        });
        if let Some(index) = current
            .resources
            .iter()
            .position(|r| r.kind == kind && r.source == source)
        {
            inspector.set_selected(
                &mut self.declarative,
                asset_preview::particle_editor::ParticleSelection::Resource(index),
            );
            self.show_particle_inspector();
            return;
        }
        let mut definition = current.clone();
        let prefix = match kind {
            ResourceKind::Texture => "texture",
            ResourceKind::Model => "model",
        };
        let id = next_unique_local_id(
            &format!("{prefix}_{name}"),
            definition.resources.iter().map(|r| &r.id),
        );
        definition.resources.push(EffectResource {
            display_name: None,
            id,
            kind,
            source,
            preview_transform: None,
            preview_animation: None,
        });
        match inspector.submit_spatial_edit(&mut self.declarative, version, lease, &definition) {
            Ok(Some(decision)) => self.dispatch_particle_author_decision(version.asset, decision),
            Ok(None) => (),
            Err(error) => self.apply_editor_warning(error),
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "particle_roundtrip_tests.rs"]
mod acceptance;
