use super::*;

pub(super) fn count_widget_matches(widget: &dyn Widget, id: WidgetId) -> usize {
    let mut count = 0;
    count_widget_matches_inner(widget, id, &mut count);
    count
}

fn count_widget_matches_inner(widget: &dyn Widget, id: WidgetId, count: &mut usize) {
    if *count >= 2 {
        return;
    }
    if widget.id() == id {
        *count += 1;
        if *count >= 2 {
            return;
        }
    }
    widget.visit_all_children(&mut |child| {
        if *count < 2 {
            count_widget_matches_inner(child, id, count);
        }
    });
}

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
        // SAFETY: 仅供测试的兼容辅助函数；访问者同步执行，
        // 测试使用借用引用前不发生修改。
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
        // SAFETY: 仅供测试的兼容辅助函数；可变访问者拥有树的唯一借用，
        // 找到首个稳定 ID 后立即停止查找。
        unsafe { &mut *widget }
    })
}
