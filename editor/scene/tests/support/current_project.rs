//! New test projects publish the full current Project authority at creation.
//! Repository catalog creation alone is deliberately insufficient to open a project.
#![allow(dead_code)]
use cell_id::{NamespacedIdGenerator, SystemIdGenerator};
use cell_permission::{
    Effect, PolicyId, PolicyRule, PrincipalContext, PrincipalId, SubjectSelector,
};
use cell_project::{
    ProjectReferenceWriterGuard, ProjectResourceSession, ProjectResourceState, ProjectWriteLease,
};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{HistoryLimits, ProjectSettings, ProjectWorkspace, ResourceCatalog};
use std::path::Path;
use std::sync::{Arc, Mutex};

const LOCAL_CAPABILITIES: &[&str] = &[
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

pub async fn initialize_current(root: &Path, mut catalog: ResourceCatalog) {
    let workspace = ProjectWorkspace::open(root).unwrap();
    let project = catalog.project_id;
    let generator = NamespacedIdGenerator::new(project.into_raw());
    let principal = PrincipalContext::new(generator.derive::<PrincipalId>("desktop-local-owner"));
    let scope = db::project_scope_for(project).unwrap();
    for capability in LOCAL_CAPABILITIES {
        let capability_id = capability.parse().unwrap();
        if catalog.policies.rules().any(|rule| {
            rule.subject == SubjectSelector::Principal(principal.principal())
                && rule.capability == capability_id
                && rule.scope == scope
                && rule.effect == Effect::Allow
        }) {
            continue;
        }
        catalog
            .policies
            .insert(PolicyRule::new(
                generator.derive::<PolicyId>(format!("desktop-local-owner:{capability}")),
                SubjectSelector::Principal(principal.principal()),
                capability_id,
                scope.clone(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let settings = ProjectSettings {
        name: catalog.project_name.clone(),
        author: String::new(),
        description: String::new(),
        version: String::new(),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: None,
    };
    catalog.project_metadata = Some(settings.metadata());
    let lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    let guard = ProjectReferenceWriterGuard::native(Arc::new(Mutex::new(lease)));
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap();
    drop(
        ProjectResourceSession::create_with_domains(
            storage,
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            settings,
            SystemIdGenerator,
            HistoryLimits::default(),
            Vec::new(),
            principal,
            guard,
        )
        .await
        .unwrap(),
    );
}
