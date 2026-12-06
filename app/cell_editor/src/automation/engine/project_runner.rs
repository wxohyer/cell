//! Worker-thread execution for ProjectSession queries, preparation, apply, save, and history.
use super::*;

pub(super) fn run_project_task(
    session: ProjectSessionHandle,
    request: Request,
    prepared: Option<Prepared>,
    source: Option<SourceLease>,
) -> Finished {
    let result: Reply = match request {
        Request::ProjectSettings { query } => {
            pollster::block_on(session.query_project_settings(query))
                .and_then(|view| {
                    let source = source.as_ref().expect("settings query captures source");
                    if view.project != source.project || view.revision != source.published_revision
                    {
                        return Err(cell_project::ProjectSessionPortError::new(
                            cell_project::ProjectSessionErrorCode::RevisionConflict,
                            "query project settings",
                            "settings result differs from original source",
                        ));
                    }
                    Ok(view)
                })
                .map(|view| serde_json::to_value(view).expect("typed SettingsView"))
                .map_err(Into::into)
        }
        Request::ProjectSettingsSource { query } => {
            let original = source
                .as_ref()
                .expect("settings source query captures source");
            let expected_source = query.source;
            run_checked_source_query(
                original,
                query.project,
                query.expected_revision,
                query.expected_cursor,
                "settings source",
                || pollster::block_on(session.query_project_settings_source(query)),
                |view| {
                    view.project == original.project
                        && view.revision == original.published_revision
                        && Some(view.cursor) == original.author_cursor
                        && view.source == expected_source
                },
            )
        }
        Request::ProjectFoldersSource { query } => {
            let original = source
                .as_ref()
                .expect("folders source query captures source");
            let expected_source = query.source.clone();
            run_checked_source_query(
                original,
                query.project,
                query.expected_revision,
                query.expected_cursor,
                "folders source",
                || pollster::block_on(session.query_project_folders_source(query)),
                |view| {
                    view.project == original.project
                        && view.revision == original.published_revision
                        && Some(view.cursor) == original.author_cursor
                        && view.source == expected_source
                        && view.coverage == cell_project::ProjectFoldersCoverage::FoldersOnly
                },
            )
        }
        Request::ProjectResourceArchiveSource { query } => {
            let original = source
                .as_ref()
                .expect("resource archive source query captures source");
            let expected_source = query.source;
            run_checked_source_query(
                original,
                query.project,
                query.expected_revision,
                query.expected_cursor,
                "resource archive source",
                || pollster::block_on(session.query_project_resource_archive_source(query)),
                |view| {
                    view.project == original.project
                        && view.revision == original.published_revision
                        && Some(view.cursor) == original.author_cursor
                        && view.source == expected_source
                        && view.coverage
                            == cell_project::ProjectResourceArchiveCoverage::MetadataOnly
                },
            )
        }
        Request::ProjectAssetPathsSource { query } => {
            let original = source
                .as_ref()
                .expect("asset paths source query captures source");
            let expected_source = query.source;
            run_checked_source_query(
                original,
                query.project,
                query.expected_revision,
                query.expected_cursor,
                "asset paths source",
                || pollster::block_on(session.query_project_asset_paths_source(query)),
                |view| {
                    view.project == original.project
                        && view.revision == original.published_revision
                        && Some(view.cursor) == original.author_cursor
                        && view.source == expected_source
                        && view.coverage == cell_project::ProjectAssetPathsCoverage::AssetPathsOnly
                },
            )
        }
        Request::ValidateSaved {
            profile,
            expected_revision,
        } => {
            return publication_engine::build(
                source.expect("publication retains exact source"),
                profile,
                expected_revision,
                None,
                cell_storage::OperationContext::default(),
            );
        }
        Request::PublishSaved {
            profile,
            expected_revision,
            output,
        } => {
            return publication_engine::build(
                source.expect("publication retains exact source"),
                profile,
                expected_revision,
                Some(output),
                cell_storage::OperationContext::default(),
            );
        }
        #[cfg(feature = "memory-authoring-test")]
        Request::SessionStatus => {
            let source = source.expect("lifecycle status captures its exact read source");
            let cursor = source.author_cursor.ok_or_else(|| {
                BridgeError::unsupported("Session lifecycle status requires author cursor")
            });
            cursor
                .and_then(|cursor| {
                    session
                        .query_session_lifecycle(source.project, source.published_revision, cursor)
                        .map_err(BridgeError::from)
                })
                .and_then(|status| {
                    serde_json::to_value(status).map_err(|_| {
                        BridgeError::new("internal", "lifecycle status encoding failed")
                    })
                })
        }
        #[cfg(feature = "memory-authoring-test")]
        Request::RecoveryCandidates => pollster::block_on(session.recovery_candidates())
            .map(|candidates| {
                json!({
                    "candidates": candidates
                        .iter()
                        .map(RecoveryCandidateRef::from_candidate)
                        .collect::<Vec<_>>()
                })
            })
            .map_err(Into::into),
        #[cfg(feature = "memory-authoring-test")]
        Request::SaveSettings { expected_revision } => {
            let source = source.expect("Settings save retains its original source");
            let label = "明确保存项目设置".to_owned();
            let plan = (|| {
                if expected_revision != source.published_revision {
                    return Err(BridgeError::new(
                        "revision_conflict",
                        "Settings save revision differs from context",
                    ));
                }
                let cursor = source.author_cursor.ok_or_else(|| {
                    BridgeError::unsupported("Settings save requires Session authoring")
                })?;
                let plan = pollster::block_on(session.prepare_session_save_scoped(
                    cell_id::SystemIdGenerator.generate(),
                    cell_project::ProjectSessionSaveScope::Settings,
                    label.clone(),
                    expected_revision,
                    cursor,
                ))
                .map_err(BridgeError::from)?;
                if plan.project() != source.project
                    || plan.expected_edit() != cursor
                    || plan.expected_published_revision() != expected_revision
                    || plan.scope() != cell_project::ProjectSessionSaveScope::Settings
                    || plan.is_reconciliation()
                {
                    return Err(BridgeError::new(
                        "recovery_required",
                        "Settings save must be a fresh exact scoped plan; reconcile the original uncertain operation",
                    ));
                }
                Ok(PreparedPlan::Save {
                    plan: Box::new(plan),
                    label,
                })
            })();
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        #[cfg(feature = "memory-authoring-test")]
        request @ (Request::DiscardAll { .. }
        | Request::RecoveryRestore { .. }
        | Request::RecoveryReconcile { .. }) => {
            return session_engine::lifecycle_run(
                source.expect("lifecycle command retains exact original source"),
                request,
            );
        }
        Request::Entrypoint { query } => pollster::block_on(session.query_entrypoint(query))
            .map(|v| serde_json::to_value(v).unwrap())
            .map_err(Into::into),
        Request::Catalog { query } => pollster::block_on(session.query_assets(query))
            .map(|v| serde_json::to_value(v).unwrap())
            .map_err(Into::into),
        Request::Query { query } | Request::Discover { query } => {
            let asset = query.asset;
            pollster::block_on(session.query_domain(query))
                .map(bridge_domain_view)
                .map(|value| {
                    with_core_domain_capabilities(
                        value,
                        source.as_ref().expect("domain query captures source"),
                        asset,
                    )
                })
                .map_err(Into::into)
        }
        Request::AgentQuery { query, projection } => {
            let asset = query.asset;
            pollster::block_on(session.query_projected_domain(query, projection))
                .map_err(BridgeError::from)
                .and_then(|view| crate::automation::agent_discovery::projected_value(view, false))
                .map(|value| {
                    with_core_domain_capabilities(
                        value,
                        source.as_ref().expect("Agent query captures source"),
                        asset,
                    )
                })
        }
        Request::Prepare {
            command,
            label,
            expected_revision,
        } => {
            let source = source.expect("preparation captures its original source");
            let plan = prepare_plan(&source, command, label, expected_revision);
            return Finished::Prepared {
                source,
                plan,
                apply_after: false,
            };
        }
        Request::Apply { .. } => {
            let prepared = prepared.expect("validated opaque prepared");
            let result = prepared.plan.apply(&prepared.source.session);
            return Finished::Project {
                source: prepared.source,
                result,
            };
        }
        Request::SaveAll { expected_revision } => {
            let source = source.expect("save preparation captures source");
            let plan = prepare_plan(
                &source,
                cell_project::ProjectCommand::SaveAll,
                "AI 保存全部作者文档".into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        Request::SaveDocument {
            asset,
            expected_revision,
        } => {
            let source = source.expect("save preparation captures source");
            let plan = prepare_plan(
                &source,
                cell_project::ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "AI 保存作者文档".into(),
                },
                "AI 保存作者文档".into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        Request::History {
            redo,
            expected_revision,
        } => {
            let source = source.expect("history preparation captures source");
            let command = if redo {
                cell_project::ProjectCommand::Redo
            } else {
                cell_project::ProjectCommand::Undo
            };
            let plan = prepare_plan(
                &source,
                command,
                if redo { "AI 重做" } else { "AI 撤销" }.into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        _ => Err(BridgeError::unsupported("no project task")),
    };
    Finished::Value(result)
}
