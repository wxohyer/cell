//! Runtime admission and original receipt/lease forwarding; no second runtime.
use cell_editor_host::automation::{BridgeError, Instance, Reply};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::json;
use std::{
    ffi::OsString,
    io::{self, Read},
};

struct Forbidden;
impl Transport for Forbidden {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("no discovery")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        panic!("no Provider/connection")
    }
    fn request(&mut self, _: &Instance, _: ReadRequest) -> Reply {
        panic!("no dispatch")
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("no wait")
    }
}
struct Unread;
impl Read for Unread {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("body must remain unread")
    }
}
fn parse(words: &[&str]) -> args::CliArgs {
    args::parse(words.iter().map(OsString::from)).unwrap()
}

#[test]
fn named_runtime_feature_and_target_checks_precede_input_or_connection() {
    // Bypass the argument parser to check the injectable library boundary too.
    let mut parsed = parse(&["request"]);
    parsed.command = args::Command::Run {
        action: args::RunCommand::Stop,
    };
    parsed.project =
        Some("/Volumes/App/codex/Cell-editor-cli/c6-prep/no-source/Project.cell".into());
    assert_eq!(
        run_with_transport(parsed, &mut Unread, &mut Forbidden).exit_code,
        5
    );
    for words in [
        vec!["run", "start"],
        vec!["--project", "P.cell", "run", "observe"],
        vec!["--instance", "gui", "run", "graph-trial"],
    ] {
        assert_eq!(
            args::parse(words.into_iter().map(OsString::from))
                .unwrap_err()
                .exit_code(),
            5
        );
    }
}

#[cfg(not(feature = "runtime"))]
#[test]
fn disabled_runtime_raw_and_batch_are_closed_before_selection() {
    let raw = json!({"method":"runtime","intent":{"intent":"observe","run":null}});
    let bytes = serde_json::to_vec(&raw).unwrap();
    assert_eq!(
        run_with_transport(
            parse(&["--session", "old", "request"]),
            &mut bytes.as_slice(),
            &mut Forbidden
        )
        .exit_code,
        5
    );
    let batch = json!({"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"run","request":raw}]});
    let bytes = serde_json::to_vec(&batch).unwrap();
    assert_eq!(
        run_with_transport(
            parse(&["--session", "old", "batch", "--file", "-"]),
            &mut bytes.as_slice(),
            &mut Forbidden
        )
        .exit_code,
        5
    );
    for words in [
        vec!["--session", "x", "run", "start"],
        vec!["--instance", "g", "runtime", "debug"],
        vec!["--session", "x", "function-package", "execution", "grant"],
    ] {
        assert_eq!(
            args::parse(words.into_iter().map(OsString::from))
                .unwrap_err()
                .exit_code(),
            5
        );
    }
}

#[cfg(feature = "runtime")]
mod enabled {
    use super::*;
    use cell_editor_host::automation::{HostKind, Request};
    use serde_json::Value;
    use std::collections::VecDeque;
    const UUID: &str = "01a13a2a-0917-75e0-9d36-729bae92ca15";
    fn id(prefix: &str) -> String {
        format!("{prefix}:{UUID}")
    }
    fn context() -> Value {
        json!({"host_startup":"live","session_generation":1,"project":id("project"),"published_revision":12,"author_cursor":{"session":id("projectedit"),"seq":7}})
    }
    fn run_id() -> Value {
        json!(id("bprun"))
    }
    fn owner() -> Value {
        json!({"run":run_id(),"owner":id("bpowner"),"generation":3})
    }
    fn instance_ref() -> Value {
        json!({"owner":owner(),"instance":id("bpinstance"),"generation":4})
    }
    fn debug_lease() -> Value {
        json!({"task":{"instance":instance_ref(),"task":id("bptask"),"generation":5},"invocation":id("bpinvocation"),"pause_generation":6,"query_epoch":7,"host_generation":8,"core_pause_generation":null})
    }
    fn trial() -> Value {
        json!({"project":id("project"),"asset":id("asset"),"project_revision":12,"document_revision":2,"definition":id("bpdefinition"),"graph":id("bpgraph"),"selected":null})
    }
    fn complete(operation: &str, result: Value) -> Value {
        json!({"operation":operation,"receipt":{"state":"completed","result":result}})
    }
    struct Fake {
        selects: usize,
        requests: Vec<Value>,
        waits: Vec<String>,
        replies: VecDeque<Reply>,
        waited: Reply,
        kind: HostKind,
    }
    impl Fake {
        fn new(replies: Vec<Value>) -> Self {
            Self {
                selects: 0,
                requests: vec![],
                waits: vec![],
                replies: replies.into_iter().map(Ok).collect(),
                waited: Err(BridgeError::new("unexpected", "no wait")),
                kind: HostKind::HeadlessSession,
            }
        }
    }
    impl Transport for Fake {
        fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
            panic!("no discovery/fallback")
        }
        fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
            self.selects += 1;
            Ok(Instance {
                schema_id: "cell.automation_instance".into(),
                protocol: 1,
                instance: "live".into(),
                pid: 1,
                started_unix_ms: 1,
                executable: "qa".into(),
                build: "qa".into(),
                socket: "unused".into(),
                host_kind: self.kind,
                project: Some(id("project").parse().unwrap()),
                writable: Some(true),
            })
        }
        fn select_session(&mut self, selected: &str) -> Result<Instance, BridgeError> {
            assert_eq!(selected, "live");
            self.select_instance(None)
        }
        fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
            let caps = matches!(request.as_request(), Request::Capabilities);
            self.requests
                .push(serde_json::to_value(request.as_request()).unwrap());
            if caps {
                Ok(json!({"strict_author_context":true,"checked_request_method":"checked"}))
            } else {
                self.replies
                    .pop_front()
                    .expect("no replay or implicit operation")
            }
        }
        fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
            self.waits.push(operation.into());
            self.waited.clone()
        }
    }
    fn execute(
        words: &[&str],
        body: Value,
        fake: &mut Fake,
    ) -> cell_editor_cli::output::CliOutcome {
        let bytes = serde_json::to_vec(&body).unwrap();
        run_with_transport(parse(words), &mut bytes.as_slice(), fake)
    }
    #[test]
    fn named_run_controls_forward_only_original_intent_parameters() {
        for (name, body, intent) in [
            (
                "start",
                json!({"expected_revision":12,"debug":true}),
                "start",
            ),
            (
                "test-ui",
                json!({"asset":id("asset"),"expected_revision":12}),
                "test_ui",
            ),
            ("observe", json!({"run":null}), "observe"),
            ("pause", json!({"run":run_id()}), "pause"),
            ("resume", json!({"run":run_id()}), "resume"),
            ("stop", json!({"run":run_id()}), "stop"),
            ("cancel-start", json!({"sequence":19}), "cancel_start"),
        ] {
            let reply = complete(
                "original-operation",
                json!({"run":run_id(),"state":"paused"}),
            );
            let mut fake = Fake::new(vec![reply.clone()]);
            let result = execute(&["--session", "live", "run", name], body.clone(), &mut fake);
            assert_eq!(result.exit_code, 0, "{name}");
            assert_eq!(result.value, reply);
            let mut expected = body;
            expected["intent"] = json!(intent);
            assert_eq!(
                fake.requests,
                vec![json!({"method":"runtime","intent":expected})]
            );
            assert_eq!(fake.selects, 1);
            assert!(fake.waits.is_empty());
        }
    }
    #[test]
    fn accidental_author_context_and_missing_nullable_run_are_never_filled_or_dropped() {
        for (words, body) in [
            (vec!["run", "observe"], json!({})),
            (
                vec!["run", "stop"],
                json!({"run":run_id(),"expected_context":context()}),
            ),
            (
                vec!["request"],
                json!({"method":"runtime","expected_context":context(),"intent":{"intent":"stop","run":run_id()}}),
            ),
            (
                vec!["request"],
                json!({"method":"checked","expected_context":context(),"request":{"method":"runtime","intent":{"intent":"stop","run":run_id()}}}),
            ),
            (
                vec!["run", "start"],
                json!({"expected_revision":12,"unknown":true}),
            ),
        ] {
            let mut words_with_target = vec!["--session", "live"];
            words_with_target.extend(words);
            let mut fake = Fake::new(vec![]);
            assert_eq!(execute(&words_with_target, body, &mut fake).exit_code, 2);
            assert_eq!(fake.selects, 0);
            assert!(fake.requests.is_empty());
        }
    }
    #[test]
    fn author_edit_source_stale_observation_does_not_rebind_stop_or_pause() {
        let stale = complete(
            "observe-original",
            json!({"run":run_id(),"state":"running","source_stale":true,"source":{"published_revision":12,"author_cursor":{"seq":7}}}),
        );
        let mut fake = Fake::new(vec![
            stale.clone(),
            complete("pause-original", json!({"state":"paused"})),
            complete("stop-original", json!({"state":"stopped"})),
        ]);
        let observed = execute(
            &["--session", "live", "run", "observe"],
            json!({"run":run_id()}),
            &mut fake,
        );
        assert_eq!(observed.value, stale);
        for command in ["pause", "stop"] {
            assert_eq!(
                execute(
                    &["--session", "live", "run", command],
                    json!({"run":run_id()}),
                    &mut fake
                )
                .exit_code,
                0
            );
        }
        assert_eq!(fake.requests.len(), 3);
        for request in fake.requests {
            assert_eq!(request["method"], "runtime");
            assert_eq!(request["intent"]["run"], run_id());
            assert!(request.get("expected_context").is_none());
        }
    }
    #[test]
    fn runtime_ui_and_debug_preserve_exact_owner_object_and_private_lease() {
        let target = json!({"owner":owner(),"kind":"ui_widget","object":id("bpruntimeobject"),"generation":9});
        let ui = json!({"intent":"ui_perform","owner":owner(),"expected_generation":"opaque-layout:focus","target":target,"action":{"action":"set_text","value":"runtime input"}});
        let control =
            json!({"action":"frames","lease":debug_lease(),"frames":3,"values":8,"bytes":8192});
        let mut fake = Fake::new(vec![
            complete("ui-original", json!({})),
            complete("debug-original", json!({})),
        ]);
        assert_eq!(
            execute(
                &["--session", "live", "runtime", "ui"],
                json!({"intent":ui}),
                &mut fake
            )
            .exit_code,
            0
        );
        assert_eq!(
            execute(
                &["--session", "live", "runtime", "debug"],
                json!({"control":control}),
                &mut fake
            )
            .exit_code,
            0
        );
        assert_eq!(fake.requests[0], json!({"method":"runtime","intent":ui}));
        assert_eq!(
            fake.requests[1],
            json!({"method":"runtime","intent":{"intent":"debug","control":control}})
        );
        let mut bad = debug_lease();
        bad.as_object_mut().unwrap().remove("core_pause_generation");
        let mut rejected = Fake::new(vec![]);
        assert_eq!(
            execute(
                &["--session", "live", "runtime", "debug"],
                json!({"control":{"action":"continue","lease":bad}}),
                &mut rejected
            )
            .exit_code,
            2
        );
        assert_eq!(rejected.selects, 0);
        let mut bad_ui = ui;
        bad_ui["target"]["owner"]["generation"] = json!(99);
        assert_ne!(
            execute(
                &["--session", "live", "runtime", "ui"],
                json!({"intent":bad_ui}),
                &mut rejected
            )
            .exit_code,
            0
        );
        assert_eq!(rejected.selects, 0);
    }
    #[test]
    fn trial_is_exact_checked_headless_selection_with_required_nullable_node() {
        let reply = complete("trial-original", json!({"run":run_id()}));
        let mut fake = Fake::new(vec![reply.clone()]);
        let body = json!({"expected_context":context(),"selection":trial()});
        assert_eq!(
            execute(
                &["--session", "live", "run", "graph-trial"],
                body.clone(),
                &mut fake
            )
            .value,
            reply
        );
        assert_eq!(
            fake.requests[1],
            json!({"method":"checked","expected_context":context(),"request":{"method":"headless_graph_trial","selection":trial()}})
        );
        let mut missing = trial();
        missing.as_object_mut().unwrap().remove("selected");
        let mut extra = trial();
        extra["extra"] = json!(true);
        for selection in [missing, extra] {
            let mut rejected = Fake::new(vec![]);
            assert_eq!(
                execute(
                    &["--session", "live", "run", "graph-trial"],
                    json!({"expected_context":context(),"selection":selection}),
                    &mut rejected
                )
                .exit_code,
                2
            );
            assert_eq!(rejected.selects, 0);
        }
        let mut gui = Fake::new(vec![]);
        gui.kind = HostKind::Gui;
        assert_eq!(
            execute(&["--session", "live", "run", "graph-trial"], body, &mut gui).exit_code,
            5
        );
        assert!(gui.requests.is_empty());
        let mut raw_gui = Fake::new(vec![]);
        assert_eq!(execute(&["--instance","gui","request"],json!({"method":"headless_graph_trial","expected_context":context(),"selection":trial()}),&mut raw_gui).exit_code,5);
        assert_eq!(raw_gui.selects, 0);
    }
    #[test]
    fn explicit_package_permission_keeps_original_source_and_does_not_auto_grant_imports() {
        for grant in [true, false] {
            let body = json!({"project":id("project"),"session_generation":3,"expected_revision":12,"source":{"project":UUID,"asset":UUID,"revision":UUID},"package_digest":format!("sha256:{}","a".repeat(64))});
            let mut fake = Fake::new(vec![complete(
                "permission-original",
                json!({"granted":grant}),
            )]);
            assert_eq!(
                execute(
                    &[
                        "--session",
                        "live",
                        "function-package",
                        "execution",
                        if grant { "grant" } else { "revoke" }
                    ],
                    body.clone(),
                    &mut fake
                )
                .exit_code,
                0
            );
            let mut expected = body;
            expected["action"] = json!(if grant { "grant" } else { "revoke" });
            assert_eq!(
                fake.requests,
                vec![json!({"method":"function_package_execution","intent":expected})]
            );
        }
    }
    #[test]
    fn malformed_package_permission_and_unadvertised_internal_controls_fail_before_selection() {
        let selection = serde_json::from_value::<
            cell_editor_host::automation::runtime_protocol::HeadlessTrialSelection,
        >(trial())
        .unwrap();
        let internal = Request::Runtime {
            intent: cell_editor_host::automation::RuntimeIntent::HeadlessGraphTrial { selection },
        };
        assert_eq!(
            ReadRequest::try_from(internal).unwrap_err().code,
            "unsupported"
        );
        for request in [
            json!({"method":"function_package_execution","intent":{"action":"grant","project":id("project"),"session_generation":3,"expected_revision":12,"source":{"project":UUID,"asset":UUID,"revision":UUID},"package_digest":format!("sha256:{}","A".repeat(64))}}),
            json!({"method":"runtime","intent":{"intent":"headless_graph_trial","selection":trial()}}),
            json!({"method":"runtime","intent":{"intent":"debug","control":{"action":"authorize_readback","run":run_id(),"host_generation":null}}}),
        ] {
            let mut fake = Fake::new(vec![]);
            assert_eq!(
                execute(&["--session", "live", "request"], request, &mut fake).exit_code,
                2
            );
            assert_eq!(fake.selects, 0);
            assert!(fake.requests.is_empty());
        }
    }

    #[test]
    fn pending_wait_loss_and_typed_fault_preserve_original_operation_and_proof() {
        let pending = json!({"operation":"original-run-start","receipt":{"state":"pending"}});
        let mut fake = Fake::new(vec![pending.clone()]);
        fake.waited = Err(BridgeError::new("transport", "reply lost"));
        let result = execute(
            &["--session", "live", "run", "start"],
            json!({"expected_revision":12}),
            &mut fake,
        );
        assert_eq!(result.exit_code, 7);
        assert_eq!(result.value["error"]["operation"], "original-run-start");
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(fake.waits, vec!["original-run-start"]);
        let fault = complete(
            "fault-original",
            json!({"status":"failed","fault":{"code":"runtime_fault","stage":"library_advance","tick_attempted":true,"partial_tick":{"executed":4,"remaining":1}},"retry_safe":false}),
        );
        let mut fake = Fake::new(vec![fault.clone()]);
        let result = execute(
            &["--session", "live", "run", "observe"],
            json!({"run":run_id()}),
            &mut fake,
        );
        assert_eq!(result.exit_code, 1);
        assert_eq!(result.value, fault);
        let mut fake = Fake::new(vec![pending.clone()]);
        let result = execute(
            &["--session", "live", "run", "start", "--no-wait"],
            json!({"expected_revision":12}),
            &mut fake,
        );
        assert_eq!(result.exit_code, 7);
        assert_eq!(result.value, pending);
        assert!(fake.waits.is_empty());
    }
    #[test]
    fn batch_runtime_uses_explicit_prior_run_and_stops_on_original_uncertainty() {
        let started = complete("start-original", json!({"run":run_id(),"state":"running"}));
        let unknown = json!({"operation":"stop-original","receipt":{"state":"unknown"}});
        let batch = json!({"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[
            {"id":"start","request":{"method":"runtime","intent":{"intent":"start","expected_revision":12}}},
            {"id":"stop","request":{"method":"runtime","intent":{"intent":"stop"}},"bind":{"/intent/run":{"step":"start","pointer":"/receipt/result/run"}}},
            {"id":"save","request":{"method":"save_all","expected_context":context(),"expected_revision":12}}
        ]});
        let mut fake = Fake::new(vec![started.clone(), unknown.clone()]);
        let result = execute(
            &["--session", "live", "batch", "--file", "-"],
            batch,
            &mut fake,
        );
        assert_eq!(result.exit_code, 7);
        assert_eq!(result.value["batch"]["successful_prefix"], 1);
        assert_eq!(result.value["batch"]["steps"][0]["value"], started);
        assert_eq!(result.value["batch"]["steps"][1]["value"], unknown);
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(fake.requests[1]["intent"]["run"], run_id());
    }
    #[test]
    fn raw_runtime_project_and_trial_templates_reject_before_provider_selection() {
        for body in [
            json!({"method":"runtime","intent":{"intent":"observe","run":null}}),
            json!({"method":"function_package_execution","intent":{"action":"grant","project":id("project"),"session_generation":3,"expected_revision":12,"source":{"project":UUID,"asset":UUID,"revision":UUID},"package_digest":format!("sha256:{}","a".repeat(64))}}),
        ] {
            let mut fake = Fake::new(vec![]);
            assert_eq!(
                execute(
                    &[
                        "--project",
                        "/Volumes/App/codex/Cell-editor-cli/c6-prep/no-source/Project.cell",
                        "request"
                    ],
                    body,
                    &mut fake
                )
                .exit_code,
                5
            );
            assert_eq!(fake.selects, 0);
        }
        let batch = json!({"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"read","request":{"method":"state"}},{"id":"trial","request":{"method":"headless_graph_trial","selection":trial()},"bind":{"/expected_context":{"step":"read","pointer":"/context"}}}]});
        let mut fake = Fake::new(vec![]);
        assert_eq!(
            execute(
                &["--instance", "gui", "batch", "--file", "-"],
                batch,
                &mut fake
            )
            .exit_code,
            5
        );
        assert_eq!(fake.selects, 0);
    }
}
