//! 参数化组件展示与纯候选编辑；作者修改仍通过 Project Command。
use cell_3d::{document::SceneComponentKind, parametric::*};
use editor_ui_shared::color_editor::{linear_to_srgb, srgb_to_linear};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId, WidgetVisibility,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum GeometryField {
    Length,
    Width,
    Height,
    Radius,
    TopRadius,
    MajorRadius,
    MinorRadius,
    RadialSegments,
    HeightSegments,
    LongitudeSegments,
    LatitudeSegments,
    MajorSegments,
    MinorSegments,
    XSegments,
    ZSegments,
    UvU,
    UvV,
    Samples,
    TubeRadius,
    TubeSegments,
    LineWidth,
    Degree,
    PathDuration,
    EvalTime,
    PointX,
    PointY,
    PointZ,
    Tilt,
    PointRadius,
    LeftX,
    LeftY,
    LeftZ,
    RightX,
    RightY,
    RightZ,
    Weight,
}

const FIELDS: [(GeometryField, &str); 36] = [
    (GeometryField::Length, "length"),
    (GeometryField::Width, "width"),
    (GeometryField::Height, "height"),
    (GeometryField::Radius, "radius"),
    (GeometryField::TopRadius, "top-radius"),
    (GeometryField::MajorRadius, "major-radius"),
    (GeometryField::MinorRadius, "minor-radius"),
    (GeometryField::RadialSegments, "radial-segments"),
    (GeometryField::HeightSegments, "height-segments"),
    (GeometryField::LongitudeSegments, "longitude-segments"),
    (GeometryField::LatitudeSegments, "latitude-segments"),
    (GeometryField::MajorSegments, "major-segments"),
    (GeometryField::MinorSegments, "minor-segments"),
    (GeometryField::XSegments, "x-segments"),
    (GeometryField::ZSegments, "z-segments"),
    (GeometryField::UvU, "uv-u"),
    (GeometryField::UvV, "uv-v"),
    (GeometryField::Samples, "samples"),
    (GeometryField::TubeRadius, "tube-radius"),
    (GeometryField::TubeSegments, "tube-segments"),
    (GeometryField::LineWidth, "line-width"),
    (GeometryField::Degree, "degree"),
    (GeometryField::PathDuration, "path-duration"),
    (GeometryField::EvalTime, "eval-time"),
    (GeometryField::PointX, "point-x"),
    (GeometryField::PointY, "point-y"),
    (GeometryField::PointZ, "point-z"),
    (GeometryField::Tilt, "tilt"),
    (GeometryField::PointRadius, "point-radius"),
    (GeometryField::LeftX, "left-x"),
    (GeometryField::LeftY, "left-y"),
    (GeometryField::LeftZ, "left-z"),
    (GeometryField::RightX, "right-x"),
    (GeometryField::RightY, "right-y"),
    (GeometryField::RightZ, "right-z"),
    (GeometryField::Weight, "weight"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryToggle {
    BottomCap,
    TopCap,
    TubeCap,
    Closed,
    Endpoint,
    BezierU,
    UsePath,
    CastShadows,
    ReceiveShadows,
}

const TOGGLES: [(GeometryToggle, &str); 9] = [
    (GeometryToggle::BottomCap, "bottom-cap"),
    (GeometryToggle::TopCap, "top-cap"),
    (GeometryToggle::TubeCap, "tube-cap"),
    (GeometryToggle::Closed, "closed"),
    (GeometryToggle::Endpoint, "endpoint"),
    (GeometryToggle::BezierU, "bezier-u"),
    (GeometryToggle::UsePath, "use-path"),
    (GeometryToggle::CastShadows, "cast-shadows"),
    (GeometryToggle::ReceiveShadows, "receive-shadows"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParametricIntent {
    Number {
        field: GeometryField,
        value: f64,
        point: Option<CurvePointId>,
    },
    Toggle {
        toggle: GeometryToggle,
        value: bool,
        point: Option<CurvePointId>,
    },
    Normal(NormalMode),
    OutputTube(bool),
    Dimensions(CurveDimensions),
    SplineType {
        point: Option<CurvePointId>,
        spline_type: SplineType,
    },
    HandleType {
        point: CurvePointId,
        side: HandleSide,
        handle_type: HandleType,
    },
    LineColor([f64; 3]),
}

struct NumberControl {
    id: WidgetId,
    row: WidgetId,
}

/// 参数化 Mesh/Curve 的保留属性控件，管理尺寸、细分、表面和持久控制点选择显示。
pub struct ParametricControls {
    root: WidgetId,
    numbers: BTreeMap<GeometryField, NumberControl>,
    toggles: Vec<(GeometryToggle, WidgetId, WidgetId)>,
    normal: (WidgetId, WidgetId),
    output: (WidgetId, WidgetId),
    dimensions: (WidgetId, WidgetId),
    spline_type: (WidgetId, WidgetId),
    point: (WidgetId, WidgetId),
    handle_left_type: (WidgetId, WidgetId),
    handle_right_type: (WidgetId, WidgetId),
    color: (WidgetId, WidgetId),
    edit_controls: (WidgetId, WidgetId),
    controls_mode: bool,
    mode: WidgetId,
    stats: WidgetId,
    selected: Option<CurvePointId>,
    frame_point: Option<CurvePointId>,
    last_kind: Option<SceneComponentKind>,
    selection_dirty: bool,
    statistics_cache: Vec<(SceneComponentKind, String)>,
    visible_numbers: BTreeSet<GeometryField>,
    editable_enabled: bool,
}

impl ParametricControls {
    pub fn owns_parameter_edit(&self, source: WidgetId) -> bool {
        self.numbers.values().any(|n| n.id == source) || source == self.color.0
    }

    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneParametricControls".into(),
                message: format!("missing {name}"),
            })
        };
        let named = |name: &str| id(&format!("scene-geometry-{name}"));
        let pair =
            |name: &str| Ok::<_, DeclarativeError>((named(name)?, named(&format!("{name}-row"))?));
        Ok(Self {
            root: id("scene-component-parametric")?,
            numbers: FIELDS
                .into_iter()
                .map(|(field, name)| {
                    Ok((
                        field,
                        NumberControl {
                            id: named(name)?,
                            row: named(&format!("{name}-row"))?,
                        },
                    ))
                })
                .collect::<Result<_, DeclarativeError>>()?,
            toggles: TOGGLES
                .into_iter()
                .map(|(field, name)| Ok((field, named(name)?, named(&format!("{name}-row"))?)))
                .collect::<Result<_, DeclarativeError>>()?,
            normal: pair("normal")?,
            output: pair("output")?,
            dimensions: pair("dimensions")?,
            spline_type: pair("spline-type")?,
            point: pair("point")?,
            handle_left_type: pair("handle-left-type")?,
            handle_right_type: pair("handle-right-type")?,
            color: pair("line-color")?,
            edit_controls: pair("edit-controls")?,
            controls_mode: false,
            mode: named("mode")?,
            stats: named("statistics")?,
            selected: None,
            frame_point: None,
            last_kind: None,
            selection_dirty: false,
            statistics_cache: Vec::new(),
            visible_numbers: BTreeSet::new(),
            editable_enabled: false,
        })
    }

    pub fn set_curve_control_mode(&mut self, enabled: bool) {
        self.controls_mode = enabled;
    }

    pub fn curve_control_mode(&self) -> bool {
        self.controls_mode
    }

    pub fn edit_controls_action(&self, action: &UiAction) -> Option<bool> {
        (action.source == self.edit_controls.0 && action.kind == UiActionKind::Activated)
            .then_some(!self.controls_mode)
    }

    pub fn select_point(&mut self, point: CurvePointId) {
        if self.selected != Some(point) {
            self.selected = Some(point);
            self.selection_dirty = true;
        }
    }

    pub fn selected_point(&self) -> Option<CurvePointId> {
        self.selected
    }

    pub fn begin_frame(&mut self) {
        self.frame_point = self.selected;
    }

    pub fn control_id(&self, name: &str) -> Option<WidgetId> {
        FIELDS
            .iter()
            .find(|(_, n)| name == format!("scene-geometry-{n}"))
            .map(|(f, _)| self.numbers[f].id)
            .or_else(|| {
                TOGGLES
                    .iter()
                    .position(|(_, n)| name == format!("scene-geometry-{n}"))
                    .map(|i| self.toggles[i].1)
            })
            .or(match name {
                "scene-geometry-normal" => Some(self.normal.0),
                "scene-geometry-output" => Some(self.output.0),
                "scene-geometry-dimensions" => Some(self.dimensions.0),
                "scene-geometry-spline-type" => Some(self.spline_type.0),
                "scene-geometry-point" => Some(self.point.0),
                "scene-geometry-handle-left-type" => Some(self.handle_left_type.0),
                "scene-geometry-handle-right-type" => Some(self.handle_right_type.0),
                "scene-geometry-line-color" => Some(self.color.0),
                "scene-geometry-edit-controls" => Some(self.edit_controls.0),
                "scene-geometry-statistics" => Some(self.stats),
                _ => None,
            })
    }

    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        for c in self.numbers.values() {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(c.id, |w| {
                    let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    input.cancel_edit();
                    input.clear_error();
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(c.id, true);
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.color.0, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .unwrap()
                    .set_open(false)
            });
    }

    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.numbers.values().any(|c| {
            scene
                .with_widget(c.id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
                .unwrap_or(false)
        })
    }

    pub fn point_selection(&mut self, action: &UiAction) -> Option<CurvePointId> {
        if action.source == self.point.0
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(ref key)),
                ..
            } = action.value
        {
            let point = key.parse().ok()?;
            self.select_point(point);
            return Some(point);
        }
        None
    }

    pub fn action(&mut self, action: &UiAction) -> Option<ParametricIntent> {
        if self.selection_dirty {
            return None;
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Completed
                | UiActionKind::Incremented
                | UiActionKind::Decremented
        ) && let UiActionValue::Number(value) = action.value
            && let Some((field, _)) = self.numbers.iter().find(|(_, c)| c.id == action.source)
        {
            return Some(ParametricIntent::Number {
                field: *field,
                value,
                point: self.frame_point,
            });
        }
        if action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = action.value
            && let Some((field, _, _)) = self.toggles.iter().find(|(_, id, _)| *id == action.source)
        {
            return Some(ParametricIntent::Toggle {
                toggle: *field,
                value,
                point: self.frame_point,
            });
        }
        if action.source == self.color.0
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Completed
            )
            && let UiActionValue::Color { rgba, .. } = action.value
        {
            return Some(ParametricIntent::LineColor([
                srgb_to_linear(rgba[0]),
                srgb_to_linear(rgba[1]),
                srgb_to_linear(rgba[2]),
            ]));
        }
        if action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(ref key)),
                ..
            } = action.value
        {
            if action.source == self.point.0 {
                let point = key.parse().ok()?;
                self.select_point(point);
                return None;
            }
            if action.source == self.normal.0 {
                return match key.as_str() {
                    "smooth" => Some(ParametricIntent::Normal(NormalMode::Smooth)),
                    "flat" => Some(ParametricIntent::Normal(NormalMode::Flat)),
                    _ => None,
                };
            }
            if action.source == self.output.0 {
                return match key.as_str() {
                    "line" => Some(ParametricIntent::OutputTube(false)),
                    "tube" => Some(ParametricIntent::OutputTube(true)),
                    _ => None,
                };
            }
            if action.source == self.dimensions.0 {
                return match key.as_str() {
                    "2d" => Some(ParametricIntent::Dimensions(CurveDimensions::D2)),
                    "3d" => Some(ParametricIntent::Dimensions(CurveDimensions::D3)),
                    _ => None,
                };
            }
            if action.source == self.spline_type.0 {
                let spline_type = match key.as_str() {
                    "poly" => SplineType::Poly,
                    "bezier" => SplineType::Bezier,
                    "nurbs" => SplineType::Nurbs,
                    _ => return None,
                };
                return Some(ParametricIntent::SplineType {
                    point: self.frame_point,
                    spline_type,
                });
            }
            if action.source == self.handle_left_type.0 || action.source == self.handle_right_type.0
            {
                let side = if action.source == self.handle_left_type.0 {
                    HandleSide::Left
                } else {
                    HandleSide::Right
                };
                let handle_type = match key.as_str() {
                    "free" => HandleType::Free,
                    "auto" => HandleType::Auto,
                    "vector" => HandleType::Vector,
                    "aligned" => HandleType::Aligned,
                    _ => return None,
                };
                return Some(ParametricIntent::HandleType {
                    point: self.frame_point?,
                    side,
                    handle_type,
                });
            }
        }
        None
    }

    fn cached_statistics(&mut self, kind: &SceneComponentKind) -> String {
        if let Some((_, text)) = self
            .statistics_cache
            .iter()
            .find(|(cached, _)| cached == kind)
        {
            return text.clone();
        }
        let text = statistics(kind);
        if self.statistics_cache.len() == 3 {
            self.statistics_cache.remove(1);
        }
        self.statistics_cache.push((kind.clone(), text.clone()));
        text
    }

    pub fn sync_projection_statistics(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: &SceneComponentKind,
        projection: &cell_3d::projection::SceneProjection,
    ) {
        if !is_parametric(kind) {
            return;
        }
        let text =
            projection_statistics(kind, projection).unwrap_or_else(|| self.cached_statistics(kind));
        if ui.runtime().scene().with_widget(self.stats, |w| {
            w.as_any().downcast_ref::<eui::Label>().unwrap().text() == text
        }) == Some(true)
        {
            return;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.stats, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(text)
            });
    }

    pub fn sync_preview(&mut self, ui: &mut DeclarativeUi, kind: &SceneComponentKind) {
        if !is_parametric(kind) {
            return;
        }
        self.sync(ui, kind, self.editable_enabled, true);
        let text = format!("预览 · {}", self.cached_statistics(kind));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.stats, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(text)
            });
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: &SceneComponentKind,
        enabled: bool,
        preserve_numbers: bool,
    ) {
        self.editable_enabled = enabled;
        let is_parametric = is_parametric(kind);
        show(ui, self.root, is_parametric);
        if !is_parametric {
            return;
        }
        let point_ids = Curve::from_component(kind)
            .map(|c| c.point_ids())
            .unwrap_or_default();
        if !self.selected.is_some_and(|id| point_ids.contains(&id)) {
            self.selected = point_ids.first().copied();
        }
        if self.selection_dirty {
            self.cancel_author_drafts(ui);
            for c in self.numbers.values() {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(c.id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::InputNumber>()
                            .unwrap()
                            .clear_error()
                    });
            }
            self.selection_dirty = false;
        }
        let values = values(kind, self.selected);
        for field in self
            .visible_numbers
            .iter()
            .filter(|field| !values.numbers.contains_key(field))
        {
            let id = self.numbers[field].id;
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    input.cancel_edit();
                    input.clear_error();
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
        self.visible_numbers = values.numbers.keys().copied().collect();
        for (field, c) in &self.numbers {
            show(ui, c.row, values.numbers.contains_key(field));
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(c.id, |w| {
                    let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    input.set_enabled(enabled && values.numbers.contains_key(field));
                    if !preserve_numbers
                        && input.error().is_none()
                        && let Some(value) = values.numbers.get(field)
                    {
                        input.set_value(*value);
                    }
                });
        }
        for (field, id, row) in &self.toggles {
            show(ui, *row, values.toggles.contains_key(&(*field as u8)));
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |w| {
                    let checkbox = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                    checkbox.set_enabled(enabled);
                    if let Some(value) = values.toggles.get(&(*field as u8)) {
                        checkbox.set_checked(*value);
                    }
                });
        }
        sync_select(
            ui,
            self.normal,
            values.normal.map(|v| match v {
                NormalMode::Flat => "flat",
                NormalMode::Smooth => "smooth",
            }),
            enabled,
        );
        sync_select(
            ui,
            self.output,
            values.tube.map(|tube| if tube { "tube" } else { "line" }),
            enabled,
        );
        sync_select(
            ui,
            self.dimensions,
            values.dimensions.map(|v| match v {
                CurveDimensions::D2 => "2d",
                CurveDimensions::D3 => "3d",
            }),
            enabled,
        );
        sync_select(
            ui,
            self.spline_type,
            values.spline_type.map(|v| match v {
                SplineType::Poly => "poly",
                SplineType::Bezier => "bezier",
                SplineType::Nurbs => "nurbs",
            }),
            enabled,
        );
        let handle_key = |v: HandleType| match v {
            HandleType::Free => "free",
            HandleType::Auto => "auto",
            HandleType::Vector => "vector",
            HandleType::Aligned => "aligned",
        };
        sync_select(
            ui,
            self.handle_left_type,
            values.handle_left_type.map(handle_key),
            enabled,
        );
        sync_select(
            ui,
            self.handle_right_type,
            values.handle_right_type.map(handle_key),
            enabled,
        );
        show(ui, self.edit_controls.1, !point_ids.is_empty());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.edit_controls.0, |w| {
                let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                button.set_enabled(true);
                button.set_label(if self.controls_mode {
                    "完成控制点编辑"
                } else {
                    "编辑控制点"
                });
            });
        show(ui, self.point.1, !point_ids.is_empty());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.point.0, |w| {
                let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                select.set_enabled(!preserve_numbers);
                let options = point_ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| {
                        eui::SelectOption::new(id.to_string(), format!("控制点 {}", i + 1))
                    })
                    .collect::<Vec<_>>();
                if select.options() != options.as_slice() {
                    select.set_option_items(options);
                }
                select.set_value(self.selected.map(|id| id.to_string()).as_deref());
            });
        show(ui, self.color.1, values.color.is_some());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.color.0, |w| {
                let picker = w.as_any_mut().downcast_mut::<eui::ColorPicker>().unwrap();
                picker.set_enabled(enabled);
                if !preserve_numbers && let Some(color) = values.color {
                    picker.set_color(math::Color32::from_rgb(
                        linear_to_srgb(color[0]),
                        linear_to_srgb(color[1]),
                        linear_to_srgb(color[2]),
                    ));
                }
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.mode, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(values.mode)
            });
        if self.last_kind.as_ref() != Some(kind) {
            let text = self.cached_statistics(kind);
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.stats, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(text)
                });
            self.last_kind = Some(kind.clone());
        }
    }
}

fn show(ui: &mut DeclarativeUi, id: WidgetId, visible: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(if visible {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                })
        });
}

fn sync_select(
    ui: &mut DeclarativeUi,
    pair: (WidgetId, WidgetId),
    value: Option<&str>,
    enabled: bool,
) {
    show(ui, pair.1, value.is_some());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(pair.0, |w| {
            let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            select.set_enabled(enabled);
            select.set_value(value);
        });
}

pub fn is_parametric(kind: &SceneComponentKind) -> bool {
    ParametricMesh::from_component(kind).is_some() || Curve::from_component(kind).is_some()
}

#[derive(Default)]
struct Values {
    numbers: BTreeMap<GeometryField, f64>,
    toggles: BTreeMap<u8, bool>,
    normal: Option<NormalMode>,
    tube: Option<bool>,
    color: Option<[f64; 3]>,
    dimensions: Option<CurveDimensions>,
    spline_type: Option<SplineType>,
    handle_left_type: Option<HandleType>,
    handle_right_type: Option<HandleType>,
    mode: &'static str,
}

fn active_spline_index(curve: &Curve, selected: Option<CurvePointId>) -> usize {
    if let Some(id) = selected
        && let Some(idx) = curve
            .splines
            .iter()
            .position(|s| s.point_ids().contains(&id))
    {
        return idx;
    }
    0
}

fn values(kind: &SceneComponentKind, selected: Option<CurvePointId>) -> Values {
    use GeometryField::*;
    let mut v = Values::default();
    macro_rules! nums{($($f:ident=$x:expr),*$(,)?)=>{$(v.numbers.insert($f,$x as f64);)*}}
    let uv_surface = match kind {
        SceneComponentKind::PlaneMesh(m) => {
            nums!(Length = m.length, Width = m.width);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::CubeMesh(m) => {
            nums!(Length = m.length, Width = m.width, Height = m.height);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::CircleMesh(m) => {
            nums!(Radius = m.radius, RadialSegments = m.segments);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::UvSphereMesh(m) => {
            nums!(
                Radius = m.radius,
                LongitudeSegments = m.longitude_segments,
                LatitudeSegments = m.latitude_segments
            );
            v.normal = Some(m.normal_mode);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::CylinderMesh(m) => {
            nums!(
                Radius = m.radius,
                Height = m.height,
                RadialSegments = m.radial_segments,
                HeightSegments = m.height_segments
            );
            v.normal = Some(m.normal_mode);
            v.toggles
                .insert(GeometryToggle::BottomCap as u8, m.cap_bottom);
            v.toggles.insert(GeometryToggle::TopCap as u8, m.cap_top);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::ConeMesh(m) => {
            nums!(
                Radius = m.bottom_radius,
                TopRadius = m.top_radius,
                Height = m.height,
                RadialSegments = m.radial_segments,
                HeightSegments = m.height_segments
            );
            v.normal = Some(m.normal_mode);
            v.toggles
                .insert(GeometryToggle::BottomCap as u8, m.cap_bottom);
            v.toggles.insert(GeometryToggle::TopCap as u8, m.cap_top);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::TorusMesh(m) => {
            nums!(
                MajorRadius = m.major_radius,
                MinorRadius = m.minor_radius,
                MajorSegments = m.major_segments,
                MinorSegments = m.minor_segments
            );
            v.normal = Some(m.normal_mode);
            Some((m.uv_scale, &m.surface))
        }
        SceneComponentKind::GridMesh(m) => {
            nums!(
                Length = m.length,
                Width = m.width,
                XSegments = m.x_segments,
                ZSegments = m.z_segments
            );
            Some((m.uv_scale, &m.surface))
        }
        _ => None,
    };
    if let Some((uv, surface)) = uv_surface {
        nums!(UvU = uv[0], UvV = uv[1]);
        v.toggles
            .insert(GeometryToggle::CastShadows as u8, surface.cast_shadows);
        v.toggles.insert(
            GeometryToggle::ReceiveShadows as u8,
            surface.receive_shadows,
        );
        v.mode = "形状尺寸 · 本地米制 · 单一 surface 材质槽";
    }
    if let SceneComponentKind::Curve(curve) = kind {
        v.dimensions = Some(curve.dimensions);
        nums!(Samples = curve.resolution_u);
        v.toggles
            .insert(GeometryToggle::UsePath as u8, curve.use_path);
        if curve.use_path {
            nums!(
                PathDuration = curve.path_duration,
                EvalTime = curve.eval_time
            );
        }
        if let Some(spline) = curve.splines.get(active_spline_index(curve, selected)) {
            v.spline_type = Some(spline.spline_type);
            v.toggles
                .insert(GeometryToggle::Closed as u8, spline.use_cyclic_u);
            match spline.spline_type {
                SplineType::Bezier => {
                    v.mode = "Blender Bezier · Tab 编辑模式 · G/R/S/E/V/F/Alt+C";
                    if let Some(point) = spline.bezier_points.iter().find(|p| Some(p.id) == selected)
                    {
                        nums!(
                            PointX = point.co[0],
                            PointY = point.co[1],
                            PointZ = point.co[2],
                            Tilt = point.tilt.to_degrees(),
                            PointRadius = point.radius,
                            LeftX = point.handle_left[0],
                            LeftY = point.handle_left[1],
                            LeftZ = point.handle_left[2],
                            RightX = point.handle_right[0],
                            RightY = point.handle_right[1],
                            RightZ = point.handle_right[2]
                        );
                        v.handle_left_type = Some(point.handle_left_type);
                        v.handle_right_type = Some(point.handle_right_type);
                    }
                }
                SplineType::Nurbs => {
                    v.mode = if curve.use_path {
                        "Blender Path (NURBS) · Tab 编辑模式 · G/R/S/E/F/Alt+C"
                    } else {
                        "Blender NURBS · Tab 编辑模式 · G/R/S/E/F/Alt+C"
                    };
                    nums!(Degree = spline.order_u);
                    v.toggles
                        .insert(GeometryToggle::Endpoint as u8, spline.use_endpoint_u);
                    v.toggles
                        .insert(GeometryToggle::BezierU as u8, spline.use_bezier_u);
                    if let Some(point) = spline.points.iter().find(|p| Some(p.id) == selected) {
                        nums!(
                            PointX = point.co[0],
                            PointY = point.co[1],
                            PointZ = point.co[2],
                            Tilt = point.tilt.to_degrees(),
                            PointRadius = point.radius,
                            Weight = point.co[3]
                        );
                    }
                }
                SplineType::Poly => {
                    v.mode = "Blender Poly · Tab 编辑模式 · G/R/S/E/F/Alt+C";
                    if let Some(point) = spline.points.iter().find(|p| Some(p.id) == selected) {
                        nums!(
                            PointX = point.co[0],
                            PointY = point.co[1],
                            PointZ = point.co[2],
                            Tilt = point.tilt.to_degrees(),
                            PointRadius = point.radius
                        );
                    }
                }
            }
        }
        match curve.output() {
            CurveOutput::Line {
                width_pixels,
                color_linear,
            } => {
                nums!(LineWidth = *width_pixels);
                v.color = Some(*color_linear);
                v.tube = Some(false);
            }
            CurveOutput::Tube {
                radius,
                radial_segments,
                cap_ends,
            } => {
                nums!(TubeRadius = *radius, TubeSegments = *radial_segments);
                v.tube = Some(true);
                if !curve.is_closed() {
                    v.toggles.insert(GeometryToggle::TubeCap as u8, *cap_ends);
                }
                v.toggles.insert(
                    GeometryToggle::CastShadows as u8,
                    curve.surface().cast_shadows,
                );
                v.toggles.insert(
                    GeometryToggle::ReceiveShadows as u8,
                    curve.surface().receive_shadows,
                );
            }
        }
    }
    v
}

/// 将设备无关字段意图应用到可丢弃的完整候选。
/// 调用方保留冻结作者基线；此处不提交命令或分配身份。
pub fn apply_parametric_intent(
    kind: &mut SceneComponentKind,
    intent: ParametricIntent,
) -> Result<(), String> {
    if let Some(mut mesh) = ParametricMesh::from_component(kind) {
        apply_mesh(&mut mesh, intent)?;
        mesh.validate_metadata().map_err(|e| e.to_string())?;
        *kind = mesh.into_component();
        return Ok(());
    }
    if let Some(mut curve) = Curve::from_component(kind) {
        apply_curve(&mut curve, intent)?;
        curve.validate_metadata().map_err(|e| e.to_string())?;
        *kind = curve.into_component();
        return Ok(());
    }
    Err("此组件没有参数化建模字段".into())
}

fn integer(value: f64) -> Result<u32, String> {
    if !value.is_finite() || value.fract() != 0. || !(0. ..=u32::MAX as f64).contains(&value) {
        Err("请输入整数段数".into())
    } else {
        Ok(value as u32)
    }
}

fn apply_mesh(mesh: &mut ParametricMesh, intent: ParametricIntent) -> Result<(), String> {
    use GeometryField::*;
    match intent {
        ParametricIntent::Number { field, value, .. } => {
            if !value.is_finite() {
                return Err("请输入有限数值".into());
            }
            macro_rules! set {($m:ident,$($f:ident=>$p:ident),*$(,)?)=>{match field{$($f=>{$m.$p=value;Ok(())},)*UvU=>{$m.uv_scale[0]=value;Ok(())},UvV=>{$m.uv_scale[1]=value;Ok(())},_=>Err("此形状没有该字段".into())}}}
            macro_rules! segments {($m:ident,$($f:ident=>$p:ident),*; $($d:ident=>$q:ident),*$(,)?)=>{match field{$($f=>{$m.$p=integer(value)?;Ok(())},)*_=>set!($m,$($d=>$q),*)}}}
            match mesh {
                ParametricMesh::Plane(m) => set!(m, Length => length, Width => width),
                ParametricMesh::Cube(m) => {
                    set!(m, Length => length, Width => width, Height => height)
                }
                ParametricMesh::Circle(m) => {
                    segments!(m, RadialSegments => segments; Radius => radius)
                }
                ParametricMesh::UvSphere(m) => {
                    segments!(m, LongitudeSegments => longitude_segments, LatitudeSegments => latitude_segments; Radius => radius)
                }
                ParametricMesh::Cylinder(m) => {
                    segments!(m, RadialSegments => radial_segments, HeightSegments => height_segments; Radius => radius, Height => height)
                }
                ParametricMesh::Cone(m) => {
                    segments!(m, RadialSegments => radial_segments, HeightSegments => height_segments; Radius => bottom_radius, TopRadius => top_radius, Height => height)
                }
                ParametricMesh::Torus(m) => {
                    segments!(m, MajorSegments => major_segments, MinorSegments => minor_segments; MajorRadius => major_radius, MinorRadius => minor_radius)
                }
                ParametricMesh::Grid(m) => {
                    segments!(m, XSegments => x_segments, ZSegments => z_segments; Length => length, Width => width)
                }
            }
        }
        ParametricIntent::Toggle { toggle, value, .. } => match toggle {
            GeometryToggle::CastShadows => {
                mesh.surface_mut().cast_shadows = value;
                Ok(())
            }
            GeometryToggle::ReceiveShadows => {
                mesh.surface_mut().receive_shadows = value;
                Ok(())
            }
            GeometryToggle::BottomCap | GeometryToggle::TopCap => match mesh {
                ParametricMesh::Cylinder(m) => {
                    if toggle == GeometryToggle::TopCap {
                        m.cap_top = value
                    } else {
                        m.cap_bottom = value
                    }
                    Ok(())
                }
                ParametricMesh::Cone(m) => {
                    if toggle == GeometryToggle::TopCap {
                        m.cap_top = value
                    } else {
                        m.cap_bottom = value
                    }
                    Ok(())
                }
                _ => Err("此形状没有端盖".into()),
            },
            _ => Err("此形状没有该开关".into()),
        },
        ParametricIntent::Normal(value) => {
            match mesh {
                ParametricMesh::UvSphere(m) => m.normal_mode = value,
                ParametricMesh::Cylinder(m) => m.normal_mode = value,
                ParametricMesh::Cone(m) => m.normal_mode = value,
                ParametricMesh::Torus(m) => m.normal_mode = value,
                _ => return Err("此形状使用固定法线模式".into()),
            }
            Ok(())
        }
        _ => Err("此字段属于曲线组件".into()),
    }
}

fn apply_curve(curve: &mut Curve, intent: ParametricIntent) -> Result<(), String> {
    use GeometryField::*;
    match intent {
        ParametricIntent::Number {
            field,
            value,
            point,
        } => {
            if !value.is_finite() {
                return Err("请输入有限数值".into());
            }
            let spline_idx = active_spline_index(curve, point);
            match field {
                Samples => {
                    let n = integer(value)?;
                    curve.resolution_u = n;
                    for s in &mut curve.splines {
                        s.resolution_u = n;
                    }
                    Ok(())
                }
                PathDuration => {
                    curve.path_duration = integer(value)?.max(1);
                    Ok(())
                }
                EvalTime => {
                    curve.eval_time = value;
                    Ok(())
                }
                TubeRadius | TubeSegments | LineWidth => match (curve.output_mut(), field) {
                    (CurveOutput::Tube { radius, .. }, TubeRadius) => {
                        *radius = value;
                        Ok(())
                    }
                    (
                        CurveOutput::Tube {
                            radial_segments, ..
                        },
                        TubeSegments,
                    ) => {
                        *radial_segments = integer(value)?;
                        Ok(())
                    }
                    (CurveOutput::Line { width_pixels, .. }, LineWidth) => {
                        *width_pixels = value;
                        Ok(())
                    }
                    _ => Err("该字段不属于当前输出模式".into()),
                },
                Degree => {
                    let order = integer(value)?;
                    let spline = curve
                        .splines
                        .get_mut(spline_idx)
                        .ok_or("曲线缺少有效样条")?;
                    if spline.spline_type != SplineType::Nurbs {
                        return Err("只有 NURBS 样条支持阶数字段".into());
                    }
                    spline.order_u = order;
                    Ok(())
                }
                PointX | PointY | PointZ | Tilt | PointRadius | LeftX | LeftY | LeftZ | RightX
                | RightY | RightZ | Weight => {
                    let id = point.ok_or("没有选中控制点")?;
                    let axis = match field {
                        PointX | LeftX | RightX => 0,
                        PointY | LeftY | RightY => 1,
                        _ => 2,
                    };
                    let spline = curve
                        .splines
                        .iter_mut()
                        .find(|s| s.point_ids().contains(&id))
                        .ok_or("控制点已变化")?;
                    match spline.spline_type {
                        SplineType::Bezier => {
                            let p = spline
                                .bezier_points
                                .iter_mut()
                                .find(|p| p.id == id)
                                .ok_or("控制点已变化")?;
                            match field {
                                PointX | PointY | PointZ => {
                                    let delta = value - p.co[axis];
                                    let mut d = [0.0; 3];
                                    d[axis] = delta;
                                    p.translate(d);
                                    spline.recalc_handles();
                                }
                                Tilt => p.tilt = value.to_radians(),
                                PointRadius => p.radius = value,
                                LeftX | LeftY | LeftZ => {
                                    let mut pos = p.handle_left;
                                    pos[axis] = value;
                                    p.set_handle(HandleSide::Left, pos)
                                        .map_err(|e| e.to_string())?;
                                    spline.recalc_handles();
                                }
                                RightX | RightY | RightZ => {
                                    let mut pos = p.handle_right;
                                    pos[axis] = value;
                                    p.set_handle(HandleSide::Right, pos)
                                        .map_err(|e| e.to_string())?;
                                    spline.recalc_handles();
                                }
                                _ => return Err("贝塞尔控制点没有权重字段".into()),
                            }
                            Ok(())
                        }
                        SplineType::Nurbs | SplineType::Poly => {
                            let p = spline
                                .points
                                .iter_mut()
                                .find(|p| p.id == id)
                                .ok_or("控制点已变化")?;
                            match field {
                                PointX | PointY | PointZ => p.co[axis] = value,
                                Tilt => p.tilt = value.to_radians(),
                                PointRadius => p.radius = value,
                                Weight => p.co[3] = value,
                                _ => return Err("NURBS/Poly 控制点没有贝塞尔手柄".into()),
                            }
                            Ok(())
                        }
                    }
                }
                _ => Err("此曲线没有该尺寸字段".into()),
            }
        }
        ParametricIntent::Toggle {
            toggle,
            value,
            point,
        } => {
            let spline_idx = active_spline_index(curve, point);
            match toggle {
                GeometryToggle::CastShadows => {
                    curve.surface_mut().cast_shadows = value;
                    Ok(())
                }
                GeometryToggle::ReceiveShadows => {
                    curve.surface_mut().receive_shadows = value;
                    Ok(())
                }
                GeometryToggle::TubeCap => match curve.output_mut() {
                    CurveOutput::Tube { cap_ends, .. } => {
                        *cap_ends = value;
                        Ok(())
                    }
                    _ => Err("线条没有端盖".into()),
                },
                GeometryToggle::Closed => {
                    let spline = curve
                        .splines
                        .get_mut(spline_idx)
                        .ok_or("曲线缺少有效样条")?;
                    if value && spline.point_count() < 3 {
                        return Err("循环闭合至少需要 3 个控制点".into());
                    }
                    spline.use_cyclic_u = value;
                    if spline.spline_type == SplineType::Bezier {
                        spline.recalc_handles();
                    }
                    Ok(())
                }
                GeometryToggle::Endpoint => {
                    let spline = curve
                        .splines
                        .get_mut(spline_idx)
                        .ok_or("曲线缺少有效样条")?;
                    spline.use_endpoint_u = value;
                    Ok(())
                }
                GeometryToggle::BezierU => {
                    let spline = curve
                        .splines
                        .get_mut(spline_idx)
                        .ok_or("曲线缺少有效样条")?;
                    spline.use_bezier_u = value;
                    Ok(())
                }
                GeometryToggle::UsePath => {
                    curve.use_path = value;
                    Ok(())
                }
                _ => Err("此曲线没有该开关".into()),
            }
        }
        ParametricIntent::OutputTube(tube) => {
            if matches!(curve.output(), CurveOutput::Tube { .. }) != tube {
                *curve.output_mut() = if tube {
                    CurveOutput::Tube {
                        radius: 0.02,
                        radial_segments: 8,
                        cap_ends: !curve.is_closed(),
                    }
                } else {
                    CurveOutput::default()
                };
            }
            Ok(())
        }
        ParametricIntent::Dimensions(dim) => {
            curve.dimensions = dim;
            if dim == CurveDimensions::D2 {
                for s in &mut curve.splines {
                    for p in &mut s.bezier_points {
                        p.co[1] = 0.0;
                        p.handle_left[1] = 0.0;
                        p.handle_right[1] = 0.0;
                    }
                    for p in &mut s.points {
                        p.co[1] = 0.0;
                    }
                }
            }
            Ok(())
        }
        ParametricIntent::SplineType { point, spline_type } => {
            let spline_idx = active_spline_index(curve, point);
            let spline = curve
                .splines
                .get_mut(spline_idx)
                .ok_or("曲线缺少有效样条")?;
            spline.convert_type(spline_type);
            Ok(())
        }
        ParametricIntent::LineColor(value) => match curve.output_mut() {
            CurveOutput::Line { color_linear, .. } => {
                *color_linear = value;
                Ok(())
            }
            _ => Err("管状输出使用surface材质".into()),
        },
        ParametricIntent::HandleType {
            point,
            side,
            handle_type,
        } => {
            let spline = curve
                .splines
                .iter_mut()
                .find(|s| s.point_ids().contains(&point))
                .ok_or("控制点已变化")?;
            if spline.spline_type != SplineType::Bezier {
                return Err("只有贝塞尔样条支持手柄类型".into());
            }
            let p = spline
                .bezier_points
                .iter_mut()
                .find(|p| p.id == point)
                .ok_or("控制点已变化")?;
            match side {
                HandleSide::Left => p.handle_left_type = handle_type,
                HandleSide::Right => p.handle_right_type = handle_type,
            }
            spline.recalc_handles();
            Ok(())
        }
        ParametricIntent::Normal(_) => Err("管状曲线使用光滑法线".into()),
    }
}

pub fn component_create_kind(
    kind: &SceneComponentKind,
) -> Option<editor_ui_shared::scene_create_kind::SceneCreateKind> {
    use editor_ui_shared::scene_create_kind::SceneCreateKind as K;
    Some(match kind {
        SceneComponentKind::PlaneMesh(_) => K::Plane,
        SceneComponentKind::CubeMesh(_) => K::Cube,
        SceneComponentKind::CircleMesh(_) => K::Circle,
        SceneComponentKind::UvSphereMesh(_) => K::UvSphere,
        SceneComponentKind::CylinderMesh(_) => K::Cylinder,
        SceneComponentKind::ConeMesh(_) => K::Cone,
        SceneComponentKind::TorusMesh(_) => K::Torus,
        SceneComponentKind::GridMesh(_) => K::Grid,
        SceneComponentKind::Curve(c) => {
            if c.use_path {
                K::Path
            } else {
                match c.splines.first() {
                    Some(s) if s.spline_type == SplineType::Bezier && s.use_cyclic_u => {
                        K::BezierCircle
                    }
                    Some(s) if s.spline_type == SplineType::Bezier => K::BezierCurve,
                    Some(s) if s.spline_type == SplineType::Nurbs && s.use_cyclic_u => {
                        K::NurbsCircle
                    }
                    _ => K::NurbsCurve,
                }
            }
        }
        _ => return None,
    })
}

pub fn component_icon(kind: &SceneComponentKind) -> Option<&'static str> {
    component_create_kind(kind).map(|k| k.icon())
}

pub fn component_name(kind: &SceneComponentKind) -> Option<&'static str> {
    Some(match kind {
        SceneComponentKind::PlaneMesh(_) => "平面（PlaneMesh）",
        SceneComponentKind::CubeMesh(_) => "方盒（CubeMesh）",
        SceneComponentKind::CircleMesh(_) => "圆面（CircleMesh）",
        SceneComponentKind::UvSphereMesh(_) => "UV 球（UvSphereMesh）",
        SceneComponentKind::CylinderMesh(_) => "圆柱（CylinderMesh）",
        SceneComponentKind::ConeMesh(_) => "圆锥（ConeMesh）",
        SceneComponentKind::TorusMesh(_) => "圆环（TorusMesh）",
        SceneComponentKind::GridMesh(_) => "网格（GridMesh）",
        SceneComponentKind::Curve(c) => {
            if c.use_path {
                "路径（Curve · Path）"
            } else {
                match c.splines.first().map(|s| s.spline_type) {
                    Some(SplineType::Bezier) => "曲线（Curve · Bezier）",
                    Some(SplineType::Nurbs) => "曲线（Curve · NURBS）",
                    Some(SplineType::Poly) => "曲线（Curve · Poly）",
                    None => "曲线（Curve）",
                }
            }
        }
        _ => return None,
    })
}

pub fn supports_surface(kind: &SceneComponentKind) -> bool {
    ParametricMesh::from_component(kind).is_some()
        || Curve::from_component(kind)
            .is_some_and(|c| matches!(c.output(), CurveOutput::Tube { .. }))
}

fn statistics(kind: &SceneComponentKind) -> String {
    match component_estimate(kind) {
        Ok(Some(estimate)) if estimate.triangles > 0 => format!(
            "预计 · {} 顶点 · {} 三角形 · 待几何生成",
            estimate.vertices, estimate.triangles
        ),
        Ok(Some(estimate)) => format!("预计 · {} 线段 · 待几何生成", estimate.line_segments),
        Ok(None) => String::new(),
        Err(error) => format!("几何不可用：{error}"),
    }
}

fn projection_statistics(
    kind: &SceneComponentKind,
    projection: &cell_3d::projection::SceneProjection,
) -> Option<String> {
    let fingerprint = component_fingerprint(kind).ok()??;
    let key = cell_3d::projection::GeneratedGeometryKey {
        generator_version: PARAMETRIC_GENERATOR_VERSION,
        fingerprint,
    };
    match projection.generated.get(&key)?.as_ref() {
        GeneratedCurve::Tube(mesh) => Some(format!(
            "派生统计 · {} 顶点 · {} 三角形",
            mesh.positions().len(),
            mesh.indices().len() / 3
        )),
        GeneratedCurve::Line(line) => Some(format!(
            "派生统计 · {} 线段 · 零物理厚度",
            line.segment_count()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn number(field: GeometryField, value: f64) -> ParametricIntent {
        ParametricIntent::Number {
            field,
            value,
            point: None,
        }
    }
    #[test]
    fn all_thirteen_presets_project_specific_fields_and_bounded_estimates() {
        let mut ids = cell_id::SystemIdGenerator;
        for preset in ParametricMeshKind::ALL {
            let kind = preset.default_mesh().into_component();
            let fields = values(&kind, None);
            assert!(!fields.numbers.is_empty());
            assert!(fields.numbers.contains_key(&GeometryField::UvU));
            assert!(supports_surface(&kind));
            assert!(component_icon(&kind).is_some());
            let stats = statistics(&kind);
            assert!(
                stats.contains("顶点") && stats.contains("三角形"),
                "{preset:?}: {stats}"
            );
        }
        for preset in CurvePreset::ALL {
            let kind = preset.default_curve(&mut ids).into_component();
            let curve = Curve::from_component(&kind).unwrap();
            let fields = values(&kind, curve.point_ids().first().copied());
            assert_eq!(fields.tube, Some(false));
            assert!(fields.numbers.contains_key(&GeometryField::Samples));
            assert!(component_icon(&kind).is_some());
            let stats = statistics(&kind);
            assert!(stats.contains("线段"), "{preset:?}: {stats}");
        }
    }
    #[test]
    fn statistics_read_exact_existing_projection_without_generating_geometry() {
        let mut ids = cell_id::SystemIdGenerator;
        for kind in [
            ParametricMeshKind::Plane.default_mesh().into_component(),
            CurvePreset::NurbsCircle
                .default_curve(&mut ids)
                .into_component(),
        ] {
            let mut projection = cell_3d::projection::SceneProjection::default();
            assert!(projection_statistics(&kind, &projection).is_none());
            assert!(statistics(&kind).contains("预计"));
            let generated = generate_component(&kind).unwrap().unwrap();
            let key = cell_3d::projection::GeneratedGeometryKey {
                generator_version: PARAMETRIC_GENERATOR_VERSION,
                fingerprint: generated.fingerprint(),
            };
            projection
                .generated
                .insert(key, std::sync::Arc::new(generated));
            let actual = projection_statistics(&kind, &projection).unwrap();
            assert!(actual.starts_with("派生统计"));
            if matches!(kind, SceneComponentKind::PlaneMesh(_)) {
                assert!(actual.contains("4 顶点 · 2 三角形"));
            } else {
                assert!(actual.contains("线段"));
            }
        }
    }
    #[test]
    fn maximum_grid_draft_uses_metadata_estimate_and_never_allocates_geometry() {
        let mut kind = ParametricMeshKind::Grid.default_mesh().into_component();
        apply_parametric_intent(&mut kind, number(GeometryField::XSegments, 512.)).unwrap();
        apply_parametric_intent(&mut kind, number(GeometryField::ZSegments, 512.)).unwrap();
        assert_eq!(
            statistics(&kind),
            "预计 · 263169 顶点 · 524288 三角形 · 待几何生成"
        );
    }
    #[test]
    fn integer_fields_do_not_round_and_invalid_combinations_leave_candidate_unchanged() {
        let mut kind = ParametricMeshKind::Torus.default_mesh().into_component();
        let original = kind.clone();
        assert!(
            apply_parametric_intent(&mut kind, number(GeometryField::MajorSegments, 12.5)).is_err()
        );
        assert_eq!(kind, original);
        assert!(
            apply_parametric_intent(&mut kind, number(GeometryField::MinorRadius, 2.)).is_err()
        );
        assert_eq!(kind, original);
        assert!(apply_parametric_intent(&mut kind, number(GeometryField::MajorRadius, 3.)).is_ok());
    }
    #[test]
    fn one_hundred_pure_updates_do_not_modify_the_author_component() {
        let author = ParametricMeshKind::Plane.default_mesh().into_component();
        let mut candidate = author.clone();
        for i in 0..100 {
            apply_parametric_intent(
                &mut candidate,
                number(GeometryField::Length, 2. + f64::from(i) * 0.01),
            )
            .unwrap();
        }
        assert_eq!(
            author,
            ParametricMeshKind::Plane.default_mesh().into_component()
        );
        assert_ne!(candidate, author);
    }
    #[test]
    fn point_identity_and_independent_handle_types_are_explicit() {
        let mut ids = cell_id::SystemIdGenerator;
        let curve = CurvePreset::BezierCurve.default_curve(&mut ids);
        let point = curve.point_ids()[0];
        let mut kind = curve.clone().into_component();
        apply_parametric_intent(
            &mut kind,
            ParametricIntent::HandleType {
                point,
                side: HandleSide::Right,
                handle_type: HandleType::Free,
            },
        )
        .unwrap();
        apply_parametric_intent(
            &mut kind,
            ParametricIntent::Number {
                field: GeometryField::RightX,
                value: 0.8,
                point: Some(point),
            },
        )
        .unwrap();
        let after = Curve::from_component(&kind).unwrap();
        assert_eq!(after.splines[0].bezier_points[0].id, point);
        assert_eq!(
            after.splines[0].bezier_points[0].handle_right_type,
            HandleType::Free
        );
        assert_eq!(
            after.splines[0].bezier_points[0].handle_left_type,
            HandleType::Aligned
        );
        assert_eq!(after.splines[0].bezier_points[0].handle_right[0], 0.8);
        let before = kind.clone();
        assert!(
            apply_parametric_intent(
                &mut kind,
                ParametricIntent::Number {
                    field: GeometryField::PointX,
                    value: 3.,
                    point: Some(cell_id::IdGeneratorExt::generate(&mut ids))
                }
            )
            .is_err()
        );
        assert_eq!(kind, before);
    }
    #[test]
    fn order_change_preserves_control_points_in_nurbs_spline() {
        let mut ids = cell_id::SystemIdGenerator;
        let curve = CurvePreset::NurbsCurve.default_curve(&mut ids);
        let before_points = curve.splines[0].points.clone();
        let mut kind = curve.into_component();
        apply_parametric_intent(&mut kind, number(GeometryField::Degree, 3.)).unwrap();
        let SceneComponentKind::Curve(after) = kind else {
            panic!()
        };
        assert_eq!(after.splines[0].points, before_points);
        assert_eq!(after.splines[0].order_u, 3);
    }
    #[test]
    fn declared_parametric_form_builds_every_stable_parameter_control() {
        let factories = crate::inspector_components::component_inspector_factories().unwrap();
        let output = TEMPLATE_FOR_TEST
            .with(|t| t.instantiate(&factories, &eui::Theme::dark()))
            .unwrap();
        let controls = ParametricControls::new(output.output()).unwrap();
        assert!(controls.control_id("scene-geometry-weight").is_some());
        assert!(controls.control_id("scene-geometry-tilt").is_some());
        assert!(controls.control_id("scene-geometry-dimensions").is_some());
        assert!(controls.control_id("scene-geometry-spline-type").is_some());
    }

    #[test]
    fn every_parametric_number_has_real_visible_hit_testable_layout() {
        let mut ids = cell_id::SystemIdGenerator;
        let kinds = ParametricMeshKind::ALL
            .into_iter()
            .map(|preset| preset.default_mesh().into_component())
            .chain(
                CurvePreset::ALL
                    .into_iter()
                    .map(|preset| preset.default_curve(&mut ids).into_component()),
            )
            .collect::<Vec<_>>();
        for width in [300., 220.] {
            let declared = include_str!("../ui/inspector_component.eui.xml");
            let declared = declared.strip_prefix("<Collapse ").unwrap();
            let component = format!(
                "<VBox padding=\"0\" spacing=\"0\"><Collapse slot-cross-align=\"stretch\" {declared}</VBox>"
            );
            let mut ui = DeclarativeUi::new_with_theme(
                &component,
                crate::INSPECTOR_STYLES,
                &crate::inspector_components::component_inspector_factories().unwrap(),
                Default::default(),
                eui::Theme::dark(),
                eui::font::FontAtlas::default(),
            )
            .unwrap();
            let mut controls = ParametricControls::new(ui.output()).unwrap();
            for kind in &kinds {
                controls.sync(&mut ui, kind, true, false);
                let size = math::Vec2::new(width, 2000.);
                ui.runtime_mut().update(size);
                let expected = values(kind, controls.selected_point());
                let mut collector = input::UiInputCollector::default();
                for (field, value) in &expected.numbers {
                    let id = controls.numbers[field].id;
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(id, |widget| {
                            let number =
                                widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                            assert_eq!(
                                number.value(),
                                *value,
                                "{kind:?} {field:?} must display its actual value"
                            );
                            widget.bounds()
                        })
                        .unwrap();
                    assert!(
                        bounds.width() >= 96. && bounds.max.x <= width && bounds.height() >= 24.,
                        "{kind:?} {field:?} lost numeric field layout at {width}px: {bounds:?}"
                    );
                    let (_, name) = FIELDS
                        .iter()
                        .find(|(candidate, _)| candidate == field)
                        .unwrap();
                    let label = ui
                        .output()
                        .id(&format!("scene-geometry-{name}-label"))
                        .unwrap();
                    let label_bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(label, |widget| widget.bounds())
                        .unwrap();
                    assert!(label_bounds.max.x <= bounds.min.x);
                    assert!(
                        label_bounds.min.y >= bounds.min.y && label_bounds.max.y <= bounds.max.y
                    );
                    let point = (bounds.min + bounds.max) * 0.5;
                    assert_eq!(
                        ui.runtime().scene().hit_test_widget(point),
                        Some(id),
                        "{kind:?} {field:?} numeric field must be visible and hit-testable"
                    );
                    collector.pointer_moved(point);
                    collector.primary_pressed();
                    ui.runtime_mut()
                        .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
                    assert_eq!(
                        ui.runtime().scene().focused_widget(),
                        Some(id),
                        "{kind:?} {field:?} must accept real pointer focus"
                    );
                    collector.primary_released();
                    ui.runtime_mut()
                        .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
                }
            }
        }
    }
    thread_local! { static TEMPLATE_FOR_TEST: editor_ui_shared::ParsedTemplate=editor_ui_shared::ParsedTemplate::parse("scene","parametric-inspector-test",1,include_str!("../ui/inspector_component.eui.xml"),crate::INSPECTOR_STYLES).unwrap(); }
}
