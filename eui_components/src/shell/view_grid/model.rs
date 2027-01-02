//! Serializable layout state, split axis, drop direction, and view definitions for WorkbenchViewGrid.

use eui::{IconRef, TabPage, WidgetRef};
use super::layout::{SplitterGrab, rect_contains};
use super::split_view::WorkbenchSplitView;
use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewSplitAxis {
    Horizontal,
    Vertical,
}

impl ViewSplitAxis {
    pub(super) fn coord(self, point: Vec2) -> f32 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    pub(super) fn dragged_geometry(
        self,
        outer: Rect,
        sash: Rect,
        pointer: Vec2,
        grab: SplitterGrab,
        min: f32,
    ) -> (f32, f32) {
        let available = self.coord(outer.size() - sash.size()).max(0.0);
        let delta = self.coord(pointer) - grab.pointer_start;
        let ratio = if delta == 0.0 || available == 0.0 {
            grab.ratio_start
        } else {
            let min_ratio = (min / available).clamp(0.05, 0.45);
            (grab.ratio_start + delta / available).clamp(min_ratio, 1.0 - min_ratio)
        };
        (ratio, self.coord(outer.min) + ratio * available)
    }

    pub(super) fn hit_after_resize(self, hit: Rect, pointer: Vec2, displacement: f32) -> bool {
        let offset = match self {
            Self::Horizontal => Vec2::new(displacement, 0.0),
            Self::Vertical => Vec2::new(0.0, displacement),
        };
        rect_contains(hit, pointer - offset)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewDropDirection {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ViewTransferKind {
    Copy,
    Float,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ViewTransferRequest {
    pub kind: ViewTransferKind,
    pub view: String,
    pub source_group: String,
    pub target_group: Option<String>,
    pub direction: ViewDropDirection,
    pub index: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ViewLayoutState {
    Group {
        group: String,
    },
    Split {
        axis: ViewSplitAxis,
        ratio: f32,
        first: Box<ViewLayoutState>,
        second: Box<ViewLayoutState>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ViewGroupState {
    pub key: String,
    pub active_view: Option<String>,
    pub view_order: Vec<String>,
    #[serde(default)]
    pub pinned_views: Vec<String>,
    #[serde(default)]
    pub preview_view: Option<String>,
    #[serde(default)]
    pub split_views: Vec<ViewSplitState>,
    pub locked: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ViewSplitState {
    pub view: String,
    pub visible: bool,
    pub axis: ViewSplitAxis,
    pub ratio: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkbenchViewGridState {
    pub layout: Option<ViewLayoutState>,
    pub groups: Vec<ViewGroupState>,
    pub active_group: Option<String>,
    #[serde(default)]
    pub maximized_group: Option<String>,
    #[serde(default)]
    pub expanded_group: Option<String>,
    #[serde(default)]
    pub expanded_restore: Option<ViewLayoutState>,
}

pub struct WorkbenchView {
    pub key: String,
    pub title: String,
    pub icon: Option<IconRef>,
    pub closable: bool,
    pub pinned: bool,
    pub preview: bool,
    pub(super) content: WidgetRef,
    pub(super) split_content: Option<WidgetRef>,
    pub(super) split_axis: ViewSplitAxis,
}

impl WorkbenchView {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            icon: None,
            closable: false,
            pinned: false,
            preview: false,
            content,
            split_content: None,
            split_axis: ViewSplitAxis::Horizontal,
        }
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        if pinned {
            self.preview = false;
        }
        self
    }

    pub fn preview(mut self, preview: bool) -> Self {
        self.preview = preview && !self.pinned;
        self
    }

    pub fn split_with(mut self, content: WidgetRef, axis: ViewSplitAxis) -> Self {
        self.split_content = Some(content);
        self.split_axis = axis;
        self
    }

    pub(super) fn into_page(self) -> TabPage {
        let content = if let Some(secondary) = self.split_content {
            Box::new(WorkbenchSplitView::new(
                self.content,
                secondary,
                self.split_axis,
            )) as WidgetRef
        } else {
            self.content
        };
        let mut page = TabPage::with_widget(self.title, content).with_key(self.key);
        page.set_icon(self.icon);
        page.set_closable(self.closable);
        page.set_pinned(self.pinned);
        page.set_preview(self.preview);
        page
    }
}
