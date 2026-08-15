use serde::{Deserialize, Serialize};

use super::{ControlValue, Persistence, SettingId, VariableChange};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Transport-neutral settings document handed to a storage adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSnapshot {
    pub schema_version: u32,
    pub scope: Persistence,
    pub settings: Vec<PersistedSetting>,
}

impl SettingsSnapshot {
    pub fn new(scope: Persistence, settings: Vec<PersistedSetting>) -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            scope,
            settings,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedSetting {
    pub id: SettingId,
    pub name: String,
    pub value: ControlValue,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsImportReport {
    pub applied: usize,
    pub ignored_names: Vec<String>,
    pub changes: Vec<VariableChange>,
}
