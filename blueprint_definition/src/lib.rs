//! Pure Blueprint author definitions. No editor, runtime, Project or host state.
mod address;
mod behavior;
mod data;
mod host_operation;
mod public_interface;
mod remap;
mod signature;
mod types;
pub use address::*;
pub use behavior::*;
pub use data::*;
pub use host_operation::*;
pub use public_interface::*;
pub use remap::*;
pub use signature::*;
pub use types::*;
cell_id::define_id!(pub struct BlueprintNodeId("bpnode"));
cell_id::define_id!(pub struct BlueprintPinId("bppin"));
cell_id::define_id!(pub struct DefinitionId("bpdefinition"));
cell_id::define_id!(pub struct GraphId("bpgraph"));
cell_id::define_id!(pub struct BindingId("bpbinding"));
cell_id::define_id!(pub struct VariableId("bpvariable"));
cell_id::define_id!(pub struct EventId("bpevent"));
cell_id::define_id!(pub struct ExportId("bpexport"));
cell_id::define_id!(pub struct PortId("bpport"));
cell_id::define_id!(pub struct HandlerId("bphandler"));
cell_id::define_id!(pub struct ImportId("bpimport"));
pub type InterfaceImportId = ImportId;
pub type NodeId = BlueprintNodeId;
pub type PinDataType = PinType;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod behavior_tests;
