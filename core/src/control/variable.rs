use std::collections::BTreeMap;

use super::id::setting_id;
use super::{
    ControlError, ControlValue, EntryFlags, Permission, Persistence, SettingId, ValueConstraints,
    ValueKind, ValueSource,
};

#[derive(Clone, Debug, PartialEq)]
pub struct VariableSpec {
    pub id: SettingId,
    pub name: String,
    pub description: String,
    pub default: ControlValue,
    pub constraints: ValueConstraints,
    pub read_permission: Permission,
    pub write_permission: Permission,
    pub flags: EntryFlags,
    pub persistence: Persistence,
}

impl VariableSpec {
    pub fn new(name: impl Into<String>, default: impl Into<ControlValue>) -> Self {
        let name = name.into();
        Self {
            id: setting_id(&name),
            name,
            description: String::new(),
            default: default.into(),
            constraints: ValueConstraints::default(),
            read_permission: Permission::Read,
            write_permission: Permission::Operate,
            flags: EntryFlags::default(),
            persistence: Persistence::Transient,
        }
    }

    pub fn with_id(mut self, id: SettingId) -> Self {
        self.id = id;
        self
    }

    pub fn observed(name: impl Into<String>, initial: impl Into<ControlValue>) -> Self {
        Self::new(name, initial).with_flags(EntryFlags::default().read_only())
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_constraints(mut self, constraints: ValueConstraints) -> Self {
        self.constraints = constraints;
        self
    }

    pub fn with_permission(mut self, permission: Permission) -> Self {
        self.read_permission = permission;
        self.write_permission = permission;
        self
    }

    pub fn with_read_permission(mut self, permission: Permission) -> Self {
        self.read_permission = permission;
        self
    }

    pub fn with_write_permission(mut self, permission: Permission) -> Self {
        self.write_permission = permission;
        self
    }

    pub fn with_flags(mut self, flags: EntryFlags) -> Self {
        self.flags = flags;
        self
    }

    pub fn with_persistence(mut self, persistence: Persistence) -> Self {
        self.persistence = persistence;
        self
    }

    pub fn kind(&self) -> ValueKind {
        self.default.kind()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariableSnapshot {
    pub spec: VariableSpec,
    pub value: ControlValue,
    pub source: ValueSource,
    pub layers: Vec<(ValueSource, ControlValue)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariableChange {
    pub name: String,
    pub old_value: ControlValue,
    pub old_source: ValueSource,
    pub new_value: ControlValue,
    pub new_source: ValueSource,
    pub changed_source: ValueSource,
}

pub(crate) struct VariableEntry {
    spec: VariableSpec,
    layers: BTreeMap<ValueSource, ControlValue>,
}

impl VariableEntry {
    pub fn new(spec: VariableSpec) -> Result<Self, ControlError> {
        spec.constraints.validate(&spec.default)?;
        let mut layers = BTreeMap::new();
        layers.insert(ValueSource::Default, spec.default.clone());
        Ok(Self { spec, layers })
    }

    pub fn spec(&self) -> &VariableSpec {
        &self.spec
    }

    pub fn snapshot(&self) -> VariableSnapshot {
        let (source, value) = self.effective();
        VariableSnapshot {
            spec: self.spec.clone(),
            value: value.clone(),
            source,
            layers: self
                .layers
                .iter()
                .map(|(source, value)| (*source, value.clone()))
                .collect(),
        }
    }

    pub fn set(
        &mut self,
        value: ControlValue,
        source: ValueSource,
        bypass_read_only: bool,
    ) -> Result<VariableChange, ControlError> {
        if self.spec.flags.read_only && !bypass_read_only {
            return Err(ControlError::ReadOnly(format!(
                "{} is read-only",
                self.spec.name
            )));
        }
        if value.kind() != self.spec.kind() {
            return Err(ControlError::InvalidValue {
                expected: self.spec.kind(),
                value: value.display_text(),
            });
        }
        self.spec.constraints.validate(&value)?;

        let (old_source, old_value) = self.effective();
        let old_value = old_value.clone();
        self.layers.insert(source, value);
        let (new_source, new_value) = self.effective();
        Ok(VariableChange {
            name: self.spec.name.clone(),
            old_value,
            old_source,
            new_value: new_value.clone(),
            new_source,
            changed_source: source,
        })
    }

    pub fn validate_value(&self, value: &ControlValue) -> Result<(), ControlError> {
        if value.kind() != self.spec.kind() {
            return Err(ControlError::InvalidValue {
                expected: self.spec.kind(),
                value: value.display_text(),
            });
        }
        self.spec.constraints.validate(value)
    }

    pub fn layer(&self, source: ValueSource) -> Option<&ControlValue> {
        self.layers.get(&source)
    }

    pub fn set_raw(
        &mut self,
        raw: &str,
        source: ValueSource,
    ) -> Result<VariableChange, ControlError> {
        let value = ControlValue::parse_as(self.spec.kind(), raw)?;
        self.set(value, source, false)
    }

    pub fn reset(&mut self, source: ValueSource) -> Result<VariableChange, ControlError> {
        if source == ValueSource::Default {
            return Err(ControlError::ReadOnly(
                "the default value layer cannot be removed".to_owned(),
            ));
        }
        let (old_source, old_value) = self.effective();
        let old_value = old_value.clone();
        self.layers.remove(&source);
        let (new_source, new_value) = self.effective();
        Ok(VariableChange {
            name: self.spec.name.clone(),
            old_value,
            old_source,
            new_value: new_value.clone(),
            new_source,
            changed_source: source,
        })
    }

    fn effective(&self) -> (ValueSource, &ControlValue) {
        self.layers
            .iter()
            .next_back()
            .map(|(source, value)| (*source, value))
            .expect("the default control value layer is always present")
    }
}
