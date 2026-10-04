use serde::{Deserialize, Serialize};

use super::{ControlValue, Persistence, SettingId, VariableChange};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Transport-neutral settings document handed to a storage adapter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSnapshot {
    #[serde(deserialize_with = "baseline_generation")]
    pub format_generation: String,
    #[serde(deserialize_with = "settingssnapshot_schema")]
    pub schema_id: String,
    #[serde(deserialize_with = "baseline_version")]
    pub schema_version: u32,
    pub scope: Persistence,
    pub settings: Vec<PersistedSetting>,
}

impl SettingsSnapshot {
    pub fn new(scope: Persistence, settings: Vec<PersistedSetting>) -> Self {
        Self {
            format_generation: "cell-baseline-1".into(),
            schema_id: "cell.control_settings".into(),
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

fn settingssnapshot_schema<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell.control_settings" {
        return Err(serde::de::Error::custom("unsupported Cell format identity"));
    }
    Ok(value)
}

fn baseline_generation<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell-baseline-1" {
        return Err(serde::de::Error::custom(
            "unsupported Cell format generation",
        ));
    }
    Ok(value)
}

fn baseline_version<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    let value = <u32 as serde::Deserialize>::deserialize(de)?;
    if value != 1 {
        return Err(serde::de::Error::custom("unsupported Cell format version"));
    }
    Ok(value)
}

#[cfg(test)]
mod baseline_tests {
    use super::*;
    #[test]
    fn settings_baseline_is_explicit_and_cannot_be_confused_with_other_envelopes() {
        let snapshot = SettingsSnapshot::new(Persistence::User, vec![]);
        let current = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_value::<SettingsSnapshot>(current.clone()).unwrap(),
            snapshot
        );
        for field in ["format_generation", "schema_id", "schema_version"] {
            let mut invalid = current.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<SettingsSnapshot>(invalid).is_err());
        }
        for (field, value) in [
            ("format_generation", serde_json::json!("old")),
            ("schema_id", serde_json::json!("cell.semantic_snapshot")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut invalid = current.clone();
            invalid[field] = value;
            assert!(serde_json::from_value::<SettingsSnapshot>(invalid).is_err());
        }
    }
}
