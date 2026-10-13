//! Public ABI projections. Imports are references to foreign declarations, not declarations owned by this definition.
use crate::*;
use cell_id::CellId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
        self.inputs
            .iter()
            .chain(&self.outputs)
            .map(|p| p.name.len())
            .sum()
    }
}
/// Produces a signature only from the target's actual declaration. Caller projections are never authority.
pub fn public_interface_signature(
    definition: &BlueprintDefinition,
    qualified: QualifiedInterface,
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
        validate_public_sync_graph(
            definition,
            export.id,
            &mut BTreeSet::new(),
            &mut BTreeSet::new(),
        )?;
    }
    let signature = PublicInterfaceSignature {
        required_import_types: public_import_type_contracts(
            definition,
            inputs.iter().chain(&export.outputs).map(|p| p.data_type),
        )?,
        declaration_source: None,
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
            let (source, table) = signature.type_contract(id)?;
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
    pub fn type_contract(
        &self,
        id: TypeId,
    ) -> Result<(DeclarationSource, &[TypeDeclaration]), DefinitionError> {
        let mut matches = Vec::new();
        if self.required_types.iter().any(|t| t.id == id) {
            matches.push((
                self.declaration_source
                    .ok_or_else(|| invalid("nominal public type source missing"))?,
                self.required_types.as_slice(),
            ));
        }
        for contract in &self.required_import_types {
            if contract.types.iter().any(|t| t.id == id) {
                matches.push((contract.source, contract.types.as_slice()));
            }
        }
        if matches.len() != 1 {
            return Err(invalid("Ambiguous or missing public type source"));
        }
        Ok(matches.remove(0))
    }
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

fn validate_public_sync_graph(
    definition: &BlueprintDefinition,
    export: ExportId,
    active: &mut BTreeSet<ExportId>,
    done: &mut BTreeSet<ExportId>,
) -> Result<(), DefinitionError> {
    if done.contains(&export) {
        return Ok(());
    }
    if !active.insert(export) {
        return Err(invalid("public synchronous entry recursion"));
    }
    let export = definition
        .interfaces
        .iter()
        .find(|e| e.id == export)
        .ok_or_else(|| invalid("public synchronous callee missing"))?;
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
        if node.template == NodeTemplate::CallFunction
            && let NodeProperty::Export(Some(child)) = node.property
        {
            validate_public_sync_graph(definition, child, active, done)?;
        }
    }
    active.remove(&export.id);
    done.insert(export.id);
    Ok(())
}
