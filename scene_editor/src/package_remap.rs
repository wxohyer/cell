//! Typed reference rewriting for portable packages. Local model/slot IDs remain stable;
//! project asset and pinned revision identities are allocated by the import transaction.
use cell_3d::asset::AssetRef;
use cell_project::{ImportAssetIdentity, ProjectCommandError, ProjectErrorCode};
use db::AssetId;
use std::collections::BTreeMap;

pub(crate) fn reference(
    value: &mut AssetRef,
    assets: &BTreeMap<AssetId, AssetId>,
    identities: Option<&BTreeMap<AssetId, ImportAssetIdentity>>,
) -> Result<(), ProjectCommandError> {
    if let Some(destination) = assets.get(&value.asset) {
        if value.revision.is_some() {
            value.revision = Some(
                identities
                    .and_then(|map| map.get(&value.asset))
                    .filter(|identity| identity.asset == *destination)
                    .and_then(|identity| identity.revision)
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::Unsupported,
                            "copying a pinned resource requires an explicit revision mapping",
                        )
                    })?,
            );
        }
        value.asset = *destination;
    } else if identities.is_some() {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "resource package is missing a referenced asset",
        ));
    }
    Ok(())
}
