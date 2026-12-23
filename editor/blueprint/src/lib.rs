//! Shared state and interaction rules for Cell's blueprint editor.
//!
//! Rendering stays in the application layer. This crate owns canvas transforms,
//! node templates, graph editing and type-safe connections so desktop and Web
//! front-ends can share exactly the same editor behaviour.

pub mod attachment_working;
pub mod author_commands;
pub use blueprint_definition::{
    DEFAULT_BACK_OVERSHOOT, DEFAULT_TIMELINE, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS,
    TimelineDefinition, TimelineEasingType, TimelineEventKey, TimelineFloatKey, TimelineHandleType,
    TimelineInterpMode, TimelineTrack, TimelineTrackKind, recalculate_handles, sample_float_keys,
};
pub use blueprint_definition::{DefinitionWorkCapture, DefinitionWorkSnapshot};
mod codec_work_observation;
mod creation_template;
mod property_pin_birth;
pub use codec_work_observation::{BlueprintCodecWorkCapture, BlueprintCodecWorkSnapshot};
pub use creation_template::BlueprintCreationTemplate;
pub mod extraction;
pub mod organization;
pub use program_adapter::incremental::{
    BlueprintDefinitionEnvironment, BlueprintDefinitionQueryCost, BlueprintDefinitionRecordChange,
    BlueprintDefinitionRecordKey, BlueprintDefinitionWitnessShape, EmbeddedBlueprintHost,
    PreparedDefinitionChange, SequenceLibraryGrowth, open_embedded_blueprint_working_state,
    validate_definition_record_delta, validate_persisted_blueprint_delta,
};
pub use program_adapter::incremental::{
    BlueprintIncrementalTarget, project_incremental_targets, project_working_definition_for,
    working_definition_from_component, working_definition_from_state,
};
pub use program_adapter::incremental::{
    BlueprintWorkingDefinition, BlueprintWorkingGraph, project_working_definition,
    project_working_graph,
};
pub mod author_signature;
pub use author_signature::math_expression_disconnected_wires;
pub use action_schema_source::blueprint_node_kind;
pub use blueprint_definition::MathExpression;
pub mod behavior;
mod fragment;
pub mod function_layout;
pub mod function_library;
pub mod function_package_adapter;
pub mod function_package_document;
pub mod function_package_import;
pub use blueprint_definition::function_library as function_library_contract;
pub use function_library::LibraryCatalogEntry;
pub use function_package_adapter::FunctionPackageProjectAdapter;
pub use function_package_document::{
    FunctionPackageDocument, decode_function_package_document, encode_function_package_document,
    function_package_kind,
};
pub use function_package_import::{
    FunctionPackageImportCandidate, FunctionPackageImportFailure, prepare_function_package_import,
    prepare_function_package_import_retained,
};
pub mod graph_address;
pub mod inspector_schema;
pub mod program_compiler;
mod standalone_host;
pub use program_compiler::{CompileModuleKind, ProgramCompileError};
mod model;
mod project_adapter;
mod semantics;
mod wire_rules;

pub use author_commands::{
    BlueprintEditKind, INPUT_EVENT_CREATE_ACTION, KEY_EVENT_SET_MODIFIERS_ACTION,
};
pub use fragment::{
    can_copy_fragment_node, can_duplicate_node, copy_blueprint_fragment,
    copy_blueprint_fragment_for_definition, copy_blueprint_fragment_with_context,
    preview_blueprint_fragment,
};
pub use model::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, BlueprintNodeId, BlueprintPinId,
    CanvasView, CompileError, ConnectionError, NodeCategory, NodeId, NodeProperty, NodeTemplate,
    NodeTemplateGeometry, PinDefinition, PinDirection, PinType, PrintStringColor,
    PrintStringProperty,
};
pub use project_adapter::{BlueprintProjectAdapter, apply_semantic_request_for_graph};
pub use semantics::{
    BlueprintEditSession, BlueprintNodeDefinition, BlueprintNodeRegistry, BlueprintPortDefinition,
    BlueprintSemanticAdapter, NodeIntent,
};

pub use blueprint_definition::{
    BehaviorSlot, BindingId, BlueprintDefinition, ConnectionData, DefinitionError, DefinitionId,
    DefinitionLimits, GraphAddress, GraphData, GraphDefinition, GraphId, GraphTarget,
    LibraryPackageSource, NodeData, PinDataType,
};
pub use blueprint_definition::{
    CollapsedGroup, CommentBox, GraphPresentation, GroupPin, NodePresentation, PresentationId,
    WireRoute,
};
pub use blueprint_definition::{FunctionPurity, InterfaceVisibility};
pub use blueprint_definition::{LibraryErrorMode, library_error_port_id};
pub mod library_error_authoring;

pub use graph_address::{
    graph_semantic_ref, node_semantic_ref, parse_graph_target, parse_node_target, parse_pin_target,
    pin_semantic_ref,
};

pub use blueprint_definition::{
    AuthorValue, BehaviorIdentityMap, BindingDeclaration, BindingKind, EmbeddedBehavior,
    EventDeclaration, EventHandlerDeclaration, EventId, EventParameterSpec, ExportId, HandlerId,
    InterfaceDeclaration, InterfaceKind, LocalVariableDeclaration, LocalVariableId,
    PortDeclaration, PortId, VariableDeclaration, VariableId,
};

pub use standalone_host::{NoLocalTarget, StandaloneBehaviorHost};

pub use blueprint_definition::{
    BlueprintGesture, BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers,
    BlueprintInputPhase, BlueprintKey, BlueprintMouseButton,
};
pub use blueprint_definition::{
    CompareMode, HostCallProperty, HostOperation, HostOperationKind, HostSignature, node_signature,
    uses_program_features, variable_type,
};

pub use blueprint_definition::{
    ImportId, ImportedTypeContract, InterfaceImport, InterfaceImportId, PublicInterfaceProperty,
    PublicInterfaceSignature, QualifiedInterface, public_interface_signature,
    public_interface_signature_with_source, uses_public_interface_features,
};
pub mod public_interface;

pub use blueprint_definition::{
    BehaviorAttachment, BehaviorSlotId, BehaviorSource, BindingRequirement, CollectionProperty,
    EnumVariantDeclaration, FieldId, LibraryHostKind, LibraryRequirements, NumericContract,
    ObjectKind, ResourceKind, StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind, TypeId,
    VariantId, validate_type_table,
};

pub use blueprint_definition::{
    BlueprintLibraryDocument, ExtractedBehavior, extract_inline_attachment,
};
pub mod library_document;

pub use blueprint_definition::{DeclarationSource, LibraryImport, LibraryImportId};
pub mod attachment_resolution;

pub mod typed_compiler;

pub use program_compiler::{
    CompileDefinitionInput, compile_definition, compile_definition_with_types,
    compiled_import_sources, normalize_compiled_signature,
};

mod action_schema_source;
pub mod attachment_authoring;
mod node_definition_source;
mod node_row_raw;
mod node_row_schema_plan;
mod node_row_source;
mod pin_row_source;
mod schema_environment;

pub use blueprint_definition::uses_reuse_features;

mod library_project_adapter;
pub use library_project_adapter::BlueprintLibraryProjectAdapter;

pub mod local_authoring;

mod math_structs;
pub mod program_document;
pub use math_structs::initial_math_value;
pub use program_document::{BlueprintProgramDocument, decode_program, encode_program};

mod document_pages;
mod program_adapter;
pub use document_pages::{
    InlineGraphEdit, InlineGraphSize, decode_definition_graph_pages, encode_definition_graph_pages,
    update_definition_graph_pages, update_definition_node_page,
};

pub mod type_authoring;

pub mod library_authoring;

#[cfg(test)]
mod library_context_tests;
