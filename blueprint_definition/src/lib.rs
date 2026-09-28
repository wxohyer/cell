//! Pure Blueprint author definitions. No editor, runtime, Project or host state.
mod address;
mod data;
mod types;
pub use address::*;
pub use data::*;
pub use types::*;
cell_id::define_id!(pub struct BlueprintNodeId("bpnode"));
cell_id::define_id!(pub struct BlueprintPinId("bppin"));
cell_id::define_id!(pub struct DefinitionId("bpdefinition"));
cell_id::define_id!(pub struct GraphId("bpgraph"));
cell_id::define_id!(pub struct BindingId("bpbinding"));
pub type NodeId = BlueprintNodeId;
pub type PinDataType = PinType;

#[cfg(test)]
mod tests;
