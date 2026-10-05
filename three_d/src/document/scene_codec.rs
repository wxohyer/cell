//! The sole current Scene format. Header identity is mandatory even when the body is empty.
use super::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeStruct};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredScene {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    name: String,
    roots: Vec<SceneEntityId>,
    entities: BTreeMap<SceneEntityId, SceneEntity>,
    components: BTreeMap<SceneComponentId, SceneComponent>,
    #[serde(default)]
    main_camera: Option<SceneComponentId>,
    #[serde(default)]
    main_audio_listener: Option<SceneComponentId>,
    #[serde(default)]
    attachment: Option<SceneBehaviorAttachment>,
}
impl<'de> Deserialize<'de> for SceneDocument {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredScene::deserialize(deserializer)?;
        if stored.format_generation != crate::FORMAT_GENERATION
            || stored.schema_id != "cell.scene"
            || stored.schema_version != SCENE_DOCUMENT_SCHEMA_VERSION
        {
            return Err(serde::de::Error::custom(
                "unsupported Scene format identity",
            ));
        }
        Ok(Self {
            format_generation: stored.format_generation,
            schema_id: stored.schema_id,
            schema_version: stored.schema_version,
            name: stored.name,
            roots: stored.roots,
            entities: stored.entities,
            components: stored.components,
            main_camera: stored.main_camera,
            main_audio_listener: stored.main_audio_listener,
            attachment: stored.attachment,
        })
    }
}
impl Serialize for SceneDocument {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.format_generation != crate::FORMAT_GENERATION
            || self.schema_id != "cell.scene"
            || self.schema_version != SCENE_DOCUMENT_SCHEMA_VERSION
        {
            return Err(serde::ser::Error::custom(
                "unsupported Scene format identity",
            ));
        }
        let mut output = serializer.serialize_struct(
            "SceneDocument",
            7 + usize::from(self.attachment.is_some())
                + usize::from(self.main_camera.is_some())
                + usize::from(self.main_audio_listener.is_some()),
        )?;
        output.serialize_field("format_generation", &self.format_generation)?;
        output.serialize_field("schema_id", &self.schema_id)?;
        output.serialize_field("schema_version", &self.schema_version)?;
        output.serialize_field("name", &self.name)?;
        output.serialize_field("roots", &self.roots)?;
        output.serialize_field("entities", &self.entities)?;
        output.serialize_field("components", &self.components)?;
        if let Some(main_camera) = self.main_camera {
            output.serialize_field("main_camera", &main_camera)?;
        }
        if let Some(listener) = self.main_audio_listener {
            output.serialize_field("main_audio_listener", &listener)?;
        }
        if let Some(attachment) = &self.attachment {
            output.serialize_field("attachment", attachment)?;
        }
        output.end()
    }
}
