//! Code contracts and per-instance endpoint resolution are separate facts.
use crate::*;
use blueprint_definition::{
    BehaviorSlotId, BindingId, ImportId, PublicInterfaceSignature, QualifiedInterface, VariableId,
};
use cell_id::CellId;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct BindingOwner {
    pub project: CellId,
    pub asset: CellId,
    pub slot: BehaviorSlotId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct OwnerLocalSource {
    pub owner: BindingOwner,
    pub kind: ObjectKind,
    pub object: CellId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedBinding {
    Resource(FrozenResourceRef),
    Local(OwnerLocalSource),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompiledBindingRequirement {
    Local { object_kind: ObjectKind },
    Resource { resource_kind: ResourceKind },
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledPublicSignature {
    pub declaration: PublicInterfaceSignature,
    pub definition_source: DefinitionSourceKey,
    pub inputs: Vec<EntryPort>,
    pub outputs: Vec<EntryPort>,
    pub type_sources: BTreeMap<ImportId, DefinitionSourceKey>,
    pub library_type_sources:
        BTreeMap<blueprint_definition::LibraryImportId, std::sync::Arc<crate::LibraryTypeSource>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPublicImport {
    pub endpoint_source: FrozenResourceRef,
    pub definition_source: DefinitionSourceKey,
    pub qualified: QualifiedInterface,
    pub signature: CompiledPublicSignature,
    pub binding_owner: BindingOwner,
}
pub type ResolvedPublicEndpoint = ResolvedPublicImport;
#[derive(Clone, Debug)]
pub struct InstanceBindingPlan {
    pub binding_owner: BindingOwner,
    pub endpoint_source: FrozenResourceRef,
    pub definition_source: DefinitionSourceKey,
    pub bindings: BTreeMap<BindingId, ResolvedBinding>,
    pub initial_values: BTreeMap<VariableId, Value>,
    /// Complete final per-slot symbolic initializer map, not a program mutation.
    pub variable_bindings: BTreeMap<VariableId, BindingId>,
    pub imports: BTreeMap<ImportId, ResolvedPublicImport>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledInterfaceImportTemplate {
    pub binding: BindingId,
    pub signature: PublicInterfaceSignature,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledLocalVariable {
    pub id: blueprint_definition::LocalVariableId,
    pub name: String,
    pub data_type: ValueType,
    pub default: Value,
}
