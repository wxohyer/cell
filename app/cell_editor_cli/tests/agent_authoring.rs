//! Agent authoring is lowering/orchestration only: the original checked executor,
//! receipts and unconsumed prepared handles remain authoritative. Fake transport
//! tests do not prove Native/GUI persistence, permissions or domain execution.
use cell_editor_host::automation::{BridgeError, HostKind, Instance, Reply, Request};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Read},
};

const HOST: &str = "00000000-0000-4000-8000-000000000001";
const ASSET: &str = "asset:00000000-0000-4000-8000-000000000002";
const PROJECT: &str = "project:00000000-0000-4000-8000-000000000003";
const OPERATION: &str = "00000000-0000-4000-8000-000000000004";

struct Fake {
    replies: VecDeque<Reply>,
    requests: Vec<Request>,
    selections: usize,
    waits: Vec<String>,
    waited: Option<Reply>,
}
impl Fake {
    fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: replies.into(),
            requests: vec![],
            selections: 0,
            waits: vec![],
            waited: None,
        }
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("authoring cannot silently rediscover another Host")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selections += 1;
        Ok(Instance {
            schema_id: "cell.automation_instance".into(),
            protocol: 1,
            instance: HOST.into(),
            pid: 1,
            started_unix_ms: 1,
            executable: "fixture".into(),
            build: "fixture".into(),
            socket: "fixture".into(),
            host_kind: HostKind::Gui,
            project: None,
            writable: None,
        })
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        self.requests.push(request.into_request());
        self.replies
            .pop_front()
            .expect("unexpected save, ACK, capability read or replay")
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waits.push(operation.to_owned());
        self.waited
            .clone()
            .expect("unexpected wait or fabricated operation")
    }
}
struct MustNotRead;
impl Read for MustNotRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("invalid standalone authoring must reject before reading input")
    }
}

fn context() -> Value {
    json!({"host_startup":HOST,"project":PROJECT,"session_generation":3,
           "published_revision":7,"author_cursor":{"session":"projectedit:00000000-0000-4000-8000-000000000005","seq":10}})
}
fn target(number: usize) -> Value {
    json!({"kind":"ui.widget","identity":{"identity":"persistent",
           "id":format!("00000000-0000-4000-8000-{:012}",number+100)}})
}
fn plan() -> Value {
    json!({"expected_context":context(),"asset":ASSET,"document_revision":39,
           "target":target(0),"edit":{"intent":"set_property","property":"ui.text",
           "value":{"kind":"text","value":"After"}},"label":"one reviewed edit"})
}
fn selector_plan() -> Value {
    let mut value = plan();
    value.as_object_mut().unwrap().remove("target");
    value["selector"] =
        json!({"kind":"ui.widget.label","reference_kind":"ui.widget","label":"Wanted"});
    value
}
fn capabilities() -> Value {
    json!({"strict_author_context":true,"checked_request_method":"checked"})
}
fn completed(result: Value) -> Value {
    json!({"operation":OPERATION,"receipt":{"state":"completed","result":result}})
}
fn prepared() -> Value {
    completed(
        json!({"prepared":"opaque-original-plan","context":context(),
                     "review":{"complete_diff":true},"expires_in_seconds":300}),
    )
}
fn accepted(to: u64) -> Value {
    completed(
        json!({"command_id":"projectcmd:00000000-0000-4000-8000-000000000006",
        "status":"accepted_in_session","published_revision":7,
        "from":context()["author_cursor"],
        "to":{"session":context()["author_cursor"]["session"],"seq":to},
        "changes":[],"history":{"can_undo":to>10,"can_redo":false,"undo_len":if to>10{1}else{0},"redo_len":0},"diagnostics":[]}),
    )
}
fn page(offset: usize, labels: &[&str], total: usize, next: Option<&str>) -> Value {
    let nodes: Vec<_> = labels.iter().enumerate().map(|(index, label)| json!({
        "reference":target(offset+index),"kind":"ui.widget.label","label":label,
        "state":{"enabled":true,"selected":false,"focused":false,"expanded":null,"read_only":false,"status":null},
        "properties":{},"source_omissions":{}
    })).collect();
    let mut value = completed(
        json!({"context":context(),"project":PROJECT,"project_revision":7,
        "asset":ASSET,"document_revision":39,"dirty":false,"read_only":false,"domain":"cell.ui","scope":null,
        "schema_ref":format!("blob:{}","1".repeat(64)),"nodes":nodes,"next_cursor":next,
        "coverage":{"projection":cell_project::ProjectDomainProjection::default(),
        "matched_nodes":total,"page_start":offset,"returned_nodes":labels.len(),
        "nodes_complete":offset==0&&labels.len()==total}}),
    );
    value["operation"] = json!(format!("00000000-0000-4000-8000-{:012}", offset + 200));
    value
}
fn invoke(words: &[&str], body: Value, host: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let parsed = args::parse(words.iter().map(OsString::from)).unwrap();
    run_with_transport(
        parsed,
        &mut io::Cursor::new(serde_json::to_vec(&body).unwrap()),
        host,
    )
}
fn encoded(request: &Request) -> Value {
    serde_json::to_value(request).unwrap()
}

#[test]
fn invalid_plan_is_strict_before_any_target_or_capability_io() {
    let mut inputs = vec![];
    for field in ["expected_context", "document_revision", "edit"] {
        let mut value = plan();
        value.as_object_mut().unwrap().remove(field);
        inputs.push(value);
    }
    let mut value = plan();
    value["expected_context"]
        .as_object_mut()
        .unwrap()
        .remove("author_cursor");
    inputs.push(value);
    let mut value = plan();
    value["document_revision"] = json!("39");
    inputs.push(value);
    let mut value = plan();
    value["unexpected"] = json!(true);
    inputs.push(value);
    let mut value = plan();
    value["edit"]["unexpected"] = json!(true);
    inputs.push(value);
    let mut value = plan();
    value["selector"] = json!({"label":"Wanted"});
    inputs.push(value);
    let mut value = plan();
    value.as_object_mut().unwrap().remove("target");
    inputs.push(value);
    for input in inputs {
        let mut host = Fake::new(vec![]);
        assert_eq!(
            invoke(&["agent", "edit", "plan"], input, &mut host).exit_code,
            2
        );
        assert_eq!(host.selections, 0);
        assert!(host.requests.is_empty());
    }
}

#[test]
fn independent_authoring_rejects_before_body_provider_or_target_selection() {
    for suffix in [
        vec!["agent", "edit", "plan"],
        vec!["agent", "edit", "apply", "opaque"],
        vec!["agent", "edit", "cancel", "opaque"],
        vec!["agent", "save"],
    ] {
        let mut words = vec!["--project", "/unopened/readonly.cell"];
        words.extend(suffix);
        let parsed = args::parse(words.iter().map(OsString::from)).unwrap();
        let mut host = Fake::new(vec![]);
        assert_eq!(
            run_with_transport(parsed, &mut MustNotRead, &mut host).exit_code,
            5
        );
        assert_eq!(host.selections, 0);
        assert!(host.requests.is_empty());
    }
}

#[test]
fn exact_plan_negotiates_compact_contract_and_preserves_context_docrev_and_receipt() {
    let original = prepared();
    let mut host = Fake::new(vec![Ok(capabilities()), Ok(original.clone())]);
    let outcome = invoke(&["agent", "edit", "plan"], plan(), &mut host);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value, original);
    assert_eq!(host.selections, 1);
    assert_eq!(host.requests.len(), 2);
    assert!(matches!(host.requests[0], Request::AgentCapabilities));
    let request = encoded(&host.requests[1]);
    assert_eq!(request["method"], "checked");
    assert_eq!(request["expected_context"], context());
    let inner = &request["request"];
    assert_eq!(inner["method"], "prepare");
    assert_eq!(inner["expected_revision"], 7);
    assert_eq!(inner["command"]["command"], "apply_semantic_action");
    assert_eq!(inner["command"]["asset"], ASSET);
    let action = &inner["command"]["request"];
    assert_eq!(action["expected_revision"], 39);
    assert_eq!(action["target"], target(0));
    assert_eq!(action["operation"], "ui.property_set");
    assert_eq!(
        action["arguments"]["ui.property_name"],
        json!({"kind":"text","value":"text"})
    );
    assert_eq!(
        action["arguments"]["ui.property_value"],
        plan()["edit"]["value"]
    );
    assert_eq!(action["dry_run"], false);
    assert!(host.waits.is_empty());
}

#[test]
fn incompatible_compact_contract_never_dispatches_prepare() {
    for cap in [
        json!({}),
        json!({"strict_author_context":false,"checked_request_method":"checked"}),
        json!({"strict_author_context":true,"checked_request_method":"legacy"}),
    ] {
        let mut host = Fake::new(vec![Ok(cap)]);
        assert_eq!(
            invoke(&["agent", "edit", "plan"], plan(), &mut host).exit_code,
            5
        );
        assert_eq!(host.requests.len(), 1);
        assert!(matches!(host.requests[0], Request::AgentCapabilities));
    }
}

#[test]
fn apply_keeps_original_receipt_and_adds_only_exact_accepted_after_context_hint() {
    for to in [10, 11] {
        let original = accepted(to);
        let mut host = Fake::new(vec![Ok(capabilities()), Ok(original.clone())]);
        let outcome = invoke(
            &["agent", "edit", "apply", "opaque-original-plan"],
            json!({"expected_context":context()}),
            &mut host,
        );
        assert_eq!(outcome.exit_code, 0);
        assert_eq!(outcome.value["operation"], original["operation"]);
        assert_eq!(outcome.value["receipt"], original["receipt"]);
        let mut next = context();
        next["author_cursor"]["seq"] = json!(to);
        assert_eq!(outcome.value["continuation_context"], next);
        assert_eq!(host.requests.len(), 2);
        assert_eq!(
            encoded(&host.requests[1]),
            json!({"method":"checked","expected_context":context(),
            "request":{"method":"apply","prepared":"opaque-original-plan"}})
        );
        assert!(host.waits.is_empty());
    }
}

#[test]
fn partial_unknown_omitted_or_unrelated_results_never_invent_continuation_context() {
    let mut omitted = accepted(11);
    omitted["receipt"]["result"]["result_body_omitted"] = json!(true);
    let mut partial = accepted(11);
    partial["receipt"]["result"]
        .as_object_mut()
        .unwrap()
        .remove("history");
    let mut wrong_from = accepted(11);
    wrong_from["receipt"]["result"]["from"]["seq"] = json!(9);
    let mut unknown_diagnostic = accepted(11);
    unknown_diagnostic["receipt"]["result"]["diagnostics"] =
        json!([{"code":"unknown","message":"not reconciled","related_assets":[]}]);
    for original in [
        omitted,
        partial,
        wrong_from,
        unknown_diagnostic,
        json!({"operation":OPERATION,"receipt":{"state":"unknown"}}),
        json!({"operation":OPERATION,"receipt":{"state":"pending"}}),
        completed(json!({"command":{"status":"validated","revision":7}})),
    ] {
        let mut host = Fake::new(vec![Ok(capabilities()), Ok(original.clone())]);
        let outcome = invoke(
            &[
                "agent",
                "edit",
                "apply",
                "opaque-original-plan",
                "--no-wait",
            ],
            json!({"expected_context":context()}),
            &mut host,
        );
        assert_eq!(outcome.value["receipt"], original["receipt"]);
        assert!(outcome.value.get("continuation_context").is_none());
        assert_eq!(host.requests.len(), 2);
        assert!(host.waits.is_empty());
    }
}

#[test]
fn pending_apply_waits_only_original_operation_without_replaying_or_acknowledging() {
    let mut host = Fake::new(vec![
        Ok(capabilities()),
        Ok(json!({"operation":OPERATION,"receipt":{"state":"pending"}})),
    ]);
    host.waited = Some(Ok(accepted(11)));
    let outcome = invoke(
        &["agent", "edit", "apply", "opaque-original-plan"],
        json!({"expected_context":context()}),
        &mut host,
    );
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(host.requests.len(), 2);
    assert_eq!(host.waits, vec![OPERATION.to_owned()]);
    assert_eq!(
        outcome.value["continuation_context"]["author_cursor"]["seq"],
        11
    );
}

#[test]
fn cancel_is_exact_synchronous_release_without_save_ack_or_new_context() {
    let original =
        json!({"prepared":"opaque-original-plan","cancelled":true,"author_history_changed":false});
    let mut host = Fake::new(vec![Ok(original.clone())]);
    let parsed =
        args::parse(["agent", "edit", "cancel", "opaque-original-plan"].map(OsString::from))
            .unwrap();
    let outcome = run_with_transport(parsed, &mut io::empty(), &mut host);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value, original);
    assert_eq!(host.requests.len(), 1);
    assert_eq!(
        encoded(&host.requests[0]),
        json!({"method":"cancel_prepared","prepared":"opaque-original-plan"})
    );
    assert!(host.waits.is_empty());
}

#[test]
fn selector_requires_complete_unique_authorized_scope_before_prepare() {
    for (labels, code) in [
        (vec!["Other"], "target_not_found"),
        (vec!["Wanted", "Wanted"], "ambiguous_target"),
    ] {
        let original = page(0, &labels, labels.len(), None);
        let mut host = Fake::new(vec![Ok(original.clone())]);
        let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
        assert_ne!(outcome.exit_code, 0);
        assert_eq!(outcome.value["error"]["code"], code);
        assert_eq!(outcome.value["selection_complete"], false);
        assert_eq!(outcome.value["selection_pages"], json!([original]));
        assert_eq!(host.requests.len(), 1);
    }
    let mut host = Fake::new(vec![
        Ok(page(0, &["Wanted"], 1, None)),
        Ok(capabilities()),
        Ok(prepared()),
    ]);
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value["selection_complete"], true);
    assert_eq!(host.requests.len(), 3);
    assert_eq!(
        encoded(&host.requests[2])["request"]["command"]["request"]["target"],
        target(0)
    );
}

#[test]
fn selector_scans_all_pages_without_kind_prefilter_and_retains_every_original_page() {
    let one = page(0, &["Other"], 2, Some("original-cursor"));
    let two = page(1, &["Wanted"], 2, None);
    let mut host = Fake::new(vec![
        Ok(one.clone()),
        Ok(two.clone()),
        Ok(capabilities()),
        Ok(prepared()),
    ]);
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value["selection_pages"], json!([one, two]));
    assert_eq!(host.selections, 1);
    assert_eq!(host.requests.len(), 4);
    for request in &host.requests[..2] {
        let Request::AgentQuery { query, .. } = request else {
            panic!("selector must query original scope")
        };
        assert!(query.query.kinds.is_empty());
        assert!(query.query.scope.is_none());
    }
    assert!(
        matches!(&host.requests[1],Request::AgentQuery{query,..} if query.query.cursor.as_deref()==Some("original-cursor"))
    );
    assert_eq!(
        encoded(&host.requests[3])["request"]["command"]["request"]["target"],
        target(1)
    );
}

#[test]
fn selector_source_conflict_or_page_limit_never_prepares_a_seen_candidate() {
    for field in ["document_revision", "context"] {
        let mut original = page(0, &["Wanted"], 1, None);
        if field == "context" {
            original["receipt"]["result"]["context"]["author_cursor"]["seq"] = json!(11);
        } else {
            original["receipt"]["result"][field] = json!(40);
        }
        let mut host = Fake::new(vec![Ok(original.clone())]);
        let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
        assert_eq!(outcome.exit_code, 4);
        assert_eq!(outcome.value["selection_pages"], json!([original]));
        assert_eq!(host.requests.len(), 1);
    }
    let mut host = Fake::new(
        (0..16)
            .map(|offset| {
                Ok(page(
                    offset,
                    &[if offset == 0 { "Wanted" } else { "Other" }],
                    17,
                    Some("next"),
                ))
            })
            .collect(),
    );
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.value["error"]["code"], "incomplete_query");
    assert_eq!(
        outcome.value["selection_pages"].as_array().unwrap().len(),
        16
    );
    assert_eq!(host.requests.len(), 16);
}

#[test]
fn selector_repeated_identity_or_failed_compact_negotiation_never_prepares() {
    let first = page(0, &["Wanted"], 2, Some("next"));
    let mut second = page(1, &["Other"], 2, None);
    second["receipt"]["result"]["nodes"][0]["reference"] = target(0);
    let mut host = Fake::new(vec![Ok(first.clone()), Ok(second.clone())]);
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.exit_code, 4);
    assert_eq!(outcome.value["selection_pages"], json!([first, second]));
    assert_eq!(host.requests.len(), 2);
    let original = page(0, &["Wanted"], 1, None);
    let mut host = Fake::new(vec![
        Ok(original.clone()),
        Ok(json!({"strict_author_context":false})),
    ]);
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.exit_code, 5);
    assert_eq!(outcome.value["selection_pages"], json!([original]));
    assert_eq!(host.requests.len(), 2);
    assert!(matches!(host.requests[1], Request::AgentCapabilities));
}

#[test]
fn selector_original_failed_receipt_keeps_exact_error_operation_and_prefix() {
    for code in ["permission_denied", "revision_conflict", "busy"] {
        let one = page(0, &["Wanted"], 2, Some("next"));
        let error = json!({"code":code,"message":"original exact rejection, not a synthetic selector error","operation":OPERATION});
        let failed = json!({"operation":OPERATION,"receipt":{"state":"failed","error":error}});
        let mut host = Fake::new(vec![Ok(one.clone()), Ok(failed.clone())]);
        let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
        assert_eq!(outcome.value["selection_pages"], json!([one, failed]));
        assert_eq!(outcome.value["operation"], OPERATION);
        assert_eq!(outcome.value["receipt"]["state"], "failed");
        assert_eq!(
            outcome.value["receipt"]["error"], error,
            "original receipt error must survive selector orchestration"
        );
        assert_eq!(
            outcome.exit_code,
            match code {
                "permission_denied" => 3,
                "revision_conflict" => 4,
                _ => 7,
            }
        );
        assert_eq!(host.requests.len(), 2);
        assert!(host.waits.is_empty());
    }
}

#[test]
fn selector_pending_and_unknown_retain_original_state_and_never_prepare_or_ack() {
    for state in ["pending", "unknown"] {
        let one = page(0, &["Wanted"], 2, Some("next"));
        let original = json!({"operation":OPERATION,"receipt":{"state":state}});
        let mut host = Fake::new(vec![Ok(one.clone()), Ok(original.clone())]);
        host.waited = Some(Ok(original.clone()));
        let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
        assert_eq!(outcome.exit_code, 7);
        assert_eq!(outcome.value["operation"], OPERATION);
        assert_eq!(outcome.value["receipt"], original["receipt"]);
        assert_eq!(outcome.value["selection_pages"], json!([one, original]));
        assert_eq!(outcome.value["selection_complete"], false);
        assert_eq!(host.requests.len(), 2);
        assert_eq!(
            host.waits,
            if state == "pending" {
                vec![OPERATION.to_owned()]
            } else {
                vec![]
            }
        );
    }
}

#[test]
fn selector_transport_failure_keeps_original_prefix_without_implicit_new_query() {
    let one = page(0, &["Wanted"], 2, Some("next"));
    let mut host = Fake::new(vec![
        Ok(one.clone()),
        Err(BridgeError::new(
            "permission_denied",
            "revoked on next page",
        )),
    ]);
    let outcome = invoke(&["agent", "edit", "plan"], selector_plan(), &mut host);
    assert_eq!(outcome.exit_code, 3);
    assert_eq!(outcome.value["selection_pages"], json!([one]));
    assert_eq!(host.requests.len(), 2);
}

#[test]
fn selector_no_wait_is_rejected_before_target_selection() {
    let mut host = Fake::new(vec![]);
    assert_eq!(
        invoke(
            &["agent", "edit", "plan", "--no-wait"],
            selector_plan(),
            &mut host
        )
        .exit_code,
        2
    );
    assert_eq!(host.selections, 0);
}

#[test]
fn save_requires_explicit_project_scope_and_preserves_original_checked_save_receipt() {
    for body in [
        json!({"expected_context":context()}),
        json!({"expected_context":context(),"scope":"document"}),
        json!({"expected_context":context(),"scope":"project","asset":ASSET}),
    ] {
        let mut host = Fake::new(vec![]);
        assert_eq!(invoke(&["agent", "save"], body, &mut host).exit_code, 2);
        assert_eq!(host.selections, 0);
    }
    let original = completed(
        json!({"command":{"status":"applied","revision":8},"saved_through":context()["author_cursor"]}),
    );
    let mut host = Fake::new(vec![Ok(capabilities()), Ok(original.clone())]);
    let outcome = invoke(
        &["agent", "save"],
        json!({"expected_context":context(),"scope":"project"}),
        &mut host,
    );
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value, original);
    assert_eq!(host.requests.len(), 2);
    assert!(matches!(host.requests[0], Request::AgentCapabilities));
    assert_eq!(
        encoded(&host.requests[1]),
        json!({"method":"checked","expected_context":context(),"request":{"method":"save_all","expected_revision":7}})
    );
    assert!(host.waits.is_empty());
}
