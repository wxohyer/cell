//! 二维多边形工具类型。
//!
//! 顶点按顺序存储，默认假设首尾相连构成闭合曲线。方向约定为逆时针
//! 为正，顺时针为负，这一点会体现在面积相关的函数返回值中。

use crate::core::{Box2d, Point2, Vec2};

/// 表示一个二维多边形，按顺序存储顶点。
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon2d {
    vertices: Vec<Point2>,
}

impl Polygon2d {
    /// 根据顶点创建多边形，顶点顺序决定多边形方向。
    ///
    /// 调用方需保证顶点不自交，否则面积、重心等属性计算结果未定义。
    pub fn new(vertices: Vec<Point2>) -> Self {
        Self { vertices }
    }

    /// 使用切片创建多边形的拷贝。
    pub fn from_slice(vertices: &[Point2]) -> Self {
        Self {
            vertices: vertices.to_vec(),
        }
    }

    /// 返回顶点数量。
    pub fn len(&self) -> usize {
        self.vertices.len()
    }

    /// 是否为空多边形。
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// 获取多边形的顶点切片。
    pub fn vertices(&self) -> &[Point2] {
        &self.vertices
    }

    /// 获取可变顶点切片。
    pub fn vertices_mut(&mut self) -> &mut [Point2] {
        &mut self.vertices
    }

    /// 计算有符号面积，顺时针为负，逆时针为正。
    ///
    /// 该值等价于经典的「鞋带公式」。当顶点不足三个时视为零面积。
    pub fn signed_area(&self) -> f32 {
        let n = self.vertices.len();
        if n < 3 {
            return 0.0;
        }
        let mut area = 0.0;
        for i in 0..n {
            let p0 = self.vertices[i];
            let p1 = self.vertices[(i + 1) % n];
            area += p0.x * p1.y - p1.x * p0.y;
        }
        0.5 * area
    }

    /// 计算多边形面积（始终为正）。
    pub fn area(&self) -> f32 {
        self.signed_area().abs()
    }

    /// 计算多边形的周长。
    ///
    /// 将顶点视为闭合环，因此最后一条边会连接回起点。
    pub fn perimeter(&self) -> f32 {
        let n = self.vertices.len();
        if n < 2 {
            return 0.0;
        }
        let mut length = 0.0;
        for i in 0..n {
            let p0 = self.vertices[i];
            let p1 = self.vertices[(i + 1) % n];
            length += p0.distance(p1);
        }
        length
    }

    /// 判断多边形是否为顺时针方向。
    pub fn is_clockwise(&self) -> bool {
        self.signed_area() < 0.0
    }

    /// 计算多边形的重心。
    ///
    /// 对面积过小的多边形会退化为简单平均，以避免数值问题。
    pub fn centroid(&self) -> Option<Point2> {
        let n = self.vertices.len();
        if n < 3 {
            return None;
        }
        let mut area = 0.0;
        let mut cx = 0.0;
        let mut cy = 0.0;
        for i in 0..n {
            let p0 = self.vertices[i];
            let p1 = self.vertices[(i + 1) % n];
            let cross = p0.x * p1.y - p1.x * p0.y;
            area += cross;
            cx += (p0.x + p1.x) * cross;
            cy += (p0.y + p1.y) * cross;
        }
        if area.abs() <= f32::EPSILON {
            // 面积过小，退化为简单平均。
            let count = n as f32;
            let sum = self
                .vertices
                .iter()
                .fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
            return Some(Point2::new(sum.x / count, sum.y / count));
        }
        area *= 0.5;
        let scale = 1.0 / (6.0 * area);
        Some(Point2::new(cx * scale, cy * scale))
    }

    /// 计算包围盒。
    ///
    /// 如果多边形为空则返回 `None`。
    pub fn bounding_box(&self) -> Option<Box2d> {
        Box2d::from_points(self.vertices.iter().copied())
    }

    /// 追加顶点。
    pub fn push(&mut self, point: Point2) {
        self.vertices.push(point);
    }

    /// 顶点迭代器，便于与标准库算法结合使用。
    pub fn iter(&self) -> impl Iterator<Item = &Point2> {
        self.vertices.iter()
    }
}

impl Default for Polygon2d {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
        }
    }
}

impl IntoIterator for Polygon2d {
    type Item = Point2;
    type IntoIter = std::vec::IntoIter<Point2>;

    fn into_iter(self) -> Self::IntoIter {
        self.vertices.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_and_perimeter_of_square() {
        let poly = Polygon2d::from_slice(&[
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
        ]);
        assert!((poly.area() - 1.0).abs() < 1.0e-6);
        assert!((poly.perimeter() - 4.0).abs() < 1.0e-6);
        assert!(!poly.is_clockwise());
        let centroid = poly.centroid().unwrap();
        assert!((centroid.x - 0.5).abs() < 1.0e-6);
        assert!((centroid.y - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn bounding_box_matches_vertices() {
        let poly = Polygon2d::from_slice(&[
            Point2::new(-1.0, 0.5),
            Point2::new(2.0, -0.5),
            Point2::new(1.0, 3.0),
        ]);
        let bbox = poly.bounding_box().unwrap();
        assert_eq!(bbox.min, Point2::new(-1.0, -0.5));
        assert_eq!(bbox.max, Point2::new(2.0, 3.0));
    }
}
