use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

struct Workspace(std::path::PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn invoke(path: &Path, args: &[&str], body: Option<Value>) -> (bool, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cell_editor_cli"))
        .args(["--json", "--project"])
        .arg(path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        if let Some(body) = body {
            stdin.write_all(body.to_string().as_bytes()).unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    let envelope: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "invalid CLI reply {error}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(envelope["schema_id"], "cell.automation_cli_reply");
    (output.status.success(), envelope["value"].clone())
}

fn passed(path: &Path, args: &[&str], body: Option<Value>) -> Value {
    let (ok, value) = invoke(path, args, body);
    assert!(ok, "{args:?}: {value}");
    value
}

fn id() -> String {
    format!("projectcmd:{}", uuid::Uuid::new_v4())
}

#[cfg(feature = "all-widgets")]
#[test]
fn terminal_math_formula_widget_survives_save_and_cold_query() {
    let root =
        Workspace(std::env::temp_dir().join(format!("formula-cli-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("Formula.cell");
    let project = passed(&path, &["--name", "Formula", "project", "create"], None);
    let execute = |revision: &Value, command: Value| {
        passed(
            &path,
            &["--write", "command", "execute"],
            Some(json!({"expected_revision":revision, "command_id":id(), "command":command})),
        )
    };
    let created = execute(
        &project["project_revision"],
        json!({
            "command":"create_asset",
            "parent":{"entry":"project", "id":project["project"]},
            "name":"Formula.eui", "kind":{"custom":"ui"}
        }),
    );
    let asset = &created["command"]["diff"]["changes"][0]["entry"]["key"]["id"];
    let query = json!({
        "schema_version":1, "asset":asset,
        "query":{"kinds":[], "include_descendants":true}
    });
    let initial = passed(&path, &["document", "query"], Some(query.clone()));
    let root_widget = initial["snapshot"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["reference"]["kind"] == "ui.widget" && node["label"] == "root")
        .unwrap();
    let added = execute(
        &initial["project_revision"],
        json!({
            "command":"apply_semantic_action", "asset":asset,
            "request":{
                "request_id":format!("semreq:{}",uuid::Uuid::new_v4()),
                "target":root_widget["reference"], "operation":"ui.widget_create",
                "arguments":{
                    "ui.widget_kind":{"kind":"text","value":"MathFormula"},
                    "ui.name":{"kind":"text","value":"Equation"}
                },
                "expected_revision":initial["document_revision"], "dry_run":false
            }
        }),
    );
    assert_eq!(added["project_revision"], added["command"]["revision"]);
    assert_eq!(added["asset"], *asset);
    assert!(
        added["document_revision"].as_u64().unwrap()
            > initial["document_revision"].as_u64().unwrap(),
        "command.execute should return updated document_revision: {added}"
    );
    // Chain a second semantic action directly using returned revisions without rediscovering.
    let second = execute(
        &added["project_revision"],
        json!({
            "command":"apply_semantic_action", "asset":asset,
            "request":{
                "request_id":format!("semreq:{}",uuid::Uuid::new_v4()),
                "target":root_widget["reference"], "operation":"ui.widget_create",
                "arguments":{
                    "ui.widget_kind":{"kind":"text","value":"Typography"},
                    "ui.name":{"kind":"text","value":"Caption"}
                },
                "expected_revision":added["document_revision"], "dry_run":false
            }
        }),
    );
    assert!(
        second["document_revision"].as_u64().unwrap()
            > added["document_revision"].as_u64().unwrap()
    );
    passed(
        &path,
        &["--write", "project", "save"],
        Some(json!({"expected_revision":second["project_revision"], "command_id":id()})),
    );
    let saved = passed(
        &path,
        &["--source", "saved", "document", "query"],
        Some(query),
    );
    let formula = saved["snapshot"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["reference"]["kind"] == "ui.widget" && node["label"] == "Equation")
        .unwrap();
    assert_eq!(
        formula["properties"]["ui.tag"]["value"]["value"],
        "MathFormula"
    );
}

#[test]
fn terminal_document_project_create_author_save_and_cold_open() {
    let root =
        Workspace(std::env::temp_dir().join(format!("document-cli-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("Terminal.cell");
    let created = passed(&path, &["--name", "Terminal", "project", "create"], None);
    assert_eq!(created["project_revision"], 0);
    assert_eq!(created["manifest"]["entrypoints"], json!({}));
    let create_id = id();
    let create = json!({
        "expected_revision": 0,
        "command_id": create_id,
        "command": {
            "command": "create_asset",
            "parent": {"entry":"project", "id":created["project"]},
            "name":"Main.eui",
            "kind":{"custom":"ui"}
        }
    });
    let opened = passed(&path, &["project", "open"], None);
    assert_eq!(opened["project"], created["project"]);
    let accepted = passed(
        &path,
        &["--write", "command", "execute"],
        Some(create.clone()),
    );
    let asset = &accepted["command"]["diff"]["changes"][0]["entry"]["key"]["id"];
    assert!(asset.as_str().is_some(), "{accepted}");
    assert_eq!(accepted["recovery_synced"], 1);
    assert_eq!(accepted["saved_through"], 0);
    let (ok, repeated) = invoke(&path, &["--write", "command", "execute"], Some(create));
    assert!(!ok);
    assert_eq!(repeated["error"]["code"], "result_details_expired");
    let entry = json!({
        "expected_revision": 1,
        "command_id": id(),
        "command": {"command": "set_entrypoint", "role": "main", "asset": asset}
    });
    let accepted = passed(&path, &["--write", "command", "execute"], Some(entry));
    assert_eq!(accepted["recovery_synced"], 2);
    let saved = passed(&path, &["--source", "saved", "asset", "list"], None);
    assert_eq!(saved["assets"], json!([]));
    let author = passed(&path, &["project", "info"], None);
    assert_eq!(&author["manifest"]["entrypoints"]["main"], asset);
    let save = json!({"expected_revision": 2, "command_id": id()});
    let applied = passed(&path, &["--write", "project", "save"], Some(save));
    assert_eq!(applied["saved_through"], 3);
    let selected = passed(&path, &["--source", "saved", "project", "open"], None);
    assert_eq!(&selected["manifest"]["entrypoints"]["main"], asset);
    let asset_id = asset.as_str().unwrap().parse().unwrap();
    let query = serde_json::to_value(cell_project::ProjectDomainQuery::new(asset_id)).unwrap();
    let view = passed(
        &path,
        &["--source", "saved", "document", "query"],
        Some(query),
    );
    assert_eq!(view["project_revision"], 3);
    assert_eq!(view["read_only"], true);

    let lost = json!({
        "expected_revision": 3,
        "command_id": id(),
        "command": {
            "command": "create_asset",
            "parent": {"entry":"project", "id":created["project"]},
            "name":"Second.eui",
            "kind":{"custom":"ui"}
        }
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_cell_editor_cli"))
        .args(["--json", "--project"])
        .arg(&path)
        .args(["--write", "command", "execute"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lost.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("output_failed"));
    let recovered = passed(&path, &["command", "result", "get"], Some(lost));
    assert_eq!(recovered["status"], "synced");
    assert_eq!(recovered["command"]["revision"], 4);
    let ack = passed(
        &path,
        &["--write", "command", "result", "ack"],
        Some(recovered["result_confirmation"].clone()),
    );
    assert_eq!(ack["acknowledgement"], "acknowledged");
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let compact = passed(&path, &["--write", "project", "compact"], None);
        assert!(compact["examined_segments"].as_u64().unwrap() > 0);
    }
    let still_current = passed(&path, &["project", "info"], None);
    assert_eq!(still_current["project_revision"], 4);
    assert_eq!(still_current["saved_through"], 3);
}

#[test]
fn terminal_default_does_not_open_a_packed_bootstrap() {
    let root =
        Workspace(std::env::temp_dir().join(format!("packed-cli-{}.cell", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let project = format!("project:{}", uuid::Uuid::new_v4()).parse().unwrap();
    let bootstrap = serde_json::to_vec(&db::ProjectBootstrap::new(project)).unwrap();
    std::fs::write(root.0.join("project.json"), bootstrap).unwrap();
    let (ok, reply) = invoke(&root.0, &["project", "open"], None);
    assert!(!ok);
    assert_eq!(reply["error"]["code"], "invalid_request");
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cell-packed-project"),
        "{reply}",
    );
}

#[test]
fn terminal_glb_import_reopens_all_resources_without_publishing_other_author_changes() {
    let root =
        Workspace(std::env::temp_dir().join(format!("document-glb-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("Import.cell");
    let created = passed(&path, &["--name", "Import", "project", "create"], None);
    let index = passed(
        &path,
        &["--write", "command", "execute"],
        Some(json!({
            "expected_revision": created["project_revision"],
            "command_id": id(),
            "command": {
                "command": "create_asset",
                "parent": {"entry": "project", "id": created["project"]},
                "name": "Unpublished.eui",
                "kind": {"custom": "ui"},
            }
        })),
    );
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../cell_editor/fixtures/four-stroke-engine.glb");
    let request = json!({
        "source_path": source,
        "expected_revision": index["command"]["revision"],
        "command_id": id(),
        "destination": "Models",
    });
    let bad_source = root.0.join("Invalid.glb");
    std::fs::write(&bad_source, b"invalid GLB").unwrap();
    let mut bad_request = request.clone();
    bad_request["source_path"] = json!(bad_source);
    let (accepted, invalid) = invoke(&path, &["--write", "import3d", "glb"], Some(bad_request));
    assert!(!accepted);
    assert_eq!(invalid["error"]["code"], "invalid_request");
    let imported = passed(
        &path,
        &["--write", "import3d", "glb"],
        Some(request.clone()),
    );
    assert_eq!(imported["command"]["status"], "applied");
    assert_eq!(imported["dirty"], true);
    let assets = imported["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 10);
    let prefab = assets
        .iter()
        .find(|asset| asset["kind"] == "prefab")
        .unwrap();
    assert_eq!(prefab["id"], imported["prefab"]);
    assert!(
        assets
            .iter()
            .any(|asset| asset["kind"] == "animation" && asset["display_name"] == "Cycle_720")
    );
    assert!(assets.iter().any(|asset| asset["kind"] == "model"));
    assert_eq!(
        assets
            .iter()
            .filter(|asset| asset["kind"] == "material")
            .count(),
        6
    );
    assert_eq!(
        assets
            .iter()
            .filter(|asset| asset["path"].as_str().unwrap().ends_with(".cellimport"))
            .count(),
        1
    );
    let saved = passed(&path, &["--source", "saved", "asset", "list"], None);
    let reopened = saved["assets"].as_array().unwrap();
    assert_eq!(assets.len(), reopened.len());
    for asset in assets {
        let current = reopened
            .iter()
            .find(|row| row["id"] == asset["id"])
            .unwrap();
        assert_eq!(current["current_revision"], asset["revision"]);
        assert_eq!(current["path"], asset["path"]);
        assert!(
            current["path"]
                .as_str()
                .unwrap()
                .starts_with("Models/import-")
        );
    }
    let author = passed(&path, &["asset", "list"], None);
    assert_eq!(author["assets"].as_array().unwrap().len(), assets.len() + 1);
    pollster::block_on(async {
        use cell_project::{
            DesktopProjectStoreProvider, ProjectAccessMode, ProjectAuthorDocumentRequest,
            ProjectLocator, ProjectResourceBlobRequest, ProjectStoreProvider,
        };
        let provider = DesktopProjectStoreProvider::new();
        cell_editor_host::session_api::configure_product_provider(&provider).unwrap();
        let session = provider
            .open_document_project(
                ProjectLocator::DesktopPath(path.clone()),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        let project = session.manifest().project_id;
        let expected = session.current_revision().unwrap();
        let model = assets
            .iter()
            .find(|asset| asset["kind"] == "model")
            .unwrap();
        let asset = model["id"].as_str().unwrap().parse().unwrap();
        let revision = model["revision"].as_str().unwrap().parse().unwrap();
        let roles = session
            .document_blob_manifest(project, asset, revision, expected, Default::default())
            .await
            .unwrap();
        let role = roles.iter().find(|role| role.role != "content").unwrap();
        let block = session
            .read_document_blob(
                ProjectResourceBlobRequest {
                    project,
                    asset,
                    revision,
                    role: role.role.clone(),
                    max_bytes: role.len,
                    expected_project_revision: Some(expected),
                },
                Default::default(),
            )
            .await
            .unwrap();
        assert_eq!(block.blob, role.blob);
        assert_eq!(db::BlobId::for_bytes(&block.bytes), role.blob);
        let source = assets
            .iter()
            .find(|asset| asset["kind"]["custom"] == "cell.import_record")
            .unwrap();
        let source = session
            .read_execution_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: source["id"].as_str().unwrap().parse().unwrap(),
                    expected_project_revision: expected,
                    max_bytes: 1 << 20,
                },
                Some(source["revision"].as_str().unwrap().parse().unwrap()),
                Default::default(),
            )
            .await
            .unwrap();
        assert!(source.references.iter().any(|reference| {
            reference.asset == asset && reference.pinned_revision == Some(revision)
        }));
    });
    let (available, original) = invoke(&path, &["command", "result", "get"], Some(request.clone()));
    assert!(!available);
    assert_eq!(original["status"], "result_details_expired");
    assert_eq!(original["result_ticket"], imported["result_ticket"]);
    let (applied, conflict) = invoke(&path, &["--write", "import3d", "glb"], Some(request));
    assert!(!applied);
    assert_eq!(conflict["error"]["code"], "revision_conflict");
}

#[test]
fn terminal_gltf_import_resolves_external_bin_and_reopens_cleanly() {
    let root =
        Workspace(std::env::temp_dir().join(format!("document-gltf-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("GltfImport.cell");
    let created = passed(&path, &["--name", "GltfImport", "project", "create"], None);

    // Minimal valid glTF 2.0 referencing an external .bin buffer in the same directory.
    let mut bin = Vec::new();
    for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    let bin_len = bin.len();
    std::fs::write(root.0.join("triangle.bin"), &bin).unwrap();
    let gltf_path = root.0.join("triangle.gltf");
    let gltf_json = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "name": "TriangleScene", "nodes": [0] }],
        "nodes": [{ "name": "Triangle", "mesh": 0 }],
        "meshes": [{
            "name": "TriangleMesh",
            "primitives": [{ "attributes": { "POSITION": 0 } }]
        }],
        "buffers": [{ "uri": "triangle.bin", "byteLength": bin_len }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin_len }],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": 3,
            "type": "VEC3",
            "min": [0.0, 0.0, 0.0],
            "max": [1.0, 1.0, 0.0]
        }]
    });
    std::fs::write(&gltf_path, serde_json::to_vec(&gltf_json).unwrap()).unwrap();

    let request = json!({
        "source_path": gltf_path,
        "expected_revision": created["project_revision"],
        "command_id": id(),
        "destination": "Models",
    });
    let imported = passed(&path, &["--write", "import3d", "gltf"], Some(request));
    assert_eq!(imported["command"]["status"], "applied");
    let assets = imported["assets"].as_array().unwrap();
    assert!(assets.iter().any(|asset| asset["kind"] == "model"));
    assert!(assets.iter().any(|asset| asset["kind"] == "prefab"));
    assert!(
        assets
            .iter()
            .any(|asset| asset["path"].as_str().unwrap().ends_with(".cellimport"))
    );
    let saved = passed(&path, &["--source", "saved", "asset", "list"], None);
    assert_eq!(saved["assets"].as_array().unwrap().len(), assets.len());
}

#[cfg(unix)]
#[test]
fn terminal_no_body_commands_do_not_hang_on_open_idle_stdin_pipe() {
    use std::io::Read;
    let root =
        Workspace(std::env::temp_dir().join(format!("open-stdin-cli-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir(&root.0).unwrap();
    let path = root.0.join("OpenStdin.cell");

    let mut child = Command::new(env!("CARGO_BIN_EXE_cell_editor_cli"))
        .args(["--json", "--project"])
        .arg(&path)
        .args(["--name", "OpenStdin", "project", "create"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Deliberately hold stdin open without writing or closing it.
    let _held_stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "project create hung while stdin pipe remained open"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    let mut out = Vec::new();
    stdout.read_to_end(&mut out).unwrap();
    assert!(status.success(), "stdout: {}", String::from_utf8_lossy(&out));
    let envelope: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(envelope["value"]["project_revision"], 0);
}
