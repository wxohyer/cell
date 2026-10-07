//! Fixed 16-bin object SAH, with bounded depth and cancellable in-place fallback.
//! Items always move as complete (bounds, payload) tuples. No primitive duplication,
//! heap bin arrays, or unadmitted node growth is allowed here.
use super::{Bounds, GpuBvhNode, TraceResult};
use std::cmp::Ordering;

/// Aggregate over all built BLAS (including unreferenced meshes) and the TLAS.
/// Counts explain builder work, not GPU time. Scratch is fixed on the stack.
#[derive(Clone, Copy, Debug, Default)]
pub struct BvhBuildStatistics {
    pub nodes: usize,
    pub leaves: usize,
    pub maximum_depth: u32,
    pub sah_splits: usize,
    pub median_fallbacks: usize,
    pub median_fallback_items: usize,
    pub median_sorted_items: usize,
}

const BINS: usize = 16;
const LEAF_ITEMS: usize = 4;
const MAX_DEPTH: u32 = 47;
const CHECK_INTERVAL: usize = 1024;

#[derive(Clone, Copy)]
struct Bin {
    bounds: Bounds,
    count: usize,
}
impl Bin {
    fn empty() -> Self {
        Self {
            bounds: Bounds::empty(),
            count: 0,
        }
    }
    fn append(&mut self, bounds: Bounds, count: usize) {
        if count != 0 {
            self.bounds = union(self.bounds, bounds);
            self.count += count;
        }
    }
}

#[derive(Clone, Copy)]
struct Split {
    axis: usize,
    last_left_bin: usize,
    minimum: f64,
    extent: f64,
    cost: f64,
    left_count: usize,
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    Bounds {
        min: std::array::from_fn(|axis| a.min[axis].min(b.min[axis])),
        max: std::array::from_fn(|axis| a.max[axis].max(b.max[axis])),
    }
}

fn finite_nonempty(bounds: Bounds) -> bool {
    (0..3).all(|axis| {
        bounds.min[axis].is_finite()
            && bounds.max[axis].is_finite()
            && bounds.min[axis] <= bounds.max[axis]
    })
}

fn area(bounds: Bounds) -> f64 {
    if !finite_nonempty(bounds) {
        return 0.;
    }
    let d: [f64; 3] = std::array::from_fn(|axis| bounds.max[axis] as f64 - bounds.min[axis] as f64);
    2. * (d[0] * d[1] + d[0] * d[2] + d[1] * d[2])
}

fn centroid(bounds: Bounds, axis: usize) -> f64 {
    (bounds.min[axis] as f64 + bounds.max[axis] as f64) * 0.5
}

fn bin_index(bounds: Bounds, split: Split) -> usize {
    // The scan and partition share exactly this f64 expression. In particular,
    // the maximum centroid belongs to bin15 rather than an out-of-range bin16.
    (((centroid(bounds, split.axis) - split.minimum) / split.extent * BINS as f64) as usize)
        .min(BINS - 1)
}

fn check_item(index: usize, check: &dyn Fn() -> TraceResult<()>) -> TraceResult<()> {
    if index % CHECK_INTERVAL == 0 {
        check()?;
    }
    Ok(())
}

fn median_levels(mut count: usize) -> u32 {
    let mut levels = 0;
    while count > LEAF_ITEMS {
        count = count / 2 + count % 2;
        levels += 1;
    }
    levels
}

fn median_fits(count: usize, depth: u32) -> bool {
    depth <= MAX_DEPTH && median_levels(count) <= MAX_DEPTH - depth
}

fn scan<T>(
    items: &[(Bounds, T)],
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<(Bounds, [f64; 3], [f64; 3])> {
    let mut bounds = Bounds::empty();
    let mut minimum = [f64::INFINITY; 3];
    let mut maximum = [f64::NEG_INFINITY; 3];
    for (i, (b, _)) in items.iter().enumerate() {
        check_item(i, check)?;
        if !finite_nonempty(*b) {
            return Err("non-finite or empty BVH item bounds".into());
        }
        bounds = union(bounds, *b);
        for axis in 0..3 {
            let c = centroid(*b, axis);
            minimum[axis] = minimum[axis].min(c);
            maximum[axis] = maximum[axis].max(c);
        }
    }
    check()?;
    Ok((bounds, minimum, maximum))
}

fn choose_split<T>(
    items: &[(Bounds, T)],
    bounds: Bounds,
    minimum: [f64; 3],
    maximum: [f64; 3],
    depth: u32,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<Option<Split>> {
    let parent_area = area(bounds);
    if parent_area <= 0. || !parent_area.is_finite() {
        return Ok(None);
    }
    let mut best: Option<Split> = None;
    // Strict cost comparison retains the first tie: axis X/Y/Z, then low/high
    // split bin. No platform-specific sort/hash iteration determines the choice.
    for axis in 0..3 {
        let extent = maximum[axis] - minimum[axis];
        if extent <= 0. || !extent.is_finite() {
            continue;
        }
        let template = Split {
            axis,
            last_left_bin: 0,
            minimum: minimum[axis],
            extent,
            cost: 0.,
            left_count: 0,
        };
        let mut bins = [Bin::empty(); BINS];
        for (i, (b, _)) in items.iter().enumerate() {
            check_item(i, check)?;
            bins[bin_index(*b, template)].append(*b, 1);
        }
        let mut suffix = [Bin::empty(); BINS];
        let mut right = Bin::empty();
        for i in (0..BINS).rev() {
            right.append(bins[i].bounds, bins[i].count);
            suffix[i] = right;
        }
        let mut left = Bin::empty();
        for i in 0..BINS - 1 {
            left.append(bins[i].bounds, bins[i].count);
            let right = suffix[i + 1];
            if left.count == 0 || right.count == 0 {
                continue;
            }
            // A median fallback on each child must still end at depth<=47.
            // median_levels(n) halves ceil(n/2) until <=4. Thus this predicate
            // proves a safe completion even if no later SAH candidate is usable;
            // accepting it at every split inductively bounds both tree and the
            // shader's separate 64-entry DFS stacks (at most depth+1 entries).
            if !median_fits(left.count, depth + 1) || !median_fits(right.count, depth + 1) {
                continue;
            }
            let cost = 1.
                + (area(left.bounds) * left.count as f64 + area(right.bounds) * right.count as f64)
                    / parent_area;
            // A non-improving proposal falls back to balanced median. It never
            // produces a huge leaf that would change the traversal work bound.
            if cost.is_finite()
                && cost < items.len() as f64
                && best.is_none_or(|previous| cost < previous.cost)
            {
                best = Some(Split {
                    last_left_bin: i,
                    cost,
                    left_count: left.count,
                    ..template
                });
            }
        }
        check()?;
    }
    Ok(best)
}

fn partition<T>(
    items: &mut [(Bounds, T)],
    split: Split,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<usize> {
    let mut first = 0;
    let mut end = items.len();
    let mut visited = 0;
    while first < end {
        check_item(visited, check)?;
        visited += 1;
        if bin_index(items[first].0, split) <= split.last_left_bin {
            first += 1;
        } else {
            end -= 1;
            items.swap(first, end);
        }
    }
    check()?;
    if first != split.left_count || first == 0 || first == items.len() {
        return Err("inconsistent BVH bin partition".into());
    }
    Ok(first)
}

fn compare(a: Bounds, b: Bounds, axis: usize) -> Ordering {
    for component in [axis, (axis + 1) % 3, (axis + 2) % 3] {
        let order = centroid(a, component).total_cmp(&centroid(b, component));
        if order != Ordering::Equal {
            return order;
        }
    }
    for component in 0..3 {
        let order = a.min[component]
            .total_cmp(&b.min[component])
            .then(a.max[component].total_cmp(&b.max[component]));
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

fn checked_compare(
    a: Bounds,
    b: Bounds,
    axis: usize,
    operations: &mut usize,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<Ordering> {
    check_item(*operations, check)?;
    *operations += 1;
    Ok(compare(a, b, axis))
}

fn sift<T>(
    items: &mut [(Bounds, T)],
    mut root: usize,
    end: usize,
    axis: usize,
    operations: &mut usize,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<()> {
    // Heap children only exist for root<end/2. This also avoids index overflow.
    while root < end / 2 {
        let mut child = root * 2 + 1;
        if child + 1 < end
            && checked_compare(items[child].0, items[child + 1].0, axis, operations, check)?.is_lt()
        {
            child += 1;
        }
        if !checked_compare(items[root].0, items[child].0, axis, operations, check)?.is_lt() {
            break;
        }
        items.swap(root, child);
        root = child;
    }
    Ok(())
}

fn median_partition<T>(
    items: &mut [(Bounds, T)],
    minimum: [f64; 3],
    maximum: [f64; 3],
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<usize> {
    let mut axis = 0;
    for candidate in 1..3 {
        if maximum[candidate] - minimum[candidate] > maximum[axis] - minimum[axis] {
            axis = candidate;
        }
    }
    if maximum[axis] > minimum[axis] {
        // std::select_nth_unstable has no cancellation callback. Cancellable
        // deterministic heapsort uses O(1) scratch and O(n log n) comparisons;
        // the median prefix has the same balanced size guarantee afterwards.
        let mut operations = 0;
        let count = items.len();
        for root in (0..count / 2).rev() {
            sift(items, root, count, axis, &mut operations, check)?;
        }
        for end in (1..count).rev() {
            check_item(operations, check)?;
            operations += 1;
            items.swap(0, end);
            sift(items, 0, end, axis, &mut operations, check)?;
        }
    }
    // Identical centroids need no permutation: either half is a valid median.
    check()?;
    Ok(items.len() / 2)
}

#[cfg(test)]
pub(super) fn build_bvh<T>(
    nodes: &mut Vec<GpuBvhNode>,
    items: &mut [(Bounds, T)],
    base: u32,
    depth: u32,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<u32> {
    build_bvh_with_stats(
        nodes,
        items,
        base,
        depth,
        check,
        &mut BvhBuildStatistics::default(),
    )
}

pub(super) fn build_bvh_with_stats<T>(
    nodes: &mut Vec<GpuBvhNode>,
    items: &mut [(Bounds, T)],
    base: u32,
    depth: u32,
    check: &dyn Fn() -> TraceResult<()>,
    statistics: &mut BvhBuildStatistics,
) -> TraceResult<u32> {
    check()?;
    if items.is_empty() || !median_fits(items.len(), depth) {
        return Err("empty or over-depth BVH".into());
    }
    let count = u32::try_from(items.len()).map_err(|_| "BVH item count overflow")?;
    base.checked_add(count - 1)
        .ok_or("BVH item index overflow")?;
    let (bounds, minimum, maximum) = scan(items, check)?;
    let index = u32::try_from(nodes.len()).map_err(|_| "BVH node index overflow")?;
    if nodes.len() == nodes.capacity() {
        return Err("BVH node capacity exceeded".into());
    }
    let epsilon = (0..3)
        .map(|axis| bounds.min[axis].abs().max(bounds.max[axis].abs()))
        .fold(1.0f32, f32::max)
        * 2e-6;
    if (0..3).any(|axis| {
        !(bounds.min[axis] - epsilon).is_finite() || !(bounds.max[axis] + epsilon).is_finite()
    }) {
        return Err("BVH expanded bounds are non-finite".into());
    }
    statistics.nodes += 1;
    statistics.maximum_depth = statistics.maximum_depth.max(depth);
    nodes.push(GpuBvhNode {
        min: [
            bounds.min[0] - epsilon,
            bounds.min[1] - epsilon,
            bounds.min[2] - epsilon,
            0.,
        ],
        max: [
            bounds.max[0] + epsilon,
            bounds.max[1] + epsilon,
            bounds.max[2] + epsilon,
            0.,
        ],
        links: [0, 0, base, count],
    });
    if items.len() > LEAF_ITEMS {
        let mid = match choose_split(items, bounds, minimum, maximum, depth, check)? {
            Some(split) => {
                statistics.sah_splits += 1;
                partition(items, split, check)?
            }
            None => {
                statistics.median_fallbacks += 1;
                statistics.median_fallback_items += items.len();
                if (0..3).any(|axis| maximum[axis] > minimum[axis]) {
                    statistics.median_sorted_items += items.len();
                }
                median_partition(items, minimum, maximum, check)?
            }
        };
        let right_base = base
            .checked_add(mid as u32)
            .ok_or("BVH item index overflow")?;
        let (left, right) = items.split_at_mut(mid);
        let a = build_bvh_with_stats(nodes, left, base, depth + 1, check, statistics)?;
        let b = build_bvh_with_stats(nodes, right, right_base, depth + 1, check, statistics)?;
        nodes[index as usize].links = [a, b, 0, 0];
    } else {
        statistics.leaves += 1;
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Payload {
        id: usize,
        attributes: [usize; 7],
    }

    fn item(id: usize, min: [f32; 3], max: [f32; 3]) -> (Bounds, Payload) {
        (
            Bounds { min, max },
            Payload {
                id,
                attributes: std::array::from_fn(|k| id * 31 + k),
            },
        )
    }
    fn regular(count: usize) -> Vec<(Bounds, Payload)> {
        (0..count)
            .map(|i| {
                let x = i as f32;
                item(i, [x, 0., 0.], [x + 0.25, 1., 0.])
            })
            .collect()
    }
    fn validate(
        nodes: &[GpuBvhNode],
        root: u32,
        items: &[(Bounds, Payload)],
        base: u32,
        depth: u32,
        visits: &mut [u8],
        seen_nodes: &mut [bool],
    ) -> u32 {
        assert!(depth <= MAX_DEPTH);
        assert!(!seen_nodes[root as usize], "node cannot be revisited");
        seen_nodes[root as usize] = true;
        let node = nodes[root as usize];
        assert!((0..3).all(|a| node.min[a].is_finite()
            && node.max[a].is_finite()
            && node.min[a] <= node.max[a]));
        if node.links[3] != 0 {
            assert!(node.links[3] <= LEAF_ITEMS as u32);
            let first = (node.links[2] - base) as usize;
            let end = first + node.links[3] as usize;
            for i in first..end {
                visits[i] += 1;
                for a in 0..3 {
                    assert!(node.min[a] <= items[i].0.min[a] && node.max[a] >= items[i].0.max[a]);
                }
            }
            depth
        } else {
            for child in [node.links[0], node.links[1]] {
                let child = nodes[child as usize];
                for a in 0..3 {
                    // A parent's maximum absolute coordinate (and epsilon) is
                    // at least its child's, so expanded containment also holds.
                    assert!(node.min[a] <= child.min[a] && node.max[a] >= child.max[a]);
                }
            }
            validate(
                nodes,
                node.links[0],
                items,
                base,
                depth + 1,
                visits,
                seen_nodes,
            )
            .max(validate(
                nodes,
                node.links[1],
                items,
                base,
                depth + 1,
                visits,
                seen_nodes,
            ))
        }
    }
    fn checked_tree(
        mut items: Vec<(Bounds, Payload)>,
        depth: u32,
    ) -> (Vec<GpuBvhNode>, Vec<(Bounds, Payload)>, u32) {
        let original = items.clone();
        let capacity = items.len() * 2 - 1;
        let mut nodes = Vec::with_capacity(capacity);
        let root = build_bvh(&mut nodes, &mut items, 19, depth, &|| Ok(())).unwrap();
        assert_eq!(
            nodes.capacity(),
            capacity,
            "builder must not grow its admitted capacity"
        );
        assert!(nodes.len() <= capacity);
        let mut visits = vec![0; items.len()];
        let mut seen_nodes = vec![false; nodes.len()];
        let maximum = validate(
            &nodes,
            root,
            &items,
            19,
            depth,
            &mut visits,
            &mut seen_nodes,
        );
        assert!(visits.into_iter().all(|n| n == 1));
        assert!(seen_nodes.into_iter().all(|n| n));
        let mut identities = vec![false; items.len()];
        for (bounds, payload) in &items {
            assert!(!identities[payload.id]);
            identities[payload.id] = true;
            let expected = original.iter().find(|(_, p)| p.id == payload.id).unwrap();
            assert_eq!(*payload, expected.1);
            assert_eq!(bounds.min, expected.0.min);
            assert_eq!(bounds.max, expected.0.max);
        }
        (nodes, items, maximum)
    }

    #[test]
    fn empty_bounds_are_neutral_and_planar_area_is_not_empty() {
        let empty = Bounds::empty();
        let finite = Bounds {
            min: [-2., 0., 3.],
            max: [4., 5., 3.],
        };
        assert_eq!(union(empty, empty).min, empty.min);
        assert_eq!(union(empty, empty).max, empty.max);
        for combined in [union(empty, finite), union(finite, empty)] {
            assert_eq!(combined.min, finite.min);
            assert_eq!(combined.max, finite.max);
        }
        assert_eq!(area(empty), 0.);
        assert_eq!(area(finite), 60.);
        let mut nodes = Vec::with_capacity(1);
        assert!(build_bvh::<Payload>(&mut nodes, &mut [], 0, 0, &|| Ok(())).is_err());
        assert!(
            build_bvh(
                &mut nodes,
                &mut [item(0, empty.min, empty.max)],
                0,
                0,
                &|| Ok(())
            )
            .is_err()
        );
    }

    #[test]
    fn one_through_nine_items_keep_leaf_and_capacity_invariants() {
        for n in 1..=9 {
            checked_tree(regular(n), 0);
        }
    }

    #[test]
    fn build_statistics_cover_the_tree_and_expanded_bounds_remain_finite() {
        let mut input = regular(129);
        let mut nodes = Vec::with_capacity(257);
        let mut stats = BvhBuildStatistics::default();
        build_bvh_with_stats(&mut nodes, &mut input, 0, 0, &|| Ok(()), &mut stats).unwrap();
        assert_eq!(stats.nodes, nodes.len());
        assert_eq!(
            stats.leaves,
            nodes.iter().filter(|node| node.links[3] != 0).count()
        );
        assert_eq!(
            stats.sah_splits + stats.median_fallbacks,
            stats.nodes - stats.leaves
        );
        assert!(stats.maximum_depth <= MAX_DEPTH);
        assert!(stats.sah_splits > 0);
        assert!(stats.median_sorted_items <= stats.median_fallback_items);
        let mut extremes = [item(0, [f32::MAX; 3], [f32::MAX; 3])];
        let mut nodes = Vec::with_capacity(1);
        assert!(
            build_bvh(&mut nodes, &mut extremes, 0, 0, &|| Ok(()))
                .unwrap_err()
                .contains("expanded")
        );
        assert!(nodes.is_empty());
    }

    #[test]
    fn same_centroids_skew_thin_and_full_payloads_remain_supported() {
        let same = (0..65).map(|i| item(i, [-1.; 3], [1.; 3])).collect();
        let (_, _, same_depth) = checked_tree(same, 0);
        assert_eq!(same_depth, median_levels(65));
        let skew = (0..257)
            .map(|i| {
                let x = if i == 256 { 1e7 } else { i as f32 * 1e-4 };
                item(i, [x, 0., 0.], [x + 1e-5, 1e-6, 0.])
            })
            .collect();
        checked_tree(skew, 0);
        let thin = (0..129)
            .map(|i| {
                item(
                    i,
                    [i as f32 * 1e-20, 0., 0.],
                    [(i as f32 + 0.5) * 1e-20, 1e-20, 0.],
                )
            })
            .collect();
        checked_tree(thin, 0);
    }

    #[test]
    fn deterministic_axis_bin_ties_and_repeated_preparation() {
        let mut input = regular(257);
        input.reverse();
        let (a, items_a, _) = checked_tree(input.clone(), 0);
        let (b, items_b, _) = checked_tree(input, 0);
        assert_eq!(
            bytemuck::cast_slice::<GpuBvhNode, u8>(&a),
            bytemuck::cast_slice::<GpuBvhNode, u8>(&b)
        );
        assert_eq!(
            items_a.iter().map(|i| &i.1).collect::<Vec<_>>(),
            items_b.iter().map(|i| &i.1).collect::<Vec<_>>()
        );
        let diagonal: Vec<_> = (0..32)
            .map(|i| item(i, [i as f32; 3], [i as f32 + 0.1; 3]))
            .collect();
        let (bounds, minimum, maximum) = scan(&diagonal, &|| Ok(())).unwrap();
        let split = choose_split(&diagonal, bounds, minimum, maximum, 0, &|| Ok(()))
            .unwrap()
            .unwrap();
        assert_eq!(split.axis, 0, "equal axis costs use X first");
        assert_eq!(bin_index(diagonal.last().unwrap().0, split), BINS - 1);
    }

    #[test]
    fn cancellable_median_fallback_matches_a_full_sort_oracle() {
        for count in [5, 6, 7, 16, 65, 129] {
            let mut input = regular(count);
            input.reverse();
            let (_, minimum, maximum) = scan(&input, &|| Ok(())).unwrap();
            let mut axis = 0;
            for candidate in 1..3 {
                if maximum[candidate] - minimum[candidate] > maximum[axis] - minimum[axis] {
                    axis = candidate;
                }
            }
            let mut oracle = input.clone();
            oracle.sort_by(|a, b| compare(a.0, b.0, axis));
            assert_eq!(
                median_partition(&mut input, minimum, maximum, &|| Ok(())).unwrap(),
                count / 2
            );
            assert_eq!(
                input.iter().map(|item| &item.1).collect::<Vec<_>>(),
                oracle.iter().map(|item| &item.1).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn depth_guard_falls_back_before_a_skew_split_can_exceed_47() {
        let mut input = regular(64);
        input[63].0 = Bounds {
            min: [1e7, 0., 0.],
            max: [1e7 + 1., 1., 0.],
        };
        let (nodes, _, deepest) = checked_tree(input, 43);
        assert!(deepest <= 47);
        assert_eq!(
            nodes.len(),
            31,
            "only balanced child counts fit the four remaining levels"
        );
        assert_eq!(median_levels(64), 4);
        let mut nodes = Vec::with_capacity(127);
        assert!(build_bvh(&mut nodes, &mut regular(64), 0, 44, &|| Ok(())).is_err());
    }

    #[test]
    fn cancellation_is_checked_within_each_scan_partition_and_fallback() {
        let input = regular(4097);
        let (bounds, minimum, maximum) = scan(&input, &|| Ok(())).unwrap();
        let split = choose_split(&input, bounds, minimum, maximum, 0, &|| Ok(()))
            .unwrap()
            .unwrap();
        for phase in ["scan", "bins", "partition", "median"] {
            let calls = Cell::new(0);
            let check = || {
                calls.set(calls.get() + 1);
                if calls.get() >= 2 {
                    Err("cancelled in test".into())
                } else {
                    Ok(())
                }
            };
            let mut items = input.clone();
            let result = match phase {
                "scan" => scan(&items, &check).map(|_| ()),
                "bins" => choose_split(&items, bounds, minimum, maximum, 0, &check).map(|_| ()),
                "partition" => partition(&mut items, split, &check).map(|_| ()),
                _ => median_partition(&mut items, minimum, maximum, &check).map(|_| ()),
            };
            assert_eq!(result.unwrap_err(), "cancelled in test", "{phase}");
            assert_eq!(calls.get(), 2, "{phase}");
        }
        let calls = Cell::new(0);
        let mut nodes = Vec::with_capacity(input.len() * 2 - 1);
        let mut items = input.clone();
        assert!(
            build_bvh(&mut nodes, &mut items, 0, 0, &|| {
                calls.set(calls.get() + 1);
                if calls.get() >= 3 {
                    Err("cancelled in tree".into())
                } else {
                    Ok(())
                }
            })
            .is_err()
        );
        assert_eq!(input[0].1.id, 0, "borrowed source fixture was not moved");
    }

    #[test]
    fn no_cost_improvement_still_produces_small_leaves_and_no_capacity_growth() {
        let input: Vec<_> = (0..33)
            .map(|i| {
                item(
                    i,
                    [-100. + i as f32 * 1e-3, -100., -100.],
                    [100. + i as f32 * 1e-3, 100., 100.],
                )
            })
            .collect();
        let (bounds, minimum, maximum) = scan(&input, &|| Ok(())).unwrap();
        assert!(
            choose_split(&input, bounds, minimum, maximum, 0, &|| Ok(()))
                .unwrap()
                .is_none()
        );
        checked_tree(input, 0);
        let mut nodes = Vec::with_capacity(1);
        let capacity = nodes.capacity();
        assert!(
            build_bvh(&mut nodes, &mut regular(9), 0, 0, &|| Ok(()))
                .unwrap_err()
                .contains("capacity")
        );
        assert_eq!(nodes.capacity(), capacity);
    }
}
