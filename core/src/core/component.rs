use std::any::Any;

/// Marker trait for data that can be attached to entities.
pub trait Component: Any + Send + Sync {}

impl<T: Any + Send + Sync> Component for T {}

/// Marker trait for global singleton data stored inside a [`World`](crate::core::world::World).
pub trait Resource: Any + Send + Sync {}

impl<T: Any + Send + Sync> Resource for T {}
