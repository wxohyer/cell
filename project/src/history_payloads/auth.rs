use super::*;
use cell_permission::{CapabilityId, ScopePath};

/// This typed Ord deliberately matches AuthorizationRequirement: capability
/// exact string, then ScopePath segment VECTOR, never its rendered slash text.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementV1 {
    pub capability: CapabilityId,
    pub scope: ScopePath,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorizationRequirementsPayloadV1 {
    pub header: PayloadHeaderV1,
    pub forward: Vec<RequirementV1>,
    pub reverse: Vec<RequirementV1>,
}
impl sealed::Sealed for AuthorizationRequirementsPayloadV1 {}
impl PayloadObjectV1 for AuthorizationRequirementsPayloadV1 {
    const ROLE: PayloadRoleV1 = PayloadRoleV1::AuthorizationRequirements;
    fn header(&self) -> &PayloadHeaderV1 {
        &self.header
    }
    fn validate_local(&self, limits: PayloadCodecLimitsV1) -> Result<(), PayloadError> {
        limits.validate()?;
        self.header.validate(Self::ROLE)?;
        for rows in [&self.forward, &self.reverse] {
            fanout(rows.len(), limits)?;
            for row in rows {
                if row.capability.as_str().len() > limits.string_bytes {
                    return Err(PayloadError::Budget("capability scalar"));
                }
                let mut length = 0usize;
                for (index, segment) in row.scope.segments().enumerate() {
                    length = length
                        .checked_add(segment.len())
                        .and_then(|value| value.checked_add(usize::from(index > 0)))
                        .ok_or(PayloadError::Overflow)?;
                    if length > limits.string_bytes {
                        return Err(PayloadError::Budget("scope scalar"));
                    }
                }
            }
            require(
                rows.windows(2).all(|pair| pair[0] < pair[1]),
                "requirements must be typed-sorted unique",
            )?;
        }
        Ok(())
    }
}
