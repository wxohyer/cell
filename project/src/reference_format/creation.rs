//! Trusted Host factories selected through the formal lifecycle transaction.
use super::*;
use crate::{
    ProjectCreationTemplate, ProjectDomainAdapter, ProjectStoreError, ProjectStoreErrorCode,
    ProjectTemplateAsset,
};
use cell_id::{IdGenerator, IdGeneratorExt};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub(crate) struct RegisteredTemplate {
    pub factory: Arc<dyn ProjectCreationTemplate>,
    pub specs: Arc<[ProjectTemplateAsset]>,
}
#[derive(Default)]
pub(crate) struct CreationRegistry(Mutex<Registry>);
#[derive(Default)]
struct Registry {
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    templates: BTreeMap<String, RegisteredTemplate>,
}
fn store_error(e: impl std::fmt::Display) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::InvalidRequest,
        "configure project provider",
        e,
    )
}
impl CreationRegistry {
    pub fn register_domains(
        &self,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> std::result::Result<(), ProjectStoreError> {
        let mut seen = BTreeSet::new();
        for d in &domains {
            if !seen.insert(d.domain()) {
                return Err(store_error("duplicate domain adapter"));
            }
            if d.persistence_descriptor().is_some() {
                runtime::descriptor(d.as_ref()).map_err(store_error)?;
            }
        }
        let mut registry = self.0.lock().map_err(store_error)?;
        // Explicit trusted Host replacement before open. Existing Sessions own
        // their original Arc registry and cannot silently change under a plan.
        registry.domains = domains;
        Ok(())
    }
    pub fn register_template(
        &self,
        factory: Arc<dyn ProjectCreationTemplate>,
    ) -> std::result::Result<(), ProjectStoreError> {
        let profile = factory.profile_id();
        if profile.is_empty()
            || profile.len() > 128
            || !profile
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(store_error("invalid trusted template profile ID"));
        }
        let specs = factory.asset_specs();
        if specs.is_empty() || specs.len() > MAX_ACTIVE_AUTHORS {
            return Err(store_error(
                "template exceeds the bounded active owner profile",
            ));
        }
        let mut paths = BTreeSet::new();
        for s in &specs {
            if s.display_name.is_empty()
                || s.display_name.len() > 255
                || s.display_name.chars().any(char::is_control)
                || !paths.insert(s.path.clone())
            {
                return Err(store_error("invalid/duplicate template asset"));
            }
        }
        let sorted: Vec<_> = paths.iter().collect();
        if sorted
            .windows(2)
            .any(|p| p[1].as_str().starts_with(&format!("{}/", p[0].as_str())))
        {
            return Err(store_error("template asset/path prefix collision"));
        }
        let domains = factory.domain_adapters();
        let mut registry = self.0.lock().map_err(store_error)?;
        if registry.templates.contains_key(profile) {
            return Err(store_error("template profile already registered"));
        }
        for domain in domains {
            runtime::descriptor(domain.as_ref()).map_err(store_error)?;
            if let Some(existing) = registry
                .domains
                .iter()
                .find(|d| d.domain() == domain.domain())
            {
                if existing.persistence_descriptor() != domain.persistence_descriptor() {
                    return Err(store_error("template/provider domain profile mismatch"));
                }
            } else {
                registry.domains.push(domain);
            }
        }
        registry.templates.insert(
            profile.into(),
            RegisteredTemplate {
                factory,
                specs: Arc::from(specs),
            },
        );
        Ok(())
    }
    pub fn domains(
        &self,
    ) -> std::result::Result<Vec<Arc<dyn ProjectDomainAdapter>>, ProjectStoreError> {
        Ok(self.0.lock().map_err(store_error)?.domains.clone())
    }
    pub fn resolve(
        &self,
        profile: Option<&str>,
    ) -> std::result::Result<Option<RegisteredTemplate>, ProjectStoreError> {
        let registry = self.0.lock().map_err(store_error)?;
        profile
            .map(|id| {
                registry
                    .templates
                    .get(id)
                    .cloned()
                    .ok_or_else(|| store_error("unregistered creation profile"))
            })
            .transpose()
    }
}
pub(crate) fn populate<G: IdGenerator + Clone>(
    state: &mut crate::ProjectResourceState,
    template: Option<&RegisteredTemplate>,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    principal: &cell_permission::PrincipalContext,
    ids: &mut G,
    creation_budget: &mut Budget,
) -> Result<()> {
    let Some(template) = template else {
        return Ok(());
    };
    require(
        state.catalog.assets.is_empty() && state.working_copies.is_empty(),
        "template cannot overwrite existing author state",
    )?;
    let mut candidate = state.clone();
    let mut next_ids = ids.clone();
    let mut source_total = 0u64;
    let mut content_total = 0u64;
    for (index, spec) in template.specs.iter().enumerate() {
        let mut matches = domains.iter().filter(|a| a.supports(&spec.kind));
        let domain = matches
            .next()
            .ok_or_else(|| invalid("template domain missing"))?;
        require(matches.next().is_none(), "ambiguous template domain")?;
        let descriptor = domain
            .persistence_descriptor()
            .ok_or_else(|| invalid("template domain persistence unsupported"))?;
        let owner = next_ids.generate::<db::AssetId>();
        crate::domain_preparation::prepare_environment(domain.as_ref(), creation_budget)?;
        let source =
            template
                .factory
                .create_document_with_adapter(index, owner, domain.as_ref())?;
        require(
            source.len() as u64 <= descriptor.max_body_bytes,
            "template body budget",
        )?;
        source_total = source_total
            .checked_add(source.len() as u64)
            .ok_or_else(|| budget("template total body bytes"))?;
        require(source_total <= 64 << 20, "template aggregate bodies")?;
        // 身份由原 Core 候选分配；只规范化目标正文，不重写工厂的外部来源。
        // 输入与实际入库输出各受原 64MiB 容量上限约束，不能只核原排版长度。
        let (working, bytes) = crate::domain_preparation::with_open_budget(
            domain.as_ref(),
            owner,
            source.as_slice(),
            creation_budget,
            |budget, source, bounded| {
                if !bounded {
                    let upper = (source.len() as u64)
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(65536))
                        .ok_or_else(|| super::budget("template canonical/open upper"))?;
                    budget.work(upper)?;
                    budget.stage(upper)?;
                    budget.resident(upper)?;
                }
                let (working, bytes) = crate::domain_preparation::open_canonical_root(
                    domain.as_ref(),
                    owner,
                    source,
                    descriptor.max_body_bytes,
                )?;
                let metrics = working.preparation_metrics();
                Ok(((working, bytes), metrics))
            },
        )?;
        content_total = content_total
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| budget("template canonical total body bytes"))?;
        require(
            content_total <= 64 << 20,
            "template aggregate canonical bodies",
        )?;
        let now = chrono::Utc::now();
        let revision = next_ids.generate::<db::AssetRevisionId>();
        candidate.catalog.assets.insert(
            owner,
            db::AssetRecord {
                id: owner,
                kind: spec.kind.clone(),
                path: spec.path.clone(),
                display_name: spec.display_name.clone(),
                tags: BTreeSet::new(),
                current_revision: Some(revision),
                created_at: now,
                updated_at: now,
            },
        );
        candidate.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: owner,
                parent: None,
                author: principal.principal(),
                created_at: now,
                message: "Initial trusted template".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: db::BlobId::for_bytes(&bytes),
                    len: bytes.len() as u64,
                }],
            },
        );
        candidate.working_copies.insert(
            owner,
            crate::ProjectWorkingCopy {
                domain: domain.domain().to_string(),
                revision: 0,
                bytes: crate::ProjectDocumentBytes::with_baseline(working, bytes),
                dirty: false,
            },
        );
    }
    let mut checked =
        crate::ProjectResourceState::new(candidate.catalog, candidate.entrypoints).map_err(io)?;
    checked.working_copies = candidate.working_copies;
    checked.validate().map_err(io)?;
    *state = checked;
    *ids = next_ids;
    Ok(())
}
