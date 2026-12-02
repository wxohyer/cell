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
    pub fn build(plans: &[UiSurfacePlan]) -> Self {
        let mut graph = Self {
            order: Vec::new(),
            required: HashSet::new(),
            rejected: Vec::new(),
        };
        let (admitted, excess) = plans.split_at(plans.len().min(MAX_PLANS));
        graph
            .rejected
            .extend(admitted.len()..admitted.len() + excess.len());
        let mut indices = HashMap::with_capacity(admitted.len());
        let mut state = vec![Visit::New; admitted.len()];
        for (index, plan) in admitted.iter().enumerate() {
            if let Some(previous) = indices.insert(plan.image, index) {
                state[previous] = Visit::Rejected;
                state[index] = Visit::Rejected;
            }
        }
        // Traverse explicit exports first so that optional painting cannot
        // consume the shared budget before their producer chains.
        for exported in [true, false] {
            for (index, plan) in admitted.iter().enumerate() {
                if plan.exported == exported {
                    graph.visit(admitted, &indices, &mut state, index);
                }
            }
        }
        graph.rejected.extend(
            state
                .iter()
                .enumerate()
                .filter_map(|(index, visit)| (*visit == Visit::Rejected).then_some(index)),
        );
        for &index in graph.order.iter().rev() {
            let plan = &plans[index];
            if plan.exported || graph.required.contains(&plan.image) {
                graph.required.insert(plan.image);
                graph
                    .required
                    .extend(plan.dependencies.iter().map(|dependency| dependency.image));
            }
        }
        graph
    }

    fn visit(
        &mut self,
        plans: &[UiSurfacePlan],
        indices: &HashMap<ExternalImageId, usize>,
        state: &mut [Visit],
        index: usize,
    ) -> Option<usize> {
        match state[index] {
            Visit::Ready(depth) => return Some(depth),
            Visit::Active | Visit::Rejected => return None,
            Visit::New => {}
        }
        state[index] = Visit::Active;
        let plan = &plans[index];
        let mut depth = 1;
        for dependency in &plan.dependencies {
            let child_depth = indices
                .get(&dependency.image)
                .filter(|&&child| plans[child].generation == dependency.generation)
                .and_then(|&child| self.visit(plans, indices, state, child));
            let Some(child_depth) = child_depth else {
                state[index] = Visit::Rejected;
                return None;
            };
            depth = depth.max(child_depth + 1);
        }
        if depth > MAX_DEPTH {
            state[index] = Visit::Rejected;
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
        let graph = SurfaceGraph::build(&[normal, root.clone(), leaf.clone()]);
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
        let graph = SurfaceGraph::build(&[first.clone(), second.clone(), unrelated.clone()]);
        assert_eq!(graph.order, [2]);
        assert_eq!(graph.rejected, [0, 1]);
        second.dependencies.clear();
        second.generation += 1;
        let graph = SurfaceGraph::build(&[first, second.clone(), unrelated.clone()]);
        assert_eq!(graph.order, [1, 2]);
        assert_eq!(graph.rejected, [0]);
        let graph = SurfaceGraph::build(&[second.clone(), second, unrelated]);
        assert_eq!(graph.order, [2]);
        assert_eq!(graph.rejected, [0, 1]);
        let mut nested = Vec::new();
        for _ in 0..=MAX_DEPTH {
            let mut parent = plan();
            parent.dependencies.extend(nested.last().map(dependency));
            nested.push(parent);
        }
        nested.reverse();
        let graph = SurfaceGraph::build(&nested);
        assert_eq!(graph.order.len(), MAX_DEPTH);
        assert_eq!(graph.rejected, [0]);
    }
}
