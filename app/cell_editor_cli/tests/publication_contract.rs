//! Publication frontends preserve explicit connected sources; local is a trusted adapter.
use cell_editor_host::{
    automation::{BridgeError, Instance, Reply, Request, protocol::HostKind},
    publication_delivery::NativeOutput,
    publication_service::PublicationProfile,
};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::ffi::OsString;

struct Fake {
    selections: usize,
    requests: Vec<Value>,
    local: Vec<Value>,
    reply: Option<Reply>,
    waited: Vec<String>,
    completed: Reply,
}
impl Fake {
    fn new(reply: Reply) -> Self {
        Self {
            selections: 0,
            requests: vec![],
            local: vec![],
            reply: Some(reply),
            waited: vec![],
            completed: Ok(json!({})),
        }
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("must not list all instances")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selections += 1;
        Ok(instance())
    }
    fn select_session(&mut self, _: &str) -> Result<Instance, BridgeError> {
        self.selections += 1;
        Ok(instance())
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        let capabilities = matches!(request.as_request(), Request::Capabilities);
        self.requests
            .push(serde_json::to_value(request.as_request()).unwrap());
        if capabilities {
            Ok(json!({"strict_author_context":true,"checked_request_method":"checked"}))
        } else {
            self.reply.take().expect("publication must not replay")
        }
    }
    fn local_publication(
        &mut self,
        profile: PublicationProfile,
        output: Option<NativeOutput>,
    ) -> Reply {
        self.local.push(json!({"profile":profile,"output":output}));
        self.reply.take().expect("local driver called once")
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waited.push(operation.into());
        self.completed.clone()
    }
}
fn instance() -> Instance {
    Instance {
        schema_id: "cell.automation_instance".into(),
        protocol: 1,
        instance: "host".into(),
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
fn context() -> Value {
    json!({"host_startup":"original-observed-host","session_generation":9,"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","published_revision":12,"author_cursor":{"session":"projectedit:01a13a2a-0917-75e0-9d36-729bae92ca15","seq":7}})
}
fn run(words: &[&str], input: Value, fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let args = args::parse(words.iter().map(OsString::from)).unwrap();
    let input = serde_json::to_vec(&input).unwrap();
    run_with_transport(args, &mut input.as_slice(), fake)
}

#[test]
fn connected_publication_preserves_context_revision_profile_and_explicit_output() {
    for publish in [false, true] {
        let mut fake = Fake::new(Ok(
            json!({"operation":"original-publication","receipt":{"state":"pending"}}),
        ));
        let result = json!({"status":"completed","source_policy":"saved_published","build":{"status":"completed","report":{"content_id":"original-content"}},"delivery":{"status":if publish{"delivered"}else{"not_requested"}}});
        fake.completed = Ok(
            json!({"operation":"original-publication","receipt":{"state":"completed","result":result}}),
        );
        let words = if publish {
            vec![
                "--session",
                "startup",
                "publish",
                "--profile",
                "web.raster",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5a/output.cellapp",
                "--overwrite",
            ]
        } else {
            vec![
                "--instance",
                "startup",
                "validate",
                "--profile",
                "web.raster",
            ]
        };
        let outcome = run(
            &words,
            json!({"expected_context":context(),"expected_revision":12}),
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
        assert_eq!(fake.selections, 1);
        assert!(fake.local.is_empty());
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(fake.waited, ["original-publication"]);
        assert_eq!(fake.requests[0]["method"], "capabilities");
        assert_eq!(fake.requests[1]["expected_context"], context());
        assert_eq!(fake.requests[1]["request"]["expected_revision"], 12);
        assert_eq!(fake.requests[1]["request"]["profile"], "web.raster");
        assert_eq!(
            fake.requests[1]["request"]["method"],
            if publish {
                "publish_saved"
            } else {
                "validate_saved"
            }
        );
        if publish {
            assert_eq!(
                fake.requests[1]["request"]["output"],
                json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5a/output.cellapp","overwrite":true})
            );
        }
        assert_eq!(outcome.value["receipt"]["result"], result);
    }
}

#[test]
fn current_saved_uses_one_trusted_local_call_without_wire_or_invented_context() {
    for publish in [false, true] {
        let result = json!({"status":"completed","source_policy":"current_saved","build":{"status":"completed"},"delivery":{"status":if publish{"delivered"}else{"not_requested"}}});
        let mut fake = Fake::new(Ok(result.clone()));
        let words = if publish {
            vec![
                "--project",
                "Saved.cell",
                "publish",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5a/local.cellapp",
            ]
        } else {
            vec!["--project", "Saved.cell", "validate"]
        };
        let args = args::parse(words.iter().map(OsString::from)).unwrap();
        let outcome = run_with_transport(args, &mut &b""[..], &mut fake);
        assert_eq!(outcome.exit_code, 0);
        assert_eq!(outcome.value, result);
        assert_eq!(fake.local.len(), 1);
        assert_eq!(fake.local[0]["profile"], "native.raster");
        assert_eq!(fake.selections, 0);
        assert!(fake.requests.is_empty());
        assert!(fake.waited.is_empty());
        if publish {
            assert_eq!(fake.local[0]["output"]["overwrite"], false);
        } else {
            assert!(fake.local[0]["output"].is_null());
        }
    }
}

#[test]
fn invalid_or_missing_explicit_connected_source_never_selects_a_host() {
    for input in [
        json!({}),
        json!({"expected_revision":12}),
        json!({"expected_context":context()}),
        json!({"expected_context":context(),"expected_revision":12,"profile":"web.raster"}),
        json!({"expected_context":context(),"expected_revision":12,"output":{"path":"/tmp/not-used.cellapp","overwrite":true}}),
    ] {
        let mut fake = Fake::new(Ok(json!({})));
        let outcome = run(&["validate"], input, &mut fake);
        assert_eq!(outcome.exit_code, 2, "{}", outcome.value);
        assert_eq!(fake.selections, 0);
        assert!(fake.requests.is_empty());
        assert!(fake.local.is_empty());
    }
}

#[test]
fn raw_publication_requires_checked_and_never_falls_back_to_current_saved() {
    let mut fake = Fake::new(Ok(json!({})));
    let outcome = run(
        &["--project", "Saved.cell", "validate"],
        json!({"expected_context":context(),"expected_revision":12}),
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(fake.selections, 0);
    assert!(fake.local.is_empty());
    for request in [
        json!({"method":"validate_saved","profile":"native.raster","expected_revision":12}),
        json!({"method":"publish_saved","profile":"native.raster","expected_revision":12,"output":{"path":"/Volumes/App/codex/Cell-editor-cli/c5a/raw.cellapp","overwrite":false}}),
    ] {
        let mut fake = Fake::new(Ok(json!({})));
        assert_eq!(run(&["request"], request.clone(), &mut fake).exit_code, 5);
        assert_eq!(fake.selections, 0);
        let checked = json!({"method":"checked","expected_context":context(),"request":request});
        let mut fake = Fake::new(Ok(json!({})));
        assert_eq!(
            run(
                &["--project", "Missing.cell", "request"],
                checked,
                &mut fake
            )
            .exit_code,
            5
        );
        assert_eq!(fake.selections, 0);
        assert!(fake.local.is_empty());
    }
}

#[test]
fn build_delivery_failure_and_pending_preserve_original_report_without_rebuild() {
    for result in [
        json!({"status":"failed","source_policy":"saved_published","build":{"status":"completed","report":{"content_id":"already-built"}},"delivery":{"status":"failed","error":"destination exists"}}),
        json!({"status":"unknown","source_policy":"saved_published","build":{"status":"completed","report":{"content_id":"already-built"}},"delivery":{"status":"unknown"}}),
    ] {
        let expected = if result["status"] == "unknown" { 7 } else { 1 };
        let reply = json!({"operation":"original-publication","receipt":{"state":"completed","result":result}});
        let mut fake = Fake::new(Ok(reply.clone()));
        let outcome = run(
            &[
                "publish",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5a/failure.cellapp",
            ],
            json!({"expected_context":context(),"expected_revision":12}),
            &mut fake,
        );
        assert_eq!(outcome.exit_code, expected);
        assert_eq!(outcome.value, reply);
        assert_eq!(fake.requests.len(), 2);
        assert!(fake.waited.is_empty());
        assert!(fake.local.is_empty());
    }
    let reply = json!({"operation":"original-publication","receipt":{"state":"pending"}});
    let mut fake = Fake::new(Ok(reply.clone()));
    let outcome = run(
        &["validate", "--no-wait"],
        json!({"expected_context":context(),"expected_revision":12}),
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(outcome.value, reply);
    assert!(fake.waited.is_empty());
    assert_eq!(fake.requests.len(), 2);
}
