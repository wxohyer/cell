//! Cell Editor CLI 参数与子命令解析实现。

use super::*;

/// Parse arguments after argv[0], retaining file paths as native `OsString`s.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<CliArgs, ParseError> {
    let mut args = args.into_iter();
    let mut json = false;
    let mut instance = None;
    let mut session = None;
    let mut write = false;
    let mut project = None;
    let mut document_project = false;
    let mut source = None;
    let mut agent = false;
    let mut input = None;
    let mut timeout_ms = None;
    let mut no_wait = false;
    let mut profile = None;
    let mut output = None;
    let mut overwrite = false;
    let mut name = None;
    let mut creation_profile = None;
    let mut recipe_asset = None;
    let mut recipe_out = None;
    let mut recipe_timeout = None;
    let mut recipe_abi = None;
    let mut recipe_format = None;
    let mut recipe_oidn = None;
    let mut help = false;
    let mut version = false;
    let mut words = Vec::new();

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--json") => set_flag(&mut json, "--json")?,
            Some("--agent") => set_flag(&mut agent, "--agent")?,
            Some("--instance") => {
                if instance.is_some() {
                    return Err(ParseError::invalid("--instance may be specified only once"));
                }
                instance = Some(text_value(&mut args, "--instance")?);
            }
            Some("--project") => {
                if project.is_some() {
                    return Err(ParseError::invalid("--project may be specified only once"));
                }
                project = Some(PathBuf::from(option_value(&mut args, "--project", false)?));
            }
            Some("--document-project") => set_flag(&mut document_project, "--document-project")?,
            Some("--source") => {
                if source.is_some() {
                    return Err(ParseError::invalid("--source may be specified only once"));
                }
                source = Some(match text_value(&mut args, "--source")?.as_str() {
                    "author" => ProjectSource::Author,
                    "saved" => ProjectSource::Saved,
                    _ => return Err(ParseError::invalid("--source requires author or saved")),
                });
            }
            Some("--recipe-asset") => {
                if recipe_asset.is_some() {
                    return Err(ParseError::invalid(
                        "--recipe-asset may be specified only once",
                    ));
                }
                recipe_asset = Some(option_value(&mut args, "--recipe-asset", false)?);
            }
            Some("--out") => {
                if recipe_out.is_some() {
                    return Err(ParseError::invalid("--out may be specified only once"));
                }
                recipe_out = Some(PathBuf::from(option_value(&mut args, "--out", false)?));
            }
            Some("--job-timeout-secs") => {
                if recipe_timeout.is_some() {
                    return Err(ParseError::invalid(
                        "--job-timeout-secs may be specified only once",
                    ));
                }
                recipe_timeout = Some(option_value(&mut args, "--job-timeout-secs", false)?);
            }
            Some("--abi") => {
                if recipe_abi.is_some() {
                    return Err(ParseError::invalid("--abi may be specified only once"));
                }
                recipe_abi = Some(option_value(&mut args, "--abi", false)?);
            }
            Some("--format") => {
                if recipe_format.is_some() {
                    return Err(ParseError::invalid("--format may be specified only once"));
                }
                recipe_format = Some(option_value(&mut args, "--format", false)?);
            }
            Some("--oidn-library") => {
                if recipe_oidn.is_some() {
                    return Err(ParseError::invalid(
                        "--oidn-library may be specified only once",
                    ));
                }
                recipe_oidn = Some(PathBuf::from(option_value(
                    &mut args,
                    "--oidn-library",
                    false,
                )?));
            }
            Some("--name") => {
                if name.is_some() {
                    return Err(ParseError::invalid("--name may be specified only once"));
                }
                name = Some(text_value(&mut args, "--name")?);
            }
            Some("--creation-profile") => {
                if creation_profile.is_some() {
                    return Err(ParseError::invalid(
                        "--creation-profile may be specified only once",
                    ));
                }
                let value = text_value(&mut args, "--creation-profile")?;
                if value.is_empty()
                    || value.len() > 128
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return Err(ParseError::invalid(
                        "--creation-profile requires an exact registered ASCII profile ID (1..128 bytes)",
                    ));
                }
                creation_profile = Some(value);
            }
            Some("--profile") => {
                if profile.is_some() {
                    return Err(ParseError::invalid("--profile may be specified only once"));
                }
                profile = Some(
                    text_value(&mut args, "--profile")?
                        .parse::<PublicationProfile>()
                        .map_err(ParseError::invalid)?,
                );
            }
            Some("--output") => {
                if output.is_some() {
                    return Err(ParseError::invalid("--output may be specified only once"));
                }
                output = Some(PathBuf::from(option_value(&mut args, "--output", false)?));
            }
            Some("--overwrite") => set_flag(&mut overwrite, "--overwrite")?,
            Some("--file") => {
                if input.is_some() {
                    return Err(ParseError::invalid("--file may be specified only once"));
                }
                let path = option_value(&mut args, "--file", true)?;
                input = Some(if path == "-" {
                    InputSource::Stdin
                } else {
                    InputSource::File(PathBuf::from(path))
                });
            }
            Some("--timeout-ms") => {
                if timeout_ms.is_some() {
                    return Err(ParseError::invalid(
                        "--timeout-ms may be specified only once",
                    ));
                }
                let value = text_value(&mut args, "--timeout-ms")?;
                if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(ParseError::invalid(
                        "--timeout-ms requires an integer from 0 to 30000",
                    ));
                }
                timeout_ms = Some(
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|value| *value <= MAX_TIMEOUT_MS)
                        .ok_or_else(|| {
                            ParseError::invalid("--timeout-ms must be between 0 and 30000")
                        })?,
                );
            }
            Some("--no-wait") => set_flag(&mut no_wait, "--no-wait")?,
            Some("--help" | "-h") => set_flag(&mut help, "--help")?,
            Some("--version" | "-V") => set_flag(&mut version, "--version")?,
            Some("--session") => {
                if session.is_some() {
                    return Err(ParseError::invalid("--session may be specified only once"));
                }
                session = Some(text_value(&mut args, "--session")?);
            }
            Some("--write") => set_flag(&mut write, "--write")?,
            _ if arg.as_encoded_bytes().starts_with(b"-") => {
                // The command itself is unavailable; do not reinterpret its
                // future options (for example `session recover --discard`) as a
                // current command or give it a dispatchable fallback.
                if let Err(error) = parse_command(&words)
                    && error.kind == ParseErrorKind::Unavailable
                {
                    return Err(error);
                }
                return Err(ParseError::invalid(format!(
                    "unknown option {}; use --help (option values use a separate argument)",
                    arg.to_string_lossy()
                )));
            }
            _ => {
                let word = arg.into_string().map_err(|_| {
                    ParseError::invalid("command names and operation IDs must be valid UTF-8")
                })?;
                if word.is_empty() {
                    return Err(ParseError::invalid("empty command argument"));
                }
                words.push(word);
            }
        }
    }

    if help && version {
        return Err(ParseError::invalid(
            "--help and --version cannot be combined",
        ));
    }
    if version && !words.is_empty() {
        return Err(ParseError::invalid(
            "--version cannot be combined with a command",
        ));
    }
    let mut command = if version {
        Command::Version
    } else {
        parse_command(&words)?
    };
    if help {
        command = Command::Help;
    }

    let is_recipe = matches!(command, Command::RecipeInspect | Command::RecipeRender);
    let has_recipe_options = recipe_asset.is_some()
        || recipe_out.is_some()
        || recipe_timeout.is_some()
        || recipe_abi.is_some()
        || recipe_format.is_some()
        || recipe_oidn.is_some();
    if has_recipe_options && !is_recipe && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "Recipe selectors are only available for recipe inspect/render",
        ));
    }
    let recipe = if is_recipe {
        if project.is_none() || instance.is_some() || session.is_some() {
            return Err(ParseError::invalid(
                "recipe inspect/render requires one independent --project Saved reader; connected/session mode is unavailable",
            ));
        }
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "recipe inspect/render supports saved Recipe sources only",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "recipe accepts no JSON/body/response-wait controls; --job-timeout-secs is the original seconds deadline",
            ));
        }
        source = Some(ProjectSource::Saved);
        Some(RecipeArgs {
            asset: recipe_asset
                .ok_or_else(|| ParseError::invalid("recipe requires --recipe-asset ID"))?,
            out: recipe_out
                .ok_or_else(|| ParseError::invalid("recipe requires --out NEW_DIRECTORY"))?,
            job_timeout_secs: recipe_timeout,
            abi: recipe_abi,
            format: recipe_format,
            oidn_library: recipe_oidn,
        })
    } else {
        None
    };
    if command.requires_runtime() {
        if !cfg!(feature = "runtime") {
            return Err(ParseError::unavailable(
                "runtime commands require the optional CLI runtime feature; no input or project was opened",
            ));
        }
        if project.is_some() || (instance.is_none() && session.is_none()) {
            return Err(ParseError::unavailable(
                "runtime commands require an explicit --instance or --session connection; --project is read-only",
            ));
        }
        if command == Command::HeadlessGraphTrial && session.is_none() {
            return Err(ParseError::unavailable(
                "run graph-trial requires an explicit headless --session; GUI trial context is unavailable",
            ));
        }
    }
    if creation_profile.is_some()
        && !(matches!(command, Command::ProjectCreate) && project.is_some())
        && command != Command::Help
    {
        return Err(ParseError::invalid(
            "--creation-profile is only for closed project create --project PATH",
        ));
    }
    let publication = matches!(command, Command::Validate | Command::Publish);
    if profile.is_some() && !publication && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "--profile is only available for validate/publish",
        ));
    }
    if (output.is_some() || overwrite)
        && !matches!(
            command,
            Command::Publish | Command::ResourcePackageExport | Command::Help
        )
    {
        return Err(ParseError::invalid(
            "--output/--overwrite are only available for publish/package export",
        ));
    }
    if matches!(command, Command::Publish) {
        let path = output
            .as_ref()
            .ok_or_else(|| ParseError::invalid("publish requires --output ABS_PATH"))?;
        let text = path.to_str().ok_or_else(|| {
            ParseError::invalid("publication output requires a lossless UTF-8 native path")
        })?;
        NativeOutput {
            path: text.into(),
            overwrite,
        }
        .validate()
        .map_err(|error| ParseError::invalid(error.to_string()))?;
    }
    if matches!(command, Command::ResourcePackageExport) {
        let path = output
            .as_ref()
            .and_then(|path| path.to_str())
            .ok_or_else(|| {
                ParseError::invalid("package export requires lossless UTF-8 --output ABS.cellpack")
            })?;
        PackageOutput {
            path: path.into(),
            overwrite,
        }
        .validate()
        .map_err(|error| ParseError::invalid(error.to_string()))?;
    }
    if command == Command::ProjectRecoverCreation
        && project.is_some()
        && (source.is_some() || write || no_wait || timeout_ms.is_some())
    {
        return Err(ParseError::invalid(
            "closed creation recovery is terminal, without source/write/wait controls",
        ));
    }

    if name.is_some()
        && !(matches!(command, Command::ProjectCreate) && project.is_some())
        && !matches!(command, Command::Help)
    {
        return Err(ParseError::invalid(
            "--name is only for standalone project create --project PATH",
        ));
    }
    if matches!(command, Command::ProjectCreate) && project.is_some() {
        if name.is_none() {
            return Err(ParseError::invalid(
                "standalone project create requires --name NAME",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() || source.is_some() || write {
            return Err(ParseError::invalid(
                "standalone create is a terminal Provider operation, without input/source/write/wait controls",
            ));
        }
    }
    if matches!(command, Command::ResourcePackageExport) && project.is_some() {
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "independent package export supports CurrentSaved only; explicit author is unavailable",
            ));
        }
        if no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "CurrentSaved package export completes locally without cross-process wait controls",
            ));
        }
        source = Some(ProjectSource::Saved);
    }
    if publication && project.is_some() {
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "independent publication supports CurrentSaved only; --source author is unavailable",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "CurrentSaved publication accepts no --file/JSON or wait controls; it completes on this read-only binding",
            ));
        }
        source = Some(ProjectSource::Saved);
    }
    if matches!(command, Command::Batch) {
        if project.is_some() {
            return Err(ParseError::unavailable(
                "batch only connects an existing GUI/headless session; --project remains read-only",
            ));
        }
        if input.is_none() {
            return Err(ParseError::invalid(
                "batch requires explicit --file PATH (or --file -)",
            ));
        }
    }
    if input.is_some() && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--file is only available for JSON-input commands",
        ));
    }
    if no_wait && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--no-wait is only available for JSON-input commands that may return an operation",
        ));
    }
    if timeout_ms.is_some() && !command.accepts_timeout() {
        return Err(ParseError::invalid(
            "--timeout-ms is only available for JSON-input commands or operation wait",
        ));
    }
    if no_wait && timeout_ms.is_some() {
        return Err(ParseError::invalid(
            "--no-wait and --timeout-ms cannot be combined",
        ));
    }
    if usize::from(instance.is_some())
        + usize::from(session.is_some())
        + usize::from(project.is_some())
        > 1
    {
        return Err(ParseError::invalid(
            "--instance, --session and --project are mutually exclusive",
        ));
    }
    if source.is_some() && project.is_none() {
        return Err(ParseError::invalid("--source requires --project"));
    }
    if matches!(command, Command::Instances | Command::SessionList)
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "discovery commands do not accept a target selector",
        ));
    }
    if (document_project || (project.is_some() && command.is_document_project_command()))
        && !matches!(command, Command::Help | Command::Version)
    {
        if project.is_none() {
            return Err(ParseError::invalid(
                "--document-project requires --project PATH",
            ));
        }
        if no_wait || timeout_ms.is_some() || creation_profile.is_some() {
            return Err(ParseError::invalid(
                "--document-project uses a terminal result and creates an empty project",
            ));
        }
        match command {
            Command::DocumentExecute
            | Command::Import3dGlb
            | Command::ProjectSave
            | Command::ProjectCompact
            | Command::DocumentResultAck => {
                if !write || source == Some(ProjectSource::Saved) {
                    return Err(ParseError::invalid(
                        "document project commands require --write and the author source",
                    ));
                }
            }
            Command::DocumentResultGet => {}
            Command::ProjectCreate
            | Command::ProjectOpen
            | Command::ProjectRecoveryInfo
            | Command::ProjectInfo
            | Command::AssetList
            | Command::DocumentQuery => {
                if write
                    || (matches!(command, Command::ProjectOpen | Command::ProjectRecoveryInfo)
                        && input.is_some())
                {
                    return Err(ParseError::invalid(
                        "document project create/open/info/list/query uses a terminal invocation without --write",
                    ));
                }
            }
            _ => {
                return Err(ParseError::unavailable(
                    "command unavailable for document projects",
                ));
            }
        }
    } else if matches!(
        command,
        Command::DocumentExecute
            | Command::Import3dGlb
            | Command::DocumentResultGet
            | Command::DocumentResultAck
            | Command::ProjectCompact
            | Command::ProjectRecoveryInfo
    ) {
        return Err(ParseError::invalid(
            "document project command requires --project PATH",
        ));
    } else if command == Command::Mcp {
        if json || agent {
            return Err(ParseError::invalid(
                "mcp uses protocol-only JSON-RPC stdio and cannot be combined with --json or --agent",
            ));
        }
        if write && (project.is_none() || source == Some(ProjectSource::Saved)) {
            return Err(ParseError::invalid(
                "mcp --write requires --project PATH with the author source",
            ));
        }
    } else if command == Command::SessionServe {
        if project.is_none() || !write {
            return Err(ParseError::invalid(
                "foreground session serve requires --project PATH --write",
            ));
        }
        if source.is_some() {
            return Err(ParseError::invalid(
                "foreground open accepts no source/JSON/wait controls; use C3 reads for a reader",
            ));
        }
    } else if write && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "--write is only available for session serve",
        ));
    }
    if words.is_empty()
        && !help
        && !version
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "a command is required after a target selector",
        ));
    }

    if agent
        && (matches!(
            command,
            Command::AgentWorkflowRun
                | Command::AgentWorkflowRecover
                | Command::Batch
                | Command::SessionServe
                | Command::RecipeInspect
                | Command::RecipeRender
        ))
    {
        return Err(ParseError::unavailable(
            "--agent is a single-reply profile; batch, serving and Recipe retain their original result contracts",
        ));
    }
    if command == Command::AgentContract
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "agent contract is offline and accepts no target selector",
        ));
    }
    Ok(CliArgs {
        json,
        agent,
        instance,
        session,
        project,
        document_project,
        write,
        source: source.unwrap_or_default(),
        command,
        input: input.unwrap_or(InputSource::Stdin),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        no_wait,
        profile: profile.unwrap_or_default(),
        output,
        overwrite,
        name,
        creation_profile,
        recipe,
    })
}

fn set_flag(seen: &mut bool, name: &str) -> Result<(), ParseError> {
    if *seen {
        return Err(ParseError::invalid(format!(
            "{name} may be specified only once"
        )));
    }
    *seen = true;
    Ok(())
}

fn option_value(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
    allow_stdin: bool,
) -> Result<OsString, ParseError> {
    let value = args
        .next()
        .ok_or_else(|| ParseError::invalid(format!("{name} requires a value")))?;
    if value.is_empty()
        || (value.as_encoded_bytes().starts_with(b"-") && !(allow_stdin && value == "-"))
    {
        return Err(ParseError::invalid(format!(
            "{name} requires a value; prefix a path beginning with '-' with './'"
        )));
    }
    Ok(value)
}

fn text_value(args: &mut impl Iterator<Item = OsString>, name: &str) -> Result<String, ParseError> {
    option_value(args, name, false)?
        .into_string()
        .map_err(|_| ParseError::invalid(format!("{name} requires valid UTF-8")))
}

fn parse_command(words: &[String]) -> Result<Command, ParseError> {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        [] | ["help"] => Command::Help,
        ["version"] => Command::Version,
        ["mcp"] => Command::Mcp,
        ["agent", "contract"] => Command::AgentContract,
        ["agent", "capabilities"] => Command::AgentCapabilities,
        ["agent", "schema"] => Command::AgentSchema,
        ["agent", "query"] => Command::AgentQuery,
        ["agent", "edit", "plan"] => Command::AgentEditPlan,
        ["agent", "edit", "apply"] => Command::AgentEditApply { prepared: None },
        ["agent", "edit", "apply", prepared] => Command::AgentEditApply {
            prepared: Some((*prepared).into()),
        },
        ["agent", "edit", "cancel", prepared] => Command::AgentEditCancel {
            prepared: (*prepared).into(),
        },
        ["agent", "save"] => Command::AgentSave,
        ["agent", "workflow", "validate"] => Command::AgentWorkflowValidate,
        ["agent", "workflow", "explain"] => Command::AgentWorkflowExplain,
        ["agent", "workflow", "run"] => Command::AgentWorkflowRun,
        ["agent", "workflow", "recover"] => Command::AgentWorkflowRecover,
        ["agent", "observe"] => Command::AgentObserve,
        ["agent", "run", "check"] => Command::AgentRunCheck,
        ["instances"] => Command::Instances,
        ["session", "list"] => Command::SessionList,
        ["session", "serve"] => Command::SessionServe,
        ["session", "status"] => Command::SessionStatus,
        ["session", "close"] => Command::SessionClose,
        ["session", "discard"] => Command::SessionDiscard,
        ["recovery", "list"] => Command::RecoveryList,
        ["recovery", "restore"] => Command::RecoveryRestore,
        ["recovery", "reconcile"] => Command::RecoveryReconcile,
        ["attach"] => Command::Attach,
        ["project", "settings"] => Command::ProjectSettings,
        ["project", "folders"] => Command::ProjectFolders,
        ["project", "create"] => Command::ProjectCreate,
        ["project", "recover-creation"] => Command::ProjectRecoverCreation,
        ["project", "open"] => Command::ProjectOpen,
        ["project", "compact"] => Command::ProjectCompact,
        ["project", "recovery-info"] => Command::ProjectRecoveryInfo,
        ["import3d", "prepare"] => Command::Import3dPrepare,
        ["import3d", "glb" | "gltf"] => Command::Import3dGlb,
        ["import3d", "cancel"] => Command::Import3dCancel { prepared: None },
        ["import3d", "cancel", prepared] => Command::Import3dCancel {
            prepared: Some((*prepared).into()),
        },
        ["function-package", "prepare"] => Command::FunctionPackagePrepare,
        ["function-package", "catalog"] => Command::FunctionPackageCatalog,
        ["function-package", "cancel"] => Command::FunctionPackageCancel { prepared: None },
        ["function-package", "cancel", prepared] => Command::FunctionPackageCancel {
            prepared: Some((*prepared).into()),
        },
        ["package", "import", "prepare"] => Command::ResourcePackagePrepare,
        ["package", "import", "apply"] => Command::CommandApply { prepared: None },
        ["package", "import", "apply", prepared] => Command::CommandApply {
            prepared: Some((*prepared).into()),
        },
        ["package", "import", "cancel"] => Command::ResourcePackageCancel { prepared: None },
        ["package", "import", "cancel", prepared] => Command::ResourcePackageCancel {
            prepared: Some((*prepared).into()),
        },
        ["package", "export"] => Command::ResourcePackageExport,
        ["project", "info"] => Command::ProjectInfo,
        ["capabilities"] => Command::Capabilities,
        ["validate"] => Command::Validate,
        ["publish"] => Command::Publish,
        ["asset", "list"] => Command::AssetList,
        ["document", "query"] => Command::DocumentQuery,
        ["document", "discover"] => Command::DocumentDiscover,
        ["project", "entrypoint"] | ["entrypoint"] => Command::Entrypoint,
        ["operation", "get", operation] => Command::OperationGet {
            operation: (*operation).to_owned(),
        },
        ["operation", "wait", operation] => Command::OperationWait {
            operation: (*operation).to_owned(),
        },
        ["operation", "ack", operation] => Command::OperationAck {
            operation: (*operation).to_owned(),
        },
        [
            "run",
            action @ ("start" | "test-ui" | "observe" | "pause" | "resume" | "stop"
            | "cancel-start"),
        ] => Command::Run {
            action: match *action {
                "start" => RunCommand::Start,
                "test-ui" => RunCommand::TestUi,
                "observe" => RunCommand::Observe,
                "pause" => RunCommand::Pause,
                "resume" => RunCommand::Resume,
                "stop" => RunCommand::Stop,
                "cancel-start" => RunCommand::CancelStart,
                _ => unreachable!(),
            },
        },
        ["run", "graph-trial"] => Command::HeadlessGraphTrial,
        ["runtime", "ui"] => Command::RuntimeUi,
        ["runtime", "debug"] => Command::RuntimeDebug,
        ["function-package", "execution", "grant"] => {
            Command::FunctionPackageExecution { grant: true }
        }
        ["function-package", "execution", "revoke"] => {
            Command::FunctionPackageExecution { grant: false }
        }
        ["request"] => Command::Request,
        ["batch"] => Command::Batch,
        ["recipe", "inspect"] => Command::RecipeInspect,
        ["recipe", "render"] => Command::RecipeRender,
        ["command", "prepare"] => Command::CommandPrepare,
        ["command", "execute"] => Command::DocumentExecute,
        ["command", "result", "get"] => Command::DocumentResultGet,
        ["command", "result", "ack"] => Command::DocumentResultAck,
        ["command", "apply"] => Command::CommandApply { prepared: None },
        ["command", "apply", prepared] => Command::CommandApply {
            prepared: Some((*prepared).to_owned()),
        },
        ["project", "save"] => Command::ProjectSave,
        ["project", "save-settings"] => Command::ProjectSaveSettings,
        ["document", "save"] => Command::DocumentSave,
        ["history", "undo"] => Command::HistoryUndo,
        ["history", "redo"] => Command::HistoryRedo,
        [
            "session" | "headless" | "run" | "export" | "render" | "preview",
            ..,
        ]
        | [
            "prepare" | "apply" | "save" | "saveall" | "undo" | "redo" | "history" | "ack",
            ..,
        ]
        | ["command", "prepare" | "apply", ..]
        | [
            "project",
            "create" | "open" | "save" | "close" | "import" | "export",
            ..,
        ]
        | ["document", "save" | "edit", ..]
        | [
            "asset",
            "create" | "delete" | "rename" | "move" | "import" | "export",
            ..,
        ]
        | ["operation", "cancel", ..]
        | ["batch", ..] => {
            return Err(ParseError::unavailable(
                "this command is unavailable; use project reads or connected checked authoring commands",
            ));
        }
        ["operation", "get" | "wait" | "ack"] => {
            return Err(ParseError::invalid("operation get/wait/ack requires an ID"));
        }
        _ => {
            return Err(ParseError::invalid(
                "unknown command or unexpected arguments; use --help",
            ));
        }
    };
    Ok(command)
}
