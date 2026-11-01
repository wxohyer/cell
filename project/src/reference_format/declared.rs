//! 声明库存只证明每个对象自己的完整typed字节，不提供传递语义信用。
//! 真实消费者已验证的对象不重复解码；返回库存仍保留完整D供逻辑union计费。
use super::*;
use cell_storage::AsyncStorage;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct ByteVerifiedCache {
    project: Option<db::ProjectId>,
    refs: BTreeMap<(Role, db::BlobId), ObjectRef>,
}

pub(crate) struct VerifiedDeclared {
    refs: Vec<ObjectRef>,
}
impl VerifiedDeclared {
    pub(crate) fn refs(&self) -> &[ObjectRef] {
        &self.refs
    }
}

impl ByteVerifiedCache {
    fn contains_exact(&self, reference: &ObjectRef, b: &mut Budget) -> Result<bool> {
        b.work(
            ((self.refs.len().max(1).ilog2() + 1) as u64)
                .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
                .ok_or_else(|| budget("declared byte cache lookup work"))?,
        )?;
        let Some(found) = self.refs.get(&(reference.role, reference.digest)) else {
            return Ok(false);
        };
        require(
            found == reference,
            "declared byte cache full identity conflict",
        )?;
        Ok(true)
    }

    fn insert(&mut self, reference: &ObjectRef, b: &mut Budget) -> Result<()> {
        // 与现有typed union相同的有限条目规模；cache只存在于本次cold open。
        require(self.refs.len() < 262_144, "declared byte cache count")?;
        let metadata = (12 * std::mem::size_of::<((Role, db::BlobId), ObjectRef)>() + 128) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        self.refs
            .insert((reference.role, reference.digest), reference.clone());
        Ok(())
    }
}

async fn typed<S: AsyncStorage, T: serde::de::DeserializeOwned + serde::Serialize>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    b: &mut Budget,
) -> Result<()> {
    let _: T = codec::read(storage, reference, project, reference.role, b).await?;
    Ok(())
}

async fn verify_payload<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    b: &mut Budget,
) -> Result<()> {
    // 在读bytes之前取得临时buffer额度。typed decoder还会为其DTO另收费。
    b.resident(reference.length)?;
    match reference.role {
        Role::RawBody => {
            let _ = codec::read_raw(storage, reference, project, Role::RawBody, b).await?;
            Ok(())
        }
        Role::Catalog => typed::<S, db::ResourceCatalog>(storage, project, reference, b).await,
        Role::Folders => typed::<S, Folders>(storage, project, reference, b).await,
        Role::ResourceArchive => typed::<S, ResourceArchive>(storage, project, reference, b).await,
        Role::Settings => typed::<S, db::ProjectSettings>(storage, project, reference, b).await,
        Role::PublishedCommit => typed::<S, PublishedCommit>(storage, project, reference, b).await,
        Role::Image => typed::<S, Image>(storage, project, reference, b).await,
        Role::IndexNode => typed::<S, IndexNode>(storage, project, reference, b).await,
        Role::AuthorOwner => typed::<S, AuthorOwner>(storage, project, reference, b).await,
        Role::SavedOwner => typed::<S, SavedOwner>(storage, project, reference, b).await,
        Role::HistoryEntry => typed::<S, Entry>(storage, project, reference, b).await,
        Role::Effect => typed::<S, Effect>(storage, project, reference, b).await,
        // Delta的正式跨领域DTO本来就是Value；具体领域语义只由真实消费者证明。
        // 不能把此唯一opaque payload分支推广为其它role的Envelope<Value>兜底。
        Role::Delta => typed::<S, serde_json::Value>(storage, project, reference, b).await,
        Role::Diff => typed::<S, Vec<crate::ProjectChange>>(storage, project, reference, b).await,
        Role::Request => typed::<S, RequestData>(storage, project, reference, b).await,
        Role::ImportProof => {
            typed::<S, crate::history::reference_import_proof::ImportProof>(
                storage, project, reference, b,
            )
            .await
        }
        Role::HistoryNode => typed::<S, HistoryNode>(storage, project, reference, b).await,
        Role::HistoryRoot => typed::<S, HistoryRoot>(storage, project, reference, b).await,
        Role::TerminalResult => typed::<S, TerminalResult>(storage, project, reference, b).await,
        Role::StateRoot => typed::<S, StateRoot>(storage, project, reference, b).await,
        Role::WalFrame => typed::<S, WalFrame>(storage, project, reference, b).await,
        Role::Checkpoint => typed::<S, Checkpoint>(storage, project, reference, b).await,
        Role::PublicationPlan => typed::<S, PublicationPlan>(storage, project, reference, b).await,
    }
}

pub(crate) async fn verify_declared<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    declared: &[ObjectRef],
    already_verified: &super::closure::VerifiedRefs,
    cache: &mut ByteVerifiedCache,
    b: &mut Budget,
) -> Result<VerifiedDeclared> {
    // 单帧wire受1MiB约束，完整ObjectRef的canonical JSON至少128字节。
    // 普通帧原512门仍由调用方执行，Save不能机械套用普通帧容量。
    require(
        declared.len() as u64 <= CONTROL_BYTES / 128,
        "declared inventory structural bound",
    )?;
    require(
        cache.project.is_none_or(|bound| bound == project),
        "declared byte cache project",
    )?;
    require(
        already_verified.project() == project,
        "declared verified source project",
    )?;
    let count = declared.len() as u64;
    b.work(
        count
            .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
            .ok_or_else(|| budget("declared identity work"))?,
    )?;
    for reference in declared {
        reference.check(project, reference.role)?;
    }
    // 只借用D，不复制每个key到BTree节点。reserve_exact使用固定Rust1.99
    // Global Vec容量策略，无push几何扩容；slots/header及分配slack先收费。
    let header = std::mem::size_of::<Vec<&ObjectRef>>() as u64;
    let slack = if declared.is_empty() {
        0
    } else {
        (4 * std::mem::size_of::<usize>()) as u64
    };
    let pointer_bytes = count
        .checked_mul(std::mem::size_of::<&ObjectRef>() as u64)
        .and_then(|n| n.checked_add(header))
        .and_then(|n| n.checked_add(slack))
        .ok_or_else(|| budget("declared pointer inventory metadata"))?;
    b.work(pointer_bytes)?;
    b.stage(pointer_bytes)?;
    b.resident(pointer_bytes)?;
    // 封闭定长key的比较/交换，按完整两侧key保守收费；不借节点分配费用
    // 隐去sort work。该in-place sort不分配另一份merge缓冲。
    let levels = u64::from(usize::BITS - declared.len().leading_zeros());
    let sort_work = count
        .checked_mul(
            levels
                .checked_add(4)
                .ok_or_else(|| budget("declared sort levels"))?,
        )
        .and_then(|n| n.checked_mul(8 * std::mem::size_of::<(Role, db::BlobId)>() as u64))
        .ok_or_else(|| budget("declared inventory sort work"))?;
    b.work(sort_work)?;
    let mut ordered = Vec::<&ObjectRef>::new();
    ordered
        .try_reserve_exact(declared.len())
        .map_err(|_| budget("declared pointer inventory allocation"))?;
    ordered.extend(declared.iter());
    ordered.sort_unstable_by(|a, c| a.role.cmp(&c.role).then_with(|| a.digest.cmp(&c.digest)));
    for pair in ordered.windows(2) {
        require(
            pair[0].role != pair[1].role || pair[0].digest != pair[1].digest,
            "duplicate declared typed reference in one frame",
        )?;
    }
    // 帧内重复必须在任何额外CAS读取前拒绝。临时Vec释放不退款已发生费用。
    drop(ordered);
    cache.project = Some(project);
    for reference in declared {
        // C的observed集合只由真实typed/semantic读取构造。D自身永远不能向它加信用。
        if already_verified.contains_exact(reference, b)? || cache.contains_exact(reference, b)? {
            continue;
        }
        verify_payload(storage, project, reference, b).await?;
        cache.insert(reference, b)?;
    }
    // 保原wire顺序及全部D；只复制一次最终ObjectRef Vec，不把排序视图
    // 或cache命中当作删减声明/减免logical union的理由。
    let output_bytes = count
        .checked_mul(std::mem::size_of::<ObjectRef>() as u64)
        .and_then(|n| n.checked_add(std::mem::size_of::<Vec<ObjectRef>>() as u64))
        .and_then(|n| n.checked_add(slack))
        .ok_or_else(|| budget("declared output inventory metadata"))?;
    b.work(output_bytes)?;
    b.stage(output_bytes)?;
    b.resident(output_bytes)?;
    let mut refs = Vec::new();
    refs.try_reserve_exact(declared.len())
        .map_err(|_| budget("declared output inventory allocation"))?;
    refs.extend_from_slice(declared);
    Ok(VerifiedDeclared { refs })
}
