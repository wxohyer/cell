pub mod animation;
pub mod animator;
pub mod events;
pub mod sequence;
pub mod target;

pub use animation::Animation;
pub use animator::{Animator, AnyAnim};
pub use events::{AnimationEvent, Marker};
pub use sequence::{AnimationSequence, AnyAnimNode, SequenceNode};
pub use target::AnimTarget;
