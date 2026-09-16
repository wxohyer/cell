use super::*;

impl ProjectController {
    pub(crate) fn package_import_target(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Result<(ProjectId, ProjectEntryRef, cell_project::ProjectRevision), ProjectControllerOutcome>
    {
        if self.has_pending_operation() || !self.can_modify_project() {
            return Err(outcome("项目忙碌或不可写，暂时无法导入资源包"));
        }
        let project = self
            .current_project_id()
            .ok_or_else(|| outcome("请先打开项目"))?;
        let revision = self
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?
            .generation;
        Ok((
            project,
            self.resolve_destination(Some(target))?,
            cell_project::ProjectRevision::new(revision),
        ))
    }

    pub(crate) fn export_resource_package(
        &mut self,
        entries: &[ProjectBrowserEntryRef],
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍后导出");
        }
        let entries = match self.resolve_entry_snapshots(entries) {
            Ok(entries) => entries
                .into_iter()
                .map(|entry| entry.key)
                .collect::<Vec<_>>(),
            Err(error) => return error,
        };
        let Some(session) = self.session.clone() else {
            return outcome("请先打开项目");
        };
        self.dispatch_task(
            move || async move {
                ProjectTaskEvent::PackageExported(
                    cell_project::export_resource_package(
                        session.as_ref(),
                        &entries,
                        OperationContext::default(),
                    )
                    .await,
                )
            },
            "正在打包选中资源及其依赖…".into(),
        )
    }

    pub(crate) fn take_package_export(&mut self) -> Option<Vec<u8>> {
        self.package_export.take()
    }

    pub(crate) fn import_resource_package(
        &mut self,
        selected: crate::resource_package_picker::SelectedPackage,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(selected.project) {
            return outcome("项目已改变，未导入此前选择的资源包");
        }
        let target = ProjectBrowserEntryRef {
            source_id: PROJECT_BROWSER_SOURCE_ID.into(),
            entry_key: entry_key(&selected.destination),
        };
        if let Err(error) = self.package_import_target(&target) {
            return error;
        }
        let session = self.session.as_ref().unwrap().clone();
        self.dispatch_task(
            move || async move {
                if let Err(error) = cell_project::validate_resource_package(&selected.bytes) {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error));
                }
                if session
                    .current_explorer_snapshot()
                    .map(|snapshot| snapshot.generation)
                    != Ok(selected.revision.value())
                {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "import resource package",
                            "project changed while selecting the resource package",
                        ),
                    ));
                }
                let migration = match session
                    .execute_command(
                        ProjectCommand::MigrateDomains { assets: Vec::new() },
                        "升级项目资源格式以导入资源包（保留迁移备份）".into(),
                    )
                    .await
                {
                    Ok(result) => result,
                    Err(error) => {
                        return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error));
                    }
                };
                let result = if matches!(
                    migration.status,
                    ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
                ) {
                    Some(
                        cell_project::import_resource_package(
                            session.as_ref(),
                            &selected.bytes,
                            selected.destination,
                            migration.revision,
                            OperationContext::default(),
                        )
                        .await,
                    )
                } else {
                    None
                };
                ProjectTaskEvent::PackageImportCompleted { migration, result }
            },
            "正在校验资源包并准备项目格式…".into(),
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn finish(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        let last = settle(controller, initial);
        assert!(last.error_code.is_none(), "{last:?}");
        last
    }
    fn settle(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut last = initial;
        while controller.has_pending_operation() {
            if let Some(result) = controller.poll_async() {
                last = result;
            }
            assert!(Instant::now() < deadline, "package task timed out");
            std::thread::yield_now();
        }
        last
    }

    #[test]
    fn resource_package_controller_roundtrip_and_undo() {
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("PackageRoundtrip");
        let project = controller.current_project_id().unwrap();
        let destination = ProjectEntryRef::Project { id: project };
        let initial = controller.execute(
            ProjectCommand::ImportFiles {
                destination: destination.clone(),
                files: vec![ProjectImportFile {
                    name: "checker.png".into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                }],
            },
            "package fixture",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        let before = controller.current_catalog().unwrap();
        let asset = before
            .assets
            .values()
            .find(|a| a.path.as_str().ends_with("checker.png"))
            .unwrap()
            .id;
        let initial = controller.export_resource_package(&[browser_entry(
            PROJECT_BROWSER_SOURCE_ID,
            asset.to_string(),
        )]);
        finish(&mut controller, initial);
        let bytes = controller.take_package_export().expect("exported bytes");
        let stale_bytes = bytes.clone();
        let selected_revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let mut corrupt = bytes.clone();
        *corrupt.last_mut().unwrap() ^= 0x80;
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: destination.clone(),
                bytes: corrupt,
                revision: selected_revision,
            });
        assert!(settle(&mut controller, initial).error_code.is_some());
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            selected_revision.value(),
            "damaged packages must fail before project-format migration"
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: destination.clone(),
                bytes,
                revision: selected_revision,
            });
        finish(&mut controller, initial);
        assert_eq!(
            controller.current_catalog().unwrap().assets.len(),
            before.assets.len() + 1
        );
        let initial = controller.execute(
            ProjectCommand::Undo,
            "undo package",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        assert_eq!(controller.current_catalog().unwrap().assets, before.assets);
        let current = controller.current_catalog().unwrap();
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination,
                bytes: stale_bytes,
                revision: selected_revision,
            });
        assert!(settle(&mut controller, initial).error_code.is_some());
        assert_eq!(controller.current_catalog().unwrap(), current);
    }

    #[test]
    #[ignore = "requires CELL_RESOURCE_PACKAGE_PATH pointing to an external .cellpack"]
    fn external_resource_package_imports_through_registered_editor_adapters() {
        let path = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_PATH").expect("set CELL_RESOURCE_PACKAGE_PATH"),
        );
        let bytes = std::fs::read(&path).expect("read external package");
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("ExternalPackageImport");
        let project = controller.current_project_id().unwrap();
        let revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: ProjectEntryRef::Project { id: project },
                revision,
                bytes,
            });
        let outcome = settle(&mut controller, initial);
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        let catalog = controller.current_catalog().unwrap();
        assert!(!catalog.assets.is_empty());
        eprintln!(
            "imported {} resources from {}",
            catalog.assets.len(),
            path.display()
        );
    }

    #[test]
    #[ignore = "writes the explicit CELL_RESOURCE_PACKAGE_TARGET project"]
    fn external_resource_package_imports_into_explicit_project() {
        let package = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_PATH").expect("set CELL_RESOURCE_PACKAGE_PATH"),
        );
        let target = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_TARGET")
                .expect("set CELL_RESOURCE_PACKAGE_TARGET"),
        );
        let bytes = std::fs::read(&package).expect("read external package");
        let mut controller = ProjectController::new();
        let initial = controller
            .apply_startup(cell_project::DesktopProjectStartup::parse(
                Some(target.as_os_str()),
                None,
            ))
            .expect("startup opens target");
        let opened = settle(&mut controller, initial);
        assert!(opened.error_code.is_none(), "{opened:?}");
        let project = controller.current_project_id().expect("opened project");
        let before = controller.current_catalog().unwrap().assets.len();
        let revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: ProjectEntryRef::Project { id: project },
                revision,
                bytes,
            });
        let imported = settle(&mut controller, initial);
        assert!(imported.error_code.is_none(), "{imported:?}");
        let after = controller.current_catalog().unwrap().assets.len();
        assert_eq!(after, before + 16);
        eprintln!(
            "imported {} resources into {}",
            after - before,
            target.display()
        );
    }
}
