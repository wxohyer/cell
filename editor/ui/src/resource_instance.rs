//! Persistent UI composition contracts. Resource bodies remain in their own assets.
use crate::layout_document::{ChildLink, StoredSlot};
use crate::{UiInstanceId, UiNodeId, UiPublicSlotId};
use blueprint_definition::{AuthorValue, ExportId, PublicInterfaceSignature};
use cell_project::ProjectDomainAssetReference;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RESOURCE_DOCUMENT_SCHEMA_VERSION: u32 = 5;
pub const RESOURCE_INSTANCE_TAG: &str = "ResourceInstance";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiResourceInstance {
    pub instance: UiInstanceId,
    pub resource: ProjectDomainAssetReference,
    #[serde(default, deserialize_with = "unique_map")]
    pub properties: BTreeMap<ExportId, UiConstructorProperty>,
}
/// Caller ABI cache checked against the trusted source at publication and preparation.
/// It is never a substitute definition body or authority for the resource's interface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiConstructorProperty {
    pub signature: PublicInterfaceSignature,
    pub value: AuthorValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiSlotLayout {
    Anchor,
    Overlay,
    Linear,
    Grid,
    Wrap,
    Dock,
    Content,
}
impl UiSlotLayout {
    pub fn accepts(self, slot: StoredSlot) -> bool {
        matches!(
            (self, slot),
            (Self::Anchor, StoredSlot::Anchor { .. })
                | (Self::Overlay, StoredSlot::Overlay { .. })
                | (Self::Linear, StoredSlot::Linear { .. })
                | (Self::Grid, StoredSlot::Grid { .. })
                | (Self::Wrap, StoredSlot::Wrap { .. })
                | (Self::Dock, StoredSlot::Dock { .. })
                | (Self::Content, StoredSlot::Content {})
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiSlotCardinality {
    Single,
    Multiple,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPublicSlot {
    pub id: UiPublicSlotId,
    pub name: String,
    pub target: UiNodeId,
    pub layout: UiSlotLayout,
    pub cardinality: UiSlotCardinality,
}

/// A lowering plan, not an expanded author tree. `contents` are caller-owned edges.
#[derive(Clone, Debug, PartialEq)]
pub struct UiResourceMountPlan {
    pub node: UiNodeId,
    pub instance: UiInstanceId,
    pub resource: ProjectDomainAssetReference,
    pub properties: BTreeMap<ExportId, UiConstructorProperty>,
    pub contents: Vec<ChildLink>,
}

pub(crate) fn unique_map<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    struct Unique<K, V>(std::marker::PhantomData<(K, V)>);
    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<K, V> {
        type Value = BTreeMap<K, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unique keyed declarations")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if out.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate persistent key"));
                }
            }
            Ok(out)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}
