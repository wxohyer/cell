use std::collections::{BTreeMap, BTreeSet};

use super::command::{CommandEntry, CommandHandler};
use super::policy::ControlPolicy;
use super::variable::VariableEntry;
use super::{
    CommandInvocation, CommandOutput, CommandSpec, ControlError, ControlValue, PersistedSetting,
    Persistence, Principal, RequestId, SETTINGS_SCHEMA_VERSION, SettingsImportReport,
    SettingsSnapshot, ValueSource, VariableChange, VariableSnapshot, VariableSpec,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Variable,
    Command,
}

impl std::fmt::Display for EntryKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Variable => "variable",
            Self::Command => "command",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntrySnapshot {
    Variable(VariableSnapshot),
    Command(CommandSpec),
}

impl EntrySnapshot {
    pub fn name(&self) -> &str {
        match self {
            Self::Variable(variable) => &variable.spec.name,
            Self::Command(command) => &command.name,
        }
    }

    pub fn kind(&self) -> EntryKind {
        match self {
            Self::Variable(_) => EntryKind::Variable,
            Self::Command(_) => EntryKind::Command,
        }
    }
}

enum Entry {
    Variable(VariableEntry),
    Command(CommandEntry),
}

impl Entry {
    fn snapshot(&self) -> EntrySnapshot {
        match self {
            Self::Variable(variable) => EntrySnapshot::Variable(variable.snapshot()),
            Self::Command(command) => EntrySnapshot::Command(command.spec().clone()),
        }
    }
}

#[derive(Default)]
pub struct ControlRegistry {
    entries: BTreeMap<String, Entry>,
}

impl ControlRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_variable(&mut self, spec: VariableSpec) -> Result<(), ControlError> {
        validate_name(&spec.name)?;
        if self.entries.contains_key(&spec.name) {
            return Err(ControlError::DuplicateName(spec.name));
        }
        if self.entries.values().any(
            |entry| matches!(entry, Entry::Variable(variable) if variable.spec().id == spec.id),
        ) {
            return Err(ControlError::DuplicateId(spec.id.to_string()));
        }
        if spec.persistence != Persistence::Transient && spec.flags.read_only {
            return Err(ControlError::InvalidPersistence(format!(
                "read-only setting {} cannot use {:?} persistence",
                spec.name, spec.persistence
            )));
        }
        if spec.persistence != Persistence::Transient && spec.flags.sensitive {
            return Err(ControlError::InvalidPersistence(format!(
                "sensitive setting {} must use a dedicated secret store",
                spec.name
            )));
        }
        self.entries.insert(
            spec.name.clone(),
            Entry::Variable(VariableEntry::new(spec)?),
        );
        Ok(())
    }

    pub fn register_setting(&mut self, spec: VariableSpec) -> Result<(), ControlError> {
        self.register_variable(spec)
    }

    pub fn register_command<F>(&mut self, spec: CommandSpec, handler: F) -> Result<(), ControlError>
    where
        F: FnMut(&CommandInvocation) -> Result<CommandOutput, ControlError> + Send + 'static,
    {
        validate_name(&spec.name)?;
        if self.entries.contains_key(&spec.name) {
            return Err(ControlError::DuplicateName(spec.name));
        }
        if self
            .entries
            .values()
            .any(|entry| matches!(entry, Entry::Command(command) if command.spec().id == spec.id))
        {
            return Err(ControlError::DuplicateId(spec.id.to_string()));
        }
        let name = spec.name.clone();
        let handler: CommandHandler = Box::new(handler);
        self.entries
            .insert(name, Entry::Command(CommandEntry::new(spec, handler)?));
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entry(&self, name: &str) -> Option<EntrySnapshot> {
        self.entries.get(name).map(Entry::snapshot)
    }

    pub fn kind(&self, name: &str) -> Option<EntryKind> {
        self.entries.get(name).map(|entry| match entry {
            Entry::Variable(_) => EntryKind::Variable,
            Entry::Command(_) => EntryKind::Command,
        })
    }

    pub fn variable(&self, name: &str) -> Result<VariableSnapshot, ControlError> {
        match self.entries.get(name) {
            Some(Entry::Variable(variable)) => Ok(variable.snapshot()),
            Some(Entry::Command(_)) => Err(ControlError::WrongEntryKind {
                name: name.to_owned(),
                expected: EntryKind::Variable,
            }),
            None => Err(ControlError::NotFound(name.to_owned())),
        }
    }

    pub fn setting(&self, name: &str) -> Result<VariableSnapshot, ControlError> {
        self.variable(name)
    }

    pub fn entries(&self) -> Vec<EntrySnapshot> {
        self.entries.values().map(Entry::snapshot).collect()
    }

    pub fn completions(&self, prefix: &str) -> Vec<EntrySnapshot> {
        self.entries
            .range(prefix.to_owned()..)
            .take_while(|(name, _)| name.starts_with(prefix))
            .map(|(_, entry)| entry.snapshot())
            .collect()
    }

    pub(crate) fn visible_entries(
        &self,
        prefix: &str,
        principal: &Principal,
        policy: ControlPolicy<'_>,
    ) -> Vec<EntrySnapshot> {
        self.completions(prefix)
            .into_iter()
            .filter(|entry| match entry {
                EntrySnapshot::Variable(variable) => {
                    !variable.spec.flags.sensitive
                        && policy
                            .check(
                                principal,
                                variable.spec.read_permission,
                                variable.spec.flags,
                            )
                            .is_ok()
                }
                EntrySnapshot::Command(command) => policy
                    .check(principal, command.permission, command.flags)
                    .is_ok(),
            })
            .collect()
    }

    pub(crate) fn set_variable(
        &mut self,
        name: &str,
        raw: &str,
        source: ValueSource,
    ) -> Result<(VariableChange, VariableSnapshot), ControlError> {
        let variable = self.variable_entry_mut(name)?;
        let change = variable.set_raw(raw, source)?;
        Ok((change, variable.snapshot()))
    }

    pub(crate) fn publish_variable(
        &mut self,
        name: &str,
        value: ControlValue,
    ) -> Result<(VariableChange, VariableSnapshot), ControlError> {
        let variable = self.variable_entry_mut(name)?;
        let change = variable.set(value, ValueSource::CodeOverride, true)?;
        Ok((change, variable.snapshot()))
    }

    pub(crate) fn reset_variable(
        &mut self,
        name: &str,
        source: ValueSource,
    ) -> Result<(VariableChange, VariableSnapshot), ControlError> {
        let variable = self.variable_entry_mut(name)?;
        let change = variable.reset(source)?;
        Ok((change, variable.snapshot()))
    }

    pub(crate) fn save_variable(
        &mut self,
        name: &str,
    ) -> Result<(VariableChange, VariableSnapshot), ControlError> {
        let variable = self.variable_entry_mut(name)?;
        let Some(source) = variable.spec().persistence.value_source() else {
            return Err(ControlError::InvalidPersistence(format!(
                "{} is transient and cannot be saved",
                variable.spec().name
            )));
        };
        let value = variable.snapshot().value;
        let change = variable.set(value, source, false)?;
        Ok((change, variable.snapshot()))
    }

    pub(crate) fn invoke_command(
        &mut self,
        name: &str,
        request_id: RequestId,
        principal_id: cell_permission::PrincipalId,
        principal: String,
        target: String,
        arguments: &[String],
    ) -> Result<CommandOutput, ControlError> {
        match self.entries.get_mut(name) {
            Some(Entry::Command(command)) => {
                command.invoke(request_id, principal_id, principal, target, arguments)
            }
            Some(Entry::Variable(_)) => Err(ControlError::WrongEntryKind {
                name: name.to_owned(),
                expected: EntryKind::Command,
            }),
            None => Err(ControlError::NotFound(name.to_owned())),
        }
    }

    pub(crate) fn is_sensitive(&self, name: &str) -> bool {
        match self.entries.get(name) {
            Some(Entry::Variable(variable)) => variable.spec().flags.sensitive,
            Some(Entry::Command(command)) => command.spec().flags.sensitive,
            None => false,
        }
    }

    pub(crate) fn export_settings(
        &self,
        scope: Persistence,
    ) -> Result<SettingsSnapshot, ControlError> {
        let Some(source) = scope.value_source() else {
            return Err(ControlError::InvalidPersistence(
                "transient settings do not have a persistence document".to_owned(),
            ));
        };
        let settings = self
            .entries
            .values()
            .filter_map(|entry| match entry {
                Entry::Variable(variable) if variable.spec().persistence == scope => {
                    variable.layer(source).map(|value| PersistedSetting {
                        id: variable.spec().id,
                        name: variable.spec().name.clone(),
                        value: value.clone(),
                    })
                }
                _ => None,
            })
            .collect();
        Ok(SettingsSnapshot::new(scope, settings))
    }

    pub(crate) fn import_settings(
        &mut self,
        snapshot: &SettingsSnapshot,
    ) -> Result<SettingsImportReport, ControlError> {
        if snapshot.format_generation != "cell-baseline-1"
            || snapshot.schema_id != "cell.control_settings"
            || snapshot.schema_version != SETTINGS_SCHEMA_VERSION
        {
            return Err(ControlError::UnsupportedSchema {
                expected: SETTINGS_SCHEMA_VERSION,
                actual: snapshot.schema_version,
            });
        }
        let Some(source) = snapshot.scope.value_source() else {
            return Err(ControlError::InvalidPersistence(
                "transient settings cannot be imported".to_owned(),
            ));
        };

        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut accepted = Vec::new();
        let mut ignored_names = Vec::new();

        for setting in &snapshot.settings {
            if !names.insert(setting.name.clone()) {
                return Err(ControlError::InvalidPersistence(format!(
                    "duplicate setting name {} in persistence document",
                    setting.name
                )));
            }
            if !ids.insert(setting.id) {
                return Err(ControlError::InvalidPersistence(format!(
                    "duplicate setting ID {} in persistence document",
                    setting.id
                )));
            }
            match self.entries.get(&setting.name) {
                None => ignored_names.push(setting.name.clone()),
                Some(Entry::Command(_)) => {
                    return Err(ControlError::WrongEntryKind {
                        name: setting.name.clone(),
                        expected: EntryKind::Variable,
                    });
                }
                Some(Entry::Variable(variable)) => {
                    if variable.spec().id != setting.id {
                        return Err(ControlError::InvalidPersistence(format!(
                            "setting ID mismatch for {}",
                            setting.name
                        )));
                    }
                    if variable.spec().persistence != snapshot.scope {
                        return Err(ControlError::InvalidPersistence(format!(
                            "setting {} is not persisted in {:?}",
                            setting.name, snapshot.scope
                        )));
                    }
                    variable.validate_value(&setting.value)?;
                    accepted.push((setting.name.clone(), setting.value.clone()));
                }
            }
        }

        let accepted_names: BTreeSet<_> = accepted.iter().map(|(name, _)| name.as_str()).collect();
        let reset_names = self
            .entries
            .iter()
            .filter_map(|(name, entry)| match entry {
                Entry::Variable(variable)
                    if variable.spec().persistence == snapshot.scope
                        && variable.layer(source).is_some()
                        && !accepted_names.contains(name.as_str()) =>
                {
                    Some(name.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>();

        let mut changes = Vec::with_capacity(reset_names.len() + accepted.len());
        for name in reset_names {
            let variable = self.variable_entry_mut(&name)?;
            changes.push(variable.reset(source)?);
        }
        for (name, value) in accepted {
            let variable = self.variable_entry_mut(&name)?;
            changes.push(variable.set(value, source, false)?);
        }

        Ok(SettingsImportReport {
            applied: changes.len(),
            ignored_names,
            changes,
        })
    }

    fn variable_entry_mut(&mut self, name: &str) -> Result<&mut VariableEntry, ControlError> {
        match self.entries.get_mut(name) {
            Some(Entry::Variable(variable)) => Ok(variable),
            Some(Entry::Command(_)) => Err(ControlError::WrongEntryKind {
                name: name.to_owned(),
                expected: EntryKind::Variable,
            }),
            None => Err(ControlError::NotFound(name.to_owned())),
        }
    }
}

pub(crate) fn validate_name(name: &str) -> Result<(), ControlError> {
    const BUILTINS: &[&str] = &["get", "set", "reset", "save", "describe", "list", "help"];
    if name.is_empty() || name.len() > 128 {
        return Err(ControlError::InvalidName(name.to_owned()));
    }
    if BUILTINS.contains(&name) {
        return Err(ControlError::InvalidName(name.to_owned()));
    }

    for segment in name.split('.') {
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return Err(ControlError::InvalidName(name.to_owned()));
        };
        if !(first.is_ascii_lowercase() || first == '_')
            || !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
        {
            return Err(ControlError::InvalidName(name.to_owned()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constructed_foreign_settings_header_never_applies_its_values() {
        let mut registry = ControlRegistry::new();
        let spec = VariableSpec::new("render.baseline", true).with_persistence(Persistence::User);
        let id = spec.id;
        registry.register_setting(spec).unwrap();
        let before = registry.export_settings(Persistence::User).unwrap();
        let current = SettingsSnapshot::new(
            Persistence::User,
            vec![PersistedSetting {
                id,
                name: "render.baseline".into(),
                value: ControlValue::Bool(false),
            }],
        );
        let mut wrong_generation = current.clone();
        wrong_generation.format_generation = "old".into();
        let mut wrong_family = current.clone();
        wrong_family.schema_id = "cell.performance_report".into();
        let mut wrong_version = current.clone();
        wrong_version.schema_version = 2;
        for invalid in [wrong_generation, wrong_family, wrong_version] {
            assert!(registry.import_settings(&invalid).is_err());
            assert_eq!(registry.export_settings(Persistence::User).unwrap(), before);
        }
        registry.import_settings(&current).unwrap();
        assert_ne!(registry.export_settings(Persistence::User).unwrap(), before);
    }
    #[test]
    fn names_are_lowercase_namespaces_and_unique_across_kinds() {
        let mut registry = ControlRegistry::new();
        registry
            .register_variable(VariableSpec::new("render.vsync", true))
            .unwrap();
        assert!(matches!(
            registry.register_variable(VariableSpec::new("Render.VSync", true)),
            Err(ControlError::InvalidName(_))
        ));
        assert!(matches!(
            registry.register_variable(VariableSpec::new("help", true)),
            Err(ControlError::InvalidName(_))
        ));
        assert!(matches!(
            registry.register_command(CommandSpec::new("render.vsync"), |_| {
                Ok(CommandOutput::completed("unused"))
            }),
            Err(ControlError::DuplicateName(_))
        ));
    }

    #[test]
    fn ids_are_unique_within_each_definition_kind() {
        let mut registry = ControlRegistry::new();
        let original = VariableSpec::new("render.vsync", true);
        let duplicate_id = original.id;
        registry.register_setting(original).unwrap();

        assert!(matches!(
            registry
                .register_setting(VariableSpec::new("render.present", true).with_id(duplicate_id)),
            Err(ControlError::DuplicateId(_))
        ));
    }
}
