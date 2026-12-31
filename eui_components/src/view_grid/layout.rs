//! Internal split-tree layout nodes, geometry computation, and drag/drop state types.

use super::WorkbenchViewGridStyle;
use eui::{TabId, TabPage, TabStyle, TabView, Widget};
use math::{Rect, Vec2};

use super::model::{
    ViewDropDirection, ViewLayoutState, ViewSplitAxis,
};

pub(super) struct ViewGroup {
    pub(super) key: String,
    pub(super) tabs: TabView,
    pub(super) bounds: Rect,
    pub(super) locked: bool,
}

impl ViewGroup {
    pub(super) fn new(key: String, tab_style: TabStyle) -> Self {
        Self {
            key,
            tabs: TabView::with_style(tab_style),
            bounds: zero_rect(),
            locked: false,
        }
    }

    pub(super) fn view_id(&self, key: &str) -> Option<TabId> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .map(TabPage::id)
    }
}

pub(super) enum ViewLayoutNode {
    Group(String),
    Split {
        id: u64,
        axis: ViewSplitAxis,
        ratio: f32,
        first: Box<ViewLayoutNode>,
        second: Box<ViewLayoutNode>,
    },
}

impl ViewLayoutNode {
    pub(super) fn snapshot(&self) -> ViewLayoutState {
        match self {
            Self::Group(group) => ViewLayoutState::Group {
                group: group.clone(),
            },
            Self::Split {
                axis,
                ratio,
                first,
                second,
                ..
            } => ViewLayoutState::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(first.snapshot()),
                second: Box::new(second.snapshot()),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ViewSplitter {
    pub(super) ratio: f32,
    pub(super) split_id: u64,
    pub(super) axis: ViewSplitAxis,
    pub(super) outer: Rect,
    pub(super) visual: Rect,
    pub(super) hit: Rect,
}

#[derive(Clone, Copy)]
pub(super) struct SplitterGrab {
    pub(super) pointer_start: f32,
    pub(super) ratio_start: f32,
}

#[derive(Clone, Copy)]
pub(super) struct SplitDrag {
    pub(super) split_id: u64,
    pub(super) axis: ViewSplitAxis,
    pub(super) grab: SplitterGrab,
}

#[derive(Clone)]
pub(super) struct ViewDragCandidate {
    pub(super) group: String,
    pub(super) tab: TabId,
    pub(super) origin: Vec2,
    pub(super) grab_offset: Vec2,
    pub(super) tab_size: Vec2,
}

#[derive(Clone)]
pub(super) struct ViewDrag {
    pub(super) group: String,
    pub(super) tab: TabId,
    pub(super) position: Vec2,
    pub(super) grab_offset: Vec2,
    pub(super) tab_size: Vec2,
    pub(super) copy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ViewDropVisual {
    /// Tab-bar insertion caret at `x` spanning `[y_min, y_max]`.
    TabInsertion { x: f32, y_min: f32, y_max: f32 },
    /// Content-area split or cross-group drop region.
    SplitRegion(Rect),
}

#[derive(Clone)]
pub(super) struct ViewDropTarget {
    pub(super) group: String,
    pub(super) direction: ViewDropDirection,
    pub(super) index: usize,
    pub(super) visual: ViewDropVisual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ViewDragOutcome {
    None,
    Moved,
    TransferRequested,
}


pub(super) fn compute_layout(
    node: &ViewLayoutNode,
    bounds: Rect,
    style: &WorkbenchViewGridStyle,
    groups: &mut Vec<(String, Rect)>,
    splitters: &mut Vec<ViewSplitter>,
) {
    match node {
        ViewLayoutNode::Group(group) => groups.push((group.clone(), bounds)),
        ViewLayoutNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let splitter_size = style.splitter_size.max(0.0);
            match axis {
                ViewSplitAxis::Horizontal => {
                    let available = (bounds.width() - splitter_size).max(0.0);
                    let first_width = available * ratio.clamp(0.0, 1.0);
                    let visual = Rect::from_min_max(
                        Vec2::new(bounds.min.x + first_width, bounds.min.y),
                        Vec2::new(bounds.min.x + first_width + splitter_size, bounds.max.y),
                    );
                    let first_bounds =
                        Rect::from_min_max(bounds.min, Vec2::new(visual.min.x, bounds.max.y));
                    let second_bounds =
                        Rect::from_min_max(Vec2::new(visual.max.x, bounds.min.y), bounds.max);
                    splitters.push(ViewSplitter {
                        ratio: *ratio,
                        split_id: *id,
                        axis: *axis,
                        outer: bounds,
                        visual,
                        hit: expand_horizontal(visual, style.splitter_hit_extend),
                    });
                    compute_layout(first, first_bounds, style, groups, splitters);
                    compute_layout(second, second_bounds, style, groups, splitters);
                }
                ViewSplitAxis::Vertical => {
                    let available = (bounds.height() - splitter_size).max(0.0);
                    let first_height = available * ratio.clamp(0.0, 1.0);
                    let visual = Rect::from_min_max(
                        Vec2::new(bounds.min.x, bounds.min.y + first_height),
                        Vec2::new(bounds.max.x, bounds.min.y + first_height + splitter_size),
                    );
                    let first_bounds =
                        Rect::from_min_max(bounds.min, Vec2::new(bounds.max.x, visual.min.y));
                    let second_bounds =
                        Rect::from_min_max(Vec2::new(bounds.min.x, visual.max.y), bounds.max);
                    splitters.push(ViewSplitter {
                        ratio: *ratio,
                        split_id: *id,
                        axis: *axis,
                        outer: bounds,
                        visual,
                        hit: expand_vertical(visual, style.splitter_hit_extend),
                    });
                    compute_layout(first, first_bounds, style, groups, splitters);
                    compute_layout(second, second_bounds, style, groups, splitters);
                }
            }
        }
    }
}

pub(super) fn split_layout_group(
    node: &mut ViewLayoutNode,
    target: &str,
    new_group: &str,
    direction: ViewDropDirection,
    ratio: f32,
    id: u64,
) -> bool {
    match node {
        ViewLayoutNode::Group(group) if group == target => {
            let target_node = ViewLayoutNode::Group(target.to_owned());
            let new_node = ViewLayoutNode::Group(new_group.to_owned());
            let (axis, first, second) = match direction {
                ViewDropDirection::Left => (ViewSplitAxis::Horizontal, new_node, target_node),
                ViewDropDirection::Right => (ViewSplitAxis::Horizontal, target_node, new_node),
                ViewDropDirection::Top => (ViewSplitAxis::Vertical, new_node, target_node),
                ViewDropDirection::Bottom => (ViewSplitAxis::Vertical, target_node, new_node),
                ViewDropDirection::Center => return false,
            };
            *node = ViewLayoutNode::Split {
                id,
                axis,
                ratio,
                first: Box::new(first),
                second: Box::new(second),
            };
            true
        }
        ViewLayoutNode::Split { first, second, .. } => {
            split_layout_group(first, target, new_group, direction, ratio, id)
                || split_layout_group(second, target, new_group, direction, ratio, id)
        }
        ViewLayoutNode::Group(_) => false,
    }
}

pub(super) fn remove_group_from_layout(node: ViewLayoutNode, key: &str) -> Option<ViewLayoutNode> {
    match node {
        ViewLayoutNode::Group(group) => (group != key).then_some(ViewLayoutNode::Group(group)),
        ViewLayoutNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let first = remove_group_from_layout(*first, key);
            let second = remove_group_from_layout(*second, key);
            match (first, second) {
                (Some(first), Some(second)) => Some(ViewLayoutNode::Split {
                    id,
                    axis,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(node), None) | (None, Some(node)) => Some(node),
                (None, None) => None,
            }
        }
    }
}

pub(super) fn set_split_ratio(node: &mut ViewLayoutNode, split_id: u64, ratio: f32) -> bool {
    match node {
        ViewLayoutNode::Split {
            id,
            ratio: current,
            first,
            second,
            ..
        } => {
            if *id == split_id {
                if (*current - ratio).abs() > f32::EPSILON {
                    *current = ratio;
                    return true;
                }
                false
            } else {
                set_split_ratio(first, split_id, ratio) || set_split_ratio(second, split_id, ratio)
            }
        }
        ViewLayoutNode::Group(_) => false,
    }
}

pub(super) fn expand_group_path(node: &mut ViewLayoutNode, group: &str, amount: f32) -> bool {
    match node {
        ViewLayoutNode::Group(key) => key == group,
        ViewLayoutNode::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if layout_contains_group(first, group) {
                *ratio = amount;
                expand_group_path(first, group, amount)
            } else if layout_contains_group(second, group) {
                *ratio = 1.0 - amount;
                expand_group_path(second, group, amount)
            } else {
                false
            }
        }
    }
}

pub(super) fn layout_contains_group(node: &ViewLayoutNode, group: &str) -> bool {
    match node {
        ViewLayoutNode::Group(key) => key == group,
        ViewLayoutNode::Split { first, second, .. } => {
            layout_contains_group(first, group) || layout_contains_group(second, group)
        }
    }
}

pub(super) fn internal_layout_from_state(state: &ViewLayoutState, next_id: &mut u64) -> ViewLayoutNode {
    match state {
        ViewLayoutState::Group { group } => ViewLayoutNode::Group(group.clone()),
        ViewLayoutState::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let id = *next_id;
            *next_id += 1;
            ViewLayoutNode::Split {
                id,
                axis: *axis,
                ratio: normalize_ratio(*ratio),
                first: Box::new(internal_layout_from_state(first, next_id)),
                second: Box::new(internal_layout_from_state(second, next_id)),
            }
        }
    }
}

pub(super) fn drop_bounds(bounds: Rect, direction: ViewDropDirection) -> Rect {
    match direction {
        ViewDropDirection::Center => bounds,
        ViewDropDirection::Left => Rect::from_min_max(
            bounds.min,
            Vec2::new(bounds.min.x + bounds.width() * 0.5, bounds.max.y),
        ),
        ViewDropDirection::Right => Rect::from_min_max(
            Vec2::new(bounds.min.x + bounds.width() * 0.5, bounds.min.y),
            bounds.max,
        ),
        ViewDropDirection::Top => Rect::from_min_max(
            bounds.min,
            Vec2::new(bounds.max.x, bounds.min.y + bounds.height() * 0.5),
        ),
        ViewDropDirection::Bottom => Rect::from_min_max(
            Vec2::new(bounds.min.x, bounds.min.y + bounds.height() * 0.5),
            bounds.max,
        ),
    }
}

pub(super) fn normalize_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.1, 0.9)
    } else {
        0.5
    }
}

pub(super) fn expand_horizontal(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x - amount.max(0.0), rect.min.y),
        Vec2::new(rect.max.x + amount.max(0.0), rect.max.y),
    )
}

pub(super) fn expand_vertical(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x, rect.min.y - amount.max(0.0)),
        Vec2::new(rect.max.x, rect.max.y + amount.max(0.0)),
    )
}

pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl super::WorkbenchViewGrid {
    pub(super) fn layout_grid(&mut self, origin: Vec2, max_size: Vec2) {
        self.geometry.bounds = Rect::from_min_max(origin, origin + max_size);
        self.geometry.splitters.clear();
        let mut placements = Vec::new();
        if let Some(group) = self
            .model
            .transient_maximized_group
            .as_ref()
            .or(self.model.maximized_group.as_ref())
        {
            placements.push((group.clone(), self.geometry.bounds));
        } else if let Some(root) = &self.model.root {
            compute_layout(
                root,
                self.geometry.bounds,
                &self.style,
                &mut placements,
                &mut self.geometry.splitters,
            );
        }
        // Arrange each group once at its final bounds. An active group's
        // temporary zero layout would cancel captured child gestures before
        // restoring the same viewport later in this layout pass.
        for group in &mut self.model.groups {
            if let Some((_, bounds)) = placements.iter().find(|(key, _)| key == &group.key) {
                group.bounds = *bounds;
                group.tabs.layout(bounds.min, bounds.size());
            } else {
                group.bounds = zero_rect();
                group.tabs.layout(origin, Vec2::ZERO);
            }
        }
        self.layout_dirty = false;
        self.dirty = true;
    }
}


