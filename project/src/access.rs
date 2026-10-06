use serde::{Deserialize, Serialize};

/// Access granted when a project session is opened. Writability still requires
/// the host's live write lease and per-command authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAccessMode {
    ReadOnly,
    Writable,
}
