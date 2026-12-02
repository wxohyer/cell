//! 每个作者组件实例对应一个保留式声明属性组。
use crate::inspector_camera_controller::ControllerControls;
use crate::inspector_material::*;
use crate::inspector_parameters::{ParameterControls, ParameterIntent};
use crate::inspector_parametric::ParametricControls;
use crate::inspector_ui_surface::{SurfaceControls, SurfaceSourceOption};
use cell_3d::document::{SceneComponentId, SceneComponentKind, SceneEntityId};
use db::{AssetId, ProjectId};
use editor_ui_shared::{ParsedTemplate, TemplateInstance, inspector::RowKey};
use eui::{BuildOutput, DeclarativeError, DeclarativeUi, IconRef, UiAction, WidgetId};
use eui_components::inspector::{InspectorPanel, InspectorRow, register_row_factory};
use scene_editor::SceneResourceSnapshot;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("scene", "component-inspector", 1,
        include_str!("../ui/inspector_component.eui.xml"), include_str!("../ui/inspector.eui.css"))
        .expect("valid component Inspector template");
}
type Target = (ProjectId, AssetId, SceneEntityId, SceneComponentId);
type Key = RowKey<Target>;

pub(crate) fn component_inspector_factories() -> Result<eui::WidgetFactoryRegistry, DeclarativeError>
{
    let mut factories = eui::WidgetFactoryRegistry::new();
    register_row_factory(&mut factories)?;
    Ok(factories)
}
/// 一个实际组件的保留展示，持有折叠组、能力、专用控件与概况缓存。
struct ComponentView {
    collapse: WidgetId,
    remove: WidgetId,
    controller: ControllerControls,
    audio: crate::inspector_audio::AudioControls,
    ui_surface: SurfaceControls,
    can_remove: bool,
    frame_can_remove: bool,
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
    controls: Option<ComponentControlsState>,
    controls_deferred: bool,
    material_text: Option<(bool, MaterialTextSummary)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ComponentControlsState {
    writable: bool,
    controller_editable: bool,
    controller_replaceable: bool,
    audio_editable: bool,
    audio_preview: bool,
    audio_options_generation: u64,
    main_listener: bool,
    can_set_main_listener: bool,
    main_camera: bool,
    can_set_main_camera: bool,
}
#[derive(Clone, Debug)]
/// 冻结作者版本、实体、组件及候选配置的参数意图，供 Host 做最终授权与命令提交。
pub struct ParameterAction {
    pub version: (ProjectId, AssetId, cell_project::ProjectRevision, u64),
    pub entity: SceneEntityId,
    pub component: SceneComponentId,
    pub kind: SceneComponentKind,
    pub intent: ParameterIntent,
}
/// 组件组同步所需的授权快照、当前选择、材质上下文和作者可用状态。
pub struct ComponentInspectorFrame<'a> {
    pub snapshot: Option<&'a SceneResourceSnapshot>,
    pub selected: Option<SceneEntityId>,
    pub context: Option<&'a MaterialContext>,
    pub status: MaterialTextStatus<'a>,
    pub pointer_down: bool,
    pub author_ready: bool,
}
/// 按完整组件目标协调动态属性组，保留控件身份与事件能力，不拥有作者正文。
pub struct ComponentInspectors {
    container: WidgetId,
    rows: InspectorPanel<Key, TemplateInstance>,
    views: BTreeMap<Key, ComponentView>,
    order: Vec<Key>,
    add: Option<WidgetId>,
    capability_version: Option<(ProjectId, AssetId, cell_project::ProjectRevision, u64)>,
    capabilities: Option<cell_semantics::SemanticSnapshot>,
    audio_options: Vec<crate::inspector_audio::AudioClipOption>,
    audio_options_generation: u64,
    management_actions: BTreeMap<String, ParameterAction>,
    surface_sources: Vec<SurfaceSourceOption>,
    surface_sources_generation: u64,
    management_frame: BTreeMap<String, ParameterAction>,
    management_signature: Option<(
        ProjectId,
        AssetId,
        cell_project::ProjectRevision,
        u64,
        SceneEntityId,
        bool,
    )>,
    management_generation: u64,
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
            rows: InspectorPanel::new(container),
            views: BTreeMap::new(),
            order: Vec::new(),
            add: output.id("scene-component-add"),
            capability_version: None,
            capabilities: None,
            audio_options: Vec::new(),
            audio_options_generation: 0,
            surface_sources: Vec::new(),
            surface_sources_generation: 0,
            management_actions: BTreeMap::new(),
            management_frame: BTreeMap::new(),
            management_signature: None,
            management_generation: 0,
        })
    }
    pub fn set_audio_options(&mut self, options: Vec<crate::inspector_audio::AudioClipOption>) {
        if self.audio_options != options {
            self.audio_options = options;
            self.audio_options_generation = self.audio_options_generation.wrapping_add(1);
        }
    }
    pub fn set_surface_sources(&mut self, sources: Vec<SurfaceSourceOption>) {
        if self.surface_sources != sources {
            self.surface_sources = sources;
            self.surface_sources_generation = self.surface_sources_generation.wrapping_add(1);
        }
    }
    fn sync_capabilities(&mut self, snapshot: Option<&SceneResourceSnapshot>) {
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        if version == self.capability_version {
            return;
        }
        self.capability_version = version;
        self.capabilities = snapshot.and_then(|snapshot| {
            let is_prefab = snapshot
                .provenance
                .as_ref()
                .is_some_and(|proof| proof.root_domain == "cell.prefab");
            let mut capabilities = scene_editor::SceneProjectAdapter::new()
                .current_authoring_snapshot(
                    snapshot.project,
                    snapshot.scene_asset,
                    &snapshot.scene,
                    snapshot.author_revision,
                    is_prefab,
                )
                .ok()?;
            // 可丢弃菜单投影只保留精确目标及正式能力；
            // 作者正文的展示始终以资源快照为依据。
            capabilities
                .nodes
                .retain(|node| node.reference.kind.as_str().starts_with("scene."));
            for node in &mut capabilities.nodes {
                node.properties.clear();
                node.relations.clear();
            }
            Some(capabilities)
        });
    }
    fn sync_management(
        &mut self,
        ui: &mut DeclarativeUi,
        snapshot: Option<&SceneResourceSnapshot>,
        selected: Option<SceneEntityId>,
        writable: bool,
    ) {
        let signature = snapshot.zip(selected).map(|(s, e)| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
                e,
                writable,
            )
        });
        if self.management_signature == signature {
            return;
        }
        self.management_signature = signature;
        self.management_generation = self.management_generation.wrapping_add(1);
        self.management_actions.clear();
        let mut entries = Vec::new();
        let mut add_label = "添加组件";
        if let Some((snapshot, entity)) = snapshot.zip(selected)
            && let Some(owner) = snapshot.scene.entities.get(&entity)
            && let Some(anchor) = owner
                .components
                .iter()
                .filter_map(|id| snapshot.scene.component(*id))
                .find(|c| matches!(c.kind, SceneComponentKind::Transform(_)))
        {
            let capability = self.capabilities.as_ref().and_then(|caps| {
                caps.nodes.iter().find(|node| {
                    node.reference == scene_editor::entity_ref(snapshot.scene_asset, entity)
                })
            });
            let allows = |name: &str| {
                capability.is_some_and(|node| {
                    node.affordances
                        .iter()
                        .any(|action| action.operation.as_str() == name)
                })
            };
            let mut choices = Vec::new();
            if allows("scene.camera_add") {
                choices.push((
                    "camera",
                    "相机 Camera",
                    "cell/resources/camera",
                    ParameterIntent::AddCamera,
                ));
            }
            if allows("scene.camera_controller_add") {
                add_label = "添加控制器";
                for kind in cell_3d::camera_controller::CameraControllerKind::ALL {
                    choices.push((
                        crate::inspector_camera_controller::key(kind),
                        crate::inspector_camera_controller::name(kind),
                        crate::inspector_camera_controller::icon(kind),
                        ParameterIntent::AddCameraController(kind),
                    ));
                }
            }
            if allows("scene.audio_source_add") {
                add_label = "添加组件";
                choices.push((
                    "audio-source",
                    "声音源 AudioSource",
                    "cell/resources/audio",
                    ParameterIntent::AddAudioSource,
                ));
            }
            if allows("scene.ui_surface_add") {
                add_label = "添加组件";
                choices.push((
                    "ui-surface",
                    "UI 表面",
                    "cell/resources/ui-scene",
                    ParameterIntent::AddUiSurface,
                ));
            }
            if allows("scene.audio_listener_add") {
                add_label = "添加组件";
                choices.push((
                    "audio-listener",
                    "声音监听器 AudioListener",
                    "cell/resources/audio",
                    ParameterIntent::AddAudioListener,
                ));
            }
            for (key, label, icon, intent) in choices {
                let key = format!("{}:{key}", self.management_generation);
                let item = eui::NavigationMenuItem::new(&key, label)
                    .with_icon_ref(IconRef::from_static(icon));
                entries.push(eui::MenuEntry::Item(item));
                if writable {
                    self.management_actions.insert(
                        key,
                        ParameterAction {
                            version: (
                                snapshot.project,
                                snapshot.scene_asset,
                                snapshot.project_revision,
                                snapshot.author_revision,
                            ),
                            entity,
                            component: anchor.id,
                            kind: anchor.kind.clone(),
                            intent,
                        },
                    );
                }
            }
        }
        if let Some(id) = self.add {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
                    dropdown.set_open(false);
                    dropdown.set_label(add_label);
                    dropdown.menu_mut().clear();
                    for entry in entries {
                        dropdown
                            .push(entry)
                            .expect("unique registered component choice");
                    }
                    dropdown.set_disabled(self.management_actions.is_empty());
                });
        }
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs: Vec<_> = self
            .rows
            .rows_mut()
            .map(TemplateInstance::output_mut)
            .collect();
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
        if name == "scene-component-add" {
            return self.add;
        }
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
            "scene-component-remove" => Some(view.remove),
            "scene-component-summary" => Some(view.summary),
            "scene-material-tabs" => Some(view.ids.tabs),
            "scene-material-slot" => Some(view.ids.slot),
            "scene-material-state" => Some(view.ids.state),
            "scene-material-select" => view.bindings.control_ids().map(|ids| ids.0),
            "scene-material-pin" => view.bindings.control_ids().map(|ids| ids.1),
            _ => view
                .parameters
                .control_id(name)
                .or_else(|| view.parametric.control_id(name))
                .or_else(|| view.controller.control_id(name))
                .or_else(|| view.audio.control_id(name))
                .or_else(|| view.ui_surface.control_id(name)),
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
            view.controls = None;
            view.parametric.sync_preview(ui, kind);
        }
    }
    pub fn set_curve_control_mode(&mut self, component: SceneComponentId, enabled: bool) {
        for (key, view) in &mut self.views {
            if enabled || key.targets[0].3 == component {
                let enabled = enabled && key.targets[0].3 == component;
                if view.parametric.curve_control_mode() != enabled {
                    view.controls = None;
                }
                view.parametric.set_curve_control_mode(enabled);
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
            if view.parametric.selected_point() != Some(point) {
                view.controls = None;
            }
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
        frame: ComponentInspectorFrame<'_>,
    ) -> Result<(), DeclarativeError> {
        let ComponentInspectorFrame {
            snapshot,
            selected,
            context,
            status,
            pointer_down,
            author_ready,
        } = frame;
        self.sync_capabilities(snapshot);
        self.sync_management(
            ui,
            snapshot,
            selected,
            author_ready && status.writable && !status.preview_blocked && !status.author_pending,
        );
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
                                RowKey::new(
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
                let mut template = TEMPLATE.with(|template| {
                    template.instantiate(&component_inspector_factories()?, &theme)
                })?;
                Ok(InspectorRow::new(
                    template.take_root(),
                    Vec::new(),
                    template,
                ))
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
                        remove: output.id("scene-component-remove").unwrap(),
                        controller: ControllerControls::new(output)?,
                        audio: crate::inspector_audio::AudioControls::new(output)?,
                        ui_surface: SurfaceControls::new(output)?,
                        can_remove: false,
                        frame_can_remove: false,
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
                        controls: None,
                        controls_deferred: false,
                        material_text: None,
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
            let icon =
                cell_3d::camera_controller::CameraControllerConfig::from_component(&component.kind)
                    .map(|config| {
                        IconRef::from_static(crate::inspector_camera_controller::icon(
                            config.kind(),
                        ))
                    })
                    .or_else(|| {
                        crate::inspector_parametric::component_icon(&component.kind)
                            .map(IconRef::from_static)
                            .or_else(|| match component.kind {
                                SceneComponentKind::AudioSource(_)
                                | SceneComponentKind::AudioListener(_) => {
                                    Some(IconRef::from_static("cell/resources/audio"))
                                }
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
                            })
                    });
            let header_changed = ui.runtime().scene().with_widget(view.collapse, |widget| {
                let item = widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("component")
                    .unwrap();
                item.label() != name || item.icon_ref() != icon.as_ref()
            }) == Some(true);
            if header_changed {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(view.collapse, |widget| {
                        let collapse = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
                        let item = collapse.item_mut("component").unwrap();
                        item.set_label(name);
                        item.set_icon_ref(icon);
                    });
            }
            let snapshot = snapshot.unwrap();
            let summary_version = (
                snapshot.project_revision,
                snapshot.author_revision,
                snapshot.residency_generation,
            );
            let summary_changed = view.summary_version != Some(summary_version);
            if summary_changed {
                let summary = crate::inspector::component_summary(snapshot, component);
                let differs = ui.runtime().scene().with_widget(view.summary, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Typography>()
                        .unwrap()
                        .text_content()
                        != summary
                }) == Some(true);
                if differs {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(view.summary, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Typography>()
                                .unwrap()
                                .set_text(summary);
                        });
                }
                view.summary_version = Some(summary_version);
            }
            view.parameter_version = Some((snapshot.project_revision, snapshot.author_revision));
            let kind_changed = view.parameter_kind != component.kind;
            if kind_changed {
                view.parameter_kind = component.kind.clone();
            }
            let controller =
                cell_3d::camera_controller::CameraControllerConfig::from_component(&component.kind);
            let editable = controller.is_some()
                || crate::inspector_parametric::is_parametric(&component.kind)
                || matches!(
                    component.kind,
                    SceneComponentKind::UiSurface(_)
                        | SceneComponentKind::AudioSource(_)
                        | SceneComponentKind::AudioListener(_)
                        | SceneComponentKind::PointLight(_)
                        | SceneComponentKind::DirectionalLight(_)
                        | SceneComponentKind::SpotLight(_)
                        | SceneComponentKind::AreaLight(_)
                        | SceneComponentKind::Camera { .. }
                );
            set_visible(ui, view.summary_visible, !editable);
            let capability = self.capabilities.as_ref().and_then(|caps| {
                caps.nodes.iter().find(|node| {
                    node.reference
                        == scene_editor::component_ref(
                            snapshot.scene_asset,
                            component.entity,
                            component.id,
                        )
                })
            });
            let allows = |operation: &str| {
                capability.is_some_and(|node| {
                    node.affordances
                        .iter()
                        .any(|action| action.operation.as_str() == operation)
                })
            };
            let writable = author_ready
                && status.writable
                && !status.preview_blocked
                && !status.author_pending;
            view.can_remove = writable && allows("scene.component_remove");
            let has_controller =
                snapshot
                    .scene
                    .entities
                    .get(&component.entity)
                    .is_some_and(|owner| {
                        owner.components.iter().any(|id| {
                            cell_3d::camera_controller::CameraControllerConfig::from_component(
                                &snapshot.scene.components[id].kind,
                            )
                            .is_some()
                        })
                    });
            let remove_label =
                if matches!(component.kind, SceneComponentKind::Camera { .. }) && has_controller {
                    "移除相机及控制器"
                } else {
                    "移除组件"
                };
            let remove_changed = ui.runtime().scene().with_widget(view.remove, |widget| {
                let dropdown = widget.as_any().downcast_ref::<eui::Dropdown>().unwrap();
                dropdown.is_disabled() == view.can_remove
                    || dropdown.item_label("remove") != Some(remove_label)
            }) == Some(true);
            if remove_changed {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(view.remove, |widget| {
                        let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
                        dropdown.set_disabled(!view.can_remove);
                        if dropdown.item_label("remove") != Some(remove_label) {
                            dropdown.set_open(false);
                            dropdown.menu_mut().clear();
                            dropdown
                                .push(eui::MenuEntry::item("remove", remove_label))
                                .expect("one component removal command");
                        }
                    });
            }
            let root_allows = |operation: &str| {
                self.capabilities.as_ref().is_some_and(|caps| {
                    caps.nodes.iter().any(|node| {
                        node.reference == scene_editor::scene_root_ref(snapshot.scene_asset)
                            && node
                                .affordances
                                .iter()
                                .any(|action| action.operation.as_str() == operation)
                    })
                })
            };
            let audio_operation = if matches!(component.kind, SceneComponentKind::AudioListener(_))
            {
                "scene.audio_listener_set"
            } else {
                "scene.audio_source_set"
            };
            let audio_preview = author_ready
                && !status.preview_blocked
                && !status.author_pending
                && match &component.kind {
                    SceneComponentKind::AudioSource(source) => source.clip.is_some_and(|clip| {
                        clip.revision
                            .map(|revision| cell_3d::projection::ResourceVersion {
                                asset: clip.asset,
                                revision,
                            })
                            .or_else(|| snapshot.current_versions.get(&clip.asset).copied())
                            .is_some_and(|version| snapshot.audios.contains_key(&version))
                    }),
                    _ => true,
                };
            let controls = ComponentControlsState {
                writable,
                controller_editable: writable && allows("scene.camera_controller_set"),
                controller_replaceable: allows("scene.camera_controller_replace"),
                audio_editable: writable && allows(audio_operation),
                audio_preview,
                audio_options_generation: self.audio_options_generation,
                main_listener: snapshot.scene.main_audio_listener == Some(component.id),
                can_set_main_listener: root_allows("scene.audio_listener_main_set"),
                main_camera: snapshot.scene.main_camera == Some(component.id),
                can_set_main_camera: root_allows("scene.camera_main_set"),
            };
            view.ui_surface.sync(
                ui,
                match &component.kind {
                    SceneComponentKind::UiSurface(surface) => Some(surface),
                    _ => None,
                },
                (snapshot.project_revision, snapshot.author_revision),
                &self.surface_sources,
                self.surface_sources_generation,
                writable && allows("scene.ui_surface_set"),
            );
            let preserve_numbers = pointer_down || status.author_pending;
            let controls_changed = kind_changed
                || view.controls != Some(controls)
                || (view.controls_deferred && !preserve_numbers);
            if controls_changed {
                view.audio.sync(
                    ui,
                    crate::inspector_audio::AudioControlsFrame {
                        kind: &component.kind,
                        editable: controls.audio_editable,
                        preserve_numbers,
                        options: &self.audio_options,
                        is_main: controls.main_listener,
                        can_main: controls.can_set_main_listener,
                        preview_allowed: controls.audio_preview,
                    },
                );
                view.controller.sync(
                    ui,
                    &component.kind,
                    controls.controller_editable,
                    preserve_numbers,
                    controls.controller_replaceable,
                );
                view.parameters.sync(
                    ui,
                    &component.kind,
                    controls.writable,
                    controls.main_camera,
                    controls.can_set_main_camera,
                    preserve_numbers,
                );
                view.parametric
                    .sync(ui, &component.kind, controls.writable, preserve_numbers);
                view.controls = Some(controls);
                view.controls_deferred = preserve_numbers;
            }
            if summary_changed || controls_changed {
                view.parametric.sync_projection_statistics(
                    ui,
                    &component.kind,
                    &snapshot.projection,
                );
            }
            set_visible(ui, view.material_visible, view.supports_material);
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
            let enabled = presented.is_some_and(|presentation| presentation.context.enabled);
            let projection = (enabled, text);
            if changed || view.material_text.as_ref() != Some(&projection) {
                view.bindings.sync(ui, presented, changed, &projection.1)?;
                sync_widgets(ui, view.ids, presented, changed, projection.1.clone());
                view.material_text = Some(projection);
            }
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
            let decision = view.material.action(
                action,
                view.ids.action_ids(view.bindings.control_ids()),
                gate,
            );
            if decision.is_some() {
                view.material_text = None;
            }
            decision
        })
    }
    /// 编辑生命周期与标量更新使用同一个冻结帧目标；
    /// 不伪造值事件，也不根据聚合指针状态推断确认。
    pub fn parameter_edit_target(&self, source: WidgetId) -> Option<ParameterAction> {
        self.order.iter().find_map(|key| {
            let view = self.views.get(key)?;
            if !view.parameters.owns_parameter_edit(source)
                && !view.parametric.owns_parameter_edit(source)
                && !view.controller.owns_parameter_edit(source)
                && !view.audio.owns_parameter_edit(source)
            {
                return None;
            }
            let (revision, author, kind) = view.parameter_frame.as_ref()?;
            let (project, asset, entity, component) = key.targets[0];
            Some(ParameterAction {
                version: (project, asset, *revision, *author),
                entity,
                component,
                kind: kind.clone(),
                intent: ParameterIntent::BeginEdit,
            })
        })
    }
    pub fn parameter_action(&mut self, action: &UiAction) -> Option<ParameterAction> {
        if Some(action.source) == self.add && action.kind == eui::UiActionKind::Activated {
            let eui::UiActionValue::Text(key) = &action.value else {
                return None;
            };
            let frame = self.management_frame.get(key)?;
            let current = self.management_actions.get(key)?;
            return (frame.version == current.version
                && frame.entity == current.entity
                && frame.component == current.component
                && frame.kind == current.kind)
                .then(|| frame.clone());
        }
        self.order.iter().find_map(|key| {
            let view = self.views.get_mut(key)?;
            let removal = action.source == view.remove
                && action.kind == eui::UiActionKind::Activated
                && view.frame_can_remove
                && view.can_remove
                && matches!(&action.value,eui::UiActionValue::Text(value) if value == "remove");
            let intent = removal
                .then_some(ParameterIntent::RemoveComponent)
                .or_else(|| view.audio.action(action))
                .or_else(|| view.controller.action(action))
                .or_else(|| view.parameters.action(action))
                .or_else(|| {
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
            view.controls = None;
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
    pub fn ui_surface_action(
        &self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<(
        ParameterAction,
        Result<Option<cell_3d::ui_surface::UiSurface>, String>,
    )> {
        self.order.iter().find_map(|key| {
            let view = self.views.get(key)?;
            let (revision, author_revision, kind) = view.parameter_frame.as_ref()?;
            let (project, asset, entity, component) = key.targets[0];
            let result = view.ui_surface.action(ui, action)?;
            Some((
                ParameterAction {
                    version: (project, asset, *revision, *author_revision),
                    entity,
                    component,
                    kind: kind.clone(),
                    intent: ParameterIntent::BeginEdit,
                },
                result,
            ))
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
        self.management_frame = self.management_actions.clone();
        for view in self.views.values_mut() {
            view.frame_can_remove = view.can_remove;
            view.parametric.begin_frame();
            view.audio.begin_frame();
            view.ui_surface.begin_frame();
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
    pub fn cancel_parameter_edits(&mut self, ui: &mut DeclarativeUi) {
        for view in self.views.values_mut() {
            view.ui_surface.cancel(ui);
            view.parameters.cancel_author_drafts(ui);
            view.controller.cancel_author_drafts(ui);
            view.audio.cancel_author_drafts(ui);
            view.parametric.cancel_author_drafts(ui);
            view.controls = None;
        }
    }
    pub fn has_unconfirmed_parameter_edit(&self, scene: &eui::UiScene) -> bool {
        self.views.values().any(|view| {
            view.parameters.has_unconfirmed_author_draft(scene)
                || view.controller.has_unconfirmed_author_draft(scene)
                || view.audio.has_unconfirmed_author_draft(scene)
                || view.ui_surface.has_unconfirmed_author_draft(scene)
                || view.parametric.has_unconfirmed_author_draft(scene)
        })
    }
}

fn set_visible(ui: &mut DeclarativeUi, id: WidgetId, visible: bool) {
    let state = if visible {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    };
    if ui
        .runtime()
        .scene()
        .with_widget(id, |widget| widget.visibility())
        != Some(state)
    {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(state);
            });
    }
}

#[cfg(test)]
#[path = "inspector_components_tests.rs"]
mod tests;
