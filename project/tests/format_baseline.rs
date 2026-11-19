//! Formal Reference format checks; no legacy session writer or private author injection.
#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use std::{collections::BTreeMap, path::Path};

fn inventory(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut result = BTreeMap::new();
    visit(root, root, &mut result);
    result
}

async fn create(root: &Path, with_edit: bool) {
    let provider = DesktopProjectStoreProvider::with_user_state_root(
        root.parent().unwrap().join("user-state"),
    );
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Reference format baseline".into(),
            locator: Some(ProjectLocator::DesktopPath(root.into())),
        }))
        .await
        .into_session()
        .expect("formal Native Reference project create");
    if with_edit {
        let result = session
            .accept_session_edit(
                SystemIdGenerator.generate(),
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    name: "Accepted folder".into(),
                },
                "Persist current WAL fixture".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            session.flush_session_recovery().await.unwrap(),
            session.edit_cursor().unwrap().seq
        );
    }
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}
fn update_head(root: &Path, apply: impl FnOnce(&mut serde_json::Value)) {
    let path = root.join(".cell/HEAD.json");
    let mut value = json(&path);
    apply(&mut value);
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
fn object_path(root: &Path, reference: &serde_json::Value) -> std::path::PathBuf {
    let digest: db::BlobId = serde_json::from_value(reference["digest"].clone()).unwrap();
    let hex = digest.hex();
    root.join(".cell/objects").join(&hex[..2]).join(hex)
}
fn replace_referenced_bytes(root: &Path, field: &str, mutate: impl FnOnce(Vec<u8>) -> Vec<u8>) {
    let mut head = json(&root.join(".cell/HEAD.json"));
    let reference = &mut head["root_view"][field];
    let bytes = mutate(std::fs::read(object_path(root, reference)).unwrap());
    let digest = db::BlobId::for_bytes(&bytes);
    let hex = digest.hex();
    let path = root.join(".cell/objects").join(&hex[..2]).join(&hex);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, &bytes).unwrap();
    reference["digest"] = serde_json::to_value(digest).unwrap();
    reference["length"] = (bytes.len() as u64).into();
    std::fs::write(
        root.join(".cell/HEAD.json"),
        serde_json::to_vec(&head).unwrap(),
    )
    .unwrap();
}
async fn assert_refused_without_writes(root: &Path, label: &str) {
    let before = inventory(root);
    for access in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
        assert!(
            DesktopProjectSession::open(root, access).await.is_err(),
            "{label}: {access:?}"
        );
        assert_eq!(
            inventory(root),
            before,
            "{label}: preserve all source material during {access:?} refusal"
        );
        assert!(
            !root.join(".cell/session.lock").exists(),
            "{label}: no writer lease"
        );
    }
}

#[test]
fn formal_project_has_only_current_reference_headers_and_reopens_without_writes() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Current.cell");
        create(&root, false).await;
        let bootstrap = json(&root.join("project.json"));
        let head = json(&root.join(".cell/HEAD.json"));
        assert_eq!(bootstrap["format"], "cell-project-refs");
        assert_eq!(bootstrap["version"], 1);
        assert_eq!(head["format"], "cell-project-refs");
        assert_eq!(head["version"], 2);
        assert_eq!(head["reader_protocol"], "object_collection_v1");
        assert_eq!(head["phase"], "ready");
        assert_eq!(head["project"], bootstrap["project"]);
        assert!(head["storage_generation"].as_u64().unwrap() > 0);
        assert!(head["pending_plan"].is_null());
        let before = inventory(&root);
        let mut typed_objects = 0;
        for (name, bytes) in &before {
            if !name.starts_with(".cell/objects/") {
                continue;
            }
            assert_eq!(
                name.rsplit('/').next().unwrap(),
                db::BlobId::for_bytes(bytes).hex()
            );
            let envelope: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(envelope["version"], 1, "{name}");
            assert!(envelope["role"].is_string(), "{name}");
            assert_eq!(envelope["project"], bootstrap["project"], "{name}");
            assert!(envelope.get("payload").is_some(), "{name}");
            typed_objects += 1;
        }
        assert!(
            typed_objects > 0,
            "formal creation must publish current typed CAS objects"
        );
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(session.manifest().format_version, 1);
        drop(session);
        assert_eq!(inventory(&root), before);
        assert!(!root.join(".cell/migration").exists());
        assert!(!root.join(".cell/session/resource-state.json").exists());
    });
}

#[test]
fn mixed_head_reference_and_rehashed_object_headers_fail_without_a_lease_or_rewrite() {
    pollster::block_on(async {
        for case in 0..9 {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("Rejected.cell");
            create(&root, false).await;
            match case {
                0 => update_head(&root, |v| {
                    v.as_object_mut().unwrap().remove("version");
                }),
                1 => update_head(&root, |v| v["version"] = 4.into()),
                2 => update_head(&root, |v| {
                    v["root_view"]["checkpoint"]["version"] = 4.into()
                }),
                3 => update_head(&root, |v| {
                    v["root_view"]["checkpoint"]["role"] = "published_commit".into()
                }),
                4 => update_head(&root, |v| {
                    v["root_view"]["checkpoint"]
                        .as_object_mut()
                        .unwrap()
                        .remove("version");
                }),
                5..=8 => replace_referenced_bytes(&root, "checkpoint", |raw| {
                    let mut envelope: serde_json::Value = serde_json::from_slice(&raw).unwrap();
                    match case {
                        5 => envelope["version"] = 4.into(),
                        6 => envelope["role"] = "published_commit".into(),
                        7 => {
                            envelope.as_object_mut().unwrap().remove("version");
                        }
                        _ => {
                            envelope["unexpected_header"] = true.into();
                        }
                    }
                    serde_json::to_vec(&envelope).unwrap()
                }),
                _ => unreachable!(),
            }
            assert_refused_without_writes(&root, &format!("case {case}")).await;
        }
    });
}

#[test]
fn current_reference_wal_refuses_previous_binary_magic_and_old_envelope_version() {
    pollster::block_on(async {
        for case in 0..2 {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("Wal.cell");
            create(&root, true).await;
            let head = json(&root.join(".cell/HEAD.json"));
            assert!(
                !head["root_view"]["wal_tip"].is_null(),
                "accepted edit must publish a real current WAL reference"
            );
            replace_referenced_bytes(&root, "wal_tip", |raw| {
                if case == 0 {
                    return b"CELLWAL2previous binary frame".to_vec();
                }
                let mut envelope: serde_json::Value = serde_json::from_slice(&raw).unwrap();
                assert_eq!(envelope["role"], "wal_frame");
                assert_eq!(envelope["version"], 1);
                envelope["version"] = 4.into();
                serde_json::to_vec(&envelope).unwrap()
            });
            assert_refused_without_writes(&root, &format!("WAL case {case}")).await;
        }
    });
}
