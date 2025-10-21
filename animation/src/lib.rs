//! 动画模块入口，统一导出核心能力（曲线、运行时、图节点等）。

pub mod core;
pub mod database;
pub mod graph;
pub mod io;
pub mod runtime;

pub use core::{
    AnimationCurve, CubicBezierCurve, CurveSample, Easing, FnCurve, Key, KeyBezier, Lerp,
    LinearCurve, NowDuration,
};
pub use database::AnimationDatabase;
pub use graph::{AddNode, LerpNode, ParamValue};
pub use runtime::{
    AnimTarget, Animation, AnimationEvent, AnimationSequence, Animator, AnyAnim, AnyAnimNode,
    JointPose, JointTrack, Marker, SequenceNode, Skeleton, SkeletonAnimationClip, SkeletonAnimator,
    SkeletonInterpolationMode, SkeletonPose, Track,
};
