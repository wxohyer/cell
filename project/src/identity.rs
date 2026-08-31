use db::{AssetId, AssetPath, ProjectId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "entry")]
pub enum ProjectEntryRef {
    Project { id: ProjectId },
    Folder { path: AssetPath },
    Asset { id: AssetId },
}
