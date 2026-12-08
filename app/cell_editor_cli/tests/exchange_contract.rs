//! C5b transports formal intents and opaque plans; no source bytes enter this frontend.
use cell_editor_host::{
    automation::{BridgeError, Instance, Reply, Request, protocol::HostKind},
    resource_exchange_delivery::NativeOutput,
};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::ffi::OsString;

struct Fake {
    selected: usize,
    requests: Vec<Value>,
    created: Vec<String>,
    exported: Vec<Value>,
    reply: Option<Reply>,
}
impl Fake {
    fn new(reply: Reply) -> Self {
        Self {
            selected: 0,
            requests: vec![],
            created: vec![],
            exported: vec![],
            reply: Some(reply),
        }
    }
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("no discovery rewrite")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        Ok(instance())
    }
    fn select_session(&mut self, _: &str) -> Result<Instance, BridgeError> {
        self.selected += 1;
        Ok(instance())
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        let caps = matches!(request.as_request(), Request::Capabilities);
        self.requests
            .push(serde_json::to_value(request.as_request()).unwrap());
        if caps {
            Ok(json!({"strict_author_context":true,"checked_request_method":"checked"}))
        } else {
            self.reply.take().expect("no replay")
        }
    }
    fn local_create(&mut self, name: String) -> Reply {
        self.created.push(name);
        self.reply.take().unwrap()
    }
    fn local_resource_export(
        &mut self,
        selection: Vec<cell_project::ProjectEntryRef>,
        output: NativeOutput,
    ) -> Reply {
        self.exported
            .push(json!({"selection":selection,"output":output}));
        self.reply.take().unwrap()
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("terminal fixtures cannot cause waiting")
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
fn project() -> Value {
    json!("project:01a13a2a-0917-75e0-9d36-729bae92ca15")
}
fn context() -> Value {
    json!({"host_startup":"original-host","session_generation":4,"project":project(),"published_revision":12,"author_cursor":{"session":"projectedit:01a13a2a-0917-75e0-9d36-729bae92ca15","seq":7}})
}
fn destination() -> Value {
    json!({"entry":"project","id":project()})
}
fn run(words: &[&str], input: &[u8], fake: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let args = args::parse(words.iter().map(OsString::from)).unwrap();
    run_with_transport(args, &mut &input[..], &mut *fake)
}
fn input(value: Value) -> Vec<u8> {
    serde_json::to_vec(&value).unwrap()
}
fn completed(result: Value) -> Value {
    json!({"operation":"original-operation","receipt":{"state":"completed","result":result}})
}

#[test]
fn import_prepares_only_send_original_typed_paths_context_and_destination() {
    for (words, method, mut body) in [
        (
            vec!["import3d", "prepare"],
            "import3d_prepare",
            json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5b/not-read.glb","destination":destination(),"label":"Original"}),
        ),
        (
            vec!["function-package", "prepare"],
            "function_package_prepare",
            json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5b/not-read.cellfn","destination":destination(),"resource_path":"Functions/original.cellfunclib","display_name":"Original"}),
        ),
        (
            vec!["package", "import", "prepare"],
            "resource_package_prepare",
            json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5b/not-read.cellpack","destination":destination()}),
        ),
    ] {
        body["expected_context"] = context();
        body["expected_revision"] = json!(12);
        let original = completed(
            json!({"prepared":"original-opaque","context":context(),"review":{"complete_diff":true}}),
        );
        let mut fake = Fake::new(Ok(original.clone()));
        let outcome = run(&words, &input(body.clone()), &mut fake);
        assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
        assert_eq!(outcome.value, original);
        assert_eq!(fake.selected, 1);
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(fake.requests[1]["expected_context"], context());
        body.as_object_mut().unwrap().remove("expected_context");
        body["method"] = json!(method);
        assert_eq!(
            fake.requests[1]["request"], body,
            "no source read, fresh revision or candidate injection"
        );
    }
}

#[test]
fn cancel_and_package_apply_keep_original_opaque_handle_and_complete_context() {
    for (words, method) in [
        (vec!["import3d", "cancel", "opaque"], "import3d_cancel"),
        (
            vec!["function-package", "cancel", "opaque"],
            "function_package_cancel",
        ),
        (
            vec!["package", "import", "cancel", "opaque"],
            "resource_package_cancel",
        ),
        (vec!["package", "import", "apply", "opaque"], "apply"),
    ] {
        let mut fake = Fake::new(Ok(completed(json!({"status":"accepted_in_session"}))));
        let outcome = run(
            &words,
            &input(json!({"expected_context":context()})),
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 0);
        assert_eq!(
            fake.requests[1],
            json!({"method":"checked","expected_context":context(),"request":{"method":method,"prepared":"opaque"}})
        );
        let mut fake = Fake::new(Ok(json!({})));
        let outcome = run(
            &words,
            &input(json!({"expected_context":context(),"prepared":"replacement"})),
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 2);
        assert_eq!(fake.selected, 0);
    }
}

#[test]
fn legacy_imports_and_execution_grants_remain_outside_the_closed_facade() {
    for request in [
        json!({"method":"import3d_prepare","path":"/Volumes/App/codex/Cell-editor-cli/c5b/a.glb","destination":destination(),"label":"a","expected_revision":12}),
        json!({"method":"function_package_cancel","prepared":"opaque"}),
        json!({"method":"resource_package_cancel","prepared":"opaque"}),
    ] {
        let mut fake = Fake::new(Ok(json!({})));
        let outcome = run(&["request"], &input(request), &mut fake);
        assert_eq!(outcome.exit_code, 5);
        assert_eq!(fake.selected, 0);
    }
    for words in [
        vec!["function-package", "grant"],
        vec!["function-package", "execution", "grant"],
    ] {
        assert!(args::parse(words.into_iter().map(OsString::from)).is_err());
    }
}

#[test]
fn source_validation_and_strict_destination_fail_before_host_selection() {
    for mut body in [
        json!({"path":"relative.glb","destination":destination(),"label":"a"}),
        json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5b/source.obj","destination":destination(),"label":"a"}),
        json!({"path":"/Volumes/App/codex/Cell-editor-cli/c5b/source.glb","destination":{"entry":"project","id":project(),"extra":true},"label":"a"}),
    ] {
        body["expected_context"] = context();
        body["expected_revision"] = json!(12);
        let mut fake = Fake::new(Ok(json!({})));
        assert_eq!(
            run(&["import3d", "prepare"], &input(body), &mut fake).exit_code,
            2
        );
        assert_eq!(fake.selected, 0);
    }
    let mut fake = Fake::new(Ok(json!({})));
    let malformed = json!({"query":[project(),12]});
    assert_eq!(
        run(&["project", "settings"], &input(malformed), &mut fake).exit_code,
        2
    );
    assert_eq!(fake.selected, 0);
}

#[test]
fn connected_export_keeps_explicit_source_selection_and_separate_cellpack_output() {
    for source in ["author", "saved"] {
        let original = completed(
            json!({"status":"completed","source":source,"metadata_source":"current_catalog","report":{"asset_count":1},"delivery":{"status":"completed"}}),
        );
        let mut fake = Fake::new(Ok(original.clone()));
        let body = json!({"expected_context":context(),"expected_revision":12,"selection":[destination()],"source":source});
        let outcome = run(
            &[
                "package",
                "export",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5b/output.cellpack",
                "--overwrite",
            ],
            &input(body),
            &mut fake,
        );
        assert_eq!(outcome.exit_code, 0);
        assert_eq!(outcome.value, original);
        let request = &fake.requests[1];
        assert_eq!(request["expected_context"], context());
        assert_eq!(request["request"]["source"], source);
        assert_eq!(request["request"]["selection"], json!([destination()]));
        assert_eq!(request["request"]["output"]["overwrite"], true);
        assert_eq!(request["request"]["method"], "resource_package_export");
    }
}

#[test]
fn local_saved_export_is_selection_only_and_never_reuses_an_old_context() {
    let words = [
        "--project",
        "Saved.cell",
        "package",
        "export",
        "--output",
        "/Volumes/App/codex/Cell-editor-cli/c5b/local.cellpack",
    ];
    let original = json!({"status":"completed","source":"saved","metadata_source":"current_catalog","retry_safe":false});
    let mut fake = Fake::new(Ok(original.clone()));
    let outcome = run(
        &words,
        &input(json!({"selection":[destination()]})),
        &mut fake,
    );
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.value, original);
    assert_eq!(fake.selected, 0);
    assert!(fake.requests.is_empty());
    assert_eq!(fake.exported[0]["output"]["overwrite"], false);
    for bad in [
        json!({"selection":[destination()],"expected_context":context()}),
        json!({"selection":[destination()],"expected_revision":12}),
        json!({"selection":[destination()],"source":"saved"}),
        json!({"selection":[destination()],"method":"resource_package_export"}),
        json!({"selection":[{"entry":"project","id":project(),"extra":true}]}),
        json!({"selection":[]}),
        json!({"selection":vec![destination();2049]}),
    ] {
        let mut fake = Fake::new(Ok(json!({})));
        assert_eq!(run(&words, &input(bad), &mut fake).exit_code, 2);
        assert!(fake.exported.is_empty());
        assert_eq!(fake.selected, 0);
    }
}

#[test]
fn standalone_create_returns_terminal_evidence_and_no_fake_live_host() {
    for (result, expected) in [
        (
            json!({"status":"created","command_id":"original-command","closed_terminal":true,"retry_safe":false}),
            0,
        ),
        (
            json!({"status":"unknown","command_id":"original-command","closed_terminal":true,"retry_safe":false,"error":{"code":"unknown","message":"original receipt lost"},"provider_error_code":"transport"}),
            7,
        ),
        (
            json!({"status":"created_needs_open","command_id":"original-command","closed_terminal":true,"retry_safe":false,"error":{"code":"created_needs_open","message":"already created"}}),
            1,
        ),
        (
            json!({"status":"rejected","command_id":"original-command","closed_terminal":true,"retry_safe":false,"error":{"code":"already_exists","message":"explicit destination already exists"}}),
            4,
        ),
        (
            json!({"status":"rejected","command_id":"original-command","closed_terminal":true,"retry_safe":false,"error":{"code":"invalid_locator","message":"invalid explicit locator"}}),
            2,
        ),
    ] {
        let mut fake = Fake::new(Ok(result.clone()));
        let outcome = run(
            &[
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c5b/New.cell",
                "project",
                "create",
                "--name",
                "Created",
            ],
            b"",
            &mut fake,
        );
        assert_eq!(outcome.exit_code, expected);
        assert_eq!(outcome.value, result);
        assert_eq!(fake.created, ["Created"]);
        assert_eq!(fake.selected, 0);
        assert!(fake.requests.is_empty());
        assert!(outcome.value.get("session").is_none());
    }
}

#[test]
fn gui_lifecycle_and_settings_use_original_typed_protocol_without_context_refresh() {
    for (words, body, expected) in [
        (
            vec!["project", "open"],
            json!({"locator":{"kind":"desktop_path","value":"/Volumes/App/codex/Cell-editor-cli/c5b/Open.cell"},"access":"read_only","expected_session_generation":4}),
            "open",
        ),
        (
            vec!["project", "create"],
            json!({"name":"Created","locator":{"kind":"desktop_path","value":"/Volumes/App/codex/Cell-editor-cli/c5b/Create.cell"},"expected_session_generation":4}),
            "create",
        ),
    ] {
        let mut fake = Fake::new(Ok(completed(json!({"status":"opened"}))));
        assert_eq!(run(&words, &input(body.clone()), &mut fake).exit_code, 0);
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(fake.requests[0]["method"], "project");
        assert_eq!(fake.requests[0]["intent"]["intent"], expected);
        assert_eq!(fake.requests[0]["intent"]["expected_session_generation"], 4);
    }
    let mut fake = Fake::new(Ok(json!({"manifest_hash":"from-port","context":context()})));
    let query = json!({"project":project(),"expected_revision":12});
    assert_eq!(
        run(
            &["project", "settings"],
            &input(json!({"query":query})),
            &mut fake
        )
        .exit_code,
        0
    );
    assert_eq!(
        fake.requests,
        vec![json!({"method":"project_settings","query":query})]
    );
}
