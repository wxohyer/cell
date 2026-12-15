//! `EditorDocuments` 的标题栏/空间作者视图切换与活动文档查询接口。

use super::*;

impl EditorDocuments {
    pub(crate) fn preview_inspector_submission(
        &mut self,
        lease: crate::scene_interaction::Lease,
        value: cell_3d::document::SceneTransform,
    ) {
        if self.project != Some(lease.project) {
            return;
        }
        for record in self.records.values_mut() {
            if record.asset == lease.asset
                && let Some(SceneDocumentView {
                    preview,
                    snapshot: Some(snapshot),
                    ..
                }) = record.surface.scene_mut()
                && crate::scene_interaction::Lease::new(snapshot, lease.entity) == lease
                && snapshot.scene.entities.contains_key(&lease.entity)
            {
                preview.interaction.submit_inspector_transform(lease, value);
            }
        }
    }

    pub(crate) fn preview_inspector_draft(
        &mut self,
        draft: Option<(
            crate::scene_interaction::Lease,
            cell_3d::document::SceneTransform,
        )>,
    ) {
        for record in self.records.values_mut() {
            let Some(SceneDocumentView {
                preview, snapshot, ..
            }) = record.surface.scene_mut()
            else {
                continue;
            };
            let matched = draft.filter(|(lease, _)| {
                self.project == Some(lease.project)
                    && record.asset == lease.asset
                    && snapshot.as_ref().is_some_and(|snapshot| {
                        crate::scene_interaction::Lease::new(snapshot, lease.entity) == *lease
                            && snapshot.scene.entities.contains_key(&lease.entity)
                    })
            });
            preview
                .interaction
                .set_inspector_transform_preview(matched);
        }
    }

    /// Payload completion updates render input only, not widget identities or capabilities.
    pub(crate) fn sync_scene_residency(&mut self, controller: &ProjectController) {
        let Some(current) = controller.scene_snapshot() else {
            return;
        };
        if self.project != Some(current.project) {
            return;
        }
        for record in self.records.values_mut() {
            if record.asset == current.scene_asset
                && let Some(SceneDocumentView {
                    preview, snapshot, ..
                }) = record.surface.scene_mut()
                && snapshot.as_ref().is_some_and(|old| {
                    old.project_revision == current.project_revision
                        && old.author_revision == current.author_revision
                        && (old.residency_generation != current.residency_generation
                            || old.demand != current.demand)
                })
            {
                preview.accept_snapshot(current);
                *snapshot = Some(Arc::new(current.clone()));
            }
        }
    }

    /// Read only the currently mounted standalone Blueprint record identity.
    /// No Widget lookup, author payload or Workbench snapshot is constructed.
    /// Exact author surface for the bounded LibraryCall Inspector adapter.
    /// UI Layout and Prefab Logic are deliberately outside this capability.
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(crate) fn active_blueprint_inspector_view_identity(
        &self,
    ) -> Option<(ProjectId, AssetId, EditorKind, WidgetId, WidgetId, &str)> {
        let active = self.active.as_deref()?;
        let record = self.records.get(active)?;
        let kind = match &record.surface {
            Surface::Blueprint(_) => EditorKind::Blueprint,
            Surface::Scene(_)
                if record.kind == EditorKind::Scene
                    && record.spatial.as_ref().is_some_and(|spatial| {
                        spatial.surface.get()
                            == crate::spatial_author_document::SceneAuthorSurface::Logic
                    }) =>
            {
                EditorKind::Scene
            }
            Surface::Ui(document)
                if document.views.surface()
                    == ui_editor_frontend::author_view::UiAuthorSurface::Logic =>
            {
                EditorKind::Ui
            }
            _ => return None,
        };
        Some((
            self.project?,
            record.asset,
            kind,
            record.root,
            self.tabs,
            active,
        ))
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(crate) fn active_scene_logic_surface_identity(
        &self,
    ) -> Option<std::rc::Rc<std::cell::Cell<crate::spatial_author_document::SceneAuthorSurface>>>
    {
        let record = self.records.get(self.active.as_ref()?)?;
        if !matches!(record.surface, Surface::Scene(_)) {
            return None;
        }
        let spatial = record.spatial.as_ref()?;
        (spatial.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic)
            .then(|| spatial.surface.clone())
    }

    pub(crate) fn active_titlebar_document(
        &self,
        ui: &DeclarativeUi,
    ) -> Option<(
        ProjectId,
        AssetId,
        EditorKind,
        WidgetId,
        Option<String>,
        String,
    )> {
        self.titlebar_document_with_auxiliary(ui, None)
    }

    /// A runtime-only view has no author record. Its focus can retain the last
    /// actual author identity, but only for the exact auxiliary view supplied by Host.
    pub(crate) fn titlebar_document_with_auxiliary(
        &self,
        ui: &DeclarativeUi,
        auxiliary: Option<&str>,
    ) -> Option<(
        ProjectId,
        AssetId,
        EditorKind,
        WidgetId,
        Option<String>,
        String,
    )> {
        let active = self.active.as_ref()?;
        let record = self.records.get(active)?;
        let kind = match &record.surface {
            Surface::Scene(_) => record.kind,
            Surface::Ui(_) => EditorKind::Ui,
            Surface::Blueprint(_) => EditorKind::Blueprint,
            Surface::Preview(_) if record.spatial.is_some() => record.kind,
            Surface::Preview(document)
                if matches!(
                    document.as_ref(),
                    asset_preview::document::PreviewDocument::Effect(effect)
                        if effect.is_particle_mode()
                ) =>
            {
                EditorKind::Effect
            }
            _ => return None,
        };
        let (group, grid_view) = ui
            .runtime()
            .scene()
            .with_widget(self.tabs, |w| {
                w.as_any().downcast_ref::<WorkbenchViewGrid>().map(|g| {
                    (
                        g.snapshot()
                            .groups
                            .iter()
                            .find(|group| group.view_order.contains(active))
                            .map(|group| group.key.clone()),
                        g.active_view_key().map(str::to_owned),
                    )
                })
            })
            .flatten()?;
        if grid_view.as_ref() != Some(active)
            && !auxiliary.is_some_and(|key| grid_view.as_deref() == Some(key))
        {
            return None;
        }
        Some((
            self.project?,
            record.asset,
            kind,
            record.root,
            group,
            record.title.clone(),
        ))
    }

    pub(crate) fn set_ui_author_surface(
        &mut self,
        ui: &mut DeclarativeUi,
        surface: ui_editor_frontend::author_view::UiAuthorSurface,
    ) -> bool {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return false;
        };
        let Surface::Ui(document) = &mut record.surface else {
            return false;
        };
        let changed = document
            .layout
            .prepare_surface_change(ui.runtime_mut().scene_mut(), surface);
        if changed {
            record.blueprint_metadata_context = None;
            document
                .logic
                .views
                .invalidate_changed_views(ui.runtime_mut().scene_mut());
        }
        changed
    }
    pub(crate) fn spatial_author_surface(
        &self,
    ) -> Option<crate::spatial_author_document::SceneAuthorSurface> {
        Some(
            self.records
                .get(self.active.as_ref()?)?
                .spatial
                .as_ref()?
                .surface
                .get(),
        )
    }
    #[cfg(test)]
    pub(crate) fn spatial_operation_controls(
        &self,
        ui: &DeclarativeUi,
    ) -> (WidgetId, WidgetId, WidgetId) {
        self.records
            .get(self.active.as_ref().unwrap())
            .unwrap()
            .spatial
            .as_ref()
            .unwrap()
            .operation_controls(ui)
    }
    #[cfg(test)]
    pub(crate) fn spatial_local_controls(&self, ui: &DeclarativeUi) -> (WidgetId, WidgetId) {
        self.records
            .get(self.active.as_ref().unwrap())
            .unwrap()
            .spatial
            .as_ref()
            .unwrap()
            .local_controls(ui)
    }
    pub(crate) fn set_spatial_author_surface(
        &mut self,
        ui: &mut DeclarativeUi,
        surface: crate::spatial_author_document::SceneAuthorSurface,
    ) -> bool {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return false;
        };
        let Some(spatial) = record.spatial.as_mut() else {
            return false;
        };
        if spatial.surface.get() == surface {
            return false;
        }
        if let Some(logic) = spatial.logic.as_ref() {
            logic
                .views
                .cancel_input_drafts(ui.runtime_mut().scene_mut());
        }
        if let Surface::Scene(document) = &mut record.surface {
            document.preview.interaction.cancel_unconfirmed_draft();
        }
        if surface == crate::spatial_author_document::SceneAuthorSurface::Logic {
            spatial.ensure_logic(ui);
        }
        spatial.surface.set(surface);
        record.blueprint_metadata_context = None;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(record.root, |_| {});
        if let Some(logic) = spatial.logic.as_ref() {
            logic
                .views
                .invalidate_changed_views(ui.runtime_mut().scene_mut());
        }
        true
    }
    /// A pixel read completion cannot reinstall author canvases or tool panels.
    pub fn sync_image_previews(&mut self, ui: &mut DeclarativeUi, controller: &ProjectController) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Asset(view) = document.as_mut()
            {
                view.sync(ui, controller, record.asset);
            }
        }
    }
    /// 应用设备偏好时，只同步模型页，释放停用视图保留的光追工作。
    #[cfg(feature = "pathtrace")]
    pub(crate) fn sync_model_rendering_preference(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) {
        for (key, record) in &mut self.records {
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Model(view) = document.as_mut()
            {
                view.sync(
                    ui,
                    controller,
                    record.asset,
                    self.active.as_ref() == Some(key),
                );
            }
        }
    }

    pub(crate) fn active_model_mut(
        &mut self,
    ) -> Option<&mut asset_preview::model_document::ModelDocument> {
        let Surface::Preview(document) = &mut self.records.get_mut(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        match document.as_mut() {
            asset_preview::document::PreviewDocument::Model(model) => Some(model),
            _ => None,
        }
    }

    pub(crate) fn active_effect(
        &self,
    ) -> Option<&asset_preview::effect_document::EffectDocument> {
        let Surface::Preview(document) = &self.records.get(self.active.as_ref()?)?.surface else {
            return None;
        };
        match document.as_ref() {
            asset_preview::document::PreviewDocument::Effect(effect) => Some(effect),
            _ => None,
        }
    }

    pub(crate) fn active_particle_asset_is(&self, asset: AssetId) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .is_some_and(|record| record.asset == asset)
            && self.active_effect().is_some()
    }

    pub(crate) fn effect_by_viewport_mut(
        &mut self,
        owner: eui::WidgetId,
    ) -> Option<&mut asset_preview::effect_document::EffectDocument> {
        self.records.values_mut().find_map(|record| {
            let Surface::Preview(document) = &mut record.surface else {
                return None;
            };
            match document.as_mut() {
                asset_preview::document::PreviewDocument::Effect(effect)
                    if effect.particle_author_lease().owner == owner =>
                {
                    Some(effect.as_mut())
                }
                _ => None,
            }
        })
    }

    pub(crate) fn active_effect_mut(
        &mut self,
    ) -> Option<&mut asset_preview::effect_document::EffectDocument> {
        let Surface::Preview(document) = &mut self.records.get_mut(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        match document.as_mut() {
            asset_preview::document::PreviewDocument::Effect(effect) => Some(effect),
            _ => None,
        }
    }

    pub fn active_ui_views(&self) -> Option<UiAuthorViews> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Ui(document) => Some(document.views.clone()),
            _ => None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn active_ui_layout_painted(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: u64,
    ) -> bool {
        self.project == Some(project)
            && self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
                record.asset == asset
                    && matches!(&record.surface, Surface::Ui(document) if document.layout_painted(revision))
            })
    }
    pub fn active_blueprint_views(&self) -> Option<BlueprintViews> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(spatial) = &record.spatial
            && spatial.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic
        {
            return spatial.logic.as_ref().map(|logic| logic.views.clone());
        }
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Blueprint(document) => Some(document.views.clone()),
            Surface::Ui(document)
                if document.views.surface()
                    == ui_editor_frontend::author_view::UiAuthorSurface::Logic =>
            {
                Some(document.logic.views.clone())
            }
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn active_scene_observer(&self) -> Option<render::three_d::OrbitCamera> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => Some(document.preview.orbit),
            _ => None,
        }
    }
    pub(crate) fn active_scene_view_snapshot(
        &self,
        source: &scene_editor::SceneResourceSnapshot,
    ) -> Result<cell_player::scene::camera::EditorViewSnapshot, String> {
        match &self
            .records
            .get(self.active.as_ref().ok_or("当前没有场景视图")?)
            .ok_or("场景视图已关闭")?
            .surface
        {
            Surface::Scene(document) => document.preview.capture_editor_view_for(source),
            _ => Err("当前没有场景视图".into()),
        }
    }
    /// View preference only. The caller forwards returned demand to the disposable resource loader.
    pub(crate) fn active_scene_display_demand(&self) -> Option<cell_3d::display::ResourceDemand> {
        let SceneDocumentView { preview, .. } =
            self.records.get(self.active.as_ref()?)?.surface.scene()?;
        preview.resolved_display_plan().ok().map(|plan| plan.demand)
    }

    pub(crate) fn apply_scene_quality_preference(
        &mut self,
        quality: cell_3d::display::QualityProfile,
    ) {
        self.scene_quality = quality;
        for record in self.records.values_mut() {
            if let Surface::Scene(document) = &mut record.surface {
                document.preview.set_display_quality(quality);
            } else if let Surface::Preview(preview) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Prefab(prefab) = preview.as_mut()
            {
                prefab.set_display_quality(quality);
            }
        }
    }

    pub(crate) fn set_scene_display_preset(
        &mut self,
        preset: cell_3d::display::DisplayPreset,
    ) -> Option<cell_3d::display::ResourceDemand> {
        let SceneDocumentView { preview, .. } = self
            .records
            .get_mut(self.active.as_ref()?)?
            .surface
            .scene_mut()?;
        preview
            .set_display_request(cell_3d::display::DisplayRequest::preset(
                preset,
                cell_3d::display::ViewPurpose::SceneEdit,
            ))
            .ok()?;
        Some(preview.resolved_display_plan().ok()?.demand)
    }
    /// Display preferences never issue author Commands. The caller forwards only a changed
    /// resource demand to the existing disposable loader and requests a repaint.
    pub(crate) fn scene_display_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<cell_3d::display::ResourceDemand, String>> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let SceneDocumentView {
            preview,
            display_controls,
            ..
        } = record.surface.scene_mut()?;
        let intent = display_controls.action(action)?;
        let result = intent
            .and_then(|intent| intent.apply(preview.display_request()))
            .and_then(|request| {
                preview.set_display_request(request)?;
                Ok(preview.resolved_display_plan()?.demand)
            });
        self.sync_scene_display_widgets(ui);
        Some(result)
    }
    pub(crate) fn sync_scene_display_widgets(&self, ui: &mut DeclarativeUi) {
        // Hidden documents retain requests without projecting Widgets. Include
        // every visible split group, plus the active surface before its first layout.
        let visible = self.visible_keys(ui);
        for (key, record) in &self.records {
            if (self.active.as_ref() == Some(key) || visible.contains(key))
                && !record.spatial_logic_active()
                && let Some(SceneDocumentView {
                    preview,
                    display_controls,
                    ..
                }) = record.surface.scene()
            {
                display_controls.sync(
                    ui,
                    preview.display_request(),
                    preview.display_shadow_status(),
                    preview
                        .last_encoded_stats()
                        .map_or(0, |s| s.point_shadow_lights),
                    preview.display_preparing(),
                );
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_display_ids_for_test(&self) -> Option<BTreeMap<&'static str, WidgetId>> {
        let SceneDocumentView {
            display_controls, ..
        } = self.records.get(self.active.as_ref()?)?.surface.scene()?;
        Some(display_controls.test_ids().into_iter().collect())
    }
    #[cfg(test)]
    pub(crate) fn scene_display_request_for_test(
        &self,
    ) -> Option<cell_3d::display::DisplayRequest> {
        let SceneDocumentView { preview, .. } =
            self.records.get(self.active.as_ref()?)?.surface.scene()?;
        Some(preview.display_request())
    }
    pub fn active_scene_ids(&self) -> Option<SceneCanvasIds> {
        if self.spatial_author_surface()
            == Some(crate::spatial_author_document::SceneAuthorSurface::Logic)
        {
            return None;
        }
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => Some(document.ids),
            _ => None,
        }
    }
    /// Resolve a disposable world placement through the active Scene camera.
    pub fn active_scene_creation_transform(
        &self,
        ui: &DeclarativeUi,
        point: Vec2,
    ) -> Result<cell_3d::document::SceneTransform, String> {
        let record = self
            .records
            .get(self.active.as_ref().ok_or("没有活动场景")?)
            .ok_or("活动场景已关闭")?;
        let Surface::Scene(view) = &record.surface else {
            return Err("活动文档不是场景".into());
        };
        if record.spatial_logic_active() {
            return Err("场景视图未激活".into());
        }
        let size = ui
            .runtime()
            .scene()
            .with_widget(view.ids.viewport, |widget| widget.bounds().size())
            .ok_or("场景视口已改变")?;
        if point.x < 0.0 || point.y < 0.0 || point.x > size.x || point.y > size.y {
            return Err("创建位置不在场景视口内".into());
        }
        view.preview.creation_transform(size, point)
    }
    pub fn view_from_scene_camera(
        &mut self,
        component: cell_3d::document::SceneComponentId,
    ) -> bool {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return false;
        };
        if record.spatial_logic_active() {
            return false;
        }
        let Surface::Scene(view) = &mut record.surface else {
            return false;
        };
        view.preview.view_from_camera(component);
        true
    }
    pub fn set_scene_parameter_preview(
        &mut self,
        candidate: Option<scene_editor_frontend::scene_preview::ParameterPreview>,
    ) -> bool {
        if let Some(candidate) = candidate {
            let Some(record) = self
                .active
                .as_ref()
                .and_then(|key| self.records.get_mut(key))
            else {
                return false;
            };
            if self.project != Some(candidate.project)
                || record.asset != candidate.asset
                || record.spatial_logic_active()
            {
                return false;
            }
            let Surface::Scene(view) = &mut record.surface else {
                return false;
            };
            view.preview.set_parameter_preview(Some(candidate));
            true
        } else {
            for record in self.records.values_mut() {
                if let Surface::Scene(view) = &mut record.surface {
                    view.preview.set_parameter_preview(None);
                }
            }
            true
        }
    }
    pub(crate) fn active_scene_parameter_preview_target(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::document::SceneComponentKind,
    )> {
        let record = self.active.as_ref().and_then(|key| self.records.get(key))?;
        if record.spatial_logic_active() {
            return None;
        }
        let Surface::Scene(view) = &record.surface else {
            return None;
        };
        view.preview
            .parameter_preview()
            .map(|preview| (preview.component, preview.kind.clone()))
    }
    #[cfg(test)]
    pub fn active_scene_parameter_preview(&self) -> Option<cell_3d::document::SceneComponentKind> {
        let record = self.active.as_ref().and_then(|key| self.records.get(key))?;
        let Surface::Scene(view) = &record.surface else {
            return None;
        };
        view.preview
            .parameter_preview()
            .map(|preview| preview.kind.clone())
    }
    #[cfg(test)]
    pub fn active_scene_view_camera(&self) -> Option<cell_3d::document::SceneComponentId> {
        let record = self.active.as_ref().and_then(|key| self.records.get(key))?;
        let Surface::Scene(view) = &record.surface else {
            return None;
        };
        view.preview.observing_camera()
    }
    #[cfg(test)]
    pub fn active_scene_viewport(&self) -> Option<WidgetId> {
        self.active_scene_ids().map(|ids| ids.viewport)
    }
    pub fn command_for(&self, action: &UiAction) -> Option<(AssetId, &'static str)> {
        if action.kind != UiActionKind::Activated {
            return None;
        }
        self.records
            .values()
            .filter(|record| {
                record.spatial.as_ref().is_none_or(|s| {
                    s.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Layout
                })
            })
            .find_map(|record| match &record.surface {
                Surface::Scene(document) => document
                    .command_for(action)
                    .map(|command| (record.asset, command)),
                Surface::Preview(document) => document
                    .external_command(action)
                    .map(|command| (record.asset, command)),
                _ => None,
            })
    }

}
