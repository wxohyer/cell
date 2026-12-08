//! CLI 消费者合同。Fake 只记录路由，不证明真实文件恢复或 GUI 验收。
use cell_editor_host::automation::{BridgeError, Instance, Reply, protocol::HostKind};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::ffi::OsString;

const TARGET: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/host/Original.cell";
fn context() -> Value {
    json!({
        "publication": {"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "publication":"projectcmd:01a13a2a-0917-75e0-9d36-729bae92ca16",
            "plan":db::BlobId::for_bytes(b"plan"),"source_head":null,
            "intent_head":db::BlobId::for_bytes(b"intent"),"final_head":db::BlobId::for_bytes(b"final"),"storage_generation":2},
        "stage":"workspace_rename","rename_confirmed":false,
        "target":{"project_id":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","name":"Original","locator":{"kind":"desktop_path","value":TARGET}},
        "retained_locator":{"kind":"desktop_path","value":"/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/host/.original-staging"},
        "browser_database":null,"index_registered":false
    })
}
#[derive(Default)]
struct Capture {
    selected: usize,
    requests: Vec<Value>,
    recovered: Vec<Value>,
    waits: Vec<String>,
    pending: bool,
}
impl Transport for Capture {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("unexpected discovery")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        Ok(Instance {
            schema_id: "cell.automation_instance".into(),
            protocol: 1,
            instance: "host".into(),
            pid: 1,
            started_unix_ms: 1,
            executable: "fixture".into(),
            build: "fixture".into(),
            socket: "unused".into(),
            host_kind: HostKind::Gui,
            project: None,
            writable: None,
        })
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        self.requests
            .push(serde_json::to_value(request.as_request()).unwrap());
        assert_eq!(
            self.requests.len(),
            1,
            "recovery must never replay Create or request"
        );
        if self.pending {
            Ok(json!({"operation":"recover-operation","receipt":{"state":"pending"}}))
        } else {
            Ok(json!({"status":"created_needs_open","retry_safe":false}))
        }
    }
    fn local_recover_creation(
        &mut self,
        request: cell_project::ProjectCreationRecoveryRequest,
    ) -> Reply {
        self.recovered.push(serde_json::to_value(request).unwrap());
        Ok(json!({"status":"created_needs_open","retry_safe":false,"closed_terminal":true}))
    }
    fn local_create(&mut self, _: String) -> Reply {
        panic!("recovery cannot create")
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waits.push(operation.into());
        Err(BridgeError::new("transport", "unknown recovery receipt"))
    }
}
fn run(words: &[&str], body: Value, fake: &mut Capture) -> cell_editor_cli::output::CliOutcome {
    let args = args::parse(words.iter().map(OsString::from)).unwrap();
    let bytes = serde_json::to_vec(&body).unwrap();
    run_with_transport(args, &mut bytes.as_slice(), fake)
}
#[test]
fn closed_recovery_keeps_original_coordinates_and_accepts_retained_staging_without_cell_suffix() {
    let mut fake = Capture::default();
    let body = json!({"context":context()});
    let result = run(
        &["--project", TARGET, "project", "recover-creation"],
        body.clone(),
        &mut fake,
    );
    assert_eq!(fake.recovered, vec![body]);
    assert_eq!(fake.selected, 0);
    assert!(fake.requests.is_empty());
    assert_eq!(result.value["status"], "created_needs_open");
    assert_eq!(result.value["retry_safe"], false);
}
#[test]
fn connected_recovery_sends_recover_intent_and_generation_without_old_create_correlation() {
    for pending in [false, true] {
        let mut fake = Capture {
            pending,
            ..Default::default()
        };
        let body = json!({"context":context(),"expected_session_generation":7});
        let result = run(&["project", "recover-creation"], body, &mut fake);
        assert_eq!(fake.selected, 1);
        assert!(fake.recovered.is_empty());
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(
            fake.requests[0],
            json!({"method":"project","intent":{"intent":"recover_creation","context":context(),"expected_session_generation":7}})
        );
        if pending {
            assert_eq!(fake.waits, vec!["recover-operation"]);
            assert!(result.value.to_string().contains("recover-operation"));
        } else {
            assert!(fake.waits.is_empty());
        }
    }
}
#[test]
fn invalid_closed_context_is_rejected_before_transport_or_create() {
    let original = context();
    let mut bodies = vec![
        json!({"context":original,"principal":"self"}),
        json!({"context":context(),"expected_session_generation":7}),
    ];
    for (pointer, value) in [
        (
            "/target/locator/value",
            json!("/Volumes/App/codex/Other.cell"),
        ),
        ("/target/locator/value", json!("relative.cell")),
        (
            "/retained_locator/value",
            json!("/Volumes/App/codex/../staging"),
        ),
        ("/target/name", json!("x".repeat(256))),
        ("/browser_database", json!("x".repeat(1025))),
    ] {
        let mut ctx = context();
        *ctx.pointer_mut(pointer).unwrap() = value;
        bodies.push(json!({"context":ctx}));
    }
    let mut extra = context();
    extra["publication"]["old_create_correlation"] = json!("old");
    bodies.push(json!({"context":extra}));
    for body in bodies {
        let mut fake = Capture::default();
        let result = run(
            &["--project", TARGET, "project", "recover-creation"],
            body,
            &mut fake,
        );
        assert_ne!(result.exit_code, 0, "{}", result.value);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty() && fake.recovered.is_empty());
    }
}
#[test]
fn raw_recovery_cannot_choose_principal_operation_or_create_fallback() {
    for field in ["principal", "operation", "old_create_fallback"] {
        let mut body = json!({"method":"project","intent":{"intent":"recover_creation","context":context(),"expected_session_generation":7}});
        body["intent"][field] = json!("caller-controlled");
        let mut fake = Capture::default();
        let result = run(&["request"], body, &mut fake);
        assert_ne!(result.exit_code, 0);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty() && fake.recovered.is_empty());
    }
}
#[test]
fn closed_recovery_rejects_connected_wait_and_source_controls_at_args_boundary() {
    for flags in [
        vec!["--no-wait"],
        vec!["--timeout-ms", "0"],
        vec!["--write"],
        vec!["--source", "saved"],
    ] {
        let mut words = vec!["--project", TARGET, "project", "recover-creation"];
        words.extend(flags);
        assert!(args::parse(words.iter().map(OsString::from)).is_err());
    }
}
