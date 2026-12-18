//! Cell Editor CLI 参数解析单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Result<CliArgs, ParseError> {
        parse(values.iter().map(OsString::from))
    }

    #[test]
    fn recovery_info_requires_a_local_project_and_is_read_only() {
        let command = arguments(&["--project", "Broken.cell", "project", "recovery-info"]).unwrap();
        assert!(command.local_document_project());
        assert_eq!(command.command, Command::ProjectRecoveryInfo);
        assert!(arguments(&["project", "recovery-info"]).is_err());
        assert!(
            arguments(&[
                "--project",
                "Broken.cell",
                "--write",
                "project",
                "recovery-info"
            ])
            .is_err()
        );
        assert!(
            arguments(&[
                "--project",
                "Broken.cell",
                "--file",
                "body.json",
                "project",
                "recovery-info"
            ])
            .is_err()
        );
    }

    #[test]
    fn selectors_and_flags_preserve_the_same_command_in_either_position() {
        let before = arguments(&["--json", "--instance", "editor-a", "project", "info"]).unwrap();
        let after = arguments(&["project", "--json", "info", "--instance", "editor-a"]).unwrap();
        assert_eq!(before, after);
        assert_eq!(before.command, Command::ProjectInfo);
        assert_eq!(before.instance.as_deref(), Some("editor-a"));
    }

    #[test]
    fn independent_selectors_preserve_default_source_and_native_path() {
        let default = arguments(&["--project", "Project.cell", "project", "info"]).unwrap();
        assert_eq!(default.project, Some(PathBuf::from("Project.cell")));
        assert_eq!(default.source, ProjectSource::Author);
        let before = arguments(&[
            "--source",
            "saved",
            "--project",
            "Project.cell",
            "document",
            "query",
        ])
        .unwrap();
        let after = arguments(&[
            "document",
            "--project",
            "Project.cell",
            "query",
            "--source",
            "saved",
        ])
        .unwrap();
        assert_eq!(before, after);
        assert_eq!(before.source, ProjectSource::Saved);
        for input in [
            vec![
                "--instance",
                "a",
                "--project",
                "Project.cell",
                "project",
                "info",
            ],
            vec!["--source", "author", "project", "info"],
            vec!["--instance", "a", "--source", "saved", "project", "info"],
            vec![
                "--project",
                "Project.cell",
                "--source",
                "other",
                "project",
                "info",
            ],
            vec![
                "--project",
                "Project.cell",
                "--source",
                "author",
                "--source",
                "saved",
                "project",
                "info",
            ],
            vec![
                "--project",
                "Project.cell",
                "--project",
                "Other.cell",
                "project",
                "info",
            ],
            vec!["--project", "Project.cell", "instances"],
            vec!["--project", "Project.cell"],
            vec!["--project"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn headless_session_syntax_requires_explicit_writer_and_exact_selector() {
        let serve =
            arguments(&["session", "serve", "--project", "Project.cell", "--write"]).unwrap();
        assert_eq!(serve.command, Command::SessionServe);
        assert_eq!(serve.project, Some(PathBuf::from("Project.cell")));
        assert_eq!(
            arguments(&["session", "list"]).unwrap().command,
            Command::SessionList
        );
        let before =
            arguments(&["--session", "exact-startup", "--json", "project", "info"]).unwrap();
        let after =
            arguments(&["project", "info", "--session", "exact-startup", "--json"]).unwrap();
        assert_eq!(before, after);
        assert_eq!(before.session.as_deref(), Some("exact-startup"));
        for input in [
            vec!["session", "serve", "--project", "Project.cell"],
            vec!["session", "serve", "--write"],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--source",
                "author",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--file",
                "-",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--no-wait",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--timeout-ms",
                "0",
            ],
            vec!["--write", "project", "info"],
            vec!["--session", "s", "--instance", "g", "project", "info"],
            vec!["--session", "s", "--project", "p", "project", "info"],
            vec!["--session", "s", "--source", "saved", "project", "info"],
            vec!["--session", "s", "--session", "s", "attach"],
            vec!["--session", "s", "instances"],
            vec!["--session", "s", "session", "list"],
            vec!["--session", "s"],
            vec!["--session"],
            vec!["--session=s", "project", "info"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn runtime_syntax_has_one_optional_connected_surface_and_preserves_wait_controls() {
        for (words, expected) in [
            (
                vec!["run", "start"],
                Command::Run {
                    action: RunCommand::Start,
                },
            ),
            (
                vec!["run", "test-ui"],
                Command::Run {
                    action: RunCommand::TestUi,
                },
            ),
            (
                vec!["run", "cancel-start"],
                Command::Run {
                    action: RunCommand::CancelStart,
                },
            ),
            (vec!["runtime", "ui"], Command::RuntimeUi),
            (vec!["runtime", "debug"], Command::RuntimeDebug),
            (vec!["run", "graph-trial"], Command::HeadlessGraphTrial),
            (
                vec!["function-package", "execution", "grant"],
                Command::FunctionPackageExecution { grant: true },
            ),
        ] {
            let mut command = vec!["--session", "exact"];
            command.extend(words);
            if cfg!(feature = "runtime") {
                let parsed = arguments(&command).unwrap();
                assert_eq!(parsed.command, expected);
                assert!(parsed.command.accepts_input());
                command.extend(["--file", "-", "--no-wait"]);
                let parsed = arguments(&command).unwrap();
                assert!(parsed.no_wait);
            } else {
                assert_eq!(arguments(&command).unwrap_err().exit_code(), 5);
            }
        }
    }

    #[test]
    fn unavailable_modes_never_produce_dispatchable_arguments() {
        for input in [vec!["preview", "perform"]] {
            let error = arguments(&input).unwrap_err();
            assert_eq!(error.kind, ParseErrorKind::Unavailable, "{input:?}");
            assert_eq!(error.exit_code(), 5);
        }
    }

    #[test]
    fn mcp_mode_accepts_instance_session_or_local_project_and_enforces_write_rules() {
        let bare = arguments(&["mcp"]).unwrap();
        assert_eq!(bare.command, Command::Mcp);
        let inst = arguments(&["--instance", "gui-1", "mcp"]).unwrap();
        assert_eq!(inst.command, Command::Mcp);
        assert_eq!(inst.instance.as_deref(), Some("gui-1"));
        let sess = arguments(&["--session", "sess-1", "mcp"]).unwrap();
        assert_eq!(sess.command, Command::Mcp);
        assert_eq!(sess.session.as_deref(), Some("sess-1"));
        let local_ro = arguments(&["--project", "/tmp/demo", "mcp"]).unwrap();
        assert_eq!(local_ro.command, Command::Mcp);
        assert!(!local_ro.write);
        let local_rw = arguments(&["--project", "/tmp/demo", "--write", "mcp"]).unwrap();
        assert_eq!(local_rw.command, Command::Mcp);
        assert!(local_rw.write);
        // Reject --json, --agent, --write without --project, and --write with --source saved.
        assert_eq!(arguments(&["--json", "mcp"]).unwrap_err().exit_code(), 2);
        assert_eq!(arguments(&["--agent", "mcp"]).unwrap_err().exit_code(), 2);
        assert_eq!(arguments(&["--write", "mcp"]).unwrap_err().exit_code(), 2);
        assert_eq!(
            arguments(&[
                "--project",
                "/tmp/demo",
                "--source",
                "saved",
                "--write",
                "mcp"
            ])
            .unwrap_err()
            .exit_code(),
            2
        );
    }

    #[test]
    fn checked_authoring_commands_require_json_input_but_retain_optional_plan_handle() {
        for (words, expected) in [
            (vec!["command", "prepare"], Command::CommandPrepare),
            (vec!["project", "save"], Command::ProjectSave),
            (vec!["document", "save"], Command::DocumentSave),
            (vec!["history", "undo"], Command::HistoryUndo),
            (vec!["history", "redo"], Command::HistoryRedo),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert!(parsed.command.accepts_input());
        }
        let parsed = arguments(&[
            "command",
            "apply",
            "opaque-plan",
            "--file",
            "-",
            "--no-wait",
        ])
        .unwrap();
        assert_eq!(
            parsed.command,
            Command::CommandApply {
                prepared: Some("opaque-plan".into())
            }
        );
        assert!(parsed.no_wait);
    }

    #[test]
    fn lifecycle_and_recovery_syntax_keep_read_and_checked_input_boundaries() {
        for (words, expected, input) in [
            (vec!["session", "status"], Command::SessionStatus, false),
            (vec!["recovery", "list"], Command::RecoveryList, false),
            (vec!["session", "close"], Command::SessionClose, true),
            (vec!["session", "discard"], Command::SessionDiscard, true),
            (
                vec!["project", "save-settings"],
                Command::ProjectSaveSettings,
                true,
            ),
            (vec!["recovery", "restore"], Command::RecoveryRestore, true),
            (
                vec!["recovery", "reconcile"],
                Command::RecoveryReconcile,
                true,
            ),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert_eq!(parsed.command.accepts_input(), input);
            let mut with_input = words.clone();
            with_input.extend(["--file", "-", "--no-wait"]);
            if input {
                let parsed = arguments(&with_input).unwrap();
                assert!(parsed.no_wait);
            } else {
                assert_eq!(
                    arguments(&with_input).unwrap_err().kind,
                    ParseErrorKind::InvalidArguments
                );
            }
        }
        for input in [
            vec!["recovery", "restore", "newest"],
            vec!["recovery", "restore", "--latest"],
            vec!["session", "close", "--discard"],
            vec!["session", "close", "--save"],
            vec!["session", "discard", "--force"],
            vec!["recovery", "list", "--no-wait"],
        ] {
            assert!(arguments(&input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn batch_requires_explicit_input_and_only_existing_session_selectors() {
        let parsed =
            arguments(&["--session", "startup", "batch", "--file", "-", "--no-wait"]).unwrap();
        assert_eq!(parsed.command, Command::Batch);
        assert!(parsed.no_wait);
        assert_eq!(
            arguments(&["batch", "--file", "batch.json", "--timeout-ms", "0"])
                .unwrap()
                .timeout_ms,
            0
        );
        for input in [
            vec!["batch"],
            vec!["batch", "--file"],
            vec!["batch", "--file", "-", "--write"],
            vec!["batch", "--file", "-", "--no-wait", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
        assert_eq!(
            arguments(&[
                "--project",
                "Project.cell",
                "batch",
                "--file",
                "absent.json"
            ])
            .unwrap_err()
            .kind,
            ParseErrorKind::Unavailable
        );
    }

    #[test]
    fn explicit_ack_is_a_bounded_id_command_without_input_or_wait_controls() {
        let parsed = arguments(&["--session", "startup", "operation", "ack", "original"]).unwrap();
        assert_eq!(
            parsed.command,
            Command::OperationAck {
                operation: "original".into()
            }
        );
        assert!(!parsed.command.accepts_input());
        for input in [
            vec!["operation", "ack"],
            vec!["operation", "ack", "original", "--file", "-"],
            vec!["operation", "ack", "original", "--no-wait"],
            vec!["operation", "ack", "original", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn publication_flags_are_fixed_and_source_modes_are_explicit() {
        let local = arguments(&["--project", "Saved.cell", "validate"]).unwrap();
        assert_eq!(local.source, ProjectSource::Saved);
        assert_eq!(local.profile, PublicationProfile::NativeRaster);
        let connected = arguments(&[
            "publish",
            "--profile",
            "web.raster",
            "--output",
            "/Volumes/App/codex/Cell-editor-cli/c5a/test.cellapp",
            "--overwrite",
        ])
        .unwrap();
        assert_eq!(connected.command, Command::Publish);
        assert_eq!(connected.profile, PublicationProfile::WebRaster);
        assert!(connected.overwrite);
        for input in [
            vec!["publish"],
            vec!["validate", "--output", "/tmp/no.cellapp"],
            vec!["validate", "--overwrite"],
            vec!["project", "info", "--profile", "native.raster"],
            vec!["validate", "--profile", "pathtrace"],
            vec![
                "validate",
                "--profile",
                "web.raster",
                "--profile",
                "native.raster",
            ],
            vec!["publish", "--output", "relative.cellapp"],
            vec![
                "publish",
                "--output",
                "/tmp/a.cellapp",
                "--output",
                "/tmp/b.cellapp",
            ],
            vec![
                "publish",
                "--output",
                "/tmp/a.cellapp",
                "--overwrite",
                "--overwrite",
            ],
            vec!["--project", "Saved.cell", "validate", "--file", "-"],
            vec!["--project", "Saved.cell", "validate", "--no-wait"],
            vec!["--project", "Saved.cell", "validate", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
        assert_eq!(
            arguments(&["--project", "Saved.cell", "--source", "author", "validate"])
                .unwrap_err()
                .kind,
            ParseErrorKind::Unavailable
        );
        assert_eq!(
            arguments(&["--project", "Saved.cell", "project", "info"])
                .unwrap()
                .source,
            ProjectSource::Author,
            "C3 read default is unchanged"
        );
    }

    #[cfg(unix)]
    #[test]
    fn publication_output_rejects_native_non_utf8_instead_of_lossy_conversion() {
        use std::os::unix::ffi::OsStringExt;
        let path =
            OsString::from_vec(b"/Volumes/App/codex/Cell-editor-cli/c5a/\xff.cellapp".to_vec());
        let error =
            parse([OsString::from("publish"), OsString::from("--output"), path]).unwrap_err();
        assert_eq!(error.kind, ParseErrorKind::InvalidArguments);
        assert!(error.message.contains("UTF-8"));
    }

    #[test]
    fn c5b_named_imports_use_explicit_handles_and_original_apply_alias() {
        for (words, expected) in [
            (vec!["import3d", "prepare"], Command::Import3dPrepare),
            (
                vec!["function-package", "prepare"],
                Command::FunctionPackagePrepare,
            ),
            (
                vec!["function-package", "catalog"],
                Command::FunctionPackageCatalog,
            ),
            (
                vec!["package", "import", "prepare"],
                Command::ResourcePackagePrepare,
            ),
            (
                vec!["package", "import", "apply", "opaque"],
                Command::CommandApply {
                    prepared: Some("opaque".into()),
                },
            ),
            (
                vec!["package", "import", "cancel", "opaque"],
                Command::ResourcePackageCancel {
                    prepared: Some("opaque".into()),
                },
            ),
            (vec!["project", "settings"], Command::ProjectSettings),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert!(parsed.command.accepts_input());
        }
    }

    #[test]
    fn cellpack_output_is_a_separate_strict_wrapper_and_local_source_is_explicit() {
        let local = arguments(&[
            "--project",
            "P.cell",
            "package",
            "export",
            "--output",
            "/Volumes/App/codex/Cell-editor-cli/c5b/a.cellpack",
            "--file",
            "selection.json",
        ])
        .unwrap();
        assert_eq!(local.source, ProjectSource::Saved);
        assert!(!local.overwrite);
        for words in [
            vec!["package", "export"],
            vec!["package", "export", "--output", "/tmp/a.cellapp"],
            vec!["publish", "--output", "/tmp/a.cellpack"],
            vec![
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--profile",
                "native.raster",
            ],
            vec![
                "--project",
                "P.cell",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--no-wait",
            ],
            vec![
                "--project",
                "P.cell",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--timeout-ms",
                "0",
            ],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
        assert_eq!(
            arguments(&[
                "--project",
                "P.cell",
                "--source",
                "author",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack"
            ])
            .unwrap_err()
            .kind,
            ParseErrorKind::Unavailable
        );
    }

    #[test]
    fn local_document_create_requires_an_empty_project() {
        assert!(
            arguments(&[
                "project",
                "create",
                "--project",
                "/Volumes/App/codex/Profile.cell",
                "--name",
                "Pair",
                "--creation-profile",
                "cell.blueprint.scalar-pair.v1",
            ])
            .is_err()
        );
        let empty = arguments(&[
            "project",
            "create",
            "--project",
            "/Volumes/App/codex/Empty.cell",
            "--name",
            "Empty",
        ])
        .unwrap();
        assert_eq!(empty.creation_profile, None);
        assert!(empty.local_document_project());
        for words in [
            vec!["project", "info", "--creation-profile", "valid.v1"],
            vec!["project", "create", "--creation-profile", "valid.v1"],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--creation-profile",
                "bad/profile",
            ],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--creation-profile",
                "one",
                "--creation-profile",
                "two",
            ],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--profile",
                "native.raster",
            ],
        ] {
            assert!(arguments(&words).is_err(), "{:?}", words);
        }
    }

    #[test]
    fn local_create_and_open_default_to_terminal_document_projects() {
        let create = arguments(&[
            "project",
            "create",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5b/New.cell",
            "--name",
            "New",
        ])
        .unwrap();
        assert_eq!(create.command, Command::ProjectCreate);
        assert_eq!(create.name.as_deref(), Some("New"));
        assert!(create.local_document_project());
        let open = arguments(&[
            "project",
            "open",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5b/New.cell",
        ])
        .unwrap();
        assert_eq!(open.command, Command::ProjectOpen);
        assert!(open.local_document_project());
        for words in [
            vec!["--project", "P.cell", "project", "create"],
            vec![
                "--project",
                "P.cell",
                "project",
                "create",
                "--name",
                "New",
                "--file",
                "-",
            ],
            vec!["--project", "P.cell", "project", "open", "--write"],
            vec![
                "--project",
                "P.cell",
                "project",
                "open",
                "--write",
                "--source",
                "saved",
            ],
            vec!["project", "open", "--write"],
            vec!["project", "create", "--name", "GUIusesJSON"],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
    }

    #[test]
    fn recipe_only_selects_an_independent_saved_reader_and_separates_job_deadline() {
        let base = [
            "recipe",
            "inspect",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5c/Input.cell",
            "--recipe-asset",
            "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "--out",
            "/Volumes/App/codex/Cell-editor-cli/c5c/NewOutput",
        ];
        let parsed = arguments(&base).unwrap();
        assert_eq!(parsed.command, Command::RecipeInspect);
        assert_eq!(parsed.source, ProjectSource::Saved);
        assert!(parsed.recipe.is_some());
        for extra in [
            vec!["--file", "-"],
            vec!["--no-wait"],
            vec!["--timeout-ms", "900"],
            vec!["--overwrite"],
            vec!["--size", "16"],
            vec!["--spp", "2"],
            vec!["--exposure", "0"],
            vec!["--denoise", "off"],
            vec!["--profile", "native.raster"],
        ] {
            let mut words = base.to_vec();
            words.extend(extra);
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
        let mut author = base.to_vec();
        author.extend(["--source", "author"]);
        assert_eq!(
            arguments(&author).unwrap_err().kind,
            ParseErrorKind::Unavailable
        );
        let mut connected = base.to_vec();
        connected.extend(["--session", "id"]);
        assert_eq!(
            arguments(&connected).unwrap_err().kind,
            ParseErrorKind::InvalidArguments
        );
        let mut seconds = base.to_vec();
        seconds.extend(["--job-timeout-secs", "7"]);
        assert_eq!(
            arguments(&seconds)
                .unwrap()
                .recipe
                .unwrap()
                .job_timeout_secs
                .as_deref(),
            Some(std::ffi::OsStr::new("7"))
        );
    }

    #[test]
    fn input_and_wait_controls_are_validated_before_dispatch() {
        let query = arguments(&["asset", "list", "--file", "-", "--no-wait"]).unwrap();
        assert_eq!(query.input, InputSource::Stdin);
        assert!(query.no_wait);
        let wait = arguments(&["--timeout-ms", "0", "operation", "wait", "op-1"]).unwrap();
        assert_eq!(wait.timeout_ms, 0);
        for input in [
            vec!["asset", "list", "--timeout-ms", "30001"],
            vec!["asset", "list", "--timeout-ms", "+1"],
            vec!["asset", "list", "--timeout-ms", "1.5"],
            vec!["request", "--no-wait", "--timeout-ms", "0"],
            vec!["operation", "wait", "op-1", "--no-wait"],
            vec!["operation", "get", "op-1", "--timeout-ms", "1"],
            vec!["project", "info", "--file", "request.json"],
            vec!["instances", "--instance", "editor-a"],
            vec!["request", "--file", "--json"],
            vec!["--instance", "a", "attach", "--instance", "a"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_paths_retain_non_utf8_native_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let path = OsString::from_vec(b"/project/inputs/\xff-request.json".to_vec());
        let parsed = parse([
            OsString::from("request"),
            OsString::from("--file"),
            path.clone(),
        ])
        .unwrap();
        assert_eq!(parsed.input, InputSource::File(PathBuf::from(path.clone())));
        let parsed = parse([
            OsString::from("--project"),
            path.clone(),
            OsString::from("project"),
            OsString::from("info"),
        ])
        .unwrap();
        assert_eq!(parsed.project, Some(PathBuf::from(path)));
    }
    #[test]
    fn removed_project_format_migration_commands_are_unknown() {
        for words in [
            vec!["project", "format"],
            vec![
                "--project",
                "/Volumes/App/codex/Old.cell",
                "project",
                "format",
            ],
            vec!["project", "format", "plan"],
            vec!["project", "format", "recover"],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments
            );
        }
    }
}
