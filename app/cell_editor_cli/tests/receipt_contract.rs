//! Adversarial transport responses prove dispatch and receipt lifecycle behavior.
use cell_editor::automation::{BridgeError, Instance, Reply, Request};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, ffi::OsString};

struct Fake {
    selections: usize,
    sessions_selected: Vec<String>,
    session_discoveries: usize,
    requests: Vec<Value>,
    waits: Vec<(String, u64)>,
    replies: VecDeque<Reply>,
    waited: Reply,
}
impl Fake {
    fn new(reply: Value, waited: Reply) -> Self {
        Self {
            selections: 0,
            sessions_selected: vec![],
            session_discoveries: 0,
            requests: vec![],
            waits: vec![],
            replies: VecDeque::from([Ok(reply)]),
            waited,
        }
    }
}
fn instance() -> Instance {
    Instance {
        schema_id: "cell.automation_instance".into(),
        protocol: 1,
        instance: "qa-instance".into(),
        pid: 1,
        started_unix_ms: 1,
        executable: "qa".into(),
        build: "qa".into(),
        socket: "unused".into(),
        host_kind: cell_editor::automation::protocol::HostKind::Gui,
        project: None,
        writable: None,
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        Ok(vec![instance()])
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selections += 1;
        Ok(instance())
    }
    fn sessions(&mut self) -> Result<Vec<Instance>, BridgeError> {
        self.session_discoveries += 1;
        Ok(vec![instance()])
    }
    fn select_session(&mut self, selected: &str) -> Result<Instance, BridgeError> {
        self.sessions_selected.push(selected.into());
        if selected == "missing" {
            Err(BridgeError::new(
                "instance_unavailable",
                "no matching live headless session",
            ))
        } else {
            Ok(instance())
        }
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        self.requests
            .push(serde_json::to_value(request.as_request()).unwrap());
        self.replies
            .pop_front()
            .expect("unexpected repeat dispatch")
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, timeout_ms: u64) -> Reply {
        self.waits.push((operation.into(), timeout_ms));
        self.waited.clone()
    }
}
fn parsed(args: &[&str]) -> args::CliArgs {
    args::parse(args.iter().map(OsString::from)).unwrap()
}
fn pending() -> Value {
    json!({"operation":"original-operation","receipt":{"state":"pending"}})
}

#[test]
fn default_wait_follows_original_receipt_once() {
    let completed = json!({"operation":"original-operation","receipt":{"state":"completed","result":{"observed":42}}});
    let mut fake = Fake::new(pending(), Ok(completed));
    let outcome = run_with_transport(parsed(&["project", "info"]), &mut &b""[..], &mut fake);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(fake.requests.len(), 1);
    assert_eq!(fake.waits, vec![("original-operation".into(), 30000)]);
}

#[test]
fn async_reports_uncertainty_without_waiting() {
    let mut fake = Fake::new(
        pending(),
        Err(BridgeError::new("unexpected", "must not wait")),
    );
    let outcome = run_with_transport(
        parsed(&["request", "--no-wait"]),
        &mut &br#"{"method":"state"}"#[..],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(outcome.value["operation"], "original-operation");
    assert!(fake.waits.is_empty());
    assert_eq!(fake.requests.len(), 1);
}

#[test]
fn timeout_and_transport_loss_preserve_original_operation_and_never_replay() {
    for reply in [
        Ok(pending()),
        Err(BridgeError::new("transport", "lost connection")),
    ] {
        let mut fake = Fake::new(pending(), reply);
        let outcome = run_with_transport(
            parsed(&["request", "--timeout-ms", "0"]),
            &mut &br#"{"method":"state"}"#[..],
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 7);
        assert!(outcome.value.to_string().contains("original-operation"));
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(fake.waits.len(), 1);
        assert_eq!(fake.waits[0].1, 0);
    }
}

#[test]
fn unknown_is_never_replayed_or_acked() {
    let mut fake = Fake::new(
        json!({"operation":"original-operation","receipt":{"state":"unknown"}}),
        Err(BridgeError::new("unexpected", "must not wait")),
    );
    let outcome = run_with_transport(
        parsed(&["operation", "get", "original-operation"]),
        &mut &b""[..],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(fake.requests.len(), 1);
    assert!(fake.waits.is_empty());
    assert_eq!(fake.requests[0]["method"], "operation");
}

#[test]
fn readonly_guard_exists_at_dispatch_boundary() {
    for request in [
        Request::Apply {
            prepared: "opaque".into(),
        },
        Request::OperationAck {
            operation: "op".into(),
        },
    ] {
        assert!(ReadRequest::try_from(request).is_err());
    }
    let mut fake = Fake::new(json!({}), Ok(json!({})));
    let outcome = run_with_transport(
        parsed(&["request"]),
        &mut &br#"{"method":"apply","prepared":"opaque"}"#[..],
        &mut fake,
    );
    assert!(matches!(outcome.exit_code, 3 | 5));
    assert!(fake.requests.is_empty());
    assert_eq!(fake.selections, 0);
    assert!(fake.waits.is_empty());
}

#[test]
fn malformed_or_substituted_receipt_preserves_original_identity() {
    for value in [
        json!({"operation":"other-operation","receipt":{"state":"completed","result":{}}}),
        json!({"operation":"original-operation"}),
        json!({"operation":"original-operation","receipt":{"state":"invented"}}),
        json!({"operation":"original-operation","receipt":{"state":"completed"}}),
    ] {
        let mut fake = Fake::new(pending(), Ok(value));
        let outcome = run_with_transport(parsed(&["project", "info"]), &mut &b""[..], &mut fake);
        assert_eq!(outcome.exit_code, 7);
        assert_eq!(outcome.value["error"]["operation"], "original-operation");
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(fake.waits.len(), 1);
    }
}

#[test]
fn real_bridge_completed_and_acknowledged_shapes_have_semantic_exits() {
    // Shapes follow automation::engine::terminal_summary and OperationState.
    for (receipt, expected) in [
        (
            json!({"state":"completed","result":{"status":"accepted_in_session","revision":4}}),
            0,
        ),
        (
            json!({"state":"completed","result":{"command":{"status":"rejected","diagnostics":[{"code":"conflict"}]}}}),
            4,
        ),
        (
            json!({"state":"completed","result":{"status":"rejected","diagnostics":[{"code":"recovery_required"}]}}),
            7,
        ),
        (
            json!({"state":"acknowledged","summary":{"state":"completed","status":"conflict","revision":4}}),
            4,
        ),
        (
            json!({"state":"acknowledged","summary":{"state":"failed","code":"permission_denied"}}),
            3,
        ),
        (
            json!({"state":"acknowledged","summary":{"state":"completed","status":"accepted_in_session","revision":4}}),
            0,
        ),
    ] {
        let payload = json!({"operation":"original-operation","session_generation":1,"receipt":receipt,"retry_safe":false});
        let mut fake = Fake::new(
            payload.clone(),
            Err(BridgeError::new("unexpected", "must not wait")),
        );
        let outcome = run_with_transport(
            parsed(&["operation", "get", "original-operation"]),
            &mut &b""[..],
            &mut fake,
        );
        assert_eq!(outcome.exit_code, expected, "{payload}");
        assert_eq!(outcome.value, payload, "Host payload is retained verbatim");
        assert_eq!(fake.requests.len(), 1);
        assert!(fake.waits.is_empty());
    }
}

#[test]
fn author_fields_named_status_or_error_do_not_change_success() {
    let payload =
        json!({"project":"qa","snapshot":{"status":"failed","error":{"code":"permission_denied"}}});
    let mut fake = Fake::new(payload.clone(), Ok(json!({})));
    let outcome = run_with_transport(parsed(&["project", "info"]), &mut &b""[..], &mut fake);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value, payload);
}

#[test]
fn nested_input_is_strict_without_rejecting_optional_defaults() {
    let base = json!({"method":"query","query":{"schema_version":1,"asset":"asset:01a13a2a-0917-75e0-9d36-729bae92ca15","query":{"kinds":[],"include_descendants":false}}});
    for explicit_nulls in [false, true] {
        let mut request = base.clone();
        if explicit_nulls {
            for key in ["scope", "cursor", "limit"] {
                request["query"]["query"][key] = Value::Null;
            }
        }
        let mut fake = Fake::new(json!({"snapshot":{}}), Ok(json!({})));
        let input = serde_json::to_vec(&request).unwrap();
        let outcome = run_with_transport(parsed(&["request"]), &mut input.as_slice(), &mut fake);
        assert_eq!(outcome.exit_code, 0, "{request}: {:?}", outcome.value);
        assert_eq!(fake.requests.len(), 1);
    }
    for method in ["query", "discover"] {
        let mut scoped = base.clone();
        scoped["method"] = json!(method);
        scoped["query"]["query"]["scope"] = json!({"kind":"ui.widget","identity":{"identity":"persistent","id":"01a13a2a-0917-75e0-9d36-729bae92ca15"}});
        let mut fake = Fake::new(json!({"snapshot":{}}), Ok(json!({})));
        let input = serde_json::to_vec(&scoped).unwrap();
        let outcome = run_with_transport(parsed(&["request"]), &mut input.as_slice(), &mut fake);
        assert_eq!(
            outcome.exit_code, 0,
            "valid scope must dispatch: {:?}",
            outcome.value
        );
        assert_eq!(fake.requests.len(), 1);
        for path in ["domain", "query", "scope", "identity"] {
            let mut request = base.clone();
            request["method"] = json!(method);
            if matches!(path, "scope" | "identity") {
                request["query"]["query"]["scope"] = json!({"kind":"ui.widget","identity":{"identity":"persistent","id":"01a13a2a-0917-75e0-9d36-729bae92ca15"}});
            }
            match path {
                "domain" => request["query"]["extra"] = json!(true),
                "query" => request["query"]["query"]["extra"] = json!(true),
                "scope" => request["query"]["query"]["scope"]["extra"] = json!(true),
                "identity" => request["query"]["query"]["scope"]["identity"]["extra"] = json!(true),
                _ => unreachable!(),
            }
            let mut fake = Fake::new(json!({}), Ok(json!({})));
            let input = serde_json::to_vec(&request).unwrap();
            let outcome =
                run_with_transport(parsed(&["request"]), &mut input.as_slice(), &mut fake);
            assert_eq!(outcome.exit_code, 2, "{request}");
            assert_eq!(
                fake.selections, 0,
                "unknown fields rejected before instance selection"
            );
        }
    }
}

#[test]
fn host_budget_is_failure_and_external_conflict_is_conflict() {
    for (code, expected) in [("budget_exceeded", 1), ("external_conflict", 4)] {
        let payloads = [
            json!({"error":{"code":code,"message":"fixture"}}),
            json!({"operation":"original-operation","receipt":{"state":"failed","error":{"code":code,"message":"fixture"}}}),
            json!({"operation":"original-operation","receipt":{"state":"acknowledged","summary":{"state":"failed","code":code}}}),
        ];
        for payload in payloads {
            let mut fake = Fake::new(payload, Ok(json!({})));
            let outcome =
                run_with_transport(parsed(&["project", "info"]), &mut &b""[..], &mut fake);
            assert_eq!(outcome.exit_code, expected, "{code}: {:?}", outcome.value);
        }
    }
}

#[test]
fn instance_loss_with_original_operation_is_undetermined() {
    for code in ["instance_unavailable", "instance_changed", "offline"] {
        let error = BridgeError::new(code, "fixture");
        assert_eq!(cell_editor_cli::output::error_exit_code(&error), 6);
        assert_eq!(
            cell_editor_cli::output::error_exit_code(
                &error.with_operation("original-operation".into())
            ),
            7
        );
    }
}

#[test]
fn terminal_failures_have_nonzero_semantic_exit() {
    for (code, expected) in [
        ("permission_denied", 3),
        ("conflict", 4),
        ("unsupported", 5),
    ] {
        let mut fake = Fake::new(
            pending(),
            Ok(
                json!({"operation":"original-operation","receipt":{"state":"failed","error":{"code":code,"message":"fixture"}}}),
            ),
        );
        let outcome = run_with_transport(parsed(&["project", "info"]), &mut &b""[..], &mut fake);
        assert_eq!(outcome.exit_code, expected, "{code}");
        assert_eq!(fake.requests.len(), 1);
    }
}

fn checked_apply() -> Value {
    json!({"method":"checked","expected_context":{
        "host_startup":"qa-source","session_generation":7,
        "project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15",
        "published_revision":0,"author_cursor":null
    },"request":{"method":"apply","prepared":"opaque"}})
}

#[test]
fn checked_write_requires_both_host_markers_without_legacy_fallback() {
    for caps in [
        json!({}),
        json!({"strict_author_context":true}),
        json!({"strict_author_context":false,"checked_request_method":"checked"}),
        json!({"strict_author_context":true,"checked_request_method":"legacy"}),
    ] {
        let mut fake = Fake::new(caps, Ok(json!({})));
        let bytes = serde_json::to_vec(&checked_apply()).unwrap();
        let outcome = run_with_transport(parsed(&["request"]), &mut bytes.as_slice(), &mut fake);
        assert_eq!(outcome.exit_code, 5, "{:?}", outcome.value);
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(fake.requests[0]["method"], "capabilities");
        assert!(fake.waits.is_empty());
    }
}

#[test]
fn checked_write_retains_original_context_and_waits_original_operation() {
    let mut fake = Fake::new(
        json!({"strict_author_context":true,"checked_request_method":"checked"}),
        Ok(
            json!({"operation":"original-operation","receipt":{"state":"completed","result":{"status":"accepted_in_session"}}}),
        ),
    );
    fake.replies.push_back(Ok(pending()));
    let request = checked_apply();
    let bytes = serde_json::to_vec(&request).unwrap();
    let outcome = run_with_transport(parsed(&["request"]), &mut bytes.as_slice(), &mut fake);
    assert_eq!(outcome.exit_code, 0, "{:?}", outcome.value);
    assert_eq!(
        fake.requests,
        vec![json!({"method":"capabilities"}), request]
    );
    assert_eq!(fake.waits, vec![("original-operation".into(), 30000)]);
}

#[test]
fn nested_checked_and_checked_reads_never_reach_transport() {
    for inner in [
        checked_apply(),
        json!({"method":"state"}),
        json!({"method":"operation_ack","operation":"op"}),
    ] {
        let mut value = checked_apply();
        value["request"] = inner;
        let bytes = serde_json::to_vec(&value).unwrap();
        let mut fake = Fake::new(json!({}), Ok(json!({})));
        let outcome = run_with_transport(parsed(&["request"]), &mut bytes.as_slice(), &mut fake);
        assert_eq!(outcome.exit_code, 5, "{:?}", outcome.value);
        assert_eq!(fake.selections, 0);
        assert!(fake.requests.is_empty());
    }
}

#[test]
fn independent_reads_and_rejections_share_the_strict_dispatch_path() {
    for input in [
        br#"{"method":"state","extra":true}"#.as_slice(),
        br#"{"method":"operation","operation":"op"}"#,
        br#"{"method":"checked","expected_context":{"host_startup":"observed","session_generation":1,"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","published_revision":0,"author_cursor":null},"request":{"method":"save_all","expected_revision":0}}"#,
    ] {
        let mut fake = Fake::new(json!({}), Ok(json!({})));
        let outcome = run_with_transport(parsed(&["--project", "absent.cell", "request"]), &mut &input[..], &mut fake);
        assert!(matches!(outcome.exit_code, 2 | 5));
        assert_eq!(fake.selections, 0);
        assert!(fake.requests.is_empty());
        assert!(fake.waits.is_empty());
    }
    let mut fake = Fake::new(json!({"source":"author"}), Ok(json!({})));
    let outcome = run_with_transport(
        parsed(&["--project", "absent.cell", "project", "info"]),
        &mut &b""[..],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(fake.selections, 1);
    assert_eq!(fake.requests, vec![json!({"method":"state"})]);
}

#[test]
fn headless_checked_write_uses_same_codec_original_context_and_receipt() {
    let mut fake = Fake::new(
        json!({"strict_author_context":true,"checked_request_method":"checked"}),
        Ok(
            json!({"operation":"original-operation","receipt":{"state":"completed","result":{"status":"accepted_in_session"}}}),
        ),
    );
    fake.replies.push_back(Ok(pending()));
    let request = checked_apply();
    let bytes = serde_json::to_vec(&request).unwrap();
    let outcome = run_with_transport(
        parsed(&["--session", "exact-startup", "request"]),
        &mut bytes.as_slice(),
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 0, "{:?}", outcome.value);
    assert_eq!(fake.selections, 0);
    assert_eq!(fake.sessions_selected, ["exact-startup"]);
    assert_eq!(
        fake.requests,
        vec![json!({"method":"capabilities"}), request]
    );
    assert_eq!(fake.waits, vec![("original-operation".into(), 30000)]);
}

#[test]
fn session_selection_is_exact_and_never_falls_back_to_gui() {
    let mut fake = Fake::new(json!({}), Ok(json!({})));
    let outcome = run_with_transport(
        parsed(&[
            "--session",
            "missing",
            "operation",
            "get",
            "original-operation",
        ]),
        &mut &b""[..],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(outcome.value["error"]["operation"], "original-operation");
    assert_eq!(fake.selections, 0);
    assert_eq!(fake.sessions_selected, ["missing"]);
    assert!(fake.requests.is_empty());
    assert!(fake.waits.is_empty());
}

#[test]
fn session_discovery_has_no_selection_or_author_dispatch() {
    let mut fake = Fake::new(json!({}), Ok(json!({})));
    let outcome = run_with_transport(parsed(&["session", "list"]), &mut &b""[..], &mut fake);
    assert_eq!(outcome.exit_code, 0);
    assert!(outcome.value["sessions"].is_array());
    assert_eq!(fake.session_discoveries, 1);
    assert_eq!(fake.selections, 0);
    assert!(fake.sessions_selected.is_empty());
    assert!(fake.requests.is_empty());
}

#[test]
fn headless_invalid_input_precedes_any_selection() {
    let mut fake = Fake::new(json!({}), Ok(json!({})));
    let outcome = run_with_transport(
        parsed(&["--session", "exact-startup", "request"]),
        &mut &br#"{"method":"state","extra":true}"#[..],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(fake.selections, 0);
    assert!(fake.sessions_selected.is_empty());
    assert!(fake.requests.is_empty());
}
