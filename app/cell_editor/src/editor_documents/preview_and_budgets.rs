//! `EditorDocuments` 的渲染配方/材质预览预算、帧需求与实时重绘调度。

use super::*;

impl EditorDocuments {
    pub(crate) fn render_recipe_view_identity(&self, asset: AssetId) -> Option<WidgetId> {
        self.records.values().find(|record|record.asset==asset&&matches!(&record.surface,Surface::Preview(document) if matches!(document.as_ref(),asset_preview::document::PreviewDocument::RenderRecipe(_)))).map(|record|record.root)
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn set_recipe_trace_host_waker(&mut self, wake: eui_winit::HostWaker) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface {
                document.set_trace_host_waker(wake.clone());
            }
        }
        self.recipe_trace_waker = Some(wake);
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn recipe_trace_cpu_upper_bytes(&self) -> u64 {
        let retired = asset_preview::trace_recipe_preview::retired_model_oidn_bytes();
        self.records
            .values()
            .try_fold(retired, |sum, record| {
                let extra = match &record.surface {
                    Surface::Preview(document) => document.trace_external_cpu_upper_bytes(),
                    _ => 0,
                };
                sum.checked_add(extra)
            })
            .unwrap_or(u64::MAX)
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn retire_recipe_trace_receipts(&mut self) -> bool {
        self.sync_recipe_trace_peer_cpu_budget();
        let mut changed = false;
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface {
                changed |= document.retire_trace_after_host_poll().unwrap_or(true);
            }
        }
        changed
    }
    /// Report actual retained frontend owners after retirement. Matching Arc
    /// identities overlap the Host's current DTO; all other owners stay charged.
    #[cfg(feature = "pathtrace")]
    pub(crate) fn sync_trace_cpu_budget(&mut self, controller: &mut ProjectController) -> bool {
        self.sync_recipe_trace_peer_cpu_budget();
        let total = self.recipe_trace_cpu_upper_bytes();
        let inputs = self
            .records
            .values()
            .flat_map(|record| match &record.surface {
                Surface::Preview(document) => document.model_trace_retained_inputs(),
                _ => Vec::new(),
            })
            .collect::<Vec<_>>();
        controller.set_trace_recipe_external_cpu_bytes(total);
        let changed = controller.set_model_trace_cpu_residency(total, &inputs);
        if changed {
            for record in self.records.values_mut() {
                if let Surface::Preview(document) = &mut record.surface {
                    document.request_model_trace_budget_sync();
                }
            }
        }
        changed
    }
    /// Only explicit fit, pending qualification or changed retired-budget facts
    /// request Model synchronization; ordinary sample receipts do not query metadata.
    #[cfg(feature = "pathtrace")]
    pub(crate) fn service_model_trace_views(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> bool {
        let mut changed = false;
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface {
                changed |= document.service_model_trace_view(ui, controller, record.asset);
            }
        }
        changed
    }
    #[cfg(all(test, feature = "pathtrace"))]
    pub(crate) fn model_trace_document_for_test(
        &mut self,
        asset: AssetId,
    ) -> Option<&mut asset_preview::model_document::ModelDocument> {
        self.records.values_mut().find_map(|record| {
            if record.asset == asset {
                if let Surface::Preview(document) = &mut record.surface {
                    if let asset_preview::document::PreviewDocument::Model(view) = document.as_mut()
                    {
                        return Some(view.as_mut());
                    }
                }
            }
            None
        })
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn withdraw_recipe_trace_surface_work(&mut self) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface {
                document.suspend_gpu_preparation();
            }
        }
    }
    #[cfg(feature = "pathtrace")]
    pub(super) fn sync_recipe_trace_peer_cpu_budget(&mut self) {
        let total = self.recipe_trace_cpu_upper_bytes();
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface {
                let peers = total
                    .checked_sub(document.trace_external_cpu_upper_bytes())
                    .unwrap_or(u64::MAX);
                document.set_trace_other_document_cpu_upper_bytes(peers);
            }
        }
    }
    pub(crate) fn set_recipe_candidate(
        &mut self,
        ui: &mut DeclarativeUi,
        asset: AssetId,
        candidate: &asset_preview::render_recipe_inspector::RecipePreviewCandidate<'_>,
    ) {
        for record in self.records.values_mut().filter(|r| r.asset == asset) {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::RenderRecipe(view) =
                    document.as_mut()
            {
                view.set_candidate(ui, candidate);
            }
        }
    }
    pub(crate) fn material_view_identity(&self, asset: AssetId) -> Option<WidgetId> {
        self.records.values().find(|record| record.asset == asset && matches!(&record.surface, Surface::Preview(document) if matches!(document.as_ref(), asset_preview::document::PreviewDocument::Material(_)))).map(|record| record.root)
    }
    pub(crate) fn retire_material_overlays(
        &mut self,
        ui: &mut DeclarativeUi,
        lease: asset_preview::material_overlay::MaterialPreviewLease,
    ) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Material(view) = document.as_mut()
            {
                view.set_material_overlay(lease, Err("材质预览视图来源已退休".into()));
                view.refresh_source_message(ui);
            }
        }
    }
    pub(crate) fn set_material_overlay(
        &mut self,
        ui: &mut DeclarativeUi,
        asset: AssetId,
        lease: asset_preview::material_overlay::MaterialPreviewLease,
        overlay: Result<Option<asset_preview::material_overlay::MaterialPreviewOverlay>, String>,
    ) {
        for record in self
            .records
            .values_mut()
            .filter(|record| record.asset == asset)
        {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Material(view) = document.as_mut()
            {
                view.set_material_overlay(lease, overlay.clone());
                view.refresh_source_message(ui);
            }
        }
    }
    pub(crate) fn set_material_source(
        &mut self,
        ui: &mut DeclarativeUi,
        asset: AssetId,
        lease: asset_preview::material_overlay::MaterialPreviewLease,
        source: Result<asset_preview::material_data::MaterialPreviewInput, String>,
    ) {
        for record in self
            .records
            .values_mut()
            .filter(|record| record.asset == asset)
        {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Material(view) = document.as_mut()
            {
                view.set_material_source(lease, source.clone());
                view.refresh_source_message(ui);
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn material_preview_source_status(
        &self,
        asset: AssetId,
    ) -> Option<asset_preview::material_overlay::MaterialPreviewSourceStatus> {
        self.records.values().find_map(|record| {
            if record.asset == asset
                && let Surface::Preview(document) = &record.surface
                && let asset_preview::document::PreviewDocument::Material(view) = document.as_ref()
            {
                Some(view.preview_source_status())
            } else {
                None
            }
        })
    }

    pub fn material_feedback_pending(&self) -> bool {
        self.records.values().any(|record| match &record.surface {
            Surface::Preview(document) => document.feedback_pending(),
            Surface::Scene(document) => document.preview.feedback_pending(),
            _ => false,
        })
    }

    pub fn model_animation_active(&self) -> bool {
        self.records.values().any(|record| {
            !record.spatial_logic_active()
                && matches!(&record.surface, Surface::Preview(d) if d.is_playing())
        })
    }

    pub fn scene_fire_needs_redraw(&self) -> bool {
        self.records.values().any(|record| {
            !record.spatial_logic_active()
                && match &record.surface {
                    Surface::Scene(view) => view.preview.fire_needs_redraw(),
                    Surface::Preview(doc) => {
                        matches!(doc.as_ref(), PreviewDocument::Prefab(view) if view.fire_needs_redraw())
                    }
                    _ => false,
                }
        })
    }

    pub fn live_fire_playing(&self) -> bool {
        self.records.values().any(|record| {
            matches!(&record.surface, Surface::Preview(document)
                if matches!(document.as_ref(), PreviewDocument::Effect(view) if view.live_fire_playing()))
        })
    }

    pub fn gpu_frame_presented(&mut self, foreground: bool) {
        for record in self.records.values_mut() {
            match &mut record.surface {
                Surface::Scene(document) => document.preview.gpu_frame_presented(),
                Surface::Preview(document) => match document.as_mut() {
                    PreviewDocument::Effect(view) => view.gpu_frame_presented(foreground),
                    PreviewDocument::Prefab(view) => view.gpu_frame_presented(),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    pub fn suspend_fire_presentation(&mut self) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface
                && let PreviewDocument::Effect(view) = document.as_mut()
            {
                view.suspend_fire_presentation();
            }
        }
    }

    pub fn tick_preview_animations(&mut self, ui: &mut DeclarativeUi, dt: f32) -> bool {
        let mut playback_changed = false;
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            if let Surface::Preview(document) = &mut record.surface {
                playback_changed |= matches!(document.as_ref(), PreviewDocument::Model(model)
                    if model.is_playing() && model.control_state().tab == ControlTab::Animation)
                    || matches!(document.as_ref(), PreviewDocument::Effect(effect)
                        if effect.is_playing());
                document.tick(ui, dt);
            }
        }
        playback_changed
    }

    #[cfg(test)]
    pub(crate) fn rendered_spatial_mesh_for_test(&self) -> bool {
        let Some(doc) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.surface.scene())
        else {
            return false;
        };
        !doc.preview.gpu_resources_pending_for_test()
            && doc
                .preview
                .last_encoded_stats()
                .is_some_and(|stats| stats.triangles > 0)
    }

    #[cfg(test)]
    pub fn model_preview_ready(&self, asset: AssetId) -> bool {
        self.records.values().any(|record| {
            record.asset == asset
                && matches!(&record.surface, Surface::Preview(document) if document.is_model_ready())
        })
    }

    #[cfg(test)]
    pub fn material_preview_ready(&self, asset: AssetId) -> bool {
        self.records.values().any(|record| {
            record.asset == asset
                && matches!(&record.surface, Surface::Preview(document) if document.is_material_ready())
        })
    }

    pub fn flush_material_feedback(&mut self, ui: &mut DeclarativeUi) {
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.acknowledge_feedback();
            }
            if let Surface::Preview(document) = &mut record.surface {
                document.flush_feedback(ui);
            }
        }
    }

    /// Standard controls express preview-only intents; Project reads retain their own revision.
    pub fn preview_action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
    ) -> Result<bool, String> {
        if let Some(dialog) = &mut self.effect_bindings
            && dialog.action(ui, controller, action)
        {
            return Ok(true);
        }
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Ok(false);
        };

        if record.spatial_logic_active() {
            return Ok(false);
        }
        if let Surface::Preview(document) = &mut record.surface {
            document.action(ui, controller, record.asset, action)
        } else {
            Ok(false)
        }
    }

    pub fn canvas_point_available(&self, ui: &DeclarativeUi, point: Vec2) -> bool {
        let Some(record) = self.active.as_ref().and_then(|key| self.records.get(key)) else {
            return false;
        };
        let spatial_logic = record.spatial.as_ref().is_some_and(|s| {
            s.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic
        });
        let root = if spatial_logic {
            record.root
        } else {
            record
                .spatial
                .as_ref()
                .map_or(record.root, |s| s.layout_root)
        };
        ui.runtime()
            .scene()
            .with_widget(root, |w| {
                let contains = |r: math::Rect| {
                    point.x >= r.min.x
                        && point.x < r.max.x
                        && point.y >= r.min.y
                        && point.y < r.max.y
                };
                contains(w.bounds())
                    && (spatial_logic
                        || match &record.surface {
                            Surface::Scene(doc) => ui
                                .runtime()
                                .scene()
                                .with_widget(doc.ids.viewport, |viewport| {
                                    contains(viewport.bounds())
                                })
                                .unwrap_or(false),
                            Surface::Ui(_) | Surface::Blueprint(_) => true,
                            _ => w
                                .as_any()
                                .downcast_ref::<eui_components::ViewportTools>()
                                .is_some_and(|tools| {
                                    !tools.tool_region_bounds().into_iter().any(contains)
                                }),
                        })
            })
            .unwrap_or(false)
    }

    pub fn document_at(&self, ui: &DeclarativeUi, point: Vec2) -> Option<(ProjectId, AssetId)> {
        let project = self.project?;
        let visible = self.visible_keys(ui);
        visible.into_iter().find_map(|key| {
            let record = self.records.get(&key)?;
            ui.runtime()
                .scene()
                .with_widget(record.root, |w| {
                    let b = w.bounds();
                    (b.width() > 0.
                        && b.height() > 0.
                        && point.x >= b.min.x
                        && point.y >= b.min.y
                        && point.x < b.max.x
                        && point.y < b.max.y)
                        .then_some((project, record.asset))
                })
                .flatten()
        })
    }
    /// Submitted Recipe maps must drain even when their tab or editor area is hidden.
    /// This contributes only readback polling, never hidden sampling/preparation.
    pub(crate) fn recipe_trace_readback_demand(&self) -> eui_winit::FrameDemand {
        #[cfg(not(feature = "pathtrace"))]
        let demand = eui_winit::FrameDemand::default();
        #[cfg(feature = "pathtrace")]
        let mut demand = eui_winit::FrameDemand::default();
        #[cfg(feature = "pathtrace")]
        for record in self.records.values() {
            if let Surface::Preview(document) = &record.surface {
                let view = document.gpu_frame_demand();
                demand.merge(eui_winit::FrameDemand {
                    gpu_readback_pending: view.gpu_readback_pending,
                    gpu_readback_generation: view.gpu_readback_generation,
                    ..Default::default()
                });
            }
        }
        demand
    }
    pub(crate) fn scene_gpu_frame_demand(&self, ui: &DeclarativeUi) -> eui_winit::FrameDemand {
        let mut demand = eui_winit::FrameDemand::default();
        for key in self.visible_keys(ui) {
            let Some(record) = self.records.get(&key) else {
                continue;
            };
            if record.spatial_logic_active() {
                continue;
            }
            let view = match &record.surface {
                Surface::Scene(document) => {
                    let drawable = ui
                        .runtime()
                        .scene()
                        .with_widget(document.ids.viewport, |widget| {
                            let bounds = widget.bounds();
                            bounds.width() > 0. && bounds.height() > 0.
                        })
                        .unwrap_or(false);
                    if drawable {
                        document.preview.gpu_frame_demand()
                    } else {
                        Default::default()
                    }
                }
                Surface::Preview(document) => document.gpu_frame_demand(),
                _ => Default::default(),
            };
            demand.merge(view);
        }
        demand
    }
    pub(crate) fn needs_realtime_redraw(
        &self,
        ui: &DeclarativeUi,
        preferences: RealtimeRendering,
    ) -> bool {
        self.visible_keys(ui).iter().any(|key| {
            self.records
                .get(key)
                .is_some_and(|record| match &record.surface {
                    Surface::Ui(document) => {
                        preferences.ui && document.views.surface() == UiAuthorSurface::Layout
                    }
                    Surface::Scene(_) => preferences.scene && !record.spatial_logic_active(),
                    _ => false,
                })
        })
    }

    pub(crate) fn repaint_visible_ui_canvases(&self, ui: &mut DeclarativeUi) {
        for key in self.visible_keys(ui) {
            if let Some(record) = self.records.get(&key)
                && let Surface::Ui(document) = &record.surface
                && document.views.surface() == UiAuthorSurface::Layout
                && document
                    .views
                    .request_canvas_repaint(ui.runtime_mut().scene_mut())
            {
                log::debug!(target: "cell_editor_realtime", "ui canvas repaint asset={}", record.asset);
            }
        }
    }

    pub(super) fn visible_keys(&self, ui: &DeclarativeUi) -> Vec<String> {
        ui.runtime()
            .scene()
            .with_widget(self.tabs, |w| {
                let grid = w.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                grid.snapshot()
                    .groups
                    .into_iter()
                    .filter(|g| {
                        grid.group_bounds(&g.key)
                            .is_some_and(|b| b.width() > 0. && b.height() > 0.)
                    })
                    .filter_map(|g| g.active_view)
                    .collect()
            })
            .unwrap_or_default()
    }
}
