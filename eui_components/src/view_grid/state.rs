use super::layout::{
    SplitDrag, ViewDrag, ViewDragCandidate, ViewDropTarget, ViewGroup, ViewLayoutNode,
    ViewSplitter, zero_rect,
};
use super::model::{ViewLayoutState, ViewTransferRequest};
use math::Rect;

pub(super) struct ViewGridModel {
    pub(super) root: Option<ViewLayoutNode>,
    pub(super) groups: Vec<ViewGroup>,
    pub(super) active_group: Option<String>,
    pub(super) maximized_group: Option<String>,
    pub(super) transient_maximized_group: Option<String>,
    pub(super) expanded_group: Option<String>,
    pub(super) expanded_restore: Option<ViewLayoutState>,
    pub(super) pending_transfer: Option<ViewTransferRequest>,
    pub(super) next_split_id: u64,
    pub(super) next_group_id: u64,
}

impl ViewGridModel {
    pub(super) fn new() -> Self {
        Self {
            root: None,
            groups: Vec::new(),
            active_group: None,
            maximized_group: None,
            transient_maximized_group: None,
            expanded_group: None,
            expanded_restore: None,
            pending_transfer: None,
            next_split_id: 1,
            next_group_id: 1,
        }
    }
}

pub(super) struct ViewGridGeometry {
    pub(super) bounds: Rect,
    pub(super) splitters: Vec<ViewSplitter>,
    pub(super) drop_target: Option<ViewDropTarget>,
}

impl ViewGridGeometry {
    pub(super) fn new() -> Self {
        Self {
            bounds: zero_rect(),
            splitters: Vec::new(),
            drop_target: None,
        }
    }
}

pub(super) enum ViewGridGestureState {
    Idle,
    DraggingSplitter(SplitDrag),
    PendingViewDrag(ViewDragCandidate),
    DraggingView(ViewDrag),
}

impl ViewGridGestureState {
    pub(super) fn active_split_drag(&self) -> Option<SplitDrag> {
        match self {
            Self::DraggingSplitter(drag) => Some(*drag),
            _ => None,
        }
    }

    pub(super) fn take_split_drag(&mut self) -> Option<SplitDrag> {
        if let Self::DraggingSplitter(drag) = self {
            let drag = *drag;
            *self = Self::Idle;
            Some(drag)
        } else {
            None
        }
    }

    pub(super) fn is_dragging_splitter(&self) -> bool {
        matches!(self, Self::DraggingSplitter(_))
    }

    pub(super) fn view_drag_candidate(&self) -> Option<&ViewDragCandidate> {
        match self {
            Self::PendingViewDrag(candidate) => Some(candidate),
            _ => None,
        }
    }

    pub(super) fn active_view_drag(&self) -> Option<&ViewDrag> {
        match self {
            Self::DraggingView(drag) => Some(drag),
            _ => None,
        }
    }

    pub(super) fn active_view_drag_mut(&mut self) -> Option<&mut ViewDrag> {
        match self {
            Self::DraggingView(drag) => Some(drag),
            _ => None,
        }
    }

    pub(super) fn take_view_drag(&mut self) -> Option<ViewDrag> {
        if matches!(self, Self::DraggingView(_)) {
            match std::mem::replace(self, Self::Idle) {
                Self::DraggingView(drag) => Some(drag),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }

    pub(super) fn is_dragging_view(&self) -> bool {
        matches!(self, Self::DraggingView(_))
    }

    pub(super) fn has_view_drag_or_candidate(&self) -> bool {
        matches!(self, Self::PendingViewDrag(_) | Self::DraggingView(_))
    }
}
