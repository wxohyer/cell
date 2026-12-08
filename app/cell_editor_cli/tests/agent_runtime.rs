//! Real CLI codecs/observer orchestration with an injected transport. These
//! tests do not establish VM scheduling, pixels, audio or live Host behavior.
use cell_editor_host::automation::{BridgeError, Instance, Reply};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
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
        panic!("no Host or Provider")
    }
    fn request(&mut self, _: &Instance, _: ReadRequest) -> Reply {
        panic!("no dispatch")
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("no wait")
    }
}
struct PanicReader;
impl Read for PanicReader {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("input must remain unread")
    }
}
fn parse(words: &[&str]) -> args::CliArgs {
    args::parse(words.iter().map(OsString::from)).unwrap()
}

#[cfg(not(feature = "runtime"))]
#[test]
fn disabled_agent_observers_reject_before_stdin_target_selection_or_provider_io() {
    for words in [
        vec!["agent", "observe"],
        vec!["agent", "run", "check"],
        vec!["--instance", "original", "agent", "observe"],
        vec!["--project", "/must-not-open.cell", "agent", "run", "check"],
    ] {
        let out = run_with_transport(parse(&words), &mut PanicReader, &mut Forbidden);
        assert_eq!(out.exit_code, 5, "{}", out.value);
    }
}

#[cfg(feature = "runtime")]
mod enabled {
    use super::*;
    use cell_editor_host::automation::HostKind;
    use serde_json::{Value, json};
    use std::{collections::VecDeque, io::Cursor, time::Duration};

    const HOST: &str = "00000000-0000-4000-8000-000000000001";
    const RUN: &str = "bprun:00000000-0000-4000-8000-000000000002";
    const PROJECT: &str = "project:00000000-0000-4000-8000-000000000003";
    const ASSET: &str = "asset:00000000-0000-4000-8000-000000000004";
    const OP: &str = "00000000-0000-4000-8000-000000000005";
    const EPOCH: &str = "00000000-0000-4000-8000-000000000006";
    const OTHER: &str = "00000000-0000-4000-8000-000000000099";

    fn id(prefix: &str, n: u64) -> String {
        format!("{prefix}:00000000-0000-4000-8000-{n:012}")
    }
    fn owner() -> Value {
        json!({"run":RUN,"owner":id("bpowner",7),"generation":3})
    }
    fn target() -> Value {
        json!({"owner":owner(),"kind":"ui_widget","object":id("bpruntimeobject",8),"generation":5})
    }
    fn context() -> Value {
        json!({"host_startup":HOST,"session_generation":2,"project":PROJECT,
        "published_revision":7,"author_cursor":{"session":id("projectedit",9),"seq":11}})
    }
    fn record(sequence: u64, channel: &str, text: &str) -> Value {
        json!({"sequence":sequence,"scope":{"run":RUN,"owner":owner(),
            "instance":{"owner":owner(),"instance":id("bpinstance",10),"generation":4},
            "invocation":id("bpinvocation",11),"task":id("bptask",12)},
            "call":{"invocation":id("bpinvocation",11),"frame":id("bpframe",13),"node":"original-print-node","ordinal":sequence},
            "source":{"project":PROJECT,"asset":ASSET,"definition":id("bpdefinition",14),"graph":id("bpgraph",15),"node":null,"pin":null,"port":null},
            "channel":channel,"text":text})
    }
    fn window(records: Vec<Value>, next: u64, dropped: u64, saturated: bool) -> Value {
        let retained_bytes: usize = records
            .iter()
            .map(|r| serde_json::to_vec(r).unwrap().len())
            .sum();
        let first = records
            .first()
            .map_or(next, |r| r["sequence"].as_u64().unwrap());
        json!({"schema_id":"cell.run_output_window","schema_version":1,"run":RUN,"epoch":EPOCH,
            "first_sequence":first,"next_sequence":next,"dropped":dropped,"saturated":saturated,"retained_bytes":retained_bytes,"records":records})
    }
    fn observation_with_window(window: Value) -> Value {
        json!({"operation":OP,"session_generation":2,"receipt":{"state":"completed","result":{
            "run":RUN,"state":"running","source_stale":false,"active_seconds":0.125,"owners":[],"ui":[],
            "faulted_instances":0,"fault":null,"diagnostics_total":0,"diagnostics":[],"host_diagnostic_present":false,"post_stop_observe_supported":true,
            "frozen_source":{"policy":"ConfirmedAuthor","project":PROJECT,"published_revision":7,"author_cursor":context()["author_cursor"],"fingerprint":format!("blob:{}","1".repeat(64)),"asset_count":1,"root_asset":ASSET},
            "output_window":window}}})
    }
    fn observation(records: Vec<Value>) -> Value {
        let next = records
            .last()
            .map_or(0, |r| r["sequence"].as_u64().unwrap() + 1);
        observation_with_window(window(records, next, 0, false))
    }
    fn payload(v: &Value) -> &Value {
        &v["receipt"]["result"]
    }
    fn input() -> Value {
        json!({"run":RUN})
    }
    fn check(assertions: Vec<Value>) -> Value {
        json!({"run":RUN,"assertions":assertions,
        "budget":{"max_observations":1,"max_duration_ms":0,"interval_ms":1}})
    }
    fn cursor(next_output: u64, next_diagnostic: u64) -> Value {
        json!({"host_startup":HOST,"session_generation":2,"project":PROJECT,"fingerprint":format!("blob:{}","1".repeat(64)),
            "run":RUN,"epoch":EPOCH,"next_output":next_output,"next_diagnostic":next_diagnostic})
    }
    struct Fake {
        replies: VecDeque<Reply>,
        requests: Vec<Value>,
        selected: usize,
        waits: Vec<String>,
        waited: Reply,
        delays: VecDeque<Duration>,
    }
    impl Fake {
        fn new(replies: Vec<Reply>) -> Self {
            Self {
                replies: replies.into(),
                requests: vec![],
                selected: 0,
                waits: vec![],
                waited: Err(BridgeError::new("unexpected", "no wait configured")),
                delays: VecDeque::new(),
            }
        }
    }
    impl Transport for Fake {
        fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
            panic!("never rediscover another Run")
        }
        fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
            self.selected += 1;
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
        fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
            self.requests
                .push(serde_json::to_value(request.into_request()).unwrap());
            if let Some(delay) = self.delays.pop_front() {
                std::thread::sleep(delay);
            }
            self.replies
                .pop_front()
                .expect("unexpected Start/Stop/ACK/grant/replay or excessive observation")
        }
        fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
            self.waits.push(operation.into());
            self.waited.clone()
        }
    }
    fn invoke(checking: bool, body: Value, fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
        let words = if checking {
            vec!["--instance", HOST, "agent", "run", "check"]
        } else {
            vec!["--instance", HOST, "agent", "observe"]
        };
        run_with_transport(
            parse(&words),
            &mut Cursor::new(serde_json::to_vec(&body).unwrap()),
            fake,
        )
    }
    fn only_reads(fake: &Fake) {
        assert!(fake.requests.iter().all(|r| r["method"] == "runtime"
            && matches!(
                r["intent"]["intent"].as_str(),
                Some("observe" | "ui_observe")
            )));
    }
    fn diagnostic() -> Value {
        json!({"kind":"host","message_redacted":true,"library_error":{"kind":"trap","code":"ORIGINAL_LIBRARY_TRAP","message_redacted":true,"field_redacted":true,"source":null},"scope":null,"source":null})
    }

    #[test]
    fn no_explicit_host_or_independent_project_rejects_before_reading_stdin() {
        for words in [
            vec!["agent", "observe"],
            vec!["agent", "run", "check"],
            vec!["--project", "/must-not-open.cell", "agent", "observe"],
        ] {
            let out = run_with_transport(parse(&words), &mut PanicReader, &mut Forbidden);
            assert_eq!(out.exit_code, 5, "{}", out.value);
        }
    }

    #[test]
    fn strict_inputs_and_explicit_check_predicates_reject_before_host_io() {
        let mut inputs = vec![
            json!({"run":null}),
            json!({"run":RUN,"unknown":true}),
            check(vec![]),
        ];
        let mut v = check(vec![json!({"kind":"severity","equals":"error"})]);
        inputs.push(v.clone());
        v = check(vec![json!({"kind":"state","equals":"running"})]);
        v["budget"]["max_observations"] = json!(33);
        inputs.push(v);
        let mut v = check(vec![json!({"kind":"state","equals":"running"})]);
        v["budget"]["max_total_bytes"] = json!(16 * 1024 * 1024);
        inputs.push(v);
        for body in inputs {
            let mut fake = Fake::new(vec![]);
            assert_ne!(invoke(true, body, &mut fake).exit_code, 0);
            assert_eq!(fake.selected, 0);
            assert!(fake.requests.is_empty());
        }
    }

    #[test]
    fn snapshot_preserves_complete_record_identities_channels_and_original_receipt() {
        let records = vec![
            record(0, "screen", "same"),
            record(1, "console", "same"),
            record(2, "screen", "same"),
        ];
        let original = observation(records.clone());
        let mut fake = Fake::new(vec![Ok(original.clone())]);
        let out = invoke(false, input(), &mut fake);
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value["receipt"], original["receipt"]);
        assert_eq!(out.value["run_observation"]["output"], json!(records));
        assert_eq!(out.value["run_observation"]["complete"], true);
        assert_eq!(out.value["run_observation"]["cursor"], cursor(3, 0));
        assert_eq!(
            out.value["run_observation"]["frozen_source"],
            payload(&original)["frozen_source"]
        );
        assert_eq!(
            fake.requests,
            vec![json!({"method":"runtime","intent":{"intent":"observe","run":RUN}})]
        );
        only_reads(&fake);
    }

    #[test]
    fn malformed_window_headers_byte_proof_or_foreign_run_never_normalize_as_success() {
        let mut version = observation(vec![]);
        version["receipt"]["result"]["output_window"]["schema_version"] = json!(2);
        let mut absent = observation(vec![]);
        absent["receipt"]["result"]["output_window"]
            .as_object_mut()
            .unwrap()
            .remove("schema_id");
        let mut bytes = observation(vec![record(0, "screen", "one")]);
        bytes["receipt"]["result"]["output_window"]["retained_bytes"] = json!(0);
        let mut foreign = observation(vec![]);
        foreign["receipt"]["result"]["run"] = json!(id("bprun", 99));
        let mut state = observation(vec![]);
        state["receipt"]["result"]
            .as_object_mut()
            .unwrap()
            .remove("state");
        let mut diagnostic_total = observation(vec![]);
        diagnostic_total["receipt"]["result"]["diagnostics"] = json!([{"kind":"host"}]);
        for (original, expected) in [
            (version, 7),
            (absent, 7),
            (bytes, 7),
            (foreign, 4),
            (state, 7),
            (diagnostic_total, 7),
        ] {
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(false, input(), &mut fake);
            assert_eq!(out.exit_code, expected, "{}", out.value);
            assert_eq!(out.value["receipt"], original["receipt"]);
            assert_eq!(out.value["operation"], OP);
            only_reads(&fake);
        }
    }

    #[test]
    fn cursor_pages_an_original_cumulative_window_without_repeating_records() {
        let original = observation(vec![
            record(0, "screen", "first"),
            record(1, "console", "second"),
            record(2, "screen", "third"),
        ]);
        let mut body = input();
        body["budget"] = json!({"max_records":1});
        let mut first = Fake::new(vec![Ok(original.clone())]);
        let a = invoke(false, body.clone(), &mut first);
        assert_eq!(a.exit_code, 0);
        assert_eq!(
            a.value["run_observation"]["output"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(a.value["run_observation"]["has_more"], true);
        body["cursor"] = a.value["run_observation"]["cursor"].clone();
        let mut second = Fake::new(vec![Ok(original.clone())]);
        let b = invoke(false, body, &mut second);
        assert_eq!(b.exit_code, 0);
        assert_eq!(b.value["run_observation"]["output"][0]["sequence"], 1);
        assert_eq!(b.value["run_observation"]["cursor"]["next_output"], 2);
        let mut body = input();
        body["cursor"] = cursor(3, 0);
        let mut tail = Fake::new(vec![Ok(original)]);
        let out = invoke(false, body, &mut tail);
        assert_eq!(out.exit_code, 0);
        assert!(
            out.value["run_observation"]["output"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(out.value["run_observation"]["cursor"], cursor(3, 0));
        only_reads(&tail);
    }

    #[test]
    fn cursor_binds_host_generation_project_run_epoch_and_frozen_fingerprint() {
        for field in [
            "host_startup",
            "session_generation",
            "project",
            "run",
            "epoch",
            "fingerprint",
        ] {
            let mut c = cursor(0, 0);
            c[field] = match field {
                "session_generation" => json!(3),
                "project" => json!(id("project", 99)),
                "run" => json!(id("bprun", 99)),
                "fingerprint" => json!(format!("blob:{}", "2".repeat(64))),
                _ => json!(OTHER),
            };
            let mut body = input();
            body["cursor"] = c;
            let mut fake = Fake::new(vec![Ok(observation(vec![]))]);
            let out = invoke(false, body, &mut fake);
            assert_eq!(out.exit_code, 4, "{field}: {}", out.value);
            assert!(fake.requests.len() <= 1);
            only_reads(&fake);
        }
    }

    #[test]
    fn cursor_beyond_output_or_diagnostic_tail_is_invalid_with_original_receipt_retained() {
        for c in [cursor(2, 0), cursor(0, 1)] {
            let original = observation(vec![record(0, "screen", "one")]);
            let mut body = input();
            body["cursor"] = c;
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(false, body, &mut fake);
            assert_eq!(out.exit_code, 2, "{}", out.value);
            assert_eq!(out.value["receipt"], original["receipt"]);
            assert_eq!(out.value["operation"], OP);
            only_reads(&fake);
        }
    }

    #[test]
    fn eviction_oversize_holes_and_saturation_are_explicit_and_cannot_prove_no_error_success() {
        for w in [
            window(vec![record(2, "screen", "kept")], 3, 2, false),
            window(
                vec![record(0, "screen", "kept"), record(2, "console", "kept")],
                3,
                1,
                false,
            ),
            window(vec![], u64::MAX, u64::MAX, true),
        ] {
            let original = observation_with_window(w);
            let mut fake = Fake::new(vec![Ok(original)]);
            let out = invoke(
                true,
                check(vec![json!({"kind":"no_diagnostics"})]),
                &mut fake,
            );
            assert_eq!(out.exit_code, 7, "{}", out.value);
            assert_eq!(out.value["run_observation"]["complete"], false);
            assert_eq!(out.value["run_check"]["stream_gap"], true);
            only_reads(&fake);
        }
    }

    #[test]
    fn lost_output_prevents_claiming_an_unseen_exact_message_is_absent_or_satisfied() {
        let original =
            observation_with_window(window(vec![record(2, "screen", "other")], 3, 2, false));
        let mut fake = Fake::new(vec![Ok(original)]);
        let out = invoke(
            true,
            check(vec![json!({"kind":"output_exact","text":"wanted"})]),
            &mut fake,
        );
        assert_eq!(out.exit_code, 7);
        assert_eq!(
            out.value["run_check"]["assertions"][0]["status"],
            "undetermined"
        );
        assert_eq!(out.value["run_check"]["assertions_met"], false);
        only_reads(&fake);
    }

    #[test]
    fn repeated_identical_cumulative_snapshot_does_not_count_as_new_execution() {
        let first = observation(vec![record(0, "console", "once")]);
        let mut second = first.clone();
        second["operation"] = json!(OTHER);
        let mut body = check(vec![
            json!({"kind":"output_exact","text":"once","channel":"console","minimum":2}),
        ]);
        body["budget"] = json!({"max_observations":2,"max_duration_ms":1000,"interval_ms":1});
        let mut fake = Fake::new(vec![Ok(first.clone()), Ok(second.clone())]);
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 1, "{}", out.value);
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(out.value["receipt"], second["receipt"]);
        assert_eq!(out.value["observations"][0]["receipt"], first["receipt"]);
        assert_eq!(out.value["run_check"]["assertions"][0]["status"], "not_met");
        assert!(
            out.value["run_observation"]["output"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(out.value["run_observation"]["active_seconds"], 0.125);
        only_reads(&fake);
    }

    #[test]
    fn genuine_equal_text_records_count_separately_with_optional_exact_channel() {
        let original = observation(vec![
            record(0, "screen", "same"),
            record(1, "console", "same"),
            record(2, "screen", "same"),
        ]);
        for (channel, minimum, exit) in [
            (None, 3, 0),
            (Some("screen"), 2, 0),
            (Some("console"), 2, 1),
        ] {
            let mut assertion = json!({"kind":"output_exact","text":"same","minimum":minimum});
            if let Some(channel) = channel {
                assertion["channel"] = json!(channel);
            }
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(true, check(vec![assertion]), &mut fake);
            assert_eq!(out.exit_code, exit, "{}", out.value);
            only_reads(&fake);
        }
    }

    #[test]
    fn diagnostic_kinds_codes_and_dropped_prefix_are_not_replaced_by_faulted_instance_counts() {
        let mut original = observation(vec![]);
        original["receipt"]["result"]["diagnostics_total"] = json!(3);
        original["receipt"]["result"]["diagnostics"] = json!([diagnostic()]);
        let mut fake = Fake::new(vec![Ok(original.clone())]);
        let out = invoke(
            true,
            check(vec![
                json!({"kind":"diagnostic_kind","equals":"host"}),
                json!({"kind":"diagnostic_code","equals":"ORIGINAL_LIBRARY_TRAP"}),
            ]),
            &mut fake,
        );
        assert_eq!(out.exit_code, 7);
        assert_eq!(out.value["run_check"]["runtime_healthy"], false);
        assert_eq!(out.value["run_check"]["assertions_met"], true);
        assert_eq!(
            out.value["run_observation"]["gap"]["diagnostics_missing"],
            2
        );
        assert_eq!(
            out.value["run_observation"]["diagnostics"][0],
            json!({"sequence":2,"diagnostic":diagnostic()})
        );
        assert_eq!(out.value["receipt"], original["receipt"]);
        only_reads(&fake);
    }

    #[test]
    fn diagnostic_cursor_cannot_move_backwards_and_missing_health_is_not_assumed_clean() {
        let mut regressed = observation(vec![]);
        regressed["receipt"]["result"]["diagnostics_total"] = json!(1);
        regressed["receipt"]["result"]["diagnostics"] = json!([diagnostic()]);
        let mut body = input();
        body["cursor"] = cursor(0, 2);
        let mut fake = Fake::new(vec![Ok(regressed.clone())]);
        let out = invoke(false, body, &mut fake);
        assert_eq!(out.exit_code, 2);
        assert_eq!(out.value["receipt"], regressed["receipt"]);
        for field in [
            "host_diagnostic_present",
            "source_stale",
            "faulted_instances",
        ] {
            let mut original = observation(vec![]);
            original["receipt"]["result"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(false, input(), &mut fake);
            assert_eq!(out.exit_code, 7, "{field}");
            assert_eq!(out.value["receipt"], original["receipt"]);
        }
    }

    #[test]
    fn fault_null_and_zero_faulted_instances_do_not_hide_typed_or_host_diagnostics() {
        for host_flag in [false, true] {
            let mut original = observation(vec![]);
            if host_flag {
                original["receipt"]["result"]["host_diagnostic_present"] = json!(true);
            } else {
                original["receipt"]["result"]["diagnostics_total"] = json!(1);
                original["receipt"]["result"]["diagnostics"] = json!([diagnostic()]);
            }
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(
                true,
                check(vec![json!({"kind":"state","equals":"running"})]),
                &mut fake,
            );
            assert_eq!(out.exit_code, 1, "{}", out.value);
            assert_eq!(out.value["run_check"]["assertions_met"], true);
            assert_eq!(out.value["run_check"]["runtime_healthy"], false);
            assert_eq!(out.value["receipt"], original["receipt"]);
            only_reads(&fake);
        }
    }

    #[test]
    fn stale_source_and_exact_expected_author_context_mismatch_stop_checks() {
        let mut stale = observation(vec![]);
        stale["receipt"]["result"]["source_stale"] = json!(true);
        let mut fake = Fake::new(vec![Ok(stale)]);
        let out = invoke(
            true,
            check(vec![json!({"kind":"state","equals":"running"})]),
            &mut fake,
        );
        assert_eq!(out.exit_code, 4);
        assert_eq!(out.value["run_check"]["source_current"], false);
        for field in [
            "host_startup",
            "session_generation",
            "project",
            "published_revision",
            "author_cursor",
        ] {
            let mut expected = context();
            expected[field] = match field {
                "host_startup" => json!(OTHER),
                "session_generation" => json!(3),
                "project" => json!(id("project", 99)),
                "published_revision" => json!(8),
                _ => json!({"session":id("projectedit",9),"seq":12}),
            };
            let mut body = check(vec![json!({"kind":"state","equals":"running"})]);
            body["expected_context"] = expected;
            let original = observation(vec![]);
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let out = invoke(true, body, &mut fake);
            assert_eq!(out.exit_code, 4, "{field}");
            assert_eq!(out.value["receipt"], original["receipt"]);
            only_reads(&fake);
        }
    }

    #[test]
    fn pending_or_transport_loss_retains_original_operation_without_replay_or_ack() {
        let pending = json!({"operation":OP,"session_generation":2,"receipt":{"state":"pending"}});
        for (first, waited, wait) in [
            (Ok(pending.clone()), Ok(pending.clone()), true),
            (
                Ok(pending.clone()),
                Err(BridgeError::new("transport", "read wait lost")),
                true,
            ),
            (
                Err(
                    BridgeError::new("transport", "original observation reply lost")
                        .with_operation(OP.into()),
                ),
                Err(BridgeError::new("unexpected", "no wait")),
                false,
            ),
        ] {
            let mut fake = Fake::new(vec![first]);
            fake.waited = waited;
            let out = invoke(false, input(), &mut fake);
            assert_eq!(out.exit_code, 7);
            assert!(out.value["operation"] == OP || out.value["error"]["operation"] == OP);
            assert_eq!(fake.requests.len(), 1);
            assert_eq!(fake.waits.len(), usize::from(wait));
            assert!(fake.waits.iter().all(|op| op == OP));
            only_reads(&fake);
        }
    }

    #[test]
    fn cooperative_deadline_and_complete_result_reservation_bound_only_observe_calls() {
        let wanted = json!({"kind":"output_exact","text":"not yet"});
        let mut body = check(vec![wanted.clone()]);
        body["budget"] = json!({"max_observations":3,"max_duration_ms":0,"interval_ms":1});
        let mut fake = Fake::new(vec![Ok(observation(vec![]))]);
        assert_eq!(invoke(true, body, &mut fake).exit_code, 1);
        assert_eq!(fake.requests.len(), 1);
        only_reads(&fake);
        let mut original = observation(vec![]);
        original["receipt"]["result"]["complete_original_canary"] =
            json!("x".repeat(2 * 1024 * 1024));
        let mut body = check(vec![wanted]);
        body["budget"] = json!({"max_observations":3,"max_duration_ms":30000,"interval_ms":1,"max_total_bytes":17*1024*1024});
        let mut fake = Fake::new(vec![Ok(original.clone())]);
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 1);
        assert_eq!(out.value["error"]["code"], "budget_exceeded");
        assert_eq!(out.value["receipt"], original["receipt"]);
        assert_eq!(fake.requests.len(), 1);
        only_reads(&fake);
    }

    fn public_assertion() -> Value {
        json!({"kind":"public_value","owner":owner(),"target":target(),"field":"value","equals":{"kind":"text","value":"public"}})
    }
    fn public_reply(sensitive: Value, value: Value) -> Value {
        json!({"operation":OTHER,"session_generation":2,"receipt":{"state":"completed","result":{
        "owner":owner(),"nodes":[{"target":target(),"sensitive":sensitive,"label":"Public label","value":value}]}}})
    }
    fn public_check(assertions: Vec<Value>) -> Value {
        let mut body = check(assertions);
        body["budget"] = json!({"max_observations":2,"max_duration_ms":30000,"interval_ms":1});
        body
    }
    fn tail_observation() -> Value {
        let mut tail = observation(vec![]);
        tail["operation"] = json!(EPOCH);
        tail
    }

    #[test]
    fn public_value_reads_only_original_owner_and_complete_target_without_input_or_grant() {
        let original = observation(vec![]);
        let ui = public_reply(json!(false), json!({"kind":"text","value":"public"}));
        let tail = tail_observation();
        let mut fake = Fake::new(vec![Ok(original.clone()), Ok(ui.clone()), Ok(tail.clone())]);
        let out = invoke(true, public_check(vec![public_assertion()]), &mut fake);
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value["operation"], tail["operation"]);
        assert_eq!(out.value["receipt"], tail["receipt"]);
        assert_eq!(out.value["observations"], json!([original, ui]));
        assert_eq!(out.value["run_check"]["run_observations"], 2);
        assert_eq!(out.value["run_check"]["public_health_rechecked"], true);
        assert_eq!(
            fake.requests,
            vec![
                json!({"method":"runtime","intent":{"intent":"observe","run":RUN}}),
                json!({"method":"runtime","intent":{"intent":"ui_observe","owner":owner()}}),
                json!({"method":"runtime","intent":{"intent":"observe","run":RUN}})
            ]
        );
        only_reads(&fake);
    }

    #[test]
    fn sensitive_missing_or_undeclared_public_values_cannot_pass_a_readonly_check() {
        let mut missing_sensitive =
            public_reply(json!(false), json!({"kind":"text","value":"public"}));
        missing_sensitive["receipt"]["result"]["nodes"][0]
            .as_object_mut()
            .unwrap()
            .remove("sensitive");
        for ui in [
            public_reply(json!(true), json!({"kind":"text","value":"public"})),
            public_reply(json!(false), Value::Null),
            missing_sensitive,
        ] {
            let mut fake = Fake::new(vec![
                Ok(observation(vec![])),
                Ok(ui.clone()),
                Ok(tail_observation()),
            ]);
            let out = invoke(true, public_check(vec![public_assertion()]), &mut fake);
            assert_ne!(out.exit_code, 0, "{}", out.value);
            assert_eq!(out.value["observations"][1], ui);
            only_reads(&fake);
        }
    }

    #[test]
    fn foreign_public_target_owner_or_runtime_generation_rejects_before_host_io() {
        for field in ["owner", "generation"] {
            let mut a = public_assertion();
            if field == "owner" {
                a["target"]["owner"]["owner"] = json!(id("bpowner", 99));
            } else {
                a["target"]["generation"] = json!(0);
            }
            let mut fake = Fake::new(vec![]);
            assert_eq!(invoke(true, check(vec![a]), &mut fake).exit_code, 2);
            assert_eq!(fake.selected, 0);
            assert!(fake.requests.is_empty());
        }
    }

    #[test]
    fn public_value_tail_rechecks_new_diagnostics_and_stale_source() {
        for (stale, expected_exit) in [(false, 1), (true, 4)] {
            let original = observation(vec![]);
            let ui = public_reply(json!(false), json!({"kind":"text","value":"public"}));
            let mut tail = tail_observation();
            if stale {
                tail["receipt"]["result"]["source_stale"] = json!(true);
            } else {
                tail["receipt"]["result"]["diagnostics_total"] = json!(1);
                tail["receipt"]["result"]["diagnostics"] = json!([diagnostic()]);
            }
            let mut fake = Fake::new(vec![Ok(original.clone()), Ok(ui.clone()), Ok(tail.clone())]);
            let out = invoke(true, public_check(vec![public_assertion()]), &mut fake);
            assert_eq!(out.exit_code, expected_exit, "{}", out.value);
            assert_eq!(out.value["receipt"], tail["receipt"]);
            assert_eq!(out.value["observations"], json!([original, ui]));
            assert_eq!(out.value["run_check"]["assertions_met"], true);
            assert_eq!(out.value["run_check"]["public_health_rechecked"], true);
            assert_eq!(out.value["run_check"]["run_observations"], 2);
            assert_eq!(fake.requests.len(), 3);
            only_reads(&fake);
        }
    }

    #[test]
    fn public_values_require_a_reserved_tail_read_and_time_after_first_snapshot() {
        for budget in [
            json!({"max_observations":1,"max_duration_ms":30000}),
            json!({"max_observations":2,"max_duration_ms":0}),
        ] {
            let original = observation(vec![]);
            let mut fake = Fake::new(vec![Ok(original.clone())]);
            let mut body = public_check(vec![public_assertion()]);
            body["budget"] = budget;
            let out = invoke(true, body, &mut fake);
            assert_eq!(out.exit_code, 7, "{}", out.value);
            assert_eq!(out.value["receipt"], original["receipt"]);
            assert_eq!(fake.requests.len(), 1, "no uncheckable UI read");
            only_reads(&fake);
        }
    }

    #[test]
    fn expired_deadline_never_starts_public_reads_tail_reads_or_another_round() {
        let original = observation(vec![]);
        let ui = public_reply(json!(false), json!({"kind":"text","value":"public"}));
        // In-flight reads are consumed, but an expired budget cannot start
        // another Owner read or the mandatory same-Run health tail.
        for slow_first in [true, false] {
            let replies = if slow_first {
                vec![Ok(original.clone())]
            } else {
                vec![Ok(original.clone()), Ok(ui.clone())]
            };
            let mut fake = Fake::new(replies);
            fake.delays = if slow_first {
                vec![Duration::from_millis(150)].into()
            } else {
                vec![Duration::ZERO, Duration::from_millis(150)].into()
            };
            let mut body = public_check(vec![public_assertion()]);
            body["budget"] = json!({"max_observations":3,"max_duration_ms":100});
            let out = invoke(true, body, &mut fake);
            assert_eq!(out.exit_code, 7, "{}", out.value);
            assert_eq!(out.value["receipt"], original["receipt"]);
            assert_eq!(fake.requests.len(), if slow_first { 1 } else { 2 });
            if !slow_first {
                assert_eq!(out.value["observations"][0], ui);
                assert_eq!(out.value["run_check"]["public_health_rechecked"], false);
            }
            only_reads(&fake);
        }

        let mut body = check(vec![json!({"kind":"output_exact","text":"not yet"})]);
        body["budget"] = json!({"max_observations":3,"max_duration_ms":5,"interval_ms":100});
        let mut fake = Fake::new(vec![Ok(original)]);
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 1);
        assert_eq!(
            fake.requests.len(),
            1,
            "sleep to deadline cannot add a Run read"
        );
        only_reads(&fake);
    }

    #[test]
    fn pending_first_read_after_deadline_keeps_original_receipt_without_starting_wait() {
        let pending = json!({"operation":OP,"session_generation":2,"receipt":{"state":"pending"}});
        let mut fake = Fake::new(vec![Ok(pending.clone())]);
        fake.delays.push_back(Duration::from_millis(150));
        let mut body = input();
        body["budget"] = json!({"max_duration_ms":100});
        let out = invoke(false, body, &mut fake);
        assert_eq!(out.exit_code, 7);
        assert_eq!(out.value["receipt"], pending["receipt"]);
        assert_eq!(fake.requests.len(), 1);
        assert!(fake.waits.is_empty());
        only_reads(&fake);
    }

    #[test]
    fn deadline_after_one_public_read_prevents_reading_a_second_owner() {
        let mut second = public_assertion();
        second["owner"]["owner"] = json!(id("bpowner", 98));
        second["target"]["owner"] = second["owner"].clone();
        let mut body = public_check(vec![public_assertion(), second]);
        body["budget"] = json!({"max_observations":3,"max_duration_ms":100});
        let original = observation(vec![]);
        let ui = public_reply(json!(false), json!({"kind":"text","value":"public"}));
        let mut fake = Fake::new(vec![Ok(original.clone()), Ok(ui.clone())]);
        fake.delays = vec![Duration::ZERO, Duration::from_millis(150)].into();
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 7, "{}", out.value);
        assert_eq!(out.value["receipt"], original["receipt"]);
        assert_eq!(out.value["observations"][0], ui);
        assert_eq!(fake.requests.len(), 2);
        only_reads(&fake);
    }

    #[test]
    fn minimum_duration_uses_health_sample_span_not_a_slow_first_rpc() {
        let mut body = check(vec![json!({"kind":"state","equals":"running"})]);
        body["budget"] = json!({"max_observations":1,"max_duration_ms":1000,"min_duration_ms":5});
        let mut fake = Fake::new(vec![Ok(observation(vec![]))]);
        fake.delays.push_back(Duration::from_millis(20));
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 7, "{}", out.value);
        assert_eq!(out.value["run_check"]["assertions_met"], true);
        assert_eq!(out.value["run_check"]["health_observation_span_ms"], 0);
        assert_eq!(out.value["run_check"]["minimum_duration_met"], false);
        assert_eq!(fake.requests.len(), 1);
        only_reads(&fake);
    }

    #[test]
    fn positive_minimum_requires_two_separated_original_run_samples() {
        let mut body = check(vec![json!({"kind":"state","equals":"running"})]);
        body["budget"] = json!({
            "max_observations":2,"max_duration_ms":1000,"min_duration_ms":5,"interval_ms":10
        });
        let original = observation(vec![]);
        let tail = tail_observation();
        let mut fake = Fake::new(vec![Ok(original.clone()), Ok(tail.clone())]);
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value["operation"], tail["operation"]);
        assert_eq!(out.value["observations"], json!([original]));
        assert_eq!(out.value["run_check"]["run_observations"], 2);
        assert_eq!(out.value["run_check"]["minimum_duration_met"], true);
        assert_eq!(fake.requests.len(), 2);
        only_reads(&fake);
    }

    #[test]
    fn delayed_public_value_needs_later_health_evidence_before_minimum_can_pass() {
        let original = observation(vec![]);
        let ui = public_reply(json!(false), json!({"kind":"text","value":"public"}));
        let tail = tail_observation();
        let mut fake = Fake::new(vec![Ok(original.clone()), Ok(ui.clone()), Ok(tail.clone())]);
        fake.delays = vec![Duration::ZERO, Duration::from_millis(20), Duration::ZERO].into();
        let mut body = public_check(vec![public_assertion()]);
        body["budget"]["min_duration_ms"] = json!(5);
        let out = invoke(true, body, &mut fake);
        assert_eq!(out.exit_code, 0, "{}", out.value);
        assert_eq!(out.value["operation"], tail["operation"]);
        assert_eq!(out.value["observations"], json!([original, ui]));
        assert_eq!(out.value["run_check"]["minimum_duration_met"], true);
        assert!(
            out.value["run_check"]["health_observation_span_ms"]
                .as_u64()
                .unwrap()
                >= 5
        );
        assert_eq!(
            fake.requests.len(),
            3,
            "UI elapsed time alone is never proof"
        );
        only_reads(&fake);
    }

    #[test]
    fn public_tail_counts_towards_run_limit_without_an_extra_retry_round() {
        let original = observation(vec![]);
        let ui = public_reply(json!(false), json!({"kind":"text","value":"different"}));
        let mut fake = Fake::new(vec![Ok(original), Ok(ui), Ok(tail_observation())]);
        let out = invoke(true, public_check(vec![public_assertion()]), &mut fake);
        assert_eq!(out.exit_code, 1, "{}", out.value);
        assert_eq!(out.value["run_check"]["assertions_met"], false);
        assert_eq!(out.value["run_check"]["public_health_rechecked"], true);
        assert_eq!(out.value["run_check"]["run_observations"], 2);
        assert_eq!(fake.requests.len(), 3);
        only_reads(&fake);
    }

    #[test]
    fn diagnostic_kind_uses_typed_kind_without_rewriting_legacy_original() {
        let mut original = observation(vec![]);
        let mut d = diagnostic();
        d["kind"] = json!("invalidhandle");
        d["typed_kind"] = json!("invalid_handle");
        original["receipt"]["result"]["diagnostics_total"] = json!(1);
        original["receipt"]["result"]["diagnostics"] = json!([d]);
        let mut fake = Fake::new(vec![Ok(original.clone())]);
        let out = invoke(
            true,
            check(vec![
                json!({"kind":"diagnostic_kind","equals":"invalid_handle"}),
            ]),
            &mut fake,
        );
        assert_eq!(out.exit_code, 1);
        assert_eq!(out.value["run_check"]["assertions_met"], true);
        assert_eq!(out.value["receipt"], original["receipt"]);
        only_reads(&fake);
    }
}
