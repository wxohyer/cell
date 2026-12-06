//! The retained UI-surface form holds a local draft until Apply.
use cell_3d::{
    asset::{AssetRef, LocalId},
    ui_surface::{UiMaterialSlot, UiSurface, UiSurfaceInstance, UiSurfaceShape},
};
use db::AssetId;
use eui::{
    BuildOutput, Button, Checkbox, DeclarativeError, DeclarativeUi, Select, SelectOption,
    TextInput, UiAction, UiActionKind, UiScene, WidgetId,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceSourceOption {
    pub asset: AssetId,
    pub label: String,
}

pub(crate) struct SurfaceControls {
    root: WidgetId,
    source: WidgetId,
    shape: WidgetId,
    scale: WidgetId,
    interactive: WidgetId,
    apply: WidgetId,
    reset: WidgetId,
    inputs: [WidgetId; 8],
    current: Option<UiSurface>,
    version: Option<(cell_project::ProjectRevision, u64)>,
    source_generation: u64,
    editable: bool,
    frame_editable: bool,
}

const INPUTS: [&str; 8] = [
    "revision",
    "node",
    "instance",
    "angle",
    "segments",
    "width",
    "height",
    "world-width",
];

impl SurfaceControls {
    pub(crate) fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output
                .id(&format!("scene-ui-surface-{name}"))
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "UISurfaceControls".into(),
                    message: format!("missing UI surface field {name}"),
                })
        };
        Ok(Self {
            root: id("parameters")?,
            source: id("source")?,
            shape: id("shape")?,
            scale: id("scale")?,
            interactive: id("interactive")?,
            apply: id("apply")?,
            reset: id("reset")?,
            inputs: INPUTS
                .map(id)
                .into_iter()
                .collect::<Result<Vec<_>, _>>()?
                .try_into()
                .expect("one ID per UI surface input"),
            current: None,
            version: None,
            source_generation: 0,
            editable: false,
            frame_editable: false,
        })
    }

    pub(crate) fn control_id(&self, name: &str) -> Option<WidgetId> {
        let name = name.strip_prefix("scene-ui-surface-")?;
        match name {
            "source" => Some(self.source),
            "shape" => Some(self.shape),
            "scale" => Some(self.scale),
            "interactive" => Some(self.interactive),
            "apply" => Some(self.apply),
            "reset" => Some(self.reset),
            _ => INPUTS
                .iter()
                .position(|input| *input == name)
                .map(|i| self.inputs[i]),
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        self.frame_editable = self.editable;
    }

    pub(crate) fn cancel(&self, ui: &mut DeclarativeUi) {
        if let Some(current) = &self.current {
            self.load(ui.runtime_mut().scene_mut(), current);
        }
    }

    pub(crate) fn has_unconfirmed_author_draft(&self, scene: &UiScene) -> bool {
        self.editable
            && self
                .current
                .as_ref()
                .is_some_and(|current| self.read(scene).map_or(true, |draft| draft != *current))
    }

    pub(crate) fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        surface: Option<&UiSurface>,
        version: (cell_project::ProjectRevision, u64),
        sources: &[SurfaceSourceOption],
        source_generation: u64,
        editable: bool,
    ) {
        let visible = surface.is_some();
        if self.current.is_some() != visible {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.root, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(if visible {
                            eui::WidgetVisibility::Visible
                        } else {
                            eui::WidgetVisibility::Collapsed
                        });
                });
        }
        let Some(surface) = surface else {
            self.current = None;
            self.editable = false;
            return;
        };
        let reset = self.version != Some(version) || self.current.as_ref() != Some(surface);
        let scene = ui.runtime_mut().scene_mut();
        if reset || self.source_generation != source_generation {
            let mut choices = vec![SelectOption::new("", "未绑定")];
            choices.extend(
                sources.iter().map(|choice| {
                    SelectOption::new(choice.asset.to_string(), choice.label.clone())
                }),
            );
            if let Some(reference) = surface.source
                && !sources.iter().any(|choice| choice.asset == reference.asset)
            {
                choices.push(SelectOption::new(reference.asset.to_string(), "资源不可用"));
            }
            update_select(scene, self.source, |select| {
                select.set_option_items(choices)
            });
        }
        if reset {
            self.load(scene, surface);
            self.current = Some(surface.clone());
            self.version = Some(version);
        }
        if reset || self.editable != editable {
            for id in [self.source, self.shape, self.scale] {
                update_select(scene, id, |select| select.set_enabled(editable));
            }
            for id in self.inputs {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TextInput>()
                        .unwrap()
                        .set_read_only(!editable);
                });
            }
            for id in [self.apply, self.reset] {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Button>()
                        .unwrap()
                        .set_enabled(editable);
                });
            }
            scene.with_widget_mut_preserving_structure(self.interactive, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Checkbox>()
                    .unwrap()
                    .set_enabled(editable);
            });
            self.editable = editable;
        }
        self.source_generation = source_generation;
    }

    pub(crate) fn action(
        &self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<Option<UiSurface>, String>> {
        let current = self.current.as_ref()?;
        if !self.editable || !self.frame_editable || action.kind != UiActionKind::Activated {
            return None;
        }
        let scene = ui.runtime_mut().scene_mut();
        if action.source == self.reset {
            self.load(scene, current);
            return Some(Ok(None));
        }
        (action.source == self.apply).then(|| self.read(scene).map(Some))
    }

    fn load(&self, scene: &mut UiScene, surface: &UiSurface) {
        let source = surface
            .source
            .map(|reference| reference.asset.to_string())
            .unwrap_or_default();
        let (shape, degrees, segments) = match surface.shape {
            UiSurfaceShape::Plane => ("plane", 90., 24),
            UiSurfaceShape::Arc {
                angle_radians,
                segments,
            } => ("arc", angle_radians.to_degrees(), segments),
            UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::BaseColor,
                ..
            } => ("model_base_color", 90., 24),
            UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::Emissive,
                ..
            } => ("model_emissive", 90., 24),
            UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::BaseColorAndEmissive,
                ..
            } => ("model_base_and_emissive", 90., 24),
        };
        let instance = match &surface.instance {
            UiSurfaceInstance::Independent => String::new(),
            UiSurfaceInstance::Shared { key } => key.as_str().to_owned(),
        };
        let values = [
            surface
                .source
                .and_then(|source| source.revision)
                .map(|value| value.to_string())
                .unwrap_or_default(),
            surface
                .node
                .map(|value| value.to_string())
                .unwrap_or_default(),
            instance,
            display_degrees(degrees),
            segments.to_string(),
            surface.logical_size[0].to_string(),
            surface.logical_size[1].to_string(),
            surface.world_width.to_string(),
        ];
        for (id, text) in self.inputs.into_iter().zip(values) {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .unwrap()
                    .set_text(text);
            });
        }
        update_select(scene, self.source, |select| select.set_value(Some(&source)));
        update_select(scene, self.shape, |select| select.set_value(Some(shape)));
        update_select(scene, self.scale, |select| {
            select.set_value(Some(&surface.pixels_per_logical_unit.to_string()))
        });
        scene.with_widget_mut_preserving_structure(self.interactive, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Checkbox>()
                .unwrap()
                .set_checked(surface.interactive);
        });
    }

    fn read(&self, scene: &UiScene) -> Result<UiSurface, String> {
        let [
            revision,
            node,
            instance,
            angle,
            segments,
            width,
            height,
            world_width,
        ] = self.inputs.map(|id| {
            scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TextInput>()
                        .unwrap()
                        .text()
                        .trim()
                        .to_owned()
                })
                .unwrap_or_default()
        });
        let selected = |id| {
            scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Select>()
                        .unwrap()
                        .value()
                        .map(str::to_owned)
                })
                .flatten()
                .unwrap_or_default()
        };
        let source = match optional(&selected(self.source), "UI 资源")? {
            Some(asset) => Some(AssetRef {
                asset,
                revision: optional(&revision, "固定版本")?,
            }),
            None if revision.is_empty() => None,
            None => return Err("固定版本需要 UI 资源".into()),
        };
        let shape = match selected(self.shape).as_str() {
            "arc" => {
                let angle_radians = match self.current.as_ref().map(|surface| surface.shape) {
                    Some(UiSurfaceShape::Arc { angle_radians, .. })
                        if angle == display_degrees(angle_radians.to_degrees()) =>
                    {
                        angle_radians
                    }
                    _ => parse::<f64>(&angle, "圆弧角度")?.to_radians(),
                };
                UiSurfaceShape::Arc {
                    angle_radians,
                    segments: parse(&segments, "分段数")?,
                }
            }
            "model_base_color" => UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::BaseColor,
                primitive_index: match self.current.as_ref().map(|surface| surface.shape) {
                    Some(UiSurfaceShape::ModelMaterial {
                        primitive_index, ..
                    }) => primitive_index,
                    _ => None,
                },
            },
            "model_emissive" => UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::Emissive,
                primitive_index: match self.current.as_ref().map(|surface| surface.shape) {
                    Some(UiSurfaceShape::ModelMaterial {
                        primitive_index, ..
                    }) => primitive_index,
                    _ => None,
                },
            },
            "model_base_and_emissive" => UiSurfaceShape::ModelMaterial {
                slot: UiMaterialSlot::BaseColorAndEmissive,
                primitive_index: match self.current.as_ref().map(|surface| surface.shape) {
                    Some(UiSurfaceShape::ModelMaterial {
                        primitive_index, ..
                    }) => primitive_index,
                    _ => None,
                },
            },
            _ => UiSurfaceShape::Plane,
        };
        let instance = if instance.is_empty() {
            UiSurfaceInstance::Independent
        } else {
            UiSurfaceInstance::Shared {
                key: LocalId::new(instance).map_err(|error| error.to_string())?,
            }
        };
        let surface = UiSurface {
            source,
            node: optional(&node, "容器节点")?,
            instance,
            shape,
            logical_size: [parse(&width, "UI 宽度")?, parse(&height, "UI 高度")?],
            world_width: parse(&world_width, "世界宽度")?,
            pixels_per_logical_unit: parse(&selected(self.scale), "分辨率倍数")?,
            interactive: scene
                .with_widget(self.interactive, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Checkbox>()
                        .unwrap()
                        .is_checked()
                })
                .unwrap_or_default(),
        };
        surface.validate().map_err(|error| error.to_string())?;
        Ok(surface)
    }
}

fn display_degrees(degrees: f64) -> String {
    let rounded = (degrees * 1e9).round() / 1e9;
    // Suppress floating-point conversion noise while retaining authored precision.
    if (degrees - rounded).abs() <= degrees.abs() * f64::EPSILON {
        rounded.to_string()
    } else {
        degrees.to_string()
    }
}

fn update_select(scene: &mut UiScene, id: WidgetId, update: impl FnOnce(&mut Select)) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        update(widget.as_any_mut().downcast_mut::<Select>().unwrap());
    });
}

fn parse<T: std::str::FromStr>(value: &str, field: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("{field}的输入值无效"))
}

fn optional<T: std::str::FromStr>(value: &str, field: &str) -> Result<Option<T>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    parse(value, field).map(Some)
}
