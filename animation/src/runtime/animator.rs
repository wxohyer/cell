use super::animation::Animation;
use super::events::AnimationEvent;
use super::sequence::AnimationSequence;
use crate::core::Lerp;

/// 管理所有运行时动画/序列的调度器，每帧调用 `update(dt)` 推进时间。
pub struct Animator {
    /// 直接播放的单个动画集合，存储为对象安全的 trait 对象。
    singles: Vec<Box<dyn AnyAnim>>,
    /// 组合动画序列集合，序列内部再驱动树状节点。
    sequences: Vec<AnimationSequence>,
    /// 每帧收集到的事件，由外部系统消费后清空。
    pub events: Vec<AnimationEvent>,
}

impl Default for Animator {
    fn default() -> Self {
        Self::new()
    }
}

impl Animator {
    pub fn new() -> Self {
        Self {
            singles: Vec::new(),
            sequences: Vec::new(),
            events: Vec::new(),
        }
    }

    /// 注册一个新的单独动画，常用于 UI/属性的临时过渡。
    pub fn add_anim<T: 'static + Copy + Lerp>(&mut self, anim: Animation<T>) {
        self.singles.push(Box::new(anim));
    }

    /// 注册一个组合序列，用于更复杂的串行/并行动画编排。
    pub fn add_sequence(&mut self, seq: AnimationSequence) {
        self.sequences.push(seq);
    }

    /// 推进调度器时间，内部会清理已完成的动画并累积事件。
    pub fn update(&mut self, dt: f32) {
        let mut sink = |e| self.events.push(e);

        // 推进所有单独动画，完成后自动移除。
        self.singles.retain_mut(|a| {
            a.update(dt, &mut sink);
            !a.is_finished()
        });

        // 推进所有序列动画，同样在完成后移除。
        self.sequences.retain_mut(|s| {
            s.update(dt, &mut sink);
            !s.is_finished()
        });
    }
}

/// 为不同类型的 `Animation<T>` 提供对象安全的抽象，便于统一调度。
pub trait AnyAnim {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent));
    fn is_finished(&self) -> bool;
}

// 为具体的 Animation<T> 实现对象安全接口。
impl<T: 'static + Copy + Lerp> AnyAnim for Animation<T> {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) {
        Animation::update(self, dt, sink);
    }
    fn is_finished(&self) -> bool {
        self.is_finished()
    }
}
