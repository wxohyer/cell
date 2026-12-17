use cell_permission::PrincipalContext;
use cell_semantics::SemanticActionRequest;
use db::{AssetId, AssetKind, ProjectCheckpointId};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectDiagnostic, ProjectDiff, ProjectEntryRef, ProjectHistoryState, ProjectRevision,
};

cell_id::define_id!(pub struct ProjectCommandId("projectcmd"));

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "command")]
pub enum ProjectCommand {
    /// One reversible publication for project information and its main entrypoint.
    UpdateProjectSettings {
        #[serde(deserialize_with = "deserialize_whole_project_settings")]
        settings: db::ProjectSettings,
        expected_manifest: db::BlobId,
    },
    /// Explicitly accept the exact external project.json image into the project authority.
    RefreshProjectSettings {
        expected_manifest: db::BlobId,
    },
    CreateFolder {
        parent: ProjectEntryRef,
        name: String,
    },
    CreateAsset {
        parent: ProjectEntryRef,
        name: String,
        kind: AssetKind,
    },
    RenameEntry {
        target: ProjectEntryRef,
        name: String,
    },
    MoveEntries {
        targets: Vec<ProjectEntryRef>,
        destination: ProjectEntryRef,
    },
    DuplicateAssets {
        assets: Vec<AssetId>,
        destination: ProjectEntryRef,
    },
    DeleteEntries {
        targets: Vec<ProjectEntryRef>,
    },
    /// Restore one exact, complete project trash batch (not a path lookup).
    RestoreResourceBatch {
        batch: ProjectCommandId,
        destination: Option<ProjectEntryRef>,
    },
    /// Irreversible. An explicit batch identity is required.
    PurgeResourceBatch {
        batch: ProjectCommandId,
    },
    RestoreEntries {
        targets: Vec<ProjectEntryRef>,
    },
    /// Requires an opaque sealed graph through prepare_import_graph; ordinary execute rejects it.
    ImportResourceGraph {
        destination: ProjectEntryRef,
    },
    /// Install a resolved resource batch in the v2 author and Saved directories.
    ImportDocumentResources {
        resources: Vec<crate::ProjectDocumentResourceImport>,
    },
    ImportFiles {
        destination: ProjectEntryRef,
        files: Vec<ProjectImportFile>,
    },
    ReplaceAssetContent {
        asset: AssetId,
        role: String,
        bytes: Vec<u8>,
    },
    SetEntrypoint {
        role: String,
        asset: Option<AssetId>,
    },
    ApplySemanticAction {
        asset: AssetId,
        request: SemanticActionRequest,
    },
    /// Atomically create a domain artifact and update its source author document.
    /// The domain owns both candidate bodies; callers never supply raw artifact bytes.
    ExtractDomainArtifact {
        asset: AssetId,
        request: SemanticActionRequest,
        destination: ProjectEntryRef,
        name: String,
        pin_new_reference: bool,
    },
    CommitWorkingCopy {
        asset: AssetId,
        message: String,
    },
    Undo,
    Redo,
    CreateCheckpoint {
        message: String,
    },
    RestoreCheckpoint {
        checkpoint: ProjectCheckpointId,
    },
    /// Atomically commit all dirty author WorkingCopies as one reversible publication.
    /// Memory-first sessions with unpublished edits require their separate edit-cursor API.
    SaveAll,
    /// Publish project settings/main only through the cursor-bound save API.
    /// Ordinary durable execution must not publish an unpublished author root.
    SaveSettings,
    /// Explicit project-wide author discard; requires the exact edit-cursor port.
    /// Successful publication clears author Undo/Redo and starts a fresh edit session.
    DiscardAllSessionEdits,
    ReloadExternalChanges,
    CloseProject,
}

/// This command replaces the whole settings value. Missing `main` is not an
/// instruction to clear it; explicit null is. Keep persisted DB defaults and
/// serialization unchanged, and leave business validation to ProjectSettings.
fn deserialize_whole_project_settings<'de, D>(
    deserializer: D,
) -> Result<db::ProjectSettings, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{Error, MapAccess, Visitor};
    const FIELDS: &[&str] = &[
        "name",
        "author",
        "description",
        "version",
        "icon",
        "raytracing_enabled",
        "main",
    ];
    struct WholeSettings;
    impl<'de> Visitor<'de> for WholeSettings {
        type Value = db::ProjectSettings;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map containing all seven project settings fields")
        }
        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let (mut name, mut author, mut description, mut version, mut icon) =
                (None, None, None, None, None);
            let mut main: Option<Option<AssetId>> = None;
            let mut raytracing_enabled = None;
            macro_rules! field {
                ($value:ident, $key:literal) => {{
                    if $value.is_some() {
                        return Err(A::Error::duplicate_field($key));
                    }
                    $value = Some(map.next_value()?);
                }};
            }
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "name" => field!(name, "name"),
                    "author" => field!(author, "author"),
                    "description" => field!(description, "description"),
                    "version" => field!(version, "version"),
                    "icon" => field!(icon, "icon"),
                    "main" => field!(main, "main"),
                    "raytracing_enabled" => field!(raytracing_enabled, "raytracing_enabled"),
                    _ => return Err(A::Error::unknown_field(&key, FIELDS)),
                }
            }
            Ok(db::ProjectSettings {
                name: name.ok_or_else(|| A::Error::missing_field("name"))?,
                author: author.ok_or_else(|| A::Error::missing_field("author"))?,
                description: description.ok_or_else(|| A::Error::missing_field("description"))?,
                version: version.ok_or_else(|| A::Error::missing_field("version"))?,
                icon: icon.ok_or_else(|| A::Error::missing_field("icon"))?,
                raytracing_enabled: raytracing_enabled
                    .ok_or_else(|| A::Error::missing_field("raytracing_enabled"))?,
                main: main.ok_or_else(|| A::Error::missing_field("main"))?,
            })
        }
    }
    deserializer.deserialize_map(WholeSettings)
}

#[cfg(test)]
mod settings_command_codec_tests {
    use super::*;
    use serde_json::{Value, json};
    fn command(settings: Value) -> Value {
        json!({"command":"update_project_settings", "settings":settings,
            "expected_manifest":db::BlobId::for_bytes(b"original manifest")})
    }
    #[test]
    fn update_project_settings_strict_whole_command_decode_preserves_serialization_and_db_defaults()
    {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let main: AssetId = SequenceIdGenerator::new(991_000).generate();
        for main in [None, Some(main)] {
            let settings = db::ProjectSettings {
                name: "Title".into(),
                author: "Author".into(),
                description: "Description".into(),
                version: "1".into(),
                icon: "book".into(),
                raytracing_enabled: true,
                main,
            };
            let original = ProjectCommand::UpdateProjectSettings {
                settings: settings.clone(),
                expected_manifest: db::BlobId::for_bytes(b"original manifest"),
            };
            let serialized = serde_json::to_string(&original).unwrap();
            assert_eq!(
                serde_json::from_str::<ProjectCommand>(&serialized).unwrap(),
                original
            );
            // Command field customization must not change DB serialization order/values.
            let db_serialized = serde_json::to_string(&settings).unwrap();
            assert!(serialized.contains(&format!("\"settings\":{db_serialized}")));
            assert!(db_serialized.starts_with("{\"name\":\"Title\",\"author\":\"Author\",\"description\":\"Description\",\"version\":\"1\",\"icon\":\"book\",\"raytracing_enabled\":true,\"main\":"));
        }
        let settings = json!({"name":"Title","author":"","description":"","version":"","icon":"cube","raytracing_enabled":false,"main":null});
        for field in [
            "name",
            "author",
            "description",
            "version",
            "icon",
            "raytracing_enabled",
            "main",
        ] {
            let mut missing = settings.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<ProjectCommand>(command(missing)).is_err(),
                "missing {field}"
            );
            // Exercise duplicates from raw JSON, including duplicate explicit null main.
            let mut duplicate = serde_json::to_string(&settings).unwrap();
            duplicate.pop();
            duplicate.push_str(&format!(
                ",\"{field}\":{}}}",
                serde_json::to_string(&settings[field]).unwrap()
            ));
            let raw = format!(
                "{{\"command\":\"update_project_settings\",\"settings\":{duplicate},\"expected_manifest\":\"{}\"}}",
                db::BlobId::for_bytes(b"original manifest")
            );
            assert!(
                serde_json::from_str::<ProjectCommand>(&raw).is_err(),
                "duplicate {field}"
            );
        }
        let mut unknown = settings.clone();
        unknown["unexpected"] = json!(false);
        assert!(serde_json::from_value::<ProjectCommand>(command(unknown)).is_err());
        for nonmap in [
            Value::Null,
            json!([]),
            json!(["Title", "", "", "", "cube", null]),
            json!(true),
            json!(17),
            json!("Title"),
        ] {
            assert!(serde_json::from_value::<ProjectCommand>(command(nonmap)).is_err());
        }
        let mut missing_manifest = command(settings.clone());
        missing_manifest
            .as_object_mut()
            .unwrap()
            .remove("expected_manifest");
        assert!(serde_json::from_value::<ProjectCommand>(missing_manifest).is_err());
        let mut db_missing_main = settings;
        db_missing_main.as_object_mut().unwrap().remove("main");
        assert_eq!(
            serde_json::from_value::<db::ProjectSettings>(db_missing_main)
                .unwrap()
                .main,
            None,
            "persisted DB defaults are intentionally unchanged"
        );
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectImportFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectCommandRequest {
    pub command_id: ProjectCommandId,
    pub expected_revision: ProjectRevision,
    pub principal: PrincipalContext,
    pub label: String,
    pub merge_key: Option<String>,
    pub dry_run: bool,
    pub command: ProjectCommand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCommandStatus {
    /// Original command is settled; query its fact. This is never NotApplied.
    ResultDetailsExpired,
    Validated,
    /// 已安装原 Session 作者状态；不表示 RecoverySynced 或 Saved。
    AcceptedInSession,
    Applied,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectCommandResult {
    pub command_id: ProjectCommandId,
    pub status: ProjectCommandStatus,
    pub revision: ProjectRevision,
    pub diff: ProjectDiff,
    pub history: ProjectHistoryState,
    pub diagnostics: Vec<ProjectDiagnostic>,
}
