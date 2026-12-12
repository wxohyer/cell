//! One prepaid asynchronous traversal per history root. The entry future lives
//! once in that traversal, not in a fresh allocation for every visited leaf.
use super::*;
use std::{future::Future, mem::size_of, pin::Pin};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "load_history_walk_tests.rs"]
mod tests;

type Tree = db::operation_history::HistoryTree<crate::ProjectChangeSet>;
type Completed = (u64, u64, u32, Option<Tree>);

// A root starts at depth zero. A branch at depth 32 is still read and recorded;
// its child then fails the original depth guard before insertion or storage IO.
pub(super) const MAX_FRAMES: usize = 33;
enum Frame {
    Left {
        parent: ObjectRef,
        right: ObjectRef,
        depth: u32,
        count: u64,
        charge: u64,
        height: u32,
    },
    Right {
        parent: ObjectRef,
        left: Completed,
        count: u64,
        charge: u64,
        height: u32,
    },
}

fn frames(b: &mut Budget) -> Result<Vec<Frame>> {
    let bytes = (MAX_FRAMES as u64)
        .checked_mul(size_of::<Frame>() as u64)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| budget("history traversal frame allocation"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    let mut frames = Vec::new();
    frames
        .try_reserve_exact(MAX_FRAMES)
        .map_err(|_| budget("history traversal frame allocation failed"))?;
    require(
        frames.capacity() >= MAX_FRAMES
            && (frames.capacity() as u64)
                .checked_mul(size_of::<Frame>() as u64)
                .and_then(|n| n.checked_add(128))
                .is_some_and(|actual| actual <= bytes),
        "history traversal frames exceed paid capacity",
    )?;
    // No capacity growth, import, cloning or spent-budget refund is permitted.
    Ok(frames)
}

/// Only used inside `walk`, whose complete Future is admitted and allocated by
/// boxed_cold_state_future before it is polled. Preserve the former leaf's size
/// gate and Work charge before construction. The same paid parent storage
/// holds each sequential leaf, including during cancellation. No leaf Box or
/// allocation is staged here; the actual objects processed by the leaf still
/// pay their own charges.
fn inline_entry_future<'a, F: Future>(
    b: &'a mut Budget,
    create: impl FnOnce(&'a mut Budget) -> F,
) -> Result<F> {
    const MAX_BYTES: u64 = 32 * 1024;
    let bytes = (size_of::<F>() as u64)
        .checked_add(size_of::<Pin<Box<F>>>() as u64)
        .ok_or_else(|| budget("cold state future container size"))?;
    if bytes > MAX_BYTES {
        return Err(budget("cold state future container limit"));
    }
    b.work(bytes)?;
    Ok(create(b))
}

pub(super) fn retained_entry_future<'a, 's: 'a, S: AsyncStorage + 'a>(
    images: &'a mut Images<'s, S>,
    reference: &'a ObjectRef,
    b: &'a mut Budget,
) -> Result<Option<impl Future<Output = Result<Option<crate::ProjectChangeSet>>> + 'a>> {
    if images.entry_reuse.is_none() {
        reference.check(images.project, Role::HistoryEntry)?;
        return Ok(None);
    }
    inline_entry_future(b, move |b| images.try_reuse_entry(reference, b)).map(Some)
}

pub(super) async fn walk<S: AsyncStorage>(
    images: &mut Images<'_, S>,
    r: ObjectRef,
    b: &mut Budget,
    nodes: &mut BTreeSet<BlobId>,
    entries: &mut BTreeSet<BlobId>,
) -> Result<Completed> {
    let mut frames = frames(b)?;
    let mut next = (r, 0_u32);
    'descend: loop {
        let (r, depth) = next;
        require(depth <= 32, "history node cycle/repeated child/depth")?;
        let ready_seen = images
            .entry_reuse
            .as_mut()
            .map(|reuse| reuse.mark_ready_history_seen(r.digest, false, b))
            .transpose()?
            .flatten();
        require(
            ready_seen.unwrap_or_else(|| {
                nodes.len() < 2 * HISTORY_COUNT as usize + 64 && nodes.insert(r.digest)
            }),
            "history node cycle/repeated child/depth",
        )?;
        let carried = if let Some(reuse) = images.entry_reuse.as_mut() {
            reuse.ready_history_node(&r, b)?
        } else {
            None
        };
        let node = if let Some(node) = carried {
            node
        } else {
            let node: HistoryNode =
                codec::read(images.storage, &r, images.project, Role::HistoryNode, b).await?;
            if let Some(reuse) = images.entry_reuse.as_mut() {
                reuse.remember_ready_history_node(&r, &node, b)?;
            }
            images.ledger.ledger_history_node(&r, &node);
            node
        };
        let mut completed = match node {
            HistoryNode::Leaf { entry } => {
                let ready_seen = images
                    .entry_reuse
                    .as_mut()
                    .map(|reuse| reuse.mark_ready_history_seen(entry.digest, true, b))
                    .transpose()?
                    .flatten();
                require(
                    ready_seen.unwrap_or_else(|| {
                        entries.len() < HISTORY_COUNT as usize && entries.insert(entry.digest)
                    }),
                    "duplicate active immutable entry",
                )?;
                // End the prior-state borrow before entering the real fallback.
                let reused = {
                    match retained_entry_future(images, &entry, b)? {
                        Some(future) => future.await?,
                        None => None,
                    }
                };
                let operation = match reused {
                    Some(retained) => retained,
                    None => inline_entry_future(b, |b| images.entry(&entry, b))?.await?,
                };
                let charge =
                    db::ReversibleOperation::<ProjectResourceState>::estimated_bytes(&operation)
                        as u64;
                let tree = if let Some(reuse) = images.entry_reuse.as_mut() {
                    reuse.ready_history_leaf(&r, operation, b)?
                } else {
                    Tree::leaf::<ProjectResourceState>(operation)
                };
                (1, charge, 1, Some(tree))
            }
            HistoryNode::Branch {
                left,
                right,
                count,
                charge,
                height,
            } => {
                require(frames.len() < MAX_FRAMES, "history traversal frame bound")?;
                frames.push(Frame::Left {
                    parent: r,
                    right,
                    depth,
                    count,
                    charge,
                    height,
                });
                next = (left, depth + 1);
                continue;
            }
        };
        loop {
            match frames.pop() {
                None => return Ok(completed),
                Some(Frame::Left {
                    parent,
                    right,
                    depth,
                    count,
                    charge,
                    height,
                }) => {
                    // pop released one paid slot; replacing it cannot allocate.
                    frames.push(Frame::Right {
                        parent,
                        left: completed,
                        count,
                        charge,
                        height,
                    });
                    next = (right, depth + 1);
                    continue 'descend;
                }
                Some(Frame::Right {
                    parent,
                    left: a,
                    count,
                    charge,
                    height,
                }) => {
                    let c = completed;
                    require(
                        a.2.abs_diff(c.2) <= 1 && height == 1 + a.2.max(c.2) && height <= 32,
                        "history AVL heights",
                    )?;
                    require(
                        a.0.checked_add(c.0) == Some(count)
                            && count <= HISTORY_COUNT
                            && a.1.checked_add(c.1) == Some(charge)
                            && charge <= HISTORY_BYTES,
                        "history subtree count/charge",
                    )?;
                    let left = a.3.ok_or_else(|| invalid("empty left history child"))?;
                    let right = c.3.ok_or_else(|| invalid("empty right history child"))?;
                    let tree = if let Some(reuse) = images.entry_reuse.as_mut() {
                        reuse.ready_history_branch(&parent, left, right, b)?
                    } else {
                        Tree::branch(left, right).map_err(io)?
                    };
                    completed = (count, charge, height, Some(tree));
                }
            }
        }
    }
}
