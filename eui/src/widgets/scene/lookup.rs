use super::*;

pub(super) fn visit_widget<R>(
    widget: &dyn Widget,
    id: WidgetId,
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    let mut visitor = Some(visitor);
    let mut result = None;
    visit_widget_inner(widget, id, &mut visitor, &mut result);
    result
}

pub(super) fn visit_widget_on_path<R>(
    widget: &dyn Widget,
    path: &[WidgetId],
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    if path.first().copied() != Some(widget.id()) {
        return None;
    }
    visit_widget_on_path_inner(widget, path, 0, visitor)
}

pub(super) fn visit_widget_on_path_inner<R>(
    widget: &dyn Widget,
    path: &[WidgetId],
    depth: usize,
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    if depth + 1 == path.len() {
        return Some(visitor(widget));
    }
    with_all_child(widget, path[depth + 1], |child| {
        visit_widget_on_path_inner(child, path, depth + 1, visitor)
    })
    .flatten()
}

pub(super) fn visit_widget_inner<R, F>(
    widget: &dyn Widget,
    id: WidgetId,
    visitor: &mut Option<F>,
    result: &mut Option<R>,
) where
    F: FnOnce(&dyn Widget) -> R,
{
    if widget.id() == id {
        if let Some(visitor) = visitor.take() {
            *result = Some(visitor(widget));
        }
        return;
    }
    widget.visit_all_children(&mut |child| {
        if result.is_none() {
            visit_widget_inner(child, id, visitor, result);
        }
    });
}

pub(super) fn visit_widget_mut<R>(
    widget: &mut dyn Widget,
    id: WidgetId,
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    let mut visitor = Some(visitor);
    let mut result = None;
    visit_widget_mut_inner(widget, id, &mut visitor, &mut result);
    result
}

pub(super) fn visit_widget_mut_on_path<R>(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if path.first().copied() != Some(widget.id()) {
        return None;
    }
    visit_widget_mut_on_path_inner(widget, path, 0, visitor)
}

pub(super) fn visit_widget_mut_on_path_inner<R>(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if depth + 1 == path.len() {
        return Some(visitor(widget));
    }
    with_all_child_mut(widget, path[depth + 1], |child| {
        visit_widget_mut_on_path_inner(child, path, depth + 1, visitor)
    })
    .flatten()
}

pub(super) fn visit_widget_mut_inner<R, F>(
    widget: &mut dyn Widget,
    id: WidgetId,
    visitor: &mut Option<F>,
    result: &mut Option<R>,
) where
    F: FnOnce(&mut dyn Widget) -> R,
{
    if widget.id() == id {
        if let Some(visitor) = visitor.take() {
            *result = Some(visitor(widget));
        }
        return;
    }
    widget.visit_all_children_mut(&mut |child| {
        if result.is_none() {
            visit_widget_mut_inner(child, id, visitor, result);
        }
    });
}

#[cfg(test)]
pub(super) fn find_widget_for_test(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    let mut found = None;
    widget.visit_all_children(&mut |child| {
        if found.is_none() {
            found = find_widget_for_test(child, id).map(|widget| widget as *const dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: test-only compatibility helper; the visitor is synchronous and
        // no mutation occurs before the borrowed reference is used by the test.
        unsafe { &*widget }
    })
}

#[cfg(test)]
pub(super) fn find_widget(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    find_widget_for_test(widget, id)
}

#[cfg(test)]
pub(super) fn find_widget_mut_for_test(
    widget: &mut dyn Widget,
    id: WidgetId,
) -> Option<&mut dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    let mut found = None;
    widget.visit_all_children_mut(&mut |child| {
        if found.is_none() {
            found = find_widget_mut_for_test(child, id).map(|widget| widget as *mut dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: test-only compatibility helper; the mutable visitor owns the
        // unique tree borrow and the search stops after the first stable ID.
        unsafe { &mut *widget }
    })
}
