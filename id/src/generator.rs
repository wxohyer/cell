use uuid::Uuid;

use crate::{CellId, TypedCellId};

pub trait IdGenerator {
    fn next_raw(&mut self) -> CellId;
}

pub trait IdGeneratorExt: IdGenerator {
    fn generate<T: TypedCellId>(&mut self) -> T {
        T::from_raw(self.next_raw())
    }
}

impl<T: IdGenerator + ?Sized> IdGeneratorExt for T {}

#[cfg(feature = "system-generator")]
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemIdGenerator;

#[cfg(feature = "system-generator")]
impl IdGenerator for SystemIdGenerator {
    fn next_raw(&mut self) -> CellId {
        CellId::try_from_uuid(Uuid::now_v7()).expect("UUID v7 generation never returns nil")
    }
}

#[derive(Clone, Debug)]
pub struct SequenceIdGenerator {
    next: u128,
}

impl SequenceIdGenerator {
    pub fn new(first: u128) -> Self {
        Self { next: first.max(1) }
    }
}

impl Default for SequenceIdGenerator {
    fn default() -> Self {
        Self::new(1)
    }
}

impl IdGenerator for SequenceIdGenerator {
    fn next_raw(&mut self) -> CellId {
        let value = self.next;
        self.next = self
            .next
            .checked_add(1)
            .filter(|next| *next != 0)
            .expect("deterministic Cell ID sequence exhausted");
        CellId::from_nonzero_u128(value)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NamespacedIdGenerator {
    namespace: CellId,
}

impl NamespacedIdGenerator {
    pub fn new(namespace: CellId) -> Self {
        Self { namespace }
    }

    pub fn namespace(&self) -> CellId {
        self.namespace
    }

    pub fn derive_raw(&self, name: impl AsRef<[u8]>) -> CellId {
        let uuid = Uuid::new_v5(self.namespace.as_uuid(), name.as_ref());
        CellId::try_from_uuid(uuid).expect("UUID v5 derivation never returns nil")
    }

    pub fn derive<T: TypedCellId>(&self, name: impl AsRef<[u8]>) -> T {
        T::from_raw(self.derive_raw(name))
    }
}
