//! UI author projections. The controller exclusively owns document transactions.
#[path = "ui_widget_palette.rs"]
mod widget_palette;
use widget_palette::UiWidgetPalette;

use crate::author_preview::{LayoutPreview, PreviewGeneration};
use cell_icons::{IconRef, builtin};
use editor_ui_shared::input_intent as editor_input;
use eui::layout::LayoutSupport;
use eui::{
    DeclarativeError, EventContext, Renderer, StrokeStyle, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{AlignmentAxis, AlignmentChoice, AlignmentStrip, AnchorPresetPicker};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use ui_editor::{
    UiNodeId,
    layout_document::{
        LayoutBudget, LayoutDocument, StoredAlign, StoredAnchorAxis, StoredDockRegion,
        StoredDockSize, StoredItemLayout, StoredLength, StoredSlot,
    },
};

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum UiAuthorAction {
    Select(Option<UiNodeId>),
    SelectMany {
        primary: Option<UiNodeId>,
        nodes: Vec<UiNodeId>,
    },
    SetSlots {
        edits: Vec<(UiNodeId, StoredSlot)>,
        revision: u64,
        generation: Option<PreviewGeneration>,
    },
    DeleteMany {
        nodes: Vec<UiNodeId>,
        revision: u64,
    },
    SetProperty {
        node: UiNodeId,
        revision: u64,
        property: String,
        value: cell_semantics::SemanticValue,
    },
    Create {
        parent: UiNodeId,
        tag: String,
        revision: u64,
    },
    Clone {
        node: UiNodeId,
        revision: u64,
    },
    Reorder {
        node: UiNodeId,
        index: usize,
        revision: u64,
    },
    Reparent {
        node: UiNodeId,
        parent: UiNodeId,
        index: usize,
        revision: u64,
        reset_layout: bool,
    },
    Delete {
        node: UiNodeId,
        revision: u64,
    },
    Save {
        root: UiNodeId,
        revision: u64,
    },
    SetSlot {
        node: UiNodeId,
        revision: u64,
        generation: Option<PreviewGeneration>,
        slot: StoredSlot,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAuthorMode {
    Design,
    Preview,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiAuthorInputActions {
    /// The application routes author commands once using the actual focused surface.
    pub author_shortcuts_managed: bool,
    pub confirm: bool,
    pub cancel: bool,
    pub delete: bool,
    pub navigate_up: bool,
    pub navigate_down: bool,
    pub navigate_home: bool,
    pub navigate_end: bool,
}
#[derive(Clone, Copy)]
enum UiAuthorKeyAction {
    Confirm,
    Cancel,
    Delete,
    NavigateUp,
    NavigateDown,
    NavigateHome,
    NavigateEnd,
}
fn key_action(s: &State, event: &UiEvent, action: UiAuthorKeyAction) -> bool {
    let Some(key) = editor_input::key(event) else {
        return false;
    };
    let configured = match action {
        UiAuthorKeyAction::Confirm => s.input_actions.confirm,
        UiAuthorKeyAction::Cancel => s.input_actions.cancel,
        UiAuthorKeyAction::Delete => s.input_actions.delete,
        UiAuthorKeyAction::NavigateUp => s.input_actions.navigate_up,
        UiAuthorKeyAction::NavigateDown => s.input_actions.navigate_down,
        UiAuthorKeyAction::NavigateHome => s.input_actions.navigate_home,
        UiAuthorKeyAction::NavigateEnd => s.input_actions.navigate_end,
    };
    if configured {
        return true;
    }
    #[cfg(test)]
    return matches!(
        (action, key),
        (UiAuthorKeyAction::Confirm, editor_input::KeyIntent::Confirm)
            | (UiAuthorKeyAction::Cancel, editor_input::KeyIntent::Cancel)
            | (UiAuthorKeyAction::Delete, editor_input::KeyIntent::Delete)
            | (
                UiAuthorKeyAction::NavigateUp,
                editor_input::KeyIntent::NavigateUp
            )
            | (
                UiAuthorKeyAction::NavigateDown,
                editor_input::KeyIntent::NavigateDown
            )
            | (
                UiAuthorKeyAction::NavigateHome,
                editor_input::KeyIntent::NavigateHome
            )
            | (
                UiAuthorKeyAction::NavigateEnd,
                editor_input::KeyIntent::NavigateEnd
            )
    );
    #[cfg(not(test))]
    let _ = key;
    #[cfg(not(test))]
    false
}
struct State {
    document: Option<Arc<LayoutDocument>>,
    revision: u64,
    selected: Option<UiNodeId>,
    selected_nodes: Vec<UiNodeId>,
    read_only: bool,
    busy: bool,
    actions: Vec<UiAuthorAction>,
    mode: UiAuthorMode,
    preview: Option<LayoutPreview>,
    registry: WidgetFactoryRegistry,
    viewport: Vec2,
    pan: Vec2,
    pan_inertia: math::PanInertia,
    zoom: f32,
    error: Option<String>,
    host_error: Option<String>,
    preset_keep_rect: bool,
    palette: Vec<String>,
    epoch: u64,
    view_ids: Vec<WidgetId>,
    preview_pointer: Option<eui::PointerState>,
    preview_modifiers: eui::UiModifiers,
    preview_focused: bool,
    platform: eui::UiFrame,
    input_actions: UiAuthorInputActions,
    completions: Vec<eui::ClipboardCompletion>,
    canvas_origin: Vec2,
    canvas_bounds: Rect,
    font: eui::SharedFontAtlas,
    images: eui::SharedImageAtlas,
}
impl State {
    fn collect_platform(&mut self, mut frame: eui::UiFrame) {
        self.platform
            .clipboard_requests
            .append(&mut frame.clipboard_requests);
        self.platform
            .clipboard_reports
            .append(&mut frame.clipboard_reports);
        self.platform.cursor_icon = frame.cursor_icon.or(self.platform.cursor_icon);
        self.platform.ime_position = frame.ime_position;
        if frame.mesh_changed {
            self.epoch = self.epoch.wrapping_add(1);
        }
    }
}
#[derive(Clone)]
pub struct UiAuthorViews {
    state: Rc<RefCell<State>>,
}
impl Default for UiAuthorViews {
    fn default() -> Self {
        Self::new()
    }
}
impl UiAuthorViews {
    pub fn preview_label_text(&self, target: UiNodeId) -> Option<String> {
        let state = self.state.borrow();
        let node = state.document.as_ref()?.nodes.get(&target)?;
        let preview = state.preview.as_ref()?;
        let widget = preview.build_output().id(&node.name)?;
        preview.scene().with_widget(widget, |w| {
            w.as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .to_string()
        })
    }
    pub fn new() -> Self {
        let registry = WidgetFactoryRegistry::new();
        let palette = ui_editor::layout_document::author_widget_tags(&registry);
        Self {
            state: Rc::new(RefCell::new(State {
                document: None,
                revision: 0,
                selected: None,
                selected_nodes: vec![],
                read_only: false,
                busy: false,
                actions: vec![],
                mode: UiAuthorMode::Design,
                preview: None,
                registry,
                viewport: Vec2::new(800., 600.),
                pan: Vec2::new(24., 24.),
                pan_inertia: math::PanInertia::default(),
                zoom: 1.,
                error: None,
                host_error: None,
                preset_keep_rect: true,
                palette,
                epoch: 1,
                view_ids: vec![],
                preview_pointer: None,
                preview_modifiers: eui::UiModifiers::default(),
                preview_focused: false,
                platform: eui::UiFrame::default(),
                input_actions: UiAuthorInputActions::default(),
                completions: vec![],
                canvas_origin: Vec2::ZERO,
                canvas_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                font: Rc::new(RefCell::new(eui::FontAtlas::default())),
                images: Rc::new(RefCell::new(eui::UiTextureAtlas::default())),
            })),
        }
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(AuthorView::new(Kind::Canvas, self.state.clone()))
    }

    pub fn canvas_toolbar_widget(&self) -> eui::WidgetRef {
        Box::new(AuthorView::new(Kind::Toolbar, self.state.clone()))
    }

    pub fn is_design_mode(&self) -> bool {
        self.state.borrow().mode == UiAuthorMode::Design
    }

    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().view_ids.iter().copied().find(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| matches!(view.kind, Kind::Canvas))
                })
                .unwrap_or(false)
        })
    }

    /// Active transient author interactions take precedence over idle selection commands.
    pub fn has_active_edit(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| view.field.is_some() || view.drag.is_some())
                })
                .unwrap_or(false)
        })
    }

    pub fn begin_rename(&self, scene: &mut eui::UiScene) -> bool {
        let ids = {
            let state = self.state.borrow();
            if state.mode != UiAuthorMode::Design
                || state.read_only
                || state.busy
                || state.selected_nodes.len() != 1
            {
                return false;
            }
            state.view_ids.clone()
        };
        for id in ids {
            let focus = scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let view = widget.as_any_mut().downcast_mut::<AuthorView>()?;
                    if !matches!(view.kind, Kind::Inspector) {
                        return None;
                    }
                    let shared = view.state.clone();
                    let mut state = shared.borrow_mut();
                    let row = inspector_fields(&state)
                        .iter()
                        .position(|(name, _)| name == "名称")?;
                    view.reveal_row(row);
                    view.activate_field(&mut state, row);
                    view.local_dirty = true;
                    view.field.as_ref().map(|_| view.field_input.id())
                })
                .flatten();
            if let Some(focus) = focus {
                scene.request_focus(focus);
                return true;
            }
        }
        false
    }

    pub fn set_input_actions(&self, actions: UiAuthorInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// Returns whether a screen-space point belongs to the design canvas.
    pub fn canvas_point_available(&self, point: Vec2) -> bool {
        let s = self.state.borrow();
        s.mode == UiAuthorMode::Design
            && s.canvas_bounds.min.x <= point.x
            && point.x < s.canvas_bounds.max.x
            && s.canvas_bounds.min.y <= point.y
            && point.y < s.canvas_bounds.max.y
    }

    /// Apply a pinch zoom around the screen-space pointer while preserving its document point.
    pub fn zoom_canvas_at(&self, point: Vec2, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let mut s = self.state.borrow_mut();
        if s.mode != UiAuthorMode::Design
            || s.canvas_bounds.min.x > point.x
            || point.x >= s.canvas_bounds.max.x
            || s.canvas_bounds.min.y > point.y
            || point.y >= s.canvas_bounds.max.y
        {
            return false;
        }
        let old_zoom = s.zoom;
        let new_zoom = (old_zoom * factor).clamp(0.25, 4.0);
        if (new_zoom - old_zoom).abs() <= f32::EPSILON {
            return false;
        }
        let local = point - s.canvas_origin;
        let document_point = (local - s.pan) / old_zoom;
        s.zoom = new_zoom;
        s.pan = local - document_point * new_zoom;
        s.pan_inertia.cancel();
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    /// Advances release motion for the design canvas. Returns whether another frame is needed.
    pub fn tick_pan_inertia(&self, delta_seconds: f32) -> bool {
        let mut s = self.state.borrow_mut();
        if s.mode != UiAuthorMode::Design {
            s.pan_inertia.cancel();
            return false;
        }
        let delta = s.pan_inertia.advance(delta_seconds);
        if delta == Vec2::ZERO {
            return s.pan_inertia.is_active();
        }
        s.pan += delta;
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.state.borrow().pan_inertia.is_active()
    }

    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        let focused = scene.focused_widget();
        for id in ids {
            let focus_owner = scene
                .with_widget_mut(*id, |widget| {
                    let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>() else {
                        return false;
                    };
                    if matches!(view.kind, Kind::Canvas | Kind::Toolbar)
                        || Rc::ptr_eq(&view.state, &self.state)
                    {
                        return false;
                    }
                    let focus_owner = focused == Some(view.field_input.id())
                        || view
                            .palette_controls
                            .as_ref()
                            .is_some_and(|palette| focused == Some(palette.input_id()));
                    view.cancel_field();
                    view.state.borrow_mut().view_ids.retain(|entry| entry != id);
                    let bounds = view.bounds;
                    let mut replacement = AuthorView::new(view.kind, self.state.clone());
                    let generated_id = replacement.id;
                    replacement.id = *id;
                    replacement.bounds = bounds;
                    {
                        let mut state = self.state.borrow_mut();
                        state
                            .view_ids
                            .retain(|entry| *entry != generated_id && entry != id);
                        state.view_ids.push(*id);
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                    *view = replacement;
                    focus_owner
                })
                .unwrap_or(false);
            if focus_owner {
                scene.request_focus(*id);
            }
        }
    }

    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("UiAuthorHierarchy", Kind::Hierarchy),
            ("UiAuthorPalette", Kind::Palette),
            ("UiAuthorCanvas", Kind::Canvas),
            ("UiAuthorToolbar", Kind::Toolbar),
            ("UiAuthorInspector", Kind::Inspector),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(AuthorView::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn apply_font_receipt(&self, receipt: &crate::UiFontReceipt) -> bool {
        let mut s = self.state.borrow_mut();
        if s.revision == receipt.after_revision
            && s.document
                .as_ref()
                .is_some_and(|doc| receipt.patch.is_applied_to(doc))
        {
            return true;
        }
        if s.revision != receipt.before_revision {
            return false;
        }
        let Some(document) = s.document.take() else {
            return false;
        };
        if receipt.patch.validate(&document).is_err() {
            s.document = Some(document);
            return false;
        }
        let result = s
            .preview
            .as_mut()
            .ok_or_else(|| "missing preview".to_owned())
            .and_then(|preview| {
                preview
                    .apply_label_font_patch(
                        &document,
                        &receipt.patch,
                        receipt.before_revision,
                        receipt.after_revision,
                    )
                    .map_err(|e| e.to_string())
            });
        if result.is_err() {
            s.document = Some(document);
            return false;
        }
        let mut document = document;
        receipt
            .patch
            .apply(Arc::make_mut(&mut document))
            .expect("validated font patch");
        s.document = Some(document);
        s.revision = receipt.after_revision;
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub fn set_document(&self, document: Option<Arc<LayoutDocument>>, revision: u64) {
        let mut s = self.state.borrow_mut();
        if s.revision == revision
            && match (&s.document, &document) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return;
        }
        s.epoch = s.epoch.wrapping_add(1);
        s.preview = None;
        s.pan_inertia.cancel();
        s.preview_focused = false;
        s.preview_pointer = None;
        s.preview_modifiers = eui::UiModifiers::default();
        s.platform = eui::UiFrame::default();
        s.completions.clear();
        s.error = None;
        if let Some(doc) = &document {
            match LayoutPreview::build_with_shared_resources(
                doc,
                revision,
                &s.registry,
                LayoutBudget::default(),
                s.font.clone(),
                s.images.clone(),
            ) {
                Ok(mut p) => {
                    if let Err(e) = p.arrange(s.viewport) {
                        s.error = Some(e.to_string());
                    }
                    s.preview = Some(p);
                }
                Err(e) => s.error = Some(e.to_string()),
            }
        }
        s.document = document;
        s.revision = revision;
        if s.selected.is_some_and(|id| {
            !s.document
                .as_ref()
                .is_some_and(|d| d.nodes.contains_key(&id))
        }) {
            s.selected = None;
        }
        let document = s.document.clone();
        s.selected_nodes.retain(|id| {
            document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(id))
        });
        if s.selected.is_none() {
            s.selected = s.selected_nodes.first().copied();
        }
    }
    /// Share measurement and rendering resources with the containing Workbench scene.
    pub fn set_resources(&self, font: eui::SharedFontAtlas, images: eui::SharedImageAtlas) {
        let mut s = self.state.borrow_mut();
        if Rc::ptr_eq(&s.font, &font) && Rc::ptr_eq(&s.images, &images) {
            return;
        }
        s.font = font;
        s.images = images;
        s.platform = eui::UiFrame::default();
        s.completions.clear();
        s.epoch = s.epoch.wrapping_add(1);
        if let Some(doc) = s.document.clone() {
            match LayoutPreview::build_with_shared_resources(
                &doc,
                s.revision,
                &s.registry,
                LayoutBudget::default(),
                s.font.clone(),
                s.images.clone(),
            ) {
                Ok(mut preview) => {
                    if let Err(error) = preview.arrange(s.viewport) {
                        s.error = Some(error.to_string());
                    }
                    s.preview = Some(preview);
                }
                Err(error) => {
                    s.preview = None;
                    s.error = Some(error.to_string());
                }
            }
        }
    }
    #[allow(dead_code)]
    pub fn set_selection(&self, selected: Option<UiNodeId>) {
        self.set_selections(selected, selected.into_iter().collect());
    }
    pub fn set_selections(&self, primary: Option<UiNodeId>, mut nodes: Vec<UiNodeId>) {
        nodes.sort();
        nodes.dedup();
        let mut s = self.state.borrow_mut();
        if s.selected != primary || s.selected_nodes != nodes {
            s.selected = primary;
            s.selected_nodes = nodes;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_read_only(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.read_only != value {
            s.read_only = value;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_busy(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.busy != value {
            s.busy = value;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    /// Notify the retained host after external snapshot changes. UiScene intentionally
    /// skips tree traversal on idle frames, so shared-state mutations need this bridge.
    /// Clean projections never enter the mutable visitor and keep the host cache intact.
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>() {
                        view.cancel_stale_field();
                    }
                });
            }
        }
    }
    pub fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        let s = self.state.borrow();
        if s.mode != UiAuthorMode::Preview || !s.preview_focused {
            return None;
        }
        let scene = s.preview.as_ref()?.scene();
        scene
            .clipboard_offer()
            .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
    }
    pub fn complete_clipboard(&self, completion: eui::ClipboardCompletion) -> bool {
        let mut s = self.state.borrow_mut();
        if !s
            .preview
            .as_ref()
            .is_some_and(|p| p.scene().clipboard_session() == completion.session)
        {
            return false;
        }
        s.completions.push(completion);
        true
    }
    /// Drain platform effects after all outer focus and input changes. Runtime user
    /// actions deliberately remain inside the preview, never entering project dispatch.
    pub fn merge_platform_frame(&self, frame: &mut eui::UiFrame) {
        let mut s = self.state.borrow_mut();
        let epoch_before = s.epoch;
        let completions = std::mem::take(&mut s.completions);
        let viewport = s.viewport;
        let active = s.preview_focused && s.mode == UiAuthorMode::Preview;
        if let Some(preview) = s.preview.as_mut() {
            if !completions.is_empty() {
                preview.with_scene_mut(|scene| {
                    for completion in completions {
                        scene.complete_clipboard(completion);
                    }
                });
                if let Ok(inner) = preview.update(
                    viewport,
                    eui::UiInput {
                        window_focused: Some(active),
                        ..Default::default()
                    },
                ) {
                    s.collect_platform(inner);
                }
            }
        }
        // A completion can change the inner mesh after the outer paint. Schedule
        // one follow-up render; the retained epoch returns to clean afterwards.
        frame.animations_active |= s.epoch != epoch_before;
        frame
            .clipboard_requests
            .append(&mut s.platform.clipboard_requests);
        frame
            .clipboard_reports
            .append(&mut s.platform.clipboard_reports);
        if active {
            if let Some(cursor) = s.platform.cursor_icon {
                frame.cursor_icon = Some(cursor);
            }
            frame.ime_position = s
                .platform
                .ime_position
                .map(|point| s.canvas_origin + s.pan + point * s.zoom);
        }
    }
    pub fn drain_actions(&self) -> Vec<UiAuthorAction> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
    pub fn geometry_generation(&self) -> Option<PreviewGeneration> {
        self.state
            .borrow()
            .preview
            .as_ref()?
            .geometry()
            .map(|g| g.generation)
    }
    pub fn set_error(&self, error: Option<String>) {
        let mut s = self.state.borrow_mut();
        if s.host_error != error {
            s.host_error = error;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Hierarchy,
    Palette,
    Canvas,
    Toolbar,
    Inspector,
}
struct Drag {
    node: UiNodeId,
    revision: u64,
    generation: PreviewGeneration,
    view_pan: Vec2,
    view_zoom: f32,
    start: Vec2,
    bounds: Rect,
    slot: StoredSlot,
    current: StoredSlot,
    resize: bool,
    group: Vec<(UiNodeId, StoredSlot)>,
    group_current: Vec<(UiNodeId, StoredSlot)>,
    selection: Vec<UiNodeId>,
}
struct AuthorView {
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    drag: Option<Drag>,
    field: Option<String>,
    field_input: eui::TextInput,
    palette_controls: Option<UiWidgetPalette>,
    scroll: f32,
    keyboard_row: usize,
    keyboard_revision: Option<u64>,
    field_lease: Option<(UiNodeId, u64)>,
    field_geometry: Option<PreviewGeneration>,
    field_selection: Vec<UiNodeId>,
    preset_popup: Option<(usize, u64, Vec<UiNodeId>)>,
    transient: Option<LayoutPreview>,
    transient_revision: Option<u64>,
    painted_epoch: u64,
    local_dirty: bool,
}
const CANVAS_RULER_SIZE: f32 = 24.0;

fn canvas_grid_step(zoom: f32) -> f32 {
    let zoom = zoom.clamp(0.05, 8.0);
    let target_world = 24.0 / zoom;
    let exponent = target_world.log10().floor();
    let base = 10.0_f32.powf(exponent);
    let normalized = target_world / base;
    let factor = if normalized < 1.5 {
        1.0
    } else if normalized < 3.5 {
        2.0
    } else if normalized < 7.5 {
        5.0
    } else {
        10.0
    };
    (base * factor).max(0.001)
}

fn canvas_ruler_value(value: f32) -> String {
    if value.abs() < 0.0001 {
        return "0".into();
    }
    if value.fract().abs() < 0.0001 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn author_widget_icon(tag: &str) -> IconRef {
    match tag {
        "Canvas" | "CanvasPanel" => builtin::widgets::CANVAS,
        "Frame" | "AnchorPanel" | "FrameContainer" | "OverlayPanel" | "SizeBox" | "Visibility"
        | "Panel" | "DockPanel" | "GridPanel" | "UniformGridPanel" => builtin::widgets::PANEL,
        "VBox" | "VerticalBox" => builtin::widgets::VBOX,
        "HBox" | "HorizontalBox" => builtin::widgets::HBOX,
        "Label" | "Text" | "Typography" => builtin::widgets::LABEL,
        "Button" => builtin::widgets::BUTTON,
        "TextInput" => builtin::widgets::TEXT_INPUT,
        "Slider" => builtin::widgets::SLIDER,
        _ => builtin::editor::NODE,
    }
}

impl AuthorView {
    fn hierarchy_row_icons(&self, state: &State) -> Vec<IconRef> {
        if matches!(self.kind, Kind::Palette) {
            return state
                .palette
                .iter()
                .map(|tag| author_widget_icon(tag))
                .collect();
        }
        if !matches!(self.kind, Kind::Hierarchy) {
            return Vec::new();
        }
        let mut icons = self
            .rows(state)
            .iter()
            .map(|(_, id)| {
                id.and_then(|id| state.document.as_ref()?.nodes.get(&id))
                    .map(|node| author_widget_icon(&node.tag))
                    .unwrap_or(builtin::editor::NODE)
            })
            .collect::<Vec<_>>();
        icons.extend([
            builtin::actions::COPY,
            builtin::navigation::UP,
            builtin::navigation::CHEVRON_DOWN,
        ]);

        icons
    }

    fn row_icon_bounds(&self, index: usize) -> Rect {
        let min = self.bounds.min + Vec2::new(12., 43. + index as f32 * 26. - self.scroll);
        Rect::from_min_max(min, min + Vec2::splat(16.))
    }

    fn toolbar_rect(&self, index: usize) -> Rect {
        let width = self.bounds.width().max(0.);
        let (start, end) = if width < 420. {
            (index as f32 * width / 6., (index + 1) as f32 * width / 6.)
        } else {
            let positions = [0., 56., 112., 172., 204., 236., width];
            (positions[index], positions[index + 1])
        };
        Rect::from_min_max(
            self.bounds.min + Vec2::new(start, 0.),
            self.bounds.min + Vec2::new(end, self.bounds.height()),
        )
    }
    fn toolbar_icon(&self, index: usize) -> IconRef {
        [
            builtin::editor::SELECT,
            builtin::editor::PREVIEW,
            builtin::actions::SAVE,
            builtin::navigation::ZOOM_OUT,
            builtin::navigation::ZOOM_IN,
            builtin::editor::DESKTOP,
        ][index]
            .clone()
    }
    fn toolbar_icon_rect(&self, index: usize) -> Rect {
        let cell = self.toolbar_rect(index);
        let x = if self.bounds.width() < 420. || matches!(index, 3 | 4) {
            (cell.width() - 16.) * 0.5
        } else {
            4.
        };
        let min = cell.min + Vec2::new(x.max(0.), ((cell.height() - 16.) * 0.5).max(0.));
        Rect::from_min_max(min, min + Vec2::splat(16.))
    }
    fn clear_preview_interaction(s: &mut State) {
        s.preview_focused = false;
        s.preview_pointer = None;
        s.preview_modifiers = eui::UiModifiers::default();
        let viewport = s.viewport;
        let frame = s.preview.as_mut().and_then(|preview| {
            preview
                .update(
                    viewport,
                    eui::UiInput {
                        window_focused: Some(false),
                        ..Default::default()
                    },
                )
                .ok()
        });
        if let Some(frame) = frame {
            s.collect_platform(frame);
        }
    }
    fn activate_toolbar(s: &mut State, index: usize) {
        match index {
            0 => {
                s.mode = UiAuthorMode::Design;
                s.pan_inertia.cancel();
                Self::clear_preview_interaction(s);
                if let Some(preview) = &mut s.preview {
                    preview.reset_clipboard_session();
                }
            }
            1 => {
                s.mode = UiAuthorMode::Preview;
                s.pan_inertia.cancel();
                Self::clear_preview_interaction(s);
            }
            2 => {
                if !s.read_only && !s.busy {
                    if let Some(root) = s.document.as_ref().map(|d| d.root) {
                        let revision = s.revision;
                        s.actions.push(UiAuthorAction::Save { root, revision });
                    }
                }
            }
            3 => {
                s.pan_inertia.cancel();
                s.zoom = (s.zoom / 1.25).max(0.25);
            }
            4 => {
                s.pan_inertia.cancel();
                s.zoom = (s.zoom * 1.25).min(4.);
            }
            5 => cycle_viewport(s),
            _ => {}
        }
        s.epoch = s.epoch.wrapping_add(1);
    }
    fn header_icons(&self) -> Vec<(IconRef, Rect)> {
        let placements = match self.kind {
            Kind::Canvas => Vec::new(),
            Kind::Toolbar => {
                return (0..6)
                    .map(|index| (self.toolbar_icon(index), self.toolbar_icon_rect(index)))
                    .collect();
            }
            Kind::Hierarchy => vec![(builtin::editor::UI_HIERARCHY, 12.)],
            Kind::Palette => vec![(builtin::editor::NODE_ADD, 12.)],
            Kind::Inspector => vec![(builtin::editor::PROPERTIES, 12.)],
        };
        placements
            .into_iter()
            .map(|(icon, x)| {
                let min = self.bounds.min + Vec2::new(x, 9.);
                (icon, Rect::from_min_max(min, min + Vec2::splat(16.)))
            })
            .collect()
    }
    fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        let id = WidgetId::new_v4();
        state.borrow_mut().view_ids.push(id);
        let mut field_input = eui::TextInput::new();
        field_input.set_enabled(false);
        field_input.style_mut().min_size = Vec2::new(20., 24.);
        field_input.style_mut().padding = Vec2::new(4.0, 2.0);
        field_input.style_mut().font_size = 13.0;
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state: state.clone(),
            drag: None,
            field: None,
            field_input,
            palette_controls: matches!(kind, Kind::Palette)
                .then(|| UiWidgetPalette::new(state.clone())),
            field_lease: None,
            field_geometry: None,
            field_selection: vec![],
            preset_popup: None,
            transient: None,
            transient_revision: None,
            painted_epoch: 0,
            local_dirty: true,
            scroll: 0.,
            keyboard_row: 0,
            keyboard_revision: None,
        }
    }
    fn begin_field(&mut self, s: &mut State, row: usize, ctx: &mut EventContext<'_>) {
        self.activate_field(s, row);
        ctx.request_layout();
        if self.field.is_some() {
            ctx.request_focus_for(self.field_input.id());
        }
    }
    fn preset_popup_bounds(&self, row: usize) -> Rect {
        let y = self.bounds.min.y + 42. + row as f32 * 26. - self.scroll;
        let source = Rect::from_min_max(
            Vec2::new(self.bounds.min.x + 4., y - 3.),
            Vec2::new(self.bounds.max.x - 4., y + 22.),
        );
        AnchorPresetPicker::bounds(source, self.bounds)
    }
    fn activate_field(&mut self, s: &mut State, row: usize) {
        self.keyboard_row = row;
        self.field = inspector_fields(s)
            .get(row as usize)
            .cloned()
            .map(|(k, _)| k);
        if self.field.as_ref().is_some_and(|key| key == "预设模式") {
            s.preset_keep_rect = !s.preset_keep_rect;
            self.field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if self.field.as_ref().is_some_and(|key| {
            matches!(key.as_str(), "布局工具" | "移入规则") || key.starts_with("Slot（")
        }) {
            self.field = None;
        }
        self.field_lease = s.selected.map(|id| (id, s.revision));
        self.field_geometry = s
            .preview
            .as_ref()
            .and_then(|p| p.geometry())
            .map(|g| g.generation);
        self.field_selection = s.selected_nodes.clone();
        if let Some(key) = &self.field {
            let value = inspector_fields(s)
                .into_iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_default();
            self.field_input.update_interaction(eui::EventState {
                focus: self.field_input.is_focused(),
                text_edit: Some(eui::TextEditState {
                    preedit: Some(String::new()),
                    ..Default::default()
                }),
                ..Default::default()
            });
            self.field_input.set_text(value);
            self.field_input.select_all();
            self.field_input.set_enabled(true);
            let y = self.bounds.min.y + 39. + row as f32 * 26. - self.scroll;
            self.field_input.layout(
                Vec2::new(self.bounds.min.x + 102., y),
                Vec2::new((self.bounds.size().x - 110.).max(0.), 24.),
            );
        } else {
            self.field_input.set_enabled(false);
        }
    }
    fn reveal_row(&mut self, row: usize) {
        let top = 42. + row as f32 * 26.;
        let available = self.bounds.height().max(68.);
        if top - self.scroll < 42. {
            self.scroll = top - 42.;
        }
        if top + 26. - self.scroll > available {
            self.scroll = top + 26. - available;
        }
        self.local_dirty = true;
    }
    fn cancel_field(&mut self) {
        self.keyboard_revision = None;
        self.field = None;
        self.field_lease = None;
        self.field_input
            .update_interaction(eui::EventState::default());
        self.field_input.set_enabled(false);
        self.field_input.set_text("");
        self.field_input.layout(self.bounds.min, Vec2::ZERO);
        self.local_dirty = true;
    }
    fn cancel_stale_field(&mut self) {
        let stale = {
            let s = self.state.borrow();
            self.field_lease.is_some_and(|(node, rev)| {
                s.selected != Some(node)
                    || s.revision != rev
                    || s.selected_nodes != self.field_selection
                    || s.read_only
                    || s.busy
            })
        };
        if stale {
            self.cancel_field();
        }
    }
    fn arrange_field(&mut self) {
        let row = self.field.as_ref().and_then(|key| {
            inspector_fields(&self.state.borrow())
                .iter()
                .position(|(k, _)| k == key)
        });
        if let Some(row) = row {
            let y = self.bounds.min.y + 39. + row as f32 * 26. - self.scroll;
            let origin = Vec2::new(self.bounds.min.x + 102., y);
            let size = Vec2::new((self.bounds.size().x - 110.).max(0.), 24.);
            self.field_input
                .arrange_in_slot(Rect::from_min_max(origin, origin + size));
        } else {
            self.field_input.layout(self.bounds.min, Vec2::ZERO);
        }
    }
    fn rows(&self, s: &State) -> Vec<(String, Option<UiNodeId>)> {
        let mut rows = vec![];
        if let Some(d) = &s.document {
            fn walk(
                d: &LayoutDocument,
                id: UiNodeId,
                depth: usize,
                rows: &mut Vec<(String, Option<UiNodeId>)>,
            ) {
                if let Some(n) = d.nodes.get(&id) {
                    rows.push((
                        format!("{}{} · {}", "  ".repeat(depth), n.name, n.tag),
                        Some(id),
                    ));
                    for c in &n.children {
                        walk(d, c.child, depth + 1, rows);
                    }
                }
            }
            walk(d, d.root, 0, &mut rows);
        }
        rows
    }
    fn point(&self, p: Vec2, s: &State) -> Vec2 {
        (p - self.bounds.min - s.pan) / s.zoom
    }
    fn is_layout_container(tag: &str) -> bool {
        matches!(
            tag,
            "AnchorPanel"
                | "OverlayPanel"
                | "HBox"
                | "VBox"
                | "GridPanel"
                | "UniformGridPanel"
                | "DockPanel"
                | "WrapBox"
                | "Panel"
        )
    }
    fn draw_dashed_segment(r: &mut Renderer, start: Vec2, end: Vec2, color: Color32) {
        let delta = end - start;
        let length = delta.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return;
        }
        let direction = delta / length;
        let mut offset = 0.0;
        while offset < length && offset < 4096.0 {
            let dash_end = (offset + 6.0).min(length);
            r.draw_polyline_aa(
                &[start + direction * offset, start + direction * dash_end],
                StrokeStyle::new(color, 1.0),
            );
            offset += 10.0;
        }
    }
    fn draw_dashed_rect(r: &mut Renderer, bounds: Rect, color: Color32) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        Self::draw_dashed_segment(r, bounds.min, Vec2::new(bounds.max.x, bounds.min.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.max.x, bounds.min.y), bounds.max, color);
        Self::draw_dashed_segment(r, bounds.max, Vec2::new(bounds.min.x, bounds.max.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.min.x, bounds.max.y), bounds.min, color);
    }
    fn render_canvas_grid(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom.max(0.001);
        let step = canvas_grid_step(zoom);
        let world_min = Vec2::new(-s.pan.x / zoom, -s.pan.y / zoom);
        let world_max = Vec2::new(
            (viewport.width() - s.pan.x) / zoom,
            (viewport.height() - s.pan.y) / zoom,
        );
        let first_x = (world_min.x / step).floor() - 1.0;
        let first_y = (world_min.y / step).floor() - 1.0;
        let count_x = ((world_max.x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let count_y = ((world_max.y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let origin = viewport.min + s.pan;
        let minor = Color32::from_rgb(46, 53, 64).with_alpha(120);
        let major = Color32::from_rgb(66, 77, 93).with_alpha(170);
        let axis = Color32::from_rgb(71, 124, 169).with_alpha(190);
        r.push_clip(viewport);
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let width = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - width * 0.5, viewport.min.y),
                    Vec2::new(x + width * 0.5, viewport.max.y),
                ),
                Some(color),
                None,
            );
        }
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let height = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(viewport.min.x, y - height * 0.5),
                    Vec2::new(viewport.max.x, y + height * 0.5),
                ),
                Some(color),
                None,
            );
        }
        r.pop_clip();
    }
    fn render_canvas_rulers(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom.max(0.001);
        let step = canvas_grid_step(zoom);
        let origin = viewport.min + s.pan;
        let top = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
        );
        let left = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
        );
        let ruler_fill = Color32::from_rgb(31, 35, 43);
        let ruler_line = Color32::from_rgb(76, 87, 103).with_alpha(180);
        let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
        let text = Color32::from_rgb(160, 171, 188);
        r.push_clip(viewport);
        r.draw_rect(top, Some(ruler_fill), None);
        r.draw_rect(left, Some(ruler_fill), None);
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x, viewport.min.y + CANVAS_RULER_SIZE - 1.0),
                Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
            ),
            Some(ruler_line),
            None,
        );
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE - 1.0, viewport.min.y),
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
            ),
            Some(ruler_line),
            None,
        );
        let world_min_x = (-s.pan.x + CANVAS_RULER_SIZE) / zoom;
        let world_max_x = (viewport.width() - s.pan.x) / zoom;
        let first_x = (world_min_x / step).floor() - 1.0;
        let count_x = ((world_max_x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            if x < viewport.min.x + CANVAS_RULER_SIZE || x > viewport.max.x {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - 0.5, top.max.y - length),
                    Vec2::new(x + 0.5, top.max.y),
                ),
                Some(tick),
                None,
            );
            if is_major && x + 3.0 < viewport.max.x {
                r.draw_text(
                    Vec2::new(x + 3.0, viewport.min.y + 4.0),
                    &canvas_ruler_value(grid_index * step),
                    text,
                    9.0,
                    Some(44.0),
                );
            }
        }
        let world_min_y = (-s.pan.y + CANVAS_RULER_SIZE) / zoom;
        let world_max_y = (viewport.height() - s.pan.y) / zoom;
        let first_y = (world_min_y / step).floor() - 1.0;
        let count_y = ((world_max_y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            if y < viewport.min.y + CANVAS_RULER_SIZE || y > viewport.max.y {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left.max.x - length, y - 0.5),
                    Vec2::new(left.max.x, y + 0.5),
                ),
                Some(tick),
                None,
            );
            if is_major && y + 12.0 < viewport.max.y {
                r.draw_text(
                    Vec2::new(viewport.min.x + 4.0, y + 2.0),
                    &canvas_ruler_value(grid_index * step),
                    text,
                    9.0,
                    Some(CANVAS_RULER_SIZE - 6.0),
                );
            }
        }
        r.pop_clip();
    }
    fn select(s: &mut State, id: Option<UiNodeId>, modifiers: eui::UiModifiers) {
        let mut nodes = s.selected_nodes.clone();
        if let Some(id) = id {
            if modifiers.control || modifiers.command {
                if nodes.contains(&id) {
                    nodes.retain(|node| *node != id);
                } else {
                    nodes.push(id);
                }
            } else if modifiers.shift {
                if !nodes.contains(&id) {
                    nodes.push(id);
                }
            } else if !nodes.contains(&id) {
                nodes = vec![id];
            }
        } else {
            nodes.clear();
        }
        nodes.sort();
        nodes.dedup();
        let primary = id
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.first().copied());
        s.selected = primary;
        s.selected_nodes = nodes.clone();
        s.actions
            .push(UiAuthorAction::SelectMany { primary, nodes });
    }
    fn valid_drag(s: &State, d: &Drag) -> bool {
        s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == d.revision
            && s.pan == d.view_pan
            && s.zoom == d.view_zoom
            && s.selected == Some(d.node)
            && s.selected_nodes == d.selection
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&d.node))
            && s.preview
                .as_ref()
                .and_then(|p| p.geometry())
                .is_some_and(|g| g.generation == d.generation)
    }
    fn clear_transient(&mut self) {
        self.transient = None;
        self.transient_revision = None;
    }
}
fn selected_move_roots(s: &State) -> Vec<(UiNodeId, StoredSlot)> {
    let Some(doc) = &s.document else {
        return vec![];
    };
    s.selected_nodes
        .iter()
        .filter(|id| {
            let mut parent = doc.parent_of(**id);
            while let Some(p) = parent {
                if s.selected_nodes.contains(&p) {
                    return false;
                }
                parent = doc.parent_of(p);
            }
            true
        })
        .map(|id| doc.layout(*id).copied().map(|slot| (*id, slot)))
        .collect::<Option<Vec<_>>>()
        .filter(|edits| {
            edits
                .iter()
                .all(|(_, slot)| matches!(slot, StoredSlot::Anchor { .. }))
                || s.selected_nodes.len() == 1
        })
        .unwrap_or_default()
}
fn translated_slot(mut slot: StoredSlot, delta: Vec2) -> StoredSlot {
    if let StoredSlot::Anchor { x, y, .. } = &mut slot {
        for (axis, distance) in [(x, delta.x), (y, delta.y)] {
            match axis {
                StoredAnchorAxis::Point { offset, .. } => *offset += distance,
                StoredAnchorAxis::Stretch {
                    start_inset,
                    end_inset,
                    ..
                } => {
                    *start_inset += distance;
                    *end_inset -= distance;
                }
            }
        }
    }
    slot
}
/// Viewport dimensions belong to the viewing host, never to the author document.
fn cycle_viewport(s: &mut State) {
    let presets = [
        Vec2::new(800., 600.),
        Vec2::new(1024., 768.),
        Vec2::new(390., 844.),
    ];
    let index = presets
        .iter()
        .position(|v| *v == s.viewport)
        .map_or(0, |i| (i + 1) % presets.len());
    let viewport = presets[index];
    if let Some(p) = &mut s.preview {
        if let Err(error) = p.update(
            viewport,
            eui::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        ) {
            s.error = Some(error.to_string());
            return;
        }
    }
    s.viewport = viewport;
    s.preview_pointer = None;
    s.epoch = s.epoch.wrapping_add(1);
}
fn palette_command(s: &State, index: usize) -> Option<UiAuthorAction> {
    if s.read_only || s.busy {
        return None;
    }
    let document = s.document.as_ref()?;
    let parent = s.selected.unwrap_or(document.root);
    document.nodes.get(&parent)?;
    Some(UiAuthorAction::Create {
        parent,
        tag: s.palette.get(index)?.clone(),
        revision: s.revision,
    })
}

const AUTHOR_COMMANDS: [&str; 3] = ["复制选中节点", "上移节点", "下移节点"];
fn hierarchy_command(s: &State, command: usize) -> Option<UiAuthorAction> {
    if s.read_only || s.busy || s.selected_nodes.len() != 1 {
        return None;
    }
    let node = s.selected?;
    let doc = s.document.as_ref()?;
    let parent = doc.parent_of(node)?;
    let siblings = &doc.nodes.get(&parent)?.children;
    let old = siblings.iter().position(|link| link.child == node)?;
    let revision = s.revision;
    match command {
        0 => Some(UiAuthorAction::Clone { node, revision }),
        1 if old > 0 => Some(UiAuthorAction::Reorder {
            node,
            index: old - 1,
            revision,
        }),
        2 if old + 1 < siblings.len() => Some(UiAuthorAction::Reorder {
            node,
            index: old + 1,
            revision,
        }),
        _ => None,
    }
}
fn reparent_command(s: &State, name: &str) -> Result<UiAuthorAction, String> {
    if s.read_only || s.busy || s.selected_nodes.len() != 1 {
        return Err("仅可在可写状态移动一个选中节点".into());
    }
    let node = s.selected.ok_or("未选择节点")?;
    let doc = s.document.as_ref().ok_or("未打开文档")?;
    let matches: Vec<_> = doc
        .nodes
        .values()
        .filter(|n| n.name == name.trim())
        .collect();
    let [parent] = matches.as_slice() else {
        return Err("父容器名称必须唯一且存在".into());
    };
    if s.registry
        .descriptor(&parent.tag)
        .is_none_or(|d| d.child_policy == eui::WidgetChildPolicy::None)
    {
        return Err("目标不是可接收子节点的容器".into());
    }
    if doc.parent_of(node) == Some(parent.id) {
        return Err("目标已经是当前父容器".into());
    }
    let index = parent.children.len();
    let mut draft = (**doc).clone();
    draft
        .reparent(
            node,
            parent.id,
            index,
            ui_editor::layout_document::ReparentLayout::Reset,
            &s.registry,
            LayoutBudget::default(),
        )
        .map_err(|e| e.to_string())?;
    Ok(UiAuthorAction::Reparent {
        node,
        parent: parent.id,
        index,
        revision: s.revision,
        reset_layout: true,
    })
}
fn inspector_fields(s: &State) -> Vec<(String, String)> {
    let Some(node) = s
        .selected
        .and_then(|id| s.document.as_ref()?.nodes.get(&id))
    else {
        return vec![];
    };
    let mut rows = vec![
        ("名称".into(), node.name.clone()),
        ("文本".into(), node.text.clone()),
        (
            "可见".into(),
            if node.visible { "true" } else { "false" }.into(),
        ),
    ];
    if s.selected_nodes.len() > 1 {
        rows.clear();
    } else {
        if let Some(parent) = s
            .document
            .as_ref()
            .and_then(|d| d.parent_of(node.id))
            .and_then(|id| s.document.as_ref()?.nodes.get(&id))
        {
            rows.push(("父容器".into(), parent.name.clone()));
            rows.push(("移入规则".into(), "唯一名称 · 重置布局".into()));
        }
        if matches!(node.tag.as_str(), "GridPanel" | "UniformGridPanel") {
            rows.push((
                "单元尺寸".into(),
                node.attributes
                    .get("cell-size")
                    .cloned()
                    .unwrap_or("Auto".into()),
            ));
        }
        if node.tag == "UniformGridPanel" {
            rows.push((
                "容器列数".into(),
                node.attributes
                    .get("columns")
                    .cloned()
                    .unwrap_or("1".into()),
            ));
        }
    }
    if let Some(slot) = incoming(s) {
        let parent_types: std::collections::BTreeSet<_> = s
            .selected_nodes
            .iter()
            .filter_map(|id| {
                let document = s.document.as_ref()?;
                let parent = document.parent_of(*id)?;
                document.nodes.get(&parent).map(|node| node.tag.as_str())
            })
            .collect();
        let parent_type = if parent_types.len() == 1 {
            *parent_types.iter().next().unwrap()
        } else {
            "多个父容器"
        };
        rows.push((format!("Slot（{parent_type}）"), String::new()));
        let mut slot_fields = fields(slot);
        if s.selected_nodes.len() > 1 {
            slot_fields.retain_mut(|(key, value)| {
                for id in &s.selected_nodes {
                    let Some(other) = s.document.as_ref().and_then(|doc| doc.layout(*id)) else {
                        return false;
                    };
                    let Some((_, other_value)) = fields(*other).into_iter().find(|(k, _)| k == key)
                    else {
                        return false;
                    };
                    if other_value != *value {
                        *value = "多个值".into();
                    }
                }
                true
            });
        }
        rows.extend(slot_fields);
        if s.selected_nodes.iter().all(|id| {
            matches!(
                s.document.as_ref().and_then(|doc| doc.layout(*id)),
                Some(StoredSlot::Anchor { .. })
            )
        }) {
            rows.extend([
                (
                    "预设模式".into(),
                    if s.preset_keep_rect {
                        "保持矩形 · 点击切换"
                    } else {
                        "重置偏移 · 点击切换"
                    }
                    .into(),
                ),
                (
                    "锚点预设".into(),
                    "左上/上中/右上/左中/居中/右中/左下/下中/右下/横拉伸/纵拉伸/全拉伸".into(),
                ),
            ]);
        } else {
            rows.push((
                "布局工具".into(),
                match slot {
                    StoredSlot::Grid { .. } => "网格位置由行列控制；画布支持尺寸调整",
                    StoredSlot::Dock { .. } => "停靠位置由区域控制；画布支持内容尺寸调整",
                    StoredSlot::Wrap { .. } => "位置由自动换行决定；画布支持尺寸调整",
                    _ => "锚点预设仅支持 Anchor 父容器",
                }
                .into(),
            ));
        }
        if s.selected_nodes.iter().all(|id| {
            s.document
                .as_ref()
                .and_then(|doc| doc.layout(*id))
                .and_then(|slot| slot.item())
                .is_some()
        }) {
            rows.extend([
                ("宽度单位".into(), "输入 px / % 保持尺寸；Auto 重置".into()),
                ("高度单位".into(), "输入 px / % 保持尺寸；Auto 重置".into()),
            ]);
        }
    }
    rows
}
/// Lower only locally leased runtime geometry to explicit domain slots.
fn lower_layout_tool(
    s: &State,
    key: &str,
    value: &str,
    lease: Option<PreviewGeneration>,
) -> Result<Vec<(UiNodeId, StoredSlot)>, String> {
    let fail = || "布局几何已过期、父基准未定或转换无法保持矩形；原值未变".to_string();
    if s.read_only || s.busy || s.selected_nodes.is_empty() {
        return Err(fail());
    }
    let doc = s.document.as_ref().ok_or_else(fail)?;
    let geometry = s
        .preview
        .as_ref()
        .and_then(|p| p.geometry())
        .ok_or_else(fail)?;
    if Some(geometry.generation) != lease
        || geometry.document_revision != s.revision
        || geometry.viewport != s.viewport
    {
        return Err(fail());
    }
    let preset = match value.trim() {
        "左上" => Some([Some(0.), Some(0.)]),
        "上中" => Some([Some(0.5), Some(0.)]),
        "右上" => Some([Some(1.), Some(0.)]),
        "左中" => Some([Some(0.), Some(0.5)]),
        "居中" => Some([Some(0.5), Some(0.5)]),
        "右中" => Some([Some(1.), Some(0.5)]),
        "左下" => Some([Some(0.), Some(1.)]),
        "下中" => Some([Some(0.5), Some(1.)]),
        "右下" => Some([Some(1.), Some(1.)]),
        "横拉伸" => Some([None, Some(0.5)]),
        "纵拉伸" => Some([Some(0.5), None]),
        "全拉伸" => Some([None, None]),
        _ => None,
    };
    let mut edits = Vec::new();
    for id in &s.selected_nodes {
        let mut slot = *doc.layout(*id).ok_or_else(fail)?;
        let node = geometry
            .nodes
            .get(id)
            .filter(|node| node.visible)
            .ok_or_else(fail)?;
        let parent = node.parent_content_rect;
        let bounds = node.actual_bounds;
        if ![bounds.width(), bounds.height()]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.)
            || parent.is_some_and(|rect| {
                ![rect.width(), rect.height()]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.)
            })
        {
            return Err(fail());
        }
        if key == "锚点预设" {
            let parent = parent.ok_or_else(fail)?;
            let StoredSlot::Anchor { item, x, y, pivot } = &mut slot else {
                return Err("锚点预设仅支持 Anchor 父容器".into());
            };
            let axes = preset.ok_or_else(|| "请输入列出的九点锚点或拉伸预设名称".to_string())?;
            for (index, axis) in [(0, x), (1, y)] {
                let (begin, size, origin, basis) = if index == 0 {
                    (bounds.min.x, bounds.width(), parent.min.x, parent.width())
                } else {
                    (bounds.min.y, bounds.height(), parent.min.y, parent.height())
                };
                if basis <= 0. {
                    return Err(fail());
                }
                let margin_start = item.margin[index];
                let margin_end = item.margin[index + 2];
                *axis = if let Some(at) = axes[index] {
                    pivot[index] = at;
                    StoredAnchorAxis::Point {
                        at,
                        offset: if s.preset_keep_rect {
                            begin - origin - at * basis + at * (size + margin_start + margin_end)
                                - margin_start
                        } else {
                            0.
                        },
                    }
                } else {
                    pivot[index] = 0.5;
                    StoredAnchorAxis::Stretch {
                        min: 0.,
                        max: 1.,
                        start_inset: if s.preset_keep_rect {
                            begin - origin - margin_start
                        } else {
                            0.
                        },
                        end_inset: if s.preset_keep_rect {
                            origin + basis - begin - size - margin_end
                        } else {
                            0.
                        },
                    }
                };
                let length = if index == 0 {
                    &mut item.width
                } else {
                    &mut item.height
                };
                *length = if axes[index].is_none() {
                    StoredLength::Auto
                } else if s.preset_keep_rect {
                    StoredLength::Pixels(size)
                } else {
                    *length
                };
            }
        } else {
            let width = key == "宽度单位";
            if let StoredSlot::Anchor { x, y, .. } = &slot {
                if matches!(if width { x } else { y }, StoredAnchorAxis::Stretch { .. }) {
                    return Err("拉伸轴由锚点决定尺寸，请先切换为单点锚点".into());
                }
            }
            if let StoredSlot::Linear { grow, .. } = slot {
                let parent_tag = doc
                    .parent_of(*id)
                    .and_then(|parent| doc.node(parent))
                    .map(|parent| parent.tag.as_str());
                if grow > 0.
                    && !value.trim().eq_ignore_ascii_case("auto")
                    && ((width && parent_tag == Some("HBox"))
                        || (!width && parent_tag == Some("VBox")))
                {
                    return Err(
                        "Grow 权重与固定主轴尺寸冲突，请先把扩展权重设为 0；原值未变".into(),
                    );
                }
            }
            let item =
                item_mut(&mut slot).ok_or_else(|| "Content Slot 没有可转换尺寸".to_string())?;
            let (length, size, basis) = if width {
                (
                    &mut item.width,
                    bounds.width(),
                    parent.map(|rect| rect.width()),
                )
            } else {
                (
                    &mut item.height,
                    bounds.height(),
                    parent.map(|rect| rect.height()),
                )
            };
            *length = match value.trim().to_ascii_lowercase().as_str() {
                "auto" => StoredLength::Auto,
                "px" => StoredLength::Pixels(size),
                "%" => StoredLength::Percent(
                    size / basis.filter(|basis| *basis > 0.).ok_or_else(fail)?,
                ),
                _ => return Err("单位必须是 px、% 或 Auto；零或未定父基准无法转换".into()),
            };
        }
        slot.to_eui().map_err(|_| fail())?;
        edits.push((*id, slot));
    }
    // The actual layout engine verifies every candidate, including linear sibling effects.
    let mut candidate = (**doc).clone();
    candidate
        .set_layouts(edits.clone(), &s.registry, LayoutBudget::default())
        .map_err(|error| error.to_string())?;
    let mut preview = LayoutPreview::build_with_shared_resources(
        &candidate,
        s.revision,
        &s.registry,
        LayoutBudget::default(),
        s.font.clone(),
        s.images.clone(),
    )
    .map_err(|error| error.to_string())?;
    preview
        .arrange(s.viewport)
        .map_err(|error| error.to_string())?;
    if (key == "锚点预设" && s.preset_keep_rect)
        || (key != "锚点预设" && !value.trim().eq_ignore_ascii_case("auto"))
    {
        let after = preview.geometry().ok_or_else(fail)?;
        for id in &s.selected_nodes {
            let before = geometry.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            let after = after.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            if (after.min - before.min).length() > 0.02 || (after.max - before.max).length() > 0.02
            {
                return Err(fail());
            }
        }
    }
    Ok(edits)
}
fn property_edit(key: &str, value: &str) -> Option<(String, cell_semantics::SemanticValue)> {
    use cell_semantics::SemanticValue;
    Some(match key {
        "名称" => ("name".into(), SemanticValue::Text(value.into())),
        "文本" => ("text".into(), SemanticValue::Text(value.into())),
        "单元尺寸" => {
            let raw = value.trim();
            if raw.eq_ignore_ascii_case("auto") {
                ("attribute.cell-size".into(), SemanticValue::Null)
            } else {
                let parts = raw
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if parts.len() != 2 || !parts.iter().all(|v| v.is_finite() && *v >= 0.) {
                    return None;
                }
                (
                    "attribute.cell-size".into(),
                    SemanticValue::Text(format!("{} {}", parts[0], parts[1])),
                )
            }
        }
        "容器列数" => {
            let columns = value.trim().parse::<u32>().ok()?;
            if !(1..=65536).contains(&columns) {
                return None;
            }
            (
                "attribute.columns".into(),
                SemanticValue::Text(columns.to_string()),
            )
        }
        "可见" => (
            "visible".into(),
            SemanticValue::Bool(match value.trim() {
                "true" | "是" => true,
                "false" | "否" => false,
                _ => return None,
            }),
        ),
        _ => return None,
    })
}
fn incoming(s: &State) -> Option<StoredSlot> {
    let d = s.document.as_ref()?;
    let id = s.selected?;
    let parent = d.parent_of(id)?;
    d.nodes
        .get(&parent)?
        .children
        .iter()
        .find(|c| c.child == id)
        .map(|c| c.slot)
}
fn item_mut(slot: &mut StoredSlot) -> Option<&mut StoredItemLayout> {
    match slot {
        StoredSlot::Content {} => None,
        StoredSlot::Anchor { item, .. }
        | StoredSlot::Overlay { item, .. }
        | StoredSlot::Linear { item, .. }
        | StoredSlot::Grid { item, .. }
        | StoredSlot::Wrap { item }
        | StoredSlot::Dock { item, .. } => Some(item),
    }
}
fn length(v: StoredLength) -> String {
    match v {
        StoredLength::Auto => "Auto".into(),
        StoredLength::Pixels(v) => format!("{v}px"),
        StoredLength::Percent(v) => format!("{}%", v * 100.),
    }
}
fn parse_length(v: &str) -> Option<StoredLength> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("auto") {
        Some(StoredLength::Auto)
    } else if let Some(v) = v.strip_suffix('%') {
        Some(StoredLength::Percent(v.parse::<f32>().ok()? / 100.))
    } else {
        Some(StoredLength::Pixels(
            v.strip_suffix("px").unwrap_or(v).parse().ok()?,
        ))
    }
}
fn fields(slot: StoredSlot) -> Vec<(String, String)> {
    let Some(i) = slot.item() else {
        return vec![("布局".into(), "单一内容".into())];
    };
    let mut out = vec![
        ("宽度".into(), length(i.width)),
        ("高度".into(), length(i.height)),
    ];
    for (j, k) in ["左边距", "上边距", "右边距", "下边距"].iter().enumerate() {
        out.push((k.to_string(), i.margin[j].to_string()));
    }
    for (j, k) in ["最小宽度", "最小高度"].iter().enumerate() {
        out.push((k.to_string(), i.min[j].to_string()));
    }
    for (j, k) in ["最大宽度", "最大高度"].iter().enumerate() {
        out.push((
            k.to_string(),
            i.max[j].map(|v| v.to_string()).unwrap_or("Auto".into()),
        ));
    }
    match slot {
        StoredSlot::Anchor { x, y, pivot, .. } => {
            for (label, axis) in [("横", x), ("纵", y)] {
                match axis {
                    StoredAnchorAxis::Point { at, offset } => {
                        out.push((format!("{label}锚点"), at.to_string()));
                        out.push((format!("{label}偏移"), offset.to_string()));
                    }
                    StoredAnchorAxis::Stretch {
                        min,
                        max,
                        start_inset,
                        end_inset,
                    } => {
                        for (k, v) in [
                            ("起锚点", min),
                            ("止锚点", max),
                            ("起缩进", start_inset),
                            ("止缩进", end_inset),
                        ] {
                            out.push((format!("{label}{k}"), v.to_string()));
                        }
                    }
                }
            }
            out.push(("轴心X".into(), pivot[0].to_string()));
            out.push(("轴心Y".into(), pivot[1].to_string()));
        }
        StoredSlot::Linear {
            grow, cross_align, ..
        } => {
            out.push(("扩展权重".into(), grow.to_string()));
            out.push(("交叉对齐".into(), align_name(cross_align).into()));
        }
        StoredSlot::Overlay {
            horizontal,
            vertical,
            ..
        } => {
            out.push(("水平对齐".into(), align_name(horizontal).into()));
            out.push(("垂直对齐".into(), align_name(vertical).into()));
        }
        StoredSlot::Grid {
            row,
            column,
            horizontal,
            vertical,
            ..
        } => {
            out.push(("行".into(), row.to_string()));
            out.push(("列".into(), column.to_string()));
            out.push(("水平对齐".into(), align_name(horizontal).into()));
            out.push(("垂直对齐".into(), align_name(vertical).into()));
        }
        StoredSlot::Dock {
            region,
            size,
            min_size,
            max_size,
            resizable,
            horizontal,
            vertical,
            ..
        } => {
            out.push(("停靠区域".into(), dock_region_name(region).into()));
            if region != StoredDockRegion::Center {
                out.push((
                    "区域尺寸".into(),
                    match size {
                        StoredDockSize::Pixels(v) => format!("{v}px"),
                        StoredDockSize::Fraction(v) => format!("{v}fr"),
                    },
                ));
                out.push(("区域最小尺寸".into(), min_size.to_string()));
                out.push((
                    "区域最大尺寸".into(),
                    max_size.map(|v| v.to_string()).unwrap_or("Auto".into()),
                ));
                out.push(("区域可调整".into(), resizable.to_string()));
            }
            out.push(("水平对齐".into(), align_name(horizontal).into()));
            out.push(("垂直对齐".into(), align_name(vertical).into()));
        }
        _ => {}
    }
    out
}
fn dock_region_name(region: StoredDockRegion) -> &'static str {
    match region {
        StoredDockRegion::Top => "Top",
        StoredDockRegion::Bottom => "Bottom",
        StoredDockRegion::Left => "Left",
        StoredDockRegion::Right => "Right",
        StoredDockRegion::Center => "Center",
    }
}
fn align_name(v: StoredAlign) -> &'static str {
    match v {
        StoredAlign::Start => "Start",
        StoredAlign::Center => "Center",
        StoredAlign::End => "End",
        StoredAlign::Stretch => "Stretch",
    }
}
fn alignment_axis(key: &str) -> Option<AlignmentAxis> {
    match key {
        "水平对齐" => Some(AlignmentAxis::Horizontal),
        "垂直对齐" => Some(AlignmentAxis::Vertical),
        "交叉对齐" => Some(AlignmentAxis::Cross),
        _ => None,
    }
}
fn choose_alignment(s: &mut State, key: &str, choice: AlignmentChoice) -> bool {
    if s.read_only || s.busy || s.selected_nodes.is_empty() {
        return false;
    }
    let Some(document) = s.document.as_ref() else {
        return false;
    };
    let edits: Vec<_> = s
        .selected_nodes
        .iter()
        .filter_map(|id| {
            document
                .layout(*id)
                .copied()
                .and_then(|slot| edit_field(slot, key, choice.name()))
                .map(|slot| (*id, slot))
        })
        .collect();
    if edits.len() != s.selected_nodes.len()
        || edits
            .iter()
            .all(|(id, slot)| document.layout(*id) == Some(slot))
    {
        return false;
    }
    if edits.len() == 1 {
        let (node, slot) = edits[0];
        s.actions.push(UiAuthorAction::SetSlot {
            node,
            revision: s.revision,
            generation: None,
            slot,
        });
    } else {
        s.actions.push(UiAuthorAction::SetSlots {
            edits,
            revision: s.revision,
            generation: None,
        });
    }
    true
}
fn edit_field(mut slot: StoredSlot, key: &str, value: &str) -> Option<StoredSlot> {
    let number = || value.trim().parse::<f32>().ok();
    let align = || match value.trim().to_ascii_lowercase().as_str() {
        "start" => Some(StoredAlign::Start),
        "center" => Some(StoredAlign::Center),
        "end" => Some(StoredAlign::End),
        "stretch" => Some(StoredAlign::Stretch),
        _ => None,
    };
    let i = item_mut(&mut slot)?;
    match key {
        "宽度" => i.width = parse_length(value)?,
        "高度" => i.height = parse_length(value)?,
        "左边距" => i.margin[0] = number()?,
        "上边距" => i.margin[1] = number()?,
        "右边距" => i.margin[2] = number()?,
        "下边距" => i.margin[3] = number()?,
        "最小宽度" => i.min[0] = number()?,
        "最小高度" => i.min[1] = number()?,
        "最大宽度" | "最大高度" => {
            i.max[usize::from(key == "最大高度")] = if value.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(number()?)
            }
        }
        _ => match &mut slot {
            StoredSlot::Anchor { x, y, pivot, .. } => match key {
                "轴心X" => pivot[0] = number()?,
                "轴心Y" => pivot[1] = number()?,
                _ => {
                    let axis = if key.starts_with('横') {
                        x
                    } else if key.starts_with('纵') {
                        y
                    } else {
                        return None;
                    };
                    let suffix = &key[3..];
                    match axis {
                        StoredAnchorAxis::Point { at, offset } => match suffix {
                            "锚点" => *at = number()?,
                            "偏移" => *offset = number()?,
                            _ => return None,
                        },
                        StoredAnchorAxis::Stretch {
                            min,
                            max,
                            start_inset,
                            end_inset,
                        } => match suffix {
                            "起锚点" => *min = number()?,
                            "止锚点" => *max = number()?,
                            "起缩进" => *start_inset = number()?,
                            "止缩进" => *end_inset = number()?,
                            _ => return None,
                        },
                    }
                }
            },
            StoredSlot::Linear {
                grow, cross_align, ..
            } => match key {
                "扩展权重" => *grow = number()?,
                "交叉对齐" => *cross_align = align()?,
                _ => return None,
            },
            StoredSlot::Grid {
                row,
                column,
                horizontal,
                vertical,
                ..
            } => match key {
                "行" => *row = value.trim().parse().ok()?,
                "列" => *column = value.trim().parse().ok()?,
                "水平对齐" => *horizontal = align()?,
                "垂直对齐" => *vertical = align()?,
                _ => return None,
            },
            StoredSlot::Dock {
                region,
                size,
                min_size,
                max_size,
                resizable,
                horizontal,
                vertical,
                ..
            } => match key {
                "停靠区域" => {
                    let old_region = *region;
                    *region = match value.trim().to_ascii_lowercase().as_str() {
                        "top" => StoredDockRegion::Top,
                        "bottom" => StoredDockRegion::Bottom,
                        "left" => StoredDockRegion::Left,
                        "right" => StoredDockRegion::Right,
                        "center" => StoredDockRegion::Center,
                        _ => return None,
                    };
                    if *region == StoredDockRegion::Center || old_region == StoredDockRegion::Center
                    {
                        let StoredSlot::Dock {
                            size: default_size,
                            min_size: default_min,
                            max_size: default_max,
                            resizable: default_resizable,
                            ..
                        } = StoredSlot::dock(*region)
                        else {
                            return None;
                        };
                        *size = default_size;
                        *min_size = default_min;
                        *max_size = default_max;
                        *resizable = default_resizable;
                    }
                }
                "区域尺寸" => {
                    let raw = value.trim();
                    *size = if let Some(fr) = raw.strip_suffix("fr") {
                        StoredDockSize::Fraction(fr.parse().ok()?)
                    } else {
                        StoredDockSize::Pixels(raw.strip_suffix("px").unwrap_or(raw).parse().ok()?)
                    };
                }
                "区域最小尺寸" => *min_size = number()?,
                "区域最大尺寸" => {
                    *max_size = if value.trim().eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(number()?)
                    }
                }
                "区域可调整" => {
                    *resizable = match value.trim() {
                        "true" | "是" => true,
                        "false" | "否" => false,
                        _ => return None,
                    }
                }
                "水平对齐" => *horizontal = align()?,
                "垂直对齐" => *vertical = align()?,
                _ => return None,
            },
            StoredSlot::Overlay {
                horizontal,
                vertical,
                ..
            } => match key {
                "水平对齐" => *horizontal = align()?,
                "垂直对齐" => *vertical = align()?,
                _ => return None,
            },
            _ => return None,
        },
    }
    slot.to_eui().ok()?;
    Some(slot)
}
impl Widget for AuthorView {
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if self.palette_controls.is_some() {
            return;
        }
        for (icon, bounds) in self.header_icons() {
            collector.request(&icon, bounds);
        }
        let state = self.state.borrow();
        for (index, icon) in self.hierarchy_row_icons(&state).iter().enumerate() {
            let bounds = self.row_icon_bounds(index);
            if bounds.max.y > self.bounds.min.y + 36. && bounds.min.y < self.bounds.max.y {
                collector.request(icon, bounds);
            }
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        if matches!(self.kind, Kind::Toolbar) {
            Vec2::new(450., 36.)
        } else {
            Vec2::new(260., 500.)
        }
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.local_dirty = true;
        }
        if let Some(palette) = &mut self.palette_controls {
            palette.arrange_in_slot(rect);
        }
        self.cancel_stale_field();
        self.arrange_field();
        if matches!(self.kind, Kind::Canvas) {
            let mut state = self.state.borrow_mut();
            state.canvas_origin = rect.min;
            state.canvas_bounds = rect;
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(palette) = &self.palette_controls {
            visitor(palette);
        }
        if matches!(self.kind, Kind::Inspector) {
            visitor(&self.field_input);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(palette) = &mut self.palette_controls {
            visitor(palette);
        }
        if matches!(self.kind, Kind::Inspector) {
            visitor(&mut self.field_input);
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        let s = self.state.borrow();
        let (role, label, description) = match self.kind {
            Kind::Hierarchy => (
                eui::SemanticsRole::Tree,
                "UI 层级",
                "上下方向键选择节点；Home 和 End 选择首末节点",
            ),
            Kind::Palette => (
                eui::SemanticsRole::List,
                "UI 组件库",
                "上下方向键选择组件，Enter 添加到选中容器",
            ),
            Kind::Inspector => (
                eui::SemanticsRole::List,
                "UI 属性",
                "上下方向键选择字段，Enter 编辑；Enter 提交，Escape 取消",
            ),
            Kind::Canvas => (eui::SemanticsRole::Group, "UI 画布", "UI 作者画布"),
            Kind::Toolbar => (
                eui::SemanticsRole::Group,
                "UI 画布工具",
                "设计、预览、保存、缩放和尺寸预设",
            ),
        };
        eui::WidgetSemantics {
            role,
            label: Some(label.into()),
            description: Some(description.into()),
            read_only: s.read_only || s.busy,
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        if matches!(self.kind, Kind::Toolbar) {
            let state = self.state.borrow();
            return [
                "设计模式",
                "预览模式",
                "保存 UI",
                "缩小",
                "放大",
                "切换画布尺寸",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, label)| {
                let enabled =
                    index != 2 || (!state.read_only && !state.busy && state.document.is_some());
                eui::SemanticsNode {
                    id: eui::virtual_semantics_id(
                        self.id,
                        &format!(
                            "tool:{:?}:{}:{index}",
                            state.document.as_ref().map(|d| d.root),
                            state.revision
                        ),
                    ),
                    owner: self.id,
                    bounds: self.toolbar_rect(index),
                    enabled,
                    focused: false,
                    clips_children: false,
                    semantics: eui::WidgetSemantics {
                        role: eui::SemanticsRole::Button,
                        label: Some(label.into()),
                        actions: if enabled {
                            vec![eui::SemanticsActionKind::Activate]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                }
            })
            .collect();
        }
        if self.palette_controls.is_some() {
            return Vec::new();
        }
        let s = self.state.borrow();
        let mut rows: Vec<_> = match self.kind {
            Kind::Hierarchy => self
                .rows(&s)
                .into_iter()
                .map(|(label, node)| {
                    (
                        format!("node:{node:?}"),
                        label,
                        None,
                        node == s.selected,
                        eui::SemanticsRole::TreeItem,
                    )
                })
                .collect(),
            Kind::Palette => s
                .palette
                .iter()
                .enumerate()
                .map(|(index, tag)| {
                    (
                        format!(
                            "palette:{:?}:{:?}:{}:{tag}",
                            s.document.as_ref().map(|document| document.root),
                            s.selected,
                            s.revision
                        ),
                        tag.clone(),
                        None,
                        index == self.keyboard_row,
                        eui::SemanticsRole::Button,
                    )
                })
                .collect(),
            Kind::Inspector => inspector_fields(&s)
                .into_iter()
                .enumerate()
                .map(|(index, (key, value))| {
                    (
                        format!("field:{:?}:{}:{key}", s.selected, s.revision),
                        key,
                        Some(value),
                        index == self.keyboard_row,
                        eui::SemanticsRole::ListItem,
                    )
                })
                .collect(),
            Kind::Canvas | Kind::Toolbar => Vec::new(),
        };
        let node_rows = rows.len();
        if matches!(self.kind, Kind::Hierarchy) {
            rows.extend(AUTHOR_COMMANDS.iter().enumerate().map(|(index, label)| {
                (
                    format!("command:{:?}:{}:{index}", s.selected, s.revision),
                    (*label).into(),
                    None,
                    self.keyboard_row == node_rows + index,
                    eui::SemanticsRole::Button,
                )
            }));
        }
        rows.into_iter()
            .enumerate()
            .map(|(index, (key, label, value, selected, role))| {
                let id = eui::virtual_semantics_id(self.id, &key);
                let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
                let interactive = if matches!(self.kind, Kind::Hierarchy) {
                    index < node_rows || hierarchy_command(&s, index - node_rows).is_some()
                } else if matches!(self.kind, Kind::Palette) {
                    palette_command(&s, index).is_some()
                } else {
                    !s.read_only && !s.busy && !matches!(label.as_str(), "布局工具" | "移入规则")
                };
                eui::SemanticsNode {
                    id,
                    owner: self.id,
                    clips_children: false,
                    bounds: Rect::from_min_max(
                        Vec2::new(self.bounds.min.x, y),
                        Vec2::new(self.bounds.max.x, y + 26.),
                    ),
                    enabled: interactive,
                    focused: selected,
                    semantics: eui::WidgetSemantics {
                        role,
                        label: Some(label),
                        value,
                        selected: Some(selected),
                        read_only: s.read_only || s.busy,
                        actions: if interactive {
                            vec![
                                eui::SemanticsActionKind::Focus,
                                eui::SemanticsActionKind::Activate,
                            ]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                }
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<eui::WidgetUpdate> {
        if !matches!(
            action,
            eui::SemanticsAction::Focus | eui::SemanticsAction::Activate
        ) {
            return None;
        }
        self.cancel_stale_field();
        let index = self
            .semantics_children()
            .iter()
            .position(|node| node.id == target && node.enabled)?;
        let state = self.state.clone();
        let mut s = state.borrow_mut();
        match self.kind {
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                self.keyboard_row = index;
                if let Some((_, node)) = rows.get(index) {
                    Self::select(&mut s, *node, Default::default());
                } else if *action == eui::SemanticsAction::Activate {
                    let action = hierarchy_command(&s, index - rows.len())?;
                    s.actions.push(action);
                }
            }
            Kind::Palette => {
                self.keyboard_row = index;
                self.keyboard_revision = Some(s.revision);
                if *action == eui::SemanticsAction::Activate {
                    let command = palette_command(&s, index)?;
                    s.actions.push(command);
                }
            }
            Kind::Toolbar => {
                if *action == eui::SemanticsAction::Activate {
                    Self::activate_toolbar(&mut s, index);
                }
            }
            Kind::Inspector if !s.read_only && !s.busy => self.activate_field(&mut s, index),
            _ => return None,
        }
        s.epoch = s.epoch.wrapping_add(1);
        if !matches!(self.kind, Kind::Toolbar) {
            self.reveal_row(index);
        }
        Some(eui::WidgetUpdate {
            focus_requested: true,
            layout_requested: true,
            ..Default::default()
        })
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        matches!(self.kind, Kind::Inspector).then_some(self.field_input.id())
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn is_dirty(&self) -> bool {
        self.local_dirty || self.painted_epoch != self.state.borrow().epoch
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.is_dirty() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.local_dirty = false;
        self.painted_epoch = self.state.borrow().epoch;
    }
    fn needs_frame(&self) -> bool {
        let s = self.state.borrow();
        matches!(self.kind, Kind::Canvas)
            && s.mode == UiAuthorMode::Preview
            && s.preview.as_ref().is_some_and(|p| p.scene().needs_frame())
    }
    fn update_frame(&mut self, delta_seconds: f32, _: eui::MotionTheme) -> eui::WidgetUpdate {
        let stale_transient = {
            let state = self.state.borrow();
            self.drag.is_none()
                && self.transient.is_some()
                && self.transient_revision != Some(state.revision)
        };
        if stale_transient {
            self.clear_transient();
            self.local_dirty = true;
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !Self::valid_drag(&self.state.borrow(), drag))
        {
            self.drag = None;
            self.clear_transient();
            self.local_dirty = true;
        }
        if self.needs_frame() {
            let mut s = self.state.borrow_mut();
            let viewport = s.viewport;
            let pointer = s.preview_pointer;
            let modifiers = s.preview_modifiers;
            if let Some(p) = &mut s.preview {
                if let Ok(frame) = p.update(
                    viewport,
                    eui::UiInput {
                        pointer,
                        modifiers,
                        delta_seconds,
                        ..Default::default()
                    },
                ) {
                    s.collect_platform(frame);
                }
            }
        }
        eui::WidgetUpdate::default()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        if let Some(palette) = &self.palette_controls {
            r.render_widget(palette);
            return;
        }
        let s = self.state.borrow();
        r.draw_rect(self.bounds, Some(Color32::from_rgb(28, 30, 35)), None);
        r.push_clip(self.bounds);
        if matches!(self.kind, Kind::Toolbar) {
            let compact = self.bounds.width() < 420.;
            for index in 0..6 {
                let cell = self.toolbar_rect(index);
                let enabled = index != 2 || (!s.read_only && !s.busy && s.document.is_some());
                let tint = if enabled {
                    Color32::from_rgb(211, 219, 232)
                } else {
                    Color32::from_rgb(107, 118, 135)
                };
                r.push_clip(cell);
                r.draw_icon(
                    &self.toolbar_icon(index),
                    self.toolbar_icon_rect(index),
                    tint,
                );
                if !compact && !matches!(index, 3 | 4) {
                    let label = match index {
                        0 => "设计".into(),
                        1 => "预览".into(),
                        2 => "保存".into(),
                        _ => format!("{}×{} ▾", s.viewport.x as u32, s.viewport.y as u32),
                    };
                    r.draw_text(cell.min + Vec2::new(26., 9.), &label, tint, 12., None);
                }
                if index == if s.mode == UiAuthorMode::Design { 0 } else { 1 } {
                    r.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(cell.min.x + 4., cell.max.y - 2.),
                            Vec2::new((cell.max.x - 4.).max(cell.min.x + 4.), cell.max.y),
                        ),
                        Some(Color32::from_rgb(86, 157, 255)),
                        None,
                    );
                }
                r.pop_clip();
            }
            r.pop_clip();
            return;
        } else if !matches!(self.kind, Kind::Canvas) {
            let title = if matches!(self.kind, Kind::Hierarchy) {
                "层级 · UI"
            } else if matches!(self.kind, Kind::Palette) {
                "组件库 · UI"
            } else {
                "属性 · 布局"
            };
            let title = if s.busy {
                format!("{title} · 处理中")
            } else if s.read_only {
                format!("{title} · 只读")
            } else {
                title.into()
            };
            r.draw_text(
                self.bounds.min + Vec2::new(34., 9.),
                &title,
                Color32::from_rgb(225, 228, 235),
                13.,
                None,
            );
        }
        for (icon, bounds) in self.header_icons() {
            r.draw_icon(&icon, bounds, Color32::from_rgb(187, 194, 206));
        }
        if matches!(self.kind, Kind::Toolbar) {
            r.pop_clip();
            return;
        }
        let row_icons = self.hierarchy_row_icons(&s);
        let draw_row = |r: &mut Renderer, index: usize, label: &str, selected: bool| {
            let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
            let top = (y - 3.).max(self.bounds.min.y + 36.);
            let bottom = (y + 22.).min(self.bounds.max.y);
            if bottom <= top {
                return;
            }
            r.push_clip(Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 4., top),
                Vec2::new(self.bounds.max.x - 4., bottom),
            ));
            if selected {
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(self.bounds.min.x + 4., y - 3.),
                        Vec2::new(self.bounds.max.x - 4., y + 22.),
                    ),
                    Some(Color32::from_rgb(48, 66, 93)),
                    None,
                );
            }
            let icon = row_icons.get(index);
            if let Some(icon) = icon {
                r.draw_icon(
                    icon,
                    self.row_icon_bounds(index),
                    Color32::from_rgb(187, 194, 206),
                );
            }
            r.draw_text(
                Vec2::new(
                    self.bounds.min.x + if icon.is_some() { 34. } else { 12. },
                    y,
                ),
                &label.replace(['\n', '\r'], " "),
                Color32::from_rgb(187, 194, 206),
                12.,
                None,
            );
            r.pop_clip();
        };
        match self.kind {
            Kind::Toolbar => {}
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                for (i, (label, id)) in rows.iter().enumerate() {
                    draw_row(
                        r,
                        i,
                        label,
                        id.is_some_and(|id| s.selected_nodes.contains(&id)),
                    );
                }
                let n = rows.len();
                for (index, label) in AUTHOR_COMMANDS.iter().enumerate() {
                    let label = if hierarchy_command(&s, index).is_some() {
                        (*label).to_owned()
                    } else {
                        format!("{label} · 不可用")
                    };
                    draw_row(r, n + index, &label, self.keyboard_row == n + index);
                }
            }
            Kind::Palette => {
                for (i, tag) in s.palette.iter().enumerate() {
                    draw_row(r, i, tag, self.keyboard_row == i);
                }
            }
            Kind::Inspector => {
                let rows = inspector_fields(&s);
                if !rows.is_empty() {
                    for (i, (key, value)) in rows.iter().enumerate() {
                        let editing = self.field.as_ref() == Some(key);
                        let text = if key == "锚点预设" && !editing {
                            "锚点预设   点击选择 ▾".to_owned()
                        } else if editing {
                            key.clone()
                        } else if alignment_axis(key).is_some() {
                            key.clone()
                        } else {
                            format!("{key}   {value}")
                        };
                        draw_row(r, i, &text, editing || i == self.keyboard_row);
                        if !editing {
                            if let Some(axis) = alignment_axis(key) {
                                let y = self.bounds.min.y + 42. + i as f32 * 26. - self.scroll;
                                let row = Rect::from_min_max(
                                    Vec2::new(self.bounds.min.x + 4., y - 3.),
                                    Vec2::new(self.bounds.max.x - 4., y + 22.),
                                );
                                AlignmentStrip {
                                    axis,
                                    selected: AlignmentChoice::parse(value),
                                    enabled: !s.read_only && !s.busy,
                                }
                                .paint(r, AlignmentStrip::bounds(row));
                            }
                        }
                        if editing {
                            r.push_clip(Rect::from_min_max(
                                Vec2::new(self.bounds.min.x, self.bounds.min.y + 36.),
                                self.bounds.max,
                            ));
                            r.render_widget(&self.field_input);
                            r.pop_clip();
                        }
                    }
                    draw_row(
                        r,
                        rows.len() + 1,
                        if s.read_only {
                            "只读"
                        } else {
                            "点击字段输入 · Enter 提交 · Esc 取消"
                        },
                        false,
                    );
                    if let Some((row, revision, selection)) = &self.preset_popup
                        && *revision == s.revision
                        && *selection == s.selected_nodes
                        && rows.get(*row).is_some_and(|(key, _)| key == "锚点预设")
                    {
                        AnchorPresetPicker::paint(r, self.preset_popup_bounds(*row));
                    }
                } else {
                    draw_row(r, 0, "请选择控件", false);
                }
            }
            Kind::Canvas => {
                let viewport = self.bounds;
                let design_mode = s.mode == UiAuthorMode::Design;
                if design_mode {
                    self.render_canvas_grid(r, &s);
                }
                let displayed = self
                    .transient
                    .as_ref()
                    .filter(|_| self.transient_revision == Some(s.revision))
                    .or(s.preview.as_ref());
                if let Some(p) = displayed {
                    let _ = r.render_scaled_translated_clipped(
                        viewport,
                        viewport.min + s.pan,
                        s.zoom,
                        |r| r.render_widget(p.scene().root()),
                    );
                    if design_mode {
                        if let Some(g) = p.geometry() {
                            let container_frame = Color32::from_rgb(122, 142, 168).with_alpha(150);
                            for (id, node) in &g.nodes {
                                if s.document.as_ref().is_some_and(|doc| doc.root == *id) {
                                    continue;
                                }
                                let Some(tag) = s.document.as_ref().and_then(|doc| {
                                    doc.nodes.get(id).map(|node| node.tag.as_str())
                                }) else {
                                    continue;
                                };
                                if Self::is_layout_container(tag) && node.visible {
                                    let bounds = Rect::from_min_max(
                                        viewport.min + s.pan + node.actual_bounds.min * s.zoom,
                                        viewport.min + s.pan + node.actual_bounds.max * s.zoom,
                                    );
                                    Self::draw_dashed_rect(r, bounds, container_frame);
                                }
                            }
                            for n in s
                                .selected_nodes
                                .iter()
                                .filter_map(|id| g.nodes.get(id))
                                .filter(|node| node.visible)
                            {
                                r.push_clip(Rect::from_min_max(
                                    viewport.min + s.pan + n.clip_rect.min * s.zoom,
                                    viewport.min + s.pan + n.clip_rect.max * s.zoom,
                                ));
                                let b = Rect::from_min_max(
                                    viewport.min + s.pan + n.actual_bounds.min * s.zoom,
                                    viewport.min + s.pan + n.actual_bounds.max * s.zoom,
                                );
                                r.draw_rect(
                                    b,
                                    None,
                                    Some(StrokeStyle::new(Color32::from_rgb(86, 157, 255), 1.)),
                                );
                                r.draw_rect(
                                    Rect::from_min_max(
                                        b.max - Vec2::splat(4.),
                                        b.max + Vec2::splat(4.),
                                    ),
                                    Some(Color32::from_rgb(86, 157, 255)),
                                    None,
                                );
                                r.pop_clip();
                            }
                        }
                    }
                } else {
                    draw_row(r, 1, "在 Project 中打开 UI 布局资源", false);
                }
                if design_mode {
                    self.render_canvas_rulers(r, &s);
                }
                if let Some(error) = s.host_error.as_ref().or(s.error.as_ref()) {
                    draw_row(r, 2, error, false);
                }
            }
        }
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.palette_controls.is_some() {
            return;
        }
        let before = {
            let s = self.state.borrow();
            (
                s.selected,
                s.selected_nodes.clone(),
                s.mode,
                s.pan,
                s.zoom,
                s.error.clone(),
            )
        };
        let local_before = (
            self.field.clone(),
            self.scroll,
            self.drag
                .as_ref()
                .map(|d| (d.node, d.group_current.clone())),
        );
        self.process_event(ctx, event);
        let mut s = self.state.borrow_mut();
        let after = (
            s.selected,
            s.selected_nodes.clone(),
            s.mode,
            s.pan,
            s.zoom,
            s.error.clone(),
        );
        let local_after = (
            self.field.clone(),
            self.scroll,
            self.drag
                .as_ref()
                .map(|d| (d.node, d.group_current.clone())),
        );
        if before != after {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if local_before != local_after {
            self.local_dirty = true;
        }
        if before != after || local_before != local_after || self.painted_epoch != s.epoch {
            ctx.request_paint();
        }
    }
}
impl AuthorView {
    fn process_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        self.cancel_stale_field();
        let child_target = ctx.target() == self.field_input.id();
        if child_target {
            if ctx.phase() == UiEventPhase::Bubble
                && let Some(wheel) = editor_input::wheel(event)
            {
                self.scroll = (self.scroll - wheel.delta.y).max(0.0);
                self.arrange_field();
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out)
            {
                self.cancel_field();
                ctx.request_layout();
                return;
            }
            if ctx.phase() != UiEventPhase::Capture {
                return;
            }
            if self.field.is_none() {
                ctx.stop_propagation();
                return;
            }
            let configured_key = {
                let state = self.state.borrow();
                key_action(&state, event, UiAuthorKeyAction::Confirm)
                    || key_action(&state, event, UiAuthorKeyAction::Cancel)
            };
            if !configured_key {
                return;
            }
            ctx.stop_propagation();
            ctx.request_focus_for(self.id);
            ctx.request_layout();
        } else if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let shared = self.state.clone();
        let mut s = shared.borrow_mut();
        if matches!(self.kind, Kind::Toolbar) {
            if let Some(pointer) = editor_input::pointer(event) {
                if pointer.phase == editor_input::PointerPhase::Begin {
                    let index = (0..6).find(|index| {
                        let rect = self.toolbar_rect(*index);
                        pointer.position.x >= rect.min.x
                            && pointer.position.x < rect.max.x
                            && pointer.position.y >= rect.min.y
                            && pointer.position.y < rect.max.y
                    });
                    if let Some(index) = index {
                        Self::activate_toolbar(&mut s, index);
                    }
                    ctx.stop_propagation();
                }
            }
            return;
        }
        let preview_event = matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview;
        if preview_event {
            s.canvas_origin = self.bounds.min;
            if let UiEventKind::Focus(f) = &event.kind {
                s.preview_focused = f.kind == UiFocusEventKind::In;
            }
            let mut input = eui::UiInput::default();
            if let Some(pointer) = editor_input::pointer(event) {
                let point = self.point(pointer.position, &s);
                input.pointer = Some(eui::PointerState {
                    position: point,
                    pressed: pointer.pressed,
                    released: pointer.phase == editor_input::PointerPhase::End,
                });
                input.pointer_pressed = pointer.phase == editor_input::PointerPhase::Begin;
                input.modifiers = pointer.modifiers;
                if input.pointer_pressed {
                    s.preview_focused = true;
                    input.window_focused = Some(true);
                    ctx.request_focus();
                    ctx.capture_pointer();
                }
                if matches!(
                    pointer.phase,
                    editor_input::PointerPhase::End | editor_input::PointerPhase::Cancel
                ) {
                    ctx.release_pointer();
                }
                if pointer.phase == editor_input::PointerPhase::Cancel {
                    input.window_focused = Some(false);
                }
            } else if let Some(wheel) = editor_input::wheel(event) {
                input.pointer = Some(eui::PointerState {
                    position: self.point(wheel.position, &s),
                    pressed: false,
                    released: false,
                });
                input.scroll_delta = wheel.delta / s.zoom;
            } else if editor_input::is_key_event(event) {
                if let Some(modifiers) = editor_input::key_modifiers(event) {
                    input.modifiers = modifiers;
                }
                input.cancel = editor_input::key(event) == Some(editor_input::KeyIntent::Cancel);
                input.activate = matches!(
                    editor_input::key(event),
                    Some(editor_input::KeyIntent::Confirm | editor_input::KeyIntent::Activate)
                );
            } else if matches!(&event.kind, UiEventKind::Focus(f) if f.kind == UiFocusEventKind::In)
            {
                input.window_focused = Some(true);
            } else if editor_input::is_focus_out(event) {
                input.window_focused = Some(false);
            }
            if editor_input::pointer(event).is_some() || editor_input::wheel(event).is_some() {
                s.preview_pointer = input.pointer.map(|mut p| {
                    p.released = false;
                    p
                });
            } else {
                input.pointer = s.preview_pointer;
            }
            if editor_input::is_key_event(event) || editor_input::pointer(event).is_some() {
                s.preview_modifiers = input.modifiers;
            } else {
                input.modifiers = s.preview_modifiers;
            }
            if input.window_focused == Some(false) {
                s.preview_focused = false;
                s.preview_pointer = None;
                input.pointer = None;
            }
            let viewport = s.viewport;
            if let Some(p) = &mut s.preview {
                let result = if matches!(
                    event.kind,
                    UiEventKind::Key(_)
                        | UiEventKind::Text(_)
                        | UiEventKind::Ime(_)
                        | UiEventKind::Command(_)
                ) {
                    p.update_event(viewport, input, event.kind.clone())
                } else {
                    p.update(viewport, input)
                };
                if let Ok(frame) = result {
                    s.collect_platform(frame);
                }
            }

            ctx.stop_propagation();
            return;
        }

        if self.field_lease.is_some_and(|(node, rev)| {
            s.selected != Some(node)
                || s.revision != rev
                || s.selected_nodes != self.field_selection
        }) {
            self.cancel_field();
        }
        if self.drag.as_ref().is_some_and(|d| !Self::valid_drag(&s, d)) {
            self.drag = None;
            self.clear_transient();
        }
        if key_action(&s, event, UiAuthorKeyAction::Cancel)
            || matches!(&event.kind,UiEventKind::Focus(f) if f.kind==UiFocusEventKind::Out && self.field.is_none())
        {
            self.drag = None;
            self.clear_transient();
            self.cancel_field();
            ctx.release_pointer();

            return;
        }
        if editor_input::is_key_event(event) {
            let key_modifiers = editor_input::key_modifiers(event).unwrap_or_default();
            if self.field.is_none() && !matches!(self.kind, Kind::Canvas) {
                let count = match self.kind {
                    Kind::Hierarchy => self.rows(&s).len() + 3,
                    Kind::Palette => s.palette.len(),
                    _ => inspector_fields(&s).len(),
                };
                let current = if matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_row < count.saturating_sub(3)
                {
                    self.rows(&s)
                        .iter()
                        .position(|(_, node)| *node == s.selected)
                        .unwrap_or(self.keyboard_row)
                } else {
                    self.keyboard_row
                };
                let next = if key_action(&s, event, UiAuthorKeyAction::NavigateUp) {
                    Some(current.saturating_sub(1))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateDown) {
                    Some((current + 1).min(count.saturating_sub(1)))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateHome) {
                    Some(0)
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateEnd) {
                    Some(count.saturating_sub(1))
                } else {
                    None
                };
                if let Some(row) = next.filter(|_| count > 0) {
                    self.keyboard_row = row;
                    self.keyboard_revision = Some(s.revision);
                    if matches!(self.kind, Kind::Hierarchy) {
                        if let Some((_, node)) = self.rows(&s).get(row) {
                            Self::select(&mut s, *node, key_modifiers);
                        }
                    }
                    self.reveal_row(row);
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(index) = self.keyboard_row.checked_sub(self.rows(&s).len()) {
                        if let Some(action) = hierarchy_command(&s, index) {
                            s.actions.push(action);
                        }
                    }
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Palette)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(action) = palette_command(&s, self.keyboard_row) {
                        s.actions.push(action);
                    }
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Inspector)
                    && count > 0
                    && self.keyboard_revision == Some(s.revision)
                    && !s.read_only
                    && !s.busy
                {
                    let row = self.keyboard_row.min(count - 1);
                    self.reveal_row(row);
                    self.begin_field(&mut s, row, ctx);
                    ctx.stop_propagation();
                    return;
                }
            }
            if key_action(&s, event, UiAuthorKeyAction::Delete)
                && !s.input_actions.author_shortcuts_managed
                && self.field.is_none()
                && !s.read_only
                && !s.busy
            {
                if !s.selected_nodes.is_empty() {
                    let revision = s.revision;
                    let nodes = s.selected_nodes.clone();
                    s.actions
                        .push(UiAuthorAction::DeleteMany { nodes, revision });
                }
            }
            if key_action(&s, event, UiAuthorKeyAction::Confirm) && !s.read_only && !s.busy {
                if let Some(key) = self.field.take() {
                    let value = self.field_input.text().to_owned();
                    self.field_input
                        .update_interaction(eui::EventState::default());
                    self.field_input.set_enabled(false);
                    if key == "父容器" {
                        match reparent_command(&s, &value) {
                            Ok(action) => s.actions.push(action),
                            Err(error) => s.error = Some(error),
                        }
                    } else if matches!(key.as_str(), "锚点预设" | "宽度单位" | "高度单位")
                    {
                        self.drag = None;
                        self.clear_transient();
                        match lower_layout_tool(&s, &key, &value, self.field_geometry) {
                            Ok(edits) => {
                                let revision = s.revision;
                                s.actions.push(UiAuthorAction::SetSlots {
                                    edits,
                                    revision,
                                    generation: self.field_geometry,
                                });
                            }
                            Err(error) => s.error = Some(error),
                        }
                    } else if let (Some((property, value)), Some(node)) =
                        (property_edit(&key, &value), s.selected)
                    {
                        let revision = s.revision;
                        s.actions.push(UiAuthorAction::SetProperty {
                            node,
                            revision,
                            property,
                            value,
                        });
                    } else if let Some(document) = &s.document {
                        let edits = s
                            .selected_nodes
                            .iter()
                            .map(|node| {
                                Some((*node, edit_field(*document.layout(*node)?, &key, &value)?))
                            })
                            .collect::<Option<Vec<_>>>();
                        if let Some(edits) = edits.filter(|edits| !edits.is_empty()) {
                            let revision = s.revision;
                            s.actions.push(UiAuthorAction::SetSlots {
                                edits,
                                revision,
                                generation: None,
                            });
                        } else {
                            s.error = Some("字段格式或布局数值无效；所有选中项均保持原值".into());
                        }
                    }
                }
            }
        }
        if let Some(wheel) = editor_input::wheel(event) {
            match self.kind {
                Kind::Canvas => {
                    // The editor canvas is direct-manipulation content: the view follows
                    // the gesture, while normalized wheel deltas describe scroll motion.
                    s.pan -= wheel.delta;
                    s.pan_inertia.push(-wheel.delta, 1. / 60.);
                    self.drag = None;
                    self.clear_transient();
                }
                _ => {
                    self.scroll = (self.scroll - wheel.delta.y).max(0.);
                    if self.field.is_some() {
                        ctx.request_layout();
                    }
                }
            }

            ctx.stop_propagation();
        }
        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };
        if pointer.phase == editor_input::PointerPhase::Cancel {
            self.drag = None;
            self.clear_transient();
            ctx.release_pointer();
            return;
        }
        if pointer.phase == editor_input::PointerPhase::Begin {
            ctx.request_focus();
            if matches!(self.kind, Kind::Inspector) {
                if let Some((popup_row, revision, selection)) = self.preset_popup.take() {
                    if revision == s.revision && selection == s.selected_nodes {
                        let bounds = self.preset_popup_bounds(popup_row);
                        if let Some(preset) = AnchorPresetPicker::hit(bounds, pointer.position) {
                            let lease = s
                                .preview
                                .as_ref()
                                .and_then(|p| p.geometry())
                                .map(|g| g.generation);
                            let revision = s.revision;
                            match lower_layout_tool(&s, "锚点预设", preset, lease) {
                                Ok(edits) => s.actions.push(UiAuthorAction::SetSlots {
                                    edits,
                                    revision,
                                    generation: lease,
                                }),
                                Err(error) => s.error = Some(error),
                            }
                            s.epoch = s.epoch.wrapping_add(1);
                            ctx.stop_propagation();
                            return;
                        }
                    }
                }
            }
            let local = pointer.position - self.bounds.min;
            let row = ((local.y - 42. + self.scroll) / 26.).floor() as isize;
            match self.kind {
                Kind::Hierarchy => {
                    if row >= 0 {
                        let rows = self.rows(&s);
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some((_, id)) = rows.get(row as usize) {
                            Self::select(&mut s, *id, pointer.modifiers);
                        } else if !s.read_only && !s.busy {
                            let index = row as usize;
                            if index < rows.len() + 3 {
                                if let Some(action) = hierarchy_command(&s, index - rows.len()) {
                                    s.actions.push(action);
                                }
                            }
                        }
                    }
                }
                Kind::Palette => {
                    if row >= 0 {
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some(action) = palette_command(&s, row as usize) {
                            s.actions.push(action);
                        }
                    }
                }
                Kind::Inspector => {
                    if !s.read_only && !s.busy && row >= 0 {
                        let index = row as usize;
                        if inspector_fields(&s)
                            .get(index)
                            .is_some_and(|(key, _)| key == "锚点预设")
                        {
                            self.keyboard_row = index;
                            self.keyboard_revision = Some(s.revision);
                            self.preset_popup = Some((index, s.revision, s.selected_nodes.clone()));
                            s.epoch = s.epoch.wrapping_add(1);
                            ctx.stop_propagation();
                            return;
                        }
                        if let Some((key, value)) = inspector_fields(&s).get(index)
                            && let Some(axis) = alignment_axis(key)
                        {
                            let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
                            let row_rect = Rect::from_min_max(
                                Vec2::new(self.bounds.min.x + 4., y - 3.),
                                Vec2::new(self.bounds.max.x - 4., y + 22.),
                            );
                            let picker = AlignmentStrip {
                                axis,
                                selected: AlignmentChoice::parse(value),
                                enabled: true,
                            };
                            if let Some(choice) =
                                picker.hit(AlignmentStrip::bounds(row_rect), pointer.position)
                            {
                                self.keyboard_row = index;
                                self.keyboard_revision = Some(s.revision);
                                if choose_alignment(&mut s, key, choice) {
                                    s.epoch = s.epoch.wrapping_add(1);
                                }
                                ctx.stop_propagation();
                                return;
                            }
                        }
                        self.begin_field(&mut s, row as usize, ctx);
                    }
                }
                Kind::Toolbar => {}
                Kind::Canvas => {
                    if s.mode == UiAuthorMode::Design {
                        let point = self.point(pointer.position, &s);
                        let hit = s.preview.as_ref().and_then(|p| p.geometry()).and_then(|g| {
                            let order = self.rows(&s);
                            order
                                .iter()
                                .rev()
                                .filter_map(|(_, id)| id.and_then(|id| g.nodes.get(&id)))
                                .find(|n| n.contains_visible_point(point))
                                .map(|n| (n.node, n.actual_bounds, g.generation))
                        });
                        Self::select(&mut s, hit.map(|h| h.0), pointer.modifiers);
                        if let Some((node, bounds, generation)) = hit {
                            if !s.read_only && !s.busy {
                                if let Some(slot) = incoming(&s) {
                                    let resize = s.selected_nodes.len() == 1
                                        && (point - bounds.max).length() < 12.;
                                    let group = selected_move_roots(&s);
                                    if !pointer.modifiers.shift
                                        && !pointer.modifiers.control
                                        && !pointer.modifiers.command
                                        && !group.is_empty()
                                        && (group.iter().all(|(_, slot)| {
                                            matches!(slot, StoredSlot::Anchor { .. })
                                        }) || resize)
                                    {
                                        self.drag = Some(Drag {
                                            node,
                                            revision: s.revision,
                                            generation,
                                            view_pan: s.pan,
                                            view_zoom: s.zoom,
                                            start: point,
                                            bounds,
                                            slot,
                                            current: slot,
                                            resize,
                                            group_current: group.clone(),
                                            group,
                                            selection: s.selected_nodes.clone(),
                                        });
                                        ctx.capture_pointer();
                                    }
                                }
                            }
                        }
                    } else {
                        let point = self.point(pointer.position, &s);
                        let viewport = s.viewport;
                        if let Some(preview) = &mut s.preview {
                            let _ = preview.update(
                                viewport,
                                eui::UiInput {
                                    pointer: Some(eui::PointerState {
                                        position: point,
                                        pressed: true,
                                        released: false,
                                    }),
                                    pointer_pressed: true,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }

            ctx.stop_propagation();
        }
        if pointer.phase == editor_input::PointerPhase::Update {
            let point = self.point(pointer.position, &s);
            if let Some(d) = &mut self.drag {
                let delta = point - d.start;
                d.current = d.slot;
                if d.resize {
                    if let Some(i) = item_mut(&mut d.current) {
                        i.width = StoredLength::Pixels((d.bounds.width() + delta.x).max(0.));
                        i.height = StoredLength::Pixels((d.bounds.height() + delta.y).max(0.));
                    }
                    if let StoredSlot::Anchor { x, y, pivot, .. } = &mut d.current {
                        for (axis, delta, pivot) in [(x, delta.x, pivot[0]), (y, delta.y, pivot[1])]
                        {
                            match axis {
                                StoredAnchorAxis::Point { offset, .. } => *offset += delta * pivot,
                                StoredAnchorAxis::Stretch { end_inset, .. } => *end_inset -= delta,
                            }
                        }
                    }
                } else if let StoredSlot::Anchor { x, y, .. } = &mut d.current {
                    fn shift(a: &mut StoredAnchorAxis, v: f32) {
                        match a {
                            StoredAnchorAxis::Point { offset, .. } => *offset += v,
                            StoredAnchorAxis::Stretch {
                                start_inset,
                                end_inset,
                                ..
                            } => {
                                *start_inset += v;
                                *end_inset -= v;
                            }
                        }
                    }
                    shift(x, delta.x);
                    shift(y, delta.y);
                }
                if let Some(doc) = &s.document {
                    let mut draft = (**doc).clone();
                    d.group_current = if d.resize {
                        vec![(d.node, d.current)]
                    } else {
                        d.group
                            .iter()
                            .map(|(id, slot)| (*id, translated_slot(*slot, delta)))
                            .collect()
                    };
                    if draft
                        .set_layouts(
                            d.group_current.clone(),
                            &s.registry,
                            LayoutBudget::default(),
                        )
                        .is_err()
                    {
                        self.clear_transient();
                        return;
                    }
                    if let Some(preview) = &mut self.transient {
                        if preview
                            .apply_layout_slots(&d.group_current, s.viewport)
                            .is_err()
                        {
                            self.clear_transient();
                        }
                    }
                    if self.transient.is_none() {
                        self.transient = LayoutPreview::build_with_shared_resources(
                            &draft,
                            s.revision,
                            &s.registry,
                            LayoutBudget::default(),
                            s.font.clone(),
                            s.images.clone(),
                        )
                        .ok()
                        .and_then(|mut p| p.arrange(s.viewport).ok().map(|_| p));
                        if self.transient.is_some() {
                            self.transient_revision = Some(s.revision);
                        }
                    }
                }
            }
        }
        if pointer.phase == editor_input::PointerPhase::End {
            if let Some(d) = self.drag.take() {
                if Self::valid_drag(&s, &d)
                    && d.group != d.group_current
                    && d.group_current
                        .iter()
                        .all(|(_, slot)| slot.to_eui().is_ok())
                {
                    if d.selection.len() == 1 {
                        let (node, slot) = d.group_current[0];
                        s.actions.push(UiAuthorAction::SetSlot {
                            node,
                            revision: d.revision,
                            generation: Some(d.generation),
                            slot,
                        });
                    } else {
                        s.actions.push(UiAuthorAction::SetSlots {
                            edits: d.group_current,
                            revision: d.revision,
                            generation: Some(d.generation),
                        });
                    }
                }
                ctx.release_pointer();
            } else if matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview {
                let point = self.point(pointer.position, &s);
                let viewport = s.viewport;
                if let Some(preview) = &mut s.preview {
                    let _ = preview.update(
                        viewport,
                        eui::UiInput {
                            pointer: Some(eui::PointerState {
                                position: point,
                                pressed: false,
                                released: true,
                            }),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiInput, UiKey};
    #[test]
    fn ui_basics_managed_delete_never_double_dispatches_canvas_action() {
        let (views, mut scene, node) = canvas_fixture();
        views.set_selection(Some(node));
        scene.update(Vec2::new(600., 400.), Default::default());
        let canvas = views.canvas_widget_id(&scene).unwrap();
        scene.request_focus(canvas);
        scene.update(Vec2::new(600., 400.), Default::default());
        views.set_input_actions(UiAuthorInputActions {
            author_shortcuts_managed: true,
            delete: true,
            ..Default::default()
        });
        for key in [UiKey::Delete, UiKey::Backspace] {
            scene.update_with_event(
                Vec2::new(600., 400.),
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        }
        assert!(views.drain_actions().is_empty());
        views.set_input_actions(UiAuthorInputActions {
            delete: true,
            ..Default::default()
        });
        scene.update_with_event(
            Vec2::new(600., 400.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key: UiKey::Delete,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::DeleteMany { nodes, .. }] if nodes == &[node])
        );
    }

    #[test]
    fn ui_basics_rename_api_uses_real_field_and_respects_preview_readonly() {
        let (views, mut scene, _) = inspector_fixture();
        assert!(views.is_design_mode());
        assert!(!views.has_active_edit(&scene));
        assert!(views.begin_rename(&mut scene));
        assert!(views.has_active_edit(&scene));
        scene.update(Vec2::new(360., 600.), Default::default());
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert_eq!(view.field.as_deref(), Some("名称"));
        assert_eq!(scene.focused_widget(), Some(view.field_input.id()));
        views.set_read_only(true);
        assert!(!views.begin_rename(&mut scene));
        views.set_read_only(false);
        views.state.borrow_mut().mode = UiAuthorMode::Preview;
        assert!(!views.is_design_mode());
        assert!(!views.begin_rename(&mut scene));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn author_hierarchy_semantics_selects_stable_identity_and_rejects_removed_rows() {
        let (views, _, node) = canvas_fixture();
        let mut view = AuthorView::new(Kind::Hierarchy, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 200.)));
        assert_eq!(view.semantics().role, eui::SemanticsRole::Tree);
        let rows = view.semantics_children();
        let index = view
            .rows(&views.state.borrow())
            .iter()
            .position(|(_, id)| *id == Some(node))
            .unwrap();
        let id = rows[index].id;
        assert_eq!(view.semantics_children()[index].id, id);
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
                .is_some()
        );
        assert_eq!(views.state.borrow().selected, Some(node));
        // Read-only authoring still permits selection, while writes remain gated.
        views.state.borrow_mut().read_only = true;
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Focus)
                .is_some()
        );
        views.set_document(None, 99);
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
                .is_none()
        );
    }
    #[test]
    fn inspector_keyboard_enters_real_input_and_readonly_blocks_entry() {
        let (views, mut scene, _) = inspector_fixture();
        scene.update(
            Vec2::new(360., 600.),
            pointer(Vec2::new(20., 12.), true, false),
        );
        scene.update(
            Vec2::new(360., 600.),
            pointer(Vec2::new(20., 12.), false, true),
        );
        let key = |scene: &mut eui::UiScene, key| {
            scene.update_with_event(
                Vec2::new(360., 600.),
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        };
        key(&mut scene, UiKey::Home);
        key(&mut scene, UiKey::Enter);
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert!(view.field.is_some());
        assert_eq!(scene.focused_widget(), Some(view.field_input.id()));
        assert_eq!(
            view.field.as_deref(),
            Some(inspector_fields(&views.state.borrow())[0].0.as_str())
        );
        key(&mut scene, UiKey::Escape);
        assert!(views.drain_actions().is_empty());
        views.state.borrow_mut().read_only = true;
        key(&mut scene, UiKey::Enter);
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert!(view.field.is_none());
        assert!(
            view.semantics_children()
                .iter()
                .all(|node| !node.enabled && node.semantics.read_only)
        );
    }
    #[test]
    fn inspector_ax_activation_focuses_retained_input_and_rejects_old_or_readonly_targets() {
        let (views, scene, _) = inspector_fixture();
        let mut runtime = eui::UiRuntime::new(scene);
        let field_id = |runtime: &eui::UiRuntime| {
            runtime
                .scene()
                .semantics_tree()
                .unwrap()
                .children
                .into_iter()
                .find(|n| n.semantics.label.as_deref() == Some("名称"))
                .unwrap()
                .id
        };
        let target = field_id(&runtime);
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(360., 600.));
        let view = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap();
        assert_eq!(view.field.as_deref(), Some("名称"));
        assert_eq!(
            runtime.scene().focused_widget(),
            Some(view.field_input.id())
        );
        let doc = views.state.borrow().document.clone();
        views.set_document(doc, 44);
        views.invalidate_changed_views(runtime.scene_mut());
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(360., 600.));
        assert!(
            runtime
                .scene()
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .field
                .is_none()
        );
        let target = field_id(&runtime);
        views.set_read_only(true);
        views.invalidate_changed_views(runtime.scene_mut());
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target,
            action: eui::SemanticsAction::Focus,
        });
        runtime.update(Vec2::new(360., 600.));
        assert!(
            runtime
                .scene()
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .field
                .is_none()
        );
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn hierarchy_visible_clone_command_works_by_keyboard_and_accessibility_once() {
        let (views, _, node) = canvas_fixture();
        views.set_selection(Some(node));
        let scene = eui::UiScene::new(AuthorView::new(Kind::Hierarchy, views.state.clone()));
        let mut runtime = eui::UiRuntime::new(scene);
        runtime.update(Vec2::new(300., 500.));
        let clone_id = runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .children
            .into_iter()
            .find(|n| n.semantics.label.as_deref() == Some("复制选中节点"))
            .unwrap()
            .id;
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Focus,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(views.drain_actions().is_empty());
        for key in [UiKey::End, UiKey::ArrowUp, UiKey::ArrowUp, UiKey::Enter] {
            runtime.scene_mut().update_with_event(
                Vec2::new(300., 500.),
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        }
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, revision: 7 }] if *actual == node)
        );
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, .. }] if *actual == node)
        );
        views.set_read_only(true);
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn hierarchy_commands_and_reparent_validate_author_snapshot() {
        let (views, _, node) = canvas_fixture();
        views.set_selection(Some(node));
        let root = views.state.borrow().document.as_ref().unwrap().root;
        assert!(
            matches!(hierarchy_command(&views.state.borrow(), 0), Some(UiAuthorAction::Clone { node: id, revision: 7 }) if id == node)
        );
        assert!(hierarchy_command(&views.state.borrow(), 1).is_none());
        assert!(hierarchy_command(&views.state.borrow(), 2).is_none());
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let mut parent = ui_editor::layout_document::UiLayoutNode::new("AnchorPanel");
        parent.name = "新父容器".into();
        let parent_id = parent.id;
        doc.nodes
            .get_mut(&root)
            .unwrap()
            .children
            .push(ui_editor::layout_document::ChildLink {
                child: parent_id,
                slot: StoredSlot::Anchor {
                    item: Default::default(),
                    x: Default::default(),
                    y: Default::default(),
                    pivot: [0., 0.],
                },
            });
        doc.nodes.insert(parent_id, parent);
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(node));
        assert!(matches!(
            hierarchy_command(&views.state.borrow(), 2),
            Some(UiAuthorAction::Reorder { index: 1, .. })
        ));
        assert!(
            matches!(reparent_command(&views.state.borrow(), "新父容器"), Ok(UiAuthorAction::Reparent { parent, index: 0, reset_layout: true, .. }) if parent == parent_id)
        );
        assert!(reparent_command(&views.state.borrow(), "不存在").is_err());
        views.set_selection(Some(parent_id));
        assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
        views.set_selections(Some(node), vec![node, parent_id]);
        assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
        assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
        views.set_selection(Some(node));
        views.set_read_only(true);
        assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
    }
    fn text_preview_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
        let (views, mut scene, node) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
        doc.nodes.get_mut(&node).unwrap().text = "original".into();
        views.set_document(Some(Arc::new(doc)), 9);
        views.state.borrow_mut().mode = UiAuthorMode::Preview;
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), true, false),
        );
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), false, true),
        );
        (views, scene, node)
    }
    fn preview_text(views: &UiAuthorViews, node: UiNodeId) -> String {
        let s = views.state.borrow();
        let preview = s.preview.as_ref().unwrap();
        let widget = preview.geometry().unwrap().nodes[&node].widget;
        preview
            .scene()
            .with_widget(widget, |w| {
                w.as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }
    fn preview_command(
        views: &UiAuthorViews,
        scene: &mut eui::UiScene,
        command: eui::UiCommand,
    ) -> eui::UiFrame {
        let mut frame = scene.update_with_event(
            Vec2::new(600., 400.),
            eui::UiInput::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command,
                text: None,
            }),
        );
        views.merge_platform_frame(&mut frame);
        frame
    }
    #[test]
    fn preview_platform_requests_once_cut_failure_and_async_paste() {
        let (views, mut scene, node) = text_preview_fixture();
        preview_command(&views, &mut scene, eui::UiCommand::SelectAll);
        let context = views.clipboard_context().unwrap();
        assert_eq!(context.2.selected_text.as_deref(), Some("original"));
        let cut = preview_command(&views, &mut scene, eui::UiCommand::Cut);
        assert_eq!(cut.clipboard_requests.len(), 1);
        assert_eq!(cut.clipboard_requests[0].session, context.0);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.complete_clipboard(
            cut.clipboard_requests[0].completion(Err(eui::ClipboardFailure::Unavailable))
        ));
        let mut frame = eui::UiFrame::default();
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert_eq!(frame.clipboard_reports.len(), 1);
        let mut next = eui::UiFrame::default();
        views.merge_platform_frame(&mut next);
        assert!(next.clipboard_requests.is_empty() && next.clipboard_reports.is_empty());
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        assert_eq!(paste.clipboard_requests.len(), 1);
        views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("pasted".into()))));
        views.merge_platform_frame(&mut next);
        assert_eq!(preview_text(&views, node), "pasted");
        assert!(next.animations_active);
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn preview_focus_loss_and_rebuild_reject_old_clipboard_and_transform_ime() {
        let (views, mut scene, node) = text_preview_fixture();
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("stale".into()))));
        let mut frame = scene.update(
            Vec2::new(600., 400.),
            eui::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.clipboard_context().is_none());
        assert!(
            frame
                .clipboard_reports
                .iter()
                .any(|r| matches!(r.status, eui::ClipboardStatus::Rejected(_)))
        );
        scene.update(
            Vec2::new(600., 400.),
            eui::UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        );
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        let doc = views.state.borrow().document.clone();
        views.set_document(doc, 10);
        assert!(!views.complete_clipboard(
            paste.clipboard_requests[0].completion(Ok(Some("wrong document".into())))
        ));
        assert_eq!(preview_text(&views, node), "original");
        // Re-focus the new runtime and verify local caret to host coordinate mapping.
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), true, false),
        );
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), false, true),
        );
        let mut frame = scene.update_with_event(
            Vec2::new(600., 400.),
            eui::UiInput::default(),
            UiEventKind::Ime(eui::UiImeEvent {
                preedit: "拼音".into(),
                cursor: Some((0, 6)),
            }),
        );
        let local = views.state.borrow().platform.ime_position.unwrap();
        {
            let mut s = views.state.borrow_mut();
            s.pan = Vec2::new(51., 19.);
            s.zoom = 1.75;
        }
        views.merge_platform_frame(&mut frame);
        assert_eq!(frame.ime_position, Some(Vec2::new(51., 19.) + local * 1.75));
    }
    fn inspector_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
        let (views, _, node) = canvas_fixture();
        views.set_selection(Some(node));
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Inspector, views.state.clone()));
        scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        (views, scene, node)
    }
    #[test]
    fn overlay_alignment_strip_emits_one_revision_bound_slot_intent_without_editing_author() {
        use ui_editor::layout_document::{ChildLink, UiLayoutNode};
        let views = UiAuthorViews::new();
        let mut doc = LayoutDocument::new("测试", UiLayoutNode::new("OverlayPanel"));
        let button = UiLayoutNode::new("Button");
        let node = button.id;
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: node,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
            });
        doc.nodes.insert(node, button);
        views.set_document(Some(Arc::new(doc)), 7);
        views.set_selection(Some(node));
        let fields = inspector_fields(&views.state.borrow());
        assert!(fields.iter().any(|(key, _)| key == "Slot（OverlayPanel）"));
        let row = fields
            .iter()
            .position(|(key, _)| key == "水平对齐")
            .unwrap();
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Inspector, views.state.clone()));
        scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        let x = 204. + 2. * 36. + 18.; // End segment in the 144 px value strip.
        let y = 42. + row as f32 * 26. + 9.;
        scene.update(Vec2::new(360., 600.), pointer(Vec2::new(x, y), true, false));
        scene.update(Vec2::new(360., 600.), pointer(Vec2::new(x, y), false, true));
        assert_eq!(
            views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .layout(node)
                .unwrap(),
            &StoredSlot::Overlay {
                item: StoredItemLayout::default(),
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            }
        );
        assert!(
            matches!(views.drain_actions().as_slice(),[UiAuthorAction::SetSlot {node: actual,revision:7,slot:StoredSlot::Overlay{horizontal:StoredAlign::End,vertical:StoredAlign::Start,..},..}] if *actual == node)
        );
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views.set_selection(Some(root));
        assert!(
            !inspector_fields(&views.state.borrow())
                .iter()
                .any(|(key, _)| key.starts_with("Slot（"))
        );
    }
    fn begin_field(views: &UiAuthorViews, scene: &mut eui::UiScene, key: &str) {
        let row = inspector_fields(&views.state.borrow())
            .iter()
            .position(|(k, _)| k == key)
            .unwrap();
        let pos = Vec2::new(20., 46. + row as f32 * 26.);
        scene.update(Vec2::new(360., 600.), pointer(pos, true, false));
        scene.update(Vec2::new(360., 600.), pointer(pos, false, true));
        let child = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .field_input
            .id();
        assert_eq!(scene.focused_widget(), Some(child));
    }
    fn field_text(scene: &eui::UiScene) -> String {
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .field_input
            .text()
            .to_owned()
    }
    fn command(scene: &mut eui::UiScene, command: eui::UiCommand) -> eui::UiFrame {
        scene.update_with_event(
            Vec2::new(360., 600.),
            eui::UiInput::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command,
                text: None,
            }),
        )
    }
    #[test]
    fn inspector_editor_fills_the_value_column_and_wheel_over_it_scrolls_the_row() {
        let (views, mut scene, _) = inspector_fixture();
        begin_field(&views, &mut scene, "名称");
        let before = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .field_input
            .bounds();
        assert_eq!(before.width(), 250.0);
        assert_eq!(before.height(), 24.0);
        scene.update(
            Vec2::new(360.0, 600.0),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: before.min + Vec2::new(10.0, 10.0),
                    pressed: false,
                    released: false,
                }),
                scroll_delta: Vec2::new(0.0, -26.0),
                ..Default::default()
            },
        );
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert_eq!(view.scroll, 26.0);
        assert_eq!(view.field_input.bounds().min.y, before.min.y - 26.0);
        assert!(view.field.is_some());
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_real_text_input_clipboard_and_exactly_once_commit() {
        let (views, mut scene, node) = inspector_fixture();
        begin_field(&views, &mut scene, "名称");
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    insert: Some("Hello 世界".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        command(&mut scene, eui::UiCommand::SelectAll);
        let copy = command(&mut scene, eui::UiCommand::Copy);
        assert_eq!(copy.clipboard_requests.len(), 1);
        scene.complete_clipboard(
            copy.clipboard_requests[0].completion(Err(eui::ClipboardFailure::Unavailable)),
        );
        let cut = command(&mut scene, eui::UiCommand::Cut);
        assert_eq!(cut.clipboard_requests.len(), 1);
        assert_eq!(field_text(&scene), "Hello 世界");
        scene.complete_clipboard(
            cut.clipboard_requests[0].completion(Err(eui::ClipboardFailure::Unavailable)),
        );
        scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        assert_eq!(field_text(&scene), "Hello 世界");
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [UiAuthorAction::SetProperty { node: n, property, value: cell_semantics::SemanticValue::Text(value), .. }] if *n == node && property == "name" && value == "Hello 世界"),
            "{actions:?}"
        );
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                activate: true,
                ..Default::default()
            },
        );
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn inspector_paste_rejects_same_text_new_field_and_revision_change() {
        let (views, mut scene, _) = inspector_fixture();
        begin_field(&views, &mut scene, "名称");
        let request = command(&mut scene, eui::UiCommand::Paste)
            .clipboard_requests
            .remove(0);
        let old_text = field_text(&scene);
        begin_field(&views, &mut scene, "名称");
        assert_eq!(field_text(&scene), old_text);
        scene.complete_clipboard(request.completion(Ok(Some("stale".into()))));
        let frame = scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        assert_eq!(field_text(&scene), old_text);
        assert!(
            frame
                .clipboard_reports
                .iter()
                .any(|r| matches!(r.status, eui::ClipboardStatus::Rejected(_)))
        );
        let request = command(&mut scene, eui::UiCommand::Paste)
            .clipboard_requests
            .remove(0);
        let doc = views.state.borrow().document.clone();
        views.set_document(doc, 8);
        views.invalidate_changed_views(&mut scene);
        scene.complete_clipboard(request.completion(Ok(Some("stale".into()))));
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert!(views.drain_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .field
                .is_none()
        );
    }
    #[test]
    fn inspector_escape_focus_loss_and_idle_reuse_leave_no_draft_or_commit() {
        let (views, mut scene, _) = inspector_fixture();
        let size = Vec2::new(360., 600.);
        for escape in [true, false] {
            begin_field(&views, &mut scene, "名称");
            scene.update(
                size,
                eui::UiInput {
                    text_edit: Some(eui::TextEditState {
                        insert: Some("很长的字段内容".repeat(200)),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
            scene.update_with_event(
                size,
                eui::UiInput::default(),
                UiEventKind::Ime(eui::UiImeEvent {
                    preedit: "候选".into(),
                    cursor: Some((0, 6)),
                }),
            );
            let field = &scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .field_input;
            assert!(!field.is_multiline());
            assert!(field.bounds().max.x <= size.x);
            scene.update(
                size,
                eui::UiInput {
                    cancel: escape,
                    window_focused: (!escape).then_some(false),
                    ..Default::default()
                },
            );
            assert!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .field
                    .is_none()
            );
            assert!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .field_input
                    .preedit()
                    .is_empty()
            );
            assert!(views.drain_actions().is_empty());
            scene.update(
                size,
                eui::UiInput {
                    window_focused: Some(true),
                    delta_seconds: 1.,
                    ..Default::default()
                },
            );
            scene.update(size, eui::UiInput::default());
            let idle = scene.update(size, eui::UiInput::default());
            assert!(!idle.mesh_changed);
            assert_eq!(idle.timings.tree_nodes_visited, 0);
        }
    }
    #[test]
    fn preview_design_mode_invalidates_pending_completion_and_discards_user_actions() {
        let (views, mut scene, node) = text_preview_fixture();
        let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
            .clipboard_requests
            .remove(0);
        views.complete_clipboard(request.completion(Ok(Some("old mode".into()))));
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(20., 15.), true, false),
        );
        let mut frame = eui::UiFrame::default();
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.clipboard_context().is_none());
        let mut inner = eui::UiFrame::default();
        inner.actions.push(
            eui::UiAction::new(WidgetId::new_v4(), eui::UiActionKind::Custom)
                .with_value(eui::UiActionValue::Text("project-delete".into())),
        );
        views.state.borrow_mut().collect_platform(inner);
        views.merge_platform_frame(&mut frame);
        assert!(frame.actions.is_empty());
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn edits_preserve_other_fields_and_validate() {
        let slot = StoredSlot::Linear {
            item: StoredItemLayout {
                margin: [1., 2., 3., 4.],
                ..Default::default()
            },
            grow: 2.,
            cross_align: StoredAlign::Center,
        };
        let changed = edit_field(slot, "宽度", "35%").unwrap();
        assert_eq!(changed.item().unwrap().margin, [1., 2., 3., 4.]);
        assert_eq!(changed.item().unwrap().width, StoredLength::Percent(0.35));
        assert!(matches!(
            changed,
            StoredSlot::Linear {
                grow: 2.,
                cross_align: StoredAlign::Center,
                ..
            }
        ));
        assert!(edit_field(slot, "宽度", "NaN").is_none());
        assert!(edit_field(slot, "扩展权重", "-1").is_none());
    }
    #[test]
    fn readonly_state_and_document_are_not_mutated_by_field_edit() {
        let views = UiAuthorViews::new();
        views.set_read_only(true);
        assert!(views.drain_actions().is_empty());
        assert!(edit_field(StoredSlot::Content {}, "宽度", "10px").is_none());
    }
    fn canvas_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
        use ui_editor::layout_document::{ChildLink, UiLayoutNode};
        let views = UiAuthorViews::new();
        let mut doc = LayoutDocument::new("测试", UiLayoutNode::new("AnchorPanel"));
        let button = UiLayoutNode::new("Button");
        let id = button.id;
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: id,
                slot: StoredSlot::Anchor {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(100.),
                        height: StoredLength::Pixels(40.),
                        ..Default::default()
                    },
                    x: StoredAnchorAxis::default(),
                    y: StoredAnchorAxis::default(),
                    pivot: [0., 0.],
                },
            });
        doc.nodes.insert(id, button);
        views.set_document(Some(Arc::new(doc)), 7);
        assert!(
            views.state.borrow().error.is_none(),
            "{:?}",
            views.state.borrow().error
        );
        let scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        (views, scene, id)
    }
    fn pointer(position: Vec2, down: bool, up: bool) -> eui::UiInput {
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }
    #[test]
    fn canvas_guides_keep_grid_spacing_readable_across_zoom() {
        for zoom in [0.05, 0.25, 1.0, 2.0, 8.0] {
            let step = canvas_grid_step(zoom);
            let pixels = step * zoom;
            assert!(step.is_finite() && step > 0.0);
            assert!((12.0..=48.0).contains(&pixels), "zoom={zoom} step={step}");
        }
        assert_eq!(canvas_ruler_value(0.0), "0");
        assert_eq!(canvas_ruler_value(100.0), "100");
    }
    #[test]
    fn canvas_pan_follows_direct_manipulation_direction() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18.0, 12.0),
                ..Default::default()
            },
        );
        assert_eq!(views.state.borrow().pan, Vec2::new(42.0, 12.0));
    }

    #[test]
    fn canvas_pan_keeps_gliding_after_trackpad_release() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18.0, 12.0),
                ..Default::default()
            },
        );
        let direct = views.state.borrow().pan;
        assert!(views.tick_pan_inertia(1. / 60.));
        let after_release = views.state.borrow().pan;
        assert!(after_release.x > direct.x && after_release.y < direct.y);
    }
    #[test]
    fn canvas_pinch_zoom_keeps_pointer_anchored() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, UiInput::default());
        let point = Vec2::new(260., 180.);
        let before = views.state.borrow();
        let before_document = (point - before.canvas_origin - before.pan) / before.zoom;
        drop(before);
        assert!(views.zoom_canvas_at(point, 1.5));
        let after = views.state.borrow();
        let after_document = (point - after.canvas_origin - after.pan) / after.zoom;
        assert!((after_document.x - before_document.x).abs() < 0.0001);
        assert!((after_document.y - before_document.y).abs() < 0.0001);
        assert_eq!(after.zoom, 1.5);
    }
    #[test]
    fn drag_submits_once_on_release_and_keeps_snapshot_immutable() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(55., 44.), false, false));
        let transient_ids = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .transient
                .as_ref()
                .unwrap()
                .geometry()
                .unwrap()
                .nodes
                .values()
                .map(|node| node.widget)
                .collect::<Vec<_>>()
        };
        let first_ids = transient_ids(&scene);
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert_eq!(
            transient_ids(&scene),
            first_ids,
            "subsequent drag moves retain the preview tree"
        );
        assert!(views.drain_actions().is_empty());
        let original = *views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(id)
            .unwrap();
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0],UiAuthorAction::SetSlot{node,revision:7,generation:Some(_),slot:StoredSlot::Anchor{x:StoredAnchorAxis::Point{offset:25.,..},y:StoredAnchorAxis::Point{offset:15.,..},..}} if *node==id)
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .transient
                .is_some(),
            "keep the committed preview visible until the ProjectSession result arrives"
        );
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
        assert_eq!(
            *views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .layout(id)
                .unwrap(),
            original
        );
    }
    #[test]
    fn escape_and_readonly_cancel_drag_without_commit() {
        for cancel in [true, false] {
            let (views, mut scene, _) = canvas_fixture();
            let size = Vec2::new(600., 400.);
            scene.update(size, pointer(Vec2::new(40., 39.), true, false));
            views.drain_actions();
            scene.update(size, pointer(Vec2::new(65., 54.), false, false));
            if cancel {
                scene.update(
                    size,
                    eui::UiInput {
                        cancel: true,
                        ..Default::default()
                    },
                );
            } else {
                views.set_read_only(true);
            }
            scene.update(size, pointer(Vec2::new(65., 54.), false, true));
            assert!(views.drain_actions().is_empty());
        }
    }
    #[test]
    fn clean_canvas_reuses_second_frame_and_unchanged_setters_do_not_invalidate() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, eui::UiInput::default());
        views.set_selection(None);
        views.set_read_only(false);
        views.set_busy(false);
        views.set_error(None);
        views.invalidate_changed_views(&mut scene);
        let frame = scene.update(size, eui::UiInput::default());
        assert!(!frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
        views.set_busy(true);
        assert!(scene.root().is_dirty());
        views.invalidate_changed_views(&mut scene);
        let changed = scene.update(size, eui::UiInput::default());
        assert!(changed.mesh_changed);
        assert!(!scene.update(size, eui::UiInput::default()).mesh_changed);
    }
    #[test]
    fn preview_and_transient_use_host_resources() {
        let (views, mut scene, _) = canvas_fixture();
        let font = scene.font_atlas();
        let images = scene.image_atlas();
        views.set_resources(font.clone(), images.clone());
        {
            let s = views.state.borrow();
            let p = s.preview.as_ref().unwrap();
            assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
            assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
        }
        let epoch = views.state.borrow().epoch;
        views.set_resources(font.clone(), images.clone());
        assert_eq!(epoch, views.state.borrow().epoch);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let p = view.transient.as_ref().unwrap();
        assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
        assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
    }
    #[test]
    fn root_exposes_content_properties_without_incoming_slot() {
        let (views, _, _) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views.set_selection(Some(root));
        let rows = inspector_fields(&views.state.borrow());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, "名称");
        assert_eq!(rows[1].0, "文本");
        assert_eq!(
            property_edit("可见", "false"),
            Some(("visible".into(), cell_semantics::SemanticValue::Bool(false)))
        );
        assert!(property_edit("可见", "maybe").is_none());
    }
    #[test]
    fn preview_animation_ticks_preserve_pointer_position_and_press_state() {
        let (views, mut scene, _) = canvas_fixture();
        views.state.borrow_mut().mode = UiAuthorMode::Preview;
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        let expected = views.state.borrow().preview_pointer.unwrap();
        assert!(expected.pressed);
        scene
            .root_mut()
            .update_frame(0.016, eui::MotionTheme::default());
        let after = views.state.borrow().preview_pointer.unwrap();
        assert_eq!(expected.position, after.position);
        assert!(after.pressed);
        assert!(!after.released);
        scene.update(size, pointer(Vec2::new(40., 39.), false, true));
        assert!(!views.state.borrow().preview_pointer.unwrap().pressed);
    }
    #[test]
    fn switching_preview_back_to_design_clears_preview_input_and_restores_picking() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        {
            let mut state = views.state.borrow_mut();
            AuthorView::activate_toolbar(&mut state, 1);
        }
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        scene.update(size, pointer(Vec2::new(40., 39.), false, true));
        assert!(views.state.borrow().preview_pointer.is_some());
        {
            let mut state = views.state.borrow_mut();
            AuthorView::activate_toolbar(&mut state, 0);
        }
        assert_eq!(views.state.borrow().mode, UiAuthorMode::Design);
        assert!(!views.state.borrow().preview_focused);
        assert!(views.state.borrow().preview_pointer.is_none());
        views.set_selection(None);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        assert_eq!(views.state.borrow().selected, Some(id));
    }
    #[test]
    fn floating_toolbar_compacts_without_losing_actions_and_canvas_uses_full_origin() {
        let (views, _, _) = canvas_fixture();
        let mut toolbar = AuthorView::new(Kind::Toolbar, views.state.clone());
        for width in [450., 240., 150.] {
            toolbar.arrange_in_slot(Rect::from_min_max(
                Vec2::new(30., 20.),
                Vec2::new(30. + width, 56.),
            ));
            let nodes = toolbar.semantics_children();
            assert_eq!(nodes.len(), 6);
            for node in nodes {
                assert!(node.bounds.min.x >= 30. && node.bounds.max.x <= 30. + width);
            }
            let zoom = toolbar.semantics_children()[4].id;
            let before = views.state.borrow().zoom;
            toolbar
                .perform_semantics_action(zoom, &eui::SemanticsAction::Activate)
                .unwrap();
            assert!(views.state.borrow().zoom > before);
        }
        let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
        canvas.arrange_in_slot(Rect::from_min_max(
            Vec2::new(20., 50.),
            Vec2::new(620., 450.),
        ));
        let state = views.state.borrow();
        assert_eq!(
            canvas.point(canvas.bounds.min + state.pan, &state),
            Vec2::ZERO
        );
        assert_eq!(state.canvas_origin, canvas.bounds.min);
    }

    #[test]
    fn viewport_preset_arranges_preview_and_invalidates_drag_lease_without_document_edit() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        let old = views.geometry_generation().unwrap();
        let original = views.state.borrow().document.clone().unwrap();
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_some()
        );
        let mut tools = eui::UiScene::new(AuthorView::new(Kind::Toolbar, views.state.clone()));
        tools.update(
            Vec2::new(450., 36.),
            pointer(Vec2::new(270., 18.), true, false),
        );
        views.invalidate_changed_views(&mut scene);
        scene.update(size, eui::UiInput::default());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_none()
        );
        assert_ne!(views.geometry_generation(), Some(old));
        {
            let s = views.state.borrow();
            assert_eq!(s.viewport, Vec2::new(1024., 768.));
            assert_eq!(
                s.preview.as_ref().unwrap().geometry().unwrap().viewport,
                s.viewport
            );
            assert!(Arc::ptr_eq(&original, s.document.as_ref().unwrap()));
            assert_eq!(s.document.as_ref().unwrap().layout(id), original.layout(id));
        }
        tools.update(
            Vec2::new(450., 36.),
            pointer(Vec2::new(270., 18.), false, true),
        );
        assert!(views.drain_actions().is_empty());
        let lease = views.geometry_generation();
        tools.update(
            Vec2::new(450., 36.),
            pointer(Vec2::new(214., 18.), true, false),
        );
        assert_eq!(views.geometry_generation(), lease);
        assert_eq!(views.state.borrow().viewport, Vec2::new(1024., 768.));
    }
    #[test]
    fn palette_is_a_separate_accessible_view_and_rebind_discards_old_input() {
        let (views, _, _) = canvas_fixture();
        let palette = AuthorView::new(Kind::Palette, views.state.clone());
        let hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
        assert_eq!(palette.semantics_children().len(), 0);
        assert_eq!(
            hierarchy.semantics_children().len(),
            hierarchy.rows(&views.state.borrow()).len() + 3
        );
        let mut inspector = AuthorView::new(Kind::Inspector, views.state.clone());
        let id = inspector.id;
        let old_input = inspector.field_input.id();
        inspector.field = Some("old draft".into());
        inspector.keyboard_revision = Some(views.state.borrow().revision);
        let mut scene = eui::UiScene::new(inspector);
        let (next, _, _) = canvas_fixture();
        let old_palette_target = palette.palette_controls.as_ref().unwrap().id();
        let mut next_palette = AuthorView::new(Kind::Palette, next.state.clone());
        next_palette.id = palette.id;
        assert!(
            next_palette
                .perform_semantics_action(old_palette_target, &eui::SemanticsAction::Activate)
                .is_none()
        );
        next.rebind_sidebars(&mut scene, &[id]);
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<AuthorView>().unwrap();
                assert!(Rc::ptr_eq(&view.state, &next.state));
                assert!(view.field.is_none());
                assert!(view.keyboard_revision.is_none());
                assert_ne!(view.field_input.id(), old_input);
            })
            .unwrap();
        assert!(!views.state.borrow().view_ids.contains(&id));
        assert_eq!(
            next.state
                .borrow()
                .view_ids
                .iter()
                .filter(|candidate| **candidate == id)
                .count(),
            1
        );
        let canvas = next.canvas_widget();
        assert!(matches!(
            canvas.as_any().downcast_ref::<AuthorView>().unwrap().kind,
            Kind::Canvas
        ));
        assert!(Rc::ptr_eq(
            &canvas.as_any().downcast_ref::<AuthorView>().unwrap().state,
            &next.state
        ));
    }

    #[test]
    fn palette_uses_author_registry_and_defaults_to_root() {
        let (views, _, _) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        assert_eq!(
            views.state.borrow().palette,
            ui_editor::layout_document::author_widget_tags(&WidgetFactoryRegistry::new())
        );
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Palette, views.state.clone()));
        // First card below search and first Collapse heading.
        scene.update(
            Vec2::new(260., 500.),
            pointer(Vec2::new(30., 94.), true, false),
        );
        scene.update(
            Vec2::new(260., 500.),
            pointer(Vec2::new(30., 94.), false, true),
        );
        assert!(
            matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create{parent,..}] if *parent==root)
        );
    }
    #[test]
    fn selection_tools_preserve_other_slots_and_exclude_descendant_moves() {
        let (views, _, id) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views.set_selections(Some(id), vec![id, root]);
        let s = views.state.borrow();
        assert!(
            selected_move_roots(&s).is_empty(),
            "root selection cannot move the viewport root"
        );
        drop(s);
        views.set_selection(Some(id));
        let mut s = views.state.borrow_mut();
        AuthorView::select(
            &mut s,
            Some(root),
            eui::UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(s.selected_nodes.len(), 2);
        AuthorView::select(
            &mut s,
            Some(root),
            eui::UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert_eq!(s.selected_nodes, vec![id]);
        let original = *s.document.as_ref().unwrap().layout(id).unwrap();
        let changed = edit_field(original, "宽度", "50%").unwrap();
        if let (
            StoredSlot::Anchor {
                item: a,
                x: ax,
                y: ay,
                ..
            },
            StoredSlot::Anchor {
                item: b,
                x: bx,
                y: by,
                ..
            },
        ) = (original, changed)
        {
            assert_eq!(a.height, b.height);
            assert_eq!(a.margin, b.margin);
            assert_eq!((ax, ay), (bx, by));
        } else {
            panic!();
        }
    }
    #[test]
    fn presets_and_unit_conversion_require_current_geometry_and_keep_rect() {
        let (views, _, id) = canvas_fixture();
        views.set_selection(Some(id));
        let mut s = views.state.borrow_mut();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        let original = *s.document.as_ref().unwrap().layout(id).unwrap();
        for preset in [
            "左上",
            "上中",
            "右上",
            "左中",
            "居中",
            "右中",
            "左下",
            "下中",
            "右下",
            "横拉伸",
            "纵拉伸",
            "全拉伸",
        ] {
            assert!(
                lower_layout_tool(&s, "锚点预设", preset, Some(lease)).is_ok(),
                "{preset}"
            );
        }
        let percent = lower_layout_tool(&s, "宽度单位", "%", Some(lease)).unwrap()[0].1;
        assert!(
            matches!(percent, StoredSlot::Anchor { item: StoredItemLayout { width: StoredLength::Percent(v), .. }, .. } if (v - 0.125).abs() < 0.00001)
        );
        let auto = lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).unwrap()[0].1;
        assert!(matches!(
            auto,
            StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Auto,
                    ..
                },
                ..
            }
        ));
        assert!(lower_layout_tool(&s, "宽度单位", "%", None).is_err());
        cycle_viewport(&mut s);
        assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
        assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), original);
        s.read_only = true;
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_err());
    }
    #[test]
    fn anchor_popup_click_emits_one_revision_bound_command_without_mutating_document() {
        let (views, _, id) = canvas_fixture();
        views.set_selection(Some(id));
        let original = views.state.borrow().document.clone().unwrap();
        let revision = views.state.borrow().revision;
        let row = inspector_fields(&views.state.borrow())
            .iter()
            .position(|(key, _)| key == "锚点预设")
            .unwrap();
        let size = Vec2::new(360., 1000.);
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Inspector, views.state.clone()));
        scene.update(size, eui::UiInput::default());
        let y = 42. + row as f32 * 26. + 9.;
        scene.update(size, pointer(Vec2::new(24., y), true, false));
        scene.update(size, pointer(Vec2::new(24., y), false, true));
        let popup = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .preset_popup_bounds(row);
        let target = popup.min + Vec2::new(4. + 59. + 20., 4. + 27. + 12.);
        scene.update(size, pointer(target, true, false));
        scene.update(size, pointer(target, false, true));
        let actions = views.drain_actions();
        assert!(
            matches!(
                actions.as_slice(),
                [UiAuthorAction::SetSlots { edits, revision: actual, generation: Some(_) }]
                    if edits.len() == 1 && edits[0].0 == id && *actual == revision
            ),
            "{actions:?}, error={:?}",
            views.state.borrow().error
        );
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
    }
    #[test]
    fn multi_selection_field_edit_preserves_distinct_values_and_group_move_offsets_parent_once() {
        use ui_editor::layout_document::UiLayoutNode;
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let panel = UiLayoutNode::new("AnchorPanel");
        let parent = panel.id;
        doc.add_node(
            doc.root,
            1,
            panel,
            eui::AnchorSlot::default().into(),
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        doc.reparent(
            id,
            parent,
            0,
            ui_editor::layout_document::ReparentLayout::Preserve,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(id), vec![id, parent]);
        let s = views.state.borrow();
        let roots = selected_move_roots(&s);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].0, parent);
        let fields = inspector_fields(&s);
        assert_eq!(
            fields.iter().find(|(key, _)| key == "宽度").unwrap().1,
            "多个值"
        );
        let document = s.document.as_ref().unwrap();
        let edits: Vec<_> = s
            .selected_nodes
            .iter()
            .map(|node| {
                (
                    *node,
                    edit_field(*document.layout(*node).unwrap(), "宽度", "240px").unwrap(),
                )
            })
            .collect();
        for (node, slot) in edits {
            let before = document.layout(node).unwrap().item().unwrap();
            let after = slot.item().unwrap();
            assert_eq!(after.width, StoredLength::Pixels(240.));
            assert_eq!(after.height, before.height);
            assert_eq!(after.margin, before.margin);
        }
    }
    #[test]
    fn keep_rect_stretch_rejects_overflow_and_reset_remains_explicit() {
        let (views, _, id) = canvas_fixture();
        views.set_selection(Some(id));
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let mut slot = *doc.layout(id).unwrap();
        if let StoredSlot::Anchor { x, .. } = &mut slot {
            *x = StoredAnchorAxis::Point {
                at: 0.,
                offset: -20.,
            };
        }
        doc.set_layout(
            id,
            slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        let mut s = views.state.borrow_mut();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_err());
        s.preset_keep_rect = false;
        assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_ok());
        s.viewport.x = 0.;
        let viewport = s.viewport;
        s.preview.as_mut().unwrap().arrange(viewport).unwrap();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "宽度单位", "%", Some(lease)).is_err());
        assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), slot);
    }
    #[test]
    fn overlay_and_linear_units_use_real_layout_and_grow_is_not_silently_cleared() {
        for tag in ["OverlayPanel", "HBox", "VBox"] {
            let (views, _, id) = canvas_fixture();
            let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
            doc.nodes.get_mut(&doc.root).unwrap().tag = tag.into();
            let item = StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            };
            let slot = if tag == "OverlayPanel" {
                StoredSlot::Overlay {
                    item,
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                }
            } else {
                StoredSlot::Linear {
                    item,
                    grow: 0.,
                    cross_align: StoredAlign::Start,
                }
            };
            doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = slot;
            views.set_document(Some(Arc::new(doc)), 8);
            views.set_selection(Some(id));
            let s = views.state.borrow();
            assert!(s.error.is_none(), "{tag}: {:?}", s.error);
            let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
            for key in ["宽度单位", "高度单位"] {
                let edits = lower_layout_tool(&s, key, "%", Some(lease))
                    .unwrap_or_else(|error| panic!("{tag} {key}: {error}"));
                assert_eq!(edits.len(), 1);
            }
            assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
        }
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&doc.root).unwrap().tag = "HBox".into();
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::Linear {
            item: StoredItemLayout {
                width: StoredLength::Auto,
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            grow: 1.,
            cross_align: StoredAlign::Start,
        };
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(id));
        let s = views.state.borrow();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(
            lower_layout_tool(&s, "宽度单位", "px", Some(lease))
                .unwrap_err()
                .contains("Grow")
        );
        assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_ok());
        assert!(matches!(
            s.document.as_ref().unwrap().layout(id).unwrap(),
            StoredSlot::Linear { grow: 1., .. }
        ));
    }
    #[test]
    fn canvas_group_drag_submits_one_batch_and_keeps_document_immutable() {
        use ui_editor::layout_document::UiLayoutNode;
        let (views, mut scene, first) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let node = UiLayoutNode::new("Button");
        let second = node.id;
        let second_slot = translated_slot(*doc.layout(first).unwrap(), Vec2::new(200., 0.));
        doc.add_node(
            doc.root,
            1,
            node,
            second_slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(first), vec![first, second]);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(views.drain_actions().is_empty());
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        let [
            UiAuthorAction::SetSlots {
                edits,
                revision: 8,
                generation: Some(_),
                ..
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}");
        };
        assert_eq!(edits.len(), 2);
        let s = views.state.borrow();
        let doc = s.document.as_ref().unwrap();
        for (id, slot) in edits {
            assert_eq!(
                *slot,
                translated_slot(*doc.layout(*id).unwrap(), Vec2::new(25., 15.))
            );
        }
        assert_eq!(doc.layout(second), Some(&second_slot));
    }
    #[test]
    fn dragging_selected_linear_descendant_moves_selected_ancestor_once() {
        use ui_editor::layout_document::{ReparentLayout, UiLayoutNode};
        let (views, mut scene, child) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let node = UiLayoutNode::new("VBox");
        let parent = node.id;
        let slot = StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(300.),
                height: StoredLength::Pixels(200.),
                ..Default::default()
            },
            x: Default::default(),
            y: Default::default(),
            pivot: [0., 0.],
        };
        doc.add_node(
            doc.root,
            1,
            node,
            slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        let child_slot = StoredSlot::Linear {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            grow: 0.,
            cross_align: StoredAlign::Start,
        };
        doc.reparent(
            child,
            parent,
            0,
            ReparentLayout::Explicit(child_slot),
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(child), vec![child, parent]);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(
            edits,
            &vec![(parent, translated_slot(slot, Vec2::new(25., 15.)))]
        );
        assert_eq!(
            views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .layout(child),
            Some(&child_slot)
        );
    }
    #[test]
    fn remaining_slot_fields_validate_and_preserve_independent_values() {
        let item = StoredItemLayout {
            margin: [1., 2., 3., 4.],
            ..Default::default()
        };
        let grid = StoredSlot::Grid {
            row: 2,
            column: 3,
            item,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
        };
        assert!(matches!(
            edit_field(grid, "行", "5"),
            Some(StoredSlot::Grid {
                row: 5,
                column: 3,
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
                ..
            })
        ));
        assert!(edit_field(grid, "列", "65536").is_none());
        assert!(edit_field(grid, "行", "-1").is_none());
        assert!(edit_field(grid, "水平对齐", "Center").is_some());
        let wrap = StoredSlot::Wrap { item };
        assert_eq!(
            edit_field(wrap, "宽度", "35%")
                .unwrap()
                .item()
                .unwrap()
                .margin,
            item.margin
        );
        let dock = StoredSlot::Dock {
            region: StoredDockRegion::Left,
            size: StoredDockSize::Pixels(100.),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            item,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
        };
        assert!(matches!(
            edit_field(dock, "区域尺寸", "0.5fr"),
            Some(StoredSlot::Dock {
                size: StoredDockSize::Fraction(0.5),
                min_size: 20.,
                max_size: Some(300.),
                resizable: true,
                ..
            })
        ));
        assert!(edit_field(dock, "区域尺寸", "NaNfr").is_none());
        assert!(edit_field(dock, "区域最大尺寸", "10").is_none());
        let center = edit_field(dock, "停靠区域", "Center").unwrap();
        assert!(matches!(
            center,
            StoredSlot::Dock {
                region: StoredDockRegion::Center,
                size: StoredDockSize::Pixels(0.),
                min_size: 0.,
                max_size: None,
                resizable: false,
                ..
            }
        ));
        assert_eq!(center.item(), Some(item));
        assert!(!fields(center).iter().any(|(key, _)| key == "区域尺寸"));
        for region in ["Top", "Bottom", "Left", "Right"] {
            let edge = edit_field(center, "停靠区域", region).unwrap();
            assert!(matches!(
                edge,
                StoredSlot::Dock {
                    size: StoredDockSize::Pixels(120.),
                    min_size: 0.,
                    max_size: None,
                    resizable: false,
                    horizontal: StoredAlign::End,
                    vertical: StoredAlign::Center,
                    ..
                }
            ));
            assert_eq!(edge.item(), Some(item));
        }
        assert!(matches!(
            edit_field(dock, "停靠区域", "Right"),
            Some(StoredSlot::Dock {
                size: StoredDockSize::Pixels(100.),
                min_size: 20.,
                max_size: Some(300.),
                resizable: true,
                ..
            })
        ));
    }

    fn remaining_grid_document() -> (LayoutDocument, Vec<UiNodeId>) {
        use ui_editor::layout_document::UiLayoutNode;
        let mut root = UiLayoutNode::new("UniformGridPanel");
        root.attributes.insert("cell-size".into(), "200 100".into());
        root.attributes.insert("columns".into(), "2".into());
        let mut doc = LayoutDocument::new("Grid fields", root);
        let mut ids = Vec::new();
        for column in 0..2 {
            let id = doc
                .add_node(
                    doc.root,
                    column as usize,
                    UiLayoutNode::new("Button"),
                    StoredSlot::Grid {
                        row: 0,
                        column,
                        item: StoredItemLayout {
                            width: StoredLength::Pixels(80.),
                            height: StoredLength::Pixels(30.),
                            margin: [column as f32, 0., 0., 0.],
                            ..Default::default()
                        },
                        horizontal: if column == 0 {
                            StoredAlign::Start
                        } else {
                            StoredAlign::End
                        },
                        vertical: StoredAlign::Start,
                    },
                    &WidgetFactoryRegistry::new(),
                    LayoutBudget::default(),
                )
                .unwrap();
            ids.push(id);
        }
        (doc, ids)
    }

    fn submit_field_text(scene: &mut eui::UiScene, text: &str) {
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    insert: Some(text.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        scene.update(
            Vec2::new(360., 600.),
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
    }

    #[test]
    fn grid_multiselection_text_input_emits_one_atomic_batch_preserving_each_slot() {
        let (doc, ids) = remaining_grid_document();
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc.clone())), 12);
        views.set_selections(Some(ids[0]), ids.clone());
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Inspector, views.state.clone()));
        scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        views.drain_actions();
        begin_field(&views, &mut scene, "宽度");
        submit_field_text(&mut scene, "60px");
        let actions = views.drain_actions();
        let [
            UiAuthorAction::SetSlots {
                edits,
                revision: 12,
                generation: None,
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}")
        };
        assert_eq!(edits.len(), 2);
        for (id, slot) in edits {
            assert_eq!(
                *slot,
                edit_field(*doc.layout(*id).unwrap(), "宽度", "60px").unwrap()
            );
        }
        begin_field(&views, &mut scene, "宽度");
        submit_field_text(&mut scene, "NaN");
        assert!(views.drain_actions().is_empty());
        for id in ids {
            assert_eq!(
                views.state.borrow().document.as_ref().unwrap().layout(id),
                doc.layout(id)
            );
        }
    }

    #[test]
    fn grid_container_properties_use_existing_attribute_transaction_and_validate() {
        let (doc, _) = remaining_grid_document();
        let root = doc.root;
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc)), 13);
        views.set_selection(Some(root));
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Inspector, views.state.clone()));
        scene.update(Vec2::new(360., 600.), eui::UiInput::default());
        views.drain_actions();
        begin_field(&views, &mut scene, "单元尺寸");
        submit_field_text(&mut scene, "140 75");
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperty { node, property, value: cell_semantics::SemanticValue::Text(value), revision: 13 }] if *node == root && property == "attribute.cell-size" && value == "140 75")
        );
        assert_eq!(
            property_edit("单元尺寸", "Auto"),
            Some((
                "attribute.cell-size".into(),
                cell_semantics::SemanticValue::Null
            ))
        );
        assert!(property_edit("单元尺寸", "NaN 4").is_none());
        assert!(property_edit("单元尺寸", "100").is_none());
        assert!(property_edit("容器列数", "65536").is_some());
        assert!(property_edit("容器列数", "65537").is_none());
        assert!(property_edit("容器列数", "0").is_none());
    }
    #[test]
    fn grid_conversion_uses_cell_basis_and_rejects_auto_and_old_viewport() {
        let (doc, ids) = remaining_grid_document();
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc.clone())), 12);
        views.set_selection(Some(ids[0]));
        let lease = views.geometry_generation().unwrap();
        let edits = lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).unwrap();
        assert_eq!(edits[0].1.item().unwrap().width, StoredLength::Percent(0.4));
        cycle_viewport(&mut views.state.borrow_mut());
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).is_err());
        let mut auto = doc;
        auto.nodes
            .get_mut(&auto.root)
            .unwrap()
            .attributes
            .remove("cell-size");
        views.set_document(Some(Arc::new(auto)), 13);
        let generation = views.geometry_generation();
        assert_eq!(
            lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", generation).unwrap()[0]
                .1
                .item()
                .unwrap()
                .width,
            StoredLength::Auto
        );
        assert_eq!(
            lower_layout_tool(&views.state.borrow(), "宽度单位", "px", generation).unwrap()[0]
                .1
                .item()
                .unwrap()
                .width,
            StoredLength::Pixels(80.)
        );
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "px", Some(lease)).is_err());
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", Some(lease)).is_err());
        assert!(
            lower_layout_tool(
                &views.state.borrow(),
                "宽度单位",
                "%",
                views.geometry_generation()
            )
            .is_err()
        );
    }

    #[test]
    fn grid_canvas_requires_cell_coordinates_for_moves_but_supports_resize() {
        let (doc, ids) = remaining_grid_document();
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc)), 12);
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(600., 400.);
        scene.update(size, eui::UiInput::default());
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&ids[0]].actual_bounds,
                state.pan,
            )
        };
        assert_eq!(bounds.size(), Vec2::new(80., 30.));
        let interior = origin + bounds.min + Vec2::new(20., 10.);
        scene.update(size, pointer(interior, true, false));
        assert_eq!(views.state.borrow().selected, Some(ids[0]));
        views.drain_actions();
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_none()
        );
        scene.update(size, pointer(interior + Vec2::new(20., 10.), false, true));
        assert!(views.drain_actions().is_empty());
        let handle = origin + bounds.max - Vec2::new(1., 1.);
        scene.update(size, pointer(handle, true, false));
        assert_eq!(views.state.borrow().selected, Some(ids[0]));
        views.drain_actions();
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .as_ref()
                .is_some_and(|drag| drag.resize)
        );
        scene.update(size, pointer(handle + Vec2::new(10., 10.), false, false));
        scene.update(size, pointer(handle + Vec2::new(10., 10.), false, true));
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetSlot { node, slot: StoredSlot::Grid { row: 0, column: 0, item: StoredItemLayout { width: StoredLength::Pixels(90.), height: StoredLength::Pixels(40.), .. }, .. }, .. }] if *node == ids[0])
        );
    }
    #[test]
    fn dock_center_to_edge_default_remains_visible_in_real_preview() {
        use ui_editor::layout_document::UiLayoutNode;
        let registry = WidgetFactoryRegistry::new();
        for region in ["Top", "Bottom", "Left", "Right"] {
            let mut doc = LayoutDocument::new("Dock region edit", UiLayoutNode::new("DockPanel"));
            let slot = edit_field(
                StoredSlot::dock(StoredDockRegion::Center),
                "停靠区域",
                region,
            )
            .unwrap();
            let id = doc
                .add_node(
                    doc.root,
                    0,
                    UiLayoutNode::new("Button"),
                    slot,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            let mut preview =
                LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
            preview.arrange(Vec2::new(600., 400.)).unwrap();
            let geometry = &preview.geometry().unwrap().nodes[&id];
            assert!(geometry.visible);
            assert!(
                geometry.actual_bounds.width() > 0. && geometry.actual_bounds.height() > 0.,
                "{region}: {:?}",
                geometry.actual_bounds
            );
        }
    }
}
