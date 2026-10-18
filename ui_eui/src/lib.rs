//! One EUI semantic adapter shared by authoring, publication and Player.
pub mod lowering;
pub mod slot;
pub use slot::{EuiLayoutConvert, EuiSlot, EuiSlotExt, IntoStoredSlot};
