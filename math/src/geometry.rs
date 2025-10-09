use std::f32::consts::PI;
use std::ops::{
    Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign,
};

#[derive(Clone, Copy, Debug, PartialEq)]
/// 二维向量，表示平面上的点或方向。
pub struct Vec2 {
    /// X 轴上的分量。
    pub x: f32,
    /// Y 轴上的分量。
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub const fn splat(value: f32) -> Self {
        Self { x: value, y: value }
    }

    pub fn dot(self, rhs: Self) -> f32 {
        self.x.mul_add(rhs.x, self.y * rhs.y)
    }

    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn normalize_or_zero(self) -> Self {
        let len = self.length();
        if len > 1.0e-6 { self / len } else { Self::ZERO }
    }

    pub fn distance(self, rhs: Self) -> f32 {
        (self - rhs).length()
    }

    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }

    pub fn lerp(self, rhs: Self, t: f32) -> Self {
        self + (rhs - self) * t
    }
}

impl Default for Vec2 {
    fn default() -> Self {
        Self::ZERO
    }
}

impl From<[f32; 2]> for Vec2 {
    fn from(value: [f32; 2]) -> Self {
        Self::new(value[0], value[1])
    }
}

impl From<Vec2> for [f32; 2] {
    fn from(value: Vec2) -> Self {
        [value.x, value.y]
    }
}

impl Index<usize> for Vec2 {
    type Output = f32;

    fn index(&self, index: usize) -> &Self::Output {
        match index {
            0 => &self.x,
            1 => &self.y,
            _ => panic!("index out of bounds: {index}"),
        }
    }
}

impl IndexMut<usize> for Vec2 {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        match index {
            0 => &mut self.x,
            1 => &mut self.y,
            _ => panic!("index out of bounds: {index}"),
        }
    }
}

impl Add for Vec2 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
    }
}

impl Sub for Vec2 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, rhs: Self) {
        self.x -= rhs.x;
        self.y -= rhs.y;
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl MulAssign<f32> for Vec2 {
    fn mul_assign(&mut self, rhs: f32) {
        self.x *= rhs;
        self.y *= rhs;
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;

    fn div(self, rhs: f32) -> Self::Output {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

impl DivAssign<f32> for Vec2 {
    fn div_assign(&mut self, rhs: f32) {
        self.x /= rhs;
        self.y /= rhs;
    }
}

impl Neg for Vec2 {
    type Output = Self;

    fn neg(self) -> Self::Output {
        Self::new(-self.x, -self.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 以最小点和最大点表示的轴对齐矩形。
pub struct Rect {
    /// 矩形左下角（最小值）坐标。
    pub min: Vec2,
    /// 矩形右上角（最大值）坐标。
    pub max: Vec2,
}

impl Rect {
    pub fn from_min_max(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn size(self) -> Vec2 {
        self.max - self.min
    }

    pub fn width(self) -> f32 {
        self.size().x
    }

    pub fn height(self) -> f32 {
        self.size().y
    }

    pub fn corners(self) -> [Vec2; 4] {
        [
            Vec2::new(self.min.x, self.min.y),
            Vec2::new(self.max.x, self.min.y),
            Vec2::new(self.max.x, self.max.y),
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 描述矩形四个角圆角大小的集合。
pub struct CornerRadii {
    /// 左上角的圆角半径。
    pub top_left: f32,
    /// 右上角的圆角半径。
    pub top_right: f32,
    /// 右下角的圆角半径。
    pub bottom_right: f32,
    /// 左下角的圆角半径。
    pub bottom_left: f32,
}

impl CornerRadii {
    pub const ZERO: Self = Self::same(0.0);

    pub const fn new(top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    pub const fn same(radius: f32) -> Self {
        Self::new(radius, radius, radius, radius)
    }

    pub fn with_top_left(mut self, radius: f32) -> Self {
        self.top_left = radius;
        self
    }

    pub fn with_top_right(mut self, radius: f32) -> Self {
        self.top_right = radius;
        self
    }

    pub fn with_bottom_right(mut self, radius: f32) -> Self {
        self.bottom_right = radius;
        self
    }

    pub fn with_bottom_left(mut self, radius: f32) -> Self {
        self.bottom_left = radius;
        self
    }

    pub fn is_zero(&self) -> bool {
        self.top_left <= f32::EPSILON
            && self.top_right <= f32::EPSILON
            && self.bottom_right <= f32::EPSILON
            && self.bottom_left <= f32::EPSILON
    }

    pub fn map(self, mut f: impl FnMut(f32) -> f32) -> Self {
        Self {
            top_left: f(self.top_left),
            top_right: f(self.top_right),
            bottom_right: f(self.bottom_right),
            bottom_left: f(self.bottom_left),
        }
    }

    pub fn min(self, other: Self) -> Self {
        Self {
            top_left: self.top_left.min(other.top_left),
            top_right: self.top_right.min(other.top_right),
            bottom_right: self.bottom_right.min(other.bottom_right),
            bottom_left: self.bottom_left.min(other.bottom_left),
        }
    }

    pub fn max(self, other: Self) -> Self {
        Self {
            top_left: self.top_left.max(other.top_left),
            top_right: self.top_right.max(other.top_right),
            bottom_right: self.bottom_right.max(other.bottom_right),
            bottom_left: self.bottom_left.max(other.bottom_left),
        }
    }

    pub fn shrink(self, amount: f32) -> Self {
        if amount <= 0.0 {
            return self;
        }
        self.map(|radius| (radius - amount).max(0.0))
    }

    pub fn normalized(self, size: Vec2) -> Self {
        let mut radii = self.map(|radius| radius.max(0.0));
        let width = size.x.max(0.0);
        let height = size.y.max(0.0);
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return Self::ZERO;
        }

        let mut scale: f32 = 1.0;
        let limits = [
            (radii.top_left + radii.top_right, width),
            (radii.bottom_left + radii.bottom_right, width),
            (radii.top_left + radii.bottom_left, height),
            (radii.top_right + radii.bottom_right, height),
        ];

        for (sum, limit) in limits {
            if sum > limit && sum > 0.0 {
                scale = scale.min(limit / sum);
            }
        }

        if scale < 1.0 {
            radii = radii.map(|radius| radius * scale);
        }

        radii
    }
}

impl Default for CornerRadii {
    fn default() -> Self {
        Self::ZERO
    }
}

impl From<f32> for CornerRadii {
    fn from(radius: f32) -> Self {
        Self::same(radius)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 带有圆角信息的矩形。
pub struct RoundedRect {
    /// 外接的轴对齐矩形。
    pub rect: Rect,
    /// 对应四个角的圆角半径。
    pub radii: CornerRadii,
}

impl RoundedRect {
    pub fn new(rect: Rect, radii: impl Into<CornerRadii>) -> Self {
        Self {
            rect,
            radii: radii.into(),
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn radii(&self) -> CornerRadii {
        self.radii
    }

    pub fn normalized_radii(&self) -> CornerRadii {
        self.radii.normalized(self.rect.size())
    }

    pub fn to_path(&self, segments_per_corner: usize) -> Vec<Vec2> {
        let radii = self.normalized_radii();
        if radii.is_zero() {
            return self.rect.corners().to_vec();
        }

        let rect = self.rect;
        let segments = segments_per_corner.max(1);

        let corners = [
            (
                radii.bottom_right,
                Vec2::new(
                    rect.max.x - radii.bottom_right,
                    rect.max.y - radii.bottom_right,
                ),
                Vec2::new(rect.max.x, rect.max.y),
                (PI / 2.0, 0.0),
            ),
            (
                radii.top_right,
                Vec2::new(rect.max.x - radii.top_right, rect.min.y + radii.top_right),
                Vec2::new(rect.max.x, rect.min.y),
                (0.0, -PI / 2.0),
            ),
            (
                radii.top_left,
                Vec2::new(rect.min.x + radii.top_left, rect.min.y + radii.top_left),
                Vec2::new(rect.min.x, rect.min.y),
                (-PI / 2.0, -PI),
            ),
            (
                radii.bottom_left,
                Vec2::new(
                    rect.min.x + radii.bottom_left,
                    rect.max.y - radii.bottom_left,
                ),
                Vec2::new(rect.min.x, rect.max.y),
                (PI, PI / 2.0),
            ),
        ];

        let mut points = Vec::with_capacity(corners.len() * (segments + 1));
        for (index, (radius, center, corner_point, (start, end))) in corners.iter().enumerate() {
            if *radius <= f32::EPSILON {
                if index == 0 || points.last().copied() != Some(*corner_point) {
                    points.push(*corner_point);
                }
                continue;
            }

            for step in 0..=segments {
                if index != 0 && step == 0 {
                    continue;
                }
                let t = step as f32 / segments as f32;
                let angle = start + (end - start) * t;
                let offset = Vec2::new(angle.cos(), angle.sin()) * *radius;
                points.push(*center + offset);
            }
        }

        points
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 圆形的几何描述。
pub struct Circle {
    /// 圆心位置。
    pub center: Vec2,
    /// 半径大小。
    pub radius: f32,
}

impl Circle {
    pub fn new(center: Vec2, radius: f32) -> Self {
        Self { center, radius }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 椭圆的几何描述。
pub struct Ellipse {
    /// 椭圆的中心点。
    pub center: Vec2,
    /// 沿 X、Y 轴的半径。
    pub radii: Vec2,
}

impl Ellipse {
    pub fn new(center: Vec2, radii: Vec2) -> Self {
        Self { center, radii }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec2_arithmetic() {
        let a = Vec2::new(1.0, 2.0);
        let b = Vec2::new(4.0, -1.0);
        assert_eq!(a + b, Vec2::new(5.0, 1.0));
        assert_eq!(a - b, Vec2::new(-3.0, 3.0));
        assert_eq!(a * 2.0, Vec2::new(2.0, 4.0));
        assert_eq!(b / 2.0, Vec2::new(2.0, -0.5));
    }

    #[test]
    fn rect_construction() {
        let rect = Rect::from_center_size(Vec2::new(0.0, 0.0), Vec2::new(4.0, 2.0));
        assert_eq!(rect.width(), 4.0);
        assert_eq!(rect.height(), 2.0);
        let corners = rect.corners();
        assert_eq!(corners[0], Vec2::new(-2.0, -1.0));
        assert_eq!(corners[2], Vec2::new(2.0, 1.0));
    }

    #[test]
    fn corner_radii_normalization_limits_pairs() {
        let radii = CornerRadii::new(30.0, 30.0, 30.0, 30.0);
        let normalized = radii.normalized(Vec2::new(40.0, 20.0));
        assert!(normalized.top_left >= 0.0 && normalized.top_left <= radii.top_left);
        assert!(normalized.top_right >= 0.0 && normalized.top_right <= radii.top_right);
        assert!(normalized.bottom_left >= 0.0 && normalized.bottom_left <= radii.bottom_left);
        assert!(normalized.bottom_right >= 0.0 && normalized.bottom_right <= radii.bottom_right);
        assert!(normalized.top_left + normalized.top_right <= 40.0 + 1.0e-4);
        assert!(normalized.bottom_left + normalized.bottom_right <= 40.0 + 1.0e-4);
        assert!(normalized.top_left + normalized.bottom_left <= 20.0 + 1.0e-4);
        assert!(normalized.top_right + normalized.bottom_right <= 20.0 + 1.0e-4);
        assert!(normalized.top_left > 0.0);
    }

    #[test]
    fn rounded_rect_path_handles_mixed_radii() {
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 80.0));
        let rounded = RoundedRect::new(rect, CornerRadii::new(20.0, 10.0, 5.0, 0.0));
        let points = rounded.to_path(4);
        assert!(points.len() > 8);
        let first = points.first().unwrap();
        let last = points.last().unwrap();
        assert!((first.y - rect.max.y).abs() < 1.0e-4);
        assert!(first.x <= rect.max.x + 1.0e-4 && first.x >= rect.min.x - 1.0e-4);
        assert!((last.y - rect.max.y).abs() < 1.0e-4);
        assert!(last.x <= rect.max.x + 1.0e-4 && last.x >= rect.min.x - 1.0e-4);
        for point in &points {
            assert!(point.x >= rect.min.x - 1.0e-4 && point.x <= rect.max.x + 1.0e-4);
            assert!(point.y >= rect.min.y - 1.0e-4 && point.y <= rect.max.y + 1.0e-4);
        }
    }
}
