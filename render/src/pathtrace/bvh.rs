//! Fast 16-bin Centroid SAH BVH2 builder for both per-mesh BLAS and scene TLAS.
//! Sibling children are allocated in contiguous pairs `(left_first, left_first + 1)` so
//! every node fits in 32 bytes (`aabb_min`, `left_first`, `aabb_max`, `count`).
use super::input::TraceResult;
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuBvhNode {
    pub aabb_min: [f32; 3],
    /// When `count == 0` (internal node), index of left child (`right = left_first + 1`).
    /// When `count > 0` (leaf node), starting index in the reordered primitive/instance array.
    pub left_first: u32,
    pub aabb_max: [f32; 3],
    pub count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct BvhPrimitive {
    pub index: u32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub centroid: [f32; 3],
}

pub struct BuiltBvh {
    pub nodes: Vec<GpuBvhNode>,
    pub order: Vec<u32>,
}

const BINS: usize = 16;

#[derive(Clone, Copy)]
struct Aabb {
    min: [f32; 3],
    max: [f32; 3],
}

impl Aabb {
    const EMPTY: Self = Self {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    #[inline]
    fn grow_point(&mut self, p: [f32; 3]) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }

    #[inline]
    fn grow_aabb(&mut self, lo: [f32; 3], hi: [f32; 3]) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(lo[i]);
            self.max[i] = self.max[i].max(hi[i]);
        }
    }

    #[inline]
    fn half_area(self) -> f32 {
        let dx = (self.max[0] - self.min[0]).max(0.0);
        let dy = (self.max[1] - self.min[1]).max(0.0);
        let dz = (self.max[2] - self.min[2]).max(0.0);
        dx * dy + dy * dz + dz * dx
    }
}

pub fn build_bvh(
    mut prims: Vec<BvhPrimitive>,
    max_leaf_size: u32,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<BuiltBvh> {
    if prims.is_empty() {
        return Ok(BuiltBvh {
            nodes: vec![GpuBvhNode {
                aabb_min: [0.0; 3],
                left_first: 0,
                aabb_max: [0.0; 3],
                count: 0,
            }],
            order: Vec::new(),
        });
    }
    let max_leaf = max_leaf_size.max(1) as usize;
    let mut nodes = Vec::with_capacity(prims.len() * 2);
    nodes.push(GpuBvhNode::default());

    struct Task {
        node_idx: usize,
        depth: u32,
        start: usize,
        end: usize,
    }
    let mut stack = Vec::with_capacity(64);
    stack.push(Task {
        node_idx: 0,
        depth: 0,
        start: 0,
        end: prims.len(),
    });

    let mut steps = 0usize;
    while let Some(task) = stack.pop() {
        steps += 1;
        if steps & 255 == 0 && cancelled() {
            return Err("BVH build cancelled".into());
        }
        let slice = &mut prims[task.start..task.end];
        let count = slice.len();
        let mut bounds = Aabb::EMPTY;
        let mut cbounds = Aabb::EMPTY;
        for p in slice.iter() {
            bounds.grow_aabb(p.aabb_min, p.aabb_max);
            cbounds.grow_point(p.centroid);
        }

        // The WGSL traversal can defer one sibling per level. At the stack
        // limit keep the remaining primitives in one leaf instead of losing hits.
        if count <= max_leaf || task.depth == 32 {
            nodes[task.node_idx] = GpuBvhNode {
                aabb_min: bounds.min,
                left_first: task.start as u32,
                aabb_max: bounds.max,
                count: count as u32,
            };
            continue;
        }

        let parent_area = bounds.half_area().max(1e-20);
        let leaf_cost = count as f32;
        let mut best_cost = f32::INFINITY;
        let mut best_axis = 0usize;
        let mut best_split_pos = 0.0f32;

        // Evaluate all 3 axes on medium subtrees and longest centroid axis on very large subtrees.
        let longest_axis = {
            let ex = cbounds.max[0] - cbounds.min[0];
            let ey = cbounds.max[1] - cbounds.min[1];
            let ez = cbounds.max[2] - cbounds.min[2];
            if ex >= ey && ex >= ez {
                0
            } else if ey >= ez {
                1
            } else {
                2
            }
        };
        let axes: &[usize] = if count <= 4096 {
            &[0, 1, 2]
        } else {
            match longest_axis {
                0 => &[0],
                1 => &[1],
                _ => &[2],
            }
        };

        for &axis in axes {
            let cmin = cbounds.min[axis];
            let cmax = cbounds.max[axis];
            let extent = cmax - cmin;
            if extent <= 1e-12 {
                continue;
            }
            let mut bin_bounds = [Aabb::EMPTY; BINS];
            let mut bin_counts = [0u32; BINS];
            let scale = BINS as f32 / extent;
            for p in slice.iter() {
                let b = (((p.centroid[axis] - cmin) * scale) as usize).min(BINS - 1);
                bin_counts[b] += 1;
                bin_bounds[b].grow_aabb(p.aabb_min, p.aabb_max);
            }

            let mut left_area = [0.0f32; BINS - 1];
            let mut left_count = [0u32; BINS - 1];
            let mut cur_box = Aabb::EMPTY;
            let mut cur_cnt = 0u32;
            for i in 0..(BINS - 1) {
                cur_cnt += bin_counts[i];
                if bin_counts[i] > 0 {
                    cur_box.grow_aabb(bin_bounds[i].min, bin_bounds[i].max);
                }
                left_count[i] = cur_cnt;
                left_area[i] = if cur_cnt > 0 {
                    cur_box.half_area()
                } else {
                    0.0
                };
            }

            cur_box = Aabb::EMPTY;
            cur_cnt = 0;
            for i in (0..(BINS - 1)).rev() {
                let r_bin = i + 1;
                cur_cnt += bin_counts[r_bin];
                if bin_counts[r_bin] > 0 {
                    cur_box.grow_aabb(bin_bounds[r_bin].min, bin_bounds[r_bin].max);
                }
                let l_cnt = left_count[i];
                if l_cnt == 0 || cur_cnt == 0 {
                    continue;
                }
                let r_area = cur_box.half_area();
                let cost =
                    1.0 + (l_cnt as f32 * left_area[i] + cur_cnt as f32 * r_area) / parent_area;
                if cost < best_cost {
                    best_cost = cost;
                    best_axis = axis;
                    best_split_pos = cmin + extent * ((i + 1) as f32 / BINS as f32);
                }
            }
        }

        if best_cost >= leaf_cost && count <= max_leaf.max(8) {
            nodes[task.node_idx] = GpuBvhNode {
                aabb_min: bounds.min,
                left_first: task.start as u32,
                aabb_max: bounds.max,
                count: count as u32,
            };
            continue;
        }

        let mid_local = if best_cost.is_finite() {
            let mut i = 0usize;
            let mut j = count;
            while i < j {
                if slice[i].centroid[best_axis] < best_split_pos {
                    i += 1;
                } else {
                    j -= 1;
                    slice.swap(i, j);
                }
            }
            if i == 0 || i == count {
                let mid = count / 2;
                slice.select_nth_unstable_by(mid, |a, b| {
                    a.centroid[longest_axis].total_cmp(&b.centroid[longest_axis])
                });
                mid
            } else {
                i
            }
        } else {
            let mid = count / 2;
            slice.select_nth_unstable_by(mid, |a, b| {
                a.centroid[longest_axis].total_cmp(&b.centroid[longest_axis])
            });
            mid
        };

        let split = task.start + mid_local;
        let left_child = nodes.len();
        nodes.push(GpuBvhNode::default());
        nodes.push(GpuBvhNode::default());
        nodes[task.node_idx] = GpuBvhNode {
            aabb_min: bounds.min,
            left_first: left_child as u32,
            aabb_max: bounds.max,
            count: 0,
        };
        // Push right first so left is processed first (cache-friendly preorder).
        stack.push(Task {
            depth: task.depth + 1,
            node_idx: left_child + 1,
            start: split,
            end: task.end,
        });
        stack.push(Task {
            depth: task.depth + 1,
            node_idx: left_child,
            start: task.start,
            end: split,
        });
    }

    let order = prims.into_iter().map(|p| p.index).collect();
    Ok(BuiltBvh { nodes, order })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skewed_sah_tree_fits_gpu_stack_without_losing_primitives() {
        let prims = (0..600)
            .map(|index| {
                let x = 2.0_f32.powf(index as f32 / 6.0 - 50.0);
                BvhPrimitive {
                    index,
                    centroid: [x, 0., 0.],
                    aabb_min: [x, -0.1, -0.1],
                    aabb_max: [x, 0.1, 0.1],
                }
            })
            .collect();
        let tree = build_bvh(prims, 1, &|| false).unwrap();
        let mut pending = vec![(0, 0)];
        let mut indices = Vec::new();
        while let Some((node, depth)) = pending.pop() {
            let n = tree.nodes[node];
            let start = n.left_first as usize;
            if n.count == 0 {
                assert!(depth < 32);
                pending.push((start, depth + 1));
                pending.push((start + 1, depth + 1));
            } else {
                indices.extend_from_slice(&tree.order[start..start + n.count as usize]);
            }
        }
        indices.sort_unstable();
        assert_eq!(indices, (0..600).collect::<Vec<_>>());
    }
}
