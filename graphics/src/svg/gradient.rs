use super::*;

/// Source-space to normalized gradient coordinates. Shared by ordered paint spans;
/// colors stay straight sRGB until fragment evaluation. No GPU handles.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorGradient {
    pub rows: [[f32; 4]; 2],
    /// Linear endpoints, or radial center and focus.
    pub coordinates: [f32; 4],
    pub radius: f32,
    pub opacity: f32,
    /// 1 = linear, 2 = radial; spread 0 = pad, 1 = reflect, 2 = repeat.
    pub kind: u32,
    pub spread: u32,
    pub stops: Box<[VectorStop]>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorStop {
    pub offset: f32,
    pub rgba: [f32; 4],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VectorSpan {
    pub start: u32,
    pub end: u32,
    /// Zero uses vertex color; otherwise one-based gradient index.
    pub paint: u32,
}
impl VectorGradient {
    pub fn valid(&self) -> bool {
        matches!(self.kind, 1 | 2)
            && self.spread <= 2
            && self
                .rows
                .iter()
                .flatten()
                .chain(self.coordinates.iter())
                .all(|v| v.is_finite() && v.abs() <= 1e4)
            && self.radius.is_finite()
            && (self.kind != 2 || (self.radius > 1. / 4096. && self.radius <= 1e4))
            && self.opacity.is_finite()
            && (0. ..=1.).contains(&self.opacity)
            && (2..=256).contains(&self.stops.len())
            && self.stops.iter().all(|s| {
                s.offset.is_finite()
                    && (0. ..=1.).contains(&s.offset)
                    && s.rgba
                        .iter()
                        .all(|v| v.is_finite() && (0. ..=1.).contains(v))
            })
            && self.stops.windows(2).all(|s| s[0].offset <= s[1].offset)
    }
}
pub(super) fn gradient(
    paint: &usvg::Paint,
    opacity: f32,
    path: tiny_skia::Transform,
) -> Result<VectorGradient, SvgError> {
    let (base, coordinates, radius, kind): (&usvg::BaseGradient, _, _, _) = match paint {
        usvg::Paint::LinearGradient(g) => (g, [g.x1(), g.y1(), g.x2(), g.y2()], 0., 1),
        usvg::Paint::RadialGradient(g) => (g, [g.cx(), g.cy(), g.fx(), g.fy()], g.r().get(), 2),
        _ => return Err(SvgError::Unsupported("vector pattern".into())),
    };
    let inverse = path
        .pre_concat(base.transform())
        .invert()
        .ok_or_else(|| SvgError::Invalid("singular gradient transform".into()))?;
    let result = VectorGradient {
        rows: [
            [inverse.sx, inverse.kx, inverse.tx, 0.],
            [inverse.ky, inverse.sy, inverse.ty, 0.],
        ],
        coordinates,
        radius,
        opacity,
        kind,
        spread: match base.spread_method() {
            usvg::SpreadMethod::Pad => 0,
            usvg::SpreadMethod::Reflect => 1,
            usvg::SpreadMethod::Repeat => 2,
        },
        stops: base
            .stops()
            .iter()
            .map(|s| VectorStop {
                offset: s.offset().get(),
                rgba: [
                    s.color().red as f32 / 255.,
                    s.color().green as f32 / 255.,
                    s.color().blue as f32 / 255.,
                    s.opacity().get(),
                ],
            })
            .collect(),
    };
    if !result.valid() {
        return Err(SvgError::Budget(
            "invalid or oversized gradient (maximum 256 stops)".into(),
        ));
    }
    Ok(result)
}
