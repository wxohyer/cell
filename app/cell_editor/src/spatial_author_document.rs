//! App composition only: Scene/Prefab/Effect content and its owning author graph.
use blueprint_editor_frontend::document::BlueprintDocument;
use eui::{LayoutConstraints, Renderer, Widget, WidgetId, WidgetRef, WidgetVisibility};
use eui::{WidgetExt, WidgetSurface};
use math::{Rect, Vec2};
use std::{cell::Cell, rc::Rc};
pub type HostPresetAction = (
    crate::blueprint_actions::BlueprintEditContext,
    &'static str,
    Option<(&'static str, cell_semantics::SemanticRef)>,
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SceneAuthorSurface {
    Layout,
    Logic,
}
type SharedSurface = Rc<Cell<SceneAuthorSurface>>;
pub(crate) struct SpatialAuthorView {
    pub logic: Option<BlueprintDocument>,
    pub surface: SharedSurface,
    pub layout_root: WidgetId,
    logic_layer: WidgetId,
    local_form: Option<WidgetId>,
    theme: eui::Theme,
    effect: bool,
    local_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    local_choices: Vec<(String, cell_semantics::SemanticRef)>,
}
impl SpatialAuthorView {
    pub fn wrap(layout: WidgetRef, theme: &eui::Theme) -> (WidgetRef, Self) {
        let layout_root = layout.id();
        let surface = Rc::new(Cell::new(SceneAuthorSurface::Layout));
        let logic_layer = SurfaceLayer::lazy(surface.clone(), SceneAuthorSurface::Logic);
        let logic_layer_id = logic_layer.id();
        let root = Box::new(AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            children: [
                SurfaceLayer::new(layout, surface.clone(), SceneAuthorSurface::Layout),
                logic_layer,
            ],
        });
        (
            root,
            Self {
                logic: None,
                surface,
                layout_root,
                logic_layer: logic_layer_id,
                local_form: None,
                theme: theme.clone(),
                effect: false,
                local_context: None,
                local_choices: Vec::new(),
            },
        )
    }

    pub fn set_theme(&mut self, theme: eui::Theme) {
        self.theme = theme;
    }

    pub fn ensure_logic(&mut self, ui: &mut eui::DeclarativeUi) -> &mut BlueprintDocument {
        if self.logic.is_none() {
            let (logic_root, logic) = BlueprintDocument::new_with_theme(&self.theme);
            let logic_root = LocalReferenceForm::new(logic_root);
            let local_form = logic_root.id();
            let mut pending: Option<WidgetRef> = Some(Box::new(logic_root));
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.logic_layer, |w| {
                    if let Some(layer) = w.as_any_mut().downcast_mut::<SurfaceLayer>()
                        && let Some(child) = pending.take()
                    {
                        layer.install_child(child);
                    }
                });
            self.local_form = Some(local_form);
            self.logic = Some(logic);
        }
        self.logic.as_mut().expect("logic document initialized")
    }
}
struct SurfaceLayer {
    id: WidgetId,
    child: Option<WidgetRef>,
    views: SharedSurface,
    surface: SceneAuthorSurface,
    bounds: Rect,
    dirty: bool,
    last: SceneAuthorSurface,
}
impl SurfaceLayer {
    fn new(child: WidgetRef, views: SharedSurface, surface: SceneAuthorSurface) -> Self {
        let last = views.get();
        Self {
            id: WidgetId::new_v4(),
            child: Some(child),
            views,
            surface,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            last,
        }
    }
    fn lazy(views: SharedSurface, surface: SceneAuthorSurface) -> Self {
        let last = views.get();
        Self {
            id: WidgetId::new_v4(),
            child: None,
            views,
            surface,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            last,
        }
    }
    fn install_child(&mut self, mut child: WidgetRef) {
        if self.bounds.width() > 0.0 || self.bounds.height() > 0.0 {
            child.arrange_in_slot(self.bounds);
        }
        self.child = Some(child);
        self.dirty = true;
    }
}
impl Widget for SurfaceLayer {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        self.child
            .as_ref()
            .map_or(Vec2::ZERO, |child| child.preferred_size())
    }
    fn measure(&self, input: LayoutConstraints) -> Vec2 {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_ref()
        {
            child.measure(input)
        } else {
            Vec2::ZERO
        }
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.visibility().is_visible()
            && let Some(child) = self.child.as_ref()
        {
            renderer.render_widget(child.as_ref());
        }
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_ref()
        {
            visit(child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_mut()
        {
            visit(child.as_mut());
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.last != self.views.get() {
            // Showing/hiding a retained surface changes active geometry and focus.
            eui::WidgetInvalidation::Layout
        } else if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.last = self.views.get();
        if self.visibility().participates_in_layout()
            && let Some(child) = self.child.as_mut()
        {
            child.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            visibility: {
                if self.views.get() == self.surface {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                }
            },
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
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

impl eui::BoundedSemanticsWidget for SurfaceLayer {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.child.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then(|| self.child.as_deref()).flatten()
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            self.child.as_deref_mut()
        } else {
            None
        }
    }
}

impl eui::WidgetSurface for SurfaceLayer {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if let Some(child) = self.child.as_mut() {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
    }
    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = self.child.as_ref() {
            visit(child.as_ref());
        }
    }
    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = self.child.as_mut() {
            visit(child.as_mut());
        }
    }
}
struct AuthorSurfaces {
    id: WidgetId,
    bounds: Rect,
    children: [SurfaceLayer; 2],
    dirty: bool,
}
impl Widget for AuthorSurfaces {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640., 480.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            if child.visibility().is_visible() {
                renderer.render_widget(child);
            }
        }
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visit(child);
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visit(child);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // Child invalidation is summarized through the active tree. In
        // particular, an unpainted hidden Blueprint must not become Layout here.
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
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

impl eui::BoundedSemanticsWidget for AuthorSurfaces {
    // Keep the legacy retained slots, including the collapsed surface. EUI
    // checks visibility on the exact indexed path before accepting input.
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.children.len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.children.get(index).map(|child| child as &dyn Widget)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.children
            .get_mut(index)
            .map(|child| child as &mut dyn Widget)
    }
}

impl eui::WidgetSurface for AuthorSurfaces {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        for child in &mut self.children {
            child.arrange_in_slot(rect);
        }
        self.dirty = true;
    }
}

/// A local-reference form; selection is disposable view state, confirmation is one Command.
const HOST_PRESETS: [(&str, &str); 7] = [
    ("读取本地变换", "scene.get_transform"),
    ("设置完整本地变换", "scene.set_transform"),
    ("设置启用", "scene.set_active"),
    ("播放动画", "animator.play"),
    ("暂停动画", "animator.pause"),
    ("设置动画进度", "animator.seek"),
    ("设置动画速度", "animator.set_speed"),
];
// The local-reference picker exposes anchors and emitters, not EffectInstance.
// Keep the identifiers coupled to the real, typed host signatures.
const EFFECT_PRESETS: [(&str, &str); 11] = [
    (
        "启用 / 停止发射",
        blueprint::HostOperation::EffectSetEmitterEnabled.identifier(),
    ),
    (
        "设置发射速率",
        blueprint::HostOperation::EffectSetEmitterRate.identifier(),
    ),
    (
        "设置大小倍率",
        blueprint::HostOperation::EffectSetEmitterSize.identifier(),
    ),
    (
        "设置颜色倍率",
        blueprint::HostOperation::EffectSetEmitterTint.identifier(),
    ),
    (
        "设置锚点变换",
        blueprint::HostOperation::EffectSetAnchorTransform.identifier(),
    ),
    (
        "播放声音",
        blueprint::HostOperation::EffectSoundPlay.identifier(),
    ),
    (
        "暂停声音",
        blueprint::HostOperation::EffectSoundPause.identifier(),
    ),
    (
        "停止声音",
        blueprint::HostOperation::EffectSoundStop.identifier(),
    ),
    (
        "从指定秒数播放声音",
        blueprint::HostOperation::EffectSoundSeek.identifier(),
    ),
    (
        "设置声音音量",
        blueprint::HostOperation::EffectSoundSetVolume.identifier(),
    ),
    (
        "设置声音循环",
        blueprint::HostOperation::EffectSoundSetLooping.identifier(),
    ),
];
fn presets(effect: bool) -> &'static [(&'static str, &'static str)] {
    if effect {
        &EFFECT_PRESETS
    } else {
        &HOST_PRESETS
    }
}
pub(crate) struct LocalReferenceForm {
    id: WidgetId,
    bounds: Rect,
    pub(crate) label: eui::Label,
    pub(crate) choice: eui::Select,
    pub(crate) add: eui::Button,
    pub(crate) operation: eui::Select,
    transform_component: eui::Select,
    pub(crate) operation_add: eui::Button,
    canvas: WidgetRef,
}
impl LocalReferenceForm {
    fn sync_controls(&mut self, effect: bool, editable: bool) {
        let transform = !effect && self.operation.selected() == Some(1);
        let partial = transform && self.transform_component.selected().is_some_and(|i| i > 0);
        self.transform_component.set_enabled(editable && transform);
        self.operation_add.set_enabled(
            editable
                && self.operation.selected().is_some()
                && (!partial || self.choice.selected().is_some()),
        );
        self.add
            .set_enabled(editable && self.choice.selected().is_some());
    }

    fn operation_select(effect: bool) -> eui::Select {
        eui::Select::from_options(
            presets(effect)
                .iter()
                .map(|(label, id)| eui::SelectOption::new(*id, *label))
                .collect(),
        )
    }
    fn component_select() -> eui::Select {
        let mut select = eui::Select::new(vec![
            "完整变换".into(),
            "只改位置".into(),
            "只改旋转（度）".into(),
            "只改缩放".into(),
        ]);
        select.set_selected(Some(0));
        select
    }
    fn new(canvas: WidgetRef) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            label: eui::Label::new("获取实体"),
            choice: {
                let mut choice = eui::Select::new(Vec::new());
                choice.set_show_search(true);
                choice
            },
            add: eui::Button::new("获取实体"),
            operation: Self::operation_select(false),
            operation_add: eui::Button::new("添加操作"),
            transform_component: Self::component_select(),
            canvas,
        }
    }
}
impl Widget for LocalReferenceForm {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640., 480.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, r: &mut Renderer) {
        self.visit_children(&mut |child| r.render_widget(child));
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        f(&self.label);
        f(&self.choice);
        f(&self.add);
        f(&self.operation);
        f(&self.operation_add);
        f(&self.transform_component);
        f(self.canvas.as_ref());
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.label);
        f(&mut self.choice);
        f(&mut self.add);
        f(&mut self.operation);
        f(&mut self.operation_add);
        f(&mut self.transform_component);
        f(self.canvas.as_mut());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // This wrapper owns no paint or measurement state; its ordinary child
        // controls and canvas report their own precise invalidation.
        eui::WidgetInvalidation::Clean
    }
    fn mark_clean(&mut self) {
        self.label.mark_clean();
        self.choice.mark_clean();
        self.add.mark_clean();
        self.operation.mark_clean();
        self.operation_add.mark_clean();
        self.transform_component.mark_clean();
        self.canvas.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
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

impl eui::BoundedSemanticsWidget for LocalReferenceForm {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(7)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(&self.label),
            1 => Some(&self.choice),
            2 => Some(&self.add),
            3 => Some(&self.operation),
            4 => Some(&self.operation_add),
            5 => Some(&self.transform_component),
            6 => Some(self.canvas.as_ref()),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(&mut self.label),
            1 => Some(&mut self.choice),
            2 => Some(&mut self.add),
            3 => Some(&mut self.operation),
            4 => Some(&mut self.operation_add),
            5 => Some(&mut self.transform_component),
            6 => Some(self.canvas.as_mut()),
            _ => None,
        }
    }
}

impl eui::WidgetSurface for LocalReferenceForm {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        let width = rect.width().max(0.);
        let compact = width < 480.;
        let rows = if compact { 3. } else { 2. };
        let pitch = 40f32.min(rect.height().max(0.) / rows);
        let gap = 8f32.min(width / 8.);
        let button = 92f32.min(width * 0.28);
        // Select 按自身首选宽度排列，按钮跟随实际列宽，避免被推到视口另一端。
        let available = width - button - 4. * gap;
        let first = if compact { 108. } else { 180f32 }.min(available * 0.5);
        let second = (available - first).min(self.choice.preferred_size().x);
        let middle = first + gap;
        let action = middle + second + gap;
        let slot = |x: f32, row: f32, w: f32| {
            let min = rect.min + Vec2::new(gap + x, pitch * row + pitch * 0.1);
            Rect::from_min_max(min, min + Vec2::new(w, pitch * 0.8))
        };
        self.label.arrange_in_slot(slot(0., 0., first));
        (&mut self.choice as &mut dyn Widget).arrange_in_slot(slot(middle, 0., second));
        self.add.arrange_in_slot(slot(action, 0., button));
        let operation_width = if compact { action - gap } else { first };
        (&mut self.operation as &mut dyn Widget).arrange_in_slot(slot(0., 1., operation_width));
        self.operation_add.arrange_in_slot(slot(action, 1., button));
        let component = if compact {
            slot(0., 2., operation_width)
        } else {
            slot(middle, 1., second)
        };
        (&mut self.transform_component as &mut dyn Widget).arrange_in_slot(component);
        let top = (rect.min.y + rows * pitch).min(rect.max.y);
        self.canvas
            .arrange_in_slot(Rect::from_min_max(Vec2::new(rect.min.x, top), rect.max));
    }
}
impl SpatialAuthorView {
    pub fn sync_local_choices(
        &mut self,
        ui: &mut eui::DeclarativeUi,
        context: Option<crate::blueprint_actions::BlueprintEditContext>,
        choices: impl Iterator<Item = (String, cell_semantics::SemanticRef)>,
        writable: bool,
        effect: bool,
        open_hint: Option<&str>,
    ) {
        // The cache describes the installed form, including its operation presets.
        let Some(local_form) = self.local_form else {
            return;
        };
        let changed = self.local_context != context || self.effect != effect;
        self.effect = effect;
        self.local_context = context;
        if changed {
            self.local_choices = choices.collect();
        }
        let theme = ui.theme();
        let update = |widget: &mut dyn Widget| {
            let form = widget
                .as_any_mut()
                .downcast_mut::<LocalReferenceForm>()
                .unwrap();
            if changed {
                form.choice = eui::Select::from_options(
                    self.local_choices
                        .iter()
                        .enumerate()
                        .map(|(index, c)| {
                            eui::SelectOption::new(
                                format!("local:{index}"),
                                format!(
                                    "{} · {}",
                                    c.0,
                                    match &c.1.identity {
                                        cell_semantics::SemanticIdentity::DocumentPath {
                                            path,
                                            ..
                                        } => path.as_str(),
                                        _ => "",
                                    }
                                ),
                            )
                        })
                        .collect(),
                );
                form.choice.set_show_search(true);
                form.add = eui::Button::new(if effect {
                    "获取引用"
                } else {
                    "获取实体"
                });
                form.operation = LocalReferenceForm::operation_select(effect);
                form.operation_add = eui::Button::new("添加操作");
                form.transform_component = if effect {
                    let mut hint = eui::Select::new(Vec::new());
                    hint.set_placeholder_override(Some("将引用连至目标引脚".into()));
                    hint
                } else {
                    LocalReferenceForm::component_select()
                };
                form.choice.apply_theme(&theme);
                form.add.apply_theme(&theme);
                form.operation.apply_theme(&theme);
                form.operation_add.apply_theme(&theme);
                form.transform_component.apply_theme(&theme);
            }
            form.label.set_text(if let Some(hint) = open_hint {
                hint
            } else if !writable {
                "只读/忙碌"
            } else if context.is_none() {
                "请打开逻辑"
            } else if effect {
                "锚点 / 发射器"
            } else if self.local_choices.is_empty() {
                "没有自有实体"
            } else if form.choice.selected().is_none() {
                "先选择实体"
            } else {
                "获取实体"
            });
            form.sync_controls(effect, writable && context.is_some());
        };
        if changed {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(local_form, update);
        } else {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(local_form, update);
        }
    }
    // A picker changes only the form. No author receipt will refresh its buttons.
    pub fn refresh_local_selection(
        &self,
        ui: &mut eui::DeclarativeUi,
        source: WidgetId,
        editable: bool,
    ) -> bool {
        if self.surface.get() != SceneAuthorSurface::Logic {
            return false;
        }
        let Some(local_form) = self.local_form else {
            return false;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(local_form, |widget| {
                let form = widget
                    .as_any_mut()
                    .downcast_mut::<LocalReferenceForm>()
                    .unwrap();
                if ![
                    form.choice.id(),
                    form.operation.id(),
                    form.transform_component.id(),
                ]
                .contains(&source)
                {
                    return false;
                }
                form.sync_controls(self.effect, editable && self.local_context.is_some());
                true
            })
            .unwrap_or(false)
    }

    pub fn host_preset_action(
        &self,
        ui: &eui::DeclarativeUi,
        action: &eui::UiAction,
    ) -> Option<HostPresetAction> {
        if self.surface.get() != SceneAuthorSurface::Logic
            || action.kind != eui::UiActionKind::Activated
        {
            return None;
        }
        let local_form = self.local_form?;
        let (operation, component, target) = ui
            .runtime()
            .scene()
            .with_widget(local_form, |w| {
                let form = w.as_any().downcast_ref::<LocalReferenceForm>()?;
                (form.operation_add.id() == action.source)
                    .then(|| {
                        Some((
                            presets(self.effect).get(form.operation.selected()?)?.1,
                            form.transform_component.selected().unwrap_or(0),
                            form.choice.selected(),
                        ))
                    })
                    .flatten()
            })
            .flatten()?;
        let partial = if operation == "scene.set_transform" && component > 0 {
            let component =
                ["translation", "rotation_euler_degrees", "scale"].get(component - 1)?;
            Some((*component, self.local_choices.get(target?)?.1.clone()))
        } else {
            None
        };
        Some((self.local_context?, operation, partial))
    }
    pub fn local_reference_action(
        &self,
        ui: &eui::DeclarativeUi,
        action: &eui::UiAction,
    ) -> Option<(
        crate::blueprint_actions::BlueprintEditContext,
        String,
        cell_semantics::SemanticRef,
    )> {
        if self.surface.get() != SceneAuthorSurface::Logic
            || action.kind != eui::UiActionKind::Activated
        {
            return None;
        }
        let context = self.local_context?;
        let local_form = self.local_form?;
        let index = ui
            .runtime()
            .scene()
            .with_widget(local_form, |w| {
                let f = w.as_any().downcast_ref::<LocalReferenceForm>()?;
                (action.source == f.add.id())
                    .then(|| f.choice.selected())
                    .flatten()
            })
            .flatten()?;
        let (name, target) = self.local_choices.get(index)?;
        Some((context, name.clone(), target.clone()))
    }
}

#[cfg(test)]
impl SpatialAuthorView {
    pub(crate) fn operation_controls(
        &self,
        ui: &eui::DeclarativeUi,
    ) -> (WidgetId, WidgetId, WidgetId) {
        let local_form = self
            .local_form
            .expect("logic surface initialized before test control lookup");
        ui.runtime()
            .scene()
            .with_widget(local_form, |widget| {
                let form = widget
                    .as_any()
                    .downcast_ref::<LocalReferenceForm>()
                    .unwrap();
                (
                    form.operation.id(),
                    form.transform_component.id(),
                    form.operation_add.id(),
                )
            })
            .unwrap()
    }
    pub(crate) fn local_controls(&self, ui: &eui::DeclarativeUi) -> (WidgetId, WidgetId) {
        let local_form = self
            .local_form
            .expect("logic surface initialized before test control lookup");
        ui.runtime()
            .scene()
            .with_widget(local_form, |widget| {
                let form = widget
                    .as_any()
                    .downcast_ref::<LocalReferenceForm>()
                    .unwrap();
                (form.choice.id(), form.add.id())
            })
            .unwrap()
    }
}

#[cfg(test)]
mod local_reference_form_layout_tests {
    use super::*;
    #[test]
    fn spatial_surface_bounded_slots_match_retained_order_in_both_faces() {
        fn check(widget: &mut dyn Widget) {
            let Some(count) = widget.bounded_semantics_child_count() else {
                return;
            };
            let mut legacy = Vec::new();
            // Bounded indexes describe every retained slot, including the
            // child of a collapsed SurfaceLayer. Active paint traversal is a
            // separate ordered subset, as required by Widget's public contract.
            widget.visit_all_children(&mut |child| legacy.push(child.id()));
            let mut active = Vec::new();
            widget.visit_children(&mut |child| active.push(child.id()));
            let mut cursor = 0;
            for id in active {
                let offset = legacy[cursor..]
                    .iter()
                    .position(|retained| *retained == id)
                    .expect("active children must preserve retained order");
                cursor += offset + 1;
            }
            assert_eq!(count, legacy.len());
            for (index, id) in legacy.into_iter().enumerate() {
                assert_eq!(widget.bounded_semantics_child(index).unwrap().id(), id);
                let child = widget.bounded_semantics_child_mut(index).unwrap();
                assert_eq!(child.id(), id);
                check(child);
            }
            assert!(widget.bounded_semantics_child(count).is_none());
            assert!(widget.bounded_semantics_child_mut(count).is_none());
        }
        let (mut root, view) =
            SpatialAuthorView::wrap(Box::new(eui::Label::new("layout")), &eui::Theme::default());
        for surface in [SceneAuthorSurface::Layout, SceneAuthorSurface::Logic] {
            view.surface.set(surface);
            check(root.as_mut());
            assert_eq!(
                root.bounded_semantics_child(0).unwrap().visibility(),
                if surface == SceneAuthorSurface::Layout {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                }
            );
            assert_eq!(
                root.bounded_semantics_child(1).unwrap().visibility(),
                if surface == SceneAuthorSurface::Logic {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                }
            );
        }
    }
    #[test]
    fn reference_toolbar_keeps_the_longest_hint_clear_of_inputs() {
        let mut form = LocalReferenceForm::new(Box::new(eui::Label::new("canvas")));
        form.label.set_text("没有自有实体");
        for width in [320., 460., 480., 900.] {
            let rect = Rect::from_min_max(Vec2::new(12., 8.), Vec2::new(12. + width, 500.));
            form.arrange_in_slot(rect);
            assert!(form.label.bounds().width() >= form.label.preferred_size().x);
            assert!(form.label.bounds().max.x < form.choice.bounds().min.x);
            assert!(form.choice.bounds().max.x < form.add.bounds().min.x);
            assert!(form.add.bounds().max.x <= rect.max.x);
            let component = form.transform_component.bounds();
            assert!(component.max.y < form.canvas.bounds().min.y);
            if width < 480. {
                assert!(component.min.y > form.operation.bounds().max.y);
            } else {
                assert!(component.min.x > form.operation.bounds().max.x);
                assert!(component.max.x < form.operation_add.bounds().min.x);
            }
        }
    }

    #[test]
    fn tiny_host_reference_slots_keep_canvas_rect_ordered() {
        let mut form = LocalReferenceForm::new(Box::new(eui::Label::new("canvas")));
        for height in [0., 1., 20., 71., 107., 500.] {
            form.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(320., height)));
            assert!(form.canvas.bounds().min.y <= form.canvas.bounds().max.y);
            assert!(form.canvas.bounds().min.y <= height);
        }
    }
}

#[cfg(test)]
#[path = "ui/retained_surface_test_support.rs"]
mod retained_surface_test_support;
#[cfg(test)]
#[test]
fn retained_surface_invalidation_preserves_hidden_debt_and_active_child_paint() {
    retained_surface_test_support::exercise(|layout, logic| {
        let views = Rc::new(Cell::new(SceneAuthorSurface::Layout));
        let root = AuthorSurfaces {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            children: [
                SurfaceLayer::new(layout, views.clone(), SceneAuthorSurface::Layout),
                SurfaceLayer::new(
                    Box::new(LocalReferenceForm::new(logic)),
                    views.clone(),
                    SceneAuthorSurface::Logic,
                ),
            ],
        };
        (
            Box::new(root),
            Box::new(move |logic| {
                views.set(if logic {
                    SceneAuthorSurface::Logic
                } else {
                    SceneAuthorSurface::Layout
                })
            }),
        )
    });
}
