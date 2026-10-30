//! 同一Cold Images/state内的纯Catalog解析复用。每次命中仍真实读/hash完整Ref；
//! 缓存不代替Settings、owner inventory、来源、权限或领域验证，不跨state/pub。
use super::super::*;
use cell_storage::AsyncStorage;
use std::{mem::size_of, ops::Deref, sync::Arc};

#[derive(Default)]
pub(in super::super) struct ColdCatalogs {
    project: Option<db::ProjectId>,
    entries: Vec<(ObjectRef, Arc<db::ResourceCatalog>, ValidationFee)>,
}
/// db::validate_catalog成功/失败路径仍实际执行，不能借稍后的clone/project费。
/// 只含固定数值；首次度量先支付原JSON×16 work，不分配估计对象。
#[derive(Clone, Copy)]
pub(in super::super) struct ValidationFee {
    work: u64,
    native: u64,
}
impl ValidationFee {
    fn measure(c: &db::ResourceCatalog, wire: u64, b: &mut Budget) -> Result<Self> {
        use super::super::native_allocation::Native;
        let overflow = || budget("Cold Catalog validation allocation/work upper");
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(overflow);
        let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(overflow);
        let width = |n: usize| u64::try_from(n).map_err(|_| overflow());
        // 与原decoded JSON×16同一work轴；先付费再遍历借用字段计算闭合数值。
        let original_work = mul(wire, 16)?;
        b.work(original_work)?;
        let search = |count: usize, key_bytes: u64| -> Result<u64> {
            // 锁定1.99的BTree每node最多11 keys；二进制位数保守覆盖树高。
            let levels = u64::from(usize::BITS - count.max(1).leading_zeros());
            mul(add(mul(levels, 11)?, 1)?, key_bytes)
        };
        let mut n = Native(0);
        let mut work = 0u64;
        if let Some(m) = &c.project_metadata {
            n.text(&c.project_name).ok_or_else(overflow)?;
            work = add(work, mul(width(c.project_name.len())?, 4)?)?;
            // 构造ProjectSettings一次；其validate()->metadata()再clone一次。
            for (value, passes) in [
                (&m.author, 4),
                (&m.description, 4),
                (&m.version, 4),
                (&m.icon, 10),
            ] {
                n.text(value)
                    .and_then(|_| n.text(value))
                    .ok_or_else(overflow)?;
                work = add(work, mul(width(value.len())?, passes)?)?;
            }
        }
        let active_lookup = search(c.assets.len(), size_of::<db::AssetId>() as u64)?;
        let retired_lookup = search(c.retired_assets.len(), size_of::<db::AssetId>() as u64)?;
        let revision_lookup = search(c.revisions.len(), size_of::<db::AssetRevisionId>() as u64)?;
        let max_path = c
            .assets
            .values()
            .chain(c.retired_assets.values())
            .map(|a| a.path.as_str().len())
            .max()
            .unwrap_or(0);
        let path_lookup = search(c.assets.len(), add(width(max_path)?, 1)?)?;
        n.tree::<db::AssetPath, ()>(c.assets.len())
            .ok_or_else(overflow)?;
        for (id, asset) in c.assets.iter().chain(&c.retired_assets) {
            n.text(asset.path.as_str()).ok_or_else(overflow)?; // AssetPath::new(&str)
            work = add(work, add(mul(width(asset.path.as_str().len())?, 4)?, 2)?)?;
            work = add(work, add(mul(active_lookup, 2)?, retired_lookup)?)?;
            work = add(work, size_of::<db::AssetId>() as u64)?;
            if c.assets.contains_key(id) {
                n.text(asset.path.as_str()).ok_or_else(overflow)?; // paths.insert clone
                work = add(work, path_lookup)?;
            }
            if asset.current_revision.is_some() {
                work = add(work, revision_lookup)?;
            }
        }
        for revision in c.revisions.values() {
            n.tree::<&String, ()>(revision.blobs.len())
                .ok_or_else(overflow)?;
            let max_role = revision
                .blobs
                .iter()
                .map(|blob| blob.role.len())
                .max()
                .unwrap_or(0);
            let roles = search(revision.blobs.len(), add(width(max_role)?, 1)?)?;
            work = add(work, mul(width(revision.blobs.len())?, add(roles, 1)?)?)?;
            work = add(work, add(active_lookup, retired_lookup)?)?;
            work = add(work, size_of::<db::AssetRevisionId>() as u64)?;
            if revision.parent.is_some() {
                work = add(work, revision_lookup)?;
            }
        }
        // Global complete只增不删。锁定1.99 set::Extend逐insert，不bulk重建。
        // complete全部增长节点 + 所有visiting临时树的累计单leaf上界，一起计入；
        // 每个新revision最多进入某个visiting一次，不能只收单次峰值。
        n.tree::<db::AssetRevisionId, ()>(c.revisions.len())
            .ok_or_else(overflow)?;
        let mut leaf = Native(0);
        leaf.tree::<db::AssetRevisionId, ()>(1)
            .ok_or_else(overflow)?;
        let revisions = width(c.revisions.len())?;
        n.add(mul(leaf.0, revisions)?).ok_or_else(overflow)?;
        let ancestor_search = search(c.revisions.len(), size_of::<db::AssetRevisionId>() as u64)?;
        // complete contains≤2N、extend insert≤N；visiting insert≤N+1（含失败重复），
        // revisions[current]读取≤N。所有比较在执行validator之前付work。
        work = add(work, mul(add(mul(revisions, 4)?, 1)?, ancestor_search)?)?;
        work = add(work, mul(revisions, revision_lookup)?)?;
        for checkpoint in c.checkpoints.values() {
            work = add(work, size_of::<db::ProjectCheckpointId>() as u64)?;
            work = add(
                work,
                mul(width(checkpoint.revisions.len())?, revision_lookup)?,
            )?;
        }
        type EdgeKey<'a> = (
            db::AssetId,
            db::AssetId,
            Option<db::AssetRevisionId>,
            &'a String,
        );
        n.tree::<EdgeKey<'_>, ()>(c.dependencies.len())
            .ok_or_else(overflow)?;
        let max_role = c
            .dependencies
            .iter()
            .map(|e| e.role.len())
            .max()
            .unwrap_or(0);
        let edge_search = search(
            c.dependencies.len(),
            add(size_of::<EdgeKey<'_>>() as u64, width(max_role)?)?,
        )?;
        for edge in &c.dependencies {
            work = add(work, add(mul(active_lookup, 2)?, edge_search)?)?;
            if edge.pinned_revision.is_some() {
                work = add(work, revision_lookup)?;
            }
        }
        // 单个失败最多格式化两份诊断String；每份含≤2个完整ID（各≤64B）、
        // 当前DB固定模板≤128B及最长path，String增长容量≤2×内容，再留32B头。
        let diagnostic = add(add(2 * 64, 128)?, width(max_path)?)?;
        n.add(add(mul(diagnostic, 4)?, 64)?).ok_or_else(overflow)?;
        // native字节同时覆盖实际String复制/节点初始化，比较work另计；旧16轴仍为下界。
        work = add(work, n.0)?.max(original_work);
        Ok(Self { work, native: n.0 })
    }
    fn reserve(self, b: &mut Budget) -> Result<()> {
        b.work(self.work)?;
        b.stage(self.native)?;
        b.resident(self.native)
    }
}

/// 本次鲜读Settings的临时metadata与检查费用，不能按旧Catalog的字符串长度猜测。
fn settings_fee(
    settings: &db::ProjectSettings,
    compare: Option<&db::ResourceCatalog>,
) -> Result<ValidationFee> {
    use super::super::native_allocation::Native;
    let overflow = || budget("Cold current Settings validation upper");
    let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(overflow);
    let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(overflow);
    let width = |n: usize| u64::try_from(n).map_err(|_| overflow());
    let values = [
        &settings.author,
        &settings.description,
        &settings.version,
        &settings.icon,
    ];
    let mut n = Native(size_of::<db::ProjectSettingsMetadata>() as u64);
    for value in values {
        n.text(value).ok_or_else(overflow)?;
    }
    let mut work = 0u64; // 比较/扫描另计；返回前加一次native字节覆盖复制与包装。
    if let Some(catalog) = compare {
        work = add(
            work,
            width(settings.name.len().max(catalog.project_name.len()))?,
        )?;
        if let Some(expected) = &catalog.project_metadata {
            for (actual, expected) in values.into_iter().zip([
                &expected.author,
                &expected.description,
                &expected.version,
                &expected.icon,
            ]) {
                work = add(work, width(actual.len().max(expected.len()))?)?;
            }
        }
        n.text("frozen source complete Settings metadata")
            .ok_or_else(overflow)?;
    } else {
        // trim的两端扫描+chars扫描；metadata自身chars及四个固定icon匹配。
        work = add(work, mul(width(settings.name.len())?, 3)?)?;
        for value in [&settings.author, &settings.description, &settings.version] {
            work = add(work, width(value.len())?)?;
        }
        work = add(work, mul(width(settings.icon.len())?, 4)?)?;
        // 当前ProjectSettings/Metadata失败只有固定诊断，双String格式化容量各≤2×128+32。
        n.add(2 * (2 * 128 + 32)).ok_or_else(overflow)?;
    }
    Ok(ValidationFee {
        work: add(work, n.0)?,
        native: n.0,
    })
}
pub(in super::super) fn validate_settings(
    settings: &db::ProjectSettings,
    b: &mut Budget,
) -> Result<()> {
    settings_fee(settings, None)?.reserve(b)?;
    settings.validate().map_err(io)
}
pub(in super::super) fn validate_settings_metadata(
    settings: &db::ProjectSettings,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<()> {
    settings_fee(settings, Some(catalog))?.reserve(b)?;
    require(
        settings.name == catalog.project_name
            && catalog.project_metadata.as_ref() == Some(&settings.metadata()),
        "frozen source complete Settings metadata",
    )
}

/// None保持原strict解码与完整native费用；Shared的首次解码已在cache入口付原费用。
pub(in super::super) enum CatalogRead {
    Original(db::ResourceCatalog),
    Shared(Arc<db::ResourceCatalog>, ValidationFee),
}
impl Deref for CatalogRead {
    type Target = db::ResourceCatalog;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Original(v) => v,
            Self::Shared(v, _) => v.as_ref(),
        }
    }
}
impl CatalogRead {
    pub(in super::super) fn validate(&self, b: &mut Budget) -> Result<()> {
        if let Self::Shared(_, fee) = self {
            fee.reserve(b)?;
        }
        db::validate_catalog(self).map_err(io)
    }
    pub(in super::super) fn into_arc(self, b: &mut Budget) -> Result<Arc<db::ResourceCatalog>> {
        match self {
            Self::Original(value) => {
                crate::history::reference_settings::reserve_decoded_catalog_native(&value, b)?;
                Ok(Arc::new(value))
            }
            Self::Shared(value, _) => Ok(value),
        }
    }
}
pub(in super::super) async fn read<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    reference: &ObjectRef,
    cache: Option<&mut ColdCatalogs>,
    b: &mut Budget,
) -> Result<CatalogRead> {
    let Some(cache) = cache else {
        return read_mixed(storage, pending, reference, project, Role::Catalog, b)
            .await
            .map(CatalogRead::Original);
    };
    reference.check(project, Role::Catalog)?;
    require(
        cache.project.is_none_or(|bound| bound == project),
        "Cold Catalog cache project scope changed",
    )?;
    let scan = cache
        .entries
        .len()
        .checked_mul(size_of::<ObjectRef>())
        .ok_or_else(|| budget("Cold Catalog cache scan"))?;
    b.work(u64::try_from(scan).map_err(|_| budget("Cold Catalog scan width"))?)?;
    let found = cache
        .entries
        .iter()
        .find(|(old, _, _)| old.digest == reference.digest);
    if let Some((old, catalog, fee)) = found {
        require(old == reference, "Cold Catalog cache complete Ref identity")?;
        // pending只是本次实际输入的只读视图；缓存从不补缺少/损坏的CAS对象。
        let view = super::super::resource_archive::PendingObjects { storage, pending };
        // 原codec decode对鲜读输入Vec的resident费用仍保留；只省重复解析对象。
        b.resident(reference.length)?;
        codec::read_raw(&view, reference, project, Role::Catalog, b).await?;
        let metadata = (size_of::<Arc<db::ResourceCatalog>>() + 32) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        return Ok(CatalogRead::Shared(catalog.clone(), *fee));
    }
    let catalog: db::ResourceCatalog =
        read_mixed(storage, pending, reference, project, Role::Catalog, b).await?;
    require(
        catalog.project_id == project,
        "Cold Catalog parsed project identity",
    )?;
    // 原strict decode与原decoded native费用不减；校验自身的临时分配另行闭合。
    crate::history::reference_settings::reserve_decoded_catalog_native(&catalog, b)?;
    let fee = ValidationFee::measure(&catalog, reference.length, b)?;
    fee.reserve(b)?;
    db::validate_catalog(&catalog).map_err(io)?;
    require(
        cache.entries.len() < 2 * HISTORY_COUNT as usize,
        "Cold Catalog cache original history source count",
    )?;
    super::super::history_ledger::reserve_reuse_vec_push(&mut cache.entries, b)?;
    let metadata = (size_of::<Arc<db::ResourceCatalog>>() * 2 + 64) as u64;
    b.work(metadata)?;
    b.stage(metadata)?;
    b.resident(metadata)?;
    let catalog = Arc::new(catalog);
    cache.project = Some(project);
    cache
        .entries
        .push((reference.clone(), catalog.clone(), fee));
    Ok(CatalogRead::Shared(catalog, fee))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "cold_catalog_tests.rs"]
mod tests;
