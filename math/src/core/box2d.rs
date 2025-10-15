//! 二维轴对齐包围盒（AABB）。
//!
//! 该类型在大多数二维几何模块中都可见，用于快速判定范围、包围
//! 多边形或作为裁剪体积。以 `min` 和 `max` 两个角点描述，其中
//! `min` 的每个分量都不大于对应的 `max` 分量。

use super::{Point2, Vec2};

/// 2D 轴对齐边界框，由最小点和最大点定义。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2d {
    /// 最小点（通常是左下角）。
    pub min: Point2,
    /// 最大点（通常是右上角）。
    pub max: Point2,
}

impl Box2d {
    /// 使用给定的最小点和最大点创建边界框。
    pub fn new(min: Point2, max: Point2) -> Self {
        Self { min, max }
    }

    /// 根据一组点创建边界框。
    ///
    /// 若迭代器为空则返回 `None`，否则返回正好覆盖所有点的最小 AABB。
    pub fn from_points(points: impl IntoIterator<Item = Point2>) -> Option<Self> {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let mut min = first;
        let mut max = first;

        for point in iter {
            min.x = min.x.min(point.x);
            min.y = min.y.min(point.y);
            max.x = max.x.max(point.x);
            max.y = max.y.max(point.y);
        }

        Some(Self { min, max })
    }

    /// 返回边界框的中心点。
    pub fn center(self) -> Point2 {
        Point2::new(
            0.5 * (self.min.x + self.max.x),
            0.5 * (self.min.y + self.max.y),
        )
    }

    /// 返回边界框的宽高向量。
    ///
    /// 可用于快速获取宽度和高度，也方便与 `Vec2` 运算组合。
    pub fn extent(self) -> Vec2 {
        Vec2::new(self.max.x - self.min.x, self.max.y - self.min.y)
    }

    /// 返回边界框的宽度。
    pub fn width(self) -> f32 {
        self.max.x - self.min.x
    }

    /// 返回边界框的高度。
    pub fn height(self) -> f32 {
        self.max.y - self.min.y
    }

    /// 使用一个点扩展边界框。
    ///
    /// 若点位于盒子外部，会增大对应方向上的 `min`/`max`。
    pub fn expand_by_point(&mut self, point: Point2) {
        self.min.x = self.min.x.min(point.x);
        self.min.y = self.min.y.min(point.y);
        self.max.x = self.max.x.max(point.x);
        self.max.y = self.max.y.max(point.y);
    }

    /// 判断边界框是否包含一个点。
    pub fn contains_point(&self, point: Point2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    /// 判断是否完全包含另外一个边界框。
    pub fn contains_box(&self, other: &Self) -> bool {
        self.contains_point(other.min) && self.contains_point(other.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aabb_from_points_computes_bounds() {
        let points = [
            Point2::new(-1.0, 2.0),
            Point2::new(3.0, -2.0),
            Point2::new(0.0, 1.0),
        ];
        let aabb = Box2d::from_points(points).unwrap();
        assert_eq!(aabb.min, Point2::new(-1.0, -2.0));
        assert_eq!(aabb.max, Point2::new(3.0, 2.0));
    }

    #[test]
    fn contains_point_checks_range() {
        let bbox = Box2d::new(Point2::new(0.0, 0.0), Point2::new(2.0, 3.0));
        assert!(bbox.contains_point(Point2::new(1.0, 1.0)));
        assert!(!bbox.contains_point(Point2::new(-0.1, 1.0)));
    }
}
