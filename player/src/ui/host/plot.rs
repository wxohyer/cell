//! Run-owned Plot state. Widgets receive projections, never own Blueprint state.
use super::*;
use crate::plot_sampling::{BlueprintCurveJob, CurveBudget, CurveGeneration};
use cell_ui::plot::{PlotCurveBinding, PlotSeriesId};
use cell_ui_eui::plot as display;
use math::{
    Color32,
    plot::{PlotPoint, SampledCurve, SamplingConfig},
};
use std::time::Duration;

struct Curve {
    binding: PlotCurveBinding,
    visible: bool,
    parameters: Option<NamedValues>,
    job: Option<BlueprintCurveJob>,
    geometry: Arc<SampledCurve>,
    status: display::Status,
    editing_status: Option<display::Status>,
    dirty: bool,
    retries: u16,
    view_revision: u64,
    pixels: [u32; 2],
}
struct TracePoint {
    point: PlotPoint,
    segment: i64,
    expires: Option<Duration>,
    pending: bool,
}
#[derive(Default)]
struct Trace {
    points: VecDeque<TracePoint>,
    last_revision: Option<u64>,
    pending: Option<(TracePoint, i64)>,
    dirty: bool,
}
pub(super) struct PlotState {
    initial: display::Configuration,
    config: display::Configuration,
    revision: u64,
    parameters: u64,
    generation: u64,
    pixels: [u32; 2],
    pixel_size: Vec2,
    curves: BTreeMap<PlotSeriesId, Curve>,
    static_annotations: Vec<display::Annotation>,
    annotations: Vec<display::Annotation>,
    named_annotations: BTreeMap<String, display::Annotation>,
    annotations_pending: bool,
    traces: BTreeMap<PlotSeriesId, Trace>,
    dirty: bool,
    events: VecDeque<(display::View, u64, &'static str, u64)>,
    interaction: u64,
    projection_epoch: u64,
}
fn invalid<T>() -> Result<T> {
    Err(RuntimeUiHostError::InvalidValue)
}
fn next(value: u64) -> Result<u64> {
    value
        .checked_add(1)
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or(RuntimeUiHostError::Budget)
}
fn color(c: [f32; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (c[0] * 255.).round() as u8,
        (c[1] * 255.).round() as u8,
        (c[2] * 255.).round() as u8,
        (c[3] * 255.).round() as u8,
    )
}
fn number(args: &HostValues, key: &str) -> Result<f64> {
    match args.get(key) {
        Some(Value::Float(v)) if v.is_finite() => Ok(*v),
        _ => invalid(),
    }
}
fn integer(args: &HostValues, key: &str) -> Result<i64> {
    match args.get(key) {
        Some(Value::Int(v)) => Ok(*v),
        _ => invalid(),
    }
}
fn name<'a>(args: &'a HostValues, key: &str) -> Result<&'a str> {
    match args.get(key) {
        Some(Value::Name(v)) => Ok(v),
        _ => invalid(),
    }
}
fn axes(value: &str) -> Result<display::Axes> {
    match value {
        "none" => Ok(display::Axes::None),
        "x" => Ok(display::Axes::X),
        "y" => Ok(display::Axes::Y),
        "both" => Ok(display::Axes::Both),
        _ => invalid(),
    }
}
fn aspect(value: &str) -> Result<display::Aspect> {
    match value {
        "independent" => Ok(display::Aspect::Independent),
        "equal_units" => Ok(display::Aspect::EqualUnits),
        _ => invalid(),
    }
}
fn boolean(value: bool) -> HostValues {
    HostValues::from([("accepted".into(), Value::Bool(value))])
}
pub(super) fn supports(operation: HostOperation) -> bool {
    matches!(
        operation,
        HostOperation::UiPlotSetViewport
            | HostOperation::UiPlotSetXRange
            | HostOperation::UiPlotSetYRange
            | HostOperation::UiPlotGetViewport
            | HostOperation::UiPlotSetNavigation
            | HostOperation::UiPlotResetView
            | HostOperation::UiPlotFit
            | HostOperation::UiPlotSetCurveVisible
            | HostOperation::UiPlotSetAnnotations
            | HostOperation::UiPlotUpsertPoint
            | HostOperation::UiPlotUpsertLine
            | HostOperation::UiPlotRemoveAnnotation
            | HostOperation::UiPlotClearAnnotations
            | HostOperation::UiPlotAppendTracePoint
            | HostOperation::UiPlotClearTrace
    )
}
fn map_line_style(style: cell_ui::plot::PlotLineStyle) -> display::LineStyle {
    match style {
        cell_ui::plot::PlotLineStyle::Solid => display::LineStyle::Solid,
        cell_ui::plot::PlotLineStyle::Dashed => display::LineStyle::Dashed,
        cell_ui::plot::PlotLineStyle::Dotted => display::LineStyle::Dotted,
    }
}

impl PlotState {
    fn new(
        config: display::Configuration,
        static_annotations: Vec<display::Annotation>,
        bindings: impl Iterator<Item = PlotCurveBinding>,
    ) -> Self {
        Self {
            initial: config,
            config,
            revision: 0,
            parameters: 0,
            generation: 0,
            pixels: [0; 2],
            pixel_size: Vec2::ZERO,
            curves: bindings
                .map(|binding| {
                    (
                        binding.id,
                        Curve {
                            binding,
                            visible: true,
                            parameters: None,
                            job: None,
                            geometry: Arc::new(SampledCurve::default()),
                            status: display::Status::Sampling,
                            editing_status: None,
                            dirty: true,
                            retries: 0,
                            view_revision: u64::MAX,
                            pixels: [0; 2],
                        },
                    )
                })
                .collect(),
            static_annotations,
            annotations: Vec::new(),
            named_annotations: BTreeMap::new(),
            annotations_pending: false,
            traces: BTreeMap::new(),
            dirty: true,
            events: VecDeque::new(),
            interaction: 0,
            projection_epoch: 0,
        }
    }
    fn accept(&mut self, config: display::Configuration, reason: &'static str) -> Result<bool> {
        let pixels = self.pixel_size;
        let mut config = config;
        if config.aspect == display::Aspect::EqualUnits
            && matches!(config.zoom, display::Axes::X | display::Axes::Y)
        {
            return invalid();
        }
        config.view = display::normalize(config.view, config.aspect, pixels)
            .map_err(|_| RuntimeUiHostError::InvalidValue)?;
        if config == self.config {
            return Ok(false);
        }
        let revision = next(self.revision)?;
        let interaction = if reason == "interaction" {
            next(self.interaction)?
        } else {
            self.interaction
        };
        let notify = reason != "programmatic";
        if notify && self.events.len() >= 64 {
            return Err(RuntimeUiHostError::Budget);
        }
        self.config = config;
        self.revision = revision;
        self.interaction = interaction;
        self.dirty = true;
        if notify {
            self.events
                .push_back((config.view, revision, reason, interaction));
        }
        Ok(true)
    }
    fn response(&self, changed: bool) -> HostValues {
        HostValues::from([
            ("actual_x_min".into(), Value::Float(self.config.view.x[0])),
            ("actual_x_max".into(), Value::Float(self.config.view.x[1])),
            ("actual_y_min".into(), Value::Float(self.config.view.y[0])),
            ("actual_y_max".into(), Value::Float(self.config.view.y[1])),
            ("revision".into(), Value::Int(self.revision as i64)),
            ("changed".into(), Value::Bool(changed)),
        ])
    }
}
impl RuntimeUiHost {
    pub(super) fn initialize_plots(
        driver: &mut RuntimeUiInstance,
    ) -> Result<BTreeMap<UiNodeId, PlotState>> {
        let bindings = driver.plot_bindings();
        let mut all_static_annotations = driver
            .plot_static_annotations()
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let mut plots = BTreeMap::new();
        for (node, config) in driver
            .plot_configurations()
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?
        {
            let static_annotations = all_static_annotations.remove(&node).unwrap_or_default();
            driver
                .project_plot(node, |w| {
                    if !static_annotations.is_empty() {
                        display::set_annotations(w, static_annotations.clone())?;
                    }
                    display::apply_view(w, config)
                })
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            plots.insert(
                node,
                PlotState::new(
                    config,
                    static_annotations,
                    bindings.iter().filter(|b| b.target == node).cloned(),
                ),
            );
        }
        Ok(plots)
    }
    pub(super) fn plot_intent(&mut self, owner: OwnerHandle, event: &RuntimeUiEvent) -> Result<()> {
        let view = event.plot_view.ok_or(RuntimeUiHostError::InvalidValue)?;
        let record = self.record_mut(owner)?;
        let pixels = record.driver.plot_pixels(event.source).unwrap_or_default();
        let p = record
            .plots
            .get_mut(&event.source)
            .ok_or(RuntimeUiHostError::InvalidValue)?;
        let reason = if p.pixel_size != pixels {
            "resize"
        } else {
            "interaction"
        };
        p.pixel_size = pixels;
        p.pixels = [
            pixels.x.max(0.).round() as u32,
            pixels.y.max(0.).round() as u32,
        ];
        let mut config = p.config;
        config.view = view;
        p.accept(config, reason)?;
        Ok(())
    }
    pub(super) fn plot_operation(
        &mut self,
        scope: &InvocationScope,
        operation: HostOperation,
        args: &HostValues,
    ) -> Result<HostValues> {
        let (owner, node) = self.widget_target(scope, &args["target"])?;
        let record = self.record_mut(owner)?;
        if record.close_pending || record.mount_generation().is_none() {
            return Err(RuntimeUiHostError::NotReady);
        }
        let p = record
            .plots
            .get_mut(&node)
            .ok_or(RuntimeUiHostError::InvalidValue)?;
        if operation == HostOperation::UiPlotGetViewport {
            return Ok(HostValues::from([
                ("x_min".into(), Value::Float(p.config.view.x[0])),
                ("x_max".into(), Value::Float(p.config.view.x[1])),
                ("y_min".into(), Value::Float(p.config.view.y[0])),
                ("y_max".into(), Value::Float(p.config.view.y[1])),
                ("revision".into(), Value::Int(p.revision as i64)),
                ("parameter_revision".into(), Value::Int(p.parameters as i64)),
            ]));
        }
        let mut config = p.config;
        match operation {
            HostOperation::UiPlotSetViewport
            | HostOperation::UiPlotSetXRange
            | HostOperation::UiPlotSetYRange => {
                if !matches!(name(args, "policy")?, "contain" | "exact") {
                    return invalid();
                }
                match operation {
                    HostOperation::UiPlotSetViewport => {
                        config.view = display::View {
                            x: [number(args, "x_min")?, number(args, "x_max")?],
                            y: [number(args, "y_min")?, number(args, "y_max")?],
                        };
                    }
                    HostOperation::UiPlotSetXRange => {
                        config.view.x = [number(args, "min")?, number(args, "max")?]
                    }
                    _ => config.view.y = [number(args, "min")?, number(args, "max")?],
                }
                if name(args, "policy")? == "exact"
                    && display::normalize(config.view, config.aspect, p.pixel_size)
                        .map_err(|_| RuntimeUiHostError::InvalidValue)?
                        != config.view
                {
                    return invalid();
                }
            }
            HostOperation::UiPlotSetNavigation => {
                config.pan = axes(name(args, "pan_axes")?)?;
                config.zoom = axes(name(args, "zoom_axes")?)?;
                config.aspect = aspect(name(args, "aspect")?)?;
            }
            HostOperation::UiPlotResetView => config = p.initial,
            HostOperation::UiPlotFit => {
                let mode = name(args, "mode")?;
                let padding = number(args, "padding")?;
                if !matches!(mode, "both" | "y" | "annotations") || !(0.0..=1.0).contains(&padding)
                {
                    return invalid();
                }
                let mut bounds = [
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ];
                for c in p.curves.values().filter(|c| c.visible && c.job.is_none()) {
                    let mut matched_in_view = false;
                    for point in c.geometry.segments.iter().flatten() {
                        if point.x >= p.config.view.x[0] && point.x <= p.config.view.x[1] {
                            matched_in_view = true;
                            bounds[0] = bounds[0].min(point.x);
                            bounds[1] = bounds[1].max(point.x);
                            bounds[2] = bounds[2].min(point.y);
                            bounds[3] = bounds[3].max(point.y);
                        }
                    }
                    if !matched_in_view {
                        for point in c.geometry.segments.iter().flatten() {
                            bounds[0] = bounds[0].min(point.x);
                            bounds[1] = bounds[1].max(point.x);
                            bounds[2] = bounds[2].min(point.y);
                            bounds[3] = bounds[3].max(point.y);
                        }
                    }
                }
                if mode == "annotations" {
                    bounds = [
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                        f64::NEG_INFINITY,
                    ];
                    for item in p.annotations.iter().chain(p.named_annotations.values()) {
                        let point = match item {
                            display::Annotation::Point { position, .. } => *position,
                            display::Annotation::Vertical { x, .. } => PlotPoint::new(
                                *x,
                                p.config.view.y[0] * 0.5 + p.config.view.y[1] * 0.5,
                            ),
                            display::Annotation::Horizontal { y, .. } => PlotPoint::new(
                                p.config.view.x[0] * 0.5 + p.config.view.x[1] * 0.5,
                                *y,
                            ),
                        };
                        bounds[0] = bounds[0].min(point.x);
                        bounds[1] = bounds[1].max(point.x);
                        bounds[2] = bounds[2].min(point.y);
                        bounds[3] = bounds[3].max(point.y);
                    }
                }
                let available = bounds.iter().all(|v| v.is_finite());
                if available {
                    let expand = |lo: f64, hi: f64| {
                        let half = ((hi - lo) * 0.5).max(0.5) * (1. + padding);
                        let mid = lo * 0.5 + hi * 0.5;
                        [mid - half, mid + half]
                    };
                    if mode != "y" {
                        config.view.x = expand(bounds[0], bounds[1]);
                    }
                    config.view.y = expand(bounds[2], bounds[3]);
                }
                let changed = p.accept(config, "programmatic")?;
                let mut result = p.response(changed);
                result.insert("available".into(), Value::Bool(available));
                return Ok(result);
            }
            HostOperation::UiPlotSetCurveVisible => {
                let series: PlotSeriesId = name(args, "series")?
                    .parse()
                    .map_err(|_| RuntimeUiHostError::InvalidValue)?;
                let Some(Value::Bool(visible)) = args.get("visible") else {
                    return invalid();
                };
                let c = p
                    .curves
                    .get_mut(&series)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                let changed = c.visible != *visible;
                c.visible = *visible;
                c.dirty |= changed;
                return Ok(HostValues::from([("changed".into(), Value::Bool(changed))]));
            }
            HostOperation::UiPlotSetAnnotations => {
                let expected = integer(args, "expected_parameter_revision")?;
                if expected < 0 {
                    return invalid();
                }
                let items = decode_annotations(&args["items"])?;
                if expected != 0 && expected as u64 != p.parameters {
                    return Ok(boolean(false));
                }
                p.annotations = items;
                p.annotations_pending = expected == 0;
                p.dirty = true;
                return Ok(boolean(true));
            }
            HostOperation::UiPlotUpsertPoint => {
                let (Value::Text(id) | Value::Str(id)) = args.get("id").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let (Value::Text(label) | Value::Str(label)) = args.get("label").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let x = number(args, "x")?;
                let y = number(args, "y")?;
                let Value::Color(c) = args.get("color").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                if id.is_empty()
                    || id.len() > 128
                    || label.len() > 256
                    || x.abs() > 1e150
                    || y.abs() > 1e150
                    || c.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                {
                    return invalid();
                }
                if !p.named_annotations.contains_key(id.as_str()) && p.named_annotations.len() >= 64
                {
                    return Err(RuntimeUiHostError::Budget);
                }
                p.named_annotations.insert(
                    id.clone(),
                    display::Annotation::Point {
                        position: PlotPoint::new(x, y),
                        label: label.clone(),
                        color: color(*c),
                    },
                );
                p.dirty = true;
                return Ok(boolean(true));
            }
            HostOperation::UiPlotUpsertLine => {
                let (Value::Text(id) | Value::Str(id)) = args.get("id").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let (Value::Text(label) | Value::Str(label)) = args.get("label").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let Value::Bool(vertical) = args.get("vertical").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let v = number(args, "value")?;
                let Value::Color(c) = args.get("color").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                if id.is_empty()
                    || id.len() > 128
                    || label.len() > 256
                    || v.abs() > 1e150
                    || c.iter().any(|f| !f.is_finite() || !(0.0..=1.0).contains(f))
                {
                    return invalid();
                }
                if !p.named_annotations.contains_key(id.as_str()) && p.named_annotations.len() >= 64
                {
                    return Err(RuntimeUiHostError::Budget);
                }
                let ann = if *vertical {
                    display::Annotation::Vertical {
                        x: v,
                        label: label.clone(),
                        color: color(*c),
                    }
                } else {
                    display::Annotation::Horizontal {
                        y: v,
                        label: label.clone(),
                        color: color(*c),
                    }
                };
                p.named_annotations.insert(id.clone(), ann);
                p.dirty = true;
                return Ok(boolean(true));
            }
            HostOperation::UiPlotRemoveAnnotation => {
                let (Value::Text(id) | Value::Str(id)) = args.get("id").ok_or(RuntimeUiHostError::InvalidValue)? else {
                    return invalid();
                };
                let removed = p.named_annotations.remove(id.as_str()).is_some();
                if removed {
                    p.dirty = true;
                }
                return Ok(HostValues::from([("removed".into(), Value::Bool(removed))]));
            }
            HostOperation::UiPlotClearAnnotations => {
                let cleared = !p.named_annotations.is_empty() || !p.annotations.is_empty();
                p.named_annotations.clear();
                p.annotations.clear();
                if cleared {
                    p.dirty = true;
                }
                return Ok(HostValues::from([("cleared".into(), Value::Bool(cleared))]));
            }
            HostOperation::UiPlotAppendTracePoint => {
                let series: PlotSeriesId = name(args, "trace")?
                    .parse()
                    .map_err(|_| RuntimeUiHostError::InvalidValue)?;
                if !p.curves.contains_key(&series) {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                let expected = integer(args, "expected_parameter_revision")?;
                let segment = integer(args, "segment")?;
                let lifetime = number(args, "lifetime")?;
                let point = PlotPoint::new(number(args, "x")?, number(args, "y")?);
                if expected < 0
                    || segment < 0
                    || !(0.0..=86400.).contains(&lifetime)
                    || point.x.abs() > 1e150
                    || point.y.abs() > 1e150
                {
                    return invalid();
                }
                if expected != 0 && expected as u64 != p.parameters {
                    return Ok(boolean(false));
                }
                let trace = p.traces.entry(series).or_default();
                // Coalesce updates until the complete parameter snapshot commits.
                trace.pending = Some((
                    TracePoint {
                        point,
                        segment,
                        expires: (lifetime > 0.).then(|| Duration::from_secs_f64(lifetime)),
                        pending: true,
                    },
                    expected,
                ));
                return Ok(boolean(true));
            }
            HostOperation::UiPlotClearTrace => {
                let series: PlotSeriesId = name(args, "trace")?
                    .parse()
                    .map_err(|_| RuntimeUiHostError::InvalidValue)?;
                if !p.curves.contains_key(&series) {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                let changed = p.traces.remove(&series).is_some();
                if changed {
                    record
                        .driver
                        .project_plot(node, |w| {
                            display::set_trace(w, &series.to_string(), Color32::white(), None)
                        })
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                }
                return Ok(HostValues::from([("changed".into(), Value::Bool(changed))]));
            }
            _ => return Err(RuntimeUiHostError::Unsupported),
        }
        let changed = p.accept(config, "programmatic")?;
        Ok(p.response(changed))
    }
}
struct AnnotationSchema {
    annotations_ty: blueprint::TypeKey,
    annotation_ty: blueprint::TypeKey,
    annotation_kind_ty: blueprint::TypeKey,
    field_x: blueprint_definition::FieldId,
    field_y: blueprint_definition::FieldId,
    field_label: blueprint_definition::FieldId,
    field_color: blueprint_definition::FieldId,
    field_kind: blueprint_definition::FieldId,
    variant_point: blueprint_definition::VariantId,
    variant_vertical: blueprint_definition::VariantId,
    variant_horizontal: blueprint_definition::VariantId,
}

fn annotation_schema() -> Result<&'static AnnotationSchema> {
    use blueprint_definition::function_library::{derive_type_field_id, derive_type_variant_id};
    static SCHEMA: std::sync::OnceLock<Option<AnnotationSchema>> = std::sync::OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            let ns = plot_protocol::source().identity().namespace;
            Some(AnnotationSchema {
                annotations_ty: plot_protocol::type_key("annotations").ok()?,
                annotation_ty: plot_protocol::type_key("annotation").ok()?,
                annotation_kind_ty: plot_protocol::type_key("annotation_kind").ok()?,
                field_x: derive_type_field_id(ns, "annotation", "x").ok()?,
                field_y: derive_type_field_id(ns, "annotation", "y").ok()?,
                field_label: derive_type_field_id(ns, "annotation", "label").ok()?,
                field_color: derive_type_field_id(ns, "annotation", "color").ok()?,
                field_kind: derive_type_field_id(ns, "annotation", "kind").ok()?,
                variant_point: derive_type_variant_id(ns, "annotation_kind", "point").ok()?,
                variant_vertical: derive_type_variant_id(ns, "annotation_kind", "vertical").ok()?,
                variant_horizontal: derive_type_variant_id(ns, "annotation_kind", "horizontal")
                    .ok()?,
            })
        })
        .as_ref()
        .ok_or(RuntimeUiHostError::InvalidValue)
}

fn decode_annotations(value: &Value) -> Result<Vec<display::Annotation>> {
    let schema = annotation_schema()?;
    let Value::Array(list) = value else {
        return invalid();
    };
    if list.ty() != &schema.annotations_ty || list.items().len() > 128 {
        return invalid();
    }
    let mut bytes = 0;
    let mut result = Vec::with_capacity(list.items().len());
    for item in list.items() {
        let Value::Struct(item) = item else {
            return invalid();
        };
        if item.ty() != &schema.annotation_ty || item.fields().len() != 5 {
            return invalid();
        }
        let fields = item.fields();
        let Some(Value::Float(x)) = fields.get(&schema.field_x) else {
            return invalid();
        };
        let Some(Value::Float(y)) = fields.get(&schema.field_y) else {
            return invalid();
        };
        let Some(Value::Str(label)) = fields.get(&schema.field_label) else {
            return invalid();
        };
        let Some(Value::Color(c)) = fields.get(&schema.field_color) else {
            return invalid();
        };
        let Some(Value::Enum(kind)) = fields.get(&schema.field_kind) else {
            return invalid();
        };
        bytes += label.len() + 128;
        if !x.is_finite()
            || !y.is_finite()
            || x.abs() > 1e150
            || y.abs() > 1e150
            || label.len() > 256
            || bytes > 32768
            || c.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || kind.ty() != &schema.annotation_kind_ty
        {
            return invalid();
        }
        let label = label.clone();
        let color = color(*c);
        let variant = kind.variant();
        result.push(if variant == schema.variant_point {
            display::Annotation::Point {
                position: PlotPoint::new(*x, *y),
                label,
                color,
            }
        } else if variant == schema.variant_vertical {
            display::Annotation::Vertical {
                x: *x,
                label,
                color,
            }
        } else if variant == schema.variant_horizontal {
            display::Annotation::Horizontal {
                y: *y,
                label,
                color,
            }
        } else {
            return invalid();
        });
    }
    Ok(result)
}
impl RuntimeUiHost {
    /// Synchronize declarative `UiPropertyBinding` entries for every mounted UI
    /// instance whose Blueprint event queue is idle.
    pub fn pump_property_bindings(&mut self, session: &RunSession) -> Result<()> {
        use cell_ui::binding::{UiBindableProperty, UiBindingSource, format_bound_number};
        if session.observe().state == RunState::Paused {
            return Ok(());
        }
        for record in self.ui.values_mut() {
            let Some(instance) = record.instance else {
                continue;
            };
            if record.close_pending || record.driver.property_bindings().is_empty() {
                continue;
            }
            let observation = session
                .observe_instance(instance)
                .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
            if observation.faulted || observation.tasks > 0 || observation.queued_events > 0 {
                continue;
            }
            let bindings = record.driver.property_bindings().to_vec();
            for binding in bindings {
                let val = match &binding.source {
                    UiBindingSource::Variable { variable } => {
                        session.variable(instance, *variable).ok()
                    }
                    UiBindingSource::PureFunction { function, output } => {
                        session.eval_pure_function(instance, *function, *output).ok()
                    }
                };
                let Some(val) = val else {
                    continue;
                };
                match binding.property {
                    UiBindableProperty::Text => {
                        let text = match &val {
                            Value::Float(f) => {
                                format_bound_number(*f, binding.format.as_deref())
                            }
                            Value::Int(i) => {
                                format_bound_number(*i as f64, binding.format.as_deref())
                            }
                            Value::Text(s) | Value::Str(s) => s.clone(),
                            other => other.to_string_lossy(),
                        };
                        let _ = record.driver.set_text(binding.target, &text);
                    }
                    UiBindableProperty::Value => {
                        if let Ok(ui_val) = super::to_ui_value(&val) {
                            let _ = record.driver.set_value(binding.target, ui_val);
                        }
                    }
                    UiBindableProperty::Visible => {
                        if let Some(Value::Bool(vis)) = val.cast_to(&ValueType::Bool) {
                            let _ = record.driver.set_visible(binding.target, vis);
                        }
                    }
                    UiBindableProperty::Enabled => {
                        if let Some(Value::Bool(en)) = val.cast_to(&ValueType::Bool) {
                            let _ = record.driver.set_enabled(binding.target, en);
                        }
                    }
                    UiBindableProperty::Class => {
                        let cls = match &val {
                            Value::Text(s) | Value::Str(s) => s.clone(),
                            other => other.to_string_lossy(),
                        };
                        let _ = record.driver.set_class(binding.target, &cls);
                    }
                }
            }
        }
        Ok(())
    }

    /// Called after the ordinary RunSession tick. It only schedules bounded VM
    /// work; it never nests a tick or compiles author code during a frame.
    pub fn pump_plots(&mut self, session: &mut RunSession) -> Result<()> {
        self.pump_property_bindings(session)?;
        if session.observe().state == RunState::Paused {
            return Ok(());
        }
        let now = session.observe().active_time;
        let mut waiting = Vec::new();
        for (owner, record) in &mut self.ui {
            let epoch = record.driver.plot_projection_epoch();
            for p in record.plots.values_mut() {
                if p.projection_epoch != epoch {
                    p.projection_epoch = epoch;
                    p.dirty = true;
                    for c in p.curves.values_mut() {
                        c.dirty = true;
                    }
                    for t in p.traces.values_mut() {
                        t.dirty = true;
                    }
                }
            }
            let Some(instance) = record.instance else {
                for (node, p) in &mut record.plots {
                    let pixels = record.driver.plot_pixels(*node).unwrap_or_default();
                    if pixels != p.pixel_size {
                        p.pixel_size = pixels;
                        let config = p.config;
                        p.accept(config, "resize")?;
                    }
                    if p.dirty {
                        record
                            .driver
                            .project_plot(*node, |w| display::apply_view(w, p.config))
                            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        p.dirty = false;
                    }
                    p.events.clear();
                }
                continue;
            };
            let mounted = !record.close_pending && record.mount_generation().is_some();
            let observation = session
                .observe_instance(instance)
                .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
            // A handler may yield between coefficient writes. Do not freeze a
            // half-written tuple. Retain the last presentation with an explicit
            // Sampling badge until the complete replacement is ready.
            // UI handlers publish a snapshot after their event queue quiesces.
            let editing = observation.tasks > 0 || observation.queued_events > 0;
            for (node, p) in &mut record.plots {
                if editing && !observation.faulted {
                    let shown = mounted && record.driver.plot_visible(*node);
                    for c in p.curves.values_mut() {
                        if !shown || !c.visible {
                            if let Some(mut job) = c.job.take() {
                                let _ = job.cancel(session, &mut cell_runtime::NullHost);
                            }
                        } else {
                            // An unrelated UI handler must not repeatedly cancel a numeric job.
                            // Consume reliable results to release VM reservations, but publish only
                            // after the ordinary event queue has produced an atomic parameter tuple.
                            if let Some(job) = &mut c.job {
                                job.poll(session);
                            }
                            c.editing_status.get_or_insert_with(|| c.status.clone());
                            if !matches!(c.status, display::Status::Sampling) {
                                c.status = display::Status::Sampling;
                                c.dirty = true;
                            }
                        }
                        if c.dirty {
                            let b = &c.binding;
                            record
                                .driver
                                .project_plot(*node, |w| {
                                    display::set_curve(
                                        w,
                                        &b.id.to_string(),
                                        &b.label,
                                        color(b.color),
                                        c.geometry.clone(),
                                        c.visible,
                                        c.status.clone(),
                                    )?;
                                    display::set_curve_style(
                                        w,
                                        &b.id.to_string(),
                                        b.stroke_width,
                                        map_line_style(b.line_style),
                                    )
                                })
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                            c.dirty = false;
                        }
                    }
                    // Keep the last completed annotations together with the preview curve.
                    // The authoritative view still follows each accepted navigation intent.
                    record
                        .driver
                        .project_plot(*node, |w| display::apply_view(w, p.config))
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                    p.dirty = true;
                    continue;
                }
                let visible = mounted && !observation.faulted && record.driver.plot_visible(*node);
                let pixel_size = record.driver.plot_pixels(*node).unwrap_or_default();
                let pixels = [
                    pixel_size.x.max(0.).round() as u32,
                    pixel_size.y.max(0.).round() as u32,
                ];
                let resized = p.pixel_size != pixel_size;
                if resized {
                    p.pixels = pixels;
                    p.pixel_size = pixel_size;
                    let config = p.config;
                    p.accept(config, "resize")?;
                }
                let snapshots = p
                    .curves
                    .values()
                    .map(|c| {
                        c.binding
                            .parameters
                            .iter()
                            .map(|(port, var)| {
                                let value = session
                                    .variable(instance, *var)
                                    .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                                if !matches!(value,Value::Float(v) if v.is_finite()) {
                                    return Err(RuntimeUiHostError::InvalidValue);
                                }
                                Ok((*port, value))
                            })
                            .collect::<Result<NamedValues>>()
                    })
                    .collect::<Result<Vec<_>>>()?;
                let parameters_changed = p
                    .curves
                    .values()
                    .zip(&snapshots)
                    .any(|(c, s)| c.parameters.as_ref() != Some(s));
                if parameters_changed {
                    p.parameters = next(p.parameters)?;
                    if !p.annotations_pending {
                        p.annotations.clear();
                        p.dirty = true;
                    }
                }
                p.annotations_pending = false;
                for ((id, c), snapshot) in p.curves.iter_mut().zip(snapshots) {
                    let stale = resized
                        || parameters_changed
                        || c.view_revision != p.revision
                        || c.pixels != pixels;
                    c.view_revision = p.revision;
                    c.pixels = pixels;
                    if let Some(previous) = c.editing_status.take() {
                        if !stale {
                            c.status = previous;
                            c.dirty = true;
                        }
                    }
                    if stale || !visible || !c.visible {
                        if let Some(mut job) = c.job.take() {
                            // Qualified numeric functions exclude Host work. Cancellation
                            // cannot own tasks or effects requiring an application adapter.
                            let _ = job.cancel(session, &mut cell_runtime::NullHost);
                        }
                        if stale {
                            c.status = display::Status::Sampling;
                            c.dirty = true;
                            c.retries = 0;
                        }
                    }
                    if observation.faulted {
                        c.geometry = Arc::new(SampledCurve::default());
                        c.status = display::Status::Error("Blueprint instance faulted".into());
                        c.dirty = true;
                    }
                    c.parameters = Some(snapshot.clone());
                    if !visible || !c.visible || pixels.contains(&0) {
                        continue;
                    }
                    if let Some(job) = &mut c.job {
                        job.poll(session);
                    }
                    if let Some(result) = c.job.as_ref().and_then(|j| j.result()).cloned() {
                        match result {
                            Ok(curve) => {
                                c.status = if curve.limited {
                                    display::Status::Limited
                                } else {
                                    display::Status::Ready
                                };
                                c.geometry = curve;
                            }
                            Err(e) => {
                                c.geometry = Arc::new(SampledCurve::default());
                                c.status = display::Status::Error(e.to_string());
                            }
                        }
                        c.job = None;
                        c.dirty = true;
                    }
                    if c.job.is_none() && matches!(c.status, display::Status::Sampling) {
                        let selector = NumericFunctionSelector {
                            function: c.binding.function,
                            x: c.binding.x,
                            y: c.binding.y,
                            valid: c.binding.valid,
                        };
                        let plan = session
                            .numeric_function(instance, selector)
                            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                        p.generation = next(p.generation)?;
                        let vis_x = if let Some(domain) = c.binding.domain {
                            [
                                p.config.view.x[0].max(domain[0]),
                                p.config.view.x[1].min(domain[1]),
                            ]
                        } else {
                            p.config.view.x
                        };
                        if vis_x[0] >= vis_x[1] {
                            c.geometry = Arc::new(SampledCurve::default());
                            c.status = display::Status::Ready;
                            c.dirty = true;
                            continue;
                        }
                        // 左右各扩展 50% 屏宽过采样（受定义域与有限范围约束），与内置 Plot 采样对齐，
                        // 消除左右平移时未覆盖边界触发面积填充断崖闪动。
                        let vis_span = p.config.view.x[1] - p.config.view.x[0];
                        let overscan_pad = vis_span * 0.5;
                        let mut sample_x = [
                            (p.config.view.x[0] - overscan_pad).max(-1e150),
                            (p.config.view.x[1] + overscan_pad).min(1e150),
                        ];
                        if let Some(domain) = c.binding.domain {
                            sample_x = [sample_x[0].max(domain[0]), sample_x[1].min(domain[1])];
                        }
                        if !sample_x[0].is_finite()
                            || !sample_x[1].is_finite()
                            || sample_x[0] >= sample_x[1]
                        {
                            sample_x = vis_x;
                        }
                        let sample_span = sample_x[1] - sample_x[0];
                        let width_scale = if vis_span > 0. {
                            (sample_span / vis_span).clamp(1.0, 2.5)
                        } else {
                            1.0
                        };
                        let config = SamplingConfig {
                            x: sample_x,
                            y: p.config.view.y,
                            pixels: [pixels[0] as f64 * width_scale, pixels[1] as f64],
                            max_evaluations: (128.0 * width_scale).round() as usize,
                            tolerance: 0.3,
                            ..Default::default()
                        };
                        let tag = CurveGeneration {
                            instance,
                            generation: p.generation,
                            parameters: p.parameters,
                            view: p.revision,
                            pixels,
                        };
                        c.job = Some(
                            BlueprintCurveJob::new(
                                tag,
                                plan,
                                snapshot,
                                config,
                                CurveBudget::default(),
                            )
                            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?,
                        );
                    }
                    if c.job.as_ref().is_some_and(|j| !j.is_pending()) {
                        waiting.push((*owner, *node, *id));
                    }
                }
                if p.dirty {
                    let config = p.config;
                    let refreshing = p
                        .curves
                        .values()
                        .any(|c| c.visible && matches!(c.status, display::Status::Sampling));
                    let mut items = p.static_annotations.clone();
                    items.extend(p.annotations.iter().cloned());
                    items.extend(p.named_annotations.values().cloned());
                    record
                        .driver
                        .project_plot(*node, |w| {
                            display::apply_view(w, config)?;
                            if refreshing {
                                Ok(())
                            } else {
                                display::set_annotations(w, items)
                            }
                        })
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                    p.dirty = refreshing;
                }
                for c in p.curves.values_mut().filter(|c| c.dirty) {
                    let b = &c.binding;
                    record
                        .driver
                        .project_plot(*node, |w| {
                            display::set_curve(
                                w,
                                &b.id.to_string(),
                                &b.label,
                                color(b.color),
                                c.geometry.clone(),
                                c.visible,
                                c.status.clone(),
                            )?;
                            display::set_curve_style(
                                w,
                                &b.id.to_string(),
                                b.stroke_width,
                                map_line_style(b.line_style),
                            )
                        })
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                    c.dirty = false;
                }
                for (id, trace) in &mut p.traces {
                    if let Some((point, expected)) = trace.pending.take() {
                        if (expected == 0 || expected as u64 == p.parameters)
                            && trace.last_revision != Some(p.parameters)
                        {
                            if trace.points.len() == 2048 {
                                trace.points.pop_front();
                            }
                            trace.points.push_back(point);
                            trace.last_revision = Some(p.parameters);
                            trace.dirty = true;
                        }
                    }
                    for point in &mut trace.points {
                        if point.pending {
                            point.expires = point.expires.and_then(|d| now.checked_add(d));
                            point.pending = false;
                        }
                    }
                    let before = trace.points.len();
                    trace
                        .points
                        .retain(|point| point.expires.is_none_or(|d| d > now));
                    trace.dirty |= trace.points.len() != before;
                    if trace.dirty {
                        let mut segments: Vec<Vec<PlotPoint>> = Vec::new();
                        let mut last = None;
                        for point in &trace.points {
                            match segments.last_mut() {
                                Some(segment) if last == Some(point.segment) => {
                                    segment.push(point.point);
                                }
                                _ => {
                                    last = Some(point.segment);
                                    segments.push(vec![point.point]);
                                }
                            }
                        }
                        let curve = Arc::new(SampledCurve {
                            segments,
                            ..Default::default()
                        });
                        let rgba = p.curves[id].binding.color;
                        record
                            .driver
                            .project_plot(*node, |w| {
                                display::set_trace(w, &id.to_string(), color(rgba), Some(curve))
                            })
                            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        trace.dirty = false;
                    }
                }
                let events = std::mem::take(&mut p.events);
                for (view, revision, reason, interaction) in events {
                    let target = LocalSource {
                        owner: record.source,
                        kind: ObjectKind::UiWidget,
                        object: node.into_raw(),
                    };
                    let mut values = NamedValues::new();
                    for route in session
                        .host_event_routes(instance, "plot.viewport_changed", Some(target))
                        .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?
                    {
                        for parameter in route.parameters {
                            let value = match parameter.name.as_str() {
                                "x_min" => Value::Float(view.x[0]),
                                "x_max" => Value::Float(view.x[1]),
                                "y_min" => Value::Float(view.y[0]),
                                "y_max" => Value::Float(view.y[1]),
                                "revision" => Value::Int(revision as i64),
                                "reason" => Value::Name(reason.into()),
                                "interaction" => Value::Int(interaction as i64),
                                _ => return invalid(),
                            };
                            if value.value_type() != parameter.ty {
                                return invalid();
                            }
                            values.insert(parameter.id, value);
                        }
                    }
                    session
                        .invalidate_host_state(instance)
                        .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                    session
                        .emit_host_event(instance, "plot.viewport_changed", Some(target), values)
                        .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                }
            }
        }
        // Rotate across all owners/series. Consume every completed wave before
        // any resubmission, so a large first curve cannot monopolize capacity.
        if !waiting.is_empty() {
            let offset = self.plot_cursor % waiting.len();
            waiting.rotate_left(offset);
            self.plot_cursor = (offset + 1) % waiting.len();
            for (owner, node, id) in waiting {
                let Some(c) = self
                    .ui
                    .get_mut(&owner)
                    .and_then(|record| record.plots.get_mut(&node))
                    .and_then(|plot| plot.curves.get_mut(&id))
                else {
                    continue;
                };
                if let Some(job) = &mut c.job {
                    match job.try_start_wave(session) {
                        Ok(_) => c.retries = 0,
                        Err(error) => {
                            c.retries = c.retries.saturating_add(1);
                            let capacity = error.kind == cell_runtime::RuntimeErrorKind::Budget
                                && (error.message.contains("capacity")
                                    || error.message.contains("reservation"));
                            if !capacity || c.retries > 600 {
                                let _ = job.cancel(session, &mut cell_runtime::NullHost);
                                c.job = None;
                                c.status = display::Status::Error(error.to_string());
                                c.dirty = true;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
