use crate::geometry::Vec2;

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

impl Path {
    pub fn commands(&self) -> &[PathCommand] {
        &self.commands
    }

    pub fn contours(&self, tolerance: f32) -> Vec<PathContour> {
        let tolerance = tolerance.max(1.0e-4);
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
                    points.push(p);
                    current = p;
                    start = p;
                }
                PathCommand::LineTo(p) => {
                    if points.is_empty() {
                        points.push(current);
                    }
                    points.push(p);
                    current = p;
                }
                PathCommand::QuadraticTo { ctrl, to } => {
                    if points.is_empty() {
                        points.push(current);
                    }
                    let flattened = flatten_quadratic(current, ctrl, to, tolerance);
                    points.extend(flattened.into_iter().skip(1));
                    current = to;
                }
                PathCommand::CubicTo { ctrl0, ctrl1, to } => {
                    if points.is_empty() {
                        points.push(current);
                    }
                    let flattened = flatten_cubic(current, ctrl0, ctrl1, to, tolerance);
                    points.extend(flattened.into_iter().skip(1));
                    current = to;
                }
                PathCommand::Close => {
                    if !points.is_empty() {
                        if points.last().copied() != Some(start) {
                            points.push(start);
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

        contours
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

fn flatten_quadratic(start: Vec2, ctrl: Vec2, end: Vec2, tolerance: f32) -> Vec<Vec2> {
    let tolerance = tolerance.max(1.0e-5);
    let mut stack = Vec::new();
    stack.push((start, ctrl, end));
    let mut points = Vec::new();

    while let Some((s, c, e)) = stack.pop() {
        let mid1 = (s + c) * 0.5;
        let mid2 = (c + e) * 0.5;
        let mid = (mid1 + mid2) * 0.5;
        let chord_mid = (s + e) * 0.5;
        if (mid - chord_mid).length() <= tolerance {
            if points.is_empty() {
                points.push(s);
            }
            points.push(e);
        } else {
            stack.push((mid, mid2, e));
            stack.push((s, mid1, mid));
        }
    }

    if points.len() == 2 {
        points.insert(1, quadratic_bezier(start, ctrl, end, 0.5));
    }

    points
}

fn flatten_cubic(start: Vec2, ctrl0: Vec2, ctrl1: Vec2, end: Vec2, tolerance: f32) -> Vec<Vec2> {
    let tolerance = tolerance.max(1.0e-5);
    let mut stack = Vec::new();
    stack.push((start, ctrl0, ctrl1, end));
    let mut points = Vec::new();

    while let Some((s, c0, c1, e)) = stack.pop() {
        let d1 = distance_point_to_line(c0, s, e);
        let d2 = distance_point_to_line(c1, s, e);
        if d1 <= tolerance && d2 <= tolerance {
            if points.is_empty() {
                points.push(s);
            }
            points.push(e);
            continue;
        }

        let m01 = (s + c0) * 0.5;
        let m12 = (c0 + c1) * 0.5;
        let m23 = (c1 + e) * 0.5;
        let m012 = (m01 + m12) * 0.5;
        let m123 = (m12 + m23) * 0.5;
        let mid = (m012 + m123) * 0.5;

        stack.push((mid, m123, m23, e));
        stack.push((s, m01, m012, mid));
    }

    if points.len() == 2 {
        points.insert(1, cubic_bezier(start, ctrl0, ctrl1, end, 0.5));
    }

    points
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
    fn quadratic_path_contour_closed() {
        let path = PathBuilder::new()
            .move_to(Vec2::new(0.0, 0.0))
            .quadratic_to(Vec2::new(0.5, 1.0), Vec2::new(1.0, 0.0))
            .close()
            .build();
        let contours = path.contours(0.1);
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
        let contours = path.contours(0.1);
        assert_eq!(contours.len(), 1);
        assert!(!contours[0].closed);
        assert_eq!(contours[0].points.len(), 3);
    }
}
