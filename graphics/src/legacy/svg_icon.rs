use std::fmt;
use std::str::FromStr;

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use svgtypes_legacy::{PathParser, PathSegment};

use math::color::Color32;
use math::core::Vec2;
use math::path::{Path, PathBuilder};
use math::stroke::LineCap;

#[derive(Clone, Debug)]
pub struct SvgIcon {
    view_box: SvgViewBox,
    paths: Vec<SvgPath>,
}

impl SvgIcon {
    pub fn parse(source: &str) -> Result<Self, SvgIconError> {
        if source.len() > 1_048_576 {
            return Err(SvgIconError::Geometry(
                math::path::PathError::BudgetExceeded,
            ));
        }
        let mut reader = Reader::from_str(source);
        reader.config_mut().trim_text(true);
        let mut buf = Vec::new();

        let mut view_box: Option<SvgViewBox> = None;
        let mut width: Option<f32> = None;
        let mut height: Option<f32> = None;
        let mut defaults = SvgStyleDefaults::default();
        let mut paths = Vec::new();

        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    if e.name().as_ref() == b"svg" {
                        parse_svg_attributes(
                            &mut view_box,
                            &mut width,
                            &mut height,
                            &mut defaults,
                            &e,
                        )?;
                    } else if e.name().as_ref() == b"path"
                        && let Some(path) = parse_path_element(&e, &defaults)?
                    {
                        paths.push(path);
                    }
                }
                Ok(Event::Empty(e)) => {
                    if e.name().as_ref() == b"path"
                        && let Some(path) = parse_path_element(&e, &defaults)?
                    {
                        paths.push(path);
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(err) => return Err(SvgIconError::Xml(err)),
            }
        }

        let view_box = match view_box {
            Some(view_box) => view_box,
            None => {
                let width = width.ok_or(SvgIconError::MissingViewBox)?;
                let height = height.ok_or(SvgIconError::MissingViewBox)?;
                SvgViewBox {
                    min: Vec2::ZERO,
                    size: Vec2::new(width, height),
                }
            }
        };

        if !view_box.min.x.is_finite()
            || !view_box.min.y.is_finite()
            || !view_box.size.x.is_finite()
            || !view_box.size.y.is_finite()
            || view_box.size.x <= 0.0
            || view_box.size.y <= 0.0
        {
            return Err(SvgIconError::InvalidViewBox);
        }

        Ok(Self { view_box, paths })
    }

    pub fn view_box(&self) -> SvgViewBox {
        self.view_box
    }

    pub fn paths(&self) -> &[SvgPath] {
        &self.paths
    }
}

impl FromStr for SvgIcon {
    type Err = SvgIconError;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Self::parse(source)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SvgViewBox {
    pub min: Vec2,
    pub size: Vec2,
}

#[derive(Clone, Debug)]
pub struct SvgPath {
    path: Path,
    fill: Option<Color32>,
    stroke: Option<SvgStroke>,
}

impl SvgPath {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn fill(&self) -> Option<Color32> {
        self.fill
    }

    pub fn stroke(&self) -> Option<&SvgStroke> {
        self.stroke.as_ref()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SvgStroke {
    pub color: Color32,
    pub width: f32,
    pub line_cap: LineCap,
}

#[derive(Debug)]
pub enum SvgIconError {
    Xml(quick_xml::Error),
    ParseFloat(std::num::ParseFloatError),
    Hex(math::color::HexColorError),
    Path(svgtypes_legacy::Error),
    MissingViewBox,
    InvalidViewBox,
    Geometry(math::path::PathError),
}

impl fmt::Display for SvgIconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SvgIconError::Geometry(err) => write!(f, "{err}"),
            SvgIconError::Xml(err) => write!(f, "XML parse error: {err}"),
            SvgIconError::ParseFloat(err) => write!(f, "Float parse error: {err}"),
            SvgIconError::Hex(err) => write!(f, "Color parse error: {err}"),
            SvgIconError::Path(err) => write!(f, "Path parse error: {err}"),
            SvgIconError::MissingViewBox => write!(f, "SVG viewBox or explicit size is required"),
            SvgIconError::InvalidViewBox => {
                write!(f, "SVG viewBox size must be finite and positive")
            }
        }
    }
}

impl std::error::Error for SvgIconError {}

impl From<std::num::ParseFloatError> for SvgIconError {
    fn from(value: std::num::ParseFloatError) -> Self {
        Self::ParseFloat(value)
    }
}

impl From<math::color::HexColorError> for SvgIconError {
    fn from(value: math::color::HexColorError) -> Self {
        Self::Hex(value)
    }
}

impl From<svgtypes_legacy::Error> for SvgIconError {
    fn from(value: svgtypes_legacy::Error) -> Self {
        Self::Path(value)
    }
}

#[derive(Clone, Debug, Default)]
struct FillAttributes {
    color: Option<Color32>,
    opacity: Option<f32>,
    disabled: bool,
}

#[derive(Clone, Debug, Default)]
struct StrokeAttributes {
    color: Option<Color32>,
    opacity: Option<f32>,
    width: Option<f32>,
    line_cap: Option<LineCap>,
    disabled: bool,
}

#[derive(Clone, Debug, Default)]
struct SvgStyleDefaults {
    fill: FillAttributes,
    stroke: StrokeAttributes,
}

fn parse_svg_attributes(
    view_box: &mut Option<SvgViewBox>,
    width: &mut Option<f32>,
    height: &mut Option<f32>,
    defaults: &mut SvgStyleDefaults,
    element: &quick_xml::events::BytesStart<'_>,
) -> Result<(), SvgIconError> {
    for attr in element.attributes() {
        let attr = attr.map_err(|err| SvgIconError::Xml(err.into()))?;
        let key = attr.key.as_ref();
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(SvgIconError::Xml)?;
        let value = value.as_ref();
        match key {
            b"viewBox" => {
                let vb = parse_view_box(value)?;
                *view_box = Some(vb);
            }
            b"width" => {
                *width = Some(parse_length(value)?);
            }
            b"height" => {
                *height = Some(parse_length(value)?);
            }
            b"fill" => parse_fill_attribute(value, &mut defaults.fill)?,
            b"fill-opacity" => {
                defaults.fill.opacity = Some(parse_opacity(value)?);
            }
            b"stroke" => parse_stroke_attribute(value, &mut defaults.stroke)?,
            b"stroke-width" => {
                defaults.stroke.width = Some(parse_length(value)?);
            }
            b"stroke-opacity" => {
                defaults.stroke.opacity = Some(parse_opacity(value)?);
            }
            b"stroke-linecap" => {
                defaults.stroke.line_cap = parse_line_cap(value);
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_path_element(
    element: &quick_xml::events::BytesStart<'_>,
    defaults: &SvgStyleDefaults,
) -> Result<Option<SvgPath>, SvgIconError> {
    let mut data: Option<String> = None;
    let mut fill = FillAttributes::default();
    let mut stroke = StrokeAttributes::default();

    for attr in element.attributes() {
        let attr = attr.map_err(|err| SvgIconError::Xml(err.into()))?;
        let key = attr.key.as_ref();
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(SvgIconError::Xml)?;
        let value = value.as_ref();
        match key {
            b"d" => data = Some(value.to_owned()),
            b"fill" => parse_fill_attribute(value, &mut fill)?,
            b"fill-opacity" => fill.opacity = Some(parse_opacity(value)?),
            b"stroke" => parse_stroke_attribute(value, &mut stroke)?,
            b"stroke-opacity" => stroke.opacity = Some(parse_opacity(value)?),
            b"stroke-width" => stroke.width = Some(parse_length(value)?),
            b"stroke-linecap" => stroke.line_cap = parse_line_cap(value),
            _ => {}
        }
    }

    let Some(data) = data else {
        return Ok(None);
    };
    if data.trim().is_empty() {
        return Ok(None);
    }

    let path = parse_svg_path(&data)?;

    let fill_color = resolve_fill(&fill, &defaults.fill);
    let stroke_style = resolve_stroke(&stroke, &defaults.stroke);

    Ok(Some(SvgPath {
        path,
        fill: fill_color,
        stroke: stroke_style,
    }))
}

fn parse_svg_path(data: &str) -> Result<Path, SvgIconError> {
    let mut builder = PathBuilder::new();
    let mut current = Vec2::ZERO;
    let mut subpath_start = Vec2::ZERO;
    let mut last_cubic_ctrl = None;
    let mut last_quad_ctrl = None;

    for segment in PathParser::from(data) {
        let segment = segment?;
        match segment {
            PathSegment::MoveTo { abs, x, y } => {
                let point = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.move_to(point);
                current = point;
                subpath_start = point;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            PathSegment::LineTo { abs, x, y } => {
                let point = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.line_to(point);
                current = point;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            PathSegment::HorizontalLineTo { abs, x } => {
                let x = if abs { x as f32 } else { current.x + x as f32 };
                let point = Vec2::new(x, current.y);
                builder = builder.line_to(point);
                current = point;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            PathSegment::VerticalLineTo { abs, y } => {
                let y = if abs { y as f32 } else { current.y + y as f32 };
                let point = Vec2::new(current.x, y);
                builder = builder.line_to(point);
                current = point;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            PathSegment::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let ctrl0 = if abs {
                    Vec2::new(x1 as f32, y1 as f32)
                } else {
                    current + Vec2::new(x1 as f32, y1 as f32)
                };
                let ctrl1 = if abs {
                    Vec2::new(x2 as f32, y2 as f32)
                } else {
                    current + Vec2::new(x2 as f32, y2 as f32)
                };
                let to = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.cubic_to(ctrl0, ctrl1, to);
                current = to;
                last_cubic_ctrl = Some(ctrl1);
                last_quad_ctrl = None;
            }
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                let ctrl0 = if let Some(prev) = last_cubic_ctrl {
                    current * 2.0 - prev
                } else {
                    current
                };
                let ctrl1 = if abs {
                    Vec2::new(x2 as f32, y2 as f32)
                } else {
                    current + Vec2::new(x2 as f32, y2 as f32)
                };
                let to = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.cubic_to(ctrl0, ctrl1, to);
                current = to;
                last_cubic_ctrl = Some(ctrl1);
                last_quad_ctrl = None;
            }
            PathSegment::Quadratic { abs, x1, y1, x, y } => {
                let ctrl = if abs {
                    Vec2::new(x1 as f32, y1 as f32)
                } else {
                    current + Vec2::new(x1 as f32, y1 as f32)
                };
                let to = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.quadratic_to(ctrl, to);
                current = to;
                last_quad_ctrl = Some(ctrl);
                last_cubic_ctrl = None;
            }
            PathSegment::SmoothQuadratic { abs, x, y } => {
                let ctrl = if let Some(prev) = last_quad_ctrl {
                    current * 2.0 - prev
                } else {
                    current
                };
                let to = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                builder = builder.quadratic_to(ctrl, to);
                current = to;
                last_quad_ctrl = Some(ctrl);
                last_cubic_ctrl = None;
            }
            PathSegment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                let target = if abs {
                    Vec2::new(x as f32, y as f32)
                } else {
                    current + Vec2::new(x as f32, y as f32)
                };
                if [rx, ry, x_axis_rotation, x, y]
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > math::path::MAX_PATH_COORDINATE as f64)
                {
                    return Err(SvgIconError::Geometry(
                        math::path::PathError::InvalidCoordinate,
                    ));
                }
                let arcs = arc_to_cubic_beziers(
                    current,
                    Vec2::new(rx as f32, ry as f32),
                    x_axis_rotation as f32,
                    large_arc,
                    sweep,
                    target,
                );
                if arcs.is_empty() {
                    builder = builder.line_to(target);
                    current = target;
                    last_cubic_ctrl = None;
                } else {
                    for (ctrl0, ctrl1, to) in arcs.iter().copied() {
                        builder = builder.cubic_to(ctrl0, ctrl1, to);
                        current = to;
                    }
                    last_cubic_ctrl = arcs.last().map(|segment| segment.1);
                }
                last_quad_ctrl = None;
            }
            PathSegment::ClosePath { .. } => {
                builder = builder.close();
                current = subpath_start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
        }
    }

    let path = builder.build();
    path.validate().map_err(SvgIconError::Geometry)?;
    Ok(path)
}

fn parse_view_box(value: &str) -> Result<SvgViewBox, SvgIconError> {
    let parts: Vec<&str> = value
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 4 {
        return Err(SvgIconError::InvalidViewBox);
    }
    let min_x: f32 = parts[0].parse()?;
    let min_y: f32 = parts[1].parse()?;
    let width: f32 = parts[2].parse()?;
    let height: f32 = parts[3].parse()?;
    Ok(SvgViewBox {
        min: Vec2::new(min_x, min_y),
        size: Vec2::new(width, height),
    })
}

fn parse_length(value: &str) -> Result<f32, SvgIconError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(SvgIconError::InvalidViewBox);
    }
    let trimmed = trimmed
        .strip_suffix("px")
        .or_else(|| trimmed.strip_suffix("pt"))
        .unwrap_or(trimmed);
    Ok(f32::from_str(trimmed)?)
}

fn parse_opacity(value: &str) -> Result<f32, SvgIconError> {
    let opacity = f32::from_str(value.trim())?;
    Ok(opacity.clamp(0.0, 1.0))
}

fn parse_fill_attribute(value: &str, fill: &mut FillAttributes) -> Result<(), SvgIconError> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") {
        fill.color = None;
        fill.disabled = true;
        return Ok(());
    }
    if value.eq_ignore_ascii_case("transparent") {
        fill.color = Some(Color32::from_rgba_unmultiplied(0, 0, 0, 0));
        fill.disabled = false;
        return Ok(());
    }
    if value.eq_ignore_ascii_case("currentColor") {
        fill.color = Some(Color32::white());
        fill.disabled = false;
        return Ok(());
    }
    if value.is_empty() {
        return Ok(());
    }
    let color = match Color32::from_hex_str(value) {
        Ok(color) => color,
        Err(err) => {
            return Err(err.into());
        }
    };
    fill.color = Some(color);
    fill.disabled = false;
    Ok(())
}

fn parse_stroke_attribute(value: &str, stroke: &mut StrokeAttributes) -> Result<(), SvgIconError> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") {
        stroke.color = None;
        stroke.disabled = true;
        return Ok(());
    }
    if value.eq_ignore_ascii_case("transparent") {
        stroke.color = Some(Color32::from_rgba_unmultiplied(0, 0, 0, 0));
        stroke.disabled = false;
        return Ok(());
    }
    if value.eq_ignore_ascii_case("currentColor") {
        stroke.color = Some(Color32::white());
        stroke.disabled = false;
        return Ok(());
    }
    if value.is_empty() {
        return Ok(());
    }
    let color = match Color32::from_hex_str(value) {
        Ok(color) => color,
        Err(err) => {
            return Err(err.into());
        }
    };
    stroke.color = Some(color);
    stroke.disabled = false;
    Ok(())
}

fn parse_line_cap(value: &str) -> Option<LineCap> {
    match value.trim().to_ascii_lowercase().as_str() {
        "butt" => Some(LineCap::Flat),
        "round" => Some(LineCap::Round),
        "square" => Some(LineCap::Square),
        _ => None,
    }
}

fn resolve_fill(fill: &FillAttributes, defaults: &FillAttributes) -> Option<Color32> {
    if fill.disabled {
        return None;
    }
    let mut color = fill.color.or({
        if defaults.disabled {
            None
        } else {
            defaults.color
        }
    });
    if let Some(ref mut color_value) = color {
        let base_alpha = color_value.a() as f32 / 255.0;
        let opacity = fill.opacity.or(defaults.opacity).unwrap_or(1.0);
        let final_alpha = (base_alpha * opacity).clamp(0.0, 1.0);
        *color_value = color_value.with_alpha((final_alpha * 255.0).round() as u8);
    }
    color
}

fn resolve_stroke(stroke: &StrokeAttributes, defaults: &StrokeAttributes) -> Option<SvgStroke> {
    if stroke.disabled {
        return None;
    }
    let color = stroke.color.or({
        if defaults.disabled {
            None
        } else {
            defaults.color
        }
    })?;
    let base_alpha = color.a() as f32 / 255.0;
    let opacity = stroke.opacity.or(defaults.opacity).unwrap_or(1.0);
    let final_alpha = (base_alpha * opacity).clamp(0.0, 1.0);
    let color = color.with_alpha((final_alpha * 255.0).round() as u8);
    let width = stroke.width.or(defaults.width).unwrap_or(1.0);
    if width <= 0.0 {
        return None;
    }
    let line_cap = stroke
        .line_cap
        .or(defaults.line_cap)
        .unwrap_or(LineCap::Flat);
    Some(SvgStroke {
        color,
        width,
        line_cap,
    })
}

fn arc_to_cubic_beziers(
    start: Vec2,
    radii: Vec2,
    rotation_deg: f32,
    large_arc: bool,
    sweep: bool,
    end: Vec2,
) -> Vec<(Vec2, Vec2, Vec2)> {
    let mut curves = Vec::new();
    if start == end {
        return curves;
    }

    let mut rx = radii.x.abs();
    let mut ry = radii.y.abs();
    if rx <= f32::EPSILON || ry <= f32::EPSILON {
        return curves;
    }

    let phi = rotation_deg.to_radians();
    let cos_phi = phi.cos();
    let sin_phi = phi.sin();
    let dx2 = (start.x - end.x) * 0.5;
    let dy2 = (start.y - end.y) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    if x1p.abs() < f32::EPSILON && y1p.abs() < f32::EPSILON {
        return curves;
    }

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let factor = lambda.sqrt();
        rx *= factor;
        ry *= factor;
    }

    let rx_sq = rx * rx;
    let ry_sq = ry * ry;
    let x1p_sq = x1p * x1p;
    let y1p_sq = y1p * y1p;

    let numerator = rx_sq * ry_sq - rx_sq * y1p_sq - ry_sq * x1p_sq;
    let denominator = rx_sq * y1p_sq + ry_sq * x1p_sq;
    let mut coef = if denominator.abs() <= f32::EPSILON {
        0.0
    } else {
        (numerator / denominator).abs().sqrt()
    };
    if large_arc == sweep {
        coef = -coef;
    }

    let cxp = coef * ((rx * y1p) / ry);
    let cyp = coef * (-(ry * x1p) / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (start.x + end.x) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (start.y + end.y) * 0.5;

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = angle_between(Vec2::new(1.0, 0.0), Vec2::new(ux, uy));
    let mut delta_theta = angle_between(Vec2::new(ux, uy), Vec2::new(vx, vy));
    if !sweep && delta_theta > 0.0 {
        delta_theta -= std::f32::consts::TAU;
    } else if sweep && delta_theta < 0.0 {
        delta_theta += std::f32::consts::TAU;
    }

    let segments = (delta_theta.abs() / (std::f32::consts::FRAC_PI_2))
        .ceil()
        .max(1.0) as i32;
    let delta = delta_theta / segments as f32;
    let mut current_angle = theta1;
    let mut current_point = start;

    for _ in 0..segments {
        let next_angle = current_angle + delta;
        let sin_angle = current_angle.sin();
        let cos_angle = current_angle.cos();
        let sin_next = next_angle.sin();
        let cos_next = next_angle.cos();

        let endpoint = Vec2::new(
            cos_phi * (rx * cos_next) - sin_phi * (ry * sin_next) + cx,
            sin_phi * (rx * cos_next) + cos_phi * (ry * sin_next) + cy,
        );

        let tan_factor = (delta / 2.0).tan();
        let alpha = (4.0 / 3.0) * tan_factor / (1.0 + (delta / 2.0).cos());

        let ctrl1 = Vec2::new(
            current_point.x + alpha * (cos_phi * (-rx * sin_angle) - sin_phi * (ry * cos_angle)),
            current_point.y + alpha * (sin_phi * (-rx * sin_angle) + cos_phi * (ry * cos_angle)),
        );

        let ctrl2 = Vec2::new(
            endpoint.x - alpha * (cos_phi * (-rx * sin_next) - sin_phi * (ry * cos_next)),
            endpoint.y - alpha * (sin_phi * (-rx * sin_next) + cos_phi * (ry * cos_next)),
        );

        curves.push((ctrl1, ctrl2, endpoint));

        current_point = endpoint;
        current_angle = next_angle;
    }

    curves
}

fn angle_between(u: Vec2, v: Vec2) -> f32 {
    let dot = (u.x * v.x + u.y * v.y).clamp(-1.0, 1.0);
    let mut angle = dot.acos();
    if u.x * v.y - u.y * v.x < 0.0 {
        angle = -angle;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_svg() {
        let svg = r##"<svg viewBox='0 0 24 24' stroke="#000000" stroke-width="2" fill="none">
            <path d="M5 12h14M12 5v14" />
        </svg>"##;
        let icon = SvgIcon::parse(svg).expect("parse svg");
        assert_eq!(icon.paths.len(), 1);
        let path = &icon.paths[0];
        assert!(path.fill.is_none());
        let stroke = path.stroke.as_ref().expect("stroke");
        assert_eq!(stroke.width, 2.0);
        assert_eq!(stroke.color, Color32::from_hex_str("#000000").unwrap());
    }

    #[test]
    fn parse_viewbox_fallback() {
        let svg = r##"<svg width="16" height="16">
            <path d="M0 0 L16 0 L16 16 L0 16Z" fill="#ff0000" />
        </svg>"##;
        let icon = SvgIcon::parse(svg).expect("parse svg");
        assert_eq!(icon.view_box.size, Vec2::new(16.0, 16.0));
        assert_eq!(icon.paths.len(), 1);
        assert!(icon.paths[0].fill.is_some());
    }
}
