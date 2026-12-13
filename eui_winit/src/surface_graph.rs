use std::collections::{HashMap, HashSet};

use eui::{ExternalImageId, UiSurfacePlan};

/// Bound the host-facing work even when an app submits plans from multiple scenes.
const MAX_PLANS: usize = 128;
const MAX_DEPTH: usize = 8;

pub(crate) struct SurfaceGraph {
    pub order: Vec<usize>,
    /// Explicit consumers and their dependencies need their exact generation now.
    pub required: HashSet<ExternalImageId>,
    pub rejected: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    New,
    Active,
    Ready(usize),
    Rejected,
}

impl SurfaceGraph {
    pub fn build(plans: &[UiSurfacePlan], resident_limit: usize) -> Self {
        let mut graph = Self {
            order: Vec::new(),
            required: HashSet::new(),
            rejected: Vec::new(),
        };
        // Index the entire input before any truncation. A late spatial export
        // or producer must not disappear behind an earlier optional panel.
        // Duplicate identity is invalid even across the previous cutoff.
        let mut indices = HashMap::with_capacity(plans.len());
        let mut state = vec![Visit::New; plans.len()];
        for (index, plan) in plans.iter().enumerate() {
            if let Some(previous) = indices.insert(plan.image, index) {
                state[previous] = Visit::Rejected;
                state[index] = Visit::Rejected;
            }
        }
        for exported in [true, false] {
            let limit = if exported {
                resident_limit.min(MAX_PLANS)
            } else {
                MAX_PLANS
            };
            for (index, plan) in plans.iter().enumerate() {
                if plan.exported != exported || state[index] != Visit::New {
                    continue;
                }
                let start = graph.order.len();
                if graph
                    .visit(plans, &indices, &mut state, index, MAX_DEPTH, limit)
                    .is_none()
                {
                    // A root and the producers not already admitted elsewhere form
                    // one reservation. A broken/oversized chain cannot starve the
                    // next independent export. Children may still be valid roots.
                    for rolled_back in graph.order.drain(start..) {
                        state[rolled_back] = Visit::New;
                    }
                    state[index] = Visit::Rejected;
                }
            }
            if exported {
                graph
                    .required
                    .extend(graph.order.iter().map(|&i| plans[i].image));
            }
        }
        graph.rejected.extend(
            state
                .iter()
                .enumerate()
                .filter_map(|(index, visit)| (*visit == Visit::Rejected).then_some(index)),
        );
        graph
    }

    fn visit(
        &mut self,
        plans: &[UiSurfacePlan],
        indices: &HashMap<ExternalImageId, usize>,
        state: &mut [Visit],
        index: usize,
        remaining_depth: usize,
        limit: usize,
    ) -> Option<usize> {
        match state[index] {
            Visit::Ready(depth) => return (depth <= remaining_depth).then_some(depth),
            Visit::Active | Visit::Rejected => return None,
            Visit::New => {}
        }
        // Check depth BEFORE descent, including on arbitrarily long invalid chains.
        if remaining_depth == 0 || self.order.len() >= limit {
            return None;
        }
        state[index] = Visit::Active;
        let mut depth = 1;
        for dependency in &plans[index].dependencies {
            let child_depth = indices
                .get(&dependency.image)
                .filter(|&&child| plans[child].generation == dependency.generation)
                .and_then(|&child| {
                    self.visit(plans, indices, state, child, remaining_depth - 1, limit)
                });
            let Some(child_depth) = child_depth else {
                state[index] = Visit::New;
                return None;
            };
            depth = depth.max(child_depth + 1);
        }
        if self.order.len() >= limit {
            state[index] = Visit::New;
            return None;
        }
        state[index] = Visit::Ready(depth);
        self.order.push(index);
        Some(depth)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eui::{UiSurfaceDependency, WidgetId};
    use math::{Rect, Vec2};

    use super::*;

    fn plan() -> UiSurfacePlan {
        UiSurfacePlan {
            owner: WidgetId::new_v4(),
            image: ExternalImageId::new(),
            generation: 1,
            rect: Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 8.0)),
            logical_size: Vec2::new(8.0, 8.0),
            physical_size: [8, 8],
            mesh: Arc::default(),
            dependencies: Vec::new(),
            exported: false,
            sampled: false,
        }
    }

    fn dependency(plan: &UiSurfacePlan) -> UiSurfaceDependency {
        UiSurfaceDependency {
            image: plan.image,
            generation: plan.generation,
        }
    }

    #[test]
    fn exports_reserve_first_use_of_the_budget_in_dependency_order() {
        let leaf = plan();
        let normal = plan();
        let mut root = plan();
        root.dependencies.push(dependency(&leaf));
        root.exported = true;
        let graph = SurfaceGraph::build(&[normal, root.clone(), leaf.clone()], MAX_PLANS);
        assert_eq!(graph.order, [2, 1, 0]);
        assert_eq!(graph.required, HashSet::from([leaf.image, root.image]));
        assert!(graph.rejected.is_empty());
    }

    #[test]
    fn stale_cycles_duplicates_and_excess_depth_reject_only_affected_plans() {
        let unrelated = plan();
        let mut first = plan();
        let mut second = plan();
        first.dependencies.push(dependency(&second));
        second.dependencies.push(dependency(&first));
        let graph = SurfaceGraph::build(
            &[first.clone(), second.clone(), unrelated.clone()],
            MAX_PLANS,
        );
        assert_eq!(graph.order, [2]);
        assert_eq!(graph.rejected, [0, 1]);
        second.dependencies.clear();
        second.generation += 1;
        let graph = SurfaceGraph::build(&[first, second.clone(), unrelated.clone()], MAX_PLANS);
        assert_eq!(graph.order, [1, 2]);
        assert_eq!(graph.rejected, [0]);
        let graph = SurfaceGraph::build(&[second.clone(), second, unrelated], MAX_PLANS);
        assert_eq!(graph.order, [2]);
        assert_eq!(graph.rejected, [0, 1]);
        let mut nested = Vec::new();
        for _ in 0..=MAX_DEPTH {
            let mut parent = plan();
            parent.dependencies.extend(nested.last().map(dependency));
            nested.push(parent);
        }
        nested.reverse();
        let graph = SurfaceGraph::build(&nested, MAX_PLANS);
        assert_eq!(graph.order.len(), MAX_DEPTH);
        assert_eq!(graph.rejected, [0]);
    }

    #[test]
    fn late_export_and_shared_producer_precede_optional_plan_limit() {
        let mut plans: Vec<_> = (0..MAX_PLANS).map(|_| plan()).collect();
        let child = plan();
        let mut a = plan();
        let mut b = plan();
        for root in [&mut a, &mut b] {
            root.exported = true;
            root.dependencies.push(dependency(&child));
        }
        plans.extend([a, b, child]);
        let graph = SurfaceGraph::build(&plans, 3);
        assert_eq!(graph.order.len(), MAX_PLANS);
        assert_eq!(
            &graph.order[..3],
            &[MAX_PLANS + 2, MAX_PLANS, MAX_PLANS + 1]
        );
        assert_eq!(graph.required.len(), 3);
        assert_eq!(
            graph.rejected,
            [MAX_PLANS - 3, MAX_PLANS - 2, MAX_PLANS - 1]
        );
    }

    #[test]
    fn oversized_export_rolls_back_its_partial_chain_before_next_export() {
        let child = plan();
        let mut oversized = plan();
        oversized.exported = true;
        oversized.dependencies.push(dependency(&child));
        let mut valid = plan();
        valid.exported = true;
        let graph = SurfaceGraph::build(&[oversized, child, valid.clone()], 1);
        assert_eq!(graph.required, HashSet::from([valid.image]));
        assert_eq!(graph.order, [2, 1]);
        assert_eq!(graph.rejected, [0]);
    }

    #[test]
    fn duplicate_across_cutoff_invalidates_both_occurrences_and_their_consumer() {
        let mut plans: Vec<_> = (0..MAX_PLANS).map(|_| plan()).collect();
        let mut root = plan();
        root.exported = true;
        root.dependencies.push(dependency(&plans[0]));
        plans.push(root);
        plans.push(plans[0].clone());
        let graph = SurfaceGraph::build(&plans, MAX_PLANS);
        assert!(graph.required.is_empty());
        assert_eq!(graph.rejected, [0, MAX_PLANS, MAX_PLANS + 1]);
    }
}
