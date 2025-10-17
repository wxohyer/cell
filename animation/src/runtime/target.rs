use serde::{Deserialize, Serialize};

/// A lightweight, decoupled binding to a property (UI or any data),
/// implemented via getter/setter closures.
pub struct AnimTarget<T> {
    pub getter: Box<dyn Fn() -> T + Send + Sync>,
    pub setter: Box<dyn FnMut(T) + Send>,
}

impl<T> AnimTarget<T> {
    pub fn new<G, S>(getter: G, setter: S) -> Self
    where
        G: Fn() -> T + Send + Sync + 'static,
        S: FnMut(T) + Send + 'static,
    {
        Self { getter: Box::new(getter), setter: Box::new(setter) }
    }
}
