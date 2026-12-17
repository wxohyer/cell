//! Window-local presentation only. Every mounted toolbar is bound to one immutable owner.
use eui::{
    Button, EventContext, IconRequestCollector, LayoutConstraints, Renderer, StrokeStyle,
    TextInput, Theme, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase,
    Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
};
use eui::{WidgetExt, WidgetSurface};
use math::{Color32, CornerRadii, Rect, Vec2};

use crate::editor_registry::EditorKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarOwner {
    Document {
        project: db::ProjectId,
        asset: db::AssetId,
        graph: Option<blueprint_editor::GraphTarget>,
        graph_trial: Option<u64>,
        ui_test: Option<u64>,
        ui_surface: Option<ui_editor_frontend::author_view::UiAuthorSurface>,
        spatial_surface: Option<crate::spatial_author_document::SceneAuthorSurface>,
        kind: EditorKind,
        root: WidgetId,
        group: Option<String>,
    },
    ApplicationPreparing {
        project: db::ProjectId,
        sequence: u64,
    },
    ApplicationRun {
        project: db::ProjectId,
        asset: db::AssetId,
        sequence: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimaryAction {
    BlueprintRun,
    BlueprintDebug,
    BlueprintStop,
    BlueprintSave,
    BlueprintUndo,
    BlueprintRedo,
    BlueprintZoomOut,
    BlueprintZoomIn,
    BlueprintFit,
    BlueprintMaximize,
    UiDesign,
    UiPreview,
    UiLogic,
    UiTest,
    UiTestStop,
    UiSave,
    UiUndo,
    UiRedo,
    UiFit,
    UiZoomOut,
    UiZoomIn,
    UiCanvasSize,
    UiLayoutBounds,
    SpatialLayout,
    SpatialLogic,
    SpatialEnsure,
    ApplicationPause,
    ApplicationResume,
    ApplicationStop,
    GraphTrialStepOver,
    GraphTrialStepInto,
    GraphTrialStepOut,
    EffectStepFrame,
    GraphTrialReset,
    GraphTrialShowCanvas,
    GraphTrialShowRuntime,
    SceneRun,
    ScenePause,
    SceneStop,
    ParticlePlayPause,
    ParticleStop,
    ParticlePrevFrame,
    ParticleNextFrame,
    ParticleLoop,
    ParticleApply,
    ParticleUndo,
    ParticleRedo,
    ParticleCancelDraft,
    ParticleGuides,
    ParticleOptions,
    ParticleFitView,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarGroup {
    Runtime,
    History,
    View,
    Canvas,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ToolbarCommand {
    Primary(PrimaryAction),
    SetZoom(f32),
    ToggleOverlay(OverlayOption),
    SetCanvasSize(ui_editor_frontend::author_view::UiCanvasSizeMode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayOption {
    Grid,
    Floor,
    Shadows,
    Axes,
    Emitters,
    Colliders,
    Curves,
    Forces,
    Anchors,
    FireGrid,
    WhiteBackground,
}

impl OverlayOption {
    const ITEMS: [(Self, &'static str, &'static str); 11] = [
        (Self::Grid, "grid", "网格"),
        (Self::Floor, "floor", "地面"),
        (Self::Shadows, "shadows", "阴影"),
        (Self::Axes, "axes", "坐标轴"),
        (Self::Emitters, "emitters", "发射器形状"),
        (Self::Colliders, "colliders", "碰撞体"),
        (Self::Curves, "curves", "曲线辅助线"),
        (Self::Forces, "forces", "力场"),
        (Self::Anchors, "anchors", "锚点"),
        (Self::FireGrid, "fire-grid", "烟火体素网格"),
        (Self::WhiteBackground, "white", "白色背景"),
    ];
}

pub(crate) const UI_CANVAS_SIZE_PRESETS: &[(
    &str,
    &str,
    ui_editor_frontend::author_view::UiCanvasSizeMode,
)] = &[
    (
        "fullscreen",
        "全屏（自适应）",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fullscreen,
    ),
    (
        "1920x1080",
        "1920 × 1080 · 桌面 FHD",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 1920,
            height: 1080,
        },
    ),
    (
        "1280x720",
        "1280 × 720 · 桌面 HD",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 1280,
            height: 720,
        },
    ),
    (
        "1024x768",
        "1024 × 768 · 平板",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 1024,
            height: 768,
        },
    ),
    (
        "800x600",
        "800 × 600 · 窗口",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        },
    ),
    (
        "390x844",
        "390 × 844 · 手机竖屏",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 390,
            height: 844,
        },
    ),
    (
        "844x390",
        "844 × 390 · 手机横屏",
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
            width: 844,
            height: 390,
        },
    ),
];

pub(crate) fn canvas_size_preset_mode(
    key: &str,
) -> Option<ui_editor_frontend::author_view::UiCanvasSizeMode> {
    UI_CANVAS_SIZE_PRESETS
        .iter()
        .find_map(|(preset_key, _, mode)| (*preset_key == key).then_some(*mode))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomPresentation {
    pub factor: f32,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionPresentation {
    pub action: PrimaryAction,
    pub group: ToolbarGroup,
    pub label: String,
    pub icon: &'static str,
    pub enabled: bool,
    pub selected: bool,
    pub icon_only: bool,
    pub overlays: Option<[bool; OverlayOption::ITEMS.len()]>,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarModel {
    pub owner: ToolbarOwner,
    pub name: String,
    pub description: String,
    pub icon: &'static str,
    pub status: String,
    pub actions: Vec<ActionPresentation>,
    pub zoom: Option<ZoomPresentation>,
}

#[derive(Clone, Copy)]
enum RowItem {
    Action(usize),
    Zoom,
}

/// A Button leaf with its stable accessible label retained in the icon-only layout.
struct ActionButton {
    button: Button,
    dropdown: Option<eui::Dropdown>,
    presentation: ActionPresentation,
    compact: bool,
    theme: Theme,
}
impl ActionButton {
    fn new(presentation: ActionPresentation) -> Self {
        let mut button = Button::new(&presentation.label);
        if presentation.action != PrimaryAction::ParticleGuides {
            button = button.with_icon_ref(cell_icons::IconRef::from_static(presentation.icon));
        }
        let dropdown = if presentation.action == PrimaryAction::ParticleOptions {
            let mut dropdown = eui::Dropdown::new("");
            dropdown.set_placement(eui::DropdownPlacement::BottomLeft);
            dropdown.set_close_on_select(false);
            dropdown.menu_mut().set_selectable(false);
            for (option, key, label) in OverlayOption::ITEMS {
                if matches!(
                    option,
                    OverlayOption::Emitters | OverlayOption::WhiteBackground
                ) {
                    dropdown.push(eui::MenuEntry::Divider).unwrap();
                }
                dropdown.push(eui::MenuEntry::item(key, label)).unwrap();
            }
            Some(dropdown)
        } else {
            (presentation.action == PrimaryAction::UiCanvasSize).then(|| {
                let mut dropdown = eui::Dropdown::new("");
                dropdown.set_placement(eui::DropdownPlacement::BottomLeft);
                for &(key, label, _) in UI_CANVAS_SIZE_PRESETS {
                    let _ = dropdown.push(eui::MenuEntry::item(key, label));
                }
                dropdown
            })
        };
        let mut result = Self {
            button,
            dropdown,
            presentation,
            compact: false,
            theme: Theme::default(),
        };
        result.style();
        result
    }
    fn style(&mut self) {
        let style = self.button.style_mut();
        *style = eui::ButtonStyle::from_theme(&self.theme);
        style.font_size = 12.;
        style.padding = Vec2::new(8., 4.);
        style.min_size = Vec2::splat(28.);
        style.border_width = 0.;
        style.shadow = None;
        style.normal.background = if self.presentation.selected {
            self.theme.palette.field
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 0)
        };
        style.normal.text_color = if self.presentation.selected {
            self.theme.palette.accent
        } else {
            self.theme.palette.text
        };
        style.hover.background = self.theme.palette.elevated;
        style.hover.text_color = style.normal.text_color;
        style.focus.text_color = style.normal.text_color;
        style.pressed.text_color = style.normal.text_color;
        style.disabled.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.disabled.text_color = self.theme.palette.muted;
        self.button
            .set_enabled(self.presentation.visible && self.presentation.enabled);
        if let Some(dropdown) = &mut self.dropdown {
            dropdown.apply_theme(&self.theme);
            if let Some(flags) = self.presentation.overlays {
                for ((_, key, _), enabled) in OverlayOption::ITEMS.into_iter().zip(flags) {
                    dropdown
                        .menu_mut()
                        .set_item_extra(key, enabled.then(|| "✓".into()));
                }
            }
            dropdown.set_disabled(!self.presentation.enabled);
            let dstyle = dropdown.style_mut();
            dstyle.popup_min_width = 188.;
            dstyle.popup_offset = 6.;
        }
    }
    fn update(&mut self, presentation: &ActionPresentation) {
        if &self.presentation == presentation {
            return;
        }
        self.presentation = presentation.clone();
        self.button
            .set_label(if self.compact || presentation.icon_only {
                ""
            } else {
                &presentation.label
            });
        self.style();
    }
    fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
        self.button
            .set_label(if compact || self.presentation.icon_only {
                ""
            } else {
                &self.presentation.label
            });
    }
    fn description(&self) -> String {
        if self.presentation.action == PrimaryAction::UiCanvasSize {
            format!("切换画布尺寸 · {}", self.presentation.label)
        } else {
            self.presentation.label.clone()
        }
    }
    fn full_width(&self) -> f32 {
        if self.presentation.icon_only {
            28.
        } else if self.dropdown.is_some() {
            // Keep the adjacent layout toggle stationary across canvas presets.
            38. + status_slot_width("1920×1080 ▾") - 16.
        } else {
            38. + self.presentation.label.chars().count() as f32 * 12.
        }
    }
}
impl Widget for ActionButton {
    fn id(&self) -> WidgetId {
        self.dropdown
            .as_ref()
            .map_or_else(|| self.button.id(), Widget::id)
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.button.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.dropdown.as_ref().is_some_and(eui::Dropdown::is_open) {
            renderer.draw_rounded_rect(
                self.button.bounds(),
                CornerRadii::same(4.),
                Some(self.theme.palette.field),
                None,
            );
        }
        self.button.render(renderer);
        if self.presentation.action == PrimaryAction::ParticleGuides {
            let bounds = self.button.bounds();
            let c = (bounds.min + bounds.max) * 0.5;
            let scale = (bounds.size().x / 28.).min(1.);
            let ink = if self.presentation.selected {
                self.theme.palette.accent
            } else {
                self.theme.palette.text
            };
            let offset = Vec2::new(2.65, -2.65) * scale;
            renderer.draw_circle(
                c - offset,
                5.3 * scale,
                None,
                Some(StrokeStyle::new(ink, 1.45 * scale)),
            );
            renderer.draw_circle(c + offset, 5.55 * scale, Some(ink), None);
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let Some(dropdown) = &mut self.dropdown {
            dropdown.handle_event(ctx, event);
        } else {
            self.button.handle_event(ctx, event);
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        let base = self.button.invalidation();
        if let Some(dropdown) = &self.dropdown {
            base.max(dropdown.invalidation())
        } else {
            base
        }
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean();
        if let Some(dropdown) = &mut self.dropdown {
            dropdown.mark_clean();
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.style();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            visibility: if self.presentation.visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            },
            focus_policy: if self.button.is_focusable() {
                eui::FocusPolicy::Strong
            } else {
                eui::FocusPolicy::None
            },
            layout_support: eui::LayoutSupport::Slot,
            activation_focus_policy: {
                // The command decides whether to cancel, reject or retain an author buffer
                // before transferring focus. Pointer/AX activation must not submit on blur.
                eui::ActivationFocusPolicy::Preserve
            },
            enabled: self.button.is_enabled(),
            needs_frame: self.button.needs_frame(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        self.dropdown
            .is_some()
            .then_some(self as &dyn eui::OverlayWidget)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        self.dropdown
            .is_some()
            .then_some(self as &mut dyn eui::OverlayWidget)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for ActionButton {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        self.dropdown.as_ref()?.overlay_descriptor()
    }
    fn dismiss_overlay(&mut self, reason: eui::OverlayDismissReason) -> Option<eui::WidgetUpdate> {
        self.dropdown.as_mut()?.dismiss_overlay(reason)
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        if let Some(dropdown) = &mut self.dropdown {
            dropdown.prepare_overlay(viewport);
        }
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        self.dropdown
            .as_ref()
            .is_some_and(eui::OverlayWidget::overlay_escapes_parent_clip)
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some(dropdown) = &self.dropdown {
            dropdown.render_overlay(renderer);
        }
    }
}

impl eui::BoundedSemanticsWidget for ActionButton {
    fn semantics(&self) -> WidgetSemantics {
        let mut semantics = self.button.semantics();
        semantics.label = Some(self.description());
        semantics.selected = Some(self.presentation.selected);
        if let Some(dropdown) = &self.dropdown {
            semantics.expanded = Some(dropdown.is_open());
        }
        semantics
    }
}

impl eui::WidgetSurface for ActionButton {
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.button.arrange_in_slot(bounds);
        if let Some(dropdown) = &mut self.dropdown {
            dropdown.style_mut().size = bounds.size();
            dropdown.layout(bounds.min, bounds.size());
        }
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.button.collect_icon_requests(collector);
    }
}

pub(crate) struct TitlebarToolbar {
    id: WidgetId,
    bounds: Rect,
    model: ToolbarModel,
    buttons: Vec<ActionButton>,
    name_width: f32,
    status_width: f32,
    tooltip: Option<String>,
    viewport: Rect,
    theme: Theme,
    dirty: bool,
    layout_dirty: bool,
    doc_icon: eui::Icon,
    zoom_input: Option<TextInput>,
    zoom_editing: bool,
    separators: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarUpdate {
    Unchanged,
    Refresh,
    Remount,
}

impl TitlebarToolbar {
    pub fn new(model: ToolbarModel) -> Self {
        let buttons = model
            .actions
            .iter()
            .cloned()
            .map(ActionButton::new)
            .collect();
        let doc_icon = eui::Icon::from_ref(cell_icons::IconRef::from_static(model.icon));
        let zoom_input = model.zoom.map(|zoom| {
            let mut input = TextInput::new();
            input.set_placeholder("缩放倍率");
            input.set_submit_on_blur(true);
            input.set_text(zoom_text(zoom.factor));
            input.set_enabled(zoom.enabled);
            style_zoom_input(&mut input, &Theme::default());
            input
        });
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            model,
            buttons,
            name_width: 0.,
            status_width: 0.,
            tooltip: None,
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme: Theme::default(),
            dirty: true,
            layout_dirty: true,
            doc_icon,
            zoom_input,
            zoom_editing: false,
            separators: Vec::new(),
        }
    }
    // Loading a document can change its available controls without changing its owner.
    // Only reuse the mounted widget tree when each child still serves the same command.
    pub fn update_for(&self, model: &ToolbarModel) -> ToolbarUpdate {
        if self.model == *model {
            ToolbarUpdate::Unchanged
        } else if self.model.owner == model.owner
            && self.zoom_input.is_some() == model.zoom.is_some()
            && self
                .buttons
                .iter()
                .map(|b| b.presentation.action)
                .eq(model.actions.iter().map(|a| a.action))
        {
            ToolbarUpdate::Refresh
        } else {
            ToolbarUpdate::Remount
        }
    }

    pub fn sync(&mut self, model: ToolbarModel) -> bool {
        match self.update_for(&model) {
            ToolbarUpdate::Unchanged => return false,
            ToolbarUpdate::Remount => unreachable!("structural changes require a fresh toolbar"),
            ToolbarUpdate::Refresh => {}
        }
        let previous_size = self.preferred_size();
        for (button, action) in self.buttons.iter_mut().zip(&model.actions) {
            button.update(action);
        }
        if self.model.icon != model.icon {
            self.doc_icon
                .set_ref(Some(cell_icons::IconRef::from_static(model.icon)));
        }
        if let (Some(input), Some(zoom)) = (&mut self.zoom_input, model.zoom) {
            input.set_enabled(zoom.enabled);
            if !zoom.enabled {
                self.zoom_editing = false;
            }
            if !self.zoom_editing && input.preedit().is_empty() {
                let text = zoom_text(zoom.factor);
                if input.text() != text {
                    input.set_text(text);
                }
            }
        }
        let layout_changed = self
            .model
            .actions
            .iter()
            .zip(&model.actions)
            .any(|(a, b)| a.group != b.group || a.visible != b.visible);
        if layout_changed {
            self.layout_dirty = true;
            self.tooltip = None;
        }
        self.model = model;
        self.dirty = true;
        self.layout_dirty |= previous_size != self.preferred_size();
        true
    }
    pub fn action_kind_for_source(&self, source: WidgetId) -> Option<PrimaryAction> {
        self.buttons
            .iter()
            .find(|button| button.id() == source)
            .map(|button| button.presentation.action)
    }
    pub fn action_id(&self, action: PrimaryAction) -> Option<WidgetId> {
        self.buttons
            .iter()
            .find(|b| b.presentation.action == action)
            .map(Widget::id)
    }
    pub fn zoom_id(&self) -> Option<WidgetId> {
        self.zoom_input.as_ref().map(Widget::id)
    }
    /// Focus alone is not a Draft. This is view input only, never an author revision.
    pub fn has_unconfirmed_draft(&self) -> bool {
        self.model.zoom.is_some_and(|zoom| {
            zoom.enabled
                && self.zoom_input.as_ref().is_some_and(|input| {
                    input.is_focused()
                        && (input.has_pending_composition()
                            || input.text() != zoom_text(zoom.factor))
                })
        })
    }
    /// Same local reset as Escape, without an input event or content focus handoff.
    pub fn cancel_unconfirmed_draft(&mut self) {
        self.zoom_editing = false;
        if let (Some(input), Some(zoom)) = (&mut self.zoom_input, self.model.zoom) {
            input.update_interaction(eui::EventState {
                focus: input.is_focused(),
                focus_visible: input.is_focus_visible(),
                text_edit: Some(eui::TextEditState {
                    preedit: Some(String::new()),
                    ..Default::default()
                }),
                ..Default::default()
            });
            input.set_text(zoom_text(zoom.factor));
        }
        self.dirty = true;
    }
    /// Generic UI actions carry no device identity. Each button ID belongs to this owner only.
    pub fn action(&mut self, action: &UiAction) -> Option<(ToolbarCommand, ToolbarOwner)> {
        if Some(action.source) == self.zoom_id() {
            let zoom = self.model.zoom?;
            match (&action.kind, &action.value) {
                (UiActionKind::ValueChanged, UiActionValue::Text(text))
                    if zoom.enabled
                        && self
                            .zoom_input
                            .as_ref()
                            .is_some_and(|input| input.text() == text) =>
                {
                    self.zoom_editing = true;
                }
                (UiActionKind::Submitted, UiActionValue::Text(text)) => {
                    if !self
                        .zoom_input
                        .as_ref()
                        .is_some_and(|input| input.text() == text)
                    {
                        return None;
                    }
                    self.zoom_editing = false;
                    let factor = zoom.enabled.then(|| parse_zoom(text)).flatten();
                    let factor_changed =
                        factor.is_some_and(|factor| (factor - zoom.factor).abs() > 0.00001);
                    let input = self.zoom_input.as_mut().unwrap();
                    input.set_text(zoom_text(factor.unwrap_or(zoom.factor)));
                    self.dirty = true;
                    if factor_changed {
                        return Some((
                            ToolbarCommand::SetZoom(factor.unwrap()),
                            self.model.owner.clone(),
                        ));
                    }
                }
                _ => {}
            }
            return None;
        }
        let button = self
            .buttons
            .iter()
            .find(|b| b.id() == action.source && b.presentation.visible)?;
        if button.presentation.action == PrimaryAction::ParticleOptions {
            let (UiActionKind::Activated, UiActionValue::Text(key)) = (&action.kind, &action.value)
            else {
                return None;
            };
            return OverlayOption::ITEMS
                .into_iter()
                .find(|(_, k, _)| button.presentation.enabled && *k == key)
                .map(|(option, _, _)| {
                    (
                        ToolbarCommand::ToggleOverlay(option),
                        self.model.owner.clone(),
                    )
                });
        }
        match (&action.kind, &action.value) {
            (UiActionKind::Activated, UiActionValue::Text(key))
                if button.presentation.enabled
                    && button.presentation.action == PrimaryAction::UiCanvasSize =>
            {
                canvas_size_preset_mode(key).map(|mode| {
                    (
                        ToolbarCommand::SetCanvasSize(mode),
                        self.model.owner.clone(),
                    )
                })
            }
            (UiActionKind::Activated, _) if button.presentation.enabled => Some((
                ToolbarCommand::Primary(button.presentation.action),
                self.model.owner.clone(),
            )),
            _ => None,
        }
    }
    pub fn contains_action(&self, source: WidgetId) -> bool {
        self.buttons.iter().any(|b| b.id() == source) || Some(source) == self.zoom_id()
    }
    fn row_items(&self) -> Vec<(RowItem, ToolbarGroup)> {
        let zoom_position = self
            .buttons
            .iter()
            .position(|button| {
                matches!(
                    button.presentation.action,
                    PrimaryAction::BlueprintZoomOut | PrimaryAction::UiZoomOut
                )
            })
            .map(|index| index + 1)
            .unwrap_or(self.buttons.len());
        let mut items =
            Vec::with_capacity(self.buttons.len() + usize::from(self.zoom_input.is_some()));
        for (index, button) in self.buttons.iter().enumerate() {
            if index == zoom_position && self.zoom_input.is_some() {
                items.push((RowItem::Zoom, ToolbarGroup::View));
            }
            if button.presentation.visible {
                items.push((RowItem::Action(index), button.presentation.group));
            }
        }
        if zoom_position == self.buttons.len() && self.zoom_input.is_some() {
            items.push((RowItem::Zoom, ToolbarGroup::View));
        }
        items
    }
    fn row_width(&self, compact: bool) -> f32 {
        let items = self.row_items();
        let widths = items
            .iter()
            .map(|(item, _)| match item {
                RowItem::Zoom => 64.,
                RowItem::Action(_) if compact => 28.,
                RowItem::Action(index) => self.buttons[*index].full_width(),
            })
            .sum::<f32>();
        widths
            + items
                .windows(2)
                .map(|pair| if pair[0].1 == pair[1].1 { 4. } else { 17. })
                .sum::<f32>()
    }
    fn tooltip_bounds(&self) -> Option<Rect> {
        let text = self.tooltip.as_ref()?;
        let width = (text.chars().count() as f32 * 11. + 20.)
            .min(520.)
            .min(self.viewport.width());
        let x = self.bounds.min.x.clamp(
            self.viewport.min.x,
            (self.viewport.max.x - width).max(self.viewport.min.x),
        );
        let y = (self.bounds.max.y + 5.).min((self.viewport.max.y - 30.).max(self.viewport.min.y));
        Some(Rect::from_min_max(
            Vec2::new(x, y),
            Vec2::new(x + width, y + 30.),
        ))
    }
}
impl Widget for TitlebarToolbar {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            (self.row_width(false) + 160. + status_slot_width(&self.model.status)).min(720.),
            28.,
        )
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        if self.name_width >= 24. {
            self.doc_icon.render(renderer);
            let text =
                fit_measured_text(&self.model.name, (self.name_width - 24.).max(0.), |value| {
                    renderer
                        .layout_text(value, 12., Vec2::ZERO, None)
                        .bounds
                        .width()
                });
            renderer.push_clip(Rect::from_min_max(
                self.bounds.min + Vec2::new(24., 0.),
                Vec2::new(self.bounds.min.x + self.name_width, self.bounds.max.y),
            ));
            renderer.draw_text(
                self.bounds.min + Vec2::new(24., (self.bounds.height() - 14.) * 0.5),
                &text,
                self.theme.palette.text,
                12.,
                None,
            );
            renderer.pop_clip();
            let x = self.bounds.min.x + self.name_width + 5.;
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x, self.bounds.min.y + 6.),
                    Vec2::new(x + 1., self.bounds.max.y - 6.),
                ),
                Some(self.theme.palette.border),
                None,
            );
        }
        if let Some(pair) = self.buttons.windows(2).find(|pair| {
            pair[0].presentation.action == PrimaryAction::ParticleGuides
                && pair[1].presentation.action == PrimaryAction::ParticleOptions
                && pair.iter().all(|b| b.presentation.visible)
        }) {
            let left = pair[0].bounds();
            let right = pair[1].bounds();
            renderer.draw_rounded_rect(
                Rect::from_min_max(left.min, right.max),
                CornerRadii::same(5.),
                Some(self.theme.palette.field),
                Some(StrokeStyle::new(self.theme.palette.border, 1.)),
            );
            let x = (left.max.x + right.min.x) * 0.5;
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x, left.min.y + 4.),
                    Vec2::new(x + 1., left.max.y - 4.),
                ),
                Some(self.theme.palette.border),
                None,
            );
        }
        for button in self.buttons.iter().filter(|b| b.presentation.visible) {
            renderer.render_widget(button);
        }
        if let Some(input) = &self.zoom_input {
            renderer.render_widget(input);
        }
        for x in &self.separators {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(*x, self.bounds.min.y + 6.),
                    Vec2::new(*x + 1., self.bounds.max.y - 6.),
                ),
                Some(self.theme.palette.border),
                None,
            );
        }
        if self.status_width > 0. {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.max.x - self.status_width + 8.,
                    self.bounds.min.y + (self.bounds.height() - 13.) * 0.5,
                ),
                &shorten(&self.model.status, self.status_width - 8.),
                self.theme.palette.muted,
                11.,
                None,
            );
        }
        renderer.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            return;
        }
        if Some(ctx.target()) == self.zoom_id() {
            if matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == eui::UiFocusEventKind::Out)
                && self
                    .zoom_input
                    .as_ref()
                    .is_some_and(|input| !input.preedit().is_empty())
            {
                self.zoom_editing = false;
                if let (Some(input), Some(zoom)) = (&mut self.zoom_input, self.model.zoom) {
                    input.set_text(zoom_text(zoom.factor));
                }
                self.dirty = true;
            }
            if matches!(&event.kind, UiEventKind::Key(key) if key.key == eui::UiKey::Escape) {
                self.cancel_unconfirmed_draft();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let next = if matches!(
                pointer.kind,
                eui::PointerEventKind::Leave | eui::PointerEventKind::Cancel
            ) {
                None
            } else if pointer.position.x >= self.bounds.min.x
                && pointer.position.x < self.bounds.max.x
                && pointer.position.y >= self.bounds.min.y
                && pointer.position.y < self.bounds.max.y
            {
                self.buttons
                    .iter()
                    .find(|b| b.presentation.visible && contains(b.bounds(), pointer.position))
                    .map(ActionButton::description)
                    .or_else(|| {
                        self.zoom_input
                            .as_ref()
                            .filter(|input| contains(input.bounds(), pointer.position))
                            .map(|_| "缩放倍率 · 10%–800% · Enter 确认，Esc 取消".into())
                    })
                    .or_else(|| {
                        Some(
                            if self.status_width > 0.
                                && pointer.position.x >= self.bounds.max.x - self.status_width
                            {
                                self.model.status.clone()
                            } else {
                                self.model.description.clone()
                            },
                        )
                    })
            } else {
                None
            };
            if next != self.tooltip {
                self.tooltip = next;
                self.dirty = true;
            }
        }
        if matches!(
            event.kind,
            UiEventKind::Focus(eui::UiFocusEvent {
                kind: eui::UiFocusEventKind::Out,
                ..
            })
        ) {
            self.tooltip = None;
            self.dirty = true;
        }
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        for b in &self.buttons {
            f(b)
        }
        if let Some(input) = &self.zoom_input {
            f(input);
        }
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for b in &mut self.buttons {
            f(b)
        }
        if let Some(input) = &mut self.zoom_input {
            f(input);
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        for b in &mut self.buttons {
            b.mark_clean()
        }
        if let Some(input) = &mut self.zoom_input {
            input.mark_clean();
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.doc_icon.apply_theme(theme);
        for b in &mut self.buttons {
            b.apply_theme(theme)
        }
        if let Some(input) = &mut self.zoom_input {
            style_zoom_input(input, theme);
        }
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for TitlebarToolbar {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        Some(eui::OverlayDescriptor {
            kind: eui::OverlayKind::CustomTransient,
            bounds: self.tooltip_bounds()?,
            pointer_policy: eui::OverlayPointerPolicy::PassThrough,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if let (Some(bounds), Some(text)) = (self.tooltip_bounds(), &self.tooltip) {
            renderer.draw_rounded_rect(
                bounds,
                CornerRadii::same(4.),
                Some(self.theme.palette.surface),
                Some(StrokeStyle::new(self.theme.palette.border, 1.)),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(10., 7.),
                text,
                self.theme.palette.text,
                12.,
                Some(bounds.width() - 20.),
            );
        }
    }
}

impl eui::BoundedSemanticsWidget for TitlebarToolbar {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::default().with_label(self.model.description.clone())
    }
}

impl eui::WidgetSurface for TitlebarToolbar {
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.bounds = bounds;
        self.doc_icon.layout(
            bounds.min + Vec2::new(0., (bounds.height() - 16.) * 0.5),
            Vec2::splat(16.),
        );
        let width = bounds.width().max(0.);
        let items = self.row_items();
        let button_count = self
            .buttons
            .iter()
            .filter(|b| b.presentation.visible)
            .count() as f32;
        let labeled = self.row_width(false);
        // Spend the document-name space before removing mode labels.
        let compact = width < labeled;
        let desired = self.row_width(compact);
        let zoom_width = if self.zoom_input.is_some() {
            64_f32.min(width)
        } else {
            0.
        };
        let gaps = items
            .windows(2)
            .map(|pair| if pair[0].1 == pair[1].1 { 4. } else { 17. })
            .sum::<f32>();
        let gap_scale = if gaps > 0. {
            ((width - zoom_width - button_count).max(0.) / gaps).min(1.)
        } else {
            1.
        };
        let button_budget = (width - zoom_width - gaps * gap_scale).max(0.);
        let button_scale = if compact && desired > width {
            (button_budget / (button_count.max(1.) * 28.)).min(1.)
        } else {
            1.
        };
        let action_width = if compact {
            button_count * 28. * button_scale + zoom_width + gaps * gap_scale
        } else {
            desired
        };
        // Compact mode still has room for the preset on many window sizes.
        // Reserve it before the document name, never by clipping later actions.
        let extra = self
            .buttons
            .iter()
            .filter(|b| b.presentation.visible && b.dropdown.is_some())
            .map(|b| b.full_width() - 28.)
            .sum::<f32>();
        let show_preset = compact && extra > 0. && width >= desired + extra;
        let action_width = action_width + if show_preset { extra } else { 0. };
        let desired_status = status_slot_width(&self.model.status);
        self.status_width = if desired_status > 0. && width >= action_width + desired_status + 104.
        {
            desired_status
        } else {
            0.
        };
        self.name_width = (width - action_width - self.status_width - 12.).clamp(0., 160.);
        let mut x = bounds.min.x + self.name_width + if self.name_width > 0. { 12. } else { 0. };
        self.separators.clear();
        let mut previous = None;
        let height = bounds.height();
        let height = if height.is_nan() {
            28.
        } else {
            height.clamp(0., 28.)
        };
        let y = bounds.min.y + (bounds.height() - height).max(0.) * 0.5;
        for (item, group) in items {
            if let Some(previous) = previous {
                if previous != group {
                    self.separators.push(x + 8. * gap_scale);
                    x += 17. * gap_scale;
                } else {
                    x += 4. * gap_scale;
                }
            }
            let w = match item {
                RowItem::Zoom => zoom_width,
                RowItem::Action(index) => {
                    let icon_only =
                        compact && !(show_preset && self.buttons[index].dropdown.is_some());
                    self.buttons[index].set_compact(icon_only);
                    if icon_only {
                        28. * button_scale
                    } else {
                        self.buttons[index].full_width()
                    }
                }
            }
            .min((bounds.max.x - self.status_width - x).max(0.));
            let rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + height));
            match item {
                RowItem::Zoom => self.zoom_input.as_mut().unwrap().arrange_in_slot(rect),
                RowItem::Action(index) => self.buttons[index].arrange_in_slot(rect),
            }
            x += w;
            previous = Some(group);
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.doc_icon.collect_icon_requests(collector);
        for button in &self.buttons {
            button.collect_icon_requests(collector);
        }
    }
}
fn style_zoom_input(input: &mut TextInput, theme: &Theme) {
    let style = input.style_mut();
    *style = eui::TextInputStyle::from_theme(theme);
    style.font_size = 11.;
    style.padding = Vec2::new(6., 4.);
    style.min_size = Vec2::new(64., 28.);
    style.corner_radii = CornerRadii::same(4.);
}
fn parse_zoom(text: &str) -> Option<f32> {
    let text = text.trim();
    let percentage = text
        .strip_suffix('%')
        .unwrap_or(text)
        .trim()
        .parse::<f32>()
        .ok()?;
    (percentage.is_finite() && (10. ..=800.).contains(&percentage)).then_some(percentage / 100.)
}
fn zoom_text(factor: f32) -> String {
    let percentage = if factor.is_finite() {
        factor * 100.
    } else {
        100.
    };
    let text = format!("{percentage:.1}");
    format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
}
fn contains(bounds: Rect, point: Vec2) -> bool {
    point.x >= bounds.min.x
        && point.x < bounds.max.x
        && point.y >= bounds.min.y
        && point.y < bounds.max.y
}
fn fit_measured_text(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(text) <= width {
        return text.into();
    }
    if measure("…") > width {
        return String::new();
    }
    let boundaries: Vec<_> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut low = 0;
    let mut high = boundaries.len().saturating_sub(2);
    while low < high {
        let middle = (low + high).div_ceil(2);
        let candidate = format!("{}…", &text[..boundaries[middle]]);
        if measure(&candidate) <= width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    format!("{}…", &text[..boundaries[low]])
}
fn status_slot_width(status: &str) -> f32 {
    if status.is_empty() {
        return 0.;
    }
    let text_width: f32 = status
        .chars()
        .map(|c| if c.is_ascii() { 7. } else { 12. })
        .sum();
    (text_width + 16.).clamp(76., 116.)
}
fn shorten(text: &str, width: f32) -> String {
    let advance = |c: char| if c.is_ascii() { 7. } else { 12. };
    if text.chars().map(advance).sum::<f32>() <= width {
        return text.into();
    }
    if width < 12. {
        return String::new();
    }
    let mut result = String::new();
    let mut used = 0.;
    for c in text.chars() {
        let next = advance(c);
        if used + next > width - 12. {
            break;
        }
        result.push(c);
        used += next;
    }
    result.push('…');
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{
        BoundedSemanticsWidget, SemanticsAction, SemanticsActionRequest, UiRuntime, UiScene,
    };

    fn zoom_model() -> ToolbarModel {
        let mut model = model(0);
        model.status.clear();
        model.zoom = Some(ZoomPresentation {
            factor: 1.,
            enabled: true,
        });
        model.actions = [
            (
                PrimaryAction::BlueprintRun,
                ToolbarGroup::Runtime,
                "运行",
                "cell/actions/play",
            ),
            (
                PrimaryAction::BlueprintStop,
                ToolbarGroup::Runtime,
                "终止",
                "cell/actions/stop",
            ),
            (
                PrimaryAction::BlueprintSave,
                ToolbarGroup::History,
                "保存",
                "cell/actions/save",
            ),
            (
                PrimaryAction::BlueprintUndo,
                ToolbarGroup::History,
                "撤销",
                "cell/actions/undo",
            ),
            (
                PrimaryAction::BlueprintRedo,
                ToolbarGroup::History,
                "重做",
                "cell/actions/redo",
            ),
            (
                PrimaryAction::BlueprintZoomOut,
                ToolbarGroup::View,
                "缩小",
                "cell/actions/zoom-out",
            ),
            (
                PrimaryAction::BlueprintZoomIn,
                ToolbarGroup::View,
                "放大",
                "cell/actions/zoom-in",
            ),
            (
                PrimaryAction::BlueprintMaximize,
                ToolbarGroup::View,
                "蓝图全屏 / 恢复",
                "cell/navigation/fullscreen",
            ),
            (
                PrimaryAction::BlueprintFit,
                ToolbarGroup::View,
                "适应视图",
                "cell/actions/fit-view",
            ),
            (
                PrimaryAction::UiCanvasSize,
                ToolbarGroup::Canvas,
                "画布尺寸",
                "cell/actions/fit-view",
            ),
            (
                PrimaryAction::UiPreview,
                ToolbarGroup::Canvas,
                "预览",
                "cell/actions/play",
            ),
        ]
        .into_iter()
        .map(|(action, group, label, icon)| ActionPresentation {
            action,
            group,
            label: label.into(),
            icon,
            enabled: true,
            selected: false,
            icon_only: action != PrimaryAction::UiPreview,
            overlays: None,
            visible: true,
        })
        .collect();
        model
    }

    fn zoom_runtime() -> (UiRuntime, WidgetId, WidgetId) {
        let toolbar = TitlebarToolbar::new(zoom_model());
        let id = toolbar.id();
        let zoom = toolbar.zoom_id().unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(toolbar));
        runtime.update(Vec2::new(720., 35.));
        runtime.focus_widget(zoom);
        runtime.update(Vec2::new(720., 35.));
        (runtime, id, zoom)
    }

    fn commands(
        runtime: &mut UiRuntime,
        id: WidgetId,
        actions: &[UiAction],
    ) -> Vec<ToolbarCommand> {
        runtime
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let toolbar = widget
                    .as_any_mut()
                    .downcast_mut::<TitlebarToolbar>()
                    .unwrap();
                actions
                    .iter()
                    .filter_map(|action| toolbar.action(action).map(|(command, _)| command))
                    .collect()
            })
            .unwrap()
    }

    fn text(runtime: &UiRuntime, zoom: WidgetId) -> String {
        runtime
            .scene()
            .with_widget(zoom, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }

    fn semantic_zoom_text(runtime: &mut UiRuntime, id: WidgetId, zoom: WidgetId, value: &str) {
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: zoom,
            action: SemanticsAction::SetValue(value.into()),
        });
        let frame = runtime.update(Vec2::new(720., 35.));
        assert!(commands(runtime, id, &frame.actions).is_empty());
    }

    #[test]
    fn titlebar_zoom_parser_accepts_bounded_percentages_and_rejects_nonfinite_input() {
        for (value, factor) in [
            ("100", 1.),
            (" 100% ", 1.),
            ("12.5%", 0.125),
            ("800", 8.),
            ("10%", 0.1),
        ] {
            assert_eq!(parse_zoom(value), Some(factor));
        }
        for value in [
            "",
            "NaN",
            "nan%",
            "inf",
            "Infinity%",
            "9.9%",
            "801",
            "-100",
            "100%%",
            "one",
        ] {
            assert_eq!(parse_zoom(value), None, "{value}");
        }
        assert_eq!(zoom_text(1.), "100%");
        assert_eq!(zoom_text(1.255), "125.5%");
    }

    #[test]
    fn titlebar_zoom_runtime_keyboard_submit_emits_view_command() {
        let (mut runtime, id, zoom) = zoom_runtime();
        runtime.select_all();
        runtime.insert_text("125.5%");
        let frame = runtime.update(Vec2::new(720., 35.));
        assert!(commands(&mut runtime, id, &frame.actions).is_empty());
        assert_eq!(text(&runtime, zoom), "125.5%");
        runtime.submit_text();
        let frame = runtime.update(Vec2::new(720., 35.));
        assert_eq!(
            commands(&mut runtime, id, &frame.actions),
            vec![ToolbarCommand::SetZoom(1.255)]
        );
        assert_eq!(text(&runtime, zoom), "125.5%");
    }

    #[test]
    fn titlebar_zoom_semantic_draft_survives_refresh_and_commits_on_blur() {
        let (mut runtime, id, zoom) = zoom_runtime();
        semantic_zoom_text(&mut runtime, id, zoom, "150");
        let button = runtime
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let toolbar = widget
                    .as_any_mut()
                    .downcast_mut::<TitlebarToolbar>()
                    .unwrap();
                let mut model = toolbar.model.clone();
                model.zoom.as_mut().unwrap().factor = 1.25;
                model.status = "进度已刷新".into();
                toolbar.sync(model);
                toolbar.action_id(PrimaryAction::BlueprintRun).unwrap()
            })
            .unwrap();
        assert_eq!(text(&runtime, zoom), "150");
        runtime.focus_widget(button);
        let frame = runtime.update(Vec2::new(720., 35.));
        assert_eq!(
            commands(&mut runtime, id, &frame.actions),
            vec![ToolbarCommand::SetZoom(1.5)]
        );
        assert_eq!(text(&runtime, zoom), "150%");
    }

    #[test]
    fn titlebar_zoom_focus_without_edits_tracks_actual_zoom_and_does_not_revert_on_blur() {
        let (mut runtime, id, zoom) = zoom_runtime();
        let button = runtime
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let toolbar = widget
                    .as_any_mut()
                    .downcast_mut::<TitlebarToolbar>()
                    .unwrap();
                let mut model = toolbar.model.clone();
                model.zoom.as_mut().unwrap().factor = 2.;
                toolbar.sync(model);
                toolbar.action_id(PrimaryAction::BlueprintRun).unwrap()
            })
            .unwrap();
        assert_eq!(text(&runtime, zoom), "200%");
        runtime.focus_widget(button);
        let frame = runtime.update(Vec2::new(720., 35.));
        assert!(commands(&mut runtime, id, &frame.actions).is_empty());
    }
    #[test]
    fn titlebar_zoom_draft_gate_distinguishes_idle_focus_from_unconfirmed_input() {
        let (mut runtime, id, zoom) = zoom_runtime();
        let has_draft = |runtime: &UiRuntime| {
            runtime
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TitlebarToolbar>()
                        .unwrap()
                        .has_unconfirmed_draft()
                })
                .unwrap()
        };
        assert!(!has_draft(&runtime));
        semantic_zoom_text(&mut runtime, id, zoom, "175");
        assert!(has_draft(&runtime));
        let frame = runtime.scene_mut().update(
            Vec2::new(720., 35.),
            eui::UiInput {
                cancel: true,
                ..Default::default()
            },
        );
        assert!(commands(&mut runtime, id, &frame.actions).is_empty());
        assert!(!has_draft(&runtime));
    }

    #[test]
    fn display_retirement_restores_zoom_without_a_command_or_focus_change() {
        let (mut runtime, id, zoom) = zoom_runtime();
        semantic_zoom_text(&mut runtime, id, zoom, "175");
        let focused = runtime.scene().focused_widget();
        let window_focused = runtime.scene().is_window_focused();
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let toolbar = widget
                    .as_any_mut()
                    .downcast_mut::<TitlebarToolbar>()
                    .unwrap();
                assert!(toolbar.has_unconfirmed_draft());
                toolbar.cancel_unconfirmed_draft();
                assert!(!toolbar.has_unconfirmed_draft());
            });
        assert_eq!(text(&runtime, zoom), "100%");
        assert_eq!(runtime.scene().focused_widget(), focused);
        assert_eq!(runtime.scene().is_window_focused(), window_focused);
        let frame = runtime.update(Vec2::new(720., 35.));
        assert!(commands(&mut runtime, id, &frame.actions).is_empty());
    }

    #[test]
    fn titlebar_zoom_escape_and_invalid_submit_restore_latest_actual_factor() {
        let (mut runtime, id, zoom) = zoom_runtime();
        semantic_zoom_text(&mut runtime, id, zoom, "175");
        runtime.scene_mut().with_widget_mut(id, |widget| {
            let toolbar = widget
                .as_any_mut()
                .downcast_mut::<TitlebarToolbar>()
                .unwrap();
            let mut model = toolbar.model.clone();
            model.zoom.as_mut().unwrap().factor = 1.2;
            toolbar.sync(model);
        });
        let frame = runtime.scene_mut().update(
            Vec2::new(720., 35.),
            eui::UiInput {
                cancel: true,
                ..Default::default()
            },
        );
        assert!(commands(&mut runtime, id, &frame.actions).is_empty());
        assert_eq!(text(&runtime, zoom), "120%");
        for value in ["NaN", "Inf", "900", "invalid"] {
            semantic_zoom_text(&mut runtime, id, zoom, value);
            runtime.submit_text();
            let frame = runtime.update(Vec2::new(720., 35.));
            assert!(commands(&mut runtime, id, &frame.actions).is_empty());
            assert_eq!(text(&runtime, zoom), "120%");
        }
    }

    #[test]
    fn titlebar_zoom_owner_replacement_rejects_old_source_and_disabled_field() {
        let mut old = TitlebarToolbar::new(zoom_model());
        let id = old.zoom_id().unwrap();
        let action = UiAction::new(id, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("150%".into()));
        let mut model = zoom_model();
        if let ToolbarOwner::Document { group, .. } = &mut model.owner {
            *group = Some("replacement".into());
        }
        let mut replacement = TitlebarToolbar::new(model);
        assert_ne!(replacement.zoom_id(), Some(id));
        assert!(!replacement.contains_action(id));
        assert_eq!(replacement.action(&action), None);
        old.zoom_input.as_mut().unwrap().set_text("150%");
        let mut disabled = old.model.clone();
        disabled.zoom.as_mut().unwrap().enabled = false;
        old.sync(disabled);
        assert_eq!(old.action(&action), None);
        assert_eq!(old.zoom_input.as_ref().unwrap().text(), "100%");
    }

    #[test]
    fn titlebar_group_layout_preserves_multiplier_and_stop_for_six_to_ten_actions() {
        for count in 6..=10 {
            for width in [720., 560., 420., 300.] {
                let mut model = zoom_model();
                model.actions.truncate(count);
                let mut toolbar = TitlebarToolbar::new(model);
                toolbar.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(width, 35.)));
                assert!(
                    (toolbar.zoom_input.as_ref().unwrap().bounds().width() - 64.).abs() < 0.001
                );
                assert!(toolbar.preferred_size().x <= 720.);
                assert!(toolbar.separators.len() >= 2);
                let mut last = 0.;
                for (item, _) in toolbar.row_items() {
                    let bounds = match item {
                        RowItem::Action(index) => toolbar.buttons[index].bounds(),
                        RowItem::Zoom => toolbar.zoom_input.as_ref().unwrap().bounds(),
                    };
                    assert!(bounds.width() > 0., "count={count}, width={width}");
                    assert!(bounds.min.x >= last);
                    assert!(bounds.max.x <= width + 0.01);
                    assert_eq!(bounds.height(), 28.);
                    last = bounds.max.x;
                }
                assert!(
                    toolbar
                        .buttons
                        .iter()
                        .find(|button| button.presentation.action == PrimaryAction::BlueprintStop)
                        .unwrap()
                        .bounds()
                        .width()
                        > 0.
                );
            }
        }
    }
    #[test]
    fn ui_surface_modes_fit_the_thirty_five_pixel_slot_without_stretching_groups() {
        use ui_editor_frontend::author_view::UiAuthorSurface;
        for surface in [UiAuthorSurface::Layout, UiAuthorSurface::Logic] {
            for width in [720., 480., 320., 220.] {
                let mut model = zoom_model();
                if let ToolbarOwner::Document {
                    kind, ui_surface, ..
                } = &mut model.owner
                {
                    *kind = EditorKind::Ui;
                    *ui_surface = Some(surface);
                }
                model.actions[0].action = PrimaryAction::UiDesign;
                model.actions[0].label = "布局".into();
                model.actions[1].action = PrimaryAction::UiPreview;
                model.actions[1].label = "预览".into();
                model.actions.insert(
                    2,
                    ActionPresentation {
                        action: PrimaryAction::UiLogic,
                        label: "逻辑".into(),
                        icon: "cell/resources/blueprint-scene",
                        enabled: true,
                        selected: surface == UiAuthorSurface::Logic,
                        icon_only: false,
                        overlays: None,
                        visible: true,
                        group: ToolbarGroup::Runtime,
                    },
                );
                if surface == UiAuthorSurface::Logic {
                    model.actions.retain(|action| {
                        !matches!(
                            action.action,
                            PrimaryAction::UiPreview | PrimaryAction::UiCanvasSize
                        )
                    });
                }
                let mut toolbar = TitlebarToolbar::new(model);
                toolbar.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(width, 35.)));
                let mut right = 0.;
                for (item, _) in toolbar.row_items() {
                    let bounds = match item {
                        RowItem::Action(index) => {
                            let button = &toolbar.buttons[index];
                            if button.presentation.icon_only {
                                assert!(button.bounds().width() <= 28.01);
                            }
                            button.bounds()
                        }
                        RowItem::Zoom => toolbar.zoom_input.as_ref().unwrap().bounds(),
                    };
                    assert!(bounds.width() > 0. && bounds.min.x >= right);
                    assert!(
                        bounds.max.x <= width + 0.01 && bounds.min.y >= 0. && bounds.max.y <= 35.
                    );
                    assert_eq!(bounds.height(), 28.);
                    right = bounds.max.x;
                }
            }
        }
    }
    fn model(count: usize) -> ToolbarModel {
        ToolbarModel {
            owner: ToolbarOwner::Document {
                graph: None,
                graph_trial: None,
                ui_test: None,
                ui_surface: None,
                spatial_surface: None,
                project: db::ProjectId::from_bytes([1; 16]).unwrap(),
                asset: db::AssetId::from_bytes([2; 16]).unwrap(),
                kind: EditorKind::Scene,
                root: WidgetId::new_v4(),
                group: Some("main".into()),
            },
            name: "很长的场景文档名称用于检查窄窗口.cell".into(),
            description: "场景文档".into(),
            icon: "cell/resources/scene-3d",
            status: "运行中".into(),
            zoom: None,
            actions: [
                (PrimaryAction::SceneRun, "运行", "cell/actions/play"),
                (PrimaryAction::ScenePause, "暂停", "cell/actions/pause"),
                (PrimaryAction::SceneStop, "终止", "cell/actions/stop"),
            ]
            .into_iter()
            .take(count)
            .map(|(action, label, icon)| ActionPresentation {
                action,
                group: ToolbarGroup::Runtime,
                label: label.into(),
                icon,
                enabled: true,
                selected: false,
                icon_only: false,
                overlays: None,
                visible: true,
            })
            .collect(),
        }
    }
    #[test]
    fn particle_overlay_menu_refreshes_checks_without_closing_or_remounting() {
        let mut model = model(1);
        let item = &mut model.actions[0];
        item.action = PrimaryAction::ParticleOptions;
        item.overlays = Some([true; OverlayOption::ITEMS.len()]);
        let mut toolbar = TitlebarToolbar::new(model.clone());
        let id = toolbar.buttons[0].id();
        let dropdown = toolbar.buttons[0].dropdown.as_mut().unwrap();
        dropdown.set_open(true);
        assert_eq!(dropdown.menu().item_extra("floor"), Some("✓"));
        for (option, key, _) in OverlayOption::ITEMS {
            let action = UiAction::new(id, UiActionKind::Activated)
                .with_value(UiActionValue::Text(key.into()));
            assert_eq!(
                toolbar.action(&action),
                Some((ToolbarCommand::ToggleOverlay(option), model.owner.clone()))
            );
        }
        model.actions[0].overlays.as_mut().unwrap()[1] = false;
        toolbar.sync(model);
        let dropdown = toolbar.buttons[0].dropdown.as_ref().unwrap();
        assert!(dropdown.is_open());
        assert_eq!(dropdown.id(), id);
        assert_eq!(dropdown.menu().item_extra("floor"), None);
        assert_eq!(dropdown.menu().item_extra("grid"), Some("✓"));
    }

    #[test]
    fn canvas_preset_caption_is_inside_the_menu_button_when_space_permits() {
        let mut model = zoom_model();
        let size = model
            .actions
            .iter_mut()
            .find(|a| a.action == PrimaryAction::UiCanvasSize)
            .unwrap();
        size.label = "1920×1080 ▾".into();
        size.icon_only = false;
        let mut toolbar = TitlebarToolbar::new(model);
        let compact = toolbar.row_width(true);
        for (width, labeled) in [(compact + 100., true), (compact, false), (720., true)] {
            toolbar.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(width, 35.)));
            let size = toolbar
                .buttons
                .iter()
                .find(|b| b.dropdown.is_some())
                .unwrap();
            assert_eq!(!size.compact, labeled);
            assert_eq!(size.bounds(), size.dropdown.as_ref().unwrap().bounds());
            assert_eq!(size.bounds().width() > 28., labeled);
            assert!(size.semantics().label.unwrap().contains("1920×1080"));
            assert!(
                toolbar
                    .buttons
                    .iter()
                    .all(|b| b.bounds().max.x <= width + 0.01)
            );
        }
    }

    #[test]
    fn titlebar_compaction_keeps_every_action_and_accessible_label() {
        for width in [560., 360., 220., 120., 90., 45.] {
            let mut toolbar = TitlebarToolbar::new(model(3));
            let bounds = Rect::from_min_max(Vec2::new(10., 8.), Vec2::new(10. + width, 40.));
            toolbar.arrange_in_slot(bounds);
            for button in &toolbar.buttons {
                let b = button.bounds();
                assert!(b.width() > 0., "{width}: {:?}", button.presentation.action);
                assert!(b.min.x >= bounds.min.x && b.max.x <= bounds.max.x + 0.001);
                assert_eq!(
                    button.semantics().label.as_deref(),
                    Some(button.presentation.label.as_str())
                );
            }
            if width < 220. {
                assert!(toolbar.buttons.iter().all(|b| b.compact));
                assert_eq!(toolbar.status_width, 0.);
            }
        }
    }

    #[test]
    fn runtime_pause_and_resume_share_a_slot_without_reusing_the_action_identity() {
        let mut model = model(3);
        for (button, action) in model.actions.iter_mut().zip([
            PrimaryAction::ApplicationPause,
            PrimaryAction::ApplicationResume,
            PrimaryAction::ApplicationStop,
        ]) {
            button.action = action;
            button.icon_only = true;
        }
        model.actions[1].enabled = false;
        model.actions[1].visible = false;
        let mut toolbar = TitlebarToolbar::new(model.clone());
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(400., 35.));
        toolbar.arrange_in_slot(bounds);
        let pause_bounds = toolbar.buttons[0].bounds();
        let stop_bounds = toolbar.buttons[2].bounds();
        let pause = toolbar.buttons[0].id();
        let resume = toolbar.buttons[1].id();
        assert_ne!(pause, resume);

        model.actions[0].enabled = false;
        model.actions[0].visible = false;
        model.actions[1].enabled = true;
        model.actions[1].visible = true;
        assert!(toolbar.sync(model));
        assert_eq!(toolbar.invalidation(), WidgetInvalidation::Layout);
        toolbar.arrange_in_slot(bounds);
        assert_eq!(toolbar.buttons[1].bounds(), pause_bounds);
        assert_eq!(toolbar.buttons[2].bounds(), stop_bounds);
        assert!(!toolbar.buttons[0].visibility().is_visible());
        assert_eq!(
            toolbar.action(&UiAction::new(pause, UiActionKind::Activated)),
            None
        );
        assert_eq!(
            toolbar
                .action(&UiAction::new(resume, UiActionKind::Activated))
                .unwrap()
                .0,
            ToolbarCommand::Primary(PrimaryAction::ApplicationResume)
        );
    }
    #[test]
    fn titlebar_remounts_changed_controls_even_for_the_same_document() {
        let mut ready = model(3);
        let toolbar = TitlebarToolbar::new(ready.clone());
        assert_eq!(toolbar.update_for(&ready), ToolbarUpdate::Unchanged);
        ready.actions[0].enabled = false;
        assert_eq!(toolbar.update_for(&ready), ToolbarUpdate::Refresh);
        ready.actions.swap(0, 1);
        assert_eq!(toolbar.update_for(&ready), ToolbarUpdate::Remount);
        ready.actions.swap(0, 1);
        ready.zoom = Some(ZoomPresentation {
            factor: 1.0,
            enabled: true,
        });
        assert_eq!(toolbar.update_for(&ready), ToolbarUpdate::Remount);
        ready.zoom = None;
        ready.actions.truncate(2);
        assert_eq!(toolbar.update_for(&ready), ToolbarUpdate::Remount);
        let replacement = TitlebarToolbar::new(ready);
        assert!(!replacement.contains_action(toolbar.action_id(PrimaryAction::SceneStop).unwrap()));
        assert_eq!(
            replacement.update_for(&toolbar.model),
            ToolbarUpdate::Remount
        );
    }
    #[test]
    fn titlebar_status_update_preserves_identities_but_new_owner_replaces_them() {
        let mut toolbar = TitlebarToolbar::new(model(2));
        toolbar.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, toolbar.preferred_size()));
        toolbar.mark_clean();
        let id = toolbar.action_id(PrimaryAction::SceneRun).unwrap();
        let mut update = toolbar.model.clone();
        update.status = "已暂停".into();
        assert!(toolbar.sync(update));
        assert_eq!(toolbar.invalidation(), WidgetInvalidation::Paint);
        assert_eq!(toolbar.action_id(PrimaryAction::SceneRun), Some(id));
        assert!(!toolbar.sync(toolbar.model.clone()));
        let replacement = TitlebarToolbar::new(model(2));
        assert!(!replacement.contains_action(id));
    }
    #[test]
    fn titlebar_buttons_retheme_every_visual_state() {
        let mut toolbar = TitlebarToolbar::new(model(2));
        let mut light = Theme::default();
        light.palette.text = Color32::from_rgb(12, 34, 56);
        light.palette.surface = Color32::from_rgb(240, 240, 240);
        light.palette.elevated = Color32::from_rgb(224, 224, 224);
        toolbar.apply_theme(&light);
        for button in &toolbar.buttons {
            let style = button.button.style();
            assert_eq!(style.normal.text_color, light.palette.text);
            assert_eq!(style.hover.text_color, light.palette.text);
            assert_eq!(style.focus.text_color, light.palette.text);
            assert_eq!(style.pressed.text_color, light.palette.text);
            assert_eq!(style.disabled.text_color, light.palette.muted);
        }
    }
    #[test]
    fn titlebar_name_ellipsis_uses_actual_wide_glyph_metrics() {
        let measure = |text: &str| {
            text.chars()
                .map(|c| {
                    if c == 'W' || c == '…' || !c.is_ascii() {
                        12.
                    } else {
                        6.
                    }
                })
                .sum::<f32>()
        };
        for text in [
            "WWWWWWWWWWWWWWWWWWWW",
            "中文场景文件名很长",
            "simple-file.scene",
        ] {
            for width in [0., 8., 12., 55., 160.] {
                let fitted = fit_measured_text(text, width, measure);
                assert!(measure(&fitted) <= width);
                if measure(text) > width && width >= 12. {
                    assert!(fitted.ends_with('…'));
                }
            }
        }
    }
    #[test]
    fn titlebar_ellipsis_fits_its_name_slot() {
        for width in [0., 8., 12., 30., 80., 120.] {
            let label = shorten("很长的文档名abcdefghijklmnopqrstuvwxyz", width);
            let measured = label
                .chars()
                .map(|c| if c.is_ascii() { 7. } else { 12. })
                .sum::<f32>();
            assert!(measured <= width, "{label}, {width}");
        }
    }
}
