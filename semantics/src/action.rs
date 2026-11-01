use std::collections::BTreeMap;

use cell_id::CellId;
use serde::{Deserialize, Serialize};

use crate::{
    SemanticName, SemanticNode, SemanticRef, SemanticRelation, SemanticValue, SemanticValueSchema,
};

cell_id::define_id!(pub struct SemanticRequestId("semreq"));

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRisk {
    #[default]
    ReadOnly,
    Reversible,
    Destructive,
    External,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticParameter {
    pub name: SemanticName,
    pub label: String,
    pub description: Option<String>,
    pub schema: SemanticValueSchema,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionDescriptor {
    pub operation: SemanticName,
    pub label: String,
    pub description: Option<String>,
    pub parameters: Vec<SemanticParameter>,
    pub permission: Option<SemanticName>,
    pub risk: ActionRisk,
    pub reversible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionRequest {
    pub request_id: SemanticRequestId,
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
    pub expected_revision: Option<u64>,
    pub dry_run: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStatus {
    Validated,
    Applied,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionResult {
    pub request_id: SemanticRequestId,
    pub status: ActionStatus,
    pub revision: Option<u64>,
    pub diff: SemanticDiff,
    pub diagnostics: Vec<SemanticDiagnostic>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemanticDiff {
    pub changes: Vec<SemanticChange>,
}

impl Serialize for SemanticDiff {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut wire = serializer.serialize_struct("SemanticDiff", 3)?;
        wire.serialize_field("schema_id", crate::SEMANTIC_DIFF_SCHEMA_ID)?;
        wire.serialize_field("schema_version", &crate::SEMANTIC_DIFF_SCHEMA_VERSION)?;
        wire.serialize_field("changes", &self.changes)?;
        wire.end()
    }
}

impl<'de> Deserialize<'de> for SemanticDiff {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            SchemaId,
            SchemaVersion,
            Changes,
        }
        struct DiffVisitor;
        impl<'de> Visitor<'de> for DiffVisitor {
            type Value = SemanticDiff;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a current Cell semantic diff object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut schema_id = None;
                let mut schema_version = None;
                let mut changes = None;
                while let Some(field) = map.next_key()? {
                    match field {
                        Field::SchemaId => {
                            if schema_id.is_some() {
                                return Err(M::Error::duplicate_field("schema_id"));
                            }
                            let value: String = map.next_value()?;
                            if value != crate::SEMANTIC_DIFF_SCHEMA_ID {
                                return Err(M::Error::custom(
                                    "unsupported Cell semantic diff identity",
                                ));
                            }
                            schema_id = Some(());
                        }
                        Field::SchemaVersion => {
                            if schema_version.is_some() {
                                return Err(M::Error::duplicate_field("schema_version"));
                            }
                            let value: u32 = map.next_value()?;
                            if value != crate::SEMANTIC_DIFF_SCHEMA_VERSION {
                                return Err(M::Error::custom(
                                    "unsupported Cell semantic diff version",
                                ));
                            }
                            schema_version = Some(());
                        }
                        Field::Changes => {
                            if changes.is_some() {
                                return Err(M::Error::duplicate_field("changes"));
                            }
                            changes = Some(map.next_value()?);
                        }
                    }
                }
                schema_id.ok_or_else(|| M::Error::missing_field("schema_id"))?;
                schema_version.ok_or_else(|| M::Error::missing_field("schema_version"))?;
                Ok(SemanticDiff {
                    changes: changes.ok_or_else(|| M::Error::missing_field("changes"))?,
                })
            }
        }
        deserializer.deserialize_map(DiffVisitor)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticChange {
    /// Replaces the complete node row without changing identity.
    NodeUpdated {
        before: Box<SemanticNode>,
        after: Box<SemanticNode>,
    },
    /// Changes only an existing node's enabled state; every other field is preserved.
    /// Consumers must match the complete target identity and the old bool first.
    NodeEnabledChanged {
        target: SemanticRef,
        before: bool,
        after: bool,
    },
    NodeAdded {
        node: Box<SemanticNode>,
    },
    NodeRemoved {
        target: SemanticRef,
    },
    PropertyChanged {
        target: SemanticRef,
        property: SemanticName,
        before: Option<SemanticValue>,
        after: Option<SemanticValue>,
    },
    RelationAdded {
        relation: SemanticRelation,
    },
    RelationRemoved {
        relation: SemanticRelation,
    },
}

// One strict current wire shape is shared by owned decoding and borrowed encoding.
// Encoding does not clone complete rows, property values, or relation collections.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change", deny_unknown_fields)]
enum ChangeWire<N, R, P, V, L, E> {
    NodeUpdated {
        before: N,
        after: N,
    },
    NodeEnabledChanged {
        target: E,
        before: bool,
        after: bool,
    },
    NodeAdded {
        node: N,
    },
    NodeRemoved {
        target: R,
    },
    PropertyChanged {
        target: R,
        property: P,
        before: Option<V>,
        after: Option<V>,
    },
    RelationAdded {
        relation: L,
    },
    RelationRemoved {
        relation: L,
    },
}
// Serde's internally tagged enum visitor also accepts sequence encodings.
// Current protocol objects must enter through a map even when decoding from JSON.
fn deserialize_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for ObjectVisitor<T> {
        type Value = T;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a current protocol object")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
}

// This new delta owns a strict reference codec without changing legacy nested
// reference readers. Fields move directly into SemanticRef: no Value or clone.
struct StrictEnabledRef(SemanticRef);
impl<'de> Deserialize<'de> for StrictEnabledRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            kind: SemanticName,
            #[serde(deserialize_with = "deserialize_object")]
            identity: Identity,
        }
        #[derive(Deserialize)]
        #[serde(tag = "identity", rename_all = "snake_case", deny_unknown_fields)]
        enum Identity {
            Persistent {
                id: CellId,
            },
            Runtime {
                session: crate::SemanticSessionId,
                local: String,
            },
            DocumentPath {
                document: CellId,
                path: crate::SemanticPath,
            },
        }
        struct RefVisitor;
        impl<'de> serde::de::Visitor<'de> for RefVisitor {
            type Value = StrictEnabledRef;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a complete semantic reference object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                let Fields { kind, identity } =
                    Fields::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                let identity = match identity {
                    Identity::Persistent { id } => crate::SemanticIdentity::Persistent { id },
                    Identity::Runtime { session, local } => {
                        crate::SemanticIdentity::Runtime { session, local }
                    }
                    Identity::DocumentPath { document, path } => {
                        crate::SemanticIdentity::DocumentPath { document, path }
                    }
                };
                Ok(StrictEnabledRef(SemanticRef { kind, identity }))
            }
        }
        deserializer.deserialize_map(RefVisitor)
    }
}

impl Serialize for SemanticChange {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire: ChangeWire<
            &SemanticNode,
            &SemanticRef,
            &SemanticName,
            &SemanticValue,
            &SemanticRelation,
            &SemanticRef,
        > = match self {
            Self::NodeUpdated { before, after } => ChangeWire::NodeUpdated { before, after },
            Self::NodeEnabledChanged {
                target,
                before,
                after,
            } => {
                if before == after {
                    return Err(serde::ser::Error::custom(
                        "enabled delta must change its value",
                    ));
                }
                ChangeWire::NodeEnabledChanged {
                    target,
                    before: *before,
                    after: *after,
                }
            }
            Self::NodeAdded { node } => ChangeWire::NodeAdded { node },
            Self::NodeRemoved { target } => ChangeWire::NodeRemoved { target },
            Self::PropertyChanged {
                target,
                property,
                before,
                after,
            } => ChangeWire::PropertyChanged {
                target,
                property,
                before: before.as_ref(),
                after: after.as_ref(),
            },
            Self::RelationAdded { relation } => ChangeWire::RelationAdded { relation },
            Self::RelationRemoved { relation } => ChangeWire::RelationRemoved { relation },
        };
        wire.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for SemanticChange {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire: ChangeWire<
            Box<SemanticNode>,
            SemanticRef,
            SemanticName,
            SemanticValue,
            SemanticRelation,
            StrictEnabledRef,
        > = deserialize_object(deserializer)?;
        Ok(match wire {
            ChangeWire::NodeUpdated { before, after } => Self::NodeUpdated { before, after },
            ChangeWire::NodeEnabledChanged {
                target,
                before,
                after,
            } => {
                if before == after {
                    return Err(serde::de::Error::custom(
                        "enabled delta must change its value",
                    ));
                }
                Self::NodeEnabledChanged {
                    target: target.0,
                    before,
                    after,
                }
            }
            ChangeWire::NodeAdded { node } => Self::NodeAdded { node },
            ChangeWire::NodeRemoved { target } => Self::NodeRemoved { target },
            ChangeWire::PropertyChanged {
                target,
                property,
                before,
                after,
            } => Self::PropertyChanged {
                target,
                property,
                before,
                after,
            },
            ChangeWire::RelationAdded { relation } => Self::RelationAdded { relation },
            ChangeWire::RelationRemoved { relation } => Self::RelationRemoved { relation },
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticDiagnostic {
    pub code: SemanticName,
    pub severity: SemanticSeverity,
    pub message: String,
    pub related: Vec<SemanticRef>,
    pub suggested_actions: Vec<SemanticActionDescriptor>,
    pub trace_id: Option<CellId>,
}
