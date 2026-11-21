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
