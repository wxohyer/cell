pub mod target;
pub mod animation;
pub mod animator;
pub mod sequence;
pub mod events;

pub use target::AnimTarget;
pub use animation::Animation;
pub use animator::Animator;
pub use sequence::{AnimationSequence, SequenceNode};
pub use events::{AnimationEvent, Marker};
