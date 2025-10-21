//! 动画运行时组件的入口，包含动画实例、序列、事件与目标绑定。

pub mod animation;
pub mod animator;
pub mod events;
pub mod sequence;
pub mod skeleton;
pub mod target;

pub use animation::Animation;
pub use animator::{Animator, AnyAnim};
pub use events::{AnimationEvent, Marker};
pub use sequence::{AnimationSequence, AnyAnimNode, SequenceNode};
pub use skeleton::{
    JointPose, JointTrack, MAX_JOINTS, Skeleton, SkeletonClip, SkeletonJoint, TrackInterpolation,
};
pub use target::AnimTarget;
