//! Shell integration of read-only library discovery and local execution leases.
use super::*;
use function_libraries::FunctionLibraryAction;

impl CellEditor {
    pub(super) fn retire_function_library_scope(&mut self) {
        let current = self.project_controller.current_project_id().map(|project| {
            (
                project,
                self.project_controller.application_session_generation(),
            )
        });
        if let Some(old) = self.function_catalog_scope.as_ref()
            && current != Some((old.0, old.1))
        {
            self.function_execution_approvals.revoke_project(old.0);
            if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                live.host.retire_revoked_sync_instances();
            }
            self.function_libraries.detach();
            self.function_catalog_scope = None;
            self.function_catalog_retries = 0;
            self.sync_function_palette();
        }
    }
    pub(super) fn capture_function_rebind_target(&mut self) {
        let target = (|| {
            let context = self.project_controller.blueprint_edit_context()?;
            let selected = self.project_controller.blueprint_selected_nodes();
            if selected.len() != 1 {
                return None;
            }
            let snapshot = self.project_controller.blueprint_snapshot()?;
            let node = snapshot.document.node(selected[0])?;
            let blueprint_editor::NodeProperty::LibraryCall(call) = &node.property else {
                return None;
            };
            let definition = snapshot.author_definition.as_ref()?;
            let (import, _, reference) = definition.library_callable(call).ok()?;
            Some(function_libraries::FunctionLibraryRebindTarget {
                context,
                node: node.id,
                reference: reference.clone(),
                source: import.package_source,
            })
        })();
        self.function_libraries.set_rebind_target(target);
    }
    pub(super) fn refresh_function_catalog(&mut self) -> Result<(), String> {
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let project = session.manifest().project_id;
        // The stamp comes from the complete authorized Project explorer snapshot.
        // An empty package set needs no extra reader competing with author operations.
        let packages_present = !self.project_controller.function_package_stamp().is_empty();
        self.function_libraries.request_refresh(
            project,
            session,
            revision,
            generation,
            packages_present,
        );
        self.sync_function_palette();
        Ok(())
    }
    fn sync_function_palette(&mut self) {
        let mut entries = crate::builtin_function_libraries::catalog().to_vec();
        entries.extend(self.function_libraries.catalog());
        self.blueprint_palette.set_library_catalog(entries);
    }
    pub(super) fn poll_function_libraries(&mut self) {
        self.retire_function_library_scope();
        let scope = self.project_controller.current_project_id().map(|project| {
            (
                project,
                self.project_controller.application_session_generation(),
                self.project_controller.function_package_stamp().to_vec(),
            )
        });
        if scope != self.function_catalog_scope {
            self.function_catalog_retries = 0;
            if scope.is_none() {
                self.function_catalog_scope = None;
                self.function_libraries.detach();
                self.sync_function_palette();
            } else if self.refresh_function_catalog().is_ok() {
                self.function_catalog_scope = scope;
            }
        }
        if self.function_libraries.poll() {
            self.sync_function_palette();
        }
        while let Some(result) = self.function_libraries.poll_execution_verification() {
            let status = result
                .map_err(|error| error.to_string())
                .and_then(|proof| self.apply_verified_function_package_execution(proof))
                .unwrap_or_else(|error| error);
            self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
        }
        // This is a new read-only projection request at a new baseline, never
        // a retry or rebase of an author Command with an unknown outcome.
        if self.function_libraries.take_new_baseline_request() && self.function_catalog_retries < 3
        {
            self.function_catalog_retries += 1;
            let _ = self.refresh_function_catalog();
        }
        let approved = self
            .project_controller
            .current_project_id()
            .map(|project| {
                self.function_execution_approvals
                    .for_project(project)
                    .into_keys()
                    .collect()
            })
            .unwrap_or_default();
        if let Some(root) = self
            .function_libraries
            .take_root(&self.declarative.theme(), &approved)
        {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.function_library_panel,
                |widget| {
                    let layer = widget
                        .as_any_mut()
                        .downcast_mut::<recovery_layer::RecoveryLayer>()
                        .expect("function library overlay slot");
                    let _ = layer.install_root(root);
                },
            );
        }
    }
    pub(super) fn handle_function_library_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(intent) = self.function_libraries.handle_action(action) else {
            return false;
        };
        let result = self.apply_function_library_intent(intent);
        let status = result.unwrap_or_else(|error| error);
        self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
        true
    }
    fn apply_function_library_intent(
        &mut self,
        intent: FunctionLibraryAction,
    ) -> Result<String, String> {
        let (project, generation, source, digest, allow) = match intent {
            FunctionLibraryAction::Rebind { action } => {
                let outcome = self.project_controller.apply_blueprint_edit(action);
                let status = outcome.status.clone();
                let failed = outcome.error_code.is_some();
                self.apply_project_outcome(outcome);
                if failed {
                    return Err(status);
                }
                self.function_libraries.hide();
                return Ok("正在按原作者基线恢复或升级函数库…".into());
            }
            FunctionLibraryAction::Refresh {
                project,
                generation,
            } => {
                self.function_catalog_retries = 0;
                if self.project_controller.current_project_id() != Some(project)
                    || self.project_controller.application_session_generation() != generation
                {
                    return Err("函数库窗口的项目已改变，请重新打开".into());
                }
                self.refresh_function_catalog()?;
                return Ok("正在重新读取项目函数包…".into());
            }
            FunctionLibraryAction::Grant {
                project,
                generation,
                package_source,
                digest,
            } => (project, generation, package_source, digest, true),
            FunctionLibraryAction::Revoke {
                project,
                generation,
                package_source,
                digest,
            } => (project, generation, package_source, digest, false),
        };
        let (session, revision, current_generation) =
            self.project_controller.application_run_source()?;
        if session.manifest().project_id != project || generation != current_generation || source.project != project.into_raw()
            || !self.function_libraries.catalog().iter().any(|entry| entry.package_source == Some(source)
                && matches!(&entry.reference.implementation, cell_blueprint_function::ImplementationRef::Wasm {package_digest,..} if package_digest==&digest)) {
            return Err("函数包来源已改变，请重新读取后再授权".into());
        }
        self.function_libraries.request_execution_verification(
            session,
            crate::function_package_execution::FunctionPackageExecutionIntent {
                action: if allow {
                    crate::function_package_execution::FunctionPackageExecutionAction::Grant
                } else {
                    crate::function_package_execution::FunctionPackageExecutionAction::Revoke
                },
                project,
                session_generation: generation,
                expected_revision: revision,
                source,
                package_digest: digest,
            },
        )?;
        Ok("正在核对函数包的精确来源和读取权限…".into())
    }
    pub(super) fn apply_verified_function_package_execution(
        &mut self,
        proof: crate::function_package_execution::VerifiedFunctionPackageExecution,
    ) -> Result<String, String> {
        let (session, _, generation) = self.project_controller.application_run_source()?;
        proof
            .recheck(&session, generation)
            .map_err(|error| error.to_string())?;
        let intent = proof.intent();
        match intent.action {
            crate::function_package_execution::FunctionPackageExecutionAction::Grant => {
                self.function_execution_approvals
                    .approve(intent.project, &intent.package_digest)?;
                Ok("已允许此精确函数包在本项目、本次应用会话中执行".into())
            }
            crate::function_package_execution::FunctionPackageExecutionAction::Revoke => {
                self.function_execution_approvals
                    .revoke(intent.project, &intent.package_digest);
                if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
                    live.host.retire_revoked_sync_instances();
                }
                Ok("已撤销此函数包执行授权；尚未接纳的运算会取消".into())
            }
        }
    }
}
