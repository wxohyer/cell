/// Identifier for an entity stored inside the [`World`](crate::core::world::World).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entity(pub(crate) u64);

impl Entity {
    /// Access the raw numeric identifier.
    pub fn index(self) -> u64 {
        self.0
    }
}
