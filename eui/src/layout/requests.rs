//! Source paths for explicit layout requests during scene arrangement.

use std::cell::RefCell;

use crate::WidgetId;

thread_local! {
    static ACTIVE: RefCell<Option<Vec<Vec<WidgetId>>>> = const { RefCell::new(None) };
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
