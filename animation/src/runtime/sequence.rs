use super::animation::Animation;
use super::events::AnimationEvent;
use crate::core::Lerp;

/// 描述可组合的动画节点，支持串行、并行或单节点执行。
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
                // 并行动画全部更新，只有当所有子节点完成时才返回完成状态。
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
                // 顺序节点：只推进第一个未完成的子节点。
                let mut all_done = true;
                for n in nodes.iter_mut() {
                    if !n.is_finished() {
                        n.update(dt, sink);
                        all_done = false;
                        break;
                    }
                }
                all_done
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
    /// 使用任意树根节点构建序列。
    pub fn new(root: SequenceNode) -> Self {
        Self { root }
    }
    /// 推进序列，并把事件回调传递给子节点。
    pub fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) {
        self.root.update(dt, sink);
    }
    /// 判断序列是否已经执行完毕。
    pub fn is_finished(&self) -> bool {
        self.root.is_finished()
    }
}

/// 为任意节点提供对象安全接口，便于存入容器统一调度。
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
