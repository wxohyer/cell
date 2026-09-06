use crate::core::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    MoveTo(Vec2),
    LineTo(Vec2),
    QuadraticTo { ctrl: Vec2, to: Vec2 },
    CubicTo { ctrl0: Vec2, ctrl1: Vec2, to: Vec2 },
    Close,
}

#[derive(Default, Debug)]
/// 用于逐步创建路径命令序列的构建器。
pub struct PathBuilder {
    /// 已累积的路径命令列表。
    commands: Vec<PathCommand>,
}

impl PathBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn move_to(mut self, to: Vec2) -> Self {
        self.commands.push(PathCommand::MoveTo(to));
        self
    }

    pub fn line_to(mut self, to: Vec2) -> Self {
        self.commands.push(PathCommand::LineTo(to));
        self
    }

    pub fn quadratic_to(mut self, ctrl: Vec2, to: Vec2) -> Self {
        self.commands.push(PathCommand::QuadraticTo { ctrl, to });
        self
    }

    pub fn cubic_to(mut self, ctrl0: Vec2, ctrl1: Vec2, to: Vec2) -> Self {
        self.commands
            .push(PathCommand::CubicTo { ctrl0, ctrl1, to });
        self
    }

    pub fn close(mut self) -> Self {
        self.commands.push(PathCommand::Close);
        self
    }

    pub fn build(self) -> Path {
        Path {
            commands: self.commands,
        }
    }
}

#[derive(Clone, Debug)]
/// 不可变的路径集合，内部保存命令序列。
pub struct Path {
    /// 构成路径的命令序列。
    commands: Vec<PathCommand>,
}

/// Conservative bounds for UI geometry; reject before allocating output or subdividing.
pub const MAX_PATH_POINTS: usize = 65_536;
pub const MAX_PATH_COORDINATE: f32 = 1_000_000.0;
const MAX_SUBDIVISION_DEPTH: u8 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathError {
    InvalidCoordinate,
    InvalidTolerance,
    BudgetExceeded,
    SubdivisionLimit,
}
impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "path geometry rejected: {self:?}")
    }
}
impl std::error::Error for PathError {}

fn check_point(p: Vec2) -> Result<(), PathError> {
    if !p.x.is_finite()
        || !p.y.is_finite()
        || p.x.abs() > MAX_PATH_COORDINATE
        || p.y.abs() > MAX_PATH_COORDINATE
    {
        Err(PathError::InvalidCoordinate)
    } else {
        Ok(())
    }
}
fn push_point(points: &mut Vec<Vec2>, point: Vec2, remaining: &mut usize) -> Result<(), PathError> {
    check_point(point)?;
    *remaining = remaining.checked_sub(1).ok_or(PathError::BudgetExceeded)?;
    points.push(point);
    Ok(())
}

impl Path {
    pub fn commands(&self) -> &[PathCommand] {
        &self.commands
    }

    pub fn validate(&self) -> Result<(), PathError> {
        if self.commands.len() > MAX_PATH_POINTS {
            return Err(PathError::BudgetExceeded);
        }
        for command in &self.commands {
            match *command {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => check_point(p)?,
                PathCommand::QuadraticTo { ctrl, to } => {
                    check_point(ctrl)?;
                    check_point(to)?;
                }
                PathCommand::CubicTo { ctrl0, ctrl1, to } => {
                    check_point(ctrl0)?;
                    check_point(ctrl1)?;
                    check_point(to)?;
                }
                PathCommand::Close => {}
            }
        }
        Ok(())
    }

    pub fn contours(&self, tolerance: f32) -> Result<Vec<PathContour>, PathError> {
        self.validate()?;
        if !tolerance.is_finite() || tolerance <= 0.0 {
            return Err(PathError::InvalidTolerance);
        }
        let tolerance = tolerance.max(1.0e-4);
        let mut remaining = MAX_PATH_POINTS;
        let mut contours = Vec::new();
        let mut current = Vec2::ZERO;
        let mut start = Vec2::ZERO;
        let mut points: Vec<Vec2> = Vec::new();

        for command in &self.commands {
            match *command {
                PathCommand::MoveTo(p) => {
                    if !points.is_empty() {
                        contours.push(PathContour {
                            closed: false,
                            points: std::mem::take(&mut points),
                        });
                    }
                    push_point(&mut points, p, &mut remaining)?;
                    current = p;
                    start = p;
                }
                PathCommand::LineTo(p) => {
                    if points.is_empty() {
                        push_point(&mut points, current, &mut remaining)?;
                    }
                    push_point(&mut points, p, &mut remaining)?;
                    current = p;
                }
                PathCommand::QuadraticTo { ctrl, to } => {
                    if points.is_empty() {
                        push_point(&mut points, current, &mut remaining)?;
                    }
                    let flattened =
                        flatten_quadratic(current, ctrl, to, tolerance, &mut remaining)?;
                    points.extend(flattened.into_iter().skip(1));
                    current = to;
                }
                PathCommand::CubicTo { ctrl0, ctrl1, to } => {
                    if points.is_empty() {
                        push_point(&mut points, current, &mut remaining)?;
                    }
                    let flattened =
                        flatten_cubic(current, ctrl0, ctrl1, to, tolerance, &mut remaining)?;
                    points.extend(flattened.into_iter().skip(1));
                    current = to;
                }
                PathCommand::Close => {
                    if !points.is_empty() {
                        if points.last().copied() != Some(start) {
                            push_point(&mut points, start, &mut remaining)?;
                        }
                        contours.push(PathContour {
                            closed: true,
                            points: std::mem::take(&mut points),
                        });
                    }
                }
            }
        }

        if !points.is_empty() {
            contours.push(PathContour {
                closed: false,
                points,
            });
        }

        Ok(contours)
    }
}

#[derive(Clone, Debug, PartialEq)]
/// 展平后的路径轮廓，由离散点组成。
pub struct PathContour {
    /// 该轮廓是否闭合。
    pub closed: bool,
    /// 顺序存储的折线点。
    pub points: Vec<Vec2>,
}

fn flatten_quadratic(
    start: Vec2,
    ctrl: Vec2,
    end: Vec2,
    tolerance: f32,
    remaining: &mut usize,
) -> Result<Vec<Vec2>, PathError> {
    let tolerance = tolerance.max(1.0e-5);
    let mut stack = Vec::new();
    stack.push((start, ctrl, end, 0));
    let mut points = Vec::new();

    while let Some((s, c, e, depth)) = stack.pop() {
        let mid1 = (s + c) * 0.5;
        let mid2 = (c + e) * 0.5;
        let mid = (mid1 + mid2) * 0.5;
        let chord_mid = (s + e) * 0.5;
        if (mid - chord_mid).length() <= tolerance {
            if points.is_empty() {
                push_point(&mut points, s, remaining)?;
            }
            push_point(&mut points, e, remaining)?;
        } else {
            if depth >= MAX_SUBDIVISION_DEPTH || (mid == s && mid == e) {
                return Err(PathError::SubdivisionLimit);
            }
            stack.push((mid, mid2, e, depth + 1));
            stack.push((s, mid1, mid, depth + 1));
        }
    }

    if points.len() == 2 {
        *remaining = remaining.checked_sub(1).ok_or(PathError::BudgetExceeded)?;
        points.insert(1, quadratic_bezier(start, ctrl, end, 0.5));
    }

    Ok(points)
}

fn flatten_cubic(
    start: Vec2,
    ctrl0: Vec2,
    ctrl1: Vec2,
    end: Vec2,
    tolerance: f32,
    remaining: &mut usize,
) -> Result<Vec<Vec2>, PathError> {
    let tolerance = tolerance.max(1.0e-5);
    let mut stack = Vec::new();
    stack.push((start, ctrl0, ctrl1, end, 0));
    let mut points = Vec::new();

    while let Some((s, c0, c1, e, depth)) = stack.pop() {
        let d1 = distance_point_to_line(c0, s, e);
        let d2 = distance_point_to_line(c1, s, e);
        if d1 <= tolerance && d2 <= tolerance {
            if points.is_empty() {
                push_point(&mut points, s, remaining)?;
            }
            push_point(&mut points, e, remaining)?;
            continue;
        }

        let m01 = (s + c0) * 0.5;
        let m12 = (c0 + c1) * 0.5;
        let m23 = (c1 + e) * 0.5;
        let m012 = (m01 + m12) * 0.5;
        let m123 = (m12 + m23) * 0.5;
        let mid = (m012 + m123) * 0.5;

        if depth >= MAX_SUBDIVISION_DEPTH || (mid == s && mid == e) {
            return Err(PathError::SubdivisionLimit);
        }
        stack.push((mid, m123, m23, e, depth + 1));
        stack.push((s, m01, m012, mid, depth + 1));
    }

    if points.len() == 2 {
        *remaining = remaining.checked_sub(1).ok_or(PathError::BudgetExceeded)?;
        points.insert(1, cubic_bezier(start, ctrl0, ctrl1, end, 0.5));
    }

    Ok(points)
}

fn quadratic_bezier(start: Vec2, ctrl: Vec2, end: Vec2, t: f32) -> Vec2 {
    let one_minus_t = 1.0 - t;
    start * (one_minus_t * one_minus_t) + ctrl * (2.0 * one_minus_t * t) + end * (t * t)
}

fn cubic_bezier(start: Vec2, ctrl0: Vec2, ctrl1: Vec2, end: Vec2, t: f32) -> Vec2 {
    let one_minus_t = 1.0 - t;
    let one_minus_t2 = one_minus_t * one_minus_t;
    let t2 = t * t;
    start * (one_minus_t2 * one_minus_t)
        + ctrl0 * (3.0 * one_minus_t2 * t)
        + ctrl1 * (3.0 * one_minus_t * t2)
        + end * (t2 * t)
}

fn distance_point_to_line(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let ab_len_sq = ab.length_squared();
    if ab_len_sq <= 1.0e-12 {
        return point.distance(a);
    }
    let ap = point - a;
    (ab.x * ap.y - ab.y * ap.x).abs() / ab_len_sq.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_numbers_and_command_budgets_fail_without_subdivision() {
        for value in [f32::NAN, f32::INFINITY, f32::MAX] {
            let path = PathBuilder::new()
                .move_to(Vec2::ZERO)
                .cubic_to(Vec2::new(value, 1.0), Vec2::splat(1.0), Vec2::ZERO)
                .build();
            assert_eq!(path.contours(0.1), Err(PathError::InvalidCoordinate));
        }
        let empty = PathBuilder::new().build();
        for tolerance in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert_eq!(empty.contours(tolerance), Err(PathError::InvalidTolerance));
        }
        let path = Path {
            commands: vec![PathCommand::LineTo(Vec2::ZERO); MAX_PATH_POINTS + 1],
        };
        assert_eq!(path.contours(0.1), Err(PathError::BudgetExceeded));
    }

    #[test]
    fn output_budget_is_shared_across_curves_and_contours() {
        let mut builder = PathBuilder::new().move_to(Vec2::ZERO);
        for _ in 0..1000 {
            builder = builder.cubic_to(
                Vec2::new(1000.0, 1000.0),
                Vec2::new(-1000.0, 1000.0),
                Vec2::ZERO,
            );
        }
        assert!(matches!(
            builder.build().contours(0.0001),
            Err(PathError::BudgetExceeded | PathError::SubdivisionLimit)
        ));
    }

    #[test]
    fn quadratic_path_contour_closed() {
        let path = PathBuilder::new()
            .move_to(Vec2::new(0.0, 0.0))
            .quadratic_to(Vec2::new(0.5, 1.0), Vec2::new(1.0, 0.0))
            .close()
            .build();
        let contours = path.contours(0.1).unwrap();
        assert_eq!(contours.len(), 1);
        assert!(contours[0].closed);
        assert!(contours[0].points.len() > 3);
        assert_eq!(contours[0].points.first().unwrap(), &Vec2::new(0.0, 0.0));
        assert_eq!(contours[0].points.last().unwrap(), &Vec2::new(0.0, 0.0));
    }

    #[test]
    fn open_path_preserves_points() {
        let path = PathBuilder::new()
            .move_to(Vec2::new(0.0, 0.0))
            .line_to(Vec2::new(1.0, 0.0))
            .line_to(Vec2::new(1.0, 1.0))
            .build();
        let contours = path.contours(0.1).unwrap();
        assert_eq!(contours.len(), 1);
        assert!(!contours[0].closed);
        assert_eq!(contours[0].points.len(), 3);
    }
}
