use std::any::Any;

// Marker trait for data that can be attached to entities.
pub trait Component: Any + Send + Sync {}

impl<T: Any + Send + Sync> Component for T {}

// Marker trait for global singleton data stored inside a world.
pub trait Resource: Any {}

impl<T: Any> Resource for T {}
