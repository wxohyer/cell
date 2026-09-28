//! Window-local presentation only. Every mounted toolbar is bound to one immutable owner.
use eui::{
    Button, EventContext, IconRequestCollector, LayoutConstraints, Renderer, StrokeStyle, Theme,
    UiAction, UiActionKind, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};

use crate::{editor_registry::EditorKind, scene_execution::SceneRunId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarOwner {
    Document {
        project: db::ProjectId,
        asset: db::AssetId,
        kind: EditorKind,
        root: WidgetId,
        group: Option<String>,
    },
    SceneRun {
        project: db::ProjectId,
        asset: db::AssetId,
        run: SceneRunId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimaryAction {
    BlueprintRun,
    BlueprintStop,
    UiDesign,
    UiPreview,
    SceneRun,
    ScenePause,
    SceneStop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionPresentation {
    pub action: PrimaryAction,
    pub label: String,
    pub icon: &'static str,
    pub enabled: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolbarModel {
    pub owner: ToolbarOwner,
    pub name: String,
    pub description: String,
    pub icon: &'static str,
    pub status: String,
    pub actions: Vec<ActionPresentation>,
}

/// A Button leaf with its stable accessible label retained in the icon-only layout.
struct ActionButton {
    button: Button,
    presentation: ActionPresentation,
    compact: bool,
    theme: Theme,
}
impl ActionButton {
    fn new(presentation: ActionPresentation) -> Self {
        let button = Button::new(&presentation.label)
            .with_icon_ref(cell_icons::IconRef::from_static(presentation.icon));
        let mut result = Self {
            button,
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
        style.disabled.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.disabled.text_color = self.theme.palette.muted;
        self.button.set_enabled(self.presentation.enabled);
    }
    fn update(&mut self, presentation: &ActionPresentation) {
        if &self.presentation == presentation {
            return;
        }
        self.presentation = presentation.clone();
        self.button.set_label(if self.compact {
            ""
        } else {
            &presentation.label
        });
        self.style();
    }
    fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
        self.button.set_label(if compact {
            ""
        } else {
            &self.presentation.label
        });
    }
    fn full_width(&self) -> f32 {
        38. + self.presentation.label.chars().count() as f32 * 12.
    }
}
impl Widget for ActionButton {
    fn id(&self) -> WidgetId {
        self.button.id()
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.button.preferred_size()
    }
    fn layout_support(&self) -> eui::LayoutSupport {
        eui::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.button.arrange_in_slot(bounds);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.button.render(renderer);
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.button.handle_event(ctx, event);
    }
    fn is_focusable(&self) -> bool {
        self.button.is_focusable()
    }
    fn is_enabled(&self) -> bool {
        self.button.is_enabled()
    }
    fn semantics(&self) -> WidgetSemantics {
        let mut semantics = self.button.semantics();
        semantics.label = Some(self.presentation.label.clone());
        semantics.selected = Some(self.presentation.selected);
        semantics
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.button.collect_icon_requests(collector);
    }
    fn update_frame(&mut self, delta: f32, motion: eui::motion::MotionTheme) -> WidgetUpdate {
        self.button.update_frame(delta, motion)
    }
    fn needs_frame(&self) -> bool {
        self.button.needs_frame()
    }
    fn is_dirty(&self) -> bool {
        self.button.is_dirty()
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.button.invalidation()
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean();
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = theme.clone();
        self.style();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
        }
    }
    pub fn sync(&mut self, model: ToolbarModel) -> bool {
        assert_eq!(
            self.model.owner, model.owner,
            "owner replacement requires new button identities"
        );
        assert_eq!(self.buttons.len(), model.actions.len());
        if self.model == model {
            return false;
        }
        let previous_size = self.preferred_size();
        for (button, action) in self.buttons.iter_mut().zip(&model.actions) {
            assert_eq!(button.presentation.action, action.action);
            button.update(action);
        }
        if self.model.icon != model.icon {
            self.doc_icon
                .set_ref(Some(cell_icons::IconRef::from_static(model.icon)));
        }
        self.model = model;
        self.dirty = true;
        self.layout_dirty |= previous_size != self.preferred_size();
        true
    }
    pub fn action_id(&self, action: PrimaryAction) -> Option<WidgetId> {
        self.buttons
            .iter()
            .find(|b| b.presentation.action == action)
            .map(Widget::id)
    }
    /// Generic UI actions carry no device identity. Each button ID belongs to this owner only.
    pub fn action(&mut self, action: &UiAction) -> Option<(PrimaryAction, ToolbarOwner)> {
        let button = self.buttons.iter().find(|b| b.id() == action.source)?;
        match action.kind {
            UiActionKind::Activated if button.presentation.enabled => {
                Some((button.presentation.action, self.model.owner.clone()))
            }
            _ => None,
        }
    }
    pub fn contains_action(&self, source: WidgetId) -> bool {
        self.buttons.iter().any(|b| b.id() == source)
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
        let actions = self
            .buttons
            .iter()
            .map(ActionButton::full_width)
            .sum::<f32>();
        Vec2::new(
            (actions
                + 160.
                + if self.model.status.is_empty() {
                    0.
                } else {
                    76.
                })
            .min(560.),
            28.,
        )
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout_support(&self) -> eui::LayoutSupport {
        eui::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.bounds = bounds;
        self.doc_icon.layout(
            bounds.min + Vec2::new(0., (bounds.height() - 16.) * 0.5),
            Vec2::splat(16.),
        );
        let width = bounds.width().max(0.);
        let gap = 4.;
        let count = self.buttons.len();
        let gaps = gap * count.saturating_sub(1) as f32;
        let labeled = self
            .buttons
            .iter()
            .map(ActionButton::full_width)
            .sum::<f32>()
            + gaps;
        let compact = width < labeled + 76.;
        let action_width = if compact {
            count as f32 * 28. + gaps
        } else {
            labeled
        };
        self.status_width = if !self.model.status.is_empty() && width >= action_width + 180. {
            76.
        } else {
            0.
        };
        self.name_width = (width - action_width - self.status_width - 12.).max(0.);
        let mut x = bounds.min.x + self.name_width + if self.name_width > 0. { 12. } else { 0. };
        for button in &mut self.buttons {
            button.set_compact(compact);
            let desired = if compact {
                ((width - gaps).max(0.) / count.max(1) as f32).min(28.)
            } else {
                button.full_width()
            };
            let available = (bounds.max.x - x).max(0.);
            let w = desired.min(available);
            button.arrange_in_slot(Rect::from_min_max(
                Vec2::new(x, bounds.min.y),
                Vec2::new(x + w, bounds.max.y),
            ));
            x += w + gap;
        }
        self.dirty = true;
        self.layout_dirty = false;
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
        for button in &self.buttons {
            renderer.render_widget(button);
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
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.doc_icon.collect_icon_requests(collector);
        for button in &self.buttons {
            button.collect_icon_requests(collector);
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            return;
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
                    .find(|b| contains(b.bounds(), pointer.position))
                    .map(|b| b.presentation.label.clone())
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
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        for b in &self.buttons {
            f(b)
        }
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for b in &mut self.buttons {
            f(b)
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.buttons.iter().any(Widget::is_dirty)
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
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::default().with_label(self.model.description.clone())
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = theme.clone();
        self.doc_icon.apply_theme(theme);
        for b in &mut self.buttons {
            b.apply_theme(theme)
        }
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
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
        let middle = (low + high + 1) / 2;
        let candidate = format!("{}…", &text[..boundaries[middle]]);
        if measure(&candidate) <= width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    format!("{}…", &text[..boundaries[low]])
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
    fn model(count: usize) -> ToolbarModel {
        ToolbarModel {
            owner: ToolbarOwner::Document {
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
            actions: [
                (PrimaryAction::SceneRun, "运行", "cell/actions/play"),
                (PrimaryAction::ScenePause, "暂停", "cell/actions/pause"),
                (PrimaryAction::SceneStop, "终止", "cell/actions/stop"),
            ]
            .into_iter()
            .take(count)
            .map(|(action, label, icon)| ActionPresentation {
                action,
                label: label.into(),
                icon,
                enabled: true,
                selected: false,
            })
            .collect(),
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
