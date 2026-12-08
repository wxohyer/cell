//! Exercises the installed process boundary without requiring a GUI instance.
use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], input: &[u8]) -> (i32, Value, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cell_editor_cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("CLI starts");
    if !input.is_empty() {
        // A bounded reader can close stdin before this writer finishes an oversized input.
        let _ = child.stdin.take().unwrap().write_all(input);
    } else {
        drop(child.stdin.take());
    }
    let output = child.wait_with_output().expect("CLI exits");
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 stdout");
    let value: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("one JSON reply required: {error}; stdout={stdout:?}"));
    assert_eq!(value["schema_id"], "cell.automation_cli_reply");
    assert_eq!(value["schema_version"], 1);
    assert!(value.get("value").is_some());
    (
        output.status.code().unwrap(),
        value["value"].clone(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn help_and_version_are_available_without_gui() {
    for args in [["--json", "--help"], ["--json", "--version"]] {
        assert_eq!(run(&args, b"").0, 0, "{args:?}");
    }
}

#[test]
fn syntax_errors_have_input_exit_and_one_reply() {
    for args in [
        vec!["--json", "--instance"],
        vec!["--json", "nonsense"],
        vec!["--json", "instances", "--file", "-"],
        vec!["--json", "request", "--timeout-ms", "30001"],
        vec!["--json", "request", "--timeout-ms", "-1"],
        vec!["--json", "operation", "wait", "op", "--no-wait"],
    ] {
        assert_eq!(run(&args, b"").0, 2, "{args:?}");
    }
}

#[test]
fn unsupported_modes_and_legacy_aliases_fail_before_connecting() {
    for command in [
        "prepare", "apply", "save", "undo", "redo", "headless", "ack", "saveall",
    ] {
        assert_eq!(run(&["--json", command], b"").0, 5, "{command}");
    }
    // `mcp` is protocol-only stdio and rejects --json.
    assert_eq!(run(&["--json", "mcp"], b"").0, 2);
    assert_eq!(run(&["--json", "session", "serve", "--write"], b"").0, 2);
    assert_eq!(
        run(
            &[
                "--json",
                "--session",
                "00000000-0000-4000-8000-000000000001",
                "project",
                "info"
            ],
            b""
        )
        .0,
        6
    );
}

#[test]
fn raw_input_is_validated_before_instance_selection() {
    for input in [
        b"{".as_slice(),
        b"[]",
        b"null",
        b"{\"method\":\"state\",\"extra\":true}",
        b"{\"method\":\"state\",\"method\":\"state\"}",
        b"{\"method\":\"no_such_method\"}",
        br#"{"method":"query","query":[1,"asset:01a13a2a-0917-75e0-9d36-729bae92ca15",{"scope":null,"kinds":[],"include_descendants":false,"cursor":null,"limit":null}]}"#,
        br#"{"method":"query","query":{"schema_version":1,"asset":"asset:01a13a2a-0917-75e0-9d36-729bae92ca15","query":[null,[],false,null,null]}}"#,
        br#"{"method":"query","query":{"schema_version":1,"asset":"asset:01a13a2a-0917-75e0-9d36-729bae92ca15","extra":true,"query":{"kinds":[],"include_descendants":false}}}"#,
    ] {
        assert_eq!(run(&["--json", "request"], input).0, 2, "input={input:?}");
    }
    let oversized = vec![b' '; 4 * 1024 * 1024 + 1];
    assert_eq!(run(&["--json", "request"], &oversized).0, 2);
    let nested = format!("{}0{}", "[".repeat(300), "]".repeat(300));
    assert_eq!(run(&["--json", "request"], nested.as_bytes()).0, 2);
}

#[test]
fn grouped_commands_reject_method_injection() {
    for args in [
        vec!["--json", "asset", "list"],
        vec!["--json", "document", "query"],
        vec!["--json", "document", "discover"],
        vec!["--json", "entrypoint"],
    ] {
        assert_eq!(
            run(&args, br#"{"method":"apply","prepared":"opaque"}"#).0,
            2
        );
    }
}

#[test]
fn raw_requests_cannot_escape_readonly_capabilities() {
    for input in [
        r#"{"method":"apply","prepared":"opaque"}"#,
        r#"{"method":"save_all","expected_revision":0}"#,
        r#"{"method":"save_document","asset":"asset:01a13a2a-0917-75e0-9d36-729bae92ca15","expected_revision":0}"#,
        r#"{"method":"history","redo":false,"expected_revision":0}"#,
        r#"{"method":"preview_observe","expected_generation":null}"#,
    ] {
        let (code, _, _) = run(&["--json", "request"], input.as_bytes());
        assert!(
            code == 5,
            "write must fail before connecting: {input}: {code}"
        );
    }
}

#[test]
fn file_input_obeys_same_strict_codec_and_budget_as_stdin() {
    let root = std::path::Path::new("/Volumes/App/codex/Cell-editor-cli/c6-prep/test-inputs");
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(format!("invalid-{}.json", std::process::id()));
    for bytes in [
        b"{\"method\":\"state\",\"extra\":true}".to_vec(),
        vec![b' '; 4 * 1024 * 1024 + 1],
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            run(
                &["--json", "request", "--file", path.to_str().unwrap()],
                b""
            )
            .0,
            2
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn strict_author_commands_require_context_before_connecting() {
    for args in [
        vec!["--json", "command", "prepare"],
        vec!["--json", "command", "apply", "opaque"],
        vec!["--json", "project", "save"],
        vec!["--json", "document", "save"],
        vec!["--json", "history", "undo"],
        vec!["--json", "history", "redo"],
        vec!["--json", "project", "save-settings"],
        vec!["--json", "session", "close"],
        vec!["--json", "session", "discard"],
        vec!["--json", "recovery", "restore"],
        vec!["--json", "recovery", "reconcile"],
    ] {
        assert_eq!(run(&args, br#"{}"#).0, 2, "{args:?}");
    }
}

#[test]
fn independent_input_and_capability_rejections_precede_project_open() {
    // This deliberately absent path would fail a provider open. Input/schema and
    // unsupported capabilities must instead produce their own precise failure.
    let missing = "/Volumes/App/codex/Cell-editor-cli/c3/no-such-project/Project.cell";
    for (input, expected) in [
        (r#"{"method":"state","extra":true}"#, 2),
        (r#"{"method":"state","method":"state"}"#, 2),
        (r#"{"method":"operation","operation":"old-operation"}"#, 5),
        (
            r#"{"method":"checked","expected_context":{"host_startup":"observed","session_generation":1,"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","published_revision":0,"author_cursor":null},"request":{"method":"save_all","expected_revision":0}}"#,
            5,
        ),
        (
            r#"{"method":"preview_observe","expected_generation":null}"#,
            5,
        ),
    ] {
        let (exit, value, _) = run(
            &["--json", "--project", missing, "request"],
            input.as_bytes(),
        );
        assert_eq!(exit, expected, "{input}: {value}");
    }
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                missing,
                "operation",
                "get",
                "old-operation"
            ],
            b""
        )
        .0,
        5
    );
    assert_eq!(run(&["--json", "--project", missing, "--help"], b"").0, 0);
}

#[test]
fn session_selector_and_serve_validation_precede_host_open() {
    let missing = "/Volumes/App/codex/Cell-editor-cli/c4/c4a/no-such-project/Project.cell";
    for args in [
        vec!["--json", "session", "serve", "--project", missing],
        vec!["--json", "session", "serve", "--write"],
        vec![
            "--json",
            "session",
            "serve",
            "--project",
            missing,
            "--write",
            "--source",
            "author",
        ],
        vec![
            "--json",
            "session",
            "serve",
            "--project",
            missing,
            "--write",
            "--file",
            "-",
        ],
        vec![
            "--json",
            "--session",
            "stale",
            "--instance",
            "gui",
            "attach",
        ],
        vec![
            "--json",
            "--session",
            "stale",
            "--project",
            missing,
            "attach",
        ],
        vec![
            "--json",
            "--session",
            "stale",
            "--source",
            "saved",
            "attach",
        ],
        vec!["--json", "--session", "stale", "session", "list"],
    ] {
        let (exit, value, _) = run(&args, b"");
        assert_eq!(exit, 2, "{args:?}: {value}");
        assert_eq!(value["error"]["code"], "invalid_request");
    }
    for input in [
        br#"{"method":"state","extra":true}"#.as_slice(),
        br#"{"method":"state","method":"state"}"#,
        br#"{"method":"checked","expected_context":{},"request":{"method":"save_all","expected_revision":0}}"#,
    ] {
        let (exit, _, _) = run(&["--json", "--session", "stale", "request"], input);
        assert_eq!(exit, 2, "{input:?}");
    }
}

#[test]
fn c4b_legacy_writes_and_c3_capability_escalation_fail_before_connecting() {
    let context = serde_json::json!({
        "host_startup":"original-startup", "session_generation":7,
        "project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15",
        "published_revision":0, "author_cursor":null,
    });
    for request in [
        serde_json::json!({"method":"save_settings","expected_revision":0}),
        serde_json::json!({"method":"discard_all","expected_revision":0}),
        serde_json::json!({"method":"session_close","expected_revision":0}),
        serde_json::json!({"method":"recovery_reconcile","operation":"original-restore"}),
    ] {
        let input = serde_json::to_vec(&request).unwrap();
        let (exit, value, _) = run(&["--json", "request"], &input);
        assert_eq!(exit, 5, "{request}: {value}");
        let checked =
            serde_json::json!({"method":"checked","expected_context":context,"request":request});
        let input = serde_json::to_vec(&checked).unwrap();
        let (exit, value, _) = run(
            &[
                "--json",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c4/c4b/no-such-project/Project.cell",
                "request",
            ],
            &input,
        );
        assert_eq!(exit, 5, "{checked}: {value}");
    }
    for args in [vec!["session", "status"], vec!["recovery", "list"]] {
        let mut all = vec![
            "--json",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c4/c4b/no-such-project/Project.cell",
        ];
        all.extend(args);
        assert_eq!(run(&all, b"").0, 5);
    }
}

#[test]
fn batch_strict_json_and_literal_preflight_fail_without_a_host() {
    for input in [
        br#"{"schema_id":"cell.automation_cli_batch","schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"read","request":{"method":"state"}}]}"#.as_slice(),
        br#"{"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"read","request":{"method":"state"},"request":{"method":"state"}}]}"#,
        br#"{"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[],"unknown":true}"#,
        br#"{"schema_id":"cell.automation_cli_batch","schema_version":2,"steps":[{"id":"read","request":{"method":"state"}}]}"#,
        br#"{"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"read","request":{"method":"state"}},{"id":"bad","request":{"method":"state","extra":true}}]}"#,
        br#"{"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"write","request":{"method":"save_all","expected_revision":0},"bind":{"/expected_context":{"step":"later","pointer":"/context"}}},{"id":"later","request":{"method":"session_status"}}]}"#,
    ] {
        let (exit,value,_)=run(&["--json","batch","--file","-"],input);
        assert_eq!(exit,2,"{value}");assert_eq!(value["batch"]["status"],"rejected");assert_eq!(value["batch"]["steps"],serde_json::json!([]));
    }
    let nested = format!("{}0{}", "[".repeat(300), "]".repeat(300));
    assert_eq!(
        run(&["--json", "batch", "--file", "-"], nested.as_bytes()).0,
        2
    );
}

#[test]
fn batch_never_opens_an_independent_writer_and_requires_explicit_file() {
    assert_eq!(run(&["--json", "batch"], b"").0, 2);
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c4/c4c/no-project/Project.cell",
                "batch",
                "--file",
                "/Volumes/App/codex/Cell-editor-cli/c4/c4c/no-batch.json"
            ],
            b""
        )
        .0,
        5
    );
    let input=br#"{"schema_id":"cell.automation_cli_batch","schema_version":1,"steps":[{"id":"read","request":{"method":"state"}}]}"#;
    let (exit, value, _) = run(
        &[
            "--json",
            "--session",
            "00000000-0000-4000-8000-000000000001",
            "batch",
            "--file",
            "-",
        ],
        input,
    );
    assert_eq!(exit, 6, "{value}");
    assert_eq!(value["batch"]["successful_prefix"], 0);
    assert_eq!(value["batch"]["steps"][0]["dispatched"], false);
}

#[test]
fn batch_file_input_keeps_the_same_four_mib_limit() {
    let root = std::path::Path::new("/Volumes/App/codex/Cell-editor-cli/c6-prep/batch-test-inputs");
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(format!("oversized-batch-{}.json", std::process::id()));
    std::fs::write(&path, vec![b' '; 4 * 1024 * 1024 + 1]).unwrap();
    let (exit, value, _) = run(&["--json", "batch", "--file", path.to_str().unwrap()], b"");
    assert_eq!(exit, 2);
    assert_eq!(value["batch"]["status"], "rejected");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn explicit_ack_process_keeps_id_and_c3_policy_without_wait_controls() {
    for args in [
        vec!["--json", "operation", "ack"],
        vec!["--json", "operation", "ack", "original", "--no-wait"],
        vec![
            "--json",
            "operation",
            "ack",
            "original",
            "--timeout-ms",
            "0",
        ],
    ] {
        assert_eq!(run(&args, b"").0, 2);
    }
    let (exit, value, _) = run(
        &[
            "--json",
            "--session",
            "00000000-0000-4000-8000-000000000001",
            "operation",
            "ack",
            "original",
        ],
        b"",
    );
    assert_eq!(exit, 7);
    assert_eq!(value["error"]["operation"], "original");
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c4/c4c/no-project/Project.cell",
                "operation",
                "ack",
                "original"
            ],
            b""
        )
        .0,
        5
    );
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c4/c4c/no-project/Project.cell",
                "request"
            ],
            br#"{"method":"operation_ack","operation":"original"}"#
        )
        .0,
        5
    );
    let oversized = serde_json::to_vec(
        &serde_json::json!({"method":"operation_ack","operation":"x".repeat(129)}),
    )
    .unwrap();
    assert_eq!(run(&["--json", "request"], &oversized).0, 2);
}

#[test]
fn publication_process_rejects_invalid_flags_and_source_before_any_project_open() {
    for args in [
        vec!["--json", "publish"],
        vec!["--json", "publish", "--output", "relative.cellapp"],
        vec!["--json", "validate", "--profile", "unsupported"],
        vec!["--json", "validate", "--overwrite"],
        vec![
            "--json",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5a/no-project/Project.cell",
            "validate",
            "--file",
            "-",
        ],
        vec![
            "--json",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5a/no-project/Project.cell",
            "validate",
            "--no-wait",
        ],
    ] {
        assert_eq!(run(&args, b"").0, 2, "{args:?}");
    }
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c5a/no-project/Project.cell",
                "--source",
                "author",
                "validate"
            ],
            b""
        )
        .0,
        5
    );
    let (exit, value, _) = run(
        &[
            "--json",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5a/no-project/Project.cell",
            "validate",
        ],
        br#"{"expected_revision":0}"#,
    );
    assert_eq!(exit, 2);
    assert_eq!(value["error"]["code"], "invalid_request");
}

#[test]
fn publication_process_preserves_closed_checked_and_fixed_profile_contract() {
    for args in [
        vec!["--json", "validate"],
        vec![
            "--json",
            "publish",
            "--output",
            "/Volumes/App/codex/Cell-editor-cli/c5a/source-test.cellapp",
        ],
    ] {
        assert_eq!(run(&args, br#"{}"#).0, 2);
    }
    for input in [br#"{"method":"validate_saved","profile":"native.raster","expected_revision":0}"#.as_slice(),br#"{"method":"publish_saved","profile":"native.raster","expected_revision":0,"output":{"path":"/Volumes/App/codex/Cell-editor-cli/c5a/raw.cellapp","overwrite":false}}"#] {
        assert_eq!(run(&["--json","request"],input).0,5);
    }
    assert_eq!(
        run(
            &["--json", "request"],
            br#"{"method":"validate_saved","profile":"arbitrary.label","expected_revision":0}"#
        )
        .0,
        2
    );
}

#[test]
fn local_saved_settings_opens_provider_and_rejects_historical_export_before_open() {
    let missing = "/Volumes/App/codex/Cell-editor-cli/c5b/no-project/Project.cell";
    let project = serde_json::json!("project:01a13a2a-0917-75e0-9d36-729bae92ca15");
    let query =
        serde_json::to_vec(&serde_json::json!({"query":{"project":project,"expected_revision":0}}))
            .unwrap();
    let (exit, value, _) = run(
        &[
            "--json",
            "--project",
            missing,
            "--source",
            "saved",
            "project",
            "settings",
        ],
        &query,
    );
    assert_eq!(exit, 1);
    assert_eq!(value["error"]["code"], "not_found");
    for body in [
        serde_json::json!({"selection":[],"expected_context":{}}),
        serde_json::json!({"selection":[],"source":"saved"}),
        serde_json::json!({"selection":[],"method":"resource_package_export"}),
    ] {
        let input = serde_json::to_vec(&body).unwrap();
        assert_eq!(
            run(
                &[
                    "--json",
                    "--project",
                    missing,
                    "package",
                    "export",
                    "--output",
                    "/Volumes/App/codex/Cell-editor-cli/c5b/not-created.cellpack"
                ],
                &input
            )
            .0,
            2
        );
    }
    assert_eq!(
        run(
            &[
                "--json",
                "--project",
                missing,
                "project",
                "create",
                "--name",
                "NotCreated"
            ],
            br#"{"expected_context":{}}"#
        )
        .0,
        2
    );
    let (exit, value, _) = run(&["--json", "--project", missing, "project", "open"], b"");
    assert_eq!(exit, 1);
    assert_eq!(value["error"]["code"], "not_found");
}

#[test]
fn c5b_input_shape_and_original_checked_import_contract_are_not_weakened() {
    for args in [
        vec!["--json", "import3d", "prepare"],
        vec!["--json", "import3d", "cancel", "opaque"],
        vec!["--json", "function-package", "prepare"],
        vec!["--json", "package", "import", "prepare"],
        vec!["--json", "package", "import", "apply", "opaque"],
    ] {
        assert_eq!(run(&args, br#"{}"#).0, 2);
    }
    assert_eq!(
        run(
            &["--json", "request"],
            br#"{"method":"resource_package_cancel","prepared":"opaque"}"#
        )
        .0,
        5
    );
    assert_eq!(
        run(
            &["--json", "request"],
            br#"{"method":"import3d_cancel","prepared":"opaque"}"#
        )
        .0,
        5
    );
    assert_eq!(
        run(
            &[
                "--json",
                "package",
                "export",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5b/wrong.cellapp"
            ],
            b""
        )
        .0,
        2
    );
    assert_eq!(
        run(
            &[
                "--json",
                "publish",
                "--output",
                "/Volumes/App/codex/Cell-editor-cli/c5b/wrong.cellpack"
            ],
            b""
        )
        .0,
        2
    );
    let base = serde_json::json!({"method":"checked","expected_context":{"host_startup":"original","session_generation":1,"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","published_revision":0,"author_cursor":null},"request":{"method":"resource_package_export","source":"saved","selection":[{"entry":"project","id":"project:01a13a2a-0917-75e0-9d36-729bae92ca15"}],"expected_revision":0,"output":{"path":"/Volumes/App/codex/Cell-editor-cli/c5b/no.cellpack","overwrite":false}}});
    for field in ["source", "output"] {
        let mut bad = base.clone();
        bad["request"][field] = if field == "source" {
            serde_json::json!({"saved":null})
        } else {
            serde_json::json!(["/tmp/no.cellpack", false])
        };
        assert_eq!(
            run(&["--json", "request"], &serde_json::to_vec(&bad).unwrap()).0,
            2
        );
    }
}

#[cfg(not(feature = "pathtrace"))]
#[test]
fn recipe_feature_off_is_machine_readable_without_opening_source_or_output() {
    let out = format!(
        "/Volumes/App/codex/Cell-editor-cli/c6-prep/feature-off-never-created-{}",
        std::process::id()
    );
    assert!(!std::path::Path::new(&out).exists());
    for mode in ["inspect", "render"] {
        let (exit, value, _) = run(
            &[
                "--json",
                "recipe",
                mode,
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c6-prep/no-project/Project.cell",
                "--recipe-asset",
                "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
                "--out",
                &out,
            ],
            br#"{"size":[16,16]}"#,
        );
        assert_eq!(exit, 5);
        assert_eq!(value["error"]["code"], "unsupported");
        assert!(!std::path::Path::new(&out).exists());
    }
}

#[cfg(not(feature = "runtime"))]
#[test]
fn runtime_feature_off_named_and_raw_requests_remain_machine_readable_and_closed() {
    for words in [
        vec!["--json", "--session", "not-opened", "run", "start"],
        vec!["--json", "--instance", "not-opened", "runtime", "debug"],
        vec![
            "--json",
            "--session",
            "not-opened",
            "function-package",
            "execution",
            "grant",
        ],
    ] {
        let (code, value, _) = run(&words, b"invalid body must not be parsed");
        assert_eq!(code, 5);
        assert!(value.get("error").is_some());
    }
    assert_eq!(
        run(
            &["--json", "--session", "not-opened", "request"],
            br#"{"method":"runtime","intent":{"intent":"observe","run":null}}"#
        )
        .0,
        5
    );
}

#[cfg(feature = "runtime")]
#[test]
fn enabled_runtime_process_rejects_local_writer_gui_trial_and_incomplete_lease_before_connection() {
    let project = "/Volumes/App/codex/Cell-editor-cli/c6-prep/no-source/Project.cell";
    assert_eq!(
        run(&["--json", "--project", project, "run", "start"], b"unread").0,
        5
    );
    assert_eq!(
        run(
            &["--json", "--project", project, "request"],
            br#"{"method":"runtime","intent":{"intent":"observe","run":null}}"#
        )
        .0,
        5
    );
    assert_eq!(
        run(
            &["--json", "--instance", "missing", "run", "graph-trial"],
            b"unread"
        )
        .0,
        5
    );
    assert_eq!(
        run(
            &["--json", "--session", "missing", "runtime", "debug"],
            br#"{"control":{"action":"continue","lease":{}}}"#
        )
        .0,
        2
    );
    assert_eq!(
        run(&["--json", "--session", "missing", "run", "observe"], b"{}").0,
        2
    );
}
