//! One retained declarative section per author component instance.
use crate::inspector_material::*;
use crate::inspector_parameters::{ParameterControls, ParameterIntent};
use crate::inspector_parametric::ParametricControls;
use cell_3d::document::{SceneComponentId, SceneComponentKind, SceneEntityId};
use db::{AssetId, ProjectId};
use editor_ui_shared::{
    ParsedTemplate,
    field_rows::{FieldRowKey, KeyedFieldRows},
};
use eui::{BuildOutput, DeclarativeError, DeclarativeUi, IconRef, UiAction, WidgetId};
use scene_editor::SceneResourceSnapshot;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("scene", "component-inspector", 1,
        include_str!("../ui/inspector_component.eui.xml"), include_str!("../ui/inspector.eui.css"))
        .expect("valid component Inspector template");
}
type Target = (ProjectId, AssetId, SceneEntityId, SceneComponentId);
type Key = FieldRowKey<Target>;
struct ComponentView {
    collapse: WidgetId,
    summary: WidgetId,
    summary_visible: WidgetId,
    material_visible: WidgetId,
    material: MaterialEditState,
    ids: MaterialWidgetIds,
    bindings: MaterialBindingRows,
    supports_material: bool,
    summary_version: Option<(cell_project::ProjectRevision, u64, u64)>,
    parameters: ParameterControls,
    parametric: ParametricControls,
    parameter_version: Option<(cell_project::ProjectRevision, u64)>,
    parameter_kind: SceneComponentKind,
    parameter_frame: Option<(cell_project::ProjectRevision, u64, SceneComponentKind)>,
}
#[derive(Clone, Debug)]
pub struct ParameterAction {
    pub version: (ProjectId, AssetId, cell_project::ProjectRevision, u64),
    pub entity: SceneEntityId,
    pub component: SceneComponentId,
    pub kind: SceneComponentKind,
    pub intent: ParameterIntent,
}
pub struct ComponentInspectors {
    container: WidgetId,
    rows: KeyedFieldRows<Target>,
    views: BTreeMap<Key, ComponentView>,
    order: Vec<Key>,
}
impl ComponentInspectors {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let container =
            output
                .id("scene-component-rows")
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "SceneInspector".into(),
                    message: "missing component mount".into(),
                })?;
        Ok(Self {
            container,
            rows: KeyedFieldRows::new_stretched(container),
            views: BTreeMap::new(),
            order: Vec::new(),
        })
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs = self.rows.outputs_mut();
        for view in self.views.values_mut() {
            outputs.extend(view.bindings.outputs_mut());
        }
        outputs
    }
    fn primary(&self) -> Option<&ComponentView> {
        self.order
            .iter()
            .filter_map(|key| self.views.get(key))
            .find(|view| view.supports_material)
    }
    pub fn control_id(&self, component: Option<SceneComponentId>, name: &str) -> Option<WidgetId> {
        let view = match component {
            Some(component) => self
                .order
                .iter()
                .find(|key| key.targets[0].3 == component)
                .and_then(|key| self.views.get(key)),
            None => self.primary(),
        }?;
        match name {
            "scene-component-group" => Some(view.collapse),
            "scene-component-summary" => Some(view.summary),
            "scene-material-tabs" => Some(view.ids.tabs),
            "scene-material-slot" => Some(view.ids.slot),
            "scene-material-enable" => Some(view.ids.enable),
            "scene-material-state" => Some(view.ids.state),
            "scene-material-select" => view.bindings.control_ids().map(|ids| ids.0),
            "scene-material-pin" => view.bindings.control_ids().map(|ids| ids.1),
            _ => view
                .parameters
                .control_id(name)
                .or_else(|| view.parametric.control_id(name)),
        }
    }
    pub fn sync_parametric_preview(
        &mut self,
        ui: &mut DeclarativeUi,
        component: SceneComponentId,
        kind: &SceneComponentKind,
    ) {
        if let Some(view) = self
            .order
            .iter()
            .find(|key| key.targets[0].3 == component)
            .and_then(|key| self.views.get_mut(key))
        {
            view.parametric.sync_preview(ui, kind);
        }
    }
    pub fn set_curve_control_mode(&mut self, component: SceneComponentId, enabled: bool) {
        for (key, view) in &mut self.views {
            if enabled || key.targets[0].3 == component {
                view.parametric
                    .set_curve_control_mode(enabled && key.targets[0].3 == component);
            }
        }
    }
    pub fn select_curve_control_point(
        &mut self,
        component: SceneComponentId,
        point: cell_3d::parametric::CurvePointId,
    ) {
        if let Some(view) = self
            .order
            .iter()
            .find(|key| key.targets[0].3 == component)
            .and_then(|key| self.views.get_mut(key))
        {
            view.parametric.select_point(point);
        }
    }
    pub fn selected_curve_control_point(
        &self,
    ) -> Option<(SceneComponentId, cell_3d::parametric::CurvePointId)> {
        self.order.iter().find_map(|key| {
            self.views.get(key).and_then(|view| {
                view.parametric
                    .selected_point()
                    .map(|point| (key.targets[0].3, point))
            })
        })
    }
    pub fn label_ids(&self) -> Option<(WidgetId, WidgetId)> {
        self.primary()?.bindings.label_ids()
    }
    pub fn pin_status_id(&self) -> Option<WidgetId> {
        self.primary()?.bindings.pin_status_id()
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        snapshot: Option<&SceneResourceSnapshot>,
        selected: Option<SceneEntityId>,
        context: Option<&MaterialContext>,
        status: MaterialTextStatus<'_>,
        pointer_down: bool,
        upgrade_available: bool,
    ) -> Result<(), DeclarativeError> {
        let components = snapshot
            .zip(selected)
            .and_then(|(snapshot, entity)| {
                snapshot.scene.entities.get(&entity).map(|owner| {
                    owner
                        .components
                        .iter()
                        .filter_map(|id| snapshot.scene.components.get(id))
                        .filter(|component| {
                            !matches!(component.kind, SceneComponentKind::Transform(_))
                        })
                        .map(|component| {
                            (
                                FieldRowKey::new(
                                    self.container,
                                    [(
                                        snapshot.project,
                                        snapshot.scene_asset,
                                        entity,
                                        component.id,
                                    )],
                                    "component",
                                    "component-v1",
                                ),
                                component,
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        let desired = components
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        let desired_keys = desired.iter().cloned().collect::<BTreeSet<_>>();
        let focus_handoff = self
            .order
            .iter()
            .filter(|key| !desired_keys.contains(*key))
            .find_map(|key| {
                let view = self.views.get(key)?;
                let focused = ui.runtime().scene().focused_widget()?;
                (view
                    .bindings
                    .control_ids()
                    .is_some_and(|ids| ids.0 == focused))
                .then_some((key.targets[0].0, key.targets[0].1))
            });
        let theme = ui.theme();
        self.rows
            .reconcile(ui.runtime_mut().scene_mut(), &desired, |_| {
                TEMPLATE.with(|template| {
                    template.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)
                })
            })?;
        self.views.retain(|key, _| desired_keys.contains(key));
        self.order = desired;
        for (key, component) in components {
            if !self.views.contains_key(&key) {
                let output = self.rows.row(&key).unwrap().output();
                self.views.insert(
                    key.clone(),
                    ComponentView {
                        collapse: output.id("scene-component-group").unwrap(),
                        summary: output.id("scene-component-summary").unwrap(),
                        summary_visible: output.id("scene-component-summary-visible").unwrap(),
                        material_visible: output.id("scene-component-material").unwrap(),
                        ids: MaterialWidgetIds::new(output)?,
                        bindings: MaterialBindingRows::new(output)?,
                        material: MaterialEditState::default(),
                        supports_material: crate::inspector_parametric::supports_surface(
                            &component.kind,
                        ) || matches!(
                            component.kind,
                            SceneComponentKind::MeshRenderer { .. }
                                | SceneComponentKind::PrefabInstance { .. }
                        ),
                        summary_version: None,
                        parameters: ParameterControls::new(output)?,
                        parametric: ParametricControls::new(output)?,
                        parameter_version: None,
                        parameter_kind: component.kind.clone(),
                        parameter_frame: None,
                    },
                );
            }
            let view = self.views.get_mut(&key).unwrap();
            view.supports_material = crate::inspector_parametric::supports_surface(&component.kind)
                || matches!(
                    component.kind,
                    SceneComponentKind::MeshRenderer { .. }
                        | SceneComponentKind::PrefabInstance { .. }
                );
            let name = crate::inspector::component_name(&component.kind);
            let icon = crate::inspector_parametric::component_icon(&component.kind)
                .map(IconRef::from_static)
                .or_else(|| match component.kind {
                    SceneComponentKind::PointLight(_) => {
                        Some(IconRef::from_static("cell/resources/light-point"))
                    }
                    SceneComponentKind::DirectionalLight(_) => {
                        Some(IconRef::from_static("cell/resources/light-sun"))
                    }
                    SceneComponentKind::SpotLight(_) => {
                        Some(IconRef::from_static("cell/resources/light-spot"))
                    }
                    SceneComponentKind::AreaLight(_) => {
                        Some(IconRef::from_static("cell/resources/light-area"))
                    }
                    SceneComponentKind::Camera { .. } => {
                        Some(IconRef::from_static("cell/resources/camera"))
                    }
                    _ => None,
                });
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view.collapse, |widget| {
                    let collapse = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
                    if collapse.item("component").unwrap().label() != name {
                        collapse.item_mut("component").unwrap().set_label(name);
                    }
                    if collapse.item("component").unwrap().icon_ref() != icon.as_ref() {
                        collapse.item_mut("component").unwrap().set_icon_ref(icon);
                    }
                });
            let snapshot = snapshot.unwrap();
            let summary_version = (
                snapshot.project_revision,
                snapshot.author_revision,
                snapshot.residency_generation,
            );
            if view.summary_version != Some(summary_version) {
                let summary = crate::inspector::component_summary(snapshot, component);
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(view.summary, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Typography>()
                            .unwrap()
                            .set_text(summary);
                    });
                view.summary_version = Some(summary_version);
            }
            view.parameter_version = Some((snapshot.project_revision, snapshot.author_revision));
            view.parameter_kind = component.kind.clone();
            let editable = crate::inspector_parametric::is_parametric(&component.kind)
                || matches!(
                    component.kind,
                    SceneComponentKind::PointLight(_)
                        | SceneComponentKind::DirectionalLight(_)
                        | SceneComponentKind::SpotLight(_)
                        | SceneComponentKind::AreaLight(_)
                        | SceneComponentKind::Camera { .. }
                );
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view.summary_visible, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(if editable {
                            eui::WidgetVisibility::Collapsed
                        } else {
                            eui::WidgetVisibility::Visible
                        });
                });
            view.parameters.sync(
                ui,
                &component.kind,
                status.writable && !status.preview_blocked && !status.author_pending,
                snapshot.scene.main_camera == Some(component.id),
                pointer_down || status.author_pending,
            );
            view.parametric.sync(
                ui,
                &component.kind,
                status.writable && !status.preview_blocked && !status.author_pending,
                pointer_down || status.author_pending,
            );
            view.parametric
                .sync_projection_statistics(ui, &component.kind, &snapshot.projection);
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(view.material_visible, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(if view.supports_material {
                            eui::WidgetVisibility::Visible
                        } else {
                            eui::WidgetVisibility::Collapsed
                        });
                });
            let scoped = context
                .filter(|_| view.supports_material)
                .map(|base| view.material.component_context(base, component.id));
            let changed = view.material.accept_context(scoped, pointer_down);
            let presented = view.material.presented();
            let text = MaterialTextSummary::from_presentation(
                presented,
                MaterialTextStatus {
                    preview_blocked: status.preview_blocked,
                    author_pending: status.author_pending,
                    has_snapshot: status.has_snapshot,
                    writable: status.writable,
                    entity: status.entity,
                    failure: status.failure,
                },
            );
            view.bindings.sync(ui, presented, changed, &text)?;
            sync_widgets(ui, view.ids, presented, changed, upgrade_available, text);
        }
        if focus_handoff.is_some_and(|owner| {
            self.order
                .first()
                .is_some_and(|key| (key.targets[0].0, key.targets[0].1) == owner)
        }) && let Some(id) = self.control_id(None, "scene-material-select")
        {
            ui.runtime_mut().scene_mut().request_focus(id);
        }
        Ok(())
    }
    pub fn action(
        &mut self,
        action: &UiAction,
        gate: MaterialActionGate,
    ) -> Option<MaterialDecision> {
        self.views.values_mut().find_map(|view| {
            view.material.action(
                action,
                view.ids.action_ids(view.bindings.control_ids()),
                gate,
            )
        })
    }
    pub fn parameter_action(&mut self, action: &UiAction) -> Option<ParameterAction> {
        self.order.iter().find_map(|key| {
            let view = self.views.get_mut(key)?;
            let intent = view.parameters.action(action).or_else(|| {
                if let Some(enabled) = view.parametric.edit_controls_action(action) {
                    Some(ParameterIntent::EditCurveControls(enabled))
                } else if let Some(point) = view.parametric.point_selection(action) {
                    Some(ParameterIntent::SelectCurveControlPoint(point))
                } else if view.parametric.is_make_editable(action) {
                    Some(ParameterIntent::MakeCurveEditable)
                } else {
                    view.parametric.action(action).map(|intent| match intent {
                        crate::inspector_parametric::ParametricIntent::Toggle(
                            crate::inspector_parametric::GeometryToggle::Closed,
                            closed,
                        ) => ParameterIntent::SetCurveClosed(closed),
                        _ => ParameterIntent::Parametric(intent),
                    })
                }
            })?;
            let (revision, author_revision, kind) = view.parameter_frame.as_ref()?;
            let (project, asset, entity, component) = key.targets[0];
            Some(ParameterAction {
                version: (project, asset, *revision, *author_revision),
                entity,
                component,
                kind: kind.clone(),
                intent,
            })
        })
    }
    pub fn begin_frame(
        &mut self,
        previously_down: bool,
        down: bool,
        released: bool,
        pressed: bool,
        cancelled: bool,
    ) {
        for view in self.views.values_mut() {
            view.parametric.begin_frame();
            view.parameter_frame = view
                .parameter_version
                .map(|(revision, author)| (revision, author, view.parameter_kind.clone()));
            view.material
                .begin_frame(previously_down, down, released, pressed, cancelled);
        }
    }
    pub fn block_preview(&mut self, down: bool) {
        for view in self.views.values_mut() {
            view.material.block_preview(down);
        }
    }
    pub fn cancel_for_execution(&mut self) {
        for view in self.views.values_mut() {
            view.material.cancel_for_execution();
        }
    }
    pub fn cancel_parameter_edits(&self, ui: &mut DeclarativeUi) {
        for view in self.views.values() {
            view.parameters.cancel_author_drafts(ui);
            view.parametric.cancel_author_drafts(ui);
        }
    }
    pub fn has_unconfirmed_parameter_edit(&self, scene: &eui::UiScene) -> bool {
        self.views.values().any(|view| {
            view.parameters.has_unconfirmed_author_draft(scene)
                || view.parametric.has_unconfirmed_author_draft(scene)
        })
    }
}

#[cfg(test)]
#[path = "inspector_components_tests.rs"]
mod tests;
