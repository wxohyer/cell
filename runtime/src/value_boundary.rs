//! One bounded traversal for all runtime reference boundaries. Arc sharing never discounts payload cost.
use crate::*;
use blueprint::*;
impl RunSession {
    pub(crate) fn value_limits(&self) -> ValueVisitLimits {
        ValueVisitLimits {
            bytes: self.execution_limits.value_bytes,
            nodes: 16384,
            depth: 32,
        }
    }
    pub(crate) fn validate_value_references(&self, value: &Value) -> RuntimeResult<()> {
        visit_value(value, self.value_limits(), |value| {
            match value {
                Value::Handle(handle) => {
                    self.validate_handle(*handle).map_err(|e| e.to_string())?
                }
                Value::Array(value) => self
                    .validate_resource(value.ty().source.resource)
                    .map_err(|e| e.to_string())?,
                Value::Struct(value) => self
                    .validate_resource(value.ty().source.resource)
                    .map_err(|e| e.to_string())?,
                Value::Enum(value) => self
                    .validate_resource(value.ty().source.resource)
                    .map_err(|e| e.to_string())?,
                Value::Resource(resource) => self
                    .validate_resource(*resource)
                    .map_err(|e| e.to_string())?,
                Value::Float(number) if !number.is_finite() => {
                    return Err("non-finite runtime number".into());
                }
                Value::Vector(numbers) if numbers.iter().any(|n| !n.is_finite()) => {
                    return Err("non-finite runtime vector".into());
                }
                Value::Color(numbers) if numbers.iter().any(|n| !n.is_finite()) => {
                    return Err("non-finite runtime color".into());
                }
                _ => {}
            }
            Ok(())
        })
        .map_err(|m| RuntimeError::new(RuntimeErrorKind::InvalidHandle, m))?;
        Ok(())
    }
    pub(crate) fn validate_private_targets(
        &self,
        scope: &InvocationScope,
        value: &Value,
    ) -> RuntimeResult<()> {
        visit_value(value, self.value_limits(), |value| {
            if let Value::Handle(RuntimeHandle::Object(object)) = value
                && object.owner != scope.owner
                && matches!(
                    object.kind,
                    ObjectKind::UiWidget
                        | ObjectKind::Entity
                        | ObjectKind::Component
                        | ObjectKind::Animator
                        | ObjectKind::AudioSource
                )
            {
                return Err("cross-owner private object access requires a public interface".into());
            }
            Ok(())
        })
        .map_err(|m| RuntimeError::new(RuntimeErrorKind::InvalidHandle, m))?;
        Ok(())
    }
    pub(crate) fn validate_resume_references(&self, payload: &ResumePayload) -> RuntimeResult<()> {
        match payload {
            ResumePayload::HostTask {
                result: Ok(values), ..
            }
            | ResumePayload::LibraryTask {
                result: Ok(values), ..
            } => {
                for value in values.values() {
                    self.validate_value_references(value)?;
                }
            }
            ResumePayload::Event { values, .. } => {
                for value in values.values() {
                    self.validate_value_references(value)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn nested_private_handles_resources_and_retired_refs_are_never_hidden_by_composites() {
        let project = SystemIdGenerator.generate::<OwnerId>().into_raw();
        let resource = FrozenResourceRef {
            project,
            resource: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            kind: ResourceKind::BlueprintLibrary,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            },
        };
        let source = DefinitionSourceKey {
            resource,
            definition: SystemIdGenerator.generate(),
        };
        let array = TypeKey {
            source,
            id: SystemIdGenerator.generate(),
        };
        let structure = TypeKey {
            source,
            id: SystemIdGenerator.generate(),
        };
        let field = SystemIdGenerator.generate();
        let table: TypeTable = [
            (
                array,
                CompiledTypeDeclaration::Array {
                    element: ValueType::Handle,
                    max_items: 4,
                },
            ),
            (
                structure,
                CompiledTypeDeclaration::Struct {
                    fields: [(
                        field,
                        CompiledStructField {
                            name: "hidden".into(),
                            data_type: ValueType::Typed(array),
                        },
                    )]
                    .into(),
                },
            ),
        ]
        .into();
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session.freeze_resources(vec![resource]).unwrap();
        let mut host = NullHost;
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let object = session
            .register_object(owner, ObjectKind::UiWidget)
            .unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        let private = Value::Array(
            TypedArrayValue::new(
                &table,
                array,
                vec![Value::Handle(RuntimeHandle::Object(object))],
            )
            .unwrap(),
        );
        let nested = Value::Struct(
            TypedStructValue::new(&table, structure, [(field, private)].into()).unwrap(),
        );
        assert!(session.validate_value_references(&nested).is_ok());
        assert!(session.public_value(&nested).is_err());
        session.close_owner(owner, &mut host).unwrap();
        assert!(session.validate_value_references(&nested).is_err());
        let resource_array = TypeKey {
            source,
            id: SystemIdGenerator.generate(),
        };
        let resource_table: TypeTable = [(
            resource_array,
            CompiledTypeDeclaration::Array {
                element: ValueType::Resource,
                max_items: 4,
            },
        )]
        .into();
        let value = Value::Array(
            TypedArrayValue::new(
                &resource_table,
                resource_array,
                vec![Value::Resource(resource)],
            )
            .unwrap(),
        );
        assert!(session.public_value(&value).is_err());
    }
    #[test]
    fn receiver_type_table_rejects_value_built_against_different_same_identity_shape() {
        let raw = || SystemIdGenerator.generate::<OwnerId>().into_raw();
        let source = DefinitionSourceKey {
            resource: FrozenResourceRef {
                project: raw(),
                resource: raw(),
                kind: ResourceKind::BlueprintLibrary,
                version: ResourceVersion::Published { revision: raw() },
            },
            definition: SystemIdGenerator.generate(),
        };
        let key = TypeKey {
            source,
            id: SystemIdGenerator.generate(),
        };
        let field = SystemIdGenerator.generate();
        let sender: TypeTable = [(
            key,
            CompiledTypeDeclaration::Struct {
                fields: [(
                    field,
                    CompiledStructField {
                        name: "value".into(),
                        data_type: ValueType::Int,
                    },
                )]
                .into(),
            },
        )]
        .into();
        let value = Value::Struct(
            TypedStructValue::new(&sender, key, [(field, Value::Int(1))].into()).unwrap(),
        );
        let mut program = CompiledProgram::new(SourceOwner {
            project: source.resource.project,
            resource: source.resource.resource,
            definition: source.definition,
        });
        program.types = [(
            key,
            CompiledTypeDeclaration::Struct {
                fields: [(
                    field,
                    CompiledStructField {
                        name: "value".into(),
                        data_type: ValueType::Str,
                    },
                )]
                .into(),
            },
        )]
        .into();
        let port = EntryPort {
            id: SystemIdGenerator.generate(),
            name: "record".into(),
            ty: ValueType::Typed(key),
        };
        assert!(
            crate::session::validate_program_arguments(
                &program,
                std::slice::from_ref(&port),
                &[(port.id, value)].into(),
                Default::default()
            )
            .is_err()
        );
    }
}
