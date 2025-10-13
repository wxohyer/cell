//! 将多边形表示为环状链表，便于插入交点。

use crate::core::{Point2, Polygon2d};

/// 双向循环链表节点，用于描述多边形顶点及交点。
#[derive(Clone, Debug)]
pub struct Node {
    pub point: Point2,
    pub next: usize,
    pub prev: usize,
    pub neighbor: Option<usize>,
    pub intersect: bool,
    pub entry: bool,
    pub visited: bool,
}

impl Node {
    pub fn new(point: Point2) -> Self {
        Self {
            point,
            next: 0,
            prev: 0,
            neighbor: None,
            intersect: false,
            entry: false,
            visited: false,
        }
    }
}

/// 描述一个循环链表形式的多边形。
///
/// 布尔运算过程中需要频繁在边上插入交点，因此采用邻接索引的环形
/// 链表结构可以避免反复分配和移动顶点数据。
#[derive(Clone, Debug)]
pub struct LinkedPolygon {
    pub nodes: Vec<Node>,
}

impl LinkedPolygon {
    pub fn from_polygon(polygon: &Polygon2d) -> Self {
        let mut nodes: Vec<Node> = polygon.vertices().iter().map(|&p| Node::new(p)).collect();
        let len = nodes.len();
        for i in 0..len {
            let next = (i + 1) % len;
            let prev = (i + len - 1) % len;
            nodes[i].next = next;
            nodes[i].prev = prev;
        }
        Self { nodes }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// 在指定节点之后插入交点，返回新节点索引。
    pub fn insert_after(&mut self, index: usize, point: Point2) -> usize {
        let new_index = self.nodes.len();
        let next_index = self.nodes[index].next;
        self.nodes.push(Node {
            point,
            next: next_index,
            prev: index,
            neighbor: None,
            intersect: true,
            entry: false,
            visited: false,
        });
        self.nodes[index].next = new_index;
        self.nodes[next_index].prev = new_index;
        new_index
    }
}
