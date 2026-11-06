//! Initial format Bootstrap rejection without input normalization or writer side effects.
#![cfg(not(target_arch = "wasm32"))]
use cell_project::*;
use std::{collections::BTreeMap, path::Path};

fn inventory(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}

async fn create(root: &Path) -> db::ProjectId {
    let provider = DesktopProjectStoreProvider::with_user_state_root(
        root.parent().unwrap().join("user-state"),
    );
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Reset baseline QA".into(),
            locator: Some(ProjectLocator::DesktopPath(root.into())),
        }))
        .await
        .into_session()
        .expect("formal Reference project creation");
    assert_eq!(session.manifest().format_version, 1);
    session.manifest().project_id
}

#[test]
fn bootstrap_rejects_unknown_versions_and_removed_fields_without_normalizing_input() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Unknown.cell");
        create(&root).await;
        let file = root.join("project.json");
        let original = std::fs::read(&file).unwrap();
        let source: serde_json::Value = serde_json::from_slice(&original).unwrap();
        for case in 0..8 {
            let mut changed = source.clone();
            match case {
                0..=4 => changed["version"] = [0, 2, 3, 4, 8][case].into(),
                5 => changed["required_capabilities"] = serde_json::json!([]),
                6 => {
                    changed["required_capabilities"] =
                        serde_json::json!(["cell.project.ui-author-delta.v1"])
                }
                _ => changed["version"] = serde_json::json!("1.0"),
            }
            std::fs::write(&file, serde_json::to_vec(&changed).unwrap()).unwrap();
            let damaged = inventory(&root);
            for access in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
                assert!(
                    DesktopProjectSession::open(&root, access).await.is_err(),
                    "case {case}, access {access:?}"
                );
                assert_eq!(
                    inventory(&root),
                    damaged,
                    "reader rejection must not mutate source bytes or create a writer lock"
                );
            }
            assert_eq!(inventory(&root), damaged);
        }
        std::fs::write(file, original).unwrap();
        DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
    });
}
