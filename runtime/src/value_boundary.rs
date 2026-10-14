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
        self.validate_value_in_owner(None, value)
    }
    pub(crate) fn validate_value_for_owner(
        &self,
        owner: OwnerHandle,
        value: &Value,
    ) -> RuntimeResult<()> {
        self.validate_value_in_owner(Some(owner), value)
    }
    pub(crate) fn validate_value_for_program(
        &self,
        owner: OwnerHandle,
        program: &CompiledProgram,
        value: &Value,
    ) -> RuntimeResult<()> {
        self.validate_value_for_owner(owner, value)?;
        if matches!(value.value_type(), ValueType::Typed(_)) {
            validate_typed_value(
                &program.types,
                &value.value_type(),
                value,
                self.value_limits(),
            )
            .map_err(|e| RuntimeError::new(RuntimeErrorKind::TypeMismatch, e))?;
        }
        visit_value(value, self.value_limits(), |value| {
            let key = match value {
                Value::Array(v) => Some(v.ty()),
                Value::Struct(v) => Some(v.ty()),
                Value::Enum(v) => Some(v.ty()),
                _ => None,
            };
            if let Some(key) = key {
                self.library_types
                    .validate_receiver_source(key, &program.types)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .map_err(|e| RuntimeError::new(RuntimeErrorKind::InvalidHandle, e))?;
        Ok(())
    }
    pub(crate) fn validate_value_for_instance(
        &self,
        instance: InstanceHandle,
        value: &Value,
    ) -> RuntimeResult<()> {
        self.validate_value_for_program(instance.owner, &self.instance(instance)?.program, value)
    }
    fn validate_value_in_owner(
        &self,
        owner: Option<OwnerHandle>,
        value: &Value,
    ) -> RuntimeResult<()> {
        let cost = visit_value(value, self.value_limits(), |value| {
            match value {
                Value::Bytes(lease) => {
                    let owner =
                        owner.ok_or_else(|| "Bytes require an exact receiving Owner".to_owned())?;
                    self.bytes
                        .validate(owner, lease)
                        .map_err(|e| e.to_string())?;
                }
                Value::Handle(handle) => {
                    self.validate_handle(*handle).map_err(|e| e.to_string())?
                }
                Value::Array(value) => self
                    .validate_type_key(value.ty())
                    .map_err(|e| e.to_string())?,
                Value::Struct(value) => self
                    .validate_type_key(value.ty())
                    .map_err(|e| e.to_string())?,
                Value::Enum(value) => self
                    .validate_type_key(value.ty())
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
        if cost.logical_bytes > 16 * 1024 * 1024 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "Bytes logical value exceeds ceiling",
            ));
        }
        Ok(())
    }
    pub(crate) fn validate_values_for_owner<'a>(
        &self,
        owner: OwnerHandle,
        values: impl IntoIterator<Item = &'a Value>,
    ) -> RuntimeResult<()> {
        let mut logical = 0usize;
        for value in values {
            self.validate_value_for_owner(owner, value)?;
            let cost = visit_value(value, self.value_limits(), |_| Ok(()))
                .map_err(|error| RuntimeError::new(RuntimeErrorKind::Budget, error))?;
            logical = logical.checked_add(cost.logical_bytes).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "Bytes logical aggregate overflow")
            })?;
        }
        if logical > 16 * 1024 * 1024 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "Bytes logical aggregate exceeds ceiling",
            ));
        }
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
    pub(crate) fn validate_resume_references(
        &self,
        instance: InstanceHandle,
        payload: &ResumePayload,
    ) -> RuntimeResult<()> {
        match payload {
            ResumePayload::HostTask {
                result: Ok(values), ..
            }
            | ResumePayload::LibraryTask {
                result: Ok(values), ..
            } => {
                for value in values.values() {
                    self.validate_value_for_instance(instance, value)?;
                }
            }
            ResumePayload::Event { values, .. } => {
                for value in values.values() {
                    self.validate_value_for_instance(instance, value)?;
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
            source: source.into(),
            id: SystemIdGenerator.generate(),
        };
        let structure = TypeKey {
            source: source.into(),
            id: SystemIdGenerator.generate(),
        };
        let field = SystemIdGenerator.generate();
        let table: TypeTable = [
            (
                array.clone(),
                CompiledTypeDeclaration::Array {
                    element_numeric: None,
                    element: ValueType::Handle,
                    max_items: 4,
                },
            ),
            (
                structure.clone(),
                CompiledTypeDeclaration::Struct {
                    fields: [(
                        field,
                        CompiledStructField {
                            numeric: None,
                            name: "hidden".into(),
                            data_type: ValueType::Typed(array.clone()),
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
            source: source.into(),
            id: SystemIdGenerator.generate(),
        };
        let resource_table: TypeTable = [(
            resource_array.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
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
            source: source.into(),
            id: SystemIdGenerator.generate(),
        };
        let field = SystemIdGenerator.generate();
        let sender: TypeTable = [(
            key.clone(),
            CompiledTypeDeclaration::Struct {
                fields: [(
                    field,
                    CompiledStructField {
                        numeric: None,
                        name: "value".into(),
                        data_type: ValueType::Int,
                    },
                )]
                .into(),
            },
        )]
        .into();
        let value = Value::Struct(
            TypedStructValue::new(&sender, key.clone(), [(field, Value::Int(1))].into()).unwrap(),
        );
        let mut program = CompiledProgram::new(SourceOwner {
            project: source.resource.project,
            resource: source.resource.resource,
            definition: source.definition,
        });
        program.types = [(
            key.clone(),
            CompiledTypeDeclaration::Struct {
                fields: [(
                    field,
                    CompiledStructField {
                        numeric: None,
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
