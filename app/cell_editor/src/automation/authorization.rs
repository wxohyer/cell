//! Shared local delegation policy; Session remains the authorization authority.
/// The local grant is a capability subset of the existing session, not a new Principal.
/// ProjectSession independently authorizes the prepared command again at application time.
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn authorize_host_operation(
    operation: &str,
    requirements: &[cell_project::AuthorizationRequirement],
    project_scope: Option<&cell_permission::ScopePath>,
    writes_granted: bool,
    project_writable: bool,
) -> bool {
    if let Some(readonly) = crate::automation::breakpoint_protocol::operation_readonly(operation) {
        // Personal configuration is not author content, and does not require a writer lease.
        return project_scope.is_some() && requirements.is_empty() && (readonly || writes_granted);
    }
    if matches!(
        operation,
        "project.create"
            | "project.create_with_profile"
            | "project.recover_creation"
            | "project.open"
    ) {
        // Provider lifecycle access is independent of the currently open project's
        // writer lease. Its own terminal receipt must survive opening read-only.
        return writes_granted && requirements.is_empty();
    }
    authorize_delegation(
        operation,
        requirements,
        project_scope,
        writes_granted && project_writable,
    )
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn authorize_delegation(
    operation: &str,
    requirements: &[cell_project::AuthorizationRequirement],
    project_scope: Option<&cell_permission::ScopePath>,
    writable: bool,
) -> bool {
    if matches!(
        operation,
        "resource.package.export" | "publication.validate_saved" | "publication.publish_saved"
    ) {
        return project_scope.is_some_and(|scope| {
            requirements.iter().all(|requirement| {
                scope.is_ancestor_of(&requirement.scope)
                    && requirement.capability.as_str() == "asset.view"
            })
        });
    }
    if matches!(operation, "editor.ui.observe" | "editor.ui.select_node") {
        return project_scope.is_some_and(|scope| {
            requirements.iter().all(|requirement| {
                scope.is_ancestor_of(&requirement.scope)
                    && requirement.capability.as_str() == "asset.view"
            })
        });
    }
    if operation == "editor.ui.perform" {
        return writable
            && project_scope.is_some_and(|scope| {
                requirements.iter().all(|requirement| {
                    scope.is_ancestor_of(&requirement.scope)
                        && requirement.capability.as_str() == "asset.view"
                })
            });
    }
    if matches!(
        operation,
        "run.observe" | "run.ui.observe" | "run.interfaces" | "run.poll"
    ) {
        return project_scope.is_some_and(|scope| {
            requirements.iter().all(|requirement| {
                scope.is_ancestor_of(&requirement.scope)
                    && requirement.capability.as_str() == "asset.view"
            })
        });
    }
    if matches!(
        operation,
        "session.result"
            | "session.status"
            | "recovery.candidates"
            | "project.catalog"
            | "function_package.catalog"
            | "project.settings"
            | "project.folders_source"
            | "project.resource_archive_source"
            | "project.asset_paths_source"
            | "project.entrypoint"
            | "document.query"
            | "capabilities.discover"
            | "editor.view_intent"
            | "preview.observe"
            | "preview.perform"
            | "run.observe"
            | "run.ui.observe"
            | "run.interfaces"
            | "run.poll"
    ) {
        return requirements.is_empty();
    }
    if !writable
        || !matches!(
            operation,
            "project.save_settings"
                | "session.discard"
                | "session.close"
                | "recovery.restore"
                | "recovery.reconcile"
                | "command.prepare.semantic"
                | "command.prepare.extract"
                | "command.prepare.create"
                | "command.prepare.rename"
                | "command.prepare.delete"
                | "command.prepare.restore"
                | "command.prepare.move"
                | "command.prepare.duplicate"
                | "command.prepare.set_entrypoint"
                | "command.prepare.settings"
                | "command.apply"
                | "command.cancel"
                | "project.save_all"
                | "document.save"
                | "history.undo"
                | "history.redo"
                | "run.debug.readback"
                | "run.debug.targets"
                | "run.debug.pause"
                | "run.debug.continue"
                | "run.debug.step_into"
                | "run.debug.step_over"
                | "run.debug.step_out"
                | "run.debug.cancel"
                | "run.debug.frames"
                | "run.debug.variables"
                | "run.debug.breakpoints"
                | "run.start"
                | "run.graph_trial"
                | "run.test_ui"
                | "run.pause"
                | "run.resume"
                | "run.stop"
                | "run.diagnostics.revoke"
                | "run.ui_value.revoke"
                | "run.scene_animator.revoke"
                | "run.public_number.revoke"
                | "run.cancel_start"
                | "run.ui.perform"
                | "resource.package.prepare"
                | "resource.package.cancel"
                | "resource.function_package.prepare"
                | "resource.function_package.cancel"
                | "function_package.execution.grant"
                | "function_package.execution.revoke"
                | "resource.import3d.prepare"
                | "resource.import3d.cancel"
        )
    {
        return false;
    }
    let Some(project_scope) = project_scope else {
        return false;
    };
    requirements.iter().all(|requirement| {
        project_scope.is_ancestor_of(&requirement.scope)
            && (matches!(
                requirement.capability.as_str(),
                "asset.view"
                    | "project.settings.edit"
                    | "project.session.discard"
                    | "project.checkpoint"
                    | "project.domain.edit"
                    | "project.domain.commit"
                    | "project.resource.create"
                    | "project.resource.rename"
                    | "project.resource.delete"
                    | "project.resource.move"
                    | "project.resource.duplicate"
                    | "project.resource.restore"
                    | "project.resource.set_entrypoint"
            ) || (requirement.capability.as_str() == "project.view"
                && requirement.scope == *project_scope)
                || (matches!(
                    operation,
                    "resource.import3d.prepare"
                        | "resource.function_package.prepare"
                        | "resource.package.prepare"
                        | "recovery.reconcile"
                        | "command.apply"
                ) && requirement.capability.as_str() == "project.resource.import"))
    })
}
