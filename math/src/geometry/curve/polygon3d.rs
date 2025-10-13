//! 三维多边形工具类型。
//!
//! 顶点按顺序存储，通常位于同一平面上。与二维版本相比主要区别在于
//! 面积、法线等计算使用 Newell 算法，以避免先投影再计算所带来的误差。

use crate::core::{Box3d, Point3, Vec3};

/// 表示一个三维多边形，按顺序存储顶点。
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon3d {
    vertices: Vec<Point3>,
}

impl Polygon3d {
    /// 根据顶点创建多边形。
    ///
    /// 假设输入顶点大致共面。对于严重不共面的数据，面积/法线结果不可靠。
    pub fn new(vertices: Vec<Point3>) -> Self {
        Self { vertices }
    }

    /// 返回顶点数量。
    pub fn len(&self) -> usize {
        self.vertices.len()
    }

    /// 多边形是否为空。
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// 顶点切片。
    pub fn vertices(&self) -> &[Point3] {
        &self.vertices
    }

    /// 顶点可变切片。
    pub fn vertices_mut(&mut self) -> &mut [Point3] {
        &mut self.vertices
    }

    /// 计算 Newell 法线（未归一化）。
    ///
    /// Newell 法线对轻微的数值噪声更稳定，可用于推导面积或单位法线。
    pub fn normal(&self) -> Vec3 {
        let n = self.vertices.len();
        if n < 3 {
            return Vec3::ZERO;
        }
        let mut normal = Vec3::ZERO;
        for i in 0..n {
            let current = self.vertices[i];
            let next = self.vertices[(i + 1) % n];
            normal.x += (current.y - next.y) * (current.z + next.z);
            normal.y += (current.z - next.z) * (current.x + next.x);
            normal.z += (current.x - next.x) * (current.y + next.y);
        }
        normal
    }

    /// 计算单位法线，如果退化则返回零向量。
    pub fn unit_normal(&self) -> Vec3 {
        self.normal().normalize_or_zero()
    }

    /// 计算多边形面积。
    ///
    /// 实际上是 `normal` 向量长度的一半。
    pub fn area(&self) -> f32 {
        0.5 * self.normal().length()
    }

    /// 计算几何中心（简单平均）。
    ///
    /// 相当于对顶点求平均值，不依赖三角化，因此适合共面点集。
    pub fn centroid(&self) -> Option<Point3> {
        let n = self.vertices.len();
        if n == 0 {
            return None;
        }
        let sum = self
            .vertices
            .iter()
            .fold(Vec3::ZERO, |acc, p| acc + p.to_vec3());
        Some(Point3::from(sum / n as f32))
    }

    /// 计算包围盒。
    ///
    /// 如果多边形为空则返回 `None`。
    pub fn bounding_box(&self) -> Option<Box3d> {
        Box3d::from_points(self.vertices.iter().copied())
    }

    /// 顶点迭代器，便于与标准库算法结合使用。
    pub fn iter(&self) -> impl Iterator<Item = &Point3> {
        self.vertices.iter()
    }
}

impl Default for Polygon3d {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_area_matches_cross_product() {
        let poly = Polygon3d::new(vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ]);
        assert!((poly.area() - 0.5).abs() < 1.0e-6);
        let normal = poly.unit_normal();
        assert!((normal.z - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn bounding_box_exists() {
        let poly = Polygon3d::new(vec![
            Point3::new(-1.0, 0.0, 2.0),
            Point3::new(2.0, 1.0, -1.0),
            Point3::new(0.0, 3.0, 1.0),
        ]);
        let bbox = poly.bounding_box().unwrap();
        assert_eq!(bbox.min, Point3::new(-1.0, 0.0, -1.0));
        assert_eq!(bbox.max, Point3::new(2.0, 3.0, 2.0));
    }
}
