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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicInterfaceSignature {
    pub qualified: QualifiedInterface,
    pub kind: InterfaceKind,
    pub inputs: Vec<PortDeclaration>,
    pub outputs: Vec<PortDeclaration>,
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
        if self.kind == InterfaceKind::Task || self.inputs.len() > 1 || self.outputs.len() > 1 {
            return Err(invalid(
                "M5 public interfaces support at most one input/output; cross-task calls require a later format",
            ));
        }
        let mut ids = BTreeSet::new();
        for ports in [&self.inputs, &self.outputs] {
            let mut names = BTreeSet::new();
            for p in ports {
                if p.name.trim().is_empty()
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
        if self.kind == InterfaceKind::Property && self.outputs.len() != 1 {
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
        qualified,
        kind: export.kind,
        inputs,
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
        ) || matches!(&node.property,NodeProperty::HostCall(p) if matches!(p.operation,Some(HostOperation::UiMount|HostOperation::UiClose|HostOperation::SceneDestroyPrefab)))
        {
            return Err(invalid(
                "public synchronous entry cannot suspend or call another owner",
            ));
        }
        if node.template == NodeTemplate::CallFunction {
            if let NodeProperty::Export(Some(child)) = node.property {
                validate_public_sync_graph(definition, child, active, done)?;
            }
        }
    }
    active.remove(&export.id);
    done.insert(export.id);
    Ok(())
}
