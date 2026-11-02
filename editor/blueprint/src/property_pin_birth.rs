//! Confirmed Program property-Pin birth data. This is deterministic input, not
//! permission to publish an author root or restore an arbitrary identity.
use crate::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator};
use cell_project::{
    ProjectCommandError, ProjectCommandId, ProjectDomainPrepareContext, ProjectEditCursor,
    ProjectEditSessionId, ProjectErrorCode,
};
use cell_semantics::SemanticActionRequest;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{fmt, marker::PhantomData};
fn invalid(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

/// Force new protocol records to be JSON objects, not serde's struct sequence
/// shorthand. The owning DTO still rejects unknown/duplicate/missing fields.
pub(crate) fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    decoder: D,
) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("strict object")
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    decoder.deserialize_map(Object(PhantomData))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PropertyPinBirth {
    pub(crate) command_id: ProjectCommandId,
    pub(crate) source_cursor: ProjectEditCursor,
}
impl<'de> Deserialize<'de> for PropertyPinBirth {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            command_id: ProjectCommandId,
            #[serde(deserialize_with = "cursor")]
            source_cursor: ProjectEditCursor,
        }
        fn cursor<'de, D: Deserializer<'de>>(decoder: D) -> Result<ProjectEditCursor, D::Error> {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Cursor {
                session: ProjectEditSessionId,
                seq: u64,
            }
            let cursor: Cursor = object(decoder)?;
            Ok(ProjectEditCursor {
                session: cursor.session,
                seq: cursor.seq,
            })
        }
        let fields: Fields = object(decoder)?;
        Ok(Self {
            command_id: fields.command_id,
            source_cursor: fields.source_cursor,
        })
    }
}
impl PropertyPinBirth {
    pub(crate) fn from_context(
        asset: db::AssetId,
        context: &ProjectDomainPrepareContext,
    ) -> Result<Self, ProjectCommandError> {
        if context.asset() != asset {
            return Err(invalid("property Pin context asset differs"));
        }
        Ok(Self {
            command_id: context.command_id(),
            source_cursor: context.source_cursor(),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PinIdentitySource<'a> {
    /// Existing pure/Draft/non-Program candidate contract. The formal Program
    /// producer never selects this source, even when it has no Context.
    Unconfirmed,
    ProgramConfirmed(Option<&'a PropertyPinBirth>),
}
pub(crate) enum PreviousPins {
    Unconfirmed(Vec<BlueprintPinId>),
    Program(std::collections::BTreeSet<BlueprintPinId>),
}
impl PreviousPins {
    pub(crate) fn contains(&self, pin: &BlueprintPinId) -> bool {
        match self {
            Self::Unconfirmed(pins) => pins.contains(pin),
            Self::Program(pins) => pins.contains(pin),
        }
    }
}
impl PinIdentitySource<'_> {
    pub(crate) fn defers_revision(self, request: &SemanticActionRequest) -> bool {
        matches!(self, Self::ProgramConfirmed(_))
            && matches!(
                request.operation.as_str(),
                "blueprint.property_set" | "blueprint.library_error_mode"
            )
    }
    pub(crate) fn previous_pins(self, pins: &[BlueprintPinId]) -> PreviousPins {
        match self {
            Self::Unconfirmed => PreviousPins::Unconfirmed(pins.to_vec()),
            Self::ProgramConfirmed(_) => PreviousPins::Program(pins.iter().copied().collect()),
        }
    }
    pub(crate) fn fresh_pin(
        self,
        request: &SemanticActionRequest,
        final_slot: usize,
    ) -> Result<BlueprintPinId, ProjectCommandError> {
        match self {
            Self::Unconfirmed => Ok(NamespacedIdGenerator::new(*request.request_id.as_raw())
                .derive(format!(
                    "blueprint/property-pin/v1/{}/{:?}/{final_slot}",
                    serde_json::to_string(&request.target).expect("typed node target"),
                    request.expected_revision
                ))),
            Self::ProgramConfirmed(birth) => {
                let birth = birth.ok_or_else(|| {
                    invalid("new Program property Pin requires original Project command context")
                })?;
                let (owner, GraphTarget::Definition { definition, graph }, node) =
                    parse_node_target(&request.target)
                        .ok_or_else(|| invalid("new property Pin requires complete node target"))?;
                let revision = request
                    .expected_revision
                    .ok_or_else(|| invalid("new property Pin requires author revision"))?;
                Ok(NamespacedIdGenerator::new(*birth.command_id.as_raw()).derive(format!(
                    "blueprint/property-pin/v2/{owner}/{definition}/{graph}/{node}/{}/{revision}/{}/{}/{final_slot}",
                    request.request_id, birth.source_cursor.session, birth.source_cursor.seq)))
            }
        }
    }
}

#[cfg(test)]
#[path = "property_pin_birth_tests.rs"]
mod tests;
