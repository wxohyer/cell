//! The Recipe facade has a separate lifetime-owning boundary, not a transport RPC.
use cell_editor_host::automation::{BridgeError, Instance, Reply};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    recipe, run_with_transport,
};
use std::{
    ffi::OsString,
    io::{self, Read},
};

fn arguments(mode: &str) -> args::CliArgs {
    args::parse(
        [
            "recipe",
            mode,
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c6-prep/no-source/Project.cell",
            "--recipe-asset",
            "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "--out",
            "/Volumes/App/codex/Cell-editor-cli/c6-prep/no-recipe-output",
        ]
        .into_iter()
        .map(OsString::from),
    )
    .unwrap()
}
struct PanicRead;
impl Read for PanicRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("this path must not read stdin")
    }
}
struct PanicTransport;
impl Transport for PanicTransport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("no transport discovery")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        panic!("no Provider or connection selection")
    }
    fn request(&mut self, _: &Instance, _: ReadRequest) -> Reply {
        panic!("no Native RPC")
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("no fabricated operation receipt")
    }
}

#[test]
fn recipe_cannot_use_transport_api_that_would_discard_its_failure_owner() {
    for mode in ["inspect", "render"] {
        let outcome = run_with_transport(arguments(mode), &mut PanicRead, &mut PanicTransport);
        assert_eq!(outcome.exit_code, 5);
        assert_eq!(outcome.value["error"]["code"], "unsupported");
    }
}

#[cfg(not(all(feature = "pathtrace", not(target_arch = "wasm32"))))]
#[test]
fn disabled_recipe_feature_returns_unsupported_before_input_or_provider() {
    for mode in ["inspect", "render"] {
        let execution = recipe::execute(&arguments(mode), &mut PanicRead);
        assert_eq!(execution.outcome.exit_code, 5);
        assert!(!execution.has_unsettled_work());
        assert!(execution.report_path.is_none());
    }
}

#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
#[test]
fn enabled_recipe_rejects_body_before_starting_the_original_helper() {
    for mode in ["inspect", "render"] {
        let execution = recipe::execute(&arguments(mode), &mut &br#"{"size":[1,1]}"#[..]);
        assert_eq!(execution.outcome.exit_code, 2);
        assert_eq!(execution.outcome.value["error"]["code"], "invalid_request");
        assert!(execution.report_path.is_none());
        assert!(execution.retained_failure.is_none());
        assert!(!execution.has_unsettled_work());
    }
}

#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
#[test]
fn actual_original_render_failure_is_retained_even_when_outer_output_fails() {
    use std::io::Write;
    struct BrokenOutput;
    impl Write for BrokenOutput {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "controlled output failure",
            ))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let cancel = cell_storage::CancellationToken::default();
    cancel.cancel();
    let mut execution =
        recipe::execute_with_cancellation(&arguments("render"), &mut io::empty(), cancel);
    assert_eq!(execution.outcome.exit_code, 1);
    assert!(
        execution.retained_failure.is_some(),
        "the original failure cannot be erased into BridgeError"
    );
    assert!(cell_editor_cli::output::write(&execution.outcome, true, &mut BrokenOutput).is_err());
    assert!(
        execution.retained_failure.is_some(),
        "outer writer failure must not retire the original owner"
    );
    assert!(
        !execution.has_unsettled_work(),
        "pre-cancelled fixture has no submitted GPU work"
    );
    execution
        .retained_failure
        .as_mut()
        .unwrap()
        .retry_drain()
        .unwrap();
    assert!(!execution.has_unsettled_work());
}

#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32"), unix))]
#[test]
fn recipe_machine_paths_reject_non_utf8_before_provider_or_delivery() {
    use std::os::unix::ffi::OsStringExt;
    let args = args::parse([
        OsString::from("recipe"),
        OsString::from("inspect"),
        OsString::from("--project"),
        OsString::from("/Volumes/App/codex/Cell-editor-cli/c6-prep/no-source/Project.cell"),
        OsString::from("--recipe-asset"),
        OsString::from("asset:01a13a2a-0917-75e0-9d36-729bae92ca15"),
        OsString::from("--out"),
        OsString::from_vec(b"/Volumes/App/codex/Cell-editor-cli/c6-prep/\xff".to_vec()),
    ])
    .unwrap();
    let execution = recipe::execute(&args, &mut io::empty());
    assert_eq!(execution.outcome.exit_code, 2);
    assert!(execution.report_path.is_none());
    assert!(execution.retained_failure.is_none());
}
