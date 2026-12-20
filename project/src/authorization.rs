use cell_permission::{CapabilityId, ScopePath};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct AuthorizationRequirement {
    pub capability: CapabilityId,
    pub scope: ScopePath,
}
