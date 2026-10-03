//! Version selects the behavior representation; no untagged body guessing or generated IDs.
use super::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeStruct};
use std::collections::BTreeMap;
struct Present<T> {
    seen: bool,
    value: Option<T>,
}
impl<T> Default for Present<T> {
    fn default() -> Self {
        Self {
            seen: false,
            value: None,
        }
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Present<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            seen: true,
            value: Option::<T>::deserialize(deserializer)?,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredScene {
    schema_version: u32,
    name: String,
    roots: Vec<SceneEntityId>,
    entities: BTreeMap<SceneEntityId, SceneEntity>,
    components: BTreeMap<SceneComponentId, SceneComponent>,
    #[serde(default)]
    main_camera: Option<SceneComponentId>,
    #[serde(default)]
    behavior: Present<SceneEmbeddedBehavior>,
    #[serde(default)]
    attachment: Present<SceneBehaviorAttachment>,
}
impl<'de> Deserialize<'de> for SceneDocument {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredScene::deserialize(deserializer)?;
        if (stored.schema_version < SCENE_REUSE_SCHEMA_VERSION && stored.attachment.seen)
            || (stored.schema_version >= SCENE_REUSE_SCHEMA_VERSION && stored.behavior.seen)
            || (stored.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                && stored.main_camera.is_some())
        {
            return Err(serde::de::Error::custom(
                "Scene field does not match explicit schema version",
            ));
        }
        Ok(Self {
            schema_version: stored.schema_version,
            name: stored.name,
            roots: stored.roots,
            entities: stored.entities,
            components: stored.components,
            main_camera: stored.main_camera,
            behavior: stored.behavior.value,
            attachment: stored.attachment.value,
        })
    }
}
impl Serialize for SceneDocument {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if (self.schema_version < SCENE_REUSE_SCHEMA_VERSION && self.attachment.is_some())
            || (self.schema_version >= SCENE_REUSE_SCHEMA_VERSION && self.behavior.is_some())
            || (self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                && self.main_camera.is_some())
        {
            return Err(serde::ser::Error::custom(
                "Scene field representation does not match explicit schema version",
            ));
        }
        let mut output = serializer.serialize_struct(
            "SceneDocument",
            5 + usize::from(self.behavior.is_some() || self.attachment.is_some())
                + usize::from(self.main_camera.is_some()),
        )?;
        output.serialize_field("schema_version", &self.schema_version)?;
        output.serialize_field("name", &self.name)?;
        output.serialize_field("roots", &self.roots)?;
        output.serialize_field("entities", &self.entities)?;
        output.serialize_field("components", &self.components)?;
        if let Some(main_camera) = self.main_camera {
            output.serialize_field("main_camera", &main_camera)?;
        }
        if let Some(behavior) = &self.behavior {
            output.serialize_field("behavior", behavior)?;
        }
        if let Some(attachment) = &self.attachment {
            output.serialize_field("attachment", attachment)?;
        }
        output.end()
    }
}
