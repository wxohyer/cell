//! Source paths for explicit layout requests and precomputed subtree dirty sets
//! during scene arrangement.

use std::cell::RefCell;
use std::collections::HashSet;

use crate::{Widget, WidgetId};

thread_local! {
    static ACTIVE: RefCell<Option<Vec<Vec<WidgetId>>>> = const { RefCell::new(None) };
    static DESCENDANT_LAYOUT_DIRTY: RefCell<Option<HashSet<WidgetId>>> = const { RefCell::new(None) };
}

pub(crate) fn with_layout_request_paths<R>(
    paths: Vec<Vec<WidgetId>>,
    arrange: impl FnOnce() -> R,
) -> R {
    let previous = ACTIVE.with(|active| active.replace(Some(paths)));
    struct Restore(Option<Vec<Vec<WidgetId>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|active| active.replace(self.0.take()));
        }
    }
    let _restore = Restore(previous);
    arrange()
}

fn collect_descendant_layout_dirty(widget: &dyn Widget, out: &mut HashSet<WidgetId>) -> bool {
    let mut any_descendant_dirty = false;
    widget.visit_all_children(&mut |child| {
        if collect_descendant_layout_dirty(child, out) {
            any_descendant_dirty = true;
        }
    });
    if any_descendant_dirty {
        out.insert(widget.id());
    }
    any_descendant_dirty || widget.invalidation().needs_layout()
}

/// Precomputes in a single O(N) post-order pass which widgets have any descendant
/// needing layout.
pub(crate) fn collect_subtree_layout_dirty(root: &dyn Widget) -> HashSet<WidgetId> {
    let mut dirty = HashSet::new();
    let _ = collect_descendant_layout_dirty(root, &mut dirty);
    dirty
}

/// Installs a precomputed descendant-dirty set for the duration of `arrange`,
/// turning per-container `measure`/`arrange`/`layout` checks from O(N * D) DFS
/// rescans into O(1) lookups.
pub(crate) fn with_subtree_layout_dirty<R>(
    dirty: HashSet<WidgetId>,
    arrange: impl FnOnce() -> R,
) -> R {
    let previous = DESCENDANT_LAYOUT_DIRTY.with(|cell| cell.replace(Some(dirty)));
    struct Restore(Option<HashSet<WidgetId>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DESCENDANT_LAYOUT_DIRTY.with(|cell| cell.replace(self.0.take()));
        }
    }
    let _restore = Restore(previous);
    arrange()
}

/// Returns `Some(true/false)` when inside a `with_subtree_layout_dirty` scope,
/// indicating whether any descendant of `widget` needed layout at arrangement start.
/// Returns `None` outside a scene arrangement pass so callers can fall back to DFS.
#[inline]
pub(crate) fn descendant_needs_layout(widget: WidgetId) -> Option<bool> {
    DESCENDANT_LAYOUT_DIRTY.with(|cell| cell.borrow().as_ref().map(|set| set.contains(&widget)))
}

/// Whether an explicit layout request could affect this child of a composite.
/// A request without a known path, or one from outside the composite, may
/// affect any region. A composite can account for its own request by comparing
/// its resulting geometry. Callers also check widget invalidation.
pub fn layout_request_affects_region(
    composite: WidgetId,
    region: WidgetId,
    compare_geometry_for_own_request: bool,
) -> bool {
    ACTIVE.with(|active| {
        active.borrow().as_ref().is_none_or(|requests| {
            requests.iter().any(|path| {
                if path.last() == Some(&composite) {
                    !compare_geometry_for_own_request
                } else {
                    !path.contains(&composite) || path.contains(&region)
                }
            })
        })
    })
}

/// Whether any active explicit `ctx.request_layout()` path passes through `widget`
/// (or has an unknown path). Containers must not skip layout or serve cached
/// measurements when an explicit layout request targets their subtree.
pub(crate) fn layout_request_affects_subtree(widget: WidgetId) -> bool {
    ACTIVE.with(|active| {
        active.borrow().as_ref().is_some_and(|requests| {
            requests
                .iter()
                .any(|path| path.is_empty() || path.contains(&widget))
        })
    })
}
