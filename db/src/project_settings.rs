//! Portable project settings, independent of any editor or storage implementation.
use serde::{Deserialize, Serialize};

use crate::AssetId;

pub fn default_project_icon() -> String {
    "cube".into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettingsMetadata {
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default = "default_project_icon")]
    pub icon: String,
    #[serde(default)]
    pub raytracing_enabled: bool,
}

impl Default for ProjectSettingsMetadata {
    fn default() -> Self {
        Self {
            author: String::new(),
            description: String::new(),
            version: String::new(),
            icon: default_project_icon(),
            raytracing_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub icon: String,
    #[serde(default)]
    pub raytracing_enabled: bool,
    pub main: Option<AssetId>,
}

impl ProjectSettings {
    pub fn metadata(&self) -> ProjectSettingsMetadata {
        ProjectSettingsMetadata {
            author: self.author.clone(),
            description: self.description.clone(),
            version: self.version.clone(),
            icon: self.icon.clone(),
            raytracing_enabled: self.raytracing_enabled,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.chars().any(char::is_control)
        {
            return Err("项目名称不能为空，不能含控制字符，且最多 256 字节".into());
        }
        self.metadata().validate()
    }
}

impl ProjectSettingsMetadata {
    pub fn validate(&self) -> Result<(), String> {
        if self.author.len() > 256 || self.description.len() > 16 * 1024 || self.version.len() > 128
        {
            return Err("项目作者、描述或版本号超过长度限制".into());
        }
        if self
            .author
            .chars()
            .chain(self.version.chars())
            .any(char::is_control)
            || self
                .description
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
        {
            return Err("项目设置包含不支持的控制字符".into());
        }
        if !matches!(
            self.icon.as_str(),
            "cube" | "book" | "simulation" | "presentation"
        ) {
            return Err("项目图标必须是 cube、book、simulation 或 presentation".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn current_manifest_optional_settings_have_business_defaults() {
        let mut ids = SequenceIdGenerator::new(83_000_000);
        let original = crate::ProjectManifest::new(ids.generate(), "Current");
        let mut value = serde_json::to_value(&original).unwrap();
        for field in [
            "author",
            "description",
            "version",
            "icon",
            "raytracing_enabled",
        ] {
            value.as_object_mut().unwrap().remove(field);
        }
        let decoded: crate::ProjectManifest = serde_json::from_value(value).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded.settings(), original.settings());
        assert_eq!(decoded.icon, "cube");
        assert!(!decoded.raytracing_enabled);
        let mut old_settings = serde_json::to_value(decoded.settings()).unwrap();
        old_settings
            .as_object_mut()
            .unwrap()
            .remove("raytracing_enabled");
        assert!(
            !serde_json::from_value::<super::ProjectSettings>(old_settings)
                .unwrap()
                .raytracing_enabled
        );
        let metadata: super::ProjectSettingsMetadata =
            serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!metadata.raytracing_enabled);
        let mut enabled = decoded;
        let mut settings = enabled.settings();
        settings.raytracing_enabled = true;
        enabled.apply_settings(&settings);
        let reopened: crate::ProjectManifest =
            serde_json::from_slice(&serde_json::to_vec(&enabled).unwrap()).unwrap();
        assert!(reopened.raytracing_enabled);
        assert!(reopened.settings().metadata().raytracing_enabled);
    }

    #[test]
    fn bounded_settings_reject_invalid_name_and_icon() {
        let mut ids = SequenceIdGenerator::new(84_000_000);
        let mut settings = crate::ProjectManifest::new(ids.generate(), "Valid").settings();
        settings.name = " \n".into();
        assert!(settings.validate().is_err());
        settings.name = "Valid".into();
        settings.icon = "../../resource.png".into();
        assert!(settings.validate().is_err());
        settings.icon = "book".into();
        settings.description = "line 1\nline 2".into();
        assert!(settings.validate().is_ok());
    }
}
