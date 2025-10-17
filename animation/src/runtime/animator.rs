use super::animation::Animation;
use super::events::AnimationEvent;
use super::sequence::AnimationSequence;
use crate::core::Lerp;

/// Manages multiple animations/sequences; call update(dt) each frame.
pub struct Animator {
    singles: Vec<Box<dyn AnyAnim>>,
    sequences: Vec<AnimationSequence>,
    pub events: Vec<AnimationEvent>,
}

impl Animator {
    pub fn new() -> Self {
        Self {
            singles: Vec::new(),
            sequences: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn add_anim<T: 'static + Copy + Lerp>(&mut self, anim: Animation<T>) {
        self.singles.push(Box::new(anim));
    }

    pub fn add_sequence(&mut self, seq: AnimationSequence) {
        self.sequences.push(seq);
    }

    pub fn update(&mut self, dt: f32) {
        let mut sink = |e| self.events.push(e);

        // update single animations
        self.singles.retain_mut(|a| {
            a.update(dt, &mut sink);
            !a.is_finished()
        });

        // update sequences
        self.sequences.retain_mut(|s| {
            s.update(dt, &mut sink);
            !s.is_finished()
        });
    }
}

/// Object-safe wrapper for heterogeneous Animation<T>
pub trait AnyAnim {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent));
    fn is_finished(&self) -> bool;
}

// Implement AnyAnim for Animation<T>
impl<T: 'static + Copy + Lerp> AnyAnim for Animation<T> {
    fn update(&mut self, dt: f32, sink: &mut dyn FnMut(AnimationEvent)) {
        Animation::update(self, dt, sink);
    }
    fn is_finished(&self) -> bool {
        self.is_finished()
    }
}
