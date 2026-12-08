//! Batch has one existing executor and immutable, explicitly referenced results.
use cell_editor_host::automation::{BridgeError, Instance, Reply, Request, protocol::HostKind};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, ffi::OsString};

struct Fake {
    selected: usize,
    selection_error: Option<BridgeError>,
    requests: Vec<Value>,
    waits: Vec<String>,
    replies: VecDeque<Reply>,
    waited: Reply,
}
impl Fake {
    fn new(replies: Vec<Value>) -> Self {
        Self {
            selected: 0,
            selection_error: None,
            requests: vec![],
            waits: vec![],
            replies: replies.into_iter().map(Ok).collect(),
            waited: Err(BridgeError::new("unexpected", "must not wait")),
        }
    }
}
fn instance() -> Instance {
    Instance {
        schema_id: "cell.automation_instance".into(),
        protocol: 1,
        instance: "batch-host".into(),
        pid: 1,
        started_unix_ms: 1,
        executable: "qa".into(),
        build: "qa".into(),
        socket: "unused".into(),
        host_kind: HostKind::Gui,
        project: None,
        writable: None,
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("batch does not rediscover between steps")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        match &self.selection_error {
            Some(error) => Err(error.clone()),
            None => Ok(instance()),
        }
    }
    fn select_session(&mut self, _: &str) -> Result<Instance, BridgeError> {
        self.selected += 1;
        match &self.selection_error {
            Some(error) => Err(error.clone()),
            None => Ok(instance()),
        }
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        let capabilities = matches!(request.as_request(), Request::Capabilities);
        self.requests
            .push(serde_json::to_value(request.as_request()).unwrap());
        if capabilities {
            Ok(json!({"strict_author_context":true,"checked_request_method":"checked"}))
        } else {
            self.replies
                .pop_front()
                .expect("unexpected extra dispatch or replay")
        }
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waits.push(operation.into());
        self.waited.clone()
    }
}
fn context() -> Value {
    json!({"host_startup":"batch-host","session_generation":4,"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","published_revision":12,"author_cursor":{"session":"projectedit:01a13a2a-0917-75e0-9d36-729bae92ca15","seq":7}})
}
fn complete(operation: &str, result: Value) -> Value {
    json!({"operation":operation,"receipt":{"state":"completed","result":result}})
}
fn spec(steps: Vec<Value>) -> Value {
    json!({"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":steps})
}
fn status(id: &str) -> Value {
    json!({"id":id,"request":{"method":"session_status"}})
}
fn save(id: &str, from: &str) -> Value {
    json!({"id":id,"request":{"method":"save_all"},"bind":{"/expected_context":{"step":from,"pointer":"/receipt/result/context"},"/expected_revision":{"step":from,"pointer":"/receipt/result/context/published_revision"}}})
}
fn run(value: Value, extra: &[&str], fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let mut words = vec!["batch", "--file", "-"];
    words.extend(extra);
    let args = args::parse(words.into_iter().map(OsString::from)).unwrap();
    let bytes = serde_json::to_vec(&value).unwrap();
    run_with_transport(args, &mut bytes.as_slice(), fake)
}

#[test]
fn complete_literal_bad_later_is_rejected_before_selecting_or_writing() {
    let mut fake = Fake::new(vec![]);
    let outcome = run(
        spec(vec![
            json!({"id":"write","request":{"method":"save_all","expected_context":context(),"expected_revision":12}}),
            json!({"id":"bad","request":{"method":"state","extra":true}}),
        ]),
        &[],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(outcome.value["batch"]["status"], "rejected");
    assert_eq!(fake.selected, 0);
    assert!(fake.requests.is_empty());
}

#[test]
fn explicit_dependencies_copy_original_context_revision_and_opaque_plan() {
    let prepared = complete(
        "prepare-operation",
        json!({"prepared":"original-opaque","context":context(),"review":{"unchanged":true}}),
    );
    let input = spec(vec![
        status("read"),
        json!({"id":"prepare","request":{"method":"prepare","command":{"command":"undo"},"label":"review","expected_revision":12},"bind":{"/expected_context":{"step":"read","pointer":"/receipt/result/context"}}}),
        json!({"id":"apply","request":{"method":"apply"},"bind":{"/prepared":{"step":"prepare","pointer":"/receipt/result/prepared"},"/expected_context":{"step":"prepare","pointer":"/receipt/result/context"}}}),
    ]);
    let mut fake = Fake::new(vec![
        complete("read-operation", json!({"context":context()})),
        prepared.clone(),
        json!({"operation":"apply-operation","receipt":{"state":"pending"}}),
    ]);
    fake.waited = Ok(complete(
        "apply-operation",
        json!({"status":"accepted_in_session","revision":12}),
    ));
    let outcome = run(input, &["--session", "exact-startup"], &mut fake);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
    assert_eq!(fake.selected, 1);
    assert_eq!(fake.waits, ["apply-operation"]);
    assert_eq!(outcome.value["batch"]["successful_prefix"], 3);
    assert_eq!(outcome.value["batch"]["steps"][1]["value"], prepared);
    let writes: Vec<_> = fake
        .requests
        .iter()
        .filter(|r| r["method"] == "checked")
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0]["expected_context"], context());
    assert_eq!(writes[0]["request"]["expected_revision"], 12);
    assert_eq!(writes[1]["expected_context"], context());
    assert_eq!(writes[1]["request"]["prepared"], "original-opaque");
    assert_eq!(
        fake.requests
            .iter()
            .filter(|r| r["method"] == "session_status")
            .count(),
        1,
        "no latest-state refresh"
    );
}

#[test]
fn immutable_literals_including_null_cannot_be_replaced_by_bindings() {
    for literal in [context(), Value::Null] {
        let mut fake = Fake::new(vec![]);
        let input = spec(vec![
            status("read"),
            json!({"id":"write","request":{"method":"save_all","expected_context":literal,"expected_revision":12},"bind":{"/expected_context":{"step":"read","pointer":"/receipt/result/context"}}}),
        ]);
        let outcome = run(input, &[], &mut fake);
        assert_eq!(outcome.exit_code, 2);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
    }
}

#[test]
fn gui_rebinding_stops_with_exact_observation_and_prefix_instead_of_writing_new_project() {
    for generation_change in [false, true] {
        let mut foreign = context();
        if generation_change {
            foreign["session_generation"] = json!(5);
        } else {
            foreign["project"] = json!("project:01a13a2a-0917-75e0-9d36-729bae92ca16");
        }
        let changed = complete(
            "changed-query",
            json!({"context":foreign,"catalog":"new binding"}),
        );
        let mut fake = Fake::new(vec![
            complete("first-query", json!({"context":context()})),
            changed.clone(),
        ]);
        let outcome = run(
            spec(vec![
                status("first"),
                status("changed"),
                save("do_not_write", "changed"),
            ]),
            &[],
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 6, "{}", outcome.value);
        assert_eq!(outcome.value["batch"]["successful_prefix"], 1);
        assert_eq!(outcome.value["batch"]["not_started"], 1);
        assert_eq!(outcome.value["batch"]["steps"][1]["value"], changed);
        assert_eq!(
            outcome.value["batch"]["steps"][1]["error"]["operation"],
            "changed-query"
        );
        assert_eq!(fake.selected, 1);
        assert_eq!(fake.requests.len(), 2);
        assert!(fake.waits.is_empty());
    }
}

#[test]
fn author_epoch_change_inside_same_binding_is_allowed_and_user_context_properties_are_not_hunted() {
    let mut next = context();
    next["author_cursor"] =
        json!({"session":"projectedit:01a13a2a-0917-75e0-9d36-729bae92ca16","seq":0});
    let mut misleading = context();
    misleading["project"] = json!("project:01a13a2a-0917-75e0-9d36-729bae92ca17");
    let mut fake = Fake::new(vec![
        json!({"snapshot":{"context":misleading}}),
        complete("first", json!({"context":context()})),
        complete("new-epoch", json!({"context":next})),
        complete("saved", json!({"status":"applied"})),
    ]);
    let outcome = run(
        spec(vec![
            json!({"id":"user_data","request":{"method":"state"}}),
            status("first"),
            status("new_epoch"),
            save("save", "new_epoch"),
        ]),
        &[],
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
    assert_eq!(fake.selected, 1);
    assert_eq!(fake.requests.last().unwrap()["expected_context"], next);
}

#[test]
fn first_unknown_pending_or_known_applied_delivery_failure_stops_without_later_save() {
    for reply in [
        json!({"operation":"original-write","receipt":{"state":"unknown"}}),
        json!({"operation":"original-write","receipt":{"state":"pending"}}),
        complete(
            "original-write",
            json!({"status":"applied","known_core_outcome":true,"result_body_omitted":true,"complete_diff":false,"retry_safe":false,"wire_error":"result_body_unavailable"}),
        ),
    ] {
        let expected = if reply["receipt"]["state"] == "completed" {
            1
        } else {
            7
        };
        let mut fake = Fake::new(vec![
            complete("read", json!({"context":context()})),
            reply.clone(),
        ]);
        let outcome = run(
            spec(vec![
                status("read"),
                save("write", "read"),
                save("not_started", "read"),
            ]),
            &["--no-wait"],
            &mut fake,
        );
        assert_eq!(outcome.exit_code, expected, "{}", outcome.value);
        assert_eq!(outcome.value["batch"]["successful_prefix"], 1);
        assert_eq!(outcome.value["batch"]["not_started"], 1);
        assert_eq!(outcome.value["batch"]["steps"][1]["value"], reply);
        assert_eq!(outcome.value["batch"]["steps"][1]["dispatched"], true);
        assert_eq!(
            fake.requests
                .iter()
                .filter(|r| r["method"] == "checked")
                .count(),
            1
        );
        assert!(fake.waits.is_empty());
    }
}

#[test]
fn missing_reference_or_resolved_unknown_field_stops_before_that_step_and_preserves_prefix() {
    for pointer in ["/receipt/result/missing", "/receipt/result/context"] {
        let request = if pointer.ends_with("missing") {
            json!({"method":"save_all","expected_revision":12})
        } else {
            json!({"method":"save_all","expected_revision":12,"unknown":true})
        };
        let mut fake = Fake::new(vec![complete("read", json!({"context":context()}))]);
        let outcome = run(
            spec(vec![
                status("read"),
                json!({"id":"bad","request":request,"bind":{"/expected_context":{"step":"read","pointer":pointer}}}),
                save("never", "read"),
            ]),
            &[],
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 2, "{}", outcome.value);
        assert_eq!(outcome.value["batch"]["successful_prefix"], 1);
        assert_eq!(outcome.value["batch"]["steps"][1]["dispatched"], false);
        assert_eq!(fake.requests.len(), 1);
    }
}

#[test]
fn transport_loss_keeps_original_reconciliation_target_and_never_replays() {
    let mut fake = Fake::new(vec![]);
    fake.replies
        .push_back(Err(BridgeError::new("transport", "lost")));
    let input = spec(vec![
        json!({"id":"reconcile","request":{"method":"recovery_reconcile","expected_context":context(),"operation":"original-save"}}),
        json!({"id":"never","request":{"method":"state"}}),
    ]);
    let outcome = run(input, &[], &mut fake);
    assert_eq!(outcome.exit_code, 7, "{}", outcome.value);
    assert_eq!(
        outcome.value["batch"]["steps"][0]["value"]["error"]["operation"],
        "original-save"
    );
    assert_eq!(fake.requests.len(), 2);
    assert!(fake.waits.is_empty());
}

#[test]
fn batch_explicit_ack_can_reference_prior_operation_without_replacing_its_complete_value() {
    let original = complete(
        "original-read",
        json!({"context":context(),"complete_snapshot":{"author_data":[1,2,3]}}),
    );
    for reply in [
        Ok(json!({"operation":"original-read","acknowledged":true,"session_generation":4})),
        Err(BridgeError::new("transport", "ack reply lost")),
    ] {
        let succeeds = reply.is_ok();
        let mut fake = Fake::new(vec![original.clone()]);
        fake.replies.push_back(reply);
        let input = spec(vec![
            status("read"),
            json!({"id":"explicit_ack","request":{"method":"operation_ack"},"bind":{"/operation":{"step":"read","pointer":"/operation"}}}),
        ]);
        let outcome = run(input, &[], &mut fake);
        assert_eq!(
            outcome.exit_code,
            if succeeds { 0 } else { 7 },
            "{}",
            outcome.value
        );
        assert_eq!(outcome.value["batch"]["steps"][0]["value"], original);
        assert_eq!(
            outcome.value["batch"]["successful_prefix"],
            if succeeds { 2 } else { 1 }
        );
        assert_eq!(
            fake.requests,
            vec![
                json!({"method":"session_status"}),
                json!({"method":"operation_ack","operation":"original-read"})
            ]
        );
        if succeeds {
            assert_eq!(
                outcome.value["batch"]["steps"][1]["value"]["acknowledged"],
                true
            );
        } else {
            assert_eq!(
                outcome.value["batch"]["steps"][1]["value"]["error"]["operation"],
                "original-read"
            );
        }
        assert!(fake.waits.is_empty());
    }
    let mut fake = Fake::new(vec![]);
    fake.selection_error = Some(BridgeError::new("instance_unavailable", "host disappeared"));
    let input = spec(vec![
        json!({"id":"ack","request":{"method":"operation_ack","operation":"already-observed"}}),
    ]);
    let outcome = run(input, &[], &mut fake);
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(
        outcome.value["batch"]["steps"][0]["value"]["error"]["operation"],
        "already-observed"
    );
    assert!(fake.requests.is_empty());
}

#[test]
fn batch_publication_uses_explicit_original_context_and_stops_on_delivery_failure() {
    let report = json!({"status":"failed","source_policy":"saved_published","build":{"status":"completed","report":{"content_id":"built"}},"delivery":{"status":"failed"}});
    let mut fake = Fake::new(vec![
        complete("source", json!({"context":context()})),
        complete("publication", report.clone()),
    ]);
    let input = spec(vec![
        status("source"),
        json!({"id":"publish","request":{"method":"publish_saved","profile":"web.raster","output":{"path":"/Volumes/App/codex/Cell-editor-cli/c5a/batch.cellapp","overwrite":false}},"bind":{"/expected_context":{"step":"source","pointer":"/receipt/result/context"},"/expected_revision":{"step":"source","pointer":"/receipt/result/context/published_revision"}}}),
        save("do_not_save", "source"),
    ]);
    let outcome = run(input, &[], &mut fake);
    assert_eq!(outcome.exit_code, 1, "{}", outcome.value);
    assert_eq!(outcome.value["batch"]["successful_prefix"], 1);
    assert_eq!(
        outcome.value["batch"]["steps"][1]["value"]["receipt"]["result"],
        report
    );
    assert_eq!(fake.requests.last().unwrap()["expected_context"], context());
    assert_eq!(
        fake.requests.last().unwrap()["request"]["method"],
        "publish_saved"
    );
    assert_eq!(
        fake.requests
            .iter()
            .filter(|request| request["method"] == "checked")
            .count(),
        1
    );
}

#[test]
fn batch_import_apply_preserves_original_plan_context_and_gui_lifecycle_is_last_only() {
    let mut fake = Fake::new(vec![
        complete("source", json!({"context":context()})),
        complete(
            "prepare",
            json!({"prepared":"original-package-plan","context":context(),"review":{"complete_diff":true}}),
        ),
        complete(
            "apply",
            json!({"status":"accepted_in_session","diff":{"complete":true}}),
        ),
    ]);
    let input = spec(vec![
        status("source"),
        json!({"id":"prepare","request":{"method":"resource_package_prepare","path":"/Volumes/App/codex/Cell-editor-cli/c5b/not-read.cellpack","destination":{"entry":"project","id":context()["project"]},"expected_revision":12},"bind":{"/expected_context":{"step":"source","pointer":"/receipt/result/context"}}}),
        json!({"id":"apply","request":{"method":"apply"},"bind":{"/prepared":{"step":"prepare","pointer":"/receipt/result/prepared"},"/expected_context":{"step":"prepare","pointer":"/receipt/result/context"}}}),
    ]);
    let outcome = run(input, &[], &mut fake);
    assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
    assert_eq!(
        fake.requests.last().unwrap()["request"]["prepared"],
        "original-package-plan"
    );
    assert_eq!(fake.requests.last().unwrap()["expected_context"], context());
    let lifecycle = json!({"id":"open","request":{"method":"project","intent":{"intent":"open","locator":{"kind":"desktop_path","value":"/Volumes/App/codex/Cell-editor-cli/c5b/Open.cell"},"access":"read_only","expected_session_generation":4}}});
    let mut fake = Fake::new(vec![]);
    let outcome = run(spec(vec![lifecycle, status("after")]), &[], &mut fake);
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(fake.selected, 0);
    assert!(fake.requests.is_empty());
}
