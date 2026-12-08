//! Native saved-Recipe facade. The original API owns preparation, cancellation,
//! rendering, budget accounting, publication and any unsettled GPU/denoise work.
use crate::{args::CliArgs, output::CliOutcome};
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use crate::{
    args::{Command, InputSource, ProjectSource},
    output::FAILURE,
};
use cell_editor_host::automation::BridgeError;
use std::{io::Read, path::PathBuf};

/// Keep this value alive through output and process termination. Enabled callers
/// must retain/drain the original failure; dropping it is not cancellation proof.
#[must_use = "retain the original RenderFailure through output/drain; unsettled work must not be discarded"]
pub struct RecipeExecution {
    pub outcome: CliOutcome,
    /// The original Native path remains available even if an external path race
    /// made its machine-readable UTF-8 representation unavailable after delivery.
    pub report_path: Option<PathBuf>,
    #[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
    pub retained_failure: Option<cell_editor::recipe_render_job_cli::RenderFailure>,
}
impl RecipeExecution {
    pub fn has_unsettled_work(&self) -> bool {
        #[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
        {
            self.retained_failure
                .as_ref()
                .is_some_and(|failure| failure.gpu_unsettled() || failure.denoise_unsettled())
        }
        #[cfg(not(all(feature = "pathtrace", not(target_arch = "wasm32"))))]
        {
            false
        }
    }
}

/// Feature-disabled calls return before reading a body or touching any Provider.
/// Main must supply an empty reader for a terminal and the real reader for pipes.
pub fn execute(args: &CliArgs, stdin: &mut dyn Read) -> RecipeExecution {
    #[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
    {
        execute_with_cancellation(args, stdin, cell_storage::CancellationToken::default())
    }
    #[cfg(not(all(feature = "pathtrace", not(target_arch = "wasm32"))))]
    {
        let _ = (args, stdin);
        failure_outcome(BridgeError::unsupported(
            "recipe inspect/render requires the CLI pathtrace feature on Native; no project was opened",
        ))
    }
}
fn failure_outcome(error: BridgeError) -> RecipeExecution {
    RecipeExecution {
        outcome: CliOutcome::error(error),
        report_path: None,
        #[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
        retained_failure: None,
    }
}

#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
fn options(args: &CliArgs) -> Result<cell_editor::recipe_render_cli::Options, BridgeError> {
    use std::ffi::{OsStr, OsString};
    if !matches!(args.command, Command::RecipeInspect | Command::RecipeRender)
        || args.project.is_none()
        || args.instance.is_some()
        || args.session.is_some()
        || args.source != ProjectSource::Saved
        || !matches!(args.input, InputSource::Stdin)
        || args.no_wait
        || args.timeout_ms != crate::args::DEFAULT_TIMEOUT_MS
        || args.output.is_some()
        || args.overwrite
        || args.name.is_some()
    {
        return Err(BridgeError::new(
            "invalid_request",
            "recipe execution only accepts an independent Saved reader and original Recipe selectors",
        ));
    }
    let selectors = args
        .recipe
        .as_ref()
        .ok_or_else(|| BridgeError::new("invalid_request", "Recipe selectors are required"))?;
    let project = args.project.as_ref().expect("validated project");
    for path in std::iter::once(project)
        .chain(std::iter::once(&selectors.out))
        .chain(selectors.oidn_library.iter())
    {
        if path.to_str().is_none() {
            return Err(BridgeError::new(
                "invalid_request",
                "Recipe project/out/OIDN paths must have a lossless UTF-8 machine representation",
            ));
        }
    }
    // The original helper canonicalizes this existing parent before choosing
    // report_path. Check encoding only; its output/no-clobber/alias policy stays
    // authoritative, and ordinary IO failures still come from that helper.
    let parent = selectors
        .out
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    if std::fs::canonicalize(parent).is_ok_and(|parent| parent.to_str().is_none()) {
        return Err(BridgeError::new(
            "invalid_request",
            "Recipe output parent resolves to a non-UTF-8 path",
        ));
    }
    let mode = if args.command == Command::RecipeInspect {
        "inspect"
    } else {
        "render"
    };
    let pairs: [Option<(&str, &OsStr)>; 8] = [
        Some(("--project", project.as_os_str())),
        Some(("--recipe-asset", selectors.asset.as_os_str())),
        Some(("--out", selectors.out.as_os_str())),
        Some(("--mode", OsStr::new(mode))),
        selectors
            .job_timeout_secs
            .as_ref()
            .map(|value| ("--timeout", value.as_os_str())),
        selectors
            .abi
            .as_ref()
            .map(|value| ("--abi", value.as_os_str())),
        selectors
            .format
            .as_ref()
            .map(|value| ("--format", value.as_os_str())),
        selectors
            .oidn_library
            .as_ref()
            .map(|value| ("--oidn-library", value.as_os_str())),
    ];
    // Lazily yield the original at-most-eight flag/value pairs. Only the old
    // Options parser decides ABI, seconds, format and dependency-selector rules.
    cell_editor::recipe_render_cli::Options::parse_from(
        pairs
            .into_iter()
            .flatten()
            .flat_map(|(flag, value)| [OsString::from(flag), value.to_os_string()]),
    )
    .map_err(|message| BridgeError::new("invalid_request", message))
}

/// Await the original future with the caller's exact token. Cancellation never
/// returns a synthetic Pending or drops/recreates the original job. The returned
/// owner can be inspected and explicitly `retry_drain`ed by a library caller.
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
pub fn execute_with_cancellation(
    args: &CliArgs,
    stdin: &mut dyn Read,
    cancel: cell_storage::CancellationToken,
) -> RecipeExecution {
    use cell_editor::recipe_render_cli::Mode;
    let mut byte = [0u8; 1];
    match stdin.read(&mut byte) {
        Ok(0) => {}
        Ok(_) => {
            return failure_outcome(BridgeError::new(
                "invalid_request",
                "recipe inspect/render accepts no JSON/body; saved parameters cannot be overridden",
            ));
        }
        Err(error) => {
            return failure_outcome(BridgeError::new(
                "invalid_request",
                format!("cannot inspect Recipe input: {error}"),
            ));
        }
    }
    let options = match options(args) {
        Ok(options) => options,
        Err(error) => return failure_outcome(error),
    };
    match options.mode {
        Mode::Inspect => match pollster::block_on(cell_editor::recipe_render_cli::inspect_recipe(
            options, cancel,
        )) {
            Ok(inspection) => success(
                "inspect",
                inspection.report_path().to_owned(),
                inspection.warnings(),
            ),
            Err(message) => failure_outcome(BridgeError::new("recipe_failed", message)),
        },
        Mode::Render => match pollster::block_on(cell_editor::recipe_render_job_cli::render_recipe(
            options, cancel,
        )) {
            Ok(result) => success("render", result.report_path, &result.warnings),
            Err(failure) => {
                let mut outcome =
                    CliOutcome::error(BridgeError::new("recipe_failed", failure.to_string()));
                let value = outcome
                    .value
                    .as_object_mut()
                    .expect("error outcome is an object");
                value.insert("mode".into(), serde_json::json!("render"));
                value.insert(
                    "source_policy".into(),
                    serde_json::json!("saved_recipe_read_only"),
                );
                value.insert(
                    "gpu_unsettled".into(),
                    serde_json::json!(failure.gpu_unsettled()),
                );
                value.insert(
                    "denoise_unsettled".into(),
                    serde_json::json!(failure.denoise_unsettled()),
                );
                value.insert(
                    "retained_denoise_known_peak_bytes".into(),
                    serde_json::json!(failure.retained_denoise_known_peak_bytes()),
                );
                value.insert("retry_safe".into(), serde_json::json!(false));
                RecipeExecution {
                    outcome,
                    report_path: None,
                    retained_failure: Some(failure),
                }
            }
        },
    }
}
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
fn success(mode: &str, path: PathBuf, warnings: &[String]) -> RecipeExecution {
    let outcome = if let Some(path) = path.to_str() {
        CliOutcome::value(
            serde_json::json!({"mode":mode,"source_policy":"saved_recipe_read_only","report_path":path,"warnings":warnings,"retry_safe":false}),
        )
    } else {
        // No lossy locator or post-delivery serialization panic. The library
        // result still owns the exact Native path and the CLI reports failure.
        let mut outcome = CliOutcome::error(BridgeError::new(
            "recipe_report_path_unavailable",
            "completed Recipe report path has no lossless UTF-8 representation",
        ));
        let value = outcome.value.as_object_mut().unwrap();
        value.insert("completed_report_available".into(), serde_json::json!(true));
        value.insert("report_path".into(), serde_json::Value::Null);
        value.insert("warnings".into(), serde_json::json!(warnings));
        outcome.exit_code = FAILURE;
        outcome
    };
    RecipeExecution {
        outcome,
        report_path: Some(path),
        retained_failure: None,
    }
}

#[cfg(all(test, feature = "pathtrace", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::{ffi::OsString, time::Duration};
    #[test]
    fn recipe_seconds_deadline_and_container_are_the_original_options_not_transport_wait() {
        let args = crate::args::parse(
            [
                "recipe",
                "render",
                "--project",
                "/Volumes/App/codex/Cell-editor-cli/c5c/no-source/Project.cell",
                "--recipe-asset",
                "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
                "--out",
                "/Volumes/App/codex/Cell-editor-cli/c5c/options-only-output",
                "--job-timeout-secs",
                "7",
                "--abi",
                "extended8",
                "--format",
                "exr",
                "--oidn-library",
                "/Volumes/App/codex/Cell-editor-cli/c5c/explicit-oidn.dylib",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert_eq!(args.timeout_ms, crate::args::DEFAULT_TIMEOUT_MS);
        let parsed = options(&args).unwrap();
        assert_eq!(parsed.timeout, Duration::from_secs(7));
        assert_eq!(parsed.mode, cell_editor::recipe_render_cli::Mode::Render);
        assert_eq!(
            parsed.format,
            cell_editor::recipe_render_cli::OutputFormat::Exr
        );
        assert_eq!(parsed.oidn_library, args.recipe.unwrap().oidn_library);
    }
    #[test]
    fn original_options_rejects_inspect_exr_and_invalid_seconds_before_source_io() {
        for (flag, value) in [
            ("--format", "exr"),
            ("--job-timeout-secs", "0"),
            ("--abi", "unsupported"),
        ] {
            let args = crate::args::parse(
                [
                    "recipe",
                    "inspect",
                    "--project",
                    "/Volumes/App/codex/Cell-editor-cli/c5c/no-source/Project.cell",
                    "--recipe-asset",
                    "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
                    "--out",
                    "/Volumes/App/codex/Cell-editor-cli/c5c/options-only-output",
                    flag,
                    value,
                ]
                .into_iter()
                .map(OsString::from),
            )
            .unwrap();
            let result = execute(&args, &mut std::io::empty());
            assert_eq!(result.outcome.exit_code, 2);
            assert!(result.retained_failure.is_none());
            assert!(result.report_path.is_none());
        }
    }
}
