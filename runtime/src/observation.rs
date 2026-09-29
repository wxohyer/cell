//! Read-only runtime discovery, deliberately excluding private instance variables.
use crate::*;
use blueprint::*;
use blueprint_definition::PublicInterfaceSignature;

#[derive(Clone, Debug)]
pub struct OwnerObservation {
    pub handle: OwnerHandle,
    pub kind: OwnerKind,
    pub state: OwnerState,
    pub parent: Option<OwnerHandle>,
    pub instances: Vec<InstanceHandle>,
}
#[derive(Clone, Debug)]
pub struct PublicInterfaceObservation {
    pub signature: PublicInterfaceSignature,
    pub definition_source: Option<DefinitionSourceKey>,
    pub endpoint_source: Option<FrozenResourceRef>,
    pub binding_owner: Option<BindingOwner>,
    /// Only an explicitly exported variable-backed property. Text protection is the
    /// external presentation adapter's policy; this is never a private-vars API.
    pub property: Option<Value>,
}
impl RunSession {
    pub fn observe_owners(&self) -> Vec<OwnerObservation> {
        self.owners
            .records
            .values()
            .map(|owner| OwnerObservation {
                handle: owner.handle,
                kind: owner.kind,
                state: owner.state,
                parent: owner.parent,
                instances: self
                    .instances
                    .values()
                    .filter(|record| record.handle.owner == owner.handle)
                    .map(|record| record.handle)
                    .collect(),
            })
            .collect()
    }
    pub fn observe_public_interfaces(
        &self,
        instance: InstanceHandle,
    ) -> RuntimeResult<Vec<PublicInterfaceObservation>> {
        let record = self.instance(instance)?;
        let owner = self.owners.get(self.run, instance.owner)?;
        let mut result = Vec::new();
        for export in record.program.public_interfaces.values() {
            let property = match export.implementation {
                CompiledPublicImplementation::Property { variable }
                    if owner.state == OwnerState::Ready =>
                {
                    let value = self.variable(instance, variable)?;
                    self.public_value(&value)?;
                    Some(value)
                }
                _ => None,
            };
            result.push(PublicInterfaceObservation {
                definition_source: record.program.definition_source,
                endpoint_source: record.source_resource,
                binding_owner: record.binding_plan.as_ref().map(|plan| plan.binding_owner),
                signature: record
                    .endpoints
                    .get(&export.signature.qualified.export)
                    .map(|endpoint| {
                        let mut signature = endpoint.signature.declaration.clone();
                        signature.qualified = endpoint.qualified;
                        signature
                    })
                    .unwrap_or_else(|| export.signature.clone()),
                property,
            });
        }
        Ok(result)
    }
}
