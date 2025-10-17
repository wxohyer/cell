use super::animation::Animation;
use super::events::AnimationEvent;
use crate::core::Lerp;

/// A composable animation node that can run sequentially or in parallel.
pub enum SequenceNode {
    Single(Box<dyn AnyAnimNode>),
    Parallel(Vec<Box<dyn AnyAnimNode>>),
    Sequence(Vec<Box<dyn AnyAnimNode>>),
}

impl SequenceNode {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) -> bool {
        match self {
            SequenceNode::Single(n) => {
                n.update(dt, sink);
                n.is_finished()
            }
            SequenceNode::Parallel(nodes) => {
                let mut all_done = true;
                for n in nodes.iter_mut() {
                    n.update(dt, sink);
                    if !n.is_finished() {
                        all_done = false;
                    }
                }
                all_done
            }
            SequenceNode::Sequence(nodes) => {
                // drive the first unfinished in order
                let mut all_done = true;
                for n in nodes.iter_mut() {
                    if !n.is_finished() {
                        n.update(dt, sink);
                        all_done = false;
                        break;
                    }
                }
                // if all finished, true
                if all_done { true } else { false }
            }
        }
    }
    fn is_finished(&self) -> bool {
        match self {
            SequenceNode::Single(n) => n.is_finished(),
            SequenceNode::Parallel(nodes) => nodes.iter().all(|n| n.is_finished()),
            SequenceNode::Sequence(nodes) => nodes.iter().all(|n| n.is_finished()),
        }
    }
}

pub struct AnimationSequence {
    root: SequenceNode,
}

impl AnimationSequence {
    pub fn new(root: SequenceNode) -> Self {
        Self { root }
    }
    pub fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) {
        self.root.update(dt, sink);
    }
    pub fn is_finished(&self) -> bool {
        self.root.is_finished()
    }
}

/// Object-safe node wrapper
pub trait AnyAnimNode {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent));
    fn is_finished(&self) -> bool;
}

impl<T: 'static + Copy + Lerp> AnyAnimNode for Animation<T> {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) {
        self.update(dt, sink);
    }
    fn is_finished(&self) -> bool {
        self.is_finished()
    }
}
