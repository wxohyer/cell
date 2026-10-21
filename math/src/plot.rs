//! Bounded adaptive scalar-function sampling. No UI, executor or function ownership.
use std::{collections::VecDeque, fmt};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotPoint {
    pub x: f64,
    pub y: f64,
}
impl PlotPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapReason {
    Domain,
    NonFinite,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    Valid(f64),
    Gap(GapReason),
}
impl Sample {
    pub fn valid(y: f64) -> Self {
        Self::Valid(y)
    }
    pub fn gap() -> Self {
        Self::Gap(GapReason::Domain)
    }
    pub fn from_finite(y: f64) -> Self {
        if y.is_finite() {
            Self::Valid(y)
        } else {
            Self::Gap(GapReason::NonFinite)
        }
    }
    fn value(self) -> Option<f64> {
        match self {
            Self::Valid(y) => Some(y),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplingConfig {
    pub x: [f64; 2],
    pub y: [f64; 2],
    pub pixels: [f64; 2],
    pub tolerance: f64,
    pub max_evaluations: usize,
    pub max_depth: u8,
}
impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            x: [-10., 10.],
            y: [-10., 10.],
            pixels: [640., 400.],
            tolerance: 0.3,
            max_evaluations: 4096,
            max_depth: 12,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SamplingError(pub &'static str);
impl fmt::Display for SamplingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SamplingError {}
#[derive(Clone, Debug, Default)]
pub struct SampledCurve {
    pub segments: Vec<Vec<PlotPoint>>,
    pub evaluations: usize,
    pub gaps: usize,
    pub limited: bool,
}
#[derive(Clone, Copy, Debug)]
struct Interval {
    a: f64,
    b: f64,
    ya: Sample,
    yb: Sample,
    depth: u8,
}
#[derive(Clone, Copy, Debug)]
enum Request {
    Seed(usize),
    Mid(Interval),
}
/// A reverse-communication sampler: request an x, then submit exactly that result.
/// This permits native callbacks and bounded VM jobs to use the same algorithm.
pub struct FunctionSampler {
    config: SamplingConfig,
    cells: usize,
    seeds: Vec<Sample>,
    pending: VecDeque<Interval>,
    requests: VecDeque<(f64, Request)>,
    edges: Vec<[PlotPoint; 2]>,
    evaluations: usize,
    gaps: usize,
    limited: bool,
    finished: bool,
}
impl FunctionSampler {
    pub fn new(config: SamplingConfig) -> Result<Self, SamplingError> {
        for r in [config.x, config.y] {
            if !r[0].is_finite() || !r[1].is_finite() || r[0] >= r[1] || !(r[1] - r[0]).is_finite()
            {
                return Err(SamplingError("range must be finite and increasing"));
            }
        }
        if !config.pixels.iter().all(|p| p.is_finite() && *p > 0.)
            || !config.tolerance.is_finite()
            || config.tolerance <= 0.
            || !(16..=65536).contains(&config.max_evaluations)
            || !(1..=20).contains(&config.max_depth)
        {
            return Err(SamplingError("invalid sampling budget or resolution"));
        }
        let cells = ((config.pixels[0] / 16.).ceil() as usize)
            .clamp(8, 128)
            // Reserve most of a small budget for refinement, not just seed verification.
            .min((config.max_evaluations / 8).max(8))
            .min(config.max_evaluations / 2 - 1);
        Ok(Self {
            config,
            cells,
            seeds: Vec::with_capacity(cells + 1),
            pending: VecDeque::new(),
            requests: VecDeque::new(),
            edges: Vec::new(),
            evaluations: 0,
            gaps: 0,
            limited: false,
            finished: false,
        })
    }
    pub fn evaluations(&self) -> usize {
        self.evaluations
    }
    pub fn is_finished(&self) -> bool {
        self.finished
    }
    pub fn next_x(&mut self) -> Option<f64> {
        self.prepare_requests(1);
        self.requests.front().map(|(x, _)| *x)
    }
    /// Request a bounded wave of independent samples, in submission order.
    /// Unsubmitted requests are returned again; consumers must submit each result
    /// once, in order. A wave contains at most 256 samples and never exceeds the
    /// remaining evaluation budget.
    pub fn next_batch(&mut self, max_samples: usize) -> Vec<f64> {
        if max_samples == 0 {
            return Vec::new();
        }
        self.prepare_requests(max_samples.min(256));
        self.requests
            .iter()
            .take(max_samples)
            .map(|r| r.0)
            .collect()
    }
    fn prepare_requests(&mut self, limit: usize) {
        if !self.requests.is_empty() || self.finished {
            return;
        }
        if self.seeds.len() > self.cells && self.pending.is_empty() {
            self.finished = true;
            return;
        }
        if self.evaluations >= self.config.max_evaluations {
            self.limited = true;
            self.finished = true;
            self.pending.clear();
            return;
        }
        let limit = limit.min(self.config.max_evaluations - self.evaluations);
        if self.seeds.len() <= self.cells {
            for i in self.seeds.len()..=(self.seeds.len() + limit - 1).min(self.cells) {
                let t = i as f64 / self.cells as f64;
                self.requests.push_back((
                    self.config.x[0] * (1. - t) + self.config.x[1] * t,
                    Request::Seed(i),
                ));
            }
        } else {
            for _ in 0..limit {
                let Some(i) = self.pending.pop_front() else {
                    break;
                };
                self.requests
                    .push_back((i.a * 0.5 + i.b * 0.5, Request::Mid(i)));
            }
        }
    }
    pub fn submit(&mut self, sample: Sample) -> Result<(), SamplingError> {
        if matches!(sample,Sample::Valid(y) if !y.is_finite()) {
            return Err(SamplingError("valid sample must be finite"));
        }
        let (x, request) = self
            .requests
            .pop_front()
            .ok_or(SamplingError("no pending sample request"))?;
        self.evaluations += 1;
        if matches!(sample, Sample::Gap(_)) {
            self.gaps += 1;
        }
        match request {
            Request::Seed(i) => {
                self.seeds.push(sample);
                if i == self.cells {
                    for i in 0..self.cells {
                        let t0 = i as f64 / self.cells as f64;
                        let t1 = (i + 1) as f64 / self.cells as f64;
                        self.pending.push_back(Interval {
                            a: self.config.x[0] * (1. - t0) + self.config.x[1] * t0,
                            b: self.config.x[0] * (1. - t1) + self.config.x[1] * t1,
                            ya: self.seeds[i],
                            yb: self.seeds[i + 1],
                            depth: 0,
                        });
                    }
                }
            }
            Request::Mid(i) => {
                let mut outside = false;
                let valid = match (i.ya.value(), sample.value(), i.yb.value()) {
                    (Some(a), Some(m), Some(b)) => {
                        let span = self.config.y[1] - self.config.y[0];
                        let (an, mn, bn) = (a / span, m / span, b / span);
                        let dx = ((i.b - i.a) / (self.config.x[1] - self.config.x[0]))
                            * self.config.pixels[0];
                        let dy = (bn - an) * self.config.pixels[1];
                        let vertical = (mn - (an * 0.5 + bn * 0.5)).abs() * self.config.pixels[1];
                        let error = vertical * (dx / dx.hypot(dy));
                        // Refine what can affect the visible image. A quadratic turning-point
                        // estimate protects narrow extrema between same-side outside samples.
                        outside = outside_without_turn(a, m, b, self.config.y);
                        error.is_finite()
                                && error <= self.config.tolerance
                                // At subpixel x spans, a persistent vertical residual is
                                // an unresolved jump, not a steep continuous chord.
                                && (vertical <= self.config.tolerance || dx > 2. * self.config.tolerance)
                                && (dy.abs() <= self.config.pixels[1] * 2.
                                    || vertical <= self.config.tolerance)
                    }
                    _ => false,
                };
                if valid {
                    // The midpoint has already been evaluated: retain it rather than
                    // discarding half the available geometry. No invented spline samples.
                    let mid = PlotPoint::new(x, sample.value().unwrap());
                    self.edges
                        .push([PlotPoint::new(i.a, i.ya.value().unwrap()), mid]);
                    self.edges
                        .push([mid, PlotPoint::new(i.b, i.yb.value().unwrap())]);
                } else if outside {
                    // Keep finite extrema for fit, but never turn a culled interval into
                    // a stroke that might become a false bridge when reprojected later.
                    for point in [
                        PlotPoint::new(i.a, i.ya.value().unwrap()),
                        PlotPoint::new(x, sample.value().unwrap()),
                        PlotPoint::new(i.b, i.yb.value().unwrap()),
                    ] {
                        self.edges.push([point, point]);
                    }
                } else if i.depth < self.config.max_depth && x > i.a && x < i.b {
                    // Entirely undefined cells need no exponential subdivision.
                    if !(i.ya.value().is_none()
                        && sample.value().is_none()
                        && i.yb.value().is_none())
                    {
                        self.pending.push_back(Interval {
                            a: x,
                            b: i.b,
                            ya: sample,
                            yb: i.yb,
                            depth: i.depth + 1,
                        });
                        self.pending.push_back(Interval {
                            a: i.a,
                            b: x,
                            ya: i.ya,
                            yb: sample,
                            depth: i.depth + 1,
                        });
                    }
                } else {
                    self.limited = true;
                }
            }
        }
        Ok(())
    }
    /// Consume a completed job. Partial, unvalidated intervals are never published.
    pub fn finish(mut self) -> Result<SampledCurve, SamplingError> {
        if !self.finished {
            return Err(SamplingError("sampling job is not finished"));
        }
        self.edges.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
        let mut segments: Vec<Vec<PlotPoint>> = Vec::new();
        for [a, b] in self.edges {
            if let Some(last) = segments.last_mut()
                && last.last() == Some(&a)
            {
                last.push(b);
            } else {
                segments.push(vec![a, b]);
            }
        }
        Ok(SampledCurve {
            segments,
            evaluations: self.evaluations,
            gaps: self.gaps,
            limited: self.limited,
        })
    }
}
// Three same-side offscreen samples cannot contribute a clipped stroke unless
// their estimated curvature can turn back into view. Normalize before arithmetic.
fn outside_without_turn(a: f64, m: f64, b: f64, view: [f64; 2]) -> bool {
    let above = a > view[1] && m > view[1] && b > view[1];
    let below = a < view[0] && m < view[0] && b < view[0];
    if !above && !below {
        return false;
    }
    let scale = a.abs().max(m.abs()).max(b.abs()).max(1.);
    let (a, m, b) = (a / scale, m / scale, b / scale);
    let curvature = a * 0.5 + b * 0.5 - m;
    let slope = b * 0.5 - a * 0.5;
    if curvature == 0. {
        return true;
    }
    let offset = -slope / (4. * curvature);
    if offset.abs() >= 0.5 {
        return true;
    }
    let extremum = m + slope * offset;
    extremum.is_finite()
        && if above {
            extremum > view[1] / scale
        } else {
            extremum < view[0] / scale
        }
}
/// Clip a finite line in normalized coordinates before converting to renderer f32.
pub fn clip_plot_line(
    a: PlotPoint,
    b: PlotPoint,
    x: [f64; 2],
    y: [f64; 2],
) -> Option<[PlotPoint; 2]> {
    if ![x, y]
        .iter()
        .all(|r| r[0].is_finite() && r[1].is_finite() && r[0] < r[1] && (r[1] - r[0]).is_finite())
        || ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite())
    {
        return None;
    }
    // Keep the original centered line for every intersection. Re-centering after each
    // clipped endpoint would lose a viewport-sized intercept next to an extreme endpoint.
    // Half-differences avoid overflowing b-a for opposite finite extrema.
    let center = PlotPoint::new(a.x * 0.5 + b.x * 0.5, a.y * 0.5 + b.y * 0.5);
    let half = PlotPoint::new(b.x * 0.5 - a.x * 0.5, b.y * 0.5 - a.y * 0.5);
    let code = |p: PlotPoint| -> u8 {
        (if p.x < x[0] { 1 } else { 0 })
            | (if p.x > x[1] { 2 } else { 0 })
            | (if p.y < y[0] { 4 } else { 0 })
            | (if p.y > y[1] { 8 } else { 0 })
    };
    let (mut p, mut q) = (a, b);
    for _ in 0..8 {
        let (cp, cq) = (code(p), code(q));
        if cp | cq == 0 {
            return Some([
                PlotPoint::new(
                    ((p.x - x[0]) / (x[1] - x[0])).clamp(0., 1.),
                    ((p.y - y[0]) / (y[1] - y[0])).clamp(0., 1.),
                ),
                PlotPoint::new(
                    ((q.x - x[0]) / (x[1] - x[0])).clamp(0., 1.),
                    ((q.y - y[0]) / (y[1] - y[0])).clamp(0., 1.),
                ),
            ]);
        }
        if cp & cq != 0 {
            return None;
        }
        let c = if cp != 0 { cp } else { cq };
        let v = if c & 12 != 0 {
            let bound = if c & 8 != 0 { y[1] } else { y[0] };
            PlotPoint::new(center.x + mul_div(half.x, bound - center.y, half.y), bound)
        } else {
            let bound = if c & 2 != 0 { x[1] } else { x[0] };
            PlotPoint::new(bound, center.y + mul_div(half.y, bound - center.x, half.x))
        };
        if !v.x.is_finite() || !v.y.is_finite() {
            return None;
        }
        if cp != 0 {
            p = v;
        } else {
            q = v;
        }
    }
    None
}

fn mul_div(a: f64, b: f64, c: f64) -> f64 {
    let ratio = a / c;
    if ratio.is_finite() && ratio != 0. {
        ratio * b
    } else {
        (b / c) * a
    }
}
