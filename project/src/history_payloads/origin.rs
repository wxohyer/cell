use super::*;
use crate::ProjectCommandId;
use crate::history_objects::{EffectRef, OwnerIdentity, PublicationContextRef};
use db::ChangeSetId;
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryWithOriginV1 {
    pub header: PayloadHeaderV1,
    pub change_set_id: ChangeSetId,
    pub origin: CommandOriginV1,
    pub effect: EffectRef,
    pub publication_context: PublicationContextRef,
    pub affected_owners: Vec<OwnerIdentity>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommandOriginV1 {
    KnownCommand { command_id: ProjectCommandId },
    LegacyUnproven { evidence: LegacyEntryEvidenceV1 },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyContainerKindV1 {
    RecoverySegmentV1,
    RetainedAuthorV1,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyStackV1 {
    Undo,
    Redo,
}
/// Weak evidence only. A decoder does not load, pin, authenticate or bill this
/// old container as part of the new strong node/entry closure. Legacy conversion
/// must separately verify original bytes and exact record association.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyEntryEvidenceV1 {
    pub project: ProjectId,
    pub container_kind: LegacyContainerKindV1,
    pub container_blob: BlobId,
    pub container_logical_length: u64,
    pub location: LegacyEntryLocationV1,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LegacyEntryLocationV1 {
    RecoverySeed {
        frame_sequence: u64,
        stack: LegacyStackV1,
        index: u64,
    },
    RetainedStack {
        stack: LegacyStackV1,
        index: u64,
    },
}
impl LegacyEntryEvidenceV1 {
    fn validate(&self, project: ProjectId) -> Result<(), PayloadError> {
        require(self.project == project, "legacy evidence project")?;
        require(
            self.container_logical_length > 0
                && self.container_logical_length <= MAX_LEGACY_CONTAINER_LENGTH,
            "legacy container declaration length",
        )?;
        let index = match (&self.container_kind, &self.location) {
            (
                LegacyContainerKindV1::RecoverySegmentV1,
                LegacyEntryLocationV1::RecoverySeed { index, .. },
            )
            | (
                LegacyContainerKindV1::RetainedAuthorV1,
                LegacyEntryLocationV1::RetainedStack { index, .. },
            ) => *index,
            _ => return Err(PayloadError::Invalid("legacy container/location mismatch")),
        };
        require(index < MAX_ACTIVE_ENTRIES, "legacy stack index declaration")
    }
}
impl sealed::Sealed for EntryWithOriginV1 {}
impl PayloadObjectV1 for EntryWithOriginV1 {
    const ROLE: PayloadRoleV1 = PayloadRoleV1::EntryWithOrigin;
    fn header(&self) -> &PayloadHeaderV1 {
        &self.header
    }
    fn validate_local(&self, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError> {
        limits.validate()?;
        self.header.validate(Self::ROLE)?;
        let project = self.header.project;
        self.effect
            .validate(project)
            .map_err(|_| PayloadError::Invalid("existing effect declaration"))?;
        self.publication_context
            .validate(project)
            .map_err(|_| PayloadError::Invalid("existing publication context declaration"))?;
        if let CommandOriginV1::LegacyUnproven { evidence } = &self.origin {
            evidence.validate(project)?;
        }
        fanout(self.affected_owners.len(), limits)?;
        let mut seen = HashSet::new();
        for owner in &self.affected_owners {
            require(owner.project == project, "affected owner project")?;
            require(
                seen.insert((owner.project, owner.asset)),
                "duplicate affected owner",
            )?;
        }
        Ok(())
    }
}
