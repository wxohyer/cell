//! Real document views in the shared Workbench grid. ProjectSession owns all edits.
use eui::WidgetSurface;
use crate::{
    blueprint_actions::BlueprintPresentationState,
    blueprint_surface::BlueprintViews,
    editor_registry::EditorKind,
    project_controller::{ProjectController, ProjectControllerOutcome},
    ui_author_view::UiAuthorViews,
};
use asset_preview::{document::PreviewDocument, model_controls::ControlTab};
use cell_3d::document::SceneEntityId;
use cell_3d::projection::ProjectedEntityId;
use cell_graphics::paint_image::ExternalImageId;
use db::{AssetId, ProjectId};
use eui::{
    DeclarativeUi, TabView, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget,
    WidgetId, WidgetRef,
};
use eui_components::{ImageViewportAction, ViewportIntent, WorkbenchView, WorkbenchViewGrid};
use math::Vec2;
#[cfg(test)]
use scene_editor_frontend::scene_display;
use scene_editor_frontend::scene_document_view::{SceneDocumentView, SceneViewFrame};
#[cfg(test)]
use scene_editor_frontend::scene_preview::ScenePreview;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor_frontend::author_view::UiAuthorSurface;

#[cfg(test)]
#[path = "editor_document_clock_tests.rs"]
mod clock_tests;

#[cfg(test)]
type SceneHighlightState = (Option<SceneEntityId>, Option<(Vec2, math::Rect)>);

struct Record {
    document_view: Option<cell_project::ProjectDocumentBaseline>,
    asset: AssetId,
    kind: EditorKind,
    root: WidgetId,
    title: String,
    surface: Surface,
    spatial: Option<crate::spatial_author_document::SpatialAuthorView>,
    blueprint_metadata_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    blueprint_metadata_definition: Option<std::sync::Weak<blueprint_editor::BlueprintDefinition>>,
    /// Only stamped after the existing UI document installation actually returns.
    ui_observation: Option<crate::authoring_diagnostics::Trace>,
}
fn same_metadata_definition(
    old: &Option<std::sync::Weak<blueprint_editor::BlueprintDefinition>>,
    new: &Option<Arc<blueprint_editor::BlueprintDefinition>>,
) -> bool {
    match (old, new) {
        (Some(old), Some(new)) => std::sync::Weak::ptr_eq(old, &Arc::downgrade(new)),
        (None, None) => true,
        _ => false,
    }
}
pub use scene_editor_frontend::scene_document_view::SceneCanvasIds;

enum Surface {
    Preview(Box<asset_preview::document::PreviewDocument>),
    Scene(Box<SceneDocumentView>),
    Ui(Box<crate::ui_editor_document::UiEditorDocument>),
    Blueprint(Box<blueprint_editor_frontend::document::BlueprintDocument>),
}
impl Surface {
    fn scene(&self) -> Option<&SceneDocumentView> {
        match self {
            Self::Scene(document) => Some(document),
            _ => None,
        }
    }

    fn scene_mut(&mut self) -> Option<&mut SceneDocumentView> {
        match self {
            Self::Scene(document) => Some(document),
            _ => None,
        }
    }
}
impl Record {
    fn spatial_logic_active(&self) -> bool {
        self.spatial.as_ref().is_some_and(|view| {
            view.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic
        })
    }
}

/// 只影响可见编辑视图的帧调度，作者数据与运行实例保持独立。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RealtimeRendering {
    pub ui: bool,
    pub scene: bool,
}

impl RealtimeRendering {
    pub fn enabled(self) -> bool {
        self.ui || self.scene
    }
}

pub struct EditorDocuments {
    /// The real editor grid; retained name avoids changing unrelated application IDs.
    pub tabs: WidgetId,
    project: Option<ProjectId>,
    active: Option<String>,
    /// One disposable image tab. Pinning is owned by the controller's document view session.
    preview_image: Option<String>,
    records: BTreeMap<String, Record>,
    closing: BTreeMap<String, cell_project::ProjectDocumentBaseline>,
    material_images: std::collections::BTreeSet<ExternalImageId>,
    scene_camera_inertia_active: bool,
    effect_bindings: Option<crate::effect_binding_dialog::EffectBindingDialog>,
    #[cfg(feature = "pathtrace")]
    recipe_trace_waker: Option<eui_winit::HostWaker>,
}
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
                mounted.push(spatial.logic.template_output_mut());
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
        ui.set_theme_with_mounted_outputs(theme, &mut mounted)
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
                        let (root, document) = SceneDocumentView::new_with_theme(&ui.theme());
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
                let (content, spatial) = if matches!(kind, EditorKind::Scene | EditorKind::Prefab) {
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
                    .unwrap()
                    .1
                    .clone();
                let icon = match kind {
                    EditorKind::Ui => cell_icons::builtin::resources::UI_SCENE,
                    EditorKind::Blueprint => cell_icons::builtin::resources::BLUEPRINT_SCENE,
                    EditorKind::Asset => cell_icons::builtin::resources::PROJECT_IDENTITY_THUMBNAIL,
                    EditorKind::Material => cell_icons::builtin::resources::MATERIAL,
                    EditorKind::Model => cell_icons::builtin::resources::MODEL,
                    EditorKind::Scene => cell_icons::builtin::resources::SCENE_3D,
                    EditorKind::Prefab => cell_icons::builtin::resources::PREFAB,
                    EditorKind::Effect | EditorKind::RenderRecipe => {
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
                    );
                }
                let views = &spatial.logic.views;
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
        let kind = match record.surface {
            Surface::Scene(_) => record.kind,
            Surface::Ui(_) => EditorKind::Ui,
            Surface::Blueprint(_) => EditorKind::Blueprint,
            Surface::Preview(_) if record.spatial.is_some() => EditorKind::Prefab,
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
        spatial
            .logic
            .views
            .cancel_input_drafts(ui.runtime_mut().scene_mut());
        if let Surface::Scene(document) = &mut record.surface {
            document.preview.interaction.cancel_unconfirmed_draft();
        }
        spatial.surface.set(surface);
        record.blueprint_metadata_context = None;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(record.root, |_| {});
        spatial
            .logic
            .views
            .invalidate_changed_views(ui.runtime_mut().scene_mut());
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
            return Some(spatial.logic.views.clone());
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
    ) -> Result<scene_editor_frontend::scene_camera::EditorViewSnapshot, String> {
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
        self.records
            .values()
            .try_fold(0u64, |sum, record| {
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
    fn sync_recipe_trace_peer_cpu_budget(&mut self) {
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

    pub fn live_fire_playing(&self) -> bool {
        self.records.values().any(|record| {
            matches!(&record.surface, Surface::Preview(document)
                if matches!(document.as_ref(), PreviewDocument::Effect(view) if view.live_fire_playing()))
        })
    }

    pub fn gpu_frame_presented(&mut self, foreground: bool) {
        for record in self.records.values_mut() {
            if let Surface::Preview(document) = &mut record.surface
                && let PreviewDocument::Effect(view) = document.as_mut()
            {
                view.gpu_frame_presented(foreground);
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
        let mut model_playback_changed = false;
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            if let Surface::Preview(document) = &mut record.surface {
                model_playback_changed |= matches!(document.as_ref(), PreviewDocument::Model(model)
                    if model.is_playing() && model.control_state().tab == ControlTab::Animation);
                document.tick(ui, dt);
            }
        }
        model_playback_changed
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
    ) -> bool {
        if let Some(dialog) = &mut self.effect_bindings
            && dialog.action(ui, controller, action)
        {
            return true;
        }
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
        if let Surface::Preview(document) = &mut record.surface {
            document.action(ui, controller, record.asset, action)
        } else {
            false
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

    fn visible_keys(&self, ui: &DeclarativeUi) -> Vec<String> {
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
    /// Layout-only input adapter: resolve a passive probe to its visible, unoccluded viewport.
    pub fn update_scene_hover(&mut self, ui: &DeclarativeUi, point: Option<Vec2>) {
        let visible = self.visible_keys(ui);
        for (key, record) in &mut self.records {
            let layout_active = !record.spatial_logic_active();
            let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() else {
                continue;
            };
            let probe = point
                .filter(|p| {
                    layout_active
                        && visible.contains(key)
                        && ui
                            .runtime()
                            .scene()
                            .overlay_manager()
                            .topmost_blocking(*p)
                            .is_none()
                })
                .and_then(|p| {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())?;
                    let contains = |r: math::Rect| {
                        p.x >= r.min.x && p.y >= r.min.y && p.x < r.max.x && p.y < r.max.y
                    };
                    let blocked = ui
                        .runtime()
                        .scene()
                        .with_widget(
                            record
                                .spatial
                                .as_ref()
                                .map_or(record.root, |s| s.layout_root),
                            |w| {
                                w.as_any()
                                    .downcast_ref::<eui_components::ViewportTools>()
                                    .is_none_or(|t| {
                                        t.tool_region_bounds().into_iter().any(contains)
                                    })
                            },
                        )
                        .unwrap_or(true);
                    (contains(bounds) && !blocked).then_some((p - bounds.min, bounds))
                });
            preview.hover_probe = probe;
        }
    }

    #[cfg(test)]
    pub(crate) fn scene_highlight_for_test(&self) -> Option<SceneHighlightState> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => {
                Some((document.preview.selected, document.preview.hover_probe))
            }
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_hovered_for_test(&self) -> Option<SceneEntityId> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => document.preview.hovered_for_test(),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_demand_for_test(&self) -> Option<cell_3d::display::ResourceDemand> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => document.snapshot.as_ref().map(|s| s.demand),
            _ => None,
        }
    }
    pub fn begin_scene_input(&mut self) {
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.begin_frame();
            }
        }
    }

    pub fn tick_scene_camera_inertia(&mut self, ui: &DeclarativeUi, delta_seconds: f32) {
        let mut active = false;
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() else {
                continue;
            };
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            if preview
                .orbit
                .tick_pan_inertia(size, delta_seconds)
                .unwrap_or(false)
            {
                active = true;
            }
        }
        self.scene_camera_inertia_active = active;
    }

    pub fn scene_camera_inertia_active(&self) -> bool {
        self.scene_camera_inertia_active
    }
    /// Retire hidden author input, keeping released submissions and their receipts.
    pub(crate) fn retire_unconfirmed_input_drafts(&mut self, ui: &mut DeclarativeUi) {
        if let Some(dialog) = self.effect_bindings.as_mut() {
            dialog.cancel_unconfirmed_draft(ui);
        }
        for record in self.records.values_mut() {
            if let Some(spatial) = record.spatial.as_ref() {
                spatial
                    .logic
                    .views
                    .cancel_input_drafts(ui.runtime_mut().scene_mut());
            }
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Effect(view) = document.as_mut()
            {
                view.cancel_unconfirmed_author_draft(ui);
            }
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.cancel_unconfirmed_draft();
                preview.orbit.cancel_pan_inertia();
            }
        }
        self.scene_camera_inertia_active = false;
    }

    pub fn cancel_scene_gestures(&mut self) {
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.cancel();
                preview.orbit.cancel_pan_inertia();
            }
        }
    }
    pub fn scene_interaction_active(&self) -> bool {
        self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
            matches!(record.surface.scene(), Some(SceneDocumentView { preview, .. }) if preview.interaction.has_active_gesture())
        })
    }
    pub fn set_scene_tool(&mut self, tool: crate::scene_gizmo::Tool) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.set_tool(tool);
        }
    }
    pub fn scene_gizmo_hint(&self) -> Option<String> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.hint()
        } else {
            None
        }
    }
    pub fn scene_draft(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.draft()
        } else {
            None
        }
    }
    pub fn scene_visual_transform(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.visual_transform()
        } else {
            None
        }
    }
    pub fn scene_visual_component(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::document::SceneComponentKind,
    )> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.visual_component_edit()
        } else {
            None
        }
    }
    pub fn scene_curve_control_point(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::parametric::CurvePointId,
    )> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.selected_curve_control_point()
        } else {
            None
        }
    }
    pub fn scene_curve_control_mode(&self) -> Option<cell_3d::document::SceneComponentId> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.curve_control_mode()
        } else {
            None
        }
    }
    pub fn set_scene_curve_control_mode(
        &mut self,
        component: cell_3d::document::SceneComponentId,
        enabled: bool,
    ) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview
                .interaction
                .set_curve_control_mode(component, enabled);
        }
    }
    pub fn escape_scene_curve_controls(&mut self) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.escape_curve_controls();
            preview.orbit.cancel_pan_inertia();
        }
    }
    pub fn select_scene_curve_control_point(
        &mut self,
        selected: Option<(
            cell_3d::document::SceneComponentId,
            cell_3d::parametric::CurvePointId,
        )>,
    ) {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return;
        };
        if let (Some(SceneDocumentView { preview, .. }), Some((component, point))) =
            (record.surface.scene_mut(), selected)
        {
            preview
                .interaction
                .select_curve_control_point(component, point);
        }
    }
    pub fn discard_submitted_edits(&mut self, preserve_blueprint_fields: bool) {
        let reject = |views: &blueprint_editor_frontend::blueprint_surface::BlueprintViews| {
            if preserve_blueprint_fields {
                views.reject_submitted_pointer_edits();
            } else {
                views.reject_submitted_move();
            }
        };
        for record in self.records.values_mut() {
            if let Some(spatial) = &record.spatial {
                reject(&spatial.logic.views);
            }

            match &mut record.surface {
                Surface::Scene(document) => document.preview.interaction.reject_submission(),
                Surface::Blueprint(document) => reject(&document.views),
                Surface::Ui(_) | Surface::Preview(_) => {}
            }
        }
    }
    pub fn validate_scene_gestures(
        &mut self,
        ui: &DeclarativeUi,
        controller: &ProjectController,
        blocked: bool,
    ) {
        let busy = controller.has_pending_author_operation();
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView {
                preview,
                ids,
                snapshot,
                ..
            }) = record.surface.scene_mut()
            {
                let current = controller.scene_snapshot().filter(|s| {
                    Some(s.project) == self.project
                        && s.scene_asset == record.asset
                        && controller.active_scene_asset() == Some(record.asset)
                });
                // Install the new render base before retiring its submitted override.
                // Otherwise input validation can clear the pose one frame before sync().
                if let Some(current) = current
                    && snapshot.as_ref().is_none_or(|old| {
                        old.project_revision != current.project_revision
                            || old.author_revision != current.author_revision
                            || old.demand != current.demand
                            || old.residency_generation != current.residency_generation
                    })
                {
                    preview.accept_snapshot(current);
                    *snapshot = Some(Arc::new(current.clone()));
                }
                let owner = if !blocked
                    && controller.scene_write_access()
                    && ((!busy && controller.scene_error().is_none())
                        || (busy && preview.interaction.has_submission()))
                {
                    current
                        .zip(controller.scene_selected_entity())
                        .map(|(s, e)| crate::scene_interaction::Lease::new(s, e))
                } else {
                    None
                };
                preview.interaction.configure_frame(owner, busy);
                preview.interaction.configure_readonly_curve_view(
                    current.filter(|_| !blocked && !controller.scene_write_access() && !busy),
                    controller.scene_selected_entity(),
                );
                let bounds = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.viewport, |w| w.bounds())
                    .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                preview.interaction.validate_layout(bounds);
                preview
                    .interaction
                    .validate_scale(ui.runtime().scene().scale_factor());
            }
        }
    }
    pub fn scene_gesture_action(
        &mut self,
        ui: &DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
        blocked: bool,
    ) -> Option<ProjectControllerOutcome> {
        self.validate_scene_gestures(ui, controller, blocked);
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut()
                && let Some(gesture) =
                    eui_components::ImageViewportGestureAction::from_ui(action, ids.viewport)
            {
                return Some(match preview.interaction.gesture(gesture) {
                    Ok(Some((lease, value))) if preview.interaction.owner == Some(lease) => {
                        let outcome = controller.scene_set_transform(value);
                        if outcome.error_code.is_some() || !controller.has_pending_operation() {
                            preview.interaction.reject_submission();
                        }
                        outcome
                    }
                    Ok(_) => {
                        if let Some((lease, component, kind)) =
                            preview.interaction.take_parameter_commit()
                        {
                            if preview.interaction.owner != Some(lease) {
                                preview.interaction.reject_submission();
                                return Some(crate::scene_ui::status(
                                    "参数手柄目标已变化，修改未提交",
                                ));
                            }
                            let request = if let Some(mesh) =
                                cell_3d::parametric::ParametricMesh::from_component(&kind)
                            {
                                scene_editor::SceneEditRequest::SetParametricMesh {
                                    component,
                                    mesh,
                                }
                            } else if let Some(curve) =
                                cell_3d::parametric::ParametricCurve::from_component(&kind)
                            {
                                scene_editor::SceneEditRequest::SetCurve { component, curve }
                            } else {
                                preview.interaction.reject_submission();
                                return Some(crate::scene_ui::status("此组件没有参数手柄"));
                            };
                            let outcome =
                                controller.scene_submit_edit(request, "修改几何参数", false);
                            if outcome.error_code.is_some() || !controller.has_pending_operation() {
                                preview.interaction.reject_submission();
                            }
                            outcome
                        } else {
                            ProjectControllerOutcome::default()
                        }
                    }
                    Err(error) => crate::scene_ui::status(error),
                });
            }
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn prepare_gizmo_for_test(&mut self, ui: &DeclarativeUi) -> Vec2 {
        let record = self.records.get_mut(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView {
            preview,
            ids,
            snapshot,
            ..
        }) = record.surface.scene_mut()
        else {
            panic!("Scene")
        };
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(ids.viewport, |w| w.bounds())
            .unwrap();
        let camera = preview.orbit.camera(bounds.size()).unwrap();
        preview
            .interaction
            .prepare(snapshot.as_ref(), camera, bounds, 1.)
            .unwrap();
        preview
            .interaction
            .test_axis_point()
            .expect("visible X handle")
    }
    #[cfg(test)]
    pub(crate) fn prepare_parameter_handle_for_test(
        &mut self,
        ui: &DeclarativeUi,
        handle: scene_editor_frontend::parametric_gizmo::ParameterHandle,
    ) -> Vec2 {
        self.prepare_gizmo_for_test(ui);
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene");
        };
        preview
            .interaction
            .test_parameter_handle_point(handle)
            .expect("visible parameter handle")
    }
    #[cfg(test)]
    pub(crate) fn prepare_gizmo_handle_for_test(
        &mut self,
        ui: &DeclarativeUi,
        handle: crate::scene_gizmo::Handle,
    ) -> Vec2 {
        self.prepare_gizmo_for_test(ui);
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene")
        };
        preview
            .interaction
            .test_handle_point(handle)
            .expect("visible requested handle")
    }
    #[cfg(test)]
    pub(crate) fn presented_gizmo_point_for_test(&self) -> Option<Vec2> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.test_axis_point()
        } else {
            None
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_camera_for_test(&self) -> render::three_d::OrbitCamera {
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene")
        };
        preview.orbit
    }

    pub fn camera_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<bool, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() {
                let navigation = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.navigation, |w| {
                        w.as_any()
                            .downcast_ref::<eui_components::ViewNavigation>()
                            .unwrap()
                            .action(action)
                    })
                    .flatten();
                if let Some(navigation) = navigation {
                    preview.interaction.cancel();
                    crate::scene_tools::navigate(&mut preview.orbit, navigation);
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(Ok(false));
                }
                if let Some(action) = ImageViewportAction::from_ui(action, ids.viewport) {
                    if preview.interaction.blocks_camera(action) {
                        return Some(Ok(false));
                    }
                    let size = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds().size())
                        .unwrap_or(Vec2::splat(1.));
                    let result = match action.intent() {
                        ViewportIntent::Orbit(delta) => {
                            preview.stop_camera_view();
                            preview.orbit.rotate(delta)
                        }
                        ViewportIntent::Pan(delta) => {
                            preview.stop_camera_view();
                            preview.orbit.pan_inertial(delta, size, 1. / 60.)
                        }
                        ViewportIntent::Zoom(delta) => {
                            preview.stop_camera_view();
                            preview.orbit.zoom(-delta.y)
                        }
                        _ => Ok(()),
                    };
                    if matches!(action.intent(), ViewportIntent::Pan(_)) {
                        self.scene_camera_inertia_active = preview.orbit.pan_inertia_active();
                    }
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(
                        result
                            .map(|_| matches!(action.intent(), ViewportIntent::Activate(_)))
                            .map_err(|e| e.to_string()),
                    );
                }
            }
        }
        None
    }

    /// Consume a viewport activation for read-only scene picking. The caller decides whether the
    /// returned author entity becomes selected; no Scene or Project command is issued here.
    pub fn pick_action(
        &mut self,
        ui: &DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<Option<SceneEntityId>, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            if record.spatial_logic_active() {
                continue;
            }
            let Some(SceneDocumentView {
                preview,
                snapshot,
                ids,
                ..
            }) = record.surface.scene_mut()
            else {
                continue;
            };
            let Some(point) = ImageViewportAction::from_ui(action, ids.viewport)
                .and_then(|action| action.activation_point())
            else {
                continue;
            };
            if preview
                .interaction
                .blocks_camera(ImageViewportAction::Activate(point))
            {
                return None;
            }
            let snapshot = snapshot.as_ref()?;
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |widget| widget.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            match preview.pick_helper(size, point) {
                Ok(Some(entity)) => return Some(Ok(Some(entity))),
                Err(error) => return Some(Err(error)),
                Ok(None) => {}
            }
            let result = match preview.pick(snapshot, size, point) {
                Ok(result) => result,
                Err(error) => return Some(Err(error)),
            };
            let Some(hit) = result.nearest() else {
                return Some(Ok(None));
            };
            let mut entity = hit.entity;
            loop {
                match entity {
                    ProjectedEntityId::Author(id) => return Some(Ok(Some(id))),
                    ProjectedEntityId::Prefab { .. } => {
                        let parent = snapshot
                            .projection
                            .entities
                            .iter()
                            .find(|candidate| candidate.id == entity)
                            .and_then(|candidate| candidate.parent)?;
                        entity = parent;
                    }
                }
            }
        }
        None
    }
    pub fn fit(&mut self) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.cancel();
            preview.fit_requested = true;
        }
    }
    /// Effect forms retain the original author baseline while open/edited. Keep ordinary
    /// autosave from advancing that baseline mid-interaction; recovery still runs normally.
    pub(crate) fn effect_author_interaction_active(&self) -> bool {
        self.effect_bindings.as_ref().is_some_and(|dialog| dialog.is_open())
            || self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
                matches!(&record.surface, Surface::Preview(document)
                    if matches!(document.as_ref(), asset_preview::document::PreviewDocument::Effect(view)
                        if view.has_unconfirmed_author_draft()))
            })
    }
    pub fn open_effect_bindings(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> Result<(), String> {
        self.effect_bindings
            .as_mut()
            .ok_or("特效弹窗尚未安装")?
            .open(ui, controller)
    }
    pub fn play_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.play_animation();
        Ok(())
    }
    pub fn scene_animation_playing(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .is_some_and(|record| !record.spatial_logic_active() && matches!(record.surface.scene(), Some(SceneDocumentView { preview, .. }) if preview.is_animation_playing()))
    }
    /// Advance the active Scene once per input frame, independently of GPU redraw count.
    pub fn tick_scene_animation(&mut self, delta_seconds: f32) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Ok(());
        };
        if record.spatial_logic_active() {
            return Ok(());
        }
        if let Some(SceneDocumentView {
            preview,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        {
            preview.update_animation(snapshot, f64::from(delta_seconds.max(0.)))?;
        }
        Ok(())
    }
    pub fn next_scene_animation(&mut self) -> Result<String, String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.next_animation_clip(snapshot)
    }
    pub fn sync_scene_playback_widgets(&mut self, ui: &mut DeclarativeUi) {
        let visible = self.visible_keys(ui);
        for (key, record) in &self.records {
            if self.active.as_ref() != Some(key) && !visible.contains(key) {
                continue;
            }
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene() {
                let (time, duration) = preview.playback_position();
                let value = if duration > 0. {
                    (time / duration) as f32
                } else {
                    0.
                };
                let value_changed = ui.runtime().scene().with_widget(ids.timeline, |w| {
                    let slider = w.as_any().downcast_ref::<eui::Slider>().unwrap();
                    (slider.value() - slider.normalize_value(value)).abs() > f32::EPSILON
                }) == Some(true);
                if value_changed {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.timeline, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Slider>()
                                .unwrap()
                                .set_value(value)
                        });
                }
                let text = format!(
                    "帧 {} · {time:.3}/{duration:.2}s{}",
                    (time * 60.).floor() as u64,
                    preview
                        .playback_warning()
                        .map(|s| format!(" · {s}"))
                        .unwrap_or_default()
                );
                let label_changed = ui.runtime().scene().with_widget(ids.time_label, |w| {
                    w.as_any().downcast_ref::<eui::Label>().unwrap().text() != text
                }) == Some(true);
                if label_changed {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.time_label, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Label>()
                                .unwrap()
                                .set_text(text)
                        });
                }
            }
        }
    }
    pub fn scene_playback_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<(), String>> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        if record.spatial_logic_active() {
            return None;
        }
        let Some(SceneDocumentView {
            preview,
            ids,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        else {
            return None;
        };
        let result = if action.source == ids.timeline
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::EditCancelled
            ) {
            let UiActionValue::Number(value) = action.value else {
                return None;
            };
            if !value.is_finite() {
                return Some(Err("时间必须为有限数".into()));
            }
            preview.ensure_first_animation(snapshot).and_then(|_| {
                let (_, duration) = preview.playback_position();
                preview.seek_animation(snapshot, value.clamp(0., 1.) * duration)
            })
        } else if action.source == ids.playback_loop && action.kind == UiActionKind::ValueChanged {
            let UiActionValue::Bool(value) = action.value else {
                return None;
            };
            preview.set_looping(snapshot, value)
        } else if action.source == ids.playback_speed
            && action.kind == UiActionKind::SelectionChanged
        {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            key.parse::<f64>()
                .map_err(|_| "无效播放速度".into())
                .and_then(|value| preview.set_speed(snapshot, value))
        } else {
            return None;
        };
        self.sync_scene_playback_widgets(ui);
        Some(result)
    }
    pub fn stop_scene_animation(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() else {
            return Err("当前文档不是Scene".into());
        };
        preview.stop_animation();
        Ok(())
    }
    pub fn step_scene_animation_back(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Some(SceneDocumentView {
            preview,
            snapshot: Some(snapshot),
            ..
        }) = record.surface.scene_mut()
        else {
            return Err("Scene尚未就绪".into());
        };
        preview.ensure_first_animation(snapshot)?;
        preview.step_frame(snapshot, false)
    }
    pub fn pause_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() else {
            return Err("当前文档不是 Scene".into());
        };
        preview.pause_animation();
        Ok(())
    }
    pub fn step_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Some(SceneDocumentView {
            preview, snapshot, ..
        }) = record.surface.scene_mut()
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.step_animation(snapshot)
    }
    /// Measure each visible toolbar against its own split width.
    pub fn reflow(&mut self, ui: &mut DeclarativeUi) -> bool {
        let mut changed = false;
        for key in self.visible_keys(ui) {
            let Some(record) = self.records.get(&key) else {
                continue;
            };
            if record.spatial_logic_active() {
                continue;
            }
            let Some(toolbar) = (match &record.surface {
                Surface::Scene(document) => Some(document.toolbar),
                Surface::Preview(document) => document.toolbar(),
                _ => None,
            }) else {
                continue;
            };
            let width = ui
                .runtime()
                .scene()
                .with_widget(record.root, |w| w.bounds().width())
                .unwrap_or(0.);
            let available = if matches!(&record.surface, Surface::Scene(_)) {
                // Leave room for the right-top view navigation region.
                width - 142.
            } else {
                width - 28.
            };
            let available = available.max(0.).clamp(0., 720.);
            let width_changed = ui.runtime().scene().with_widget(toolbar, |widget| {
                let toolbar = widget
                    .as_any()
                    .downcast_ref::<eui_components::EditToolbar>()
                    .unwrap();
                (toolbar.width() - available).abs() >= 0.5
            }) == Some(true);
            if width_changed {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(toolbar, |widget| {
                        changed |= widget
                            .as_any_mut()
                            .downcast_mut::<eui_components::EditToolbar>()
                            .unwrap()
                            .set_width(available);
                    });
            }
            if let Surface::Preview(document) = &record.surface {
                changed |= document.reflow(ui);
            }
            if let Some(SceneDocumentView { ids, .. }) = record.surface.scene() {
                let toolbar_height = ui
                    .runtime()
                    .scene()
                    // set_width changed packing, while bounds still describes the last frame.
                    .with_widget(toolbar, |w| w.preferred_size().y)
                    .unwrap_or(0.);
                let slot = crate::scene_tools::fixed_slot(
                    Vec2::new(44., 180.),
                    false,
                    (toolbar_height + 24.).max(64.),
                );
                let slot_changed = ui.runtime().scene().with_widget(ids.tools, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui_components::ViewportTools>()
                        .unwrap()
                        .tool_slot(ids.transform_tools)
                        != Some(&slot)
                }) == Some(true);
                if slot_changed {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.tools, |widget| {
                            changed |= widget
                                .as_any_mut()
                                .downcast_mut::<eui_components::ViewportTools>()
                                .unwrap()
                                .set_tool_slot(ids.transform_tools, slot)
                                .unwrap_or(false);
                        });
                }
            }
        }
        changed
    }

    pub fn release_unused_material_images(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        let live_images: std::collections::BTreeSet<_> = self
            .records
            .iter()
            .filter(|(key, _)| Some(*key) == self.active.as_ref())
            .filter_map(|(_, record)| {
                if let Surface::Preview(document) = &record.surface {
                    document.image()
                } else {
                    None
                }
            })
            .collect();
        for image in self.material_images.difference(&live_images) {
            frame.images.unregister(*image);
        }
        self.material_images = live_images;
    }

    pub fn encode_gpu(
        &mut self,
        ui: &DeclarativeUi,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        self.release_unused_material_images(frame);
        #[cfg(feature = "pathtrace")]
        self.retire_recipe_trace_receipts();
        let mut encoded = false;
        for key in self.visible_keys(ui) {
            if let Some(record) = self.records.get_mut(&key) {
                if record.spatial_logic_active() {
                    encoded |= record
                        .spatial
                        .as_ref()
                        .unwrap()
                        .logic
                        .views
                        .encode_grid(ui.runtime().scene(), frame)?;
                    continue;
                }
                if let Surface::Preview(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Ui(document) = &record.surface
                    && document.views.surface()
                        == ui_editor_frontend::author_view::UiAuthorSurface::Logic
                {
                    encoded |= document
                        .logic
                        .views
                        .encode_grid(ui.runtime().scene(), frame)?;
                }
                if let Surface::Blueprint(document) = &record.surface {
                    encoded |= document.views.encode_grid(ui.runtime().scene(), frame)?;
                }
                if let Some(SceneDocumentView {
                    image,
                    preview,
                    snapshot,
                    ids,
                    ..
                }) = record.surface.scene_mut()
                {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())
                        .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                    if bounds.width() > 0.
                        && bounds.height() > 0.
                        && preview.encode(frame, *image, bounds, snapshot.as_ref())?
                    {
                        log::trace!(target: "cell_editor_realtime", "scene viewport encoded asset={}", record.asset);
                        encoded = true;
                    }
                }
            }
        }
        Ok(encoded)
    }

    /// Runtime tabs carry no author record. Restore the actual surviving Grid owner
    /// through the same Controller activation path used by normal tab selection.
    pub(crate) fn restore_author_after_runtime(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let project = controller.current_project_id()?;
        let next = ui
            .runtime()
            .scene()
            .with_widget(self.tabs, |widget| {
                let grid = widget.as_any().downcast_ref::<WorkbenchViewGrid>()?;
                grid.active_view_key().map(str::to_owned)
            })
            .flatten()?;
        let record = self.records.get(&next)?;
        if controller.has_pending_operation() {
            // Stop must not replace an in-flight author's view lease. Restore its
            // existing tab until the definite result is consumed.
            let current = self.active.clone()?;
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |widget| {
                    let grid = widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap();
                    if let Some(group) = grid
                        .snapshot()
                        .groups
                        .iter()
                        .find(|group| group.view_order.contains(&current))
                    {
                        grid.set_active_view(&group.key, &current);
                    }
                });
            return None;
        }
        Some(controller.open_document(project, record.asset))
    }

    pub fn is_navigation_action(&self, ui: &DeclarativeUi, action: &UiAction) -> bool {
        if action.source == self.tabs {
            return true;
        }
        ui.runtime()
            .scene()
            .with_widget(self.tabs, |widget| {
                let mut navigation = false;
                widget.visit_all_children(&mut |child| {
                    navigation |= child.id() == action.source && child.as_any().is::<TabView>();
                });
                navigation
            })
            .unwrap_or(false)
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
    ) -> Option<ProjectControllerOutcome> {
        let project = self
            .project
            .filter(|p| Some(*p) == controller.current_project_id())?;
        if let Some((context, name, target)) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.spatial.as_ref())
            .and_then(|spatial| spatial.local_reference_action(ui, action))
        {
            return Some(controller.create_spatial_local_reference(context, name, target));
        }
        if let Some((context, operation, partial_transform)) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.spatial.as_ref())
            .and_then(|spatial| spatial.host_preset_action(ui, action))
        {
            use cell_id::IdGeneratorExt;
            let mut arguments = std::collections::BTreeMap::from([(
                "behavior.operation".parse().unwrap(),
                cell_semantics::SemanticValue::Text(operation.into()),
            )]);
            if let Some((component, target)) = partial_transform {
                arguments.insert(
                    "behavior.transform_component".parse().unwrap(),
                    cell_semantics::SemanticValue::Text(component.into()),
                );
                arguments.insert(
                    "behavior.target".parse().unwrap(),
                    cell_semantics::SemanticValue::Reference(Box::new(target)),
                );
            }
            return Some(controller.apply_behavior_author_request(
                context,
                cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::graph_semantic_ref(
                        context.asset.into_raw(),
                        context.graph,
                    ),
                    operation: "behavior.host_node_create".parse().unwrap(),
                    arguments,
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
                "添加基础组件操作",
            ));
        }
        let moved = action.source == self.tabs && action.kind == UiActionKind::Moved;
        let key = if moved {
            ui.runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    let state = w
                        .as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .unwrap()
                        .snapshot();
                    state
                        .groups
                        .iter()
                        .find(|g| Some(&g.key) == state.active_group.as_ref())
                        .and_then(|g| g.active_view.clone())
                })
                .flatten()?
        } else {
            if !matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::CloseRequested
            ) {
                return None;
            }
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            let valid = ui
                .runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    if action.source == self.tabs {
                        return action.kind == UiActionKind::SelectionChanged
                            && w.as_any()
                                .downcast_ref::<WorkbenchViewGrid>()
                                .is_some_and(|grid| grid.active_view_key() == Some(key.as_str()));
                    }
                    let mut valid = false;
                    w.visit_all_children(&mut |child| {
                        if child.id() == action.source
                            && let Some(tabs) = child.as_any().downcast_ref::<TabView>()
                        {
                            valid = tabs.pages().iter().any(|p| p.key() == Some(key.as_str()));
                        }
                    });
                    valid
                })
                .unwrap_or(false);
            if !valid {
                return None;
            }
            key.clone()
        };
        let asset = self.records.get(&key)?.asset;
        if controller.has_pending_operation() {
            if let Some(active) = &self.active {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        let grid = widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap();
                        if let Some(group) = grid
                            .snapshot()
                            .groups
                            .iter()
                            .find(|g| g.view_order.contains(active))
                        {
                            grid.set_active_view(&group.key, active);
                        }
                    });
            }
            return Some(ProjectControllerOutcome {
                status: "文档操作进行中，请稍候".into(),
                ..Default::default()
            });
        }
        if action.kind != UiActionKind::CloseRequested {
            return Some(controller.open_document(project, asset));
        }
        let Some(record) = self.records.get(&key) else {
            return None;
        };
        match record.document_view.map_or_else(
            || controller.document_close_handle(asset, record.kind),
            |view| Ok(Some(view)),
        ) {
            Ok(Some(baseline)) => match controller.release_document_view(baseline, true) {
                Ok(()) => {
                    self.closing.remove(&key);
                }
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    self.closing.insert(key, baseline);
                    return Some(ProjectControllerOutcome {
                        status: "正在同步最后一笔编辑，同步后关闭文档".into(),
                        ..Default::default()
                    });
                }
                Err(error) => {
                    controller.report_document_close_error(error);
                    return Some(ProjectControllerOutcome {
                        status: "文档关闭失败，已保留编辑视图".into(),
                        ..Default::default()
                    });
                }
            },
            Ok(None) => {}
            Err(error) => {
                controller.report_document_close_error(error);
                return Some(ProjectControllerOutcome {
                    status: "无法确认要关闭的文档".into(),
                    ..Default::default()
                });
            }
        }
        Some(self.finish_tab_close(ui, controller, project, asset, key))
    }

    fn finish_tab_close(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        project: db::ProjectId,
        asset: AssetId,
        key: String,
    ) -> ProjectControllerOutcome {
        let mut next = None;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |w| {
                let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                grid.close_view(&key);
                let state = grid.snapshot();
                next = state
                    .groups
                    .iter()
                    .find(|g| Some(&g.key) == state.active_group.as_ref())
                    .and_then(|g| g.active_view.clone())
                    .or_else(|| state.groups.iter().find_map(|g| g.active_view.clone()));
            });
        let document_closed = self.records.remove(&key).is_some_and(|mut record| {
            if let Surface::Scene(document) = &mut record.surface {
                document.cancel_view_interaction();
            }
            true
        });
        if self.preview_image.as_ref() == Some(&key) {
            self.preview_image = None;
        }
        let was_active = controller
            .active_document()
            .is_some_and(|(id, _)| id == asset);
        if document_closed {
            // Every open document owns one set of CPU/GPU resource references. Closing an
            // inactive tab must release those references too; activation never does.
            controller.close_document(asset);
        }
        if was_active {
            self.active = None;
            if let Some(record) = next.as_ref().and_then(|key| self.records.get(key)) {
                return controller.open_document(project, record.asset);
            }
        }
        ProjectControllerOutcome {
            status: "已关闭文档视图；修改保留在项目中".into(),
            ..Default::default()
        }
    }
}

fn sync_navigation(ui: &mut DeclarativeUi, id: WidgetId, orbit: &render::three_d::OrbitCamera) {
    ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui_components::ViewNavigation>()
            .unwrap()
            .set_model(crate::scene_tools::navigation_model(orbit));
    });
}

#[cfg(test)]
#[test]
fn scene_viewport_scroll_zooms_in_the_reversed_direction() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    let mut ui = DeclarativeUi::new_with_theme(
        "<Frame><Label text=\"Scene\"/></Frame>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (root, document) = SceneDocumentView::new_with_theme(&ui.theme());
    let viewport = document.ids.viewport;
    let root_id = root.id();
    let mut grid = WorkbenchViewGrid::new();
    grid.add_group("main");
    grid.add_view("main", WorkbenchView::new("scene", "Scene", root));
    let mut documents = EditorDocuments::new(grid.id());
    documents.active = Some("scene".into());
    documents.records.insert(
        "scene".into(),
        Record {
            document_view: None,
            asset: SystemIdGenerator.generate(),
            kind: EditorKind::Scene,
            root: root_id,
            title: "Scene".into(),
            surface: Surface::Scene(Box::new(document)),
            spatial: None,
            blueprint_metadata_context: None,
            blueprint_metadata_definition: None,
            ui_observation: None,
        },
    );
    let scene = ui.runtime_mut().scene_mut();
    let host = scene.root().id();
    scene
        .with_widget_mut(host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::FrameContainer>()
                .unwrap()
                .set_content(Box::new(grid));
        })
        .unwrap();
    scene.update(Vec2::new(1200., 800.), eui::UiInput::default());

    for (dy, zooms_in) in [(40., false), (-40., true)] {
        let before = documents.scene_camera_for_test().distance();
        let wheel = ImageViewportAction::Wheel(Vec2::new(0., dy)).to_ui(viewport);
        documents.camera_action(&mut ui, &wheel).unwrap().unwrap();
        let after = documents.scene_camera_for_test().distance();
        assert_ne!(after, before);
        assert_eq!(after < before, zooms_in);
    }
}
