//! Derived quota lookup only; no wire identity or author authority. A batch
//! visits each changed radix path once. Unchanged subtrees retain their Arc.
use super::*;
use std::{cmp::Ordering, sync::Arc};
const LEAF: usize = 16;
const MAX_BATCH: usize = 1024;
const MAX_COUNT: u64 = 262_144;
const ROUTE_BYTES: usize = 33; // exact SHA bytes, then closed Role discriminator
#[derive(Clone, Default)]
pub(crate) struct QuotaSet {
    project: Option<db::ProjectId>,
    root: Option<Arc<Node>>,
}
struct Node {
    count: u64,
    bytes: u128,
    body: Body,
}
enum Body {
    Leaf(Vec<ObjectRef>),
    Branch(Vec<(u8, Arc<Node>)>),
}
fn cmp(a: &ObjectRef, b: &ObjectRef) -> Ordering {
    a.digest
        .cmp(&b.digest)
        .then_with(|| (a.role as u8).cmp(&(b.role as u8)))
}
fn route(value: &ObjectRef, depth: usize) -> Result<u8> {
    match depth {
        0..32 => Ok(value.digest.as_bytes()[depth]),
        32 => u8::try_from(value.role as usize).map_err(|_| invalid("quota closed role width")),
        _ => Err(invalid("quota exact identity collision")),
    }
}
fn reserve<T>(count: usize, b: &mut Budget) -> Result<()> {
    b.stage(
        (count as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .ok_or_else(|| budget("quota staging overflow"))?,
    )
}
fn totals(values: &[ObjectRef]) -> Result<(u64, u128)> {
    values.iter().try_fold((0u64, 0u128), |(n, bytes), value| {
        Ok((
            n.checked_add(1)
                .ok_or_else(|| budget("quota count overflow"))?,
            bytes
                .checked_add(value.length as u128)
                .ok_or_else(|| budget("quota bytes overflow"))?,
        ))
    })
}
fn leaf(values: Vec<ObjectRef>, b: &mut Budget) -> Result<Arc<Node>> {
    require(values.len() <= LEAF, "quota leaf bound")?;
    let (count, bytes) = totals(&values)?;
    reserve::<Node>(1, b)?;
    Ok(Arc::new(Node {
        count,
        bytes,
        body: Body::Leaf(values),
    }))
}
fn build(values: &[ObjectRef], depth: usize, b: &mut Budget) -> Result<Arc<Node>> {
    b.visit()?;
    require(depth <= ROUTE_BYTES, "quota actual route depth")?;
    if values.len() <= LEAF {
        reserve::<ObjectRef>(values.len(), b)?;
        b.work(
            (values.len() as u64)
                .checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64)
                .ok_or_else(|| budget("quota leaf work"))?,
        )?;
        return leaf(values.to_vec(), b);
    }
    require(depth < ROUTE_BYTES, "quota exact identity collision")?;
    let cap = values.len().min(256);
    reserve::<(u8, Arc<Node>)>(cap, b)?;
    b.work(
        (values.len() as u64)
            .checked_add(
                (cap as u64)
                    .checked_mul(
                        (std::mem::size_of::<(u8, Arc<Node>)>()
                            + std::mem::size_of::<(u64, u128)>()) as u64,
                    )
                    .ok_or_else(|| budget("quota route-copy work"))?,
            )
            .ok_or_else(|| budget("quota route-copy work"))?,
    )?;
    let mut children = Vec::with_capacity(cap);
    let mut at = 0;
    let mut count = 0u64;
    let mut bytes = 0u128;
    while at < values.len() {
        let byte = route(&values[at], depth)?;
        let mut end = at + 1;
        while end < values.len() && route(&values[end], depth)? == byte {
            end += 1;
        }
        let child = build(&values[at..end], depth + 1, b)?;
        count = count
            .checked_add(child.count)
            .ok_or_else(|| budget("quota count overflow"))?;
        bytes = bytes
            .checked_add(child.bytes)
            .ok_or_else(|| budget("quota bytes overflow"))?;
        children.push((byte, child));
        at = end;
    }
    reserve::<Node>(1, b)?;
    Ok(Arc::new(Node {
        count,
        bytes,
        body: Body::Branch(children),
    }))
}
fn merge(old: &Arc<Node>, values: &[ObjectRef], depth: usize, b: &mut Budget) -> Result<Arc<Node>> {
    if values.is_empty() {
        return Ok(old.clone());
    }
    b.visit()?;
    require(depth <= ROUTE_BYTES, "quota actual route depth")?;
    match &old.body {
        Body::Leaf(previous) => {
            let cap = previous
                .len()
                .checked_add(values.len())
                .ok_or_else(|| budget("quota leaf merge count"))?;
            reserve::<ObjectRef>(cap, b)?;
            b.work(
                (cap as u64)
                    .checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64)
                    .ok_or_else(|| budget("quota merge work"))?,
            )?;
            let mut combined = Vec::with_capacity(cap);
            let (mut a, mut c) = (0, 0);
            let mut changed = false;
            while a < previous.len() || c < values.len() {
                let order = if a == previous.len() {
                    Ordering::Greater
                } else if c == values.len() {
                    Ordering::Less
                } else {
                    cmp(&previous[a], &values[c])
                };
                match order {
                    Ordering::Less => {
                        combined.push(previous[a].clone());
                        a += 1;
                    }
                    Ordering::Greater => {
                        combined.push(values[c].clone());
                        c += 1;
                        changed = true;
                    }
                    Ordering::Equal => {
                        require(
                            previous[a] == values[c],
                            "quota existing exact binding changed",
                        )?;
                        combined.push(previous[a].clone());
                        a += 1;
                        c += 1;
                    }
                }
            }
            if !changed {
                return Ok(old.clone());
            }
            if combined.len() <= LEAF {
                return leaf(combined, b);
            }
            // This old leaf was already visited. Splitting charges actual new
            // child nodes and route work; it does not walk any old subtree.
            require(depth < ROUTE_BYTES, "quota exact identity collision")?;
            let cap = combined.len().min(256);
            reserve::<(u8, Arc<Node>)>(cap, b)?;
            b.work(
                (combined.len() as u64)
                    .checked_add(
                        (cap as u64)
                            .checked_mul(
                                (std::mem::size_of::<(u8, Arc<Node>)>()
                                    + std::mem::size_of::<(u64, u128)>())
                                    as u64,
                            )
                            .ok_or_else(|| budget("quota route-copy work"))?,
                    )
                    .ok_or_else(|| budget("quota route-copy work"))?,
            )?;
            let mut children = Vec::with_capacity(cap);
            let (mut at, mut count, mut bytes) = (0, 0u64, 0u128);
            while at < combined.len() {
                let byte = route(&combined[at], depth)?;
                let mut end = at + 1;
                while end < combined.len() && route(&combined[end], depth)? == byte {
                    end += 1;
                }
                let child = build(&combined[at..end], depth + 1, b)?;
                count = count
                    .checked_add(child.count)
                    .ok_or_else(|| budget("quota count overflow"))?;
                bytes = bytes
                    .checked_add(child.bytes)
                    .ok_or_else(|| budget("quota bytes overflow"))?;
                children.push((byte, child));
                at = end;
            }
            reserve::<Node>(1, b)?;
            Ok(Arc::new(Node {
                count,
                bytes,
                body: Body::Branch(children),
            }))
        }
        Body::Branch(previous) => {
            require(
                depth < ROUTE_BYTES && previous.len() <= 256,
                "quota branch/depth bound",
            )?;
            let cap = previous
                .len()
                .checked_add(values.len())
                .ok_or_else(|| budget("quota branch copy"))?
                .min(256);
            reserve::<(u8, Arc<Node>)>(cap, b)?;
            b.work(
                ((previous.len() + values.len()) as u64)
                    .checked_mul(std::mem::size_of::<(u8, Arc<Node>)>() as u64 + 1)
                    .ok_or_else(|| budget("quota route-copy work"))?,
            )?;
            b.work(
                (values.len() as u64)
                    .checked_mul(std::mem::size_of::<(u64, u128)>() as u64)
                    .ok_or_else(|| budget("quota changed totals work"))?,
            )?;
            let mut children = Vec::with_capacity(cap);
            let (mut a, mut c) = (0, 0);
            let (mut count, mut bytes) = (old.count, old.bytes);
            let mut changed = false;
            while a < previous.len() || c < values.len() {
                let byte = if c < values.len() {
                    Some(route(&values[c], depth)?)
                } else {
                    None
                };
                if a < previous.len() && byte.is_none_or(|key| previous[a].0 < key) {
                    children.push(previous[a].clone());
                    a += 1;
                    continue;
                }
                let byte = byte.ok_or_else(|| invalid("quota batch route"))?;
                let mut end = c + 1;
                while end < values.len() && route(&values[end], depth)? == byte {
                    end += 1;
                }
                let child = if a < previous.len() && previous[a].0 == byte {
                    let old_child = &previous[a].1;
                    let new = merge(old_child, &values[c..end], depth + 1, b)?;
                    count = count
                        .checked_sub(old_child.count)
                        .and_then(|n| n.checked_add(new.count))
                        .ok_or_else(|| budget("quota count update"))?;
                    bytes = bytes
                        .checked_sub(old_child.bytes)
                        .and_then(|n| n.checked_add(new.bytes))
                        .ok_or_else(|| budget("quota bytes update"))?;
                    changed |= !Arc::ptr_eq(old_child, &new);
                    a += 1;
                    new
                } else {
                    let new = build(&values[c..end], depth + 1, b)?;
                    count = count
                        .checked_add(new.count)
                        .ok_or_else(|| budget("quota count update"))?;
                    bytes = bytes
                        .checked_add(new.bytes)
                        .ok_or_else(|| budget("quota bytes update"))?;
                    changed = true;
                    new
                };
                children.push((byte, child));
                c = end;
            }
            if !changed {
                return Ok(old.clone());
            }
            reserve::<Node>(1, b)?;
            Ok(Arc::new(Node {
                count,
                bytes,
                body: Body::Branch(children),
            }))
        }
    }
}
impl QuotaSet {
    /// A one-reference update visits at most34 old route nodes and splits a
    /// <=16-entry leaf into at most17 keys over33 route bytes. Derive bounds
    /// from the actual native metadata layouts used by this implementation.
    pub(crate) fn validate_maintenance_slice() -> Result<()> {
        let old = (ROUTE_BYTES + 1) as u64;
        let split = old
            .checked_mul((LEAF + 1) as u64)
            .ok_or_else(|| budget("quota bound"))?;
        let slot = std::mem::size_of::<(u8, Arc<Node>)>() as u64;
        let node = std::mem::size_of::<Node>() as u64;
        let object = std::mem::size_of::<ObjectRef>() as u64;
        let totals = std::mem::size_of::<(u64, u128)>() as u64;
        let stage = old * (node + 256 * slot)
            + split * (node + (LEAF as u64 + 1) * slot)
            + 2 * (LEAF as u64 + 1) * object
            + 4 * object;
        let work = old * (257 * (slot + 1) + totals)
            + split * ((LEAF as u64 + 1) * (1 + slot + totals))
            + 2 * (LEAF as u64 + 1) * object
            + 16 * object;
        require(
            old + split <= super::codec::MAINTENANCE_SLICE_VISITS
                && stage <= super::codec::MAINTENANCE_SLICE_STAGE
                && work <= super::codec::MAINTENANCE_SLICE_WORK,
            "native quota layout exceeds maintenance slice proof",
        )
    }
    pub(crate) fn logical_bytes(&self) -> u128 {
        self.root.as_ref().map_or(0, |n| n.bytes)
    }
    pub(crate) fn len(&self) -> u64 {
        self.root.as_ref().map_or(0, |n| n.count)
    }
    pub(crate) fn admit(
        &self,
        project: db::ProjectId,
        input: impl IntoIterator<Item = ObjectRef>,
        b: &mut Budget,
    ) -> Result<Self> {
        require(
            self.project.is_none_or(|p| p == project),
            "quota project binding",
        )?;
        let mut values: Vec<ObjectRef> = Vec::new();
        for value in input {
            require(values.len() < MAX_BATCH, "quota batch count / NeedsCold")?;
            value.check(project, value.role)?;
            if values.len() == values.capacity() {
                let cap = (values.capacity().saturating_mul(2)).max(4).min(MAX_BATCH);
                reserve::<ObjectRef>(cap - values.capacity(), b)?;
                values.reserve_exact(cap - values.len());
            }
            values.push(value);
        }
        if values.is_empty() {
            return Ok(self.clone());
        }
        // Reserve the actual batch's worst-case comparison/copy work before
        // sorting. Keys have fixed <=33-byte routes; no payload is encoded.
        let levels = usize::BITS - values.len().leading_zeros();
        b.work(
            (values.len() as u64)
                .checked_mul(u64::from(levels) + 4)
                .and_then(|n| n.checked_mul(2 * std::mem::size_of::<ObjectRef>() as u64))
                .ok_or_else(|| budget("quota sort work"))?,
        )?;
        values.sort_unstable_by(cmp);
        for pair in values.windows(2) {
            if cmp(&pair[0], &pair[1]) == Ordering::Equal {
                require(pair[0] == pair[1], "quota batch exact binding conflict")?;
            }
        }
        values.dedup_by(|a, c| cmp(a, c) == Ordering::Equal);
        let root = match &self.root {
            None => build(&values, 0, b)?,
            Some(old) => merge(old, &values, 0, b)?,
        };
        require(root.count <= MAX_COUNT, "quota total count")?;
        Ok(Self {
            project: Some(project),
            root: Some(root),
        })
    }
}
#[cfg(test)]
mod tests;
