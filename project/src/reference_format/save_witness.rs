//! Save witnesses verify only their explicit paths. Header backlinks and sibling
//! refs are weak commitments: neither full closure, authorization nor ledger.
use super::*;
use cell_storage::AsyncStorage;
use std::collections::{BTreeMap, BTreeSet};

async fn member<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    root: &IndexRoot,
    proof: &IndexMembership,
    role: Role,
    b: &mut Budget,
) -> Result<()> {
    require(
        !proof.path.is_empty() && proof.path.len() <= 32 && root.count > 0,
        "membership finite nonempty path",
    )?;
    proof.value.check(project, role)?;
    let mut expected = root
        .tree
        .clone()
        .ok_or_else(|| invalid("membership empty root"))?;
    let mut seen = BTreeSet::new();
    for (at, reference) in proof.path.iter().enumerate() {
        require(
            *reference == expected && seen.insert(reference.digest),
            "membership exact next node",
        )?;
        let node: IndexNode = codec::read(storage, reference, project, Role::IndexNode, b).await?;
        match node {
            IndexNode::Leaf { entries } => {
                require(
                    at + 1 == proof.path.len()
                        && !entries.is_empty()
                        && entries.len() <= 16
                        && entries.windows(2).all(|w| w[0].0 < w[1].0),
                    "membership canonical leaf",
                )?;
                if at == 0 {
                    require(
                        root.count == entries.len() as u64,
                        "membership leaf root count",
                    )?;
                }
                require(
                    entries
                        .iter()
                        .find(|(key, _)| key == &proof.key)
                        .map(|(_, value)| value)
                        == Some(&proof.value),
                    "membership exact key/value",
                )?;
                return Ok(());
            }
            IndexNode::Branch {
                left,
                right,
                split_key,
                min_key,
                max_key,
                count,
                height,
            } => {
                left.check(project, Role::IndexNode)?;
                right.check(project, Role::IndexNode)?;
                require(
                    at + 1 < proof.path.len()
                        && left != right
                        && height > 1
                        && height <= 32
                        && count > 1
                        && min_key < split_key
                        && split_key <= max_key
                        && proof.key >= min_key
                        && proof.key <= max_key,
                    "membership branch shape/range",
                )?;
                if at == 0 {
                    require(root.count == count, "membership branch root count")?;
                }
                expected = if proof.key < split_key { left } else { right };
            }
        }
    }
    Err(invalid("membership incomplete"))
}

pub(crate) async fn verify<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    witness: &FrozenSaveWitness,
    b: &mut Budget,
) -> Result<(
    BTreeMap<db::AssetId, AuthorOwner>,
    BTreeMap<db::AssetId, SavedOwner>,
    ObjectRef,
    ObjectRef,
)> {
    codec::expected_reference(
        project,
        Role::StateRoot,
        &witness.header,
        &witness.source,
        b,
    )?;
    require(
        witness.author.len() <= 2
            && witness.author.len() == witness.saved.len()
            && witness.author.len() as u64 == witness.header.author.count
            && witness.saved.len() as u64 == witness.header.saved.count
            && witness.images.len() <= 4,
        "frozen complete owner witness bound",
    )?;
    let catalog: db::ResourceCatalog =
        codec::read(storage, &witness.header.catalog, project, Role::Catalog, b).await?;
    db::validate_catalog(&catalog).map_err(io)?;
    require(
        catalog.project_id == project
            && catalog.assets.len() == witness.author.len()
            && catalog.retired_assets.is_empty()
            && catalog.dependencies.is_empty(),
        "frozen catalog complete owner set",
    )?;
    let settings: db::ProjectSettings = codec::read(
        storage,
        &witness.header.settings,
        project,
        Role::Settings,
        b,
    )
    .await?;
    settings.validate().map_err(io)?;
    require(
        settings.name == catalog.project_name
            && catalog.project_metadata.as_ref() == Some(&settings.metadata()),
        "frozen Settings complete catalog metadata",
    )?;
    let selected_ref = witness
        .header
        .selected_settings
        .as_ref()
        .unwrap_or(&witness.header.settings);
    let selected: db::ProjectSettings =
        codec::read(storage, selected_ref, project, Role::Settings, b).await?;
    selected.validate().map_err(io)?;
    crate::history::reference_settings::require_fields(&settings, &selected)?;
    require(
        witness.header.folders.is_some() == witness.header.selected_folders.is_some(),
        "frozen Folders author/selected explicit shape",
    )?;
    // 显式端点实际读取CAS并完整校验active+trash；旧None仅按空trash seed解释。
    // 选择边返回原bundle引用，不把计算的seed地址视为已验证存储字节。
    let (_, folders) = super::load::read_folders(
        storage,
        project,
        witness.header.folders.as_ref(),
        &catalog,
        b,
    )
    .await?;
    let selected_catalog_ref = witness
        .header
        .selected_asset_catalog
        .as_ref()
        .unwrap_or(&witness.header.catalog);
    let selected_catalog: db::ResourceCatalog =
        codec::read(storage, selected_catalog_ref, project, Role::Catalog, b).await?;
    db::validate_catalog(&selected_catalog).map_err(io)?;
    crate::history::reference_asset_paths::require_static_assets(&catalog, &selected_catalog)?;
    let (_, selected_folders) = super::load::read_folders(
        storage,
        project,
        witness.header.selected_folders.as_ref(),
        &selected_catalog,
        b,
    )
    .await?;
    let mut owners = BTreeMap::new();
    let mut saved = BTreeMap::new();
    for p in &witness.author {
        member(
            storage,
            project,
            &witness.header.author,
            p,
            Role::AuthorOwner,
            b,
        )
        .await?;
        let a: AuthorOwner = codec::read(storage, &p.value, project, Role::AuthorOwner, b).await?;
        require(
            p.key == a.owner.to_string()
                && catalog.assets.contains_key(&a.owner)
                && owners.insert(a.owner, a).is_none(),
            "frozen author identity",
        )?;
    }
    for p in &witness.saved {
        member(
            storage,
            project,
            &witness.header.saved,
            p,
            Role::SavedOwner,
            b,
        )
        .await?;
        let a: SavedOwner = codec::read(storage, &p.value, project, Role::SavedOwner, b).await?;
        let record = catalog
            .revisions
            .get(&a.revision)
            .ok_or_else(|| invalid("frozen Saved revision anchor missing"))?;
        saved_content_reference(project, &a, record, b)?;
        require(
            p.key == a.owner.to_string()
                && owners.contains_key(&a.owner)
                && saved.insert(a.owner, a).is_none(),
            "frozen Saved identity",
        )?;
    }
    let mut expected = BTreeMap::new();
    for (id, author) in &owners {
        if let Some(old) = expected.insert(author.image.to_string(), (*id, author.revision)) {
            require(
                old == (*id, author.revision),
                "frozen author image identity reuse",
            )?;
        }
        let slot = &saved[id];
        if let Some(old) = expected.insert(slot.image.to_string(), (*id, slot.author_revision)) {
            require(
                old == (*id, slot.author_revision),
                "frozen image identity reuse",
            )?;
        }
    }
    require(
        expected.len() == witness.images.len(),
        "frozen exact image membership set",
    )?;
    for p in &witness.images {
        member(storage, project, &witness.header.images, p, Role::Image, b).await?;
        let image: Image = codec::read(storage, &p.value, project, Role::Image, b).await?;
        require(
            expected.remove(&p.key) == Some((image.owner, image.author_revision))
                && p.key == image.id.to_string(),
            "frozen image key/owner/revision",
        )?;
        // Semantic/domain admission is performed against the actual retained
        // endpoints by Images::get/entry, not inferred from this membership.
    }
    require(expected.is_empty(), "frozen images complete")?;
    Ok((owners, saved, folders, selected_folders))
}
