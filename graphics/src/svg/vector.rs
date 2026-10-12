use super::*;
use lyon_tessellation::{
    self as lyon, VertexId,
    geometry_builder::{FillGeometryBuilder, GeometryBuilder, StrokeGeometryBuilder},
    path::{Path, PathEvent, iterator::PathIterator},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorVertex {
    pub position: Vec2,
    pub color: Color32,
}
#[derive(Clone, Debug)]
pub struct VectorGeometry {
    pub vertices: Box<[VectorVertex]>,
    pub indices: Box<[u32]>,
    pub size: Vec2,
    pub gradients: Box<[VectorGradient]>,
    pub spans: Box<[VectorSpan]>,
}
impl VectorGeometry {
    pub fn byte_len(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<VectorVertex>()
            + self.indices.len() * 4
            + self.spans.len() * std::mem::size_of::<VectorSpan>()
            + self
                .gradients
                .iter()
                .map(|g| {
                    std::mem::size_of::<VectorGradient>()
                        + g.stops.len() * std::mem::size_of::<VectorStop>()
                })
                .sum::<usize>()
    }
}
const MAX_VERTICES: usize = 65_536;
const MAX_INDICES: usize = 196_608;
const MAX_SEGMENTS: usize = 4096;
const MAX_PATH_SEGMENTS: usize = 512;
const MAX_PAIR_CHECKS: usize = 131_072;
const MAX_CANDIDATE_INTERSECTIONS: usize = 2048;
struct Budget {
    segments: usize,
    pairs: usize,
    intersections: usize,
}

pub(super) fn tessellate(
    doc: &SvgDocument,
    tolerance: f32,
    symbolic: bool,
) -> Result<VectorGeometry, SvgError> {
    if !tolerance.is_finite() || tolerance < 1e-5 {
        return Err(SvgError::Invalid(
            "tolerance must be finite and at least 0.00001".into(),
        ));
    }
    if symbolic {
        doc.validate_symbolic()?;
    }
    let mut sink = Sink {
        vertices: vec![],
        indices: vec![],
        color: Color32::white(),
        transform: tiny_skia::Transform::identity(),
        failed: false,
        checkpoint: (0, 0),
        gradients: vec![],
        spans: vec![],
    };
    let mut budget = Budget {
        segments: 0,
        pairs: 0,
        intersections: 0,
    };
    walk(doc.tree.root(), tolerance, symbolic, &mut sink, &mut budget)?;
    Ok(VectorGeometry {
        spans: if sink.gradients.is_empty() {
            Box::default()
        } else {
            sink.spans.into_boxed_slice()
        },
        gradients: sink.gradients.into_boxed_slice(),
        vertices: sink.vertices.into_boxed_slice(),
        indices: sink.indices.into_boxed_slice(),
        size: Vec2::new(doc.tree.size().width(), doc.tree.size().height()),
    })
}
fn walk(
    group: &usvg::Group,
    tolerance: f32,
    symbolic: bool,
    sink: &mut Sink,
    budget: &mut Budget,
) -> Result<(), SvgError> {
    if group.clip_path().is_some() || group.mask().is_some() || !group.filters().is_empty() {
        return Err(SvgError::Unsupported("vector clip/mask/filter".into()));
    }
    if group.opacity().get() != 1.
        || group.blend_mode() != usvg::BlendMode::Normal
        || group.isolate()
    {
        return Err(SvgError::Unsupported(
            "vector group opacity/blend/isolation".into(),
        ));
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => walk(g, tolerance, symbolic, sink, budget)?,
            usvg::Node::Path(p) if p.is_visible() => {
                draw_path(p, tolerance, symbolic, sink, budget)?
            }
            usvg::Node::Path(_) => {}
            _ => return Err(SvgError::Unsupported("vector non-path node".into())),
        }
    }
    Ok(())
}
fn color(paint: &usvg::Paint, opacity: f32, symbolic: bool) -> Result<Color32, SvgError> {
    let usvg::Paint::Color(c) = paint else {
        return Err(SvgError::Unsupported("vector gradient/pattern".into()));
    };
    let alpha = (opacity * 255.).round().clamp(0., 255.) as u8;
    Ok(if symbolic {
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
    } else {
        Color32::from_rgba_unmultiplied(c.red, c.green, c.blue, alpha)
    })
}
fn draw_path(
    p: &usvg::Path,
    tolerance: f32,
    symbolic: bool,
    sink: &mut Sink,
    budget: &mut Budget,
) -> Result<(), SvgError> {
    let transform = p.abs_transform();
    let vals = [
        transform.sx,
        transform.kx,
        transform.ky,
        transform.sy,
        transform.tx,
        transform.ty,
    ];
    if vals.iter().any(|v| !v.is_finite()) {
        return Err(SvgError::Invalid("non-finite vector transform".into()));
    }
    // Frobenius norm is a conservative upper bound for the largest singular value.
    let scale = (f64::from(transform.sx).powi(2)
        + f64::from(transform.kx).powi(2)
        + f64::from(transform.ky).powi(2)
        + f64::from(transform.sy).powi(2))
    .sqrt() as f32;
    if scale == 0. {
        return Ok(());
    }
    if !scale.is_finite() {
        return Err(SvgError::Budget("vector transform magnitude".into()));
    }
    let local_tolerance = (tolerance / scale).max(1e-7);
    if tolerance / scale < 1e-7 {
        return Err(SvgError::Budget("vector tolerance/transform".into()));
    }
    let path = to_path(p.data())?;
    preflight(&path, local_tolerance, budget)?;
    sink.transform = transform;
    let fill = |sink: &mut Sink| -> Result<(), SvgError> {
        if let Some(fill) = p.fill() {
            let paint = sink.paint(fill.paint(), fill.opacity().get(), symbolic)?;
            let start = sink.indices.len() as u32;
            let options = lyon::FillOptions::default()
                .with_tolerance(local_tolerance)
                .with_fill_rule(match fill.rule() {
                    usvg::FillRule::NonZero => lyon::FillRule::NonZero,
                    usvg::FillRule::EvenOdd => lyon::FillRule::EvenOdd,
                });
            lyon::FillTessellator::new()
                .tessellate_path(&path, &options, sink)
                .map_err(|e| map_error(e, sink.failed))?;
            if sink.failed {
                return Err(SvgError::Budget("vector output".into()));
            }
            sink.span(start, paint)?;
        }
        Ok(())
    };
    let mut stroke = |sink: &mut Sink| -> Result<(), SvgError> {
        if let Some(stroke) = p.stroke() {
            if stroke.dasharray().is_some() {
                return Err(SvgError::Unsupported("vector stroke dash".into()));
            }
            let paint = sink.paint(stroke.paint(), stroke.opacity().get(), symbolic)?;
            let start = sink.indices.len() as u32;
            // Convert the entire local stroke to contours, then fill their union.
            // Direct stroke triangles overlap at self-intersections and would apply
            // semi-transparent alpha more than once. Transform only final vertices.
            let resolution = (1.0 / local_tolerance).max(1.0);
            if resolution > 1024. || stroke.width().get() > 4096. || stroke.miterlimit().get() > 32.
            {
                return Err(SvgError::Budget("vector stroke complexity".into()));
            }
            let outline = p
                .data()
                .stroke(&stroke.to_tiny_skia(), resolution)
                .ok_or_else(|| SvgError::Invalid("stroke outline".into()))?;
            let outline = to_path(&outline)?;
            preflight(&outline, local_tolerance, budget)?;
            let options = lyon::FillOptions::default()
                .with_tolerance(local_tolerance)
                .with_fill_rule(lyon::FillRule::NonZero);
            lyon::FillTessellator::new()
                .tessellate_path(&outline, &options, sink)
                .map_err(|e| map_error(e, sink.failed))?;
            if sink.failed {
                return Err(SvgError::Budget("vector output".into()));
            }
            sink.span(start, paint)?;
        }
        Ok(())
    };
    match p.paint_order() {
        usvg::PaintOrder::FillAndStroke => {
            fill(sink)?;
            stroke(sink)?
        }
        usvg::PaintOrder::StrokeAndFill => {
            stroke(sink)?;
            fill(sink)?
        }
    }
    Ok(())
}
fn map_error(error: lyon::TessellationError, failed: bool) -> SvgError {
    if failed {
        SvgError::Budget("vector output".into())
    } else {
        SvgError::Invalid(format!("tessellation: {error}"))
    }
}
fn to_path(source: &tiny_skia::Path) -> Result<Path, SvgError> {
    let mut b = Path::builder();
    let mut open = false;
    let point = |p: tiny_skia::Point| -> Result<lyon::math::Point, SvgError> {
        if !p.x.is_finite() || !p.y.is_finite() || p.x.abs() > 1e6 || p.y.abs() > 1e6 {
            return Err(SvgError::Invalid("vector coordinate".into()));
        }
        Ok(lyon::math::point(p.x, p.y))
    };
    for s in source.segments() {
        match s {
            tiny_skia::PathSegment::MoveTo(p) => {
                if open {
                    b.end(false);
                }
                b.begin(point(p)?);
                open = true;
            }
            tiny_skia::PathSegment::LineTo(p) => {
                b.line_to(point(p)?);
            }
            tiny_skia::PathSegment::QuadTo(c, p) => {
                b.quadratic_bezier_to(point(c)?, point(p)?);
            }
            tiny_skia::PathSegment::CubicTo(a, c, p) => {
                b.cubic_bezier_to(point(a)?, point(c)?, point(p)?);
            }
            tiny_skia::PathSegment::Close => {
                b.end(true);
                open = false;
            }
        }
    }
    if open {
        b.end(false);
    }
    Ok(b.build())
}
fn preflight(path: &Path, tolerance: f32, budget: &mut Budget) -> Result<(), SvgError> {
    let mut lines = Vec::new();
    for e in path.iter().flattened(tolerance) {
        let pair = match e {
            PathEvent::Line { from, to } => Some((from, to)),
            PathEvent::End { last, first, .. } => Some((last, first)),
            _ => None,
        };
        if let Some((a, b)) = pair {
            if a == b {
                continue;
            }
            budget.segments += 1;
            if budget.segments > MAX_SEGMENTS || lines.len() >= MAX_PATH_SEGMENTS {
                return Err(SvgError::Budget("flattened vector segments".into()));
            }
            lines.push((a, b));
        }
    }
    // Conservatively count overlapping non-adjacent segment AABBs. This bounds
    // dense intersection work before lyon builds its sweep events, not afterwards.
    for i in 0..lines.len() {
        for j in i + 1..lines.len() {
            budget.pairs += 1;
            if budget.pairs > MAX_PAIR_CHECKS {
                return Err(SvgError::Budget("vector intersection pair checks".into()));
            }
            let (a, b) = lines[i];
            let (c, d) = lines[j];
            if a == c || a == d || b == c || b == d {
                continue;
            }
            if a.x.min(b.x) <= c.x.max(d.x)
                && c.x.min(d.x) <= a.x.max(b.x)
                && a.y.min(b.y) <= c.y.max(d.y)
                && c.y.min(d.y) <= a.y.max(b.y)
            {
                budget.intersections += 1;
                if budget.intersections > MAX_CANDIDATE_INTERSECTIONS {
                    return Err(SvgError::Budget("vector potential intersections".into()));
                }
            }
        }
    }
    Ok(())
}
struct Sink {
    vertices: Vec<VectorVertex>,
    indices: Vec<u32>,
    color: Color32,
    transform: tiny_skia::Transform,
    failed: bool,
    checkpoint: (usize, usize),
    gradients: Vec<VectorGradient>,
    spans: Vec<VectorSpan>,
}
impl Sink {
    fn paint(
        &mut self,
        paint: &usvg::Paint,
        opacity: f32,
        symbolic: bool,
    ) -> Result<u32, SvgError> {
        if matches!(paint, usvg::Paint::Color(_)) {
            self.color = color(paint, opacity, symbolic)?;
            return Ok(0);
        }
        let g = gradient::gradient(paint, opacity, self.transform)?;
        // Match the raster backend's stable fallback for a zero-length axis.
        let dx = g.coordinates[2] - g.coordinates[0];
        let dy = g.coordinates[3] - g.coordinates[1];
        if g.kind == 1 && dx.hypot(dy) <= 1. / 32768. {
            let mut rgba = g.stops.last().unwrap().rgba;
            if g.spread != 0 {
                rgba = [0.; 4];
                let first = &g.stops[0];
                let last = g.stops.last().unwrap();
                for (c, channel) in rgba.iter_mut().enumerate() {
                    *channel = first.rgba[c] * first.offset + last.rgba[c] * (1. - last.offset);
                    for pair in g.stops.windows(2) {
                        *channel += (pair[0].rgba[c] + pair[1].rgba[c])
                            * 0.5
                            * (pair[1].offset - pair[0].offset);
                    }
                }
            }
            rgba[3] *= g.opacity;
            let bytes = rgba.map(|v| (v * 255.).round() as u8);
            self.color = Color32::from_rgba_unmultiplied(bytes[0], bytes[1], bytes[2], bytes[3]);
            return Ok(0);
        }
        self.color = Color32::white();
        if let Some(i) = self.gradients.iter().position(|old| old == &g) {
            return Ok(i as u32 + 1);
        }
        if self.gradients.len() >= 256
            || self.gradients.iter().map(|g| g.stops.len()).sum::<usize>() + g.stops.len() > 4096
        {
            return Err(SvgError::Budget("vector gradient table".into()));
        }
        self.gradients.push(g);
        Ok(self.gradients.len() as u32)
    }
    fn span(&mut self, start: u32, paint: u32) -> Result<(), SvgError> {
        let end = self.indices.len() as u32;
        if start == end {
            return Ok(());
        }
        if let Some(last) = self.spans.last_mut()
            && last.paint == paint
        {
            last.end = end;
            return Ok(());
        }
        if self.spans.len() >= 4096 {
            return Err(SvgError::Budget("vector paint spans".into()));
        }
        self.spans.push(VectorSpan { start, end, paint });
        Ok(())
    }
    fn vertex(&mut self, p: lyon::math::Point) -> Result<VertexId, lyon::GeometryBuilderError> {
        let mut p = tiny_skia::Point::from_xy(p.x, p.y);
        self.transform.map_point(&mut p);
        if self.failed
            || self.vertices.len() >= MAX_VERTICES
            || !p.x.is_finite()
            || !p.y.is_finite()
            || p.x.abs() > 1e6
            || p.y.abs() > 1e6
        {
            self.failed = true;
            return Err(lyon::GeometryBuilderError::TooManyVertices);
        }
        let id = VertexId(self.vertices.len() as u32);
        self.vertices.push(VectorVertex {
            position: Vec2::new(p.x, p.y),
            color: self.color,
        });
        Ok(id)
    }
}
impl GeometryBuilder for Sink {
    fn begin_geometry(&mut self) {
        self.checkpoint = (self.vertices.len(), self.indices.len());
    }
    fn add_triangle(&mut self, a: VertexId, b: VertexId, c: VertexId) {
        if self.failed {
            return;
        }
        if self.indices.len() + 3 > MAX_INDICES {
            self.failed = true;
            return;
        }
        self.indices.extend([a.0, b.0, c.0]);
    }
    fn abort_geometry(&mut self) {
        self.vertices.truncate(self.checkpoint.0);
        self.indices.truncate(self.checkpoint.1);
    }
}
impl FillGeometryBuilder for Sink {
    fn add_fill_vertex(
        &mut self,
        v: lyon::FillVertex,
    ) -> Result<VertexId, lyon::GeometryBuilderError> {
        self.vertex(v.position())
    }
}
impl StrokeGeometryBuilder for Sink {
    fn add_stroke_vertex(
        &mut self,
        v: lyon::StrokeVertex,
    ) -> Result<VertexId, lyon::GeometryBuilderError> {
        self.vertex(v.position())
    }
}
