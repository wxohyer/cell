use cell_id::NamespacedIdGenerator;
use cell_permission::{
    Effect, PolicyId, PolicyRule, PrincipalContext, PrincipalId, SubjectSelector,
};
use db::{ProjectId, ResourceCatalog};

pub(crate) const LOCAL_RESOURCE_CAPABILITIES: &[&str] = &[
    "project.view",
    "project.session.discard",
    "project.settings.edit",
    "asset.view",
    "project.resource.reconcile",
    "project.resource.create",
    "project.resource.rename",
    "project.resource.move",
    "project.resource.duplicate",
    "project.resource.delete",
    "project.resource.restore",
    "project.resource.set_entrypoint",
    "project.resource.import",
    "project.domain.edit",
    "project.domain.commit",
    "project.checkpoint",
];

// The v2 local owner travels with the workspace. Keep the identity namespace
// used by existing Native projects when opening the same bytes in a browser.
pub(crate) const DOCUMENT_OWNER_NAMESPACE: &str = "desktop";

pub(crate) fn local_principal(project: ProjectId, host: &str) -> PrincipalContext {
    let generator = NamespacedIdGenerator::new(project.into_raw());
    PrincipalContext::new(generator.derive::<PrincipalId>(format!("{host}-local-owner")))
}

pub(crate) fn bootstrap_local_permissions(
    catalog: &mut ResourceCatalog,
    principal: &PrincipalContext,
    host: &str,
) -> Result<(), cell_permission::PermissionError> {
    bootstrap_local_policy(catalog.project_id, &mut catalog.policies, principal, host)
}

pub(crate) fn bootstrap_local_policy(
    project: ProjectId,
    policies: &mut cell_permission::PolicySet,
    principal: &PrincipalContext,
    host: &str,
) -> Result<(), cell_permission::PermissionError> {
    let generator = NamespacedIdGenerator::new(project.into_raw());
    let scope = db::project_scope_for(project)?;
    for capability in LOCAL_RESOURCE_CAPABILITIES {
        let capability_id = capability.parse()?;
        if policies.rules().any(|rule| {
            rule.subject == SubjectSelector::Principal(principal.principal())
                && rule.capability == capability_id
                && rule.scope == scope
                && rule.effect == Effect::Allow
        }) {
            continue;
        }
        policies.insert(PolicyRule::new(
            generator.derive::<PolicyId>(format!("{host}-local-owner:{capability}")),
            SubjectSelector::Principal(principal.principal()),
            capability_id,
            scope.clone(),
            Effect::Allow,
        ))?;
    }
    Ok(())
}
