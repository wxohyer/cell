//! Trusted, reusable Blueprint seeds for the formal Project creation transaction.
//! The Host chooses metadata/profile; Core allocates every owning AssetId. This
//! factory neither opens storage nor mints Project/Asset identities or writes.
use crate::BlueprintProjectAdapter;
use cell_project::{
    ProjectCommandError, ProjectCreationTemplate, ProjectDomainAdapter, ProjectErrorCode,
    ProjectTemplateAsset,
};
use db::{AssetId, AssetKind};
use std::{collections::BTreeSet, sync::Arc};

/// An immutable trusted Host configuration. It intentionally has no default
/// profile, asset names or fixed A/B count. Core applies aggregate creation
/// budgets and its currently supported owner profile before publication.
pub struct BlueprintCreationTemplate {
    profile: &'static str,
    assets: Vec<ProjectTemplateAsset>,
}
fn invalid(reason: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, reason)
}
impl BlueprintCreationTemplate {
    pub fn new(
        profile: &'static str,
        assets: Vec<ProjectTemplateAsset>,
    ) -> Result<Self, ProjectCommandError> {
        // Same closed profile grammar as the Core registration boundary; no
        // trim, case folding or guessed namespace normalization.
        if profile.is_empty()
            || profile.len() > 128
            || !profile
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(invalid("invalid trusted Blueprint creation profile"));
        }
        if assets.is_empty() {
            return Err(invalid(
                "Blueprint creation template needs an asset specification",
            ));
        }
        let mut paths = BTreeSet::new();
        for spec in &assets {
            if spec.kind != AssetKind::Blueprint {
                return Err(invalid(
                    "Blueprint creation template only supports Blueprint assets",
                ));
            }
            if spec.display_name.trim().is_empty()
                || spec.display_name.len() > 255
                || spec.display_name.chars().any(char::is_control)
            {
                return Err(invalid("invalid Blueprint template display name"));
            }
            // AssetPath already owns the actual relative-path validation.
            if !paths.insert(spec.path.as_str()) {
                return Err(invalid("Blueprint creation template repeats an asset path"));
            }
        }
        for path in &paths {
            for (at, _) in path.match_indices('/') {
                if paths.contains(&path[..at]) {
                    return Err(invalid(
                        "Blueprint template asset path is another asset's parent",
                    ));
                }
            }
        }
        Ok(Self { profile, assets })
    }
}
impl ProjectCreationTemplate for BlueprintCreationTemplate {
    fn profile_id(&self) -> &'static str {
        self.profile
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        self.assets.clone()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.assets
            .get(index)
            .ok_or_else(|| invalid("Blueprint template asset index is out of range"))?;
        // Explicit pure candidate factory. Formal Project creation uses the
        // prepared adapter supplied by Core through the hook below.
        crate::program_adapter::empty(asset)
    }
    fn create_document_with_adapter(
        &self,
        index: usize,
        asset: AssetId,
        adapter: &dyn ProjectDomainAdapter,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.assets
            .get(index)
            .ok_or_else(|| invalid("Blueprint template asset index is out of range"))?;
        if adapter.domain().as_str() != "cell.blueprint" {
            return Err(invalid("Blueprint creation adapter domain differs"));
        }
        // This is the exact immutable environment already prepared by the
        // owning Core job, with its original budget and allocated AssetId.
        let bytes = adapter.create_document(asset)?;
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}
