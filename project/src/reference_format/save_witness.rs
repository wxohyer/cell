//! Save witnesses verify only their explicit paths. Header backlinks and sibling
//! refs are weak commitments: neither full closure, authorization nor ledger.
use super::*;
use cell_storage::AsyncStorage;
use std::collections::{BTreeMap, BTreeSet};

async fn member<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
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
        let node: IndexNode =
            read_mixed(storage, pending, reference, project, Role::IndexNode, b).await?;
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

async fn read_source_folders<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    reference: Option<&ObjectRef>,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<(
    crate::history::reference_folders::DecodedFolderState,
    ObjectRef,
)> {
    let reference = reference.ok_or_else(|| invalid("resource source missing explicit Folders"))?;
    let value: Folders = read_mixed(storage, pending, reference, project, Role::Folders, b).await?;
    let decoded = crate::history::reference_folders::validate_state(&value, catalog, b)?;
    Ok((decoded, reference.clone()))
}

pub(crate) struct VerifiedPhysicalSource {
    pub publication: PublishedCommit,
    pub catalog: std::sync::Arc<db::ResourceCatalog>,
    pub saved: BTreeMap<db::AssetId, SavedOwner>,
}

pub(crate) struct VerifiedResourceSource {
    pub physical: Option<VerifiedPhysicalSource>,
    pub related: BTreeMap<ImageId, (ObjectRef, Image)>,
    pub owners: BTreeMap<db::AssetId, AuthorOwner>,
    pub saved: BTreeMap<db::AssetId, SavedOwner>,
    pub catalog: std::sync::Arc<db::ResourceCatalog>,
    pub selected_catalog: std::sync::Arc<db::ResourceCatalog>,
    pub folders: Folders,
    pub archive: ResourceArchive,
    pub selected_archive: ResourceArchive,
    pub settings: db::ProjectSettings,
}

async fn complete_tables<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    source: &ObjectRef,
    header: &StateRoot,
    author_proofs: &[IndexMembership],
    saved_proofs: &[IndexMembership],
    b: &mut Budget,
) -> Result<VerifiedResourceSource> {
    codec::expected_reference(project, Role::StateRoot, header, source, b)?;
    require(
        author_proofs.len() <= 2
            && saved_proofs.len() <= 2
            && author_proofs.len() as u64 == header.author.count
            && saved_proofs.len() as u64 == header.saved.count
            && author_proofs.windows(2).all(|w| w[0].key < w[1].key)
            && saved_proofs.windows(2).all(|w| w[0].key < w[1].key),
        "complete sparse owner tables",
    )?;
    // 当前每层最多两owner，正式Index只会是empty或单leaf；实际读leaf全集证明Absent。
    for (root, proofs) in [
        (&header.author, author_proofs),
        (&header.saved, saved_proofs),
    ] {
        require(
            root.tree.is_some() == (root.count > 0),
            "complete owner table canonical empty shape",
        )?;
        if let Some(reference) = &root.tree {
            let node: IndexNode =
                read_mixed(storage, pending, reference, project, Role::IndexNode, b).await?;
            let IndexNode::Leaf { entries } = node else {
                return Err(invalid(
                    "small complete owner index requires canonical leaf",
                ));
            };
            require(
                entries.len() == proofs.len()
                    && entries.len() as u64 == root.count
                    && entries
                        .iter()
                        .zip(proofs)
                        .all(|((key, value), proof)| *key == proof.key && *value == proof.value),
                "complete source actual index inventory",
            )?;
        } else {
            require(
                root.count == 0 && proofs.is_empty(),
                "empty complete owner index",
            )?;
        }
    }
    let catalog: db::ResourceCatalog =
        read_mixed(storage, pending, &header.catalog, project, Role::Catalog, b).await?;
    let selected_catalog: db::ResourceCatalog = read_mixed(
        storage,
        pending,
        &header.selected_resource_catalog,
        project,
        Role::Catalog,
        b,
    )
    .await?;
    for value in [&catalog, &selected_catalog] {
        db::validate_catalog(value).map_err(io)?;
        require(
            value.project_id == project
                && value.assets.len() <= 2
                && value
                    .assets
                    .len()
                    .checked_add(value.retired_assets.len())
                    .is_some_and(|n| n <= 2048)
                && value.dependencies.is_empty(),
            "sparse source registered owner profile",
        )?;
    }
    require(
        catalog.assets.len() == author_proofs.len()
            && selected_catalog.assets.len() == saved_proofs.len(),
        "sparse source complete inventory",
    )?;
    for (id, record) in &selected_catalog.assets {
        let known = catalog
            .assets
            .get(id)
            .or_else(|| catalog.retired_assets.get(id))
            .ok_or_else(|| invalid("selected source unknown owner"))?;
        require(
            record.id == *id
                && known.id == *id
                && record.kind == known.kind
                && record.created_at == known.created_at,
            "selected source static known identity",
        )?;
    }
    let settings: db::ProjectSettings = read_mixed(
        storage,
        pending,
        &header.settings,
        project,
        Role::Settings,
        b,
    )
    .await?;
    settings.validate().map_err(io)?;
    require(
        settings.name == catalog.project_name
            && catalog.project_metadata.as_ref() == Some(&settings.metadata()),
        "frozen source complete Settings metadata",
    )?;
    require(
        settings
            .main
            .is_none_or(|id| catalog.assets.contains_key(&id)),
        "source Author Settings main inventory",
    )?;
    let selected_settings_ref = header
        .selected_settings
        .as_ref()
        .unwrap_or(&header.settings);
    let selected_settings: db::ProjectSettings = read_mixed(
        storage,
        pending,
        selected_settings_ref,
        project,
        Role::Settings,
        b,
    )
    .await?;
    selected_settings.validate().map_err(io)?;
    require(
        selected_settings
            .main
            .is_none_or(|id| selected_catalog.assets.contains_key(&id)),
        "source Selected Settings main inventory",
    )?;
    let (directories, _) = read_source_folders(
        storage,
        pending,
        project,
        header.folders.as_ref(),
        &catalog,
        b,
    )
    .await?;
    read_source_folders(
        storage,
        pending,
        project,
        header.selected_folders.as_ref(),
        &selected_catalog,
        b,
    )
    .await?;
    let archive = super::resource_archive::read_mixed_metadata(
        storage,
        pending,
        project,
        &header.archive,
        &catalog,
        b,
    )
    .await?;
    let selected_layer = crate::history::reference_resources::project_resource_metadata(
        &catalog,
        &selected_catalog,
        b,
    )?;
    let selected_archive = super::resource_archive::read_mixed_metadata(
        storage,
        pending,
        project,
        &header.selected_archive,
        selected_layer.as_ref(),
        b,
    )
    .await?;
    let folders = Folders {
        paths: directories.folders.into_iter().collect(),
    };
    let mut owners = BTreeMap::new();
    let mut saved = BTreeMap::new();
    for proof in author_proofs {
        member(
            storage,
            pending,
            project,
            &header.author,
            proof,
            Role::AuthorOwner,
            b,
        )
        .await?;
        let owner: AuthorOwner = read_mixed(
            storage,
            pending,
            &proof.value,
            project,
            Role::AuthorOwner,
            b,
        )
        .await?;
        require(
            proof.key == owner.owner.to_string()
                && catalog.assets.contains_key(&owner.owner)
                && owners.insert(owner.owner, owner).is_none(),
            "complete source author identity",
        )?;
    }
    for proof in saved_proofs {
        member(
            storage,
            pending,
            project,
            &header.saved,
            proof,
            Role::SavedOwner,
            b,
        )
        .await?;
        let owner: SavedOwner =
            read_mixed(storage, pending, &proof.value, project, Role::SavedOwner, b).await?;
        let revision = catalog
            .revisions
            .get(&owner.revision)
            .ok_or_else(|| invalid("sparse Saved exact revision missing"))?;
        saved_content_reference(project, &owner, revision, b)?;
        require(
            proof.key == owner.owner.to_string()
                && selected_catalog.assets.contains_key(&owner.owner)
                && saved.insert(owner.owner, owner).is_none(),
            "complete source sparse Saved identity",
        )?;
    }
    crate::history::reference_settings::reserve_catalog_copy(&catalog, 1, b)?;
    crate::history::reference_settings::reserve_catalog_copy(&selected_catalog, 1, b)?;
    Ok(VerifiedResourceSource {
        physical: None,
        related: BTreeMap::new(),
        owners,
        saved,
        catalog: std::sync::Arc::new(catalog),
        selected_catalog: std::sync::Arc::new(selected_catalog),
        folders,
        archive,
        selected_archive,
        settings,
    })
}

/// Topology只核完整metadata集合和Absent；相关正文与FULL Archive由owning resolver核证。
pub(crate) async fn verify_related_metadata<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    header: &StateRoot,
    catalog: &db::ResourceCatalog,
    proofs: &[IndexMembership],
    b: &mut Budget,
) -> Result<BTreeMap<ImageId, (ObjectRef, Image)>> {
    require(
        proofs.len() <= 4 && proofs.windows(2).all(|w| w[0].key < w[1].key),
        "resource related membership finite unique set",
    )?;
    let mut result = BTreeMap::new();
    for proof in proofs {
        member(
            storage,
            pending,
            project,
            &header.images,
            proof,
            Role::Image,
            b,
        )
        .await?;
        let image: Image =
            read_mixed(storage, pending, &proof.value, project, Role::Image, b).await?;
        require(
            proof.key == image.id.to_string()
                && (catalog.assets.contains_key(&image.owner)
                    || catalog.retired_assets.contains_key(&image.owner)),
            "resource related original known image identity",
        )?;
        require(
            result
                .insert(image.id, (proof.value.clone(), image))
                .is_none(),
            "resource related duplicate logical image",
        )?;
    }
    Ok(result)
}

pub(crate) async fn verify_resource_source<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    witness: &FrozenResourceSource,
    b: &mut Budget,
) -> Result<VerifiedResourceSource> {
    let actual: StateRoot = read_mixed(
        storage,
        pending,
        &witness.source,
        project,
        Role::StateRoot,
        b,
    )
    .await?;
    require(
        codec::encode(&actual, CONTROL_BYTES, b)?
            == codec::encode(&witness.header, CONTROL_BYTES, b)?,
        "resource source actual StateRoot bytes/inline header",
    )?;
    let mut tables = complete_tables(
        storage,
        pending,
        project,
        &witness.source,
        &witness.header,
        &witness.author,
        &witness.saved,
        b,
    )
    .await?;
    tables.related = verify_related_metadata(
        storage,
        pending,
        project,
        &witness.header,
        tables.catalog.as_ref(),
        &witness.related_images,
        b,
    )
    .await?;
    Ok(tables)
}

pub(crate) async fn complete_save_source<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    witness: &FrozenSaveWitness,
    b: &mut Budget,
) -> Result<VerifiedResourceSource> {
    let pending = &ObjectBatch::default();
    let mut source = complete_tables(
        storage,
        pending,
        project,
        &witness.source,
        &witness.header,
        &witness.author,
        &witness.saved,
        b,
    )
    .await?;
    require(
        witness.images.len() <= 4,
        "complete save image witness bound",
    )?;
    let mut expected = BTreeMap::new();
    for (owner, image, revision) in source
        .owners
        .values()
        .map(|v| (v.owner, v.image, v.revision))
        .chain(
            source
                .saved
                .values()
                .map(|v| (v.owner, v.image, v.author_revision)),
        )
    {
        if let Some(old) = expected.insert(image.to_string(), (owner, revision)) {
            require(old == (owner, revision), "save image identity reused")?;
        }
    }
    require(
        expected.len() == witness.images.len(),
        "complete save exact image memberships",
    )?;
    for proof in &witness.images {
        member(
            storage,
            pending,
            project,
            &witness.header.images,
            proof,
            Role::Image,
            b,
        )
        .await?;
        let image: Image =
            read_mixed(storage, pending, &proof.value, project, Role::Image, b).await?;
        require(
            proof.key == image.id.to_string()
                && expected.remove(&proof.key) == Some((image.owner, image.author_revision)),
            "complete save image identity",
        )?;
    }
    require(expected.is_empty(), "complete save images covered")?;
    let history: HistoryRoot = codec::read(
        storage,
        &witness.header.history,
        project,
        Role::HistoryRoot,
        b,
    )
    .await?;
    require(
        history.publication_context == witness.physical.publication,
        "Save physical witness original History context",
    )?;
    let publication: PublishedCommit = codec::read(
        storage,
        &witness.physical.publication,
        project,
        Role::PublishedCommit,
        b,
    )
    .await?;
    require(
        publication.catalog == witness.physical.catalog
            && publication.owners.count <= 2
            && witness.physical.owners.len() as u64 == publication.owners.count
            && witness
                .physical
                .owners
                .windows(2)
                .all(|w| w[0].key < w[1].key),
        "Save complete physical witness shape",
    )?;
    let catalog: db::ResourceCatalog = codec::read(
        storage,
        &witness.physical.catalog,
        project,
        Role::Catalog,
        b,
    )
    .await?;
    db::validate_catalog(&catalog).map_err(io)?;
    require(
        catalog.project_id == project && catalog.assets.len() == witness.physical.owners.len(),
        "Save physical witness complete inventory",
    )?;
    if let Some(root) = &publication.owners.tree {
        let node: IndexNode = codec::read(storage, root, project, Role::IndexNode, b).await?;
        let IndexNode::Leaf { entries } = node else {
            return Err(invalid(
                "small physical witness requires actual complete leaf",
            ));
        };
        require(
            entries.len() == witness.physical.owners.len()
                && entries
                    .iter()
                    .zip(&witness.physical.owners)
                    .all(|((key, value), proof)| *key == proof.key && *value == proof.value),
            "Save physical witness actual complete set",
        )?;
    } else {
        require(
            witness.physical.owners.is_empty() && publication.owners.count == 0,
            "Save physical witness empty set",
        )?;
    }
    require(
        publication.owners.tree.is_some() == (publication.owners.count > 0),
        "physical witness canonical empty shape",
    )?;
    let mut saved = BTreeMap::new();
    for proof in &witness.physical.owners {
        member(
            storage,
            &ObjectBatch::default(),
            project,
            &publication.owners,
            proof,
            Role::SavedOwner,
            b,
        )
        .await?;
        let slot: SavedOwner =
            codec::read(storage, &proof.value, project, Role::SavedOwner, b).await?;
        require(
            proof.key == slot.owner.to_string()
                && catalog.assets.contains_key(&slot.owner)
                && source
                    .catalog
                    .assets
                    .get(&slot.owner)
                    .or_else(|| source.catalog.retired_assets.get(&slot.owner))
                    .is_some_and(|known| {
                        known.kind == catalog.assets[&slot.owner].kind
                            && known.created_at == catalog.assets[&slot.owner].created_at
                    }),
            "Save physical witness known owner",
        )?;
        let record = source
            .catalog
            .revisions
            .get(&slot.revision)
            .ok_or_else(|| invalid("Save physical witness immutable revision missing"))?;
        let asset = &catalog.assets[&slot.owner];
        require(
            asset.current_revision == Some(slot.revision)
                && asset.updated_at >= slot.updated_at
                && catalog.revisions.get(&slot.revision) == Some(record),
            "physical witness exact Catalog pin/revision/library",
        )?;
        saved_content_reference(project, &slot, record, b)?;
        require(
            record.created_at == slot.updated_at,
            "Save physical slot immutable time",
        )?;
        require(
            saved.insert(slot.owner, slot).is_none(),
            "Save duplicate physical owner",
        )?;
    }
    crate::history::reference_settings::reserve_catalog_copy(&catalog, 1, b)?;
    source.physical = Some(VerifiedPhysicalSource {
        publication,
        catalog: std::sync::Arc::new(catalog),
        saved,
    });
    Ok(source)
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
    let source = complete_save_source(storage, project, witness, b).await?;
    let (_, folders) = super::load::read_folders(
        storage,
        project,
        witness.header.folders.as_ref(),
        source.catalog.as_ref(),
        b,
    )
    .await?;
    let (_, selected_folders) = super::load::read_folders(
        storage,
        project,
        witness.header.selected_folders.as_ref(),
        source.selected_catalog.as_ref(),
        b,
    )
    .await?;
    Ok((source.owners, source.saved, folders, selected_folders))
}

/// Full 原原因的物理发布基线，只读两个已存在 metadata 对象；不递归历史或 parent。
pub(crate) async fn verify_full_source_publication<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    source: &FrozenResourceSource,
    expected: crate::ProjectRevision,
    b: &mut Budget,
) -> Result<ObjectBatch> {
    let history: HistoryRoot = read_mixed(
        storage,
        pending,
        &source.header.history,
        project,
        Role::HistoryRoot,
        b,
    )
    .await?;
    let publication: PublishedCommit = read_mixed(
        storage,
        pending,
        &history.publication_context,
        project,
        Role::PublishedCommit,
        b,
    )
    .await?;
    require(
        publication.publication_generation > 0
            && publication.publication_generation == expected.value(),
        "Full original source publication revision",
    )?;
    let mut verified = ObjectBatch::default();
    verified.ledger_full_source_publication(&source.header.history, &history.publication_context);
    Ok(verified)
}
