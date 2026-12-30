//! Pure Blueprint author definitions. No editor, runtime, Project or host state.
mod address;
mod attachment;
pub mod author_collections;
mod behavior;
mod categories;
mod controlled_types;
mod data;
mod default_source;
mod flow_control;
mod math_expression;
mod timeline;
pub mod function_library;
pub mod work_observation;
pub use work_observation::{
    DefinitionWorkCapture, DefinitionWorkSnapshot, start_definition_work_capture,
};
mod host_input;
mod host_operation;
mod library_call;
mod presentation;
mod public_interface;
mod remap;
mod signature;
mod signature_lookup;
mod signature_recipe;
mod types;
pub use address::*;
pub use attachment::*;
pub use behavior::*;
pub use categories::*;
pub use controlled_types::*;
pub use data::*;
pub use default_source::*;
pub use flow_control::*;
pub use math_expression::{
    DEFAULT_MATH_EXPRESSION, MATH_EXPRESSION_OUTPUT_PIN_ID, MATH_EXPRESSION_OUTPUT_PIN_LABEL,
    MAX_MATH_EXPRESSION_BYTES, MAX_MATH_EXPRESSION_DEPTH, MAX_MATH_EXPRESSION_INPUTS,
    MAX_MATH_EXPRESSION_NODES, MAX_MATH_IDENTIFIER_BYTES, MathBuiltinSpec, MathExprInput,
    MathExprType, MathExpression, MathIrBinaryOp, MathIrBuiltin, MathIrNode, MathIrUnaryOp,
    MathValue, math_expression_builtins, math_expression_shape_upper,
};
pub use timeline::{
    DEFAULT_BACK_OVERSHOOT, DEFAULT_TIMELINE, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS,
    TimelineDefinition, TimelineEasingType, TimelineEventKey, TimelineFloatKey,
    TimelineHandleType, TimelineInterpMode, TimelineTrack, TimelineTrackKind, recalculate_handles,
    sample_float_keys, timeline_shape_upper,
};
pub use function_library::{HostContextObjectKind, HostContextSpec};
pub use host_input::*;
pub use host_operation::*;
pub use library_call::*;
pub use presentation::*;
pub use public_interface::*;
pub use remap::*;
pub use signature::*;
pub use signature_lookup::*;
pub use signature_recipe::*;
pub use types::*;
cell_id::define_id!(pub struct BlueprintNodeId("bpnode"));
cell_id::define_id!(pub struct BlueprintPinId("bppin"));
cell_id::define_id!(pub struct PresentationId("bppresentation"));
cell_id::define_id!(pub struct TypeId("bptype"));
cell_id::define_id!(pub struct FieldId("bpfield"));
cell_id::define_id!(pub struct VariantId("bpvariant"));
cell_id::define_id!(pub struct BehaviorSlotId("bpslot"));
cell_id::define_id!(pub struct DefinitionId("bpdefinition"));
cell_id::define_id!(pub struct GraphId("bpgraph"));
cell_id::define_id!(pub struct BindingId("bpbinding"));
cell_id::define_id!(pub struct LocalVariableId("bplocal"));
cell_id::define_id!(pub struct VariableId("bpvariable"));
cell_id::define_id!(pub struct EventId("bpevent"));
cell_id::define_id!(pub struct ExportId("bpexport"));
cell_id::define_id!(pub struct PortId("bpport"));
cell_id::define_id!(pub struct HandlerId("bphandler"));
cell_id::define_id!(pub struct ImportId("bpimport"));
cell_id::define_id!(pub struct LibraryImportId("bplibraryimport"));
pub type InterfaceImportId = ImportId;
pub type NodeId = BlueprintNodeId;
pub type PinDataType = PinType;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod behavior_tests;
