//! 基于 Greiner-Hormann 的多边形布尔运算实现。

use std::collections::HashSet;

use crate::{Point2, Polygon2d};

use super::geometry::{point_in_polygon, segment_intersection};
use super::linked_polygon::LinkedPolygon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOp {
    Union,
    Intersection,
    Difference,
}

#[derive(Clone, Debug)]
struct IntersectionRecord {
    point: Point2,
    subj_node: Option<usize>,
    clip_node: Option<usize>,
}

/// 对两个简单多边形执行布尔运算。
///
/// 为了保持模块的可维护性，这里实现的是经典的 Greiner-Hormann 算法：
/// 首先对两组边求交并将交点插入链表，然后标记进入/离开状态并沿着
/// 链表巡游构造结果多边形。
pub fn apply_boolean(subject: &Polygon2d, clip: &Polygon2d, op: BooleanOp) -> Vec<Polygon2d> {
    if subject.len() < 3 {
        return Vec::new();
    }
    if clip.len() < 3 {
        return match op {
            BooleanOp::Union => vec![subject.clone()],
            BooleanOp::Intersection => Vec::new(),
            BooleanOp::Difference => vec![subject.clone()],
        };
    }

    let mut subject_lp = LinkedPolygon::from_polygon(subject);
    let mut clip_lp = LinkedPolygon::from_polygon(clip);
    if subject_lp.is_empty() || clip_lp.is_empty() {
        return Vec::new();
    }

    let mut records: Vec<IntersectionRecord> = Vec::new();
    let mut subj_map = vec![Vec::<(f32, usize)>::new(); subject.len()];
    let mut clip_map = vec![Vec::<(f32, usize)>::new(); clip.len()];

    // 逐边求交，将交点信息按所在边分组保存。
    for (i, (&a0, subject_intersections)) in subject
        .vertices()
        .iter()
        .zip(subj_map.iter_mut())
        .enumerate()
    {
        let a1 = subject.vertices()[(i + 1) % subject.len()];
        for (j, (&b0, clip_intersections)) in
            clip.vertices().iter().zip(clip_map.iter_mut()).enumerate()
        {
            let b1 = clip.vertices()[(j + 1) % clip.len()];
            if let Some((t, u, point)) = segment_intersection(a0, a1, b0, b1) {
                if is_duplicate(&records, point) {
                    continue;
                }
                let record_index = records.len();
                records.push(IntersectionRecord {
                    point,
                    subj_node: None,
                    clip_node: None,
                });
                subject_intersections.push((t, record_index));
                clip_intersections.push((u, record_index));
            }
        }
    }

    if records.is_empty() {
        return handle_no_intersection(subject, clip, op);
    }

    // 将交点插入到对应的链表中，保持边界顺序。
    insert_intersections(&mut subject_lp, &mut records, &subj_map, true);
    insert_intersections(&mut clip_lp, &mut records, &clip_map, false);

    for record in &mut records {
        if let (Some(s), Some(c)) = (record.subj_node, record.clip_node) {
            subject_lp.nodes[s].neighbor = Some(c);
            clip_lp.nodes[c].neighbor = Some(s);
        }
    }

    // 根据初始内外关系，为交点打上进入或离开的标记。
    mark_entry_exit(&mut subject_lp, &mut clip_lp, subject, clip, op);

    // 最后沿着链表遍历即可得到结果多边形集合。
    traverse_result(&mut subject_lp, &mut clip_lp, op)
}

fn handle_no_intersection(subject: &Polygon2d, clip: &Polygon2d, op: BooleanOp) -> Vec<Polygon2d> {
    let subj_inside = point_in_polygon(subject.vertices()[0], clip);
    let clip_inside = point_in_polygon(clip.vertices()[0], subject);
    match op {
        BooleanOp::Union => {
            if subj_inside {
                vec![clip.clone()]
            } else if clip_inside {
                vec![subject.clone()]
            } else {
                vec![subject.clone(), clip.clone()]
            }
        }
        BooleanOp::Intersection => {
            if subj_inside {
                vec![subject.clone()]
            } else if clip_inside {
                vec![clip.clone()]
            } else {
                Vec::new()
            }
        }
        BooleanOp::Difference => {
            if subj_inside {
                Vec::new()
            } else if clip_inside {
                vec![subject.clone(), reversed_polygon(clip)]
            } else {
                vec![subject.clone()]
            }
        }
    }
}

fn insert_intersections(
    polygon: &mut LinkedPolygon,
    records: &mut [IntersectionRecord],
    per_edge: &[Vec<(f32, usize)>],
    is_subject: bool,
) {
    for (edge_idx, list) in per_edge.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        let mut sorted = list.clone();
        sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut current = edge_idx;
        for (_, record_index) in sorted {
            let record = &records[record_index];
            let new_index = polygon.insert_after(current, record.point);
            if is_subject {
                records[record_index].subj_node = Some(new_index);
            } else {
                records[record_index].clip_node = Some(new_index);
            }
            current = new_index;
        }
    }
}

fn ordered_intersections(polygon: &LinkedPolygon) -> Vec<usize> {
    if polygon.nodes.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut index = 0usize;
    loop {
        if polygon.nodes[index].intersect && seen.insert(index) {
            result.push(index);
        }
        index = polygon.nodes[index].next;
        if index == 0 {
            break;
        }
    }
    result
}

fn mark_entry_exit(
    subject: &mut LinkedPolygon,
    clip: &mut LinkedPolygon,
    subject_poly: &Polygon2d,
    clip_poly: &Polygon2d,
    op: BooleanOp,
) {
    let subj_inside = point_in_polygon(subject_poly.vertices()[0], clip_poly);
    let mut inside = subj_inside;
    let subject_intersections = ordered_intersections(subject);
    for idx in subject_intersections {
        let entry = match op {
            BooleanOp::Union => inside,
            BooleanOp::Intersection => !inside,
            BooleanOp::Difference => !inside,
        };
        subject.nodes[idx].entry = entry;
        inside = !inside;
        if let Some(neighbor) = subject.nodes[idx].neighbor {
            let neighbor_entry = match op {
                BooleanOp::Union => !entry,
                BooleanOp::Intersection => !entry,
                BooleanOp::Difference => entry,
            };
            clip.nodes[neighbor].entry = neighbor_entry;
        }
    }
}

fn traverse_result(
    subject: &mut LinkedPolygon,
    clip: &mut LinkedPolygon,
    op: BooleanOp,
) -> Vec<Polygon2d> {
    let mut results = Vec::new();
    let mut visited = HashSet::new();
    let subject_intersections = ordered_intersections(subject);
    for start in subject_intersections {
        if visited.contains(&start) {
            continue;
        }
        if !subject.nodes[start].entry {
            continue;
        }
        let mut polygon = Vec::new();
        let mut current_poly = true; // true 表示当前在 subject
        let mut index = start;
        loop {
            if current_poly {
                visited.insert(index);
            }
            let node = if current_poly {
                &mut subject.nodes[index]
            } else {
                &mut clip.nodes[index]
            };
            if polygon.is_empty() || polygon.last() != Some(&node.point) {
                polygon.push(node.point);
            }
            node.visited = true;
            if node.intersect
                && let Some(neighbor) = node.neighbor
            {
                current_poly = !current_poly;
                index = neighbor;
                continue;
            }
            index = if current_poly {
                subject_next_index(subject, index, op)
            } else {
                clip_next_index(clip, index, op)
            };
            if current_poly && index == start {
                break;
            }
        }
        if polygon.len() >= 3 {
            results.push(Polygon2d::new(polygon));
        }
    }
    results
}

fn subject_next_index(subject: &LinkedPolygon, index: usize, op: BooleanOp) -> usize {
    match op {
        BooleanOp::Union | BooleanOp::Intersection => subject.nodes[index].next,
        BooleanOp::Difference => subject.nodes[index].next,
    }
}

fn clip_next_index(clip: &LinkedPolygon, index: usize, op: BooleanOp) -> usize {
    match op {
        BooleanOp::Union | BooleanOp::Intersection => clip.nodes[index].next,
        BooleanOp::Difference => clip.nodes[index].prev,
    }
}

fn is_duplicate(records: &[IntersectionRecord], point: Point2) -> bool {
    records.iter().any(|record| {
        (record.point.x - point.x).abs() < 1.0e-4 && (record.point.y - point.y).abs() < 1.0e-4
    })
}

fn reversed_polygon(polygon: &Polygon2d) -> Polygon2d {
    let mut verts = polygon.vertices().to_vec();
    verts.reverse();
    Polygon2d::new(verts)
}
