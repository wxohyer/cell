//! 二维闭合环结构。
//!
//! `Loop` 表示首尾闭合的顶点序列，常用于曲线运算或布尔操作的输
//! 入/输出。与 [`Polygon2d`] 的区别在于它显式保留了闭合点，从而在
//! 迭代时不必额外处理补尾逻辑。

use crate::core::Point2;

use super::Polygon2d;

/// 表示一个闭合的二维环。
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    vertices: Vec<Point2>,
}

impl Loop {
    /// 使用一组点创建闭合环，如果首尾未闭合则自动闭合。
    ///
    /// 当提供的顶点少于两个时不会追加闭合点，以保持输入不变。
    pub fn new(vertices: Vec<Point2>) -> Self {
        let mut vertices = vertices;
        if vertices.len() >= 2 && vertices.first() != vertices.last() {
            if let Some(first) = vertices.first().copied() {
                vertices.push(first);
            }
        }
        Self { vertices }
    }

    /// 通过多边形创建闭合环。
    ///
    /// 多边形不会包含重复的闭合点，因此此函数会自动补上末尾顶点。
    pub fn from_polygon(polygon: &Polygon2d) -> Self {
        Self::new(polygon.vertices().to_vec())
    }

    /// 获取顶点切片。
    pub fn vertices(&self) -> &[Point2] {
        &self.vertices
    }

    /// 顶点数量（包含闭合点）。
    pub fn len(&self) -> usize {
        self.vertices.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// 将环转换为多边形（会移除末尾的重复顶点）。
    ///
    /// 若环已显式闭合，则丢弃最后一个重复顶点；否则直接拷贝。
    pub fn to_polygon(&self) -> Polygon2d {
        if self.vertices.len() >= 2 && self.vertices.first() == self.vertices.last() {
            Polygon2d::from_slice(&self.vertices[..self.vertices.len() - 1])
        } else {
            Polygon2d::from_slice(&self.vertices)
        }
    }

    /// 翻转顶点顺序。
    ///
    /// 保证结果依旧闭合，并尽量维持原有的首顶点位置。
    pub fn reverse(&mut self) {
        if self.vertices.len() <= 1 {
            return;
        }
        let was_closed = self.vertices.first() == self.vertices.last();
        let closing_point = if was_closed {
            self.vertices.pop()
        } else {
            None
        };
        self.vertices.reverse();
        if was_closed {
            if let Some(first) = self.vertices.first().copied() {
                self.vertices.push(first);
            }
        } else if let Some(point) = closing_point {
            self.vertices.push(point);
        }
    }
}

impl Default for Loop {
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
    fn loop_closes_automatically() {
        let mut ring = Loop::new(vec![
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
        ]);
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.vertices().first(), ring.vertices().last());
        ring.reverse();
        assert_eq!(ring.vertices().first(), ring.vertices().last());
    }
}
