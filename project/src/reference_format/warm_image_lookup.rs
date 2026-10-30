//! 同一暖准备作业的实际Images路径读取。Root只来自已完成prefix的鲜读StateRoot；
//! 不使用RAM值补货，不加载无关sibling，不提供整树/Cold闭包或作者权威。
use super::*;
use cell_storage::AsyncStorage;
use std::{fmt::Write, future::Future, mem::size_of, pin::Pin};

const MAX_DEPTH: usize = 32;
type LookupFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + 'a>>;

/// authorimage前缀和固定36字节UUID的临时key，也必须在format分配前付费。
pub(crate) fn image_key(id: ImageId, b: &mut Budget) -> Result<String> {
    let width = ImageId::PREFIX
        .len()
        .checked_add(1 + 36)
        .ok_or_else(|| budget("warm image key width"))?;
    let bytes = (width as u64)
        .checked_mul(2)
        .and_then(|n| n.checked_add(size_of::<String>() as u64 + 32))
        .ok_or_else(|| budget("warm image key allocation"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    let mut key = String::new();
    key.try_reserve_exact(width)
        .map_err(|_| budget("warm image key allocation failed"))?;
    write!(&mut key, "{id}").map_err(|_| invalid("warm image key formatting"))?;
    require(
        key.len() == width && key.capacity() <= 2 * width,
        "warm image key controlled capacity",
    )?;
    Ok(key)
}

pub(crate) struct WarmImageLookup {
    project: db::ProjectId,
    source: ObjectRef,
    root: IndexRoot,
}
impl WarmImageLookup {
    /// 只在原prefix完成且实际source/header已核对后建立；该对象本身不是信任凭据。
    pub(crate) fn new(
        project: db::ProjectId,
        source: &ObjectRef,
        root: &IndexRoot,
        b: &mut Budget,
    ) -> Result<Box<Self>> {
        source.check(project, Role::StateRoot)?;
        require(
            root.count <= super::index::MAX_COUNT && root.tree.is_some() == (root.count > 0),
            "warm Images root count/empty shape",
        )?;
        if let Some(reference) = &root.tree {
            reference.check(project, Role::IndexNode)?;
        }
        let bytes = (size_of::<Self>() + size_of::<Box<Self>>() + 32) as u64;
        b.work(bytes)?;
        b.stage(bytes)?;
        b.resident(bytes)?;
        Ok(Box::new(Self {
            project,
            source: source.clone(),
            root: root.clone(),
        }))
    }
    pub(crate) fn matches_source(
        &self,
        project: db::ProjectId,
        source: &ObjectRef,
        root: &IndexRoot,
    ) -> Result<()> {
        require(
            self.project == project
                && self.source == *source
                && self.root.tree == root.tree
                && self.root.count == root.count,
            "warm Images exact source/full Root identity changed",
        )
    }
    pub(crate) fn proof_bounded<'a, S: AsyncStorage + 'a>(
        &'a self,
        storage: &'a S,
        pending: &'a ObjectBatch,
        key: &'a str,
        b: &'a mut Budget,
    ) -> Result<LookupFuture<'a, IndexMembership>> {
        bounded(b, |b| {
            lookup_member(storage, pending, self.project, &self.root, key, b)
        })
    }
    pub(crate) fn lookup_bounded<'a, S: AsyncStorage + 'a>(
        &'a self,
        storage: &'a S,
        pending: &'a ObjectBatch,
        key: &'a str,
        b: &'a mut Budget,
    ) -> Result<LookupFuture<'a, ObjectRef>> {
        bounded(b, |b| async move {
            Ok(
                lookup_member(storage, pending, self.project, &self.root, key, b)
                    .await?
                    .value,
            )
        })
    }
}

/// 在构造暖专用Future之前付原作业的有限容器费用；Cold不带这段大分支状态。
fn bounded<'a, T: 'a, F: Future<Output = Result<T>> + 'a>(
    b: &'a mut Budget,
    create: impl FnOnce(&'a mut Budget) -> F,
) -> Result<LookupFuture<'a, T>> {
    let bytes = size_of::<F>()
        .checked_add(size_of::<LookupFuture<'a, T>>())
        .and_then(|n| n.checked_add(std::mem::align_of::<F>() + 32))
        .ok_or_else(|| budget("warm lookup Future container overflow"))?;
    require(
        bytes <= 32 * 1024,
        "warm lookup Future exceeds original 32KiB limit",
    )?;
    b.work(bytes as u64)?;
    b.stage(bytes as u64)?;
    b.resident(bytes as u64)?;
    Ok(Box::pin(create(b)))
}

async fn lookup_member<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    root: &IndexRoot,
    key: &str,
    b: &mut Budget,
) -> Result<IndexMembership> {
    require(
        !key.is_empty() && key.len() <= 256,
        "warm Images lookup key bound",
    )?;
    require(
        root.count > 0 && root.count <= super::index::MAX_COUNT,
        "warm Images nonempty root count",
    )?;
    let mut expected = root
        .tree
        .clone()
        .ok_or_else(|| invalid("warm Images lookup empty root"))?;
    // 第一遍只按实际读到的split找路径。两个有限Vec、返回key及第二遍member的
    // BTree seen均在分配前预收；没有payload缓存或RAM回退。
    let mut native = super::native_allocation::Native(0);
    native
        .vector::<ObjectRef>(2 * MAX_DEPTH)
        .and_then(|_| native.vector::<db::BlobId>(2 * MAX_DEPTH))
        .and_then(|_| native.text(key))
        .and_then(|_| native.add(size_of::<IndexMembership>() as u64))
        .ok_or_else(|| budget("warm Images path native allocation"))?;
    b.work(native.0)?;
    b.stage(native.0)?;
    b.resident(native.0)?;
    let mut path = Vec::new();
    let mut seen = Vec::new();
    path.try_reserve_exact(MAX_DEPTH)
        .map_err(|_| budget("warm Images path allocation failed"))?;
    seen.try_reserve_exact(MAX_DEPTH)
        .map_err(|_| budget("warm Images seen allocation failed"))?;
    require(
        path.capacity() <= 2 * MAX_DEPTH && seen.capacity() <= 2 * MAX_DEPTH,
        "warm Images path controlled capacity",
    )?;
    let value = loop {
        require(path.len() < MAX_DEPTH, "warm Images lookup depth")?;
        b.work(
            (seen.len() as u64)
                .checked_mul(size_of::<db::BlobId>() as u64)
                .ok_or_else(|| budget("warm Images cycle work"))?,
        )?;
        require(!seen.contains(&expected.digest), "warm Images lookup cycle")?;
        expected.check(project, Role::IndexNode)?;
        seen.push(expected.digest);
        path.push(expected.clone());
        let node: IndexNode =
            read_mixed(storage, pending, &expected, project, Role::IndexNode, b).await?;
        match node {
            IndexNode::Leaf { entries } => {
                b.work(
                    (entries.len() as u64)
                        .checked_mul((key.len() + 256) as u64)
                        .ok_or_else(|| budget("warm Images leaf lookup work"))?,
                )?;
                let value = entries
                    .iter()
                    .find(|(candidate, _)| candidate == key)
                    .map(|(_, value)| value.clone())
                    .ok_or_else(|| invalid("warm Images lookup key missing"))?;
                value.check(project, Role::Image)?;
                break value;
            }
            IndexNode::Branch {
                left,
                right,
                split_key,
                ..
            } => {
                b.work((key.len() + split_key.len()) as u64)?;
                expected = if key < split_key.as_str() {
                    left
                } else {
                    right
                };
            }
        }
    };
    let proof = IndexMembership {
        key: key.to_owned(),
        value,
        path,
    };
    let mut seen_native = super::native_allocation::Native(0);
    seen_native
        .tree::<db::BlobId, ()>(proof.path.len())
        .ok_or_else(|| budget("warm Images member seen allocation"))?;
    b.work(seen_native.0)?;
    b.stage(seen_native.0)?;
    b.resident(seen_native.0)?;
    // 原member第二遍真实读/hash完整路径，统一root/range/count/leaf/key/value规则。
    super::save_witness::member(storage, pending, project, root, &proof, Role::Image, b).await?;
    Ok(proof)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "warm_image_lookup_tests.rs"]
mod tests;
