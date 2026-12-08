//! Policy tests over the real batch/checked executor. A Fake is not runtime,
//! persistence, delivery-after-crash or GUI acceptance evidence.
use cell_editor_host::automation::{BridgeError, HostKind, Instance, Reply, Request};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, ffi::OsString, io::Cursor, time::Duration};

const HOST: &str = "00000000-0000-4000-8000-000000000001";
const PROJECT: &str = "project:00000000-0000-4000-8000-000000000002";
const ASSET: &str = "asset:00000000-0000-4000-8000-000000000003";
const PREPARED: &str = "00000000-0000-4000-8000-000000000004";
const OP_EDIT: &str = "00000000-0000-4000-8000-000000000005";
const OP_SAVE: &str = "00000000-0000-4000-8000-000000000006";
const OP_READ: &str = "00000000-0000-4000-8000-000000000007";

struct Fake {
    replies: VecDeque<Reply>,
    requests: Vec<Value>,
    selected: usize,
    waits: Vec<String>,
    waited: Reply,
    selection_delay: Duration,
    capabilities: Value,
}
impl Fake {
    fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: replies.into(),
            requests: vec![],
            selected: 0,
            waits: vec![],
            waited: Err(BridgeError::new("unexpected", "wait was not configured")),
            selection_delay: Duration::ZERO,
            capabilities: json!({"strict_author_context":true,"checked_request_method":"checked"}),
        }
    }
    fn operations(&self) -> Vec<&Value> {
        self.requests
            .iter()
            .filter(|r| {
                !matches!(
                    r["method"].as_str(),
                    Some("capabilities" | "agent_capabilities")
                )
            })
            .collect()
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("workflow must not rediscover a different Host")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        if !self.selection_delay.is_zero() {
            std::thread::sleep(self.selection_delay);
        }
        Ok(Instance {
            schema_id: "cell.automation_instance".into(),
            protocol: 1,
            instance: HOST.into(),
            pid: 1,
            started_unix_ms: 1,
            executable: "fake".into(),
            build: "fake".into(),
            socket: "unused".into(),
            host_kind: HostKind::Gui,
            project: None,
            writable: None,
        })
    }
    fn request(&mut self, _: &Instance, r: ReadRequest) -> Reply {
        let capability = matches!(
            r.as_request(),
            Request::Capabilities | Request::AgentCapabilities
        );
        self.requests
            .push(serde_json::to_value(r.into_request()).unwrap());
        if capability {
            Ok(self.capabilities.clone())
        } else {
            self.replies
                .pop_front()
                .expect("unexpected later dispatch, ACK or replay")
        }
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waits.push(operation.into());
        self.waited.clone()
    }
}
fn context(seq: u64, revision: u64) -> Value {
    json!({"host_startup":HOST,"project":PROJECT,"session_generation":3,"published_revision":revision,
        "author_cursor":{"session":"projectedit:00000000-0000-4000-8000-000000000008","seq":seq}})
}
fn history(undo: u64) -> Value {
    json!({"can_undo":undo>0,"can_redo":false,"undo_len":undo,"redo_len":0})
}
fn completed(operation: &str, result: Value) -> Value {
    json!({"operation":operation,"receipt":{"state":"completed","result":result}})
}
fn accepted() -> Value {
    completed(
        OP_EDIT,
        json!({"command_id":"projectcmd:00000000-0000-4000-8000-000000000009",
        "status":"accepted_in_session","published_revision":7,"from":context(10,7)["author_cursor"],
        "to":context(11,7)["author_cursor"],"changes":[{"change":"working_copy_changed","asset":ASSET,"dirty":true}],
        "history":history(1),"diagnostics":[]}),
    )
}
fn saved() -> Value {
    completed(
        OP_SAVE,
        json!({"command":{"command_id":"projectcmd:00000000-0000-4000-8000-000000000010",
        "status":"applied","revision":8,"diff":{"from_revision":7,"to_revision":8,"changes":[],"history":history(2)},
        "history":history(2),"diagnostics":[]},"saved_through":context(11,8)["author_cursor"]}),
    )
}
fn read_result(ctx: Value) -> Value {
    completed(
        OP_READ,
        json!({"context":ctx,"original_body":{"retain":"all author evidence"}}),
    )
}
fn status(id: &str) -> Value {
    json!({"id":id,"request":{"method":"session_status"}})
}
fn apply() -> Value {
    json!({"id":"edit","request":{"method":"checked","expected_context":context(10,7),"request":{"method":"apply","prepared":PREPARED}}})
}
fn save_after(step: &str) -> Value {
    json!({"id":"save","request":{"method":"checked","request":{"method":"save_all"}},"bind":{
        "/expected_context":{"step":step,"pointer":"/continuation_context"},
        "/request/expected_revision":{"step":step,"pointer":"/continuation_context/published_revision"}}})
}
fn batch(steps: Vec<Value>) -> Value {
    json!({"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":steps})
}
fn workflow(steps: Vec<Value>) -> Value {
    json!({"expected_context":context(10,7),"reviewed_prepared":[PREPARED],"batch":batch(steps)})
}
fn invoke(action: &str, input: Value, fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let args = args::parse(
        ["agent", "workflow", action, "--file", "-"]
            .into_iter()
            .map(OsString::from),
    )
    .unwrap();
    run_with_transport(
        args,
        &mut Cursor::new(serde_json::to_vec(&input).unwrap()),
        fake,
    )
}
fn no_ack(fake: &Fake) {
    assert!(fake.requests.iter().all(|r| r["method"] != "operation_ack"));
}

#[test]
fn validate_and_explain_are_offline_and_do_not_claim_future_domain_validation() {
    for action in ["validate", "explain"] {
        let mut fake = Fake::new(vec![]);
        let out = invoke(
            action,
            workflow(vec![apply(), save_after("edit"), status("readback")]),
            &mut fake,
        );
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value["validated"], true);
        assert_eq!(out.value["future_domain_validation"], false);
        assert_eq!(out.value["atomic"], false);
        assert_eq!(out.value["explanation"]["total_steps"], 3);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
        assert!(fake.waits.is_empty());
    }
}

#[test]
fn malformed_envelopes_versions_references_and_budgets_reject_before_host_io() {
    let mut cases = vec![];
    let mut v = workflow(vec![status("read")]);
    v["schema_version"] = json!(1);
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["batch"]["schema_version"] = json!(2);
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["batch"]["steps"][0]["unexpected"] = json!(true);
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["expected_context"]
        .as_object_mut()
        .unwrap()
        .remove("author_cursor");
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["budget"] = json!({"max_duration_ms":0});
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["budget"] = json!({"max_result_bytes":16*1024*1024});
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["budget"] = json!({"max_result_bytes":65*1024*1024});
    cases.push(v);
    let mut v = workflow(vec![status("read")]);
    v["budget"] = json!({"max_duration_ms":1,"default_retry":true});
    cases.push(v);
    cases.push(workflow(vec![save_after("future"), status("future")]));
    for input in cases {
        let mut fake = Fake::new(vec![]);
        let out = invoke("validate", input.clone(), &mut fake);
        assert_eq!(out.exit_code, 2, "{input}: {}", out.value);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
    }
}

#[test]
fn external_review_gate_rejects_prepare_dynamic_handle_and_unchecked_apply() {
    let mut missing = workflow(vec![apply()]);
    missing["reviewed_prepared"] = json!([]);
    let mut bound = apply();
    bound["request"]["request"]
        .as_object_mut()
        .unwrap()
        .remove("prepared");
    bound["bind"] = json!({"/request/prepared":{"step":"read","pointer":"/prepared"}});
    let cases = vec![
        missing,
        workflow(vec![status("read"), bound]),
        workflow(vec![
            json!({"id":"bare","request":{"method":"apply","prepared":PREPARED}}),
        ]),
    ];
    for input in cases {
        let mut fake = Fake::new(vec![]);
        assert_ne!(invoke("run", input, &mut fake).exit_code, 0);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
    }
    let prepare = json!({"id":"prepare","request":{"method":"checked","expected_context":context(10,7),"request":{
        "method":"prepare","command":{"command":"create_folder","parent":{"entry":"project","id":PROJECT},"name":"not admitted"},"label":"unreviewed","expected_revision":7}}});
    let mut fake = Fake::new(vec![]);
    assert_eq!(
        invoke("run", workflow(vec![prepare]), &mut fake).exit_code,
        5
    );
    assert_eq!(fake.selected, 0);
}

#[test]
fn accepted_edit_save_and_read_use_exact_original_after_context_and_preserve_receipts() {
    let edited = accepted();
    let published = saved();
    let read = read_result(context(11, 8));
    let mut fake = Fake::new(vec![
        Ok(edited.clone()),
        Ok(published.clone()),
        Ok(read.clone()),
    ]);
    let out = invoke(
        "run",
        workflow(vec![apply(), save_after("edit"), status("readback")]),
        &mut fake,
    );
    assert_eq!(out.exit_code, 0, "{}", out.value);
    let w = &out.value["workflow"];
    assert_eq!(w["successful_prefix"], 3);
    assert_eq!(w["not_started"], 0);
    assert_eq!(w["continuation_context"], context(11, 8));
    assert_eq!(w["atomic"], false);
    assert_eq!(w["replay_safe"], false);
    assert_eq!(w["steps"][0]["value"]["receipt"], edited["receipt"]);
    assert_eq!(w["steps"][1]["value"]["receipt"], published["receipt"]);
    assert_eq!(w["steps"][2]["value"]["receipt"], read["receipt"]);
    assert_eq!(w["steps"][0]["agent"]["effect"], "accepted_in_session");
    assert_eq!(w["steps"][1]["agent"]["effect"], "published");
    assert_eq!(w["steps"][2]["agent"]["effect"], "not_applicable");
    assert!(
        w["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["agent"].get("result").is_none())
    );
    let ops = fake.operations();
    assert_eq!(ops.len(), 3);
    assert_eq!(ops[0]["expected_context"], context(10, 7));
    assert_eq!(ops[1]["expected_context"], context(11, 7));
    assert_eq!(ops[1]["request"]["expected_revision"], 7);
    assert_eq!(fake.selected, 1);
    assert!(fake.waits.is_empty());
    no_ack(&fake);
}

#[test]
fn concurrent_read_cursor_or_publication_change_stops_without_saving_latest() {
    for ctx in [context(12, 7), context(11, 8)] {
        let changed = read_result(ctx);
        let mut fake = Fake::new(vec![Ok(accepted()), Ok(changed.clone())]);
        let mut later = save_after("edit");
        later["id"] = json!("later_save");
        let out = invoke(
            "run",
            workflow(vec![apply(), status("concurrent_read"), later]),
            &mut fake,
        );
        let w = &out.value["workflow"];
        assert_eq!(out.exit_code, 4, "{}", out.value);
        assert_eq!(w["successful_prefix"], 1);
        assert_eq!(w["not_started"], 1);
        assert_eq!(w["steps"][1]["value"]["receipt"], changed["receipt"]);
        assert_eq!(
            w["steps"][1]["value"]["workflow_error"]["code"],
            "revision_conflict"
        );
        assert_eq!(fake.operations().len(), 2);
        no_ack(&fake);
    }
}

#[test]
fn stale_literal_context_is_not_replaced_or_dispatched() {
    let mut stale = apply();
    stale["request"]["expected_context"] = context(11, 7);
    let mut fake = Fake::new(vec![]);
    let out = invoke("run", workflow(vec![stale, status("later")]), &mut fake);
    assert_eq!(out.exit_code, 4, "{}", out.value);
    assert_eq!(out.value["workflow"]["steps"][0]["dispatched"], false);
    assert_eq!(out.value["workflow"]["not_started"], 1);
    assert!(fake.requests.is_empty());
}

#[test]
fn known_accepted_body_omission_keeps_effect_and_stops_later_save() {
    let mut omitted = accepted();
    omitted["receipt"]["result"]["result_body_omitted"] = json!(true);
    omitted["receipt"]["result"]["wire_error"] = json!("result_body_unavailable");
    let mut fake = Fake::new(vec![Ok(read_result(context(10, 7))), Ok(omitted.clone())]);
    let out = invoke(
        "run",
        workflow(vec![status("first"), apply(), save_after("edit")]),
        &mut fake,
    );
    let w = &out.value["workflow"];
    assert_eq!(out.exit_code, 1);
    assert_eq!(w["successful_prefix"], 1);
    assert_eq!(w["not_started"], 1);
    assert_eq!(w["steps"][1]["value"], omitted);
    assert_eq!(w["steps"][1]["agent"]["effect"], "accepted_in_session");
    assert_eq!(w["steps"][1]["agent"]["delivery"], "body_unavailable");
    assert_eq!(fake.operations().len(), 2);
    no_ack(&fake);
}

#[test]
fn outer_save_body_omission_retains_publication_proof_without_readback_or_ack() {
    let mut omitted = saved();
    omitted["receipt"]["result"]["result_body_omitted"] = json!(true);
    omitted["receipt"]["result"]["wire_error"] = json!("result_body_unavailable");
    let mut fake = Fake::new(vec![Ok(accepted()), Ok(omitted.clone())]);
    let out = invoke(
        "run",
        workflow(vec![apply(), save_after("edit"), status("later")]),
        &mut fake,
    );
    let w = &out.value["workflow"];
    assert_eq!(out.exit_code, 1);
    assert_eq!(w["successful_prefix"], 1);
    assert_eq!(w["not_started"], 1);
    assert_eq!(w["steps"][1]["value"], omitted);
    assert_eq!(w["steps"][1]["agent"]["effect"], "published");
    assert_eq!(w["steps"][1]["agent"]["delivery"], "body_unavailable");
    assert_eq!(fake.operations().len(), 2);
    no_ack(&fake);
}

#[test]
fn pending_unknown_and_transport_loss_observe_only_original_and_never_replay() {
    let pending = json!({"operation":OP_EDIT,"receipt":{"state":"pending"}});
    for (reply, waited, expect_wait) in [
        (
            Ok(json!({"operation":OP_EDIT,"receipt":{"state":"unknown"}})),
            Err(BridgeError::new("unexpected", "no wait")),
            false,
        ),
        (
            Err(BridgeError::new("transport", "write reply lost").with_operation(OP_EDIT.into())),
            Err(BridgeError::new("unexpected", "no wait")),
            false,
        ),
        (Ok(pending.clone()), Ok(pending.clone()), true),
        (
            Ok(pending.clone()),
            Err(BridgeError::new("transport", "wait reply lost")),
            true,
        ),
    ] {
        let mut fake = Fake::new(vec![Ok(read_result(context(10, 7))), reply]);
        fake.waited = waited;
        let out = invoke(
            "run",
            workflow(vec![status("first"), apply(), save_after("edit")]),
            &mut fake,
        );
        let w = &out.value["workflow"];
        assert_eq!(out.exit_code, 7, "{}", out.value);
        assert_eq!(w["successful_prefix"], 1);
        assert_eq!(w["not_started"], 1);
        assert_eq!(w["steps"][1]["agent"]["effect"], "unknown");
        assert_eq!(w["steps"][1]["agent"]["operation"], OP_EDIT);
        assert_eq!(fake.operations().len(), 2);
        assert_eq!(fake.waits.len(), usize::from(expect_wait));
        assert!(fake.waits.iter().all(|x| x == OP_EDIT));
        no_ack(&fake);
    }
}

#[test]
fn acknowledged_summary_retains_known_effect_but_cannot_prove_continuation() {
    let acknowledged = json!({"operation":OP_EDIT,"receipt":{"state":"acknowledged","summary":{
        "state":"completed","command_id":"projectcmd:00000000-0000-4000-8000-000000000009","status":"accepted_in_session"}}});
    let mut fake = Fake::new(vec![Ok(acknowledged.clone())]);
    let out = invoke(
        "run",
        workflow(vec![apply(), save_after("edit")]),
        &mut fake,
    );
    let w = &out.value["workflow"];
    assert_eq!(out.exit_code, 7);
    assert_eq!(w["successful_prefix"], 0);
    assert_eq!(w["not_started"], 1);
    assert_eq!(w["steps"][0]["value"]["receipt"], acknowledged["receipt"]);
    assert_eq!(w["steps"][0]["agent"]["effect"], "accepted_in_session");
    assert_eq!(w["steps"][0]["agent"]["delivery"], "acknowledged_summary");
    assert!(w["steps"][0]["value"].get("continuation_context").is_none());
    assert_eq!(fake.operations().len(), 1);
    no_ack(&fake);
}

#[test]
fn save_prefix_or_revision_not_proven_by_original_receipt_stops_before_readback() {
    let mut wrong_prefix = saved();
    wrong_prefix["receipt"]["result"]["saved_through"]["seq"] = json!(10);
    let mut jumped = saved();
    jumped["receipt"]["result"]["command"]["revision"] = json!(10);
    for (save, code) in [(wrong_prefix, 7), (jumped, 4)] {
        let mut fake = Fake::new(vec![Ok(accepted()), Ok(save.clone())]);
        let out = invoke(
            "run",
            workflow(vec![apply(), save_after("edit"), status("not_started")]),
            &mut fake,
        );
        let w = &out.value["workflow"];
        assert_eq!(out.exit_code, code, "{}", out.value);
        assert_eq!(w["successful_prefix"], 1);
        assert_eq!(w["not_started"], 1);
        assert_eq!(w["steps"][1]["value"]["receipt"], save["receipt"]);
        assert_eq!(fake.operations().len(), 2);
        no_ack(&fake);
    }
}

#[test]
fn accepted_prefix_survives_save_transport_loss_without_readback_replay_or_ack() {
    let edited = accepted();
    let error = BridgeError::new("transport", "original Save reply was lost")
        .with_operation(OP_SAVE.into());
    let mut fake = Fake::new(vec![Ok(edited.clone()), Err(error.clone())]);
    let out = invoke(
        "run",
        workflow(vec![
            apply(),
            save_after("edit"),
            status("readback_not_started"),
        ]),
        &mut fake,
    );
    let w = &out.value["workflow"];
    assert_eq!(out.exit_code, 7);
    assert_eq!(w["successful_prefix"], 1);
    assert_eq!(w["not_started"], 1);
    assert_eq!(w["steps"][0]["value"]["receipt"], edited["receipt"]);
    assert_eq!(w["steps"][0]["agent"]["effect"], "accepted_in_session");
    assert_eq!(w["steps"][1]["value"]["error"], json!(error));
    assert_eq!(w["steps"][1]["agent"]["operation"], OP_SAVE);
    assert_eq!(w["steps"][1]["agent"]["effect"], "unknown");
    assert_eq!(w["steps"][1]["dispatched"], true);
    assert_eq!(fake.operations().len(), 2);
    assert_eq!(fake.operations()[1]["request"]["method"], "save_all");
    assert_eq!(fake.operations()[1]["expected_context"], context(11, 7));
    assert!(fake.waits.is_empty());
    no_ack(&fake);
}

#[test]
fn recovery_only_observes_original_operations_even_when_they_all_succeeded() {
    let original = accepted();
    let unknown = json!({"operation":OP_SAVE,"receipt":{"state":"unknown"}});
    let mut fake = Fake::new(vec![Ok(original.clone()), Ok(unknown.clone())]);
    let out = invoke(
        "recover",
        json!({"operations":[OP_EDIT,OP_SAVE]}),
        &mut fake,
    );
    assert_eq!(out.exit_code, 7);
    let w = &out.value["workflow"];
    assert_eq!(w["continuation_allowed"], false);
    assert_eq!(w["replay_safe"], false);
    assert_eq!(w["observations"][0]["original"], original);
    assert_eq!(w["observations"][1]["original"], unknown);
    assert_eq!(fake.operations().len(), 2);
    assert!(fake.operations().iter().all(|r| r["method"] == "operation"));
    assert!(fake.waits.is_empty());
    no_ack(&fake);
}

#[test]
fn forged_progress_or_checkpoint_never_authorizes_cross_process_dispatch() {
    for extra in [
        "successful_prefix",
        "not_started",
        "dispatched",
        "checkpoint",
        "batch",
        "expected_context",
        "continuation_context",
        "proof_hash",
    ] {
        let mut input = json!({"operations":[OP_EDIT]});
        input[extra] = json!({"trusted":true,"step":2});
        let mut fake = Fake::new(vec![]);
        assert_eq!(invoke("recover", input, &mut fake).exit_code, 2, "{extra}");
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
    }
    for operations in [json!([]), json!([OP_EDIT, OP_EDIT]), json!([7])] {
        let mut fake = Fake::new(vec![]);
        assert_eq!(
            invoke("recover", json!({"operations":operations}), &mut fake).exit_code,
            2
        );
        assert_eq!(fake.selected, 0);
    }
}

#[test]
fn next_complete_result_budget_is_reserved_before_another_dispatch() {
    let preserved = json!({"author_data":"x".repeat(2*1024*1024)});
    let mut fake = Fake::new(vec![Ok(preserved.clone())]);
    let mut input = workflow(vec![
        json!({"id":"first","request":{"method":"state"}}),
        status("later"),
    ]);
    input["budget"] = json!({"max_result_bytes":17*1024*1024});
    let out = invoke("run", input, &mut fake);
    let w = &out.value["workflow"];
    assert_eq!(out.exit_code, 1);
    assert_eq!(w["successful_prefix"], 1);
    assert_eq!(
        w["steps"][0]["value"]["author_data"],
        preserved["author_data"]
    );
    assert_eq!(w["steps"][1]["dispatched"], false);
    assert_eq!(fake.operations().len(), 1);
    no_ack(&fake);
}

#[test]
fn expired_scheduling_budget_does_not_dispatch_the_first_step() {
    let mut fake = Fake::new(vec![]);
    fake.selection_delay = Duration::from_millis(5);
    let mut input = workflow(vec![status("first")]);
    input["budget"] = json!({"max_duration_ms":1});
    let out = invoke("run", input, &mut fake);
    assert_eq!(out.exit_code, 1);
    assert_eq!(out.value["workflow"]["steps"][0]["dispatched"], false);
    assert!(fake.requests.is_empty());
}

#[test]
fn raw_batch_v1_still_allows_explicit_same_host_author_epoch_changes() {
    let mut changed = context(0, 8);
    changed["author_cursor"]["session"] = json!("projectedit:00000000-0000-4000-8000-000000000099");
    let mut fake = Fake::new(vec![
        Ok(read_result(context(10, 7))),
        Ok(read_result(changed.clone())),
    ]);
    let args = args::parse(["batch", "--file", "-"].into_iter().map(OsString::from)).unwrap();
    let body = batch(vec![status("before"), status("explicit_new_epoch")]);
    let out = run_with_transport(
        args,
        &mut Cursor::new(serde_json::to_vec(&body).unwrap()),
        &mut fake,
    );
    assert_eq!(out.exit_code, 0, "{}", out.value);
    assert_eq!(out.value["batch"]["successful_prefix"], 2);
    assert!(out.value.get("workflow").is_none());
    no_ack(&fake);
}

#[cfg(feature = "runtime")]
mod checked_runtime {
    use super::*;

    const RUN: &str = "bprun:00000000-0000-4000-8000-000000000011";
    const OP_START: &str = "00000000-0000-4000-8000-000000000012";

    fn start_step(test_ui: bool) -> Value {
        let intent = if test_ui {
            json!({"intent":"test_ui","asset":ASSET,"expected_revision":7})
        } else {
            json!({"intent":"start","expected_revision":7,"debug":true})
        };
        json!({"id":"start","request":{"method":"checked","expected_context":context(10,7),
            "request":{"method":"runtime","intent":intent}}})
    }

    fn run_selected(input: Value, fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
        let parsed = args::parse(
            [
                "--instance",
                HOST,
                "agent",
                "workflow",
                "run",
                "--file",
                "-",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        run_with_transport(
            parsed,
            &mut Cursor::new(serde_json::to_vec(&input).unwrap()),
            fake,
        )
    }

    #[test]
    fn checked_start_and_test_ui_are_validated_offline_without_runtime_or_host_io() {
        for test_ui in [false, true] {
            let mut fake = Fake::new(vec![]);
            let out = invoke("validate", workflow(vec![start_step(test_ui)]), &mut fake);
            assert_eq!(out.exit_code, 0, "{}", out.value);
            assert_eq!(out.value["future_domain_validation"], false);
            assert_eq!(fake.selected, 0);
            assert!(fake.requests.is_empty());
            assert!(fake.waits.is_empty());
        }
    }

    #[test]
    fn checked_start_requires_the_exact_optional_runtime_capability_before_dispatch() {
        for test_ui in [false, true] {
            let other = if test_ui { "run.start" } else { "run.test_ui" };
            for declared in [
                None,
                Some(json!([])),
                Some(json!([other])),
                Some(json!({"run.start":true})),
            ] {
                let mut fake = Fake::new(vec![]);
                // Advertising an old runtime feature alone must not be treated as
                // proof of the new exact-source Checked start contract.
                fake.capabilities["features"] = json!(["run.start", "run.test_ui"]);
                if let Some(value) = declared {
                    fake.capabilities["optional_checked_runtime"] = value;
                }
                let out = run_selected(
                    workflow(vec![start_step(test_ui), status("later")]),
                    &mut fake,
                );
                assert_eq!(out.exit_code, 5, "{}", out.value);
                assert_eq!(out.value["workflow"]["successful_prefix"], 0);
                assert_eq!(out.value["workflow"]["steps"][0]["dispatched"], false);
                assert_eq!(fake.selected, 1);
                assert_eq!(fake.requests, vec![json!({"method":"agent_capabilities"})]);
                assert!(fake.operations().is_empty());
                assert!(fake.waits.is_empty());
                no_ack(&fake);
            }
        }
    }

    #[test]
    fn declared_checked_start_forwards_original_context_and_intent_without_rebaselining() {
        for test_ui in [false, true] {
            let step = start_step(test_ui);
            let original = completed(
                OP_READ,
                json!({"run":RUN,"state":"running","diagnostics":[]}),
            );
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            fake.capabilities["optional_checked_runtime"] =
                json!([if test_ui { "run.test_ui" } else { "run.start" }]);
            let out = run_selected(workflow(vec![step.clone()]), &mut fake);
            assert_eq!(out.exit_code, 0, "{}", out.value);
            assert_eq!(
                out.value["workflow"]["steps"][0]["value"]["receipt"],
                original["receipt"]
            );
            assert_eq!(fake.operations(), vec![&step["request"]]);
            assert_eq!(fake.requests[0], json!({"method":"agent_capabilities"}));
            assert_eq!(fake.requests[1]["expected_context"], context(10, 7));
            assert_eq!(out.value["workflow"]["runtime_assertions_evaluated"], false);
            assert!(fake.waits.is_empty());
            no_ack(&fake);
        }
    }

    #[test]
    fn published_prefix_survives_start_transport_pending_omission_and_fault_boundaries() {
        let pending = json!({"operation":OP_START,"receipt":{"state":"pending"}});
        let omitted = completed(
            OP_START,
            json!({"run":RUN,"state":"running",
            "result_body_omitted":true,"wire_error":"result_body_unavailable"}),
        );
        let diagnostics = completed(
            OP_START,
            json!({"run":RUN,"state":"running",
            "diagnostics":[{"kind":"host_error","code":"host_fault","message":"original Host failure"}]}),
        );
        let fault = completed(
            OP_START,
            json!({"run":RUN,"state":"running",
            "fault":{"code":"runtime_fault","message":"original VM fault"}}),
        );
        let cases = vec![
            (
                "send reply lost",
                Err(BridgeError::new("transport", "Start reply lost")
                    .with_operation(OP_START.into())),
                Err(BridgeError::new("unexpected", "must not wait")),
                7,
                false,
            ),
            (
                "pending remains pending",
                Ok(pending.clone()),
                Ok(pending.clone()),
                7,
                true,
            ),
            (
                "pending wait lost",
                Ok(pending.clone()),
                Err(BridgeError::new("transport", "original Start wait lost")),
                7,
                true,
            ),
            (
                "known result body omitted",
                Ok(omitted.clone()),
                Err(BridgeError::new("unexpected", "must not wait")),
                1,
                false,
            ),
            (
                "completed with Host diagnostics",
                Ok(diagnostics.clone()),
                Err(BridgeError::new("unexpected", "must not wait")),
                1,
                false,
            ),
            (
                "completed with VM fault",
                Ok(fault.clone()),
                Err(BridgeError::new("unexpected", "must not wait")),
                1,
                false,
            ),
        ];
        for (label, start_result, waited, expected_exit, expect_wait) in cases {
            let edited = accepted();
            let published = saved();
            let mut fake = Fake::new(vec![
                Ok(edited.clone()),
                Ok(published.clone()),
                start_result.clone(),
            ]);
            fake.capabilities["optional_checked_runtime"] = json!(["run.start"]);
            fake.waited = waited;
            let mut start = start_step(false);
            start["request"]
                .as_object_mut()
                .unwrap()
                .remove("expected_context");
            start["request"]["request"]["intent"]["expected_revision"] = json!(8);
            start["bind"] =
                json!({"/expected_context":{"step":"save","pointer":"/continuation_context"}});
            let observe = json!({"id":"observe_not_started","request":{"method":"runtime",
                "intent":{"intent":"observe","run":RUN}}});
            let out = run_selected(
                workflow(vec![apply(), save_after("edit"), start, observe]),
                &mut fake,
            );
            let w = &out.value["workflow"];
            assert_eq!(out.exit_code, expected_exit, "{label}: {}", out.value);
            assert_eq!(w["successful_prefix"], 2, "{label}");
            assert_eq!(w["not_started"], 1, "{label}");
            assert_eq!(
                w["steps"][0]["value"]["receipt"], edited["receipt"],
                "{label}"
            );
            assert_eq!(
                w["steps"][0]["agent"]["effect"], "accepted_in_session",
                "{label}"
            );
            assert_eq!(
                w["steps"][1]["value"]["receipt"], published["receipt"],
                "{label}"
            );
            assert_eq!(w["steps"][1]["agent"]["effect"], "published", "{label}");
            assert_eq!(w["steps"][1]["agent"]["exit_code"], 0, "{label}");
            assert_eq!(w["steps"][2]["dispatched"], true, "{label}");
            assert_eq!(w["steps"][2]["agent"]["operation"], OP_START, "{label}");
            if label == "known result body omitted" {
                assert_eq!(w["steps"][2]["value"]["receipt"], omitted["receipt"]);
                assert_eq!(w["steps"][2]["agent"]["delivery"], "body_unavailable");
            } else if matches!(
                label,
                "completed with Host diagnostics" | "completed with VM fault"
            ) {
                let original = start_result.as_ref().unwrap();
                assert_eq!(w["steps"][2]["value"]["receipt"], original["receipt"]);
                assert_eq!(
                    w["steps"][2]["value"]["workflow_error"]["code"],
                    "runtime_diagnostics"
                );
                // Original runtime transport completion and workflow task success
                // are separate facts; neither may erase the published prefix.
                assert_eq!(w["steps"][2]["agent"]["exit_code"], 0);
                assert_eq!(w["steps"][2]["exit_code"], 1);
            } else {
                assert_eq!(w["steps"][2]["agent"]["effect"], "unknown", "{label}");
            }
            let operations = fake.operations();
            assert_eq!(
                operations.len(),
                3,
                "{label}: no observe, replay or compensation"
            );
            assert_eq!(operations[2]["expected_context"], context(11, 8), "{label}");
            assert_eq!(
                operations[2]["request"]["intent"]["intent"], "start",
                "{label}"
            );
            assert_eq!(fake.waits.len(), usize::from(expect_wait), "{label}");
            assert!(fake.waits.iter().all(|operation| operation == OP_START));
            no_ack(&fake);
        }
    }

    #[test]
    fn checked_existing_run_controls_are_rejected_and_nested_start_shape_stays_strict() {
        for intent in [
            json!({"intent":"pause","run":RUN}),
            json!({"intent":"resume","run":RUN}),
            json!({"intent":"stop","run":RUN}),
            json!({"intent":"observe","run":RUN}),
        ] {
            let step = json!({"id":"control","request":{"method":"checked","expected_context":context(10,7),
                "request":{"method":"runtime","intent":intent}}});
            let mut fake = Fake::new(vec![]);
            assert_eq!(
                invoke("validate", workflow(vec![step]), &mut fake).exit_code,
                2
            );
            assert_eq!(fake.selected, 0);
            assert!(fake.requests.is_empty());
        }
        for malformed in [
            json!({"intent":"start","expected_revision":7,"debug":"yes"}),
            json!({"intent":"start","expected_revision":7,"hidden_override":true}),
            json!({"intent":"test_ui","asset":ASSET,"expected_revision":"latest"}),
        ] {
            let mut step = start_step(false);
            step["request"]["request"]["intent"] = malformed;
            let mut fake = Fake::new(vec![]);
            assert_eq!(
                invoke("validate", workflow(vec![step]), &mut fake).exit_code,
                2
            );
            assert!(fake.requests.is_empty());
        }
    }

    #[test]
    fn named_legacy_run_start_still_rejects_context_and_keeps_original_plain_shape() {
        let parsed = || {
            args::parse(
                ["--instance", HOST, "run", "start"]
                    .into_iter()
                    .map(OsString::from),
            )
            .unwrap()
        };
        let body = json!({"expected_revision":7,"debug":true,"expected_context":context(10,7)});
        let mut fake = Fake::new(vec![]);
        let out = run_with_transport(
            parsed(),
            &mut Cursor::new(serde_json::to_vec(&body).unwrap()),
            &mut fake,
        );
        assert_eq!(out.exit_code, 2);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
        let body = json!({"expected_revision":7,"debug":true});
        let original = completed(OP_READ, json!({"run":RUN,"state":"running"}));
        let mut fake = Fake::new(vec![Ok(original.clone())]);
        let out = run_with_transport(
            parsed(),
            &mut Cursor::new(serde_json::to_vec(&body).unwrap()),
            &mut fake,
        );
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value, original);
        assert_eq!(
            fake.requests,
            vec![
                json!({"method":"runtime","intent":{"intent":"start","expected_revision":7,"debug":true}})
            ]
        );
        no_ack(&fake);
    }
}
