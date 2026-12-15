//! `EditorDocuments` 的主题同步、观测投影同步与蓝图导航栏状态维护。

use super::*;

impl EditorDocuments {
    pub(crate) fn blueprint_navigation_ids(
        &self,
        ui: &DeclarativeUi,
    ) -> Option<(WidgetId, WidgetId)> {
        let record = self.records.get(self.active.as_ref()?)?;
        ui.runtime()
            .scene()
            .with_widget(record.root, |w| {
                w.as_any()
                    .downcast_ref::<crate::blueprint_navigation_view::BlueprintNavigationView>()
                    .map(|v| (v.breadcrumb.id(), v.open.id()))
            })
            .flatten()
    }
    pub(crate) fn sync_blueprint_navigation(
        &self,
        ui: &mut DeclarativeUi,
        items: Vec<eui::BreadcrumbItem>,
        enabled: bool,
    ) {
        let Some(record) = self.active.as_ref().and_then(|key| self.records.get(key)) else {
            return;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(record.root, |w| {
                if let Some(view) =
                    w.as_any_mut()
                        .downcast_mut::<crate::blueprint_navigation_view::BlueprintNavigationView>()
                {
                    view.sync(items, enabled);
                }
            });
    }
    pub(crate) fn maximize_active_group(&self, ui: &mut DeclarativeUi, maximize: bool) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                let group = maximize.then(|| grid.snapshot().active_group).flatten();
                grid.set_transient_maximized_group(group);
            });
    }
    /// Rebind every declarative document mounted in the Workbench's UiScene.
    pub fn set_theme(
        &mut self,
        ui: &mut DeclarativeUi,
        theme: eui::Theme,
        additional: &mut [&mut eui::BuildOutput],
    ) -> Result<(), eui::DeclarativeError> {
        let mut mounted = Vec::new();
        for record in self.records.values_mut() {
            if let Some(spatial) = &mut record.spatial {
                if spatial.logic.is_none() {
                    spatial.set_theme(theme.clone());
                } else if let Some(logic) = &mut spatial.logic {
                    mounted.push(logic.template_output_mut());
                }
            }
            match &mut record.surface {
                Surface::Scene(document) => mounted.extend(document.template_outputs_mut()),
                Surface::Blueprint(document) => mounted.push(document.template_output_mut()),
                Surface::Ui(document) => mounted.extend(document.template_outputs_mut()),
                Surface::Preview(_) => {}
            }
        }
        if let Some(dialog) = self.effect_bindings.as_mut() {
            mounted.extend(dialog.template_outputs_mut());
        }
        mounted.extend(additional.iter_mut().map(|output| &mut **output));
        ui.set_theme_with_mounted_outputs(theme, &mut mounted)?;
        for record in self.records.values_mut() {
            if let Surface::Scene(document) = &mut record.surface {
                document.preview.set_theme(&theme);
            }
        }
        Ok(())
    }

    pub fn new(tabs: WidgetId) -> Self {
        Self {
            tabs,
            project: None,
            active: None,
            preview_image: None,
            records: BTreeMap::new(),
            closing: BTreeMap::new(),
            material_images: Default::default(),
            scene_camera_inertia_active: false,
            scene_quality: cell_3d::display::QualityProfile::High,
            effect_bindings: None,
            #[cfg(feature = "pathtrace")]
            recipe_trace_waker: None,
        }
    }

    pub fn set_effect_modal(&mut self, modal: WidgetId) {
        let mut dialog = crate::effect_binding_dialog::EffectBindingDialog::new().1;
        dialog.modal = modal;
        self.effect_bindings = Some(dialog);
    }

    /// A utility tab retires author input, but retained records continue to own
    /// their snapshots and GPU resources until the actual document is closed.
    pub(crate) fn suspend_author_surface(&mut self) {
        self.cancel_scene_gestures();
        self.scene_camera_inertia_active = false;
        self.active = None;
    }
    #[cfg(test)]
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        preview_blocked: bool,
    ) {
        self.sync_observed(ui, controller, preview_blocked, &[]);
    }
    pub(crate) fn blueprint_metadata_source_ready(&self, controller: &ProjectController) -> bool {
        let Some(record) = self.active.as_ref().and_then(|key| self.records.get(key)) else {
            return false;
        };
        let Some(snapshot) = controller.blueprint_snapshot() else {
            return false;
        };
        self.project == Some(snapshot.project)
            && record.asset == snapshot.asset
            && record.blueprint_metadata_context.is_some()
            && record.blueprint_metadata_context == controller.blueprint_edit_context()
            && same_metadata_definition(
                &record.blueprint_metadata_definition,
                &snapshot.author_definition,
            )
    }
    pub(crate) fn observed_projection_ready(
        &self,
        trace: crate::authoring_diagnostics::Trace,
        controller: &ProjectController,
    ) -> bool {
        let Some(record) = self.active.as_ref().and_then(|key| self.records.get(key)) else {
            return false;
        };
        if self.project != Some(trace.project) || record.asset != trace.asset {
            return false;
        }
        match trace.domain {
            crate::authoring_diagnostics::Domain::Blueprint => {
                self.blueprint_metadata_source_ready(controller)
            }
            crate::authoring_diagnostics::Domain::Ui => {
                matches!(&record.surface, Surface::Ui(document)
                if document.views.surface() == ui_editor_frontend::author_view::UiAuthorSurface::Layout)
                    && record.ui_observation == Some(trace)
            }
        }
    }
    pub(crate) fn sync_observed(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        preview_blocked: bool,
        observations: &[crate::authoring_diagnostics::Trace],
    ) {
        #[cfg(feature = "pathtrace")]
        self.sync_trace_cpu_budget(controller);
        if let Some(dialog) = &mut self.effect_bindings {
            dialog.sync(ui, controller);
        }
        let project = controller.current_project_id();
        if self.project != project {
            for record in self.records.values_mut() {
                if let Surface::Scene(document) = &mut record.surface {
                    document.cancel_view_interaction();
                }
            }
            let keys: Vec<_> = self.records.keys().cloned().collect();
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |widget| {
                    let grid = widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap();
                    for key in keys {
                        grid.close_view(&key);
                    }
                });
            self.records.clear();
            self.closing.clear();
            self.active = None;
            self.preview_image = None;
            self.scene_camera_inertia_active = false;
            self.project = project;
        }
        for (key, baseline) in std::mem::take(&mut self.closing) {
            if !self.records.contains_key(&key) {
                continue;
            }
            match controller.release_document_view(baseline, false) {
                Ok(()) => {
                    self.finish_tab_close(
                        ui,
                        controller,
                        baseline.project(),
                        baseline.asset(),
                        key,
                    );
                }
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    self.closing.insert(key, baseline);
                }
                Err(error) => controller.report_document_close_error(error),
            }
        }
        let (Some(project), Ok(catalog)) = (project, controller.document_catalog()) else {
            return;
        };
        let obsolete: Vec<_> = self
            .records
            .iter()
            .filter(|(_, record)| !catalog.iter().any(|(id, _, _)| *id == record.asset))
            .map(|(key, _)| key.clone())
            .collect();
        let active_removed = controller.active_document().is_some_and(|(asset, _)| {
            obsolete.iter().any(|key| {
                self.records
                    .get(key)
                    .is_some_and(|record| record.asset == asset)
            })
        });
        for key in obsolete {
            if let Some(mut record) = self.records.remove(&key) {
                if let Surface::Scene(document) = &mut record.surface {
                    document.cancel_view_interaction();
                }
                controller.close_document(record.asset);
            }
            if self.preview_image.as_ref() == Some(&key) {
                self.preview_image = None;
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |w| {
                    w.as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap()
                        .close_view(&key);
                });
        }
        if active_removed {
            // Prune the whole batch before choosing: the Grid may first select another
            // deleted tab. Activate its final surviving neighbor through the normal domain
            // path so image reads and editor snapshots follow the visible document.
            let next = ui
                .runtime()
                .scene()
                .with_widget(self.tabs, |widget| {
                    let state = widget
                        .as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .unwrap()
                        .snapshot();
                    state
                        .groups
                        .iter()
                        .find(|group| Some(&group.key) == state.active_group.as_ref())
                        .and_then(|group| group.active_view.clone())
                        .or_else(|| {
                            state
                                .groups
                                .iter()
                                .find_map(|group| group.active_view.clone())
                        })
                })
                .flatten();
            if let Some(record) = next.as_ref().and_then(|key| self.records.get(key))
                && catalog.iter().any(|(asset, _, _)| *asset == record.asset)
            {
                controller.open_document(project, record.asset);
            }
        }
        if self.preview_image.as_ref().is_some_and(|key| {
            self.records.get(key).is_none_or(|record| {
                !matches!(record.surface, Surface::Preview(_))
                    || controller.image_document_is_pinned(record.asset)
            })
        }) {
            self.preview_image = None;
        }
        let active = controller.active_document().and_then(|(asset, kind)| {
            catalog
                .iter()
                .any(|(id, _, _)| *id == asset)
                .then_some((asset, kind))
        });
        let active_key = active.map(|(asset, _)| format!("{project}/{asset}"));
        let changed_active = self.active != active_key;
        if let Some((asset, kind)) = active {
            let key = active_key.as_ref().unwrap();
            if !self.records.contains_key(key) {
                let (content, surface): (WidgetRef, Surface) = match kind {
                    EditorKind::Asset
                    | EditorKind::Effect
                    | EditorKind::Material
                    | EditorKind::RenderRecipe => {
                        let (content, document) =
                            asset_preview::document::PreviewDocument::create(kind)
                                .expect("registered resource preview");
                        (content, Surface::Preview(Box::new(document)))
                    }
                    EditorKind::Model => {
                        let (root, model) =
                            asset_preview::model_document::ModelDocument::new_for_workbench();
                        let view = PreviewDocument::Model(Box::new(model));
                        (root, Surface::Preview(Box::new(view)))
                    }
                    EditorKind::Scene | EditorKind::Prefab => {
                        let (root, mut document) = SceneDocumentView::new_with_theme(&ui.theme());
                        document.preview.set_display_quality(self.scene_quality);
                        (root, Surface::Scene(Box::new(document)))
                    }
                    EditorKind::Ui => {
                        let (content, document) =
                            crate::ui_editor_document::UiEditorDocument::new_with_theme(
                                &ui.theme(),
                                ui.runtime().scene().font_atlas(),
                                ui.runtime().scene().image_atlas(),
                            );
                        (content, Surface::Ui(Box::new(document)))
                    }
                    EditorKind::Blueprint => {
                        let (content, document) =
                            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                                &ui.theme(),
                            );
                        (
                            crate::blueprint_navigation_view::BlueprintNavigationView::wrap(
                                content,
                            ),
                            Surface::Blueprint(Box::new(document)),
                        )
                    }
                };
                #[cfg(feature = "pathtrace")]
                let mut surface = surface;
                let (content, spatial) = if matches!(
                    kind,
                    EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                ) {
                    let (root, spatial) = crate::spatial_author_document::SpatialAuthorView::wrap(
                        content,
                        &ui.theme(),
                    );
                    (root, Some(spatial))
                } else {
                    (content, None)
                };
                let root = content.id();
                let title = catalog
                    .iter()
                    .find(|(id, _, _)| *id == asset)
                    .map(|(_, name, _)| name.clone())
                    .unwrap_or_else(|| asset.to_string());
                let icon = match kind {
                    EditorKind::Ui => cell_icons::builtin::resources::UI_SCENE,
                    EditorKind::Blueprint => cell_icons::builtin::resources::BLUEPRINT_SCENE,
                    EditorKind::Asset => cell_icons::builtin::resources::PROJECT_IDENTITY_THUMBNAIL,
                    EditorKind::Material => cell_icons::builtin::resources::MATERIAL,
                    EditorKind::Model => cell_icons::builtin::resources::MODEL,
                    EditorKind::Scene => cell_icons::builtin::resources::SCENE_3D,
                    EditorKind::Prefab => cell_icons::builtin::resources::PREFAB,
                    EditorKind::Effect => cell_icons::builtin::resources::PARTICLE_SYSTEM,
                    EditorKind::RenderRecipe => {
                        cell_icons::builtin::resources::MESH_BOX
                    }
                };
                let inserted = ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        let grid = widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap();
                        let state = grid.snapshot();
                        let group = state
                            .active_group
                            .or_else(|| state.groups.first().map(|g| g.key.clone()))
                            .unwrap_or_else(|| "main".into());
                        if grid.group_count() == 0 {
                            grid.add_group(&group);
                        }
                        grid.add_view(
                            &group,
                            WorkbenchView::new(key, title.clone(), content)
                                .with_icon(icon)
                                .closable(true),
                        )
                    })
                    .unwrap_or(false);
                if inserted {
                    #[cfg(feature = "pathtrace")]
                    if let (Some(wake), Surface::Preview(document)) =
                        (&self.recipe_trace_waker, &mut surface)
                    {
                        document.set_trace_host_waker(wake.clone());
                    }
                    self.records.insert(
                        key.clone(),
                        Record {
                            document_view: controller
                                .document_close_handle(asset, kind)
                                .ok()
                                .flatten(),
                            asset,
                            kind,
                            root,
                            title,
                            surface,
                            spatial,
                            blueprint_metadata_context: None,
                            blueprint_metadata_definition: None,
                            ui_observation: None,
                        },
                    );
                }
            }
        }
        if let Some((asset, EditorKind::Asset | EditorKind::Model | EditorKind::Effect)) = active
            && !controller.image_document_is_pinned(asset)
            && let Some(key) = active_key
                .as_ref()
                .filter(|key| self.records.contains_key(*key))
        {
            if changed_active
                && let Some(previous) = self.preview_image.take().filter(|previous| previous != key)
            {
                // Insert the new view first, preserving an otherwise empty split group.
                // Dropping both the record and real widget also releases its raster Arcs.
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap()
                            .close_view(&previous);
                    });
                if let Some(record) = self.records.remove(&previous) {
                    controller.close_document(record.asset);
                }
            }
            self.preview_image = Some(key.clone());
        }
        // Only an actual domain activation changes Grid focus; synchronization must not undo dragging.
        self.active = active_key.clone();
        let preview_image = self.preview_image.clone();
        let theme = ui.runtime().scene().theme();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                if changed_active
                    && let Some(key) = &active_key
                    && let Some(group) = grid
                        .snapshot()
                        .groups
                        .iter()
                        .find(|g| g.view_order.contains(key))
                {
                    grid.set_active_view(&group.key, key);
                }
                grid.visit_all_children_mut(&mut |child| {
                    if let Some(tabs) = child.as_any_mut().downcast_mut::<TabView>() {
                        let mut style =
                            eui_components::WorkbenchViewGridStyle::from_theme(&theme).tabs;
                        style.tab_max_width = Some(200.);
                        style.tab_min_width = 100.;
                        if *tabs.style() != style {
                            tabs.set_style(style);
                        }
                        for page in tabs.pages_mut() {
                            if let Some((_, title, _)) = catalog.iter().find(|(id, _, _)| {
                                page.key() == Some(format!("{project}/{id}").as_str())
                            }) {
                                let title = if page.key() == preview_image.as_deref() {
                                    format!("{title} · 预览")
                                } else {
                                    title.clone()
                                };
                                if page.title() != title {
                                    page.set_title(title);
                                }
                            }
                        }
                    }
                });
            });
        let writable = controller.project_write_access_for_presentation();
        let busy = controller.has_pending_operation();
        if !active.is_some_and(|(_, kind)| kind == EditorKind::Material) {
            controller.clear_material_preview();
        }
        let binding_read = self
            .effect_bindings
            .as_ref()
            .is_some_and(|d| d.is_open() && d.wants_preview_read());
        if !binding_read
            && !active.is_some_and(|(_, kind)| {
                matches!(
                    kind,
                    EditorKind::Model | EditorKind::Effect | EditorKind::Prefab
                )
            })
        {
            controller.clear_model_preview();
        }
        for (key, record) in &mut self.records {
            let logic_active = record.spatial.as_ref().is_some_and(|s| {
                s.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic
            });
            if logic_active && Some(key) == active_key.as_ref() {
                controller.request_owned_blueprint_graph();
            }
            if let Some((_, title, _)) = catalog.iter().find(|(id, _, _)| *id == record.asset) {
                record.title.clone_from(title);
            }
            match &mut record.surface {
                Surface::Preview(document) => document.sync(
                    ui,
                    controller,
                    record.asset,
                    Some(key) == active_key.as_ref() && !logic_active,
                ),
                Surface::Scene(document) => {
                    let active = Some(key) == active_key.as_ref() && !logic_active;
                    document.sync(
                        ui,
                        SceneViewFrame {
                            active,
                            current: controller.scene_snapshot().filter(|snapshot| {
                                active
                                    && snapshot.project == project
                                    && snapshot.scene_asset == record.asset
                            }),
                            selected: controller.scene_selected_entity(),
                            busy: controller.has_pending_author_operation(),
                            writable: controller.scene_write_access(),
                            preview_blocked,
                            has_error: controller.scene_error().is_some(),
                        },
                    );
                }
                Surface::Ui(document) => {
                    #[cfg(feature = "allocation-diagnostics")]
                    let _preview_phase = crate::allocation_diagnostics::stage(
                        crate::allocation_diagnostics::PREVIEW_DOCUMENT_SYNC,
                    );
                    let views = document.views.clone();
                    views.set_read_only(!writable || Some(key) != active_key.as_ref());
                    views.set_busy(busy);
                    if Some(key) == active_key.as_ref() {
                        if let Some(snapshot) = controller
                            .ui_snapshot()
                            .filter(|s| s.project == project && s.asset == record.asset)
                        {
                            let font_receipt = controller.ui_font_receipt().filter(|receipt| {
                                receipt.project == project
                                    && receipt.asset == record.asset
                                    && snapshot.project_revision == receipt.project_revision
                            });
                            #[cfg(feature = "memory-authoring-test")]
                            let property_patched = controller
                                .ui_embedded_content_receipt()
                                .is_some_and(|receipt| {
                                    document.sync_embedded_content_receipt(receipt)
                                })
                                || controller
                                    .ui_property_receipt()
                                    .is_some_and(|receipt| document.sync_property_receipt(receipt));
                            #[cfg(not(feature = "memory-authoring-test"))]
                            let property_patched = false;
                            if !property_patched {
                                #[cfg(feature = "memory-authoring-test")]
                                let cursor = snapshot.edit_cursor;
                                #[cfg(not(feature = "memory-authoring-test"))]
                                let cursor = None;
                                document.sync_author_with_cursor(
                                    snapshot.document.as_ref(),
                                    snapshot.document_revision,
                                    font_receipt,
                                    cursor,
                                );
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            if snapshot.document.is_some() {
                                document.observe_layout_revision(snapshot.document_revision);
                            }
                            record.ui_observation = observations.iter().copied().find(|trace| {
                                trace.domain == crate::authoring_diagnostics::Domain::Ui
                                    && trace.project == project
                                    && trace.asset == record.asset
                                    && trace.ready(controller)
                            });
                            views.set_selections(
                                controller.ui_selected_node(),
                                controller.ui_selected_nodes().to_vec(),
                            );
                        }
                        views.set_error(controller.ui_error().map(str::to_owned));
                    }
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                    let logic_active = Some(key) == active_key.as_ref()
                        && views.surface()
                            == ui_editor_frontend::author_view::UiAuthorSurface::Logic;
                    if logic_active {
                        let current = controller.blueprint_graph_target();
                        let graph = controller
                            .ui_snapshot()
                            .and_then(|snapshot| snapshot.document.as_ref())
                            .and_then(|layout| {
                                layout
                                    .attachment
                                    .as_ref()
                                    .and_then(|a| a.inline_definition())
                            })
                            .and_then(|definition_data| {
                                if let Some(blueprint_editor::GraphTarget::Definition {
                                    definition,
                                    graph,
                                }) = current
                                    && definition == definition_data.id
                                    && definition_data.graphs.iter().any(|entry| entry.id == graph)
                                {
                                    current
                                } else {
                                    definition_data
                                        .main_event_graph
                                        .and_then(|id| {
                                            definition_data
                                                .graphs
                                                .iter()
                                                .find(|entry| entry.id == id)
                                        })
                                        .or_else(|| {
                                            definition_data.graphs.iter().find(|entry| {
                                                !entry.data.nodes.is_empty()
                                                    || !entry.data.connections.is_empty()
                                            })
                                        })
                                        .or_else(|| definition_data.graphs.first())
                                        .map(|entry| blueprint_editor::GraphTarget::Definition {
                                            definition: definition_data.id,
                                            graph: entry.id,
                                        })
                                }
                            });
                        if let Some(graph) = graph {
                            controller.select_blueprint_graph_target(graph);
                        }
                    }
                    let logic = &document.logic.views;
                    logic.set_applied_receipt(controller.blueprint_applied_receipt());
                    let presentation = if logic_active {
                        controller.blueprint_presentation_state()
                    } else {
                        BlueprintPresentationState::Invalid
                    };
                    if presentation.is_suspended() {
                        logic.set_selections(
                            &controller.blueprint_selected_nodes(),
                            controller.blueprint_selected_node(),
                        );
                    }
                    logic.set_presentation_state(
                        presentation,
                        !writable || !logic_active,
                        controller.blueprint_author_admission_pending(),
                    );
                    if matches!(presentation, BlueprintPresentationState::Invalid) {
                        record.blueprint_metadata_context = None;
                    }
                    if let Some(snapshot) = controller.blueprint_snapshot().filter(|snapshot| {
                        logic_active
                            && presentation.context().is_some()
                            && snapshot.project == project
                            && snapshot.asset == record.asset
                    }) {
                        let context = crate::blueprint_actions::BlueprintEditContext {
                            project: snapshot.project,
                            asset: snapshot.asset,
                            graph: snapshot.graph,
                            project_revision: snapshot.project_revision,
                            document_revision: snapshot.document_revision,
                        };
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(receipt) = controller.blueprint_geometry_receipt() {
                            logic.apply_author_geometry_receipt(receipt, &snapshot.document);
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(receipt) = controller.blueprint_content_receipt() {
                            logic.apply_author_content_receipt(receipt, &snapshot.document);
                        }
                        logic.sync_author_snapshot(
                            snapshot.document.clone(),
                            context,
                            controller.blueprint_selected_node(),
                            controller.blueprint_status(),
                        );
                        #[cfg(feature = "memory-authoring-test")]
                        logic
                            .bind_author_root_source(controller.blueprint_projection_root_source());
                        if record.blueprint_metadata_context != Some(context)
                            || !same_metadata_definition(
                                &record.blueprint_metadata_definition,
                                &snapshot.author_definition,
                            )
                        {
                            let _metadata_observations: Vec<_> = observations.iter().filter(|trace| trace.asset == record.asset && trace.ready(controller))
                                .map(|trace| trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiInspectorMetadataValidate)).collect();
                            match logic.set_author_metadata_source(
                                context,
                                snapshot.author_definition.clone(),
                                blueprint::builtin_operation_specs(),
                                snapshot.library_bindings.clone(),
                            ) {
                                Ok(true) => {
                                    record.blueprint_metadata_context = Some(context);
                                    record.blueprint_metadata_definition =
                                        snapshot.author_definition.as_ref().map(Arc::downgrade);
                                }
                                Ok(false) => {}
                                Err(error) => log::warn!("UI 逻辑属性上下文拒绝: {error}"),
                            }
                        }
                        logic.set_selections(
                            &controller.blueprint_selected_nodes(),
                            controller.blueprint_selected_node(),
                        );
                    } else if logic_active
                        && controller
                            .ui_snapshot()
                            .and_then(|snapshot| snapshot.document.as_ref())
                            .is_none_or(|layout| {
                                layout
                                    .attachment
                                    .as_ref()
                                    .and_then(|a| a.inline_definition())
                                    .is_none_or(|definition| definition.graphs.is_empty())
                            })
                    {
                        let shared = controller
                            .ui_snapshot()
                            .and_then(|s| s.document.as_ref())
                            .and_then(|d| d.attachment.as_ref())
                            .is_some_and(|a| {
                                matches!(a.source, blueprint_editor::BehaviorSource::Shared { .. })
                            });
                        let message = if shared {
                            "此界面使用共享蓝图；在蓝图声明与实例中编辑绑定，或打开共享库当前版本。"
                        } else {
                            "此界面尚无行为图。请在布局属性中创建事件处理逻辑。"
                        };
                        logic.sync(None, None, message.into());
                    }
                    logic.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                Surface::Blueprint(document) => {
                    let views = &document.views;
                    views.set_applied_receipt(controller.blueprint_applied_receipt());
                    let writable = controller.scene_write_access();
                    let active = Some(key) == active_key.as_ref();
                    let presentation = if active {
                        controller.blueprint_presentation_state()
                    } else {
                        BlueprintPresentationState::Invalid
                    };
                    if matches!(presentation, BlueprintPresentationState::Invalid) {
                        record.blueprint_metadata_context = None;
                    }
                    if presentation.is_suspended() {
                        views.set_selections(
                            &controller.blueprint_selected_nodes(),
                            controller.blueprint_selected_node(),
                        );
                    }
                    views.set_presentation_state(
                        presentation,
                        !writable || !active,
                        controller.blueprint_author_admission_pending(),
                    );
                    if let Some(snapshot) = controller.blueprint_snapshot().filter(|s| {
                        active
                            && presentation.context().is_some()
                            && s.project == project
                            && s.asset == record.asset
                    }) {
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(receipt) = controller.blueprint_geometry_receipt() {
                            views.apply_author_geometry_receipt(receipt, &snapshot.document);
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(receipt) = controller.blueprint_content_receipt() {
                            views.apply_author_content_receipt(receipt, &snapshot.document);
                        }
                        views.sync_author_snapshot(
                            snapshot.document.clone(),
                            crate::blueprint_actions::BlueprintEditContext {
                                graph: snapshot.graph,
                                project: snapshot.project,
                                asset: snapshot.asset,
                                project_revision: snapshot.project_revision,
                                document_revision: snapshot.document_revision,
                            },
                            controller.blueprint_selected_node(),
                            controller.blueprint_status(),
                        );
                        let context = crate::blueprint_actions::BlueprintEditContext {
                            graph: snapshot.graph,
                            project: snapshot.project,
                            asset: snapshot.asset,
                            project_revision: snapshot.project_revision,
                            document_revision: snapshot.document_revision,
                        };
                        #[cfg(feature = "memory-authoring-test")]
                        views
                            .bind_author_root_source(controller.blueprint_projection_root_source());
                        if record.blueprint_metadata_context != Some(context)
                            || !same_metadata_definition(
                                &record.blueprint_metadata_definition,
                                &snapshot.author_definition,
                            )
                        {
                            let _metadata_observations: Vec<_> = observations.iter().filter(|trace| trace.asset == record.asset && trace.ready(controller))
                                .map(|trace| trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiInspectorMetadataValidate)).collect();
                            match views.set_author_metadata_source(
                                context,
                                snapshot.author_definition.clone(),
                                blueprint::builtin_operation_specs(),
                                snapshot.library_bindings.clone(),
                            ) {
                                Ok(true) => {
                                    record.blueprint_metadata_context = Some(context);
                                    record.blueprint_metadata_definition =
                                        snapshot.author_definition.as_ref().map(Arc::downgrade);
                                }
                                Ok(false) => {}
                                Err(error) => log::warn!("蓝图属性上下文拒绝: {error}"),
                            }
                        }
                        views.set_selections(
                            &controller.blueprint_selected_nodes(),
                            controller.blueprint_selected_node(),
                        );
                    }
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
            }
            if let Some(spatial) = &mut record.spatial {
                let active = logic_active && Some(key) == active_key.as_ref();
                let presentation = if active {
                    controller.blueprint_presentation_state()
                } else {
                    BlueprintPresentationState::Invalid
                };
                // set_edit_context(None) below retires the view's declaration
                // lease. Retire the Host's installation marker at the same
                // boundary so the same author revision is reinstalled on return.

                let snapshot = controller.blueprint_snapshot().filter(|s| {
                    active
                        && presentation.context().is_some()
                        && s.project == project
                        && s.asset == record.asset
                });
                if !presentation.is_suspended() {
                    spatial.sync_local_choices(
                        ui,
                        snapshot.and_then(|_| controller.blueprint_edit_context()),
                        snapshot
                            .into_iter()
                            .flat_map(|s| s.spatial_local_choices.iter())
                            .map(|c| (c.label.clone(), c.reference.clone())),
                        writable && !busy && active,
                        record.kind == EditorKind::Effect,
                        if active && record.kind == EditorKind::Effect && snapshot.is_none() {
                            Some(if controller.blueprint_author_admission_pending() {
                                "正在打开蓝图…"
                            } else if !writable {
                                "只读 · 无可用图"
                            } else {
                                "点击蓝图重试"
                            })
                        } else {
                            None
                        },
                    );
                }
                let Some(logic) = &spatial.logic else {
                    continue;
                };
                let views = &logic.views;
                views.set_applied_receipt(controller.blueprint_applied_receipt());
                if matches!(presentation, BlueprintPresentationState::Invalid) {
                    record.blueprint_metadata_context = None;
                }
                if presentation.is_suspended() {
                    views.set_selections(
                        &controller.blueprint_selected_nodes(),
                        controller.blueprint_selected_node(),
                    );
                }
                views.set_presentation_state(
                    presentation,
                    !writable || !active,
                    controller.blueprint_author_admission_pending(),
                );
                if let Some(snapshot) = controller.blueprint_snapshot().filter(|s| {
                    active
                        && presentation.context().is_some()
                        && s.project == project
                        && s.asset == record.asset
                }) {
                    let context = crate::blueprint_actions::BlueprintEditContext {
                        project,
                        asset: record.asset,
                        graph: snapshot.graph,
                        project_revision: snapshot.project_revision,
                        document_revision: snapshot.document_revision,
                    };
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(receipt) = controller.blueprint_geometry_receipt() {
                        views.apply_author_geometry_receipt(receipt, &snapshot.document);
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(receipt) = controller.blueprint_content_receipt() {
                        views.apply_author_content_receipt(receipt, &snapshot.document);
                    }
                    views.sync_author_snapshot(
                        snapshot.document.clone(),
                        context,
                        controller.blueprint_selected_node(),
                        controller.blueprint_status(),
                    );
                    #[cfg(feature = "memory-authoring-test")]
                    views.bind_author_root_source(controller.blueprint_projection_root_source());
                    if record.blueprint_metadata_context != Some(context)
                        || !same_metadata_definition(
                            &record.blueprint_metadata_definition,
                            &snapshot.author_definition,
                        )
                    {
                        let _metadata_observations: Vec<_> = observations.iter().filter(|trace| trace.asset == record.asset && trace.ready(controller))
                            .map(|trace| trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiInspectorMetadataValidate)).collect();
                        // Definitions and object categories share this exact
                        // authorized owner read/receipt. Rendering's independent
                        // Scene resource snapshot may still be on an older author.
                        let library_bindings = snapshot.library_bindings.clone();
                        let bindings_ready = library_bindings.is_some();
                        if matches!(
                            views.set_author_metadata_source(
                                context,
                                snapshot.author_definition.clone(),
                                blueprint::builtin_operation_specs(),
                                library_bindings,
                            ),
                            Ok(true)
                        ) && bindings_ready
                        {
                            record.blueprint_metadata_context = Some(context);
                            record.blueprint_metadata_definition =
                                snapshot.author_definition.as_ref().map(Arc::downgrade);
                        }
                        // An unavailable owner projection must not become a ready
                        // metadata lease or borrow categories from a stale preview.
                    }
                    views.set_selections(
                        &controller.blueprint_selected_nodes(),
                        controller.blueprint_selected_node(),
                    );
                } else if active {
                    record.blueprint_metadata_context = None;
                    views.sync(
                        None,
                        None,
                        if active {
                            controller.blueprint_status()
                        } else {
                            "切到逻辑表面编辑所属资源蓝图".into()
                        },
                    );
                }
                views.invalidate_changed_views(ui.runtime_mut().scene_mut());
            }
        }
        self.sync_scene_playback_widgets(ui);
        self.sync_scene_display_widgets(ui);
    }

}
