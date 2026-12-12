//! Public ABI projections. Imports are references to foreign declarations, not declarations owned by this definition.
use crate::*;
use cell_id::CellId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualifiedInterface {
    pub project: CellId,
    pub owner_asset: CellId,
    pub definition: DefinitionId,
    pub export: ExportId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclarationSource {
    pub project: CellId,
    pub asset: CellId,
    pub definition: DefinitionId,
    pub pinned_revision: Option<CellId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicInterfaceSignature {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_library_types: Vec<LibraryImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_import_types: Vec<ImportedTypeContract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration_source: Option<DeclarationSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_types: Vec<TypeDeclaration>,
    pub qualified: QualifiedInterface,
    pub kind: InterfaceKind,
    pub inputs: Vec<PortDeclaration>,
    pub outputs: Vec<PortDeclaration>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedTypeContract {
    pub import: ImportId,
    pub source: DeclarationSource,
    pub types: Vec<TypeDeclaration>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceImport {
    pub id: ImportId,
    pub name: String,
    pub binding: BindingId,
    /// Verified against a trusted exact/current-author descriptor by the domain relation hook.
    pub signature: PublicInterfaceSignature,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicInterfaceProperty {
    pub import: Option<ImportId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EventId>,
}
/// A precise public contract address, never a bare TypeId fallback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicTypeAddress {
    Definition {
        source: DeclarationSource,
        type_id: TypeId,
    },
    Library {
        import: LibraryImportId,
        type_id: TypeId,
    },
}
impl PublicTypeAddress {
    pub fn type_id(self) -> TypeId {
        match self {
            Self::Definition { type_id, .. } | Self::Library { type_id, .. } => type_id,
        }
    }
}
pub enum PublicTypeContract<'a> {
    Definition {
        source: DeclarationSource,
        declarations: &'a [TypeDeclaration],
    },
    Library {
        import: &'a LibraryImport,
    },
}
impl<'a> PublicTypeContract<'a> {
    pub fn declarations(&self) -> &'a [TypeDeclaration] {
        match self {
            Self::Definition { declarations, .. } => declarations,
            Self::Library { import } => &import.library.types,
        }
    }
}

fn invalid(message: &str) -> DefinitionError {
    DefinitionError::InvalidDeclaration(message.into())
}
impl PublicInterfaceSignature {
    pub fn validate(&self) -> Result<(), DefinitionError> {
        if self.inputs.len() > 256 || self.outputs.len() > 256 {
            return Err(DefinitionError::Budget);
        }
        validate_type_table(&self.required_types, Default::default())?;
        let mut ids: BTreeSet<_> = self.required_types.iter().map(|t| t.id).collect();
        let mut imports = BTreeSet::new();
        let mut total = self.required_types.len();
        for contract in &self.required_import_types {
            if !imports.insert((
                contract.import,
                contract.source.asset,
                contract.source.definition,
                contract.source.pinned_revision,
            )) || contract.source.project != self.qualified.project
            {
                return Err(invalid("imported type contract identity/project invalid"));
            }
            validate_type_table(&contract.types, Default::default())?;
            total = total.saturating_add(contract.types.len());
            for declaration in &contract.types {
                if !ids.insert(declaration.id) {
                    return Err(invalid(
                        "Ambiguous: same TypeId from multiple declaration sources",
                    ));
                }
            }
        }
        let mut library_ids = BTreeSet::new();
        let mut library_namespaces = std::collections::BTreeMap::new();
        let mut library_logical_ids = std::collections::BTreeMap::new();
        for import in &self.required_library_types {
            if !library_ids.insert(import.id) {
                return Err(DefinitionError::DuplicateIdentity);
            }
            import.validate(Default::default())?;
            let owner = import.reference_owner.ok_or_else(|| {
                invalid("readonly library type contract requires actual reference owner")
            })?;
            if owner.project != self.qualified.project {
                return Err(invalid(
                    "library reference owner belongs to another project",
                ));
            }
            if library_namespaces
                .insert(import.library.namespace, &import.library.id)
                .is_some_and(|old| old != &import.library.id)
                || library_logical_ids
                    .insert(&import.library.id, import.library.namespace)
                    .is_some_and(|old| old != import.library.namespace)
            {
                return Err(invalid("library identity/namespace relationship changed"));
            }
            total = total.saturating_add(import.library.types.len());
        }
        if total > 64 {
            return Err(DefinitionError::Budget);
        }

        for declaration in self
            .required_types
            .iter()
            .chain(self.required_import_types.iter().flat_map(|c| &c.types))
        {
            let children: Vec<PinType> = match &declaration.body {
                TypeDeclarationKind::Array { element, .. } => vec![*element],
                TypeDeclarationKind::Struct { fields } => {
                    fields.iter().map(|f| f.data_type).collect()
                }
                TypeDeclarationKind::Enum { .. } => vec![],
            };
            if children.iter().any(|ty| {
                matches!(
                    ty,
                    PinType::Flow
                        | PinType::Object
                        | PinType::Any
                        | PinType::Resource
                        | PinType::ImportedType { .. }
                )
            }) {
                return Err(invalid(
                    "public compound type contains a private/dynamic value",
                ));
            }
        }
        let mut ids = BTreeSet::new();
        for ports in [&self.inputs, &self.outputs] {
            let mut names = BTreeSet::new();
            for p in ports {
                let nominal_valid = match p.data_type {
                    PinType::NamedType(id) => self.required_types.iter().any(|t| t.id == id),
                    PinType::ImportedType { import, type_id } => self
                        .required_import_types
                        .iter()
                        .any(|c| c.import == import && c.types.iter().any(|t| t.id == type_id)),
                    PinType::LibraryType { import, type_id }
                    | PinType::ImportedLibraryType {
                        library: import,
                        type_id,
                        ..
                    } => self
                        .required_library_types
                        .iter()
                        .any(|i| i.id == import && i.library.types.iter().any(|t| t.id == type_id)),
                    _ => true,
                };
                if !nominal_valid
                    || p.name.trim().is_empty()
                    || p.name.len() > 1024
                    || !names.insert(&p.name)
                    || !ids.insert(p.id)
                    || matches!(
                        p.data_type,
                        PinType::Flow | PinType::Object | PinType::Any | PinType::Resource
                    )
                {
                    return Err(invalid(
                        "invalid public port: private/dynamic objects and resources cannot cross owners",
                    ));
                }
            }
        }
        if self.kind == InterfaceKind::Property
            && (self.outputs.len() != 1 || self.inputs.len() > 1)
        {
            return Err(invalid(
                "Property requires exactly one typed output. Bind behavior.variable and use behavior.interface_set with behavior.mode=read_only/read_write to explicitly complete empty ports.",
            ));
        }
        if self.kind == InterfaceKind::Event && !self.outputs.is_empty() {
            return Err(invalid(
                "Event public signature has inputs only; outputs must be empty.",
            ));
        }
        if self.kind == InterfaceKind::Command && !self.outputs.is_empty() {
            return Err(invalid(
                "Command public signature has optional input and no data outputs; choose Function for a return value.",
            ));
        }
        Ok(())
    }

    pub fn text_bytes(&self) -> usize {
        self.required_library_types
            .iter()
            .map(LibraryImport::text_bytes)
            .sum::<usize>()
            .saturating_add(
                self.inputs
                    .iter()
                    .chain(&self.outputs)
                    .map(|p| p.name.len())
                    .sum::<usize>(),
            )
    }
}
/// Produces a signature only from the target's actual declaration. Caller projections are never authority.
pub fn public_interface_signature(
    definition: &BlueprintDefinition,
    qualified: QualifiedInterface,
) -> Result<PublicInterfaceSignature, DefinitionError> {
    public_interface_signature_impl(definition, qualified, None)
}
/// Actual readers provide the real code owner; a Shared endpoint is not that owner.
pub fn public_interface_signature_with_source(
    definition: &BlueprintDefinition,
    qualified: QualifiedInterface,
    source: DeclarationSource,
) -> Result<PublicInterfaceSignature, DefinitionError> {
    if source.project != qualified.project || source.definition != definition.id {
        return Err(invalid(
            "actual declaration source identity differs from public target",
        ));
    }
    public_interface_signature_impl(definition, qualified, Some(source))
}
fn public_interface_signature_impl(
    definition: &BlueprintDefinition,
    qualified: QualifiedInterface,
    source: Option<DeclarationSource>,
) -> Result<PublicInterfaceSignature, DefinitionError> {
    if definition.id != qualified.definition {
        return Err(invalid("qualified definition mismatch"));
    }
    let export = definition
        .interfaces
        .iter()
        .find(|e| e.id == qualified.export)
        .ok_or_else(|| invalid("public export missing"))?;
    if export.visibility != InterfaceVisibility::Public {
        return Err(invalid(
            "private interface cannot be imported across definitions",
        ));
    }
    let inputs = if export.kind == InterfaceKind::Event {
        let event = definition
            .events
            .iter()
            .find(|e| Some(e.id) == export.event)
            .ok_or_else(|| invalid("public event is unbound"))?;
        if export.inputs.is_empty() {
            event.parameters.clone()
        } else {
            if export.inputs.len() != event.parameters.len()
                || export
                    .inputs
                    .iter()
                    .zip(&event.parameters)
                    .any(|(a, b)| a.name != b.name || a.data_type != b.data_type)
            {
                return Err(invalid("public event signature disagrees with its event"));
            }
            export.inputs.clone()
        }
    } else {
        export.inputs.clone()
    };
    if matches!(
        export.kind,
        InterfaceKind::Function | InterfaceKind::Command
    ) {
        validate_public_sync_graph(definition, export)?;
    }
    let signature = PublicInterfaceSignature {
        required_library_types: public_library_type_contracts(
            definition,
            source,
            inputs.iter().chain(&export.outputs).map(|p| p.data_type),
        )?,
        required_import_types: public_import_type_contracts(
            definition,
            inputs.iter().chain(&export.outputs).map(|p| p.data_type),
        )?,
        declaration_source: source,
        required_types: public_type_closure(
            definition,
            inputs.iter().chain(&export.outputs).map(|p| p.data_type),
        )?,
        qualified,
        kind: export.kind,
        inputs: inputs.clone(),
        outputs: export.outputs.clone(),
    };
    signature.validate()?;
    if export.kind == InterfaceKind::Property {
        let variable = definition
            .variables
            .iter()
            .find(|v| Some(v.id) == export.variable)
            .ok_or_else(|| invalid("public property is unbound"))?;
        let ty = variable_type(definition, variable)?;
        if signature.outputs[0].data_type != ty
            || signature.inputs.iter().any(|p| p.data_type != ty)
        {
            return Err(invalid("public property type disagrees with its variable"));
        }
    }
    Ok(signature)
}
fn public_import_type_contracts(
    definition: &BlueprintDefinition,
    ports: impl Iterator<Item = PinType>,
) -> Result<Vec<ImportedTypeContract>, DefinitionError> {
    let mut roots: std::collections::BTreeMap<ImportId, BTreeSet<TypeId>> = Default::default();
    for ty in ports {
        if let PinType::ImportedType { import, type_id } = ty {
            roots.entry(import).or_default().insert(type_id);
        }
    }
    let mut result = Vec::new();
    for (import, roots) in roots {
        let signature = &definition
            .imports
            .iter()
            .find(|i| i.id == import)
            .ok_or_else(|| invalid("public imported type context missing"))?
            .signature;
        let source = signature
            .declaration_source
            .ok_or_else(|| invalid("public imported type requires trusted declaration source"))?;
        let mut by_source: std::collections::BTreeMap<
            (CellId, CellId, DefinitionId, Option<CellId>),
            Vec<TypeDeclaration>,
        > = Default::default();
        for id in roots {
            let contract =
                signature.type_contract(signature.unique_definition_type_address(id)?)?;
            let PublicTypeContract::Definition {
                source,
                declarations: table,
            } = contract
            else {
                return Err(invalid("Definition contract required"));
            };
            let mut pending = vec![id];
            let mut visited = BTreeSet::new();
            while let Some(id) = pending.pop() {
                if !visited.insert(id) {
                    continue;
                }
                let declaration = table
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or_else(|| invalid("public imported type closure missing"))?;
                match &declaration.body {
                    TypeDeclarationKind::Array {
                        element: PinType::NamedType(id),
                        ..
                    } => pending.push(*id),
                    TypeDeclarationKind::Struct { fields } => {
                        pending.extend(fields.iter().filter_map(|f| {
                            if let PinType::NamedType(id) = f.data_type {
                                Some(id)
                            } else {
                                None
                            }
                        }))
                    }
                    _ => {}
                }
            }
            let entry = by_source
                .entry((
                    source.project,
                    source.asset,
                    source.definition,
                    source.pinned_revision,
                ))
                .or_default();
            for declaration in table.iter().filter(|t| visited.contains(&t.id)) {
                if !entry.iter().any(|t| t.id == declaration.id) {
                    entry.push(declaration.clone());
                }
            }
        }
        for ((project, asset, definition, pinned_revision), types) in by_source {
            result.push(ImportedTypeContract {
                import,
                source: DeclarationSource {
                    project,
                    asset,
                    definition,
                    pinned_revision,
                },
                types,
            });
        }
        let _ = source;
    }
    Ok(result)
}
impl PublicInterfaceSignature {
    /// Only the existing Definition forwarding representation uses this discovery.
    /// Multiple Definition sources remain explicitly ambiguous; Library never uses bare ID discovery.
    pub fn unique_definition_type_address(
        &self,
        id: TypeId,
    ) -> Result<PublicTypeAddress, DefinitionError> {
        let mut matches = Vec::new();
        if self.required_types.iter().any(|t| t.id == id) {
            matches.push(
                self.declaration_source
                    .ok_or_else(|| invalid("nominal public Definition source missing"))?,
            );
        }
        for contract in &self.required_import_types {
            if contract.types.iter().any(|t| t.id == id) {
                matches.push(contract.source);
            }
        }
        if matches.len() != 1 {
            return Err(invalid("Ambiguous or missing Definition type source"));
        }
        Ok(PublicTypeAddress::Definition {
            source: matches[0],
            type_id: id,
        })
    }
    pub fn type_contract(
        &self,
        address: PublicTypeAddress,
    ) -> Result<PublicTypeContract<'_>, DefinitionError> {
        match address {
            PublicTypeAddress::Definition { source, type_id } => {
                if self.unique_definition_type_address(type_id)? != address {
                    return Err(invalid(
                        "exact Definition source address differs from validated unique context",
                    ));
                }
                let mut matches = Vec::new();
                if self.declaration_source == Some(source)
                    && self.required_types.iter().any(|t| t.id == type_id)
                {
                    matches.push(self.required_types.as_slice());
                }
                for contract in &self.required_import_types {
                    if contract.source == source && contract.types.iter().any(|t| t.id == type_id) {
                        matches.push(contract.types.as_slice());
                    }
                }
                if matches.len() != 1 {
                    return Err(invalid(
                        "Ambiguous or missing exact Definition type contract",
                    ));
                }
                Ok(PublicTypeContract::Definition {
                    source,
                    declarations: matches[0],
                })
            }
            PublicTypeAddress::Library { import, type_id } => {
                let mut matches = self
                    .required_library_types
                    .iter()
                    .filter(|i| i.id == import && i.library.types.iter().any(|t| t.id == type_id));
                let value = matches
                    .next()
                    .ok_or_else(|| invalid("exact public Library type contract missing"))?;
                if matches.next().is_some() {
                    return Err(invalid("Ambiguous exact Library type contract"));
                }
                value.validate(Default::default())?;
                if value
                    .reference_owner
                    .is_none_or(|owner| owner.project != self.qualified.project)
                {
                    return Err(invalid(
                        "public Library type contract has no actual owner context",
                    ));
                }
                Ok(PublicTypeContract::Library { import: value })
            }
        }
    }
}
fn public_library_type_contracts(
    definition: &BlueprintDefinition,
    source: Option<DeclarationSource>,
    ports: impl Iterator<Item = PinType>,
) -> Result<Vec<LibraryImport>, DefinitionError> {
    let mut imports = std::collections::BTreeMap::<LibraryImportId, LibraryImport>::new();
    for ty in ports {
        if matches!(
            ty,
            PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
        ) {
            let (import, _) = definition.library_type_import(ty)?;
            let mut import = import.clone();
            if matches!(ty, PinType::LibraryType { .. }) {
                import.reference_owner = Some(source.ok_or_else(|| {
                    invalid("direct library public projection requires actual code owner")
                })?);
            }
            if import.reference_owner.is_none() {
                return Err(invalid("forwarded library type reference owner is missing"));
            }
            if let Some(old) = imports.get(&import.id) {
                if old != &import {
                    return Err(invalid(
                        "conflicting readonly library type contract identity",
                    ));
                }
            } else {
                imports.insert(import.id, import.clone());
            }
        }
    }
    Ok(imports.into_values().collect())
}

fn public_type_closure(
    definition: &BlueprintDefinition,
    ports: impl Iterator<Item = PinType>,
) -> Result<Vec<TypeDeclaration>, DefinitionError> {
    let mut pending: Vec<_> = ports.collect();
    let mut ids = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if let PinType::NamedType(id) = ty {
            if !ids.insert(id) {
                continue;
            }
            let declaration = definition.type_declaration(ty)?;
            match &declaration.body {
                TypeDeclarationKind::Array { element, .. } => pending.push(*element),
                TypeDeclarationKind::Struct { fields } => {
                    pending.extend(fields.iter().map(|f| f.data_type))
                }
                TypeDeclarationKind::Enum { .. } => {}
            }
        }
    }
    Ok(definition
        .types
        .iter()
        .filter(|d| ids.contains(&d.id))
        .cloned()
        .collect())
}
impl BlueprintDefinition {
    pub(crate) fn validate_imports(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut ports = 0usize;
        for import in &self.imports {
            if !ids.insert(import.id)
                || import.name.trim().is_empty()
                || import.name.len() > 1024
                || !names.insert(&import.name)
            {
                return Err(invalid("invalid import identity/name"));
            }
            if !self
                .bindings
                .iter()
                .any(|b| b.id == import.binding && b.kind == BindingKind::Resource)
            {
                return Err(DefinitionError::InvalidBinding);
            }
            import.signature.validate()?;
            ports = ports
                .saturating_add(import.signature.inputs.len() + import.signature.outputs.len());
        }
        if ports > limits.ports || self.total_text_bytes() > limits.text_bytes {
            return Err(DefinitionError::Budget);
        }
        Ok(())
    }
}
pub fn uses_public_interface_features(definition: &BlueprintDefinition) -> bool {
    !definition.imports.is_empty() || definition.graphs.iter().flat_map(|g| &g.data.nodes).any(|n| matches!(n.property, NodeProperty::PublicInterface(_)) || matches!(&n.property,NodeProperty::HostCall(p) if matches!(p.operation,Some(HostOperation::SceneGetPrefabInstance|HostOperation::AnimatorGetPhase|HostOperation::SceneDestroyPrefab))))
}
/// Same derivation used by both local copies and references to members of a copied target.
pub fn copied_behavior_identity<T: cell_id::TypedCellId>(
    namespace: CellId,
    role: &str,
    source: T,
) -> T {
    cell_id::NamespacedIdGenerator::new(namespace).derive(format!("behavior/copy/{role}/{source}"))
}

/// Local synchronous calls share the same recursion rules for public signatures
/// and full compilation. Only ordinary function calls may form a cycle.
#[derive(Default)]
pub struct SyncCallGraph<'a> {
    calls: BTreeMap<ExportId, Vec<ExportId>>,
    callers: BTreeMap<ExportId, Vec<ExportId>>,
    restricted: Vec<(&'a InterfaceDeclaration, NodeId, &'a InterfaceDeclaration)>,
}

impl<'a> SyncCallGraph<'a> {
    pub fn record(
        &mut self,
        export: &'a InterfaceDeclaration,
        node: &NodeData,
        target: &'a InterfaceDeclaration,
    ) {
        self.calls.entry(export.id).or_default().push(target.id);
        self.callers.entry(target.id).or_default().push(export.id);
        if node.template != NodeTemplate::CallFunction
            || export.kind != InterfaceKind::Function
            || target.kind != InterfaceKind::Function
        {
            self.restricted.push((export, node.id, target));
        }
    }

    pub fn restricted_cycle(
        self,
    ) -> Option<(&'a InterfaceDeclaration, NodeId, &'a InterfaceDeclaration)> {
        if self.restricted.is_empty() {
            return None;
        }
        // A restricted edge need not be the edge that closes the DFS cycle.
        let components = call_components(&self.calls, &self.callers);
        self.restricted
            .into_iter()
            .find(|(from, _, to)| components[&from.id] == components[&to.id])
    }
}

// Iterative Kosaraju traversal keeps deep authored graphs off the host stack.
fn call_components(
    calls: &BTreeMap<ExportId, Vec<ExportId>>,
    callers: &BTreeMap<ExportId, Vec<ExportId>>,
) -> BTreeMap<ExportId, ExportId> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for &root in calls.keys() {
        let mut stack = vec![(root, false)];
        while let Some((id, finished)) = stack.pop() {
            if finished {
                order.push(id);
            } else if seen.insert(id) {
                stack.push((id, true));
                stack.extend(
                    calls
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .map(|&next| (next, false)),
                );
            }
        }
    }
    let mut components = BTreeMap::new();
    for root in order.into_iter().rev() {
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if seen.remove(&id) {
                components.insert(id, root);
                pending.extend(callers.get(&id).into_iter().flatten().copied());
            }
        }
    }
    components
}

fn validate_public_sync_graph(
    definition: &BlueprintDefinition,
    root: &InterfaceDeclaration,
) -> Result<(), DefinitionError> {
    let mut calls = SyncCallGraph::default();
    let mut pending = vec![root];
    let mut seen = BTreeSet::new();
    while let Some(export) = pending.pop() {
        if !seen.insert(export.id) {
            continue;
        }
        let graph = export
            .graph
            .and_then(|id| definition.graph(id))
            .ok_or_else(|| invalid("public entry graph is unbound"))?;
        for node in graph.nodes.iter().filter(|n| n.enabled) {
            let synchronous_public_call = node.template == NodeTemplate::PublicCall
                && matches!(&node.property, NodeProperty::PublicInterface(property)
                if property.import.and_then(|id| definition.imports.iter().find(|import| import.id == id))
                    .is_some_and(|import| import.signature.kind == InterfaceKind::Function));

            if node.template == NodeTemplate::LibraryCall
                && node_semantics(definition, node)?.may_suspend
            {
                return Err(invalid(
                    "public synchronous entry cannot call a library Task",
                ));
            }
            if matches!(
                node.template,
                NodeTemplate::Delay
                    | NodeTemplate::Yield
                    | NodeTemplate::WaitEvent
                    | NodeTemplate::HostTask
                    | NodeTemplate::CallTask
                    | NodeTemplate::PublicCall
                    | NodeTemplate::SetPublicProperty
                    | NodeTemplate::SubscribePublicSignal
            ) && !synchronous_public_call
                || matches!(&node.property,NodeProperty::HostCall(p) if matches!(p.operation,Some(HostOperation::UiMount|HostOperation::UiClose|HostOperation::SceneReplace|HostOperation::SceneDestroyPrefab)))
            {
                return Err(invalid(
                    "public synchronous entry cannot suspend or invoke an asynchronous interface",
                ));
            }
            let child = match &node.property {
                NodeProperty::Export(child) if node.template == NodeTemplate::CallFunction => {
                    *child
                }
                NodeProperty::Collection(p) if node.template == NodeTemplate::ForEach => p.body,
                _ => None,
            };
            if let Some(child) = child {
                let target = definition
                    .interfaces
                    .iter()
                    .find(|e| e.id == child)
                    .ok_or_else(|| invalid("public synchronous callee missing"))?;
                calls.record(export, node, target);
                pending.push(target);
            }
        }
    }
    if calls.restricted_cycle().is_some() {
        return Err(invalid(
            "public synchronous entry recursion through command or ForEach",
        ));
    }
    Ok(())
}
