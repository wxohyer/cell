//! 动画运行时组件的入口，包含动画实例、序列、事件与目标绑定。

pub mod animation;
pub mod animator;
pub mod events;
pub mod sequence;
pub mod target;
pub mod spring;
pub mod transition;

pub use animation::Animation;
pub use animator::{Animator, AnyAnim};
pub use events::{AnimationEvent, Marker};
pub use sequence::{AnimationSequence, AnyAnimNode, SequenceNode};
pub use target::AnimTarget;
pub use spring::{SPRING_MAX_DT, SPRING_REST_EPSILON, SpringSpec, SpringState};
pub use transition::Transition;
