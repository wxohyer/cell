//! Lightweight 2D uniform-grid spatial index for Blueprint canvas nodes.
//!
//! Enables O(visible) viewport culling and fast pointer hit-testing for large
//! graphs without per-frame full-graph linear scans.

use math::{Rect, Vec2};
use std::collections::HashMap;

const DEFAULT_CELL_SIZE: f32 = 512.0;

#[derive(Clone, Debug)]
pub struct CanvasSpatialIndex {
    cell_size: f32,
    rects: Vec<Rect>,
    buckets: HashMap<(i32, i32), Vec<usize>>,
}

impl CanvasSpatialIndex {
    pub fn build(rects: impl IntoIterator<Item = Rect>) -> Self {
        Self::build_with_cell_size(rects, DEFAULT_CELL_SIZE)
    }

    pub fn build_with_cell_size(rects: impl IntoIterator<Item = Rect>, cell_size: f32) -> Self {
        let cell_size = cell_size.max(32.0);
        let rects: Vec<Rect> = rects.into_iter().collect();
        let mut buckets: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (idx, rect) in rects.iter().enumerate() {
            let (min_cx, min_cy, max_cx, max_cy) = cell_bounds(*rect, cell_size);
            for cx in min_cx..=max_cx {
                for cy in min_cy..=max_cy {
                    buckets.entry((cx, cy)).or_default().push(idx);
                }
            }
        }
        Self {
            cell_size,
            rects,
            buckets,
        }
    }

    pub fn len(&self) -> usize {
        self.rects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Returns indices of all items whose AABB intersects `viewport`, deduplicated
    /// and sorted in ascending draw order.
    pub fn query_rect(&self, viewport: Rect) -> Vec<usize> {
        if self.rects.is_empty() {
            return Vec::new();
        }
        let (min_cx, min_cy, max_cx, max_cy) = cell_bounds(viewport, self.cell_size);
        let mut hits = Vec::new();
        for cx in min_cx..=max_cx {
            for cy in min_cy..=max_cy {
                if let Some(bucket) = self.buckets.get(&(cx, cy)) {
                    for &idx in bucket {
                        if rects_intersect(self.rects[idx], viewport) {
                            hits.push(idx);
                        }
                    }
                }
            }
        }
        hits.sort_unstable();
        hits.dedup();
        hits
    }

    /// Returns the topmost (highest index / last painted) item containing `point`.
    pub fn hit_test_topmost(&self, point: Vec2) -> Option<usize> {
        if self.rects.is_empty() {
            return None;
        }
        let cx = (point.x / self.cell_size).floor() as i32;
        let cy = (point.y / self.cell_size).floor() as i32;
        let bucket = self.buckets.get(&(cx, cy))?;
        bucket
            .iter()
            .rev()
            .copied()
            .find(|&idx| rect_contains(self.rects[idx], point))
    }
}

fn cell_bounds(rect: Rect, cell_size: f32) -> (i32, i32, i32, i32) {
    let min_x = rect.min.x.min(rect.max.x);
    let max_x = rect.min.x.max(rect.max.x);
    let min_y = rect.min.y.min(rect.max.y);
    let max_y = rect.min.y.max(rect.max.y);
    let min_cx = (min_x / cell_size).floor() as i32;
    let max_cx = (max_x / cell_size).floor() as i32;
    let min_cy = (min_y / cell_size).floor() as i32;
    let max_cy = (max_y / cell_size).floor() as i32;
    (min_cx, min_cy, max_cx, max_cy)
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

fn rect_contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_index_culls_offscreen_nodes_and_preserves_draw_order() {
        let rects = vec![
            Rect::from_min_max(Vec2::new(-1200.0, -400.0), Vec2::new(-1000.0, -300.0)),
            Rect::from_min_max(Vec2::new(40.0, 50.0), Vec2::new(260.0, 180.0)),
            // Large node spanning multiple 512x512 grid cells
            Rect::from_min_max(Vec2::new(400.0, 400.0), Vec2::new(1100.0, 900.0)),
            Rect::from_min_max(Vec2::new(3000.0, 3000.0), Vec2::new(3200.0, 3100.0)),
        ];
        let index = CanvasSpatialIndex::build(rects);
        assert_eq!(index.len(), 4);

        let viewport = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        assert_eq!(index.query_rect(viewport), vec![1, 2]);

        let negative_viewport =
            Rect::from_min_max(Vec2::new(-1300.0, -500.0), Vec2::new(-900.0, -200.0));
        assert_eq!(index.query_rect(negative_viewport), vec![0]);
    }

    #[test]
    fn spatial_index_returns_topmost_overlapping_node() {
        let rects = vec![
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 200.0)),
            Rect::from_min_max(Vec2::new(50.0, 50.0), Vec2::new(250.0, 250.0)),
        ];
        let index = CanvasSpatialIndex::build(rects);
        assert_eq!(index.hit_test_topmost(Vec2::new(20.0, 20.0)), Some(0));
        assert_eq!(index.hit_test_topmost(Vec2::new(100.0, 100.0)), Some(1));
        assert_eq!(index.hit_test_topmost(Vec2::new(300.0, 300.0)), None);
    }
}
