//! Shared pointer lifecycle and bounded drop authorization for project presentation widgets.
//! Domain actions and source identity resolution remain with each owning widget/application.

use std::collections::{BTreeSet, VecDeque};

use eui::{
    EventContext, OverlayDescriptor, OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy,
    PointerButton, PointerEvent, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, UiKey,
    WidgetId,
};
use math::{Rect, Vec2};

pub(crate) const MAX_DRAG_ENTRIES: usize = 65_536;
pub(crate) const MAX_PENDING_DROPS: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct DragCandidate<K> {
    pub key: K,
    pub origin: Vec2,
    pub position: Vec2,
    pub copy: bool,
    pub active: bool,
}

pub(crate) struct ProjectDrag<K, D> {
    pub candidate: Option<DragCandidate<K>>,
    pub entries: Vec<K>,
    pub pending: VecDeque<D>,
    captured: bool,
    cancelled_until_release: bool,
}

impl<K, D> Default for ProjectDrag<K, D> {
    fn default() -> Self {
        Self {
            candidate: None,
            entries: Vec::new(),
            pending: VecDeque::new(),
            captured: false,
            cancelled_until_release: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DragUpdate {
    None,
    Started,
    Moved,
    Released { position: Vec2, copy: bool },
    Cancelled,
}

impl<K: Clone + Ord, D> ProjectDrag<K, D> {
    pub fn begin(&mut self, entries: Vec<K>) -> bool {
        if entries.is_empty()
            || entries.len() > MAX_DRAG_ENTRIES
            || self.pending.len() >= MAX_PENDING_DROPS
        {
            self.cancel();
            return false;
        }
        self.entries = entries;
        true
    }

    /// Already completed intents are never removed by cancelling a later gesture.
    pub fn cancel(&mut self) {
        self.cancelled_until_release |= self.candidate.is_some();
        self.candidate = None;
        self.entries.clear();
    }

    pub fn should_start(&self, pointer: &PointerEvent) -> bool {
        pointer.kind == PointerEventKind::Move
            && pointer.pressed
            && finite_point(pointer.position)
            && self.pending.len() < MAX_PENDING_DROPS
            && self.candidate.as_ref().is_some_and(|candidate| {
                !candidate.active && (pointer.position - candidate.origin).length_squared() >= 36.0
            })
    }

    pub fn queue(&mut self, drop: D) -> bool {
        if self.pending.len() >= MAX_PENDING_DROPS {
            return false;
        }
        self.pending.push_back(drop);
        true
    }

    /// Hosts resolve the hit entry and complete selection before calling this shared lifecycle.
    /// The owning ancestor takes capture only after the drag threshold; ordinary clicks continue
    /// to the original child. Once active, release/cancel never reaches the child's click path.
    pub fn event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        hit: Option<K>,
        start_entries: Option<Vec<K>>,
        payload_valid: bool,
    ) -> DragUpdate {
        if self.cancelled_until_release
            && let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            if pointer.kind == PointerEventKind::Down {
                self.cancelled_until_release = false;
            } else if matches!(
                pointer.kind,
                PointerEventKind::Move | PointerEventKind::Up | PointerEventKind::Cancel
            ) {
                let finished = matches!(
                    pointer.kind,
                    PointerEventKind::Up | PointerEventKind::Cancel
                ) || !pointer.pressed;
                self.cancelled_until_release = !finished;
                self.captured = !finished;
                if finished {
                    ctx.release_pointer();
                } else {
                    ctx.capture_pointer();
                }
                ctx.request_paint();
                ctx.stop_propagation();
                return DragUpdate::Cancelled;
            }
        }
        if self.candidate.is_none() && self.captured && !self.cancelled_until_release {
            ctx.release_pointer();
            self.captured = false;
        }
        if matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Escape)
            && self.candidate.is_some()
        {
            return self.cancel_event(ctx, event);
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return DragUpdate::None;
        };
        if pointer.button != PointerButton::Primary {
            return DragUpdate::None;
        }
        if self.candidate.is_some() && (!payload_valid || !finite_point(pointer.position)) {
            return self.cancel_event(ctx, event);
        }
        match pointer.kind {
            PointerEventKind::Down => {
                self.cancel();
                self.cancelled_until_release = false;
                if self.pending.len() < MAX_PENDING_DROPS && finite_point(pointer.position) {
                    self.candidate = hit.map(|key| DragCandidate {
                        key,
                        origin: pointer.position,
                        position: pointer.position,
                        copy: pointer.modifiers.alt || pointer.modifiers.control,
                        active: false,
                    });
                }
            }
            PointerEventKind::Move => {
                let mut started = false;
                if self.should_start(pointer) {
                    let Some(entries) = start_entries else {
                        return self.cancel_event(ctx, event);
                    };
                    if !self.begin(entries) {
                        return self.cancel_event(ctx, event);
                    }
                    if let Some(candidate) = &mut self.candidate {
                        candidate.active = true;
                    }
                    ctx.capture_pointer();
                    self.captured = true;
                    started = true;
                }
                if let Some(candidate) = self.candidate.as_mut().filter(|c| c.active) {
                    candidate.position = pointer.position;
                    candidate.copy = pointer.modifiers.alt || pointer.modifiers.control;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return if started {
                        DragUpdate::Started
                    } else {
                        DragUpdate::Moved
                    };
                }
            }
            PointerEventKind::Up => {
                if self
                    .candidate
                    .take()
                    .is_some_and(|candidate| candidate.active)
                {
                    self.captured = false;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return DragUpdate::Released {
                        position: pointer.position,
                        copy: pointer.modifiers.alt || pointer.modifiers.control,
                    };
                }
            }
            PointerEventKind::Cancel => {
                if self.candidate.is_some() || self.captured {
                    let update = self.cancel_event(ctx, event);
                    self.cancelled_until_release = false;
                    self.captured = false;
                    ctx.release_pointer();
                    return update;
                }
            }
            PointerEventKind::Enter | PointerEventKind::Leave => {}
        }
        DragUpdate::None
    }

    fn cancel_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) -> DragUpdate {
        self.cancel();
        let finished = matches!(&event.kind, UiEventKind::Pointer(pointer)
            if matches!(pointer.kind, PointerEventKind::Up | PointerEventKind::Cancel)
                || !pointer.pressed);
        self.cancelled_until_release = !finished;
        self.captured = !finished;
        if finished {
            ctx.release_pointer();
        } else {
            ctx.capture_pointer();
        }
        ctx.request_paint();
        ctx.stop_propagation();
        DragUpdate::Cancelled
    }
}

pub(crate) fn owns_event(ctx: &EventContext<'_>, id: WidgetId) -> bool {
    ctx.phase() == UiEventPhase::Capture
        || (ctx.phase() == UiEventPhase::Target && ctx.target() == id)
}

pub(crate) trait DropTarget<K> {
    fn id(&self) -> &str;
    fn bounds(&self) -> Rect;
    fn entries(&self) -> &[K];
    fn entries_mut(&mut self) -> &mut Vec<K>;
}

pub(crate) enum DropTargetError<K> {
    TooManyTargets,
    TooManyAcceptedEntries,
    InvalidId,
    DuplicateId(String),
    InvalidBounds(String),
    UnknownEntry(K),
}

pub(crate) fn validate_targets<K: Clone + Ord, T: DropTarget<K>>(
    targets: &mut [T],
    known: impl Fn(&K) -> bool,
) -> Result<(), DropTargetError<K>> {
    if targets.len() > 32 {
        return Err(DropTargetError::TooManyTargets);
    }
    let mut ids = BTreeSet::new();
    let mut count = 0usize;
    for target in targets {
        if target.id().trim().is_empty() || target.id().len() > 256 {
            return Err(DropTargetError::InvalidId);
        }
        if !ids.insert(target.id().to_owned()) {
            return Err(DropTargetError::DuplicateId(target.id().into()));
        }
        let bounds = target.bounds();
        if !finite_point(bounds.min)
            || !finite_point(bounds.max)
            || !finite_point(bounds.size())
            || bounds.width() <= 0.
            || bounds.height() <= 0.
        {
            return Err(DropTargetError::InvalidBounds(target.id().into()));
        }
        count = count
            .checked_add(target.entries().len())
            .filter(|count| *count <= MAX_DRAG_ENTRIES)
            .ok_or(DropTargetError::TooManyAcceptedEntries)?;
        if let Some(entry) = target.entries().iter().find(|entry| !known(entry)) {
            return Err(DropTargetError::UnknownEntry(entry.clone()));
        }
        target.entries_mut().sort();
        target.entries_mut().dedup();
    }
    Ok(())
}

pub(crate) fn external_target<'a, K: Ord, T: DropTarget<K>>(
    targets: &'a [T],
    payload: &[K],
    position: Vec2,
    owner_bounds: Rect,
) -> Option<&'a str> {
    if !finite_point(position) || payload.is_empty() || contains(owner_bounds, position) {
        return None;
    }
    targets
        .iter()
        .find(|target| {
            contains(target.bounds(), position)
                && payload.len() <= target.entries().len()
                && payload
                    .iter()
                    .all(|key| target.entries().binary_search(key).is_ok())
        })
        .map(DropTarget::id)
}

pub(crate) fn finite_point(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn contains(bounds: Rect, point: Vec2) -> bool {
    point.x >= bounds.min.x
        && point.x <= bounds.max.x
        && point.y >= bounds.min.y
        && point.y <= bounds.max.y
}

pub(crate) fn preview_bounds(label: &str, count: usize, copy: bool, position: Vec2) -> Rect {
    let width = (label.chars().count() as f32 * 7.0
        + 38.0
        + if count > 1 { 24.0 } else { 0.0 }
        + if copy { 18.0 } else { 0.0 })
    .clamp(112.0, 280.0);
    let origin = position + Vec2::new(12.0, 12.0);
    Rect::from_min_max(origin, origin + Vec2::new(width, 28.0))
}

pub(crate) fn preview_descriptor(bounds: Rect) -> OverlayDescriptor {
    OverlayDescriptor {
        kind: OverlayKind::DragPreview,
        bounds,
        pointer_policy: OverlayPointerPolicy::PassThrough,
        dismiss_policy: OverlayDismissPolicy::MANUAL,
        focus_scope: false,
        portal: false,
        creates_stacking_context: false,
    }
}
