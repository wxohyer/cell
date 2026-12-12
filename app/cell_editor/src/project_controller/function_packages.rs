//! Function archives use the same reviewed import/author acceptance path as resource packages.
use super::*;

impl ProjectController {
    pub(crate) fn import_function_package(
        &mut self,
        selected: crate::function_package_picker::SelectedFunctionPackage,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(selected.project) {
            return outcome("项目已改变，未导入此前选择的函数包");
        }
        if selected.bytes.is_empty() || selected.bytes.len() > 16 * 1024 * 1024 {
            return outcome("函数包必须非空且不超过 16 MiB");
        }
        let (path, display_name) = match function_resource_path(&selected.name) {
            Ok(value) => value,
            Err(message) => return outcome(message),
        };
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let target = ProjectBrowserEntryRef {
            source_id: PROJECT_BROWSER_SOURCE_ID.into(),
            entry_key: entry_key(&selected.destination),
        };
        if let Err(error) = self.package_import_target(&target) {
            return error;
        }
        let session = self.session.as_ref().unwrap().clone();
        let generation = self.session_binding_generation;
        #[cfg(feature = "memory-authoring-test")]
        let author_cursor = if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            match session.edit_cursor() {
                Ok(cursor) => Some(cursor),
                Err(error) => return scene_port_outcome(error),
            }
        } else {
            None
        };
        let context = OperationContext::default();
        self.dispatch_task(
            move || async move {
                if session
                    .current_explorer_snapshot()
                    .map(|snapshot| snapshot.generation)
                    != Ok(selected.revision.value())
                {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "import function package",
                            "选择函数包期间项目版本已改变，请重新选择",
                        ),
                    ));
                }
                // A newly created document may still be publishing its recovery record.
                // Wait only for the selected author revision, never retry the import write.
                if let Some(document) = session.document_session()
                    && let Err(error) = cell_project::retry_immutable_session_read(
                        &context,
                        "wait for document recovery",
                        || async {
                            let state = document.state()?;
                            if state.author != selected.revision.value() {
                                return Err(ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::RevisionConflict,
                                    "import function package",
                                    "选择函数包期间项目版本已改变，请重新选择",
                                ));
                            }
                            if state.recovery_synced < state.author
                                || state.save_in_flight
                                || state.publication_uncertain
                            {
                                return Err(ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::Busy,
                                    "import function package",
                                    "文档仍在持久化，请稍后再导入函数包",
                                ));
                            }
                            Ok(())
                        },
                    )
                    .await
                {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error));
                }
                let candidate = match blueprint_editor::prepare_function_package_import_retained(
                    session.as_ref(),
                    &selected.bytes,
                    selected.destination,
                    path,
                    display_name,
                    selected.revision,
                    context.clone(),
                )
                .await
                {
                    Ok(candidate) => candidate,
                    Err(failure) => {
                        return match failure.run {
                            Some(run) => ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup: Arc::new(resource_packages::OriginalImportCleanup::Run(
                                    run,
                                )),
                                context,
                                error: failure.error,
                            },
                            None => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(failure.error))
                            }
                        };
                    }
                };
                let blueprint_editor::FunctionPackageImportCandidate { run, prepared } = candidate;
                let Some(run) = run else {
                    return ProjectTaskEvent::PackageImportCompleted {
                        project: selected.project,
                        result: session.apply_prepared(prepared).await,
                        session,
                        generation,
                        label: "导入外部函数包".into(),
                    };
                };
                let cleanup = Arc::new(resource_packages::OriginalImportCleanup::Run(run.clone()));
                let ticket = match prepared.outcome_ticket() {
                    Ok(ticket) => ticket,
                    Err(error) => {
                        return ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        };
                    }
                };
                #[cfg(feature = "memory-authoring-test")]
                if let Some(cursor) = author_cursor {
                    return match session.accept_prepared_session_edit(prepared, cursor).await {
                        Ok(accepted) => {
                            if accepted.status
                                != cell_project::ProjectSessionEditStatus::AcceptedInSession
                                && let Err(cleanup) =
                                    session.cancel_import(&run, context.clone()).await
                            {
                                return ProjectTaskEvent::PackageImportCleanupRequired {
                                    session,
                                    cleanup: Arc::new(
                                        resource_packages::OriginalImportCleanup::Run(run),
                                    ),
                                    context,
                                    error: ProjectSessionPortError::new(
                                        cleanup.code(),
                                        "import function package",
                                        format!("函数包未被会话接受，暂存清理失败：{cleanup}"),
                                    ),
                                };
                            }
                            ProjectTaskEvent::SessionHistoryCompleted {
                                project: selected.project,
                                session,
                                label: "导入外部函数包".into(),
                                result: Ok(accepted),
                                blueprint: None,
                                scene_selection: None,
                                effects: CommandCompletionEffects::default(),
                            }
                        }
                        Err(error) => resource_packages::unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            Some(cursor),
                            "导入外部函数包",
                            None,
                            error,
                        ),
                    };
                }
                // Unknown apply results keep their staging witness; never cancel or retry blindly.
                let result = match session.apply_prepared(prepared).await {
                    Ok(result) => Ok(result),
                    Err(error) => {
                        return resource_packages::unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            None,
                            "导入外部函数包",
                            None,
                            error,
                        );
                    }
                };
                if let Ok(applied) = &result
                    && !matches!(
                        applied.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                    )
                    && let Err(cleanup) = session.cancel_import(&run, context.clone()).await
                {
                    return ProjectTaskEvent::PackageImportCleanupRequired {
                        session,
                        cleanup: Arc::new(resource_packages::OriginalImportCleanup::Run(run)),
                        context,
                        error: ProjectSessionPortError::new(
                            cleanup.code(),
                            "import function package",
                            format!("函数包未发布，暂存清理失败：{cleanup}"),
                        ),
                    };
                }
                ProjectTaskEvent::PackageImportCompleted {
                    project: selected.project,
                    session,
                    generation,
                    label: "导入外部函数包".into(),
                    result,
                }
            },
            "正在校验并导入外部函数包…".into(),
        )
    }
}

fn function_resource_path(name: &str) -> Result<(db::AssetPath, String), &'static str> {
    if name.len() > 240 || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        return Err("函数包文件名无效");
    }
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return Err("请选择 .cellfn 函数包");
    };
    if !extension.eq_ignore_ascii_case("cellfn")
        || stem.trim().is_empty()
        || stem == "."
        || stem == ".."
    {
        return Err("请选择有效的 .cellfn 函数包");
    }
    let path =
        db::AssetPath::new(format!("{stem}.cellfunclib")).map_err(|_| "函数包资源路径无效")?;
    Ok((path, stem.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn function_archive_name_maps_to_internal_resource_without_path_escape() {
        let (path, label) = function_resource_path("数学工具.CELLFN").unwrap();
        assert_eq!(path.as_str(), "数学工具.cellfunclib");
        assert_eq!(label, "数学工具");
        for invalid in [
            "../a.cellfn",
            "a/b.cellfn",
            "a\\b.cellfn",
            ".cellfn",
            "a.cellfunclib",
        ] {
            assert!(function_resource_path(invalid).is_err(), "{invalid}");
        }
    }
}
