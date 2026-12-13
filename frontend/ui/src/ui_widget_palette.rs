//! 由保留式 TextInput、ScrollView 和 Collapse 组合而成的 UI 组件库面板。
use eui::WidgetSurface;
use super::*;
use editor_ui_shared::input_intent::{self as editor_input, KeyIntent, PointerPhase};
use eui::widgets::ScrollView;
use eui::{Collapse, CollapseItem, CollapseStyle, TextInput};
use std::cell::Cell;

const PANEL_INSET: f32 = 12.;
const MIN_CARD_WIDTH: f32 = 112.;
const CARD_GAP: f32 = 4.;

fn rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

/// 组件库面板：组合搜索、滚动和分类卡片，复用文档状态中的控件创建资格。
pub(super) struct UiWidgetPalette {
    id: WidgetId,
    bounds: Rect,
    theme: eui::Theme,
    search: TextInput,
    scroll: ScrollView,
    state: Rc<RefCell<State>>,
    query: String,
    expanded: Vec<String>,
    dirty: bool,
    rendered: Cell<bool>,
    painted_target_gen: u64,
    rendered_target_gen: Cell<Option<u64>>,
}
impl UiWidgetPalette {
    pub(super) fn new(state: Rc<RefCell<State>>) -> Self {
        let mut search = TextInput::new();
        search.set_placeholder("搜索组件…");
        search.set_theme_style(|_, style| {
            style.font_size = 12.;
            style.min_size = Vec2::new(120., 30.);
            style.padding = Vec2::new(26., 5.);
        });
        let theme = state.borrow().resources.theme;
        let mut scroll = ScrollView::new();
        scroll.set_theme_style(|_, style| {
            style.background = None;
            style.border_color = None;
            style.border_width = 0.;
            style.shadow = None;
            style.scrollbar.overlay = true;
        });
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        let mut result = Self {
            id: WidgetId::new_v4(),
            bounds: rect(),
            theme,
            search,
            scroll,
            state,
            query: String::new(),
            expanded: vec!["布局".into(), "基础控件".into()],
            dirty: true,
            rendered: Cell::new(false),
            painted_target_gen: 0,
            rendered_target_gen: Cell::new(None),
        };
        theme.apply_to_subtree(&mut result);
        result.rebuild();
        result
    }
    pub(super) fn input_id(&self) -> WidgetId {
        self.search.id()
    }
    pub(super) fn target_indicator_text(&self) -> (String, bool) {
        let s = self.state.borrow();
        if let Some(parent_id) = s.palette_parent()
            && let Some(node) = s.document.as_ref().and_then(|d| d.nodes.get(&parent_id))
        {
            (format!("添加到: {} ({})", node.name, node.tag), true)
        } else {
            ("当前目标不可添加子节点".to_owned(), false)
        }
    }
    fn group_style(&self) -> CollapseStyle {
        let mut style = CollapseStyle::from_theme(&self.theme);
        style.min_width = self.bounds.width().max(120.);
        style.header_height = 32.;
        style.header_padding = Vec2::new(PANEL_INSET, 4.);
        style.body_padding = Vec2::new(PANEL_INSET, 0.);
        style.font_size = 11.;
        style.extra_font_size = 11.;
        style.border_width = 0.;
        style.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.body_background = style.background;
        style.header_background = style.background;
        style.header_hover_background = self.theme.palette.field;
        style
    }
    fn rebuild(&mut self) {
        self.rendered.set(false);
        let mut collapse = Collapse::with_style(self.group_style());
        let tags = self.state.borrow().resources.palette.clone();
        for (name, tags) in groups(&tags) {
            let rows: Vec<_> = tags
                .into_iter()
                .filter(|tag| {
                    format!("{} {}", tag.to_lowercase(), description(tag)).contains(&self.query)
                })
                .map(|tag| PaletteRow::new(tag, self.state.clone()))
                .collect();
            if rows.is_empty() {
                continue;
            }
            let count = rows.len();
            let mut item = CollapseItem::new(
                name,
                name,
                PaletteRows {
                    id: WidgetId::new_v4(),
                    bounds: rect(),
                    rows,
                    columns: 1,
                    dirty: true,
                    rendered: Cell::new(false),
                },
            )
            .with_expanded(!self.query.is_empty() || self.expanded.iter().any(|key| key == name));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique UI palette group");
        }
        // 搜索创建的新行不会经过上一次 Scene 换肤。
        self.theme.apply_to_subtree(&mut collapse);
        self.scroll.set_content(Box::new(collapse));
    }
    fn filter(&mut self) -> bool {
        let query = self.search.text().trim().to_lowercase();
        if query == self.query {
            return false;
        }
        if self.query.is_empty()
            && let Some(collapse) = self
                .scroll
                .content()
                .and_then(|w| w.as_any().downcast_ref::<Collapse>())
        {
            self.expanded = collapse
                .active_keys()
                .iter()
                .map(|key| key.to_string())
                .collect();
        }
        self.query = query;
        self.rebuild();
        self.scroll.set_scroll_offset(Vec2::ZERO);
        self.dirty = true;
        true
    }
}
// 产品分组遵循已批准的设计；能否创建控件由注册表决定。
fn groups(tags: &[String]) -> Vec<(&'static str, Vec<String>)> {
    let layout = [
        "Canvas",
        "AnchorPanel",
        "VBox",
        "HBox",
        "Frame",
        "DockPanel",
        "GridPanel",
        "UniformGridPanel",
        "WrapBox",
        "ScrollView",
        "FrameContainer",
        "OverlayPanel",
        "SizeBox",
        "Visibility",
    ];
    let basic = ["Label", "Button", "TextInput", "Slider"];
    let mut containers = Vec::new();
    let mut controls = Vec::new();
    for tag in layout {
        if tags.iter().any(|value| value == tag) {
            containers.push(tag.to_owned());
        }
    }
    for tag in basic {
        if tags.iter().any(|value| value == tag) {
            controls.push(tag.to_owned());
        }
    }
    for tag in tags {
        if !containers.contains(tag) && !controls.contains(tag) {
            controls.push(tag.clone());
        }
    }
    vec![("基础控件", controls), ("布局", containers)]
}
fn description(tag: &str) -> &str {
    match tag {
        "Canvas" => "自由画布",
        "AnchorPanel" => "锚点容器",
        "VBox" => "垂直布局",
        "HBox" => "水平布局",
        "Label" => "文本标签",
        "Button" => "按钮",
        "TextInput" => "文本输入",
        "Slider" => "滑块",
        "Frame" => "边框容器",
        "DockPanel" => "停靠布局",
        "GridPanel" => "网格布局",
        "UniformGridPanel" => "均匀网格",
        "WrapBox" => "自动换行",
        "ScrollView" => "滚动容器",
        "Checkbox" => "复选框",
        "RadioButton" => "单选按钮",
        "FrameContainer" => "容器",
        "OverlayPanel" => "叠层布局",
        "SizeBox" => "尺寸容器",
        "Visibility" => "显隐容器",
        "Typography" => "排版文本",
        "MathFormula" => "数学公式",
        "Plot" => "函数绘图 · 缩放与平移",
        _ => "基础控件",
    }
}

impl Widget for UiWidgetPalette {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        // 组件库只定制布局，切换主题时原地刷新样式，保留查询、滚动、展开和焦点。
        let style = self.group_style();
        if let Some(group) = self
            .scroll
            .content_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<Collapse>())
        {
            *group.style_mut() = style;
        }
        self.rendered.set(false);
        self.dirty = true;
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240., 400.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.search);
        v(&self.scroll);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.search);
        v(&mut self.scroll);
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(&event.kind, eui::UiEventKind::Frame { .. }) {
            if self.filter() {
                ctx.request_layout();
            }
            return;
        }
        // 先前的诊断快照不能充当后续输入的确认。
        if ctx.phase() == UiEventPhase::Bubble {
            self.rendered.set(false);
        }
        if ctx.phase() == UiEventPhase::Bubble && self.filter() {
            ctx.request_layout();
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // 内容、过滤条件与宽度变化由 ScrollView/Collapse 报告；
        // 此包装控件自身的 dirty 标记和插入目标变化仅影响固定外壳的绘制。
        if self.dirty || self.painted_target_gen != self.state.borrow().author_target_generation() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        if self.rendered.replace(false) {
            self.dirty = false;
            if let Some(target_gen) = self.rendered_target_gen.take() {
                self.painted_target_gen = target_gen;
            }
            self.search.mark_clean();
            self.scroll.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        self.rendered.set(true);
        self.rendered_target_gen
            .set(Some(self.state.borrow().author_target_generation()));
        r.push_clip(self.bounds);
        r.render_widget(&self.search);
        let inset = PANEL_INSET.min(self.bounds.width() * 0.5);
        let target_rect = Rect::from_min_max(
            self.bounds.min + Vec2::new(inset, 42.),
            Vec2::new(self.bounds.max.x - inset, self.bounds.min.y + 60.),
        );
        if target_rect.width() > 4. && target_rect.height() > 0. {
            let (label, available) = self.target_indicator_text();
            let text_color = if available {
                self.theme.palette.accent
            } else {
                self.theme.palette.muted
            };
            r.push_clip(target_rect);
            r.draw_text(target_rect.min + Vec2::new(2., 3.), &label, text_color, 10.5, None);
            r.pop_clip();
        }
        r.render_widget(&self.scroll);
        r.draw_icon(
            &builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(20., 15.),
                self.bounds.min + Vec2::new(36., 31.),
            ),
            self.theme.palette.muted,
        );
        r.pop_clip();
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for UiWidgetPalette {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.rendered.set(false);
        self.bounds = r;
        let inset = PANEL_INSET.min(r.width() * 0.5);
        self.search.arrange_in_slot(Rect::from_min_max(
            r.min + Vec2::new(inset, 8.),
            Vec2::new(r.max.x - inset, r.min.y + 38.),
        ));
        let content_width = self.search.bounds().width();
        if let Some(c) = self
            .scroll
            .content_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<Collapse>())
        {
            let style = c.style_mut();
            style.min_width = r.width().max(0.);
            style.header_padding.x = inset;
            style.body_padding.x = inset;
            for item in c.items_mut() {
                if let Some(rows) = item
                    .content_mut()
                    .as_any_mut()
                    .downcast_mut::<PaletteRows>()
                {
                    // Collapse 在排列分类内容前先读取其首选高度。
                    rows.columns = rows.columns_for_width(content_width);
                }
            }
        }
        self.scroll.layout(
            r.min + Vec2::new(0., 64.),
            Vec2::new(r.width(), (r.height() - 64.).max(0.)),
        );
        self.dirty = true;
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(
            &builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(20., 15.),
                self.bounds.min + Vec2::new(36., 31.),
            ),
        );
    }
}
/// 同分类卡片的响应式排列容器，只在实际绘制后确认本轮脏状态。
struct PaletteRows {
    id: WidgetId,
    bounds: Rect,
    rows: Vec<PaletteRow>,
    columns: usize,
    dirty: bool,
    rendered: Cell<bool>,
}

impl PaletteRows {
    fn columns_for_width(&self, width: f32) -> usize {
        if self.rows.len() > 1 && width >= MIN_CARD_WIDTH * 2. + CARD_GAP {
            2
        } else {
            1
        }
    }
}

impl Widget for PaletteRows {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            MIN_CARD_WIDTH * 2. + CARD_GAP,
            self.rows.len().div_ceil(self.columns) as f32 * 48.,
        )
    }
    fn measure(&self, c: eui::LayoutConstraints) -> Vec2 {
        Vec2::new(
            c.max.x.min(MIN_CARD_WIDTH * 2. + CARD_GAP),
            self.rows.len().div_ceil(self.columns_for_width(c.max.x)) as f32 * 48.,
        )
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.rendered.set(false);
        self.bounds = Rect::from_min_max(p, p + size);
        self.columns = self.columns_for_width(size.x);
        let width = (size.x - CARD_GAP * (self.columns - 1) as f32) / self.columns as f32;
        for (i, row) in self.rows.iter_mut().enumerate() {
            row.layout(
                p + Vec2::new(
                    (i % self.columns) as f32 * (width + CARD_GAP),
                    (i / self.columns) as f32 * 48.,
                ),
                Vec2::new(width, 40.),
            );
        }
        self.dirty = true;
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        for row in &self.rows {
            v(row);
        }
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        for row in &mut self.rows {
            v(row);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        if self.rendered.replace(false) {
            self.dirty = false;
            for row in &mut self.rows {
                row.mark_clean();
            }
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        self.rendered.set(true);
        for row in &self.rows {
            r.render_widget(row);
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
/// 卡片按下时冻结的作者目标与代际，用于阻止切换目标后继续执行旧创建动作。
struct Lease {
    root: UiNodeId,
    parent: UiNodeId,
    revision: u64,
    epoch: u64,
}
/// 单个控件创建卡片，持有标签、按压租约和绘制代际；不直接修改作品文档。
struct PaletteRow {
    id: WidgetId,
    bounds: Rect,
    tag: String,
    state: Rc<RefCell<State>>,
    press: Option<Lease>,
    hovered: bool,
    pressed: bool,
    dirty: bool,
    painted: u64,
    rendered_epoch: Cell<Option<u64>>,
    palette: eui::ThemePalette,
    mode: eui::ThemeMode,
}
impl PaletteRow {
    fn new(tag: String, state: Rc<RefCell<State>>) -> Self {
        let theme = state.borrow().resources.theme;
        Self {
            id: WidgetId::new_v4(),
            bounds: rect(),
            tag,
            state,
            press: None,
            hovered: false,
            pressed: false,
            dirty: true,
            painted: 0,
            rendered_epoch: Cell::new(None),
            palette: theme.palette,
            mode: theme.mode,
        }
    }
    fn lease(&self) -> Option<Lease> {
        let s = self.state.borrow();
        Some(Lease {
            root: s.document.as_ref()?.root,
            parent: s.palette_parent()?,
            revision: s.revision,
            epoch: s.author_target_generation(),
        })
    }
    fn activate(&self, lease: Lease) {
        if self.lease() != Some(lease) {
            return;
        }
        self.state
            .borrow_mut()
            .actions
            .push(UiAuthorAction::Create {
                parent: lease.parent,
                tag: self.tag.clone(),
                revision: lease.revision,
            });
    }
    fn icon_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(10., 10.),
            self.bounds.min + Vec2::new(30., 30.),
        )
    }
}
impl Widget for PaletteRow {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(180., 34.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.rendered_epoch.set(None);
        self.bounds = Rect::from_min_max(p, p + size);
        self.dirty = true;
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.rendered_epoch.set(None);
        self.palette = theme.palette;
        self.mode = theme.mode;
        self.dirty = true;
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let Some(pointer) = editor_input::pointer(event) {
            match pointer.phase {
                PointerPhase::Enter => {
                    if !self.hovered {
                        self.hovered = true;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    if self.lease().is_some() {
                        ctx.set_cursor_icon(eui::CursorIcon::Pointer);
                    }
                }
                PointerPhase::Leave => {
                    if self.hovered || self.pressed {
                        self.hovered = false;
                        self.pressed = false;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                }
                PointerPhase::Begin => {
                    self.press = self.lease();
                    if self.press.is_some() && !self.pressed {
                        self.pressed = true;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.capture_pointer();
                    ctx.request_focus();
                }
                PointerPhase::End => {
                    if self.pressed {
                        self.pressed = false;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    if let Some(lease) = self.press.take()
                        && pointer.position.x >= self.bounds.min.x
                        && pointer.position.x <= self.bounds.max.x
                        && pointer.position.y >= self.bounds.min.y
                        && pointer.position.y <= self.bounds.max.y
                    {
                        self.activate(lease);
                    }
                    ctx.release_pointer();
                }
                PointerPhase::Cancel => {
                    self.press = None;
                    if self.pressed {
                        self.pressed = false;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.release_pointer();
                }
                _ => {}
            }
        } else if matches!(
            editor_input::key(event),
            Some(KeyIntent::Confirm | KeyIntent::Activate)
        ) {
            if let Some(lease) = self.lease() {
                self.activate(lease);
            }
            ctx.stop_propagation();
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // 创建资格和作者状态代际仅影响外观与输入租约，不影响卡片测量；
        // 卡片边界与标签的布局归属保持固定。
        if self.dirty || self.painted != self.state.borrow().epoch {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        if let Some(epoch) = self.rendered_epoch.take() {
            self.dirty = false;
            self.painted = epoch;
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        self.rendered_epoch.set(Some(self.state.borrow().epoch));
        let enabled = self.lease().is_some();
        let p = self.palette;
        let light = self.mode == eui::ThemeMode::Light;
        let (bg, border) = if enabled && self.pressed {
            (
                eui::ThemePalette::blend(p.surface, p.accent, 0.19),
                light.then(|| StrokeStyle::new(p.accent, 1.0)),
            )
        } else if enabled && self.hovered {
            (
                p.selection_surface(),
                light.then(|| StrokeStyle::new(p.accent.with_alpha(150), 1.0)),
            )
        } else {
            (if light { p.field } else { p.elevated }, None)
        };
        r.draw_rounded_rect(self.bounds, 5., Some(bg), border);
        r.push_clip(self.bounds);
        let color = if enabled { p.text } else { p.muted };
        let icon = if !enabled {
            p.muted
        } else if light || self.hovered || self.pressed {
            p.accent
        } else {
            eui::ThemePalette::blend(p.muted, p.text, 0.35)
        };
        r.draw_icon(&author_widget_icon(&self.tag), self.icon_rect(), icon);
        r.draw_text(
            self.bounds.min + Vec2::new(38., 6.),
            &self.tag,
            color,
            12.,
            None,
        );
        r.draw_text(
            self.bounds.min + Vec2::new(38., 23.),
            description(&self.tag),
            p.muted,
            10.,
            None,
        );
        r.pop_clip();
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if self.lease().is_some() { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            enabled: self.lease().is_some(),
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

impl eui::BoundedSemanticsWidget for PaletteRow {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Group,
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        let lease = self.lease();
        let identity = format!(
            "{}:{:?}",
            self.tag,
            lease.map(|l| (l.root, l.parent, l.revision, l.epoch))
        );
        vec![eui::SemanticsNode {
            id: eui::virtual_semantics_id(self.id, &identity),
            owner: self.id,
            bounds: self.bounds,
            enabled: lease.is_some(),
            focused: false,
            clips_children: false,
            semantics: eui::WidgetSemantics {
                role: eui::SemanticsRole::Button,
                label: Some(format!("{} · {}", self.tag, description(&self.tag))),
                actions: if lease.is_some() {
                    vec![eui::SemanticsActionKind::Activate]
                } else {
                    vec![]
                },
                ..Default::default()
            },
            children: vec![],
        }]
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        a: &eui::SemanticsAction,
    ) -> Option<eui::WidgetUpdate> {
        if target != self.semantics_children()[0].id || *a != eui::SemanticsAction::Activate {
            return None;
        }
        self.activate(self.lease()?);
        Some(Default::default())
    }
}

impl eui::WidgetSurface for PaletteRow {
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(&author_widget_icon(&self.tag), self.icon_rect());
    }
}

#[cfg(test)]
mod tests {
    use eui::BoundedSemanticsWidget;
    use super::*;
    fn fixture() -> UiAuthorViews {
        let views = UiAuthorViews::new();
        let document = LayoutDocument::new(
            "Palette",
            ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
        );
        views.set_document(Some(Arc::new(document)), 4);
        views
    }
    #[test]
    fn palette_card_uses_the_selected_leafs_parent_and_keeps_its_press_lease() {
        use ui_editor::layout_document::UiLayoutNode;
        let views = UiAuthorViews::new();
        let registry = ui_editor::layout_document::author_registry();
        let mut doc = LayoutDocument::new("GUI", UiLayoutNode::new("OverlayPanel"));
        let add = |doc: &mut LayoutDocument, parent, tag| {
            doc.add_node(
                parent,
                doc.nodes[&parent].children.len(),
                UiLayoutNode::new(tag),
                doc.default_slot(parent, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap()
        };
        let root = doc.root;
        let group = add(&mut doc, root, "VBox");
        let first = add(&mut doc, group, "Button");
        let second = add(&mut doc, group, "Label");
        views.set_document(Some(Arc::new(doc)), 3);
        let row = PaletteRow::new("TextInput".into(), views.state.clone());
        views.set_selection(Some(first));
        let press = row.lease().unwrap();
        assert_eq!(press.parent, group);
        views.set_selection(Some(second));
        row.activate(press);
        assert!(views.drain_actions().is_empty());
        row.activate(row.lease().unwrap());
        assert!(matches!(views.drain_actions().as_slice(),
            [UiAuthorAction::Create { parent, tag, revision: 3 }] if *parent == group && tag == "TextInput"));
    }

    #[test]
    fn painted_palette_stays_clean_on_unrelated_input_but_filter_and_resize_layout() {
        let views = fixture();
        let palette = AuthorView::new(Kind::Palette, views.state.clone());
        let mut scene = eui::UiScene::new(palette);
        let size = Vec2::new(260., 500.);
        scene.update(size, Default::default());
        let palette = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .palette_controls
            .as_ref()
            .unwrap();
        let viewport = palette.scroll.viewport_rect();
        let collapse = palette
            .scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap();
        assert!(
            collapse
                .items()
                .iter()
                .filter_map(|item| item.content().as_any().downcast_ref::<PaletteRows>())
                .flat_map(|rows| &rows.rows)
                .any(|row| row.bounds.min.y > viewport.max.y),
            "fixture must include actual cards below the 500px viewport clip"
        );
        let unrelated = eui::UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(900., 900.),
                pressed: false,
                released: false,
            }),
            scroll_delta: Vec2::new(0., -40.),
            ..Default::default()
        };
        for _ in 0..3 {
            let frame = scene.update(size, unrelated.clone());
            assert_eq!(
                frame.timings.layout_passes, 0,
                "painted component library must not relayout on unrelated input"
            );
            assert!(!frame.mesh_changed);
        }
        let palette = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<AuthorView>()
            .unwrap()
            .palette_controls
            .as_mut()
            .unwrap();
        palette.search.set_text_silent("Button");
        assert!(palette.filter());
        let frame = scene.update(size, unrelated.clone());
        assert!(
            frame.timings.layout_passes > 0,
            "filter must still rebuild and measure its actual rows"
        );
        let frame = scene.update(size, unrelated.clone());
        assert_eq!(frame.timings.layout_passes, 0);
        let frame = scene.update(Vec2::new(210., 500.), unrelated.clone());
        assert!(
            frame.timings.layout_passes > 0,
            "real width changes must retain layout work"
        );
        assert_eq!(
            scene
                .update(Vec2::new(210., 500.), unrelated)
                .timings
                .layout_passes,
            0
        );
    }

    #[test]
    fn palette_cleanup_cannot_acknowledge_unpainted_or_snapshot_then_changed_geometry() {
        let views = fixture();
        let mut palette = UiWidgetPalette::new(views.state.clone());
        palette.layout(Vec2::ZERO, Vec2::new(260., 500.));
        palette.mark_clean();
        assert!(palette.dirty, "hidden/unpainted palette remains dirty");
        assert!(palette.scroll.invalidation().needs_layout());
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        palette.render(&mut renderer); // 仅生成诊断快照，尚未清理实际控件状态。
        palette.layout(Vec2::ZERO, Vec2::new(210., 500.));
        palette.mark_clean();
        assert!(
            palette.dirty,
            "an old snapshot must not acknowledge later geometry"
        );
        assert!(palette.scroll.invalidation().needs_layout());
        let mut row = PaletteRow::new("Button".into(), views.state.clone());
        row.layout(Vec2::ZERO, Vec2::new(116., 40.));
        row.mark_clean();
        assert!(row.is_dirty());
        row.render(&mut renderer);
        row.layout(Vec2::ZERO, Vec2::new(100., 40.));
        row.mark_clean();
        assert!(
            row.is_dirty(),
            "unpainted replacement geometry must survive cleanup"
        );
        row.render(&mut renderer);
        row.mark_clean();
        assert!(!row.is_dirty());
        assert!(
            row.rendered_epoch.get().is_none(),
            "render acknowledgement is consumed once"
        );
        row.apply_theme(&eui::Theme::light());
        row.mark_clean();
        assert!(
            row.is_dirty(),
            "new theme after a consumed paint is not acknowledged"
        );
    }

    #[test]
    fn filtered_rows_and_search_follow_live_theme_without_losing_input() {
        let views = fixture();
        let mut palette = UiWidgetPalette::new(views.state.clone());
        let id = palette.input_id();
        for theme in [eui::Theme::light(), eui::Theme::dark(), eui::Theme::light()] {
            theme.apply_to_subtree(&mut palette);
            assert_eq!(palette.input_id(), id);
            assert_eq!(palette.search.text(), palette.query);
            assert_eq!(palette.search.style().background, theme.palette.field);
            assert_eq!(palette.search.style().text_color, theme.palette.text);
            for query in ["but", ""] {
                palette.search.set_text(query);
                assert!(palette.filter());
                let group = palette
                    .scroll
                    .content()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<Collapse>()
                    .unwrap();
                assert_eq!(group.style().text_color, theme.palette.text);
                let rows = group.items()[0]
                    .content()
                    .as_any()
                    .downcast_ref::<PaletteRows>()
                    .unwrap();
                assert_eq!(rows.rows[0].palette, theme.palette);
                assert_eq!(rows.rows[0].mode, theme.mode);
            }
            palette.search.set_text("button");
            assert!(palette.filter());
        }
    }

    #[test]
    fn collapsed_palette_bodies_keep_unpainted_debt_when_visible_chrome_is_cleaned() {
        let views = fixture();
        let mut palette = UiWidgetPalette::new(views.state.clone());
        palette.expanded.clear();
        palette.rebuild();
        palette.layout(Vec2::ZERO, Vec2::new(260., 500.));
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        palette.render(&mut renderer);
        palette.mark_clean();
        assert!(!palette.dirty);
        let collapse = palette
            .scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap();
        assert!(collapse.active_keys().is_empty());
        for item in collapse.items() {
            let rows = item
                .content()
                .as_any()
                .downcast_ref::<PaletteRows>()
                .unwrap();
            assert!(rows.dirty);
            assert!(!rows.rendered.get());
            assert!(
                rows.rows
                    .iter()
                    .all(|row| row.is_dirty() && row.rendered_epoch.get().is_none())
            );
        }
    }

    #[test]
    fn collapse_groups_keep_all_registry_tags_and_reflow_cards() {
        let views = fixture();
        let tags = views.state.borrow().resources.palette.clone();
        let groups = groups(&tags);
        assert_eq!(
            groups.iter().map(|g| g.0).collect::<Vec<_>>(),
            vec!["基础控件", "布局"]
        );
        let mut flattened = groups.iter().flat_map(|g| g.1.clone()).collect::<Vec<_>>();
        flattened.sort();
        let mut expected = tags;
        expected.sort();
        assert_eq!(flattened, expected);

        let mut palette = UiWidgetPalette::new(views.state.clone());
        // 以搜索栏和卡片共用的可用宽度决定列数。
        for (width, columns) in [(280., 2), (260., 2), (252., 2), (251., 1), (210., 1)] {
            let origin = Vec2::new(32., 96.);
            palette.layout(origin, Vec2::new(width, 500.));
            let collapse = palette
                .scroll
                .content()
                .unwrap()
                .as_any()
                .downcast_ref::<Collapse>()
                .unwrap();
            assert_eq!(collapse.active_keys(), vec!["基础控件", "布局"]);
            let rows = collapse.items()[0]
                .content()
                .as_any()
                .downcast_ref::<PaletteRows>()
                .unwrap();
            let viewport = palette.scroll.viewport_rect();
            assert_eq!(viewport.width(), width);
            assert!(collapse.bounds().height() > viewport.height());
            let search = palette.search.bounds();
            assert_eq!(search.min.x - origin.x, 12.);
            assert_eq!(origin.x + width - search.max.x, 12.);
            assert_eq!(rows.bounds.min.x, search.min.x);
            assert_eq!(rows.bounds.max.x, search.max.x);
            assert_eq!(rows.rows[0].bounds.min.x, search.min.x);
            assert_eq!(rows.rows[columns - 1].bounds.max.x, search.max.x);
            let scrollbar = &palette.scroll.style().scrollbar;
            assert!(rows.rows.iter().all(|row| {
                row.bounds.max.x < viewport.max.x - scrollbar.thickness - scrollbar.padding
            }));
            assert_eq!(rows.rows[0].bounds.height(), 40.);
            assert_eq!(
                rows.preferred_size().y,
                rows.rows.len().div_ceil(columns) as f32 * 48.
            );
            if columns == 2 {
                assert_eq!(rows.rows[1].bounds.min.x - rows.rows[0].bounds.max.x, 4.);
                assert_eq!(rows.rows[0].bounds.width(), rows.rows[1].bounds.width());
            } else {
                assert_eq!(rows.rows[1].bounds.min.y - rows.rows[0].bounds.min.y, 48.);
            }
        }
        palette.search.set_text("滑块");
        assert!(palette.filter());
        palette.layout(Vec2::ZERO, Vec2::new(280., 500.));
        let collapse = palette
            .scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap();
        assert_eq!(collapse.items().len(), 1);
        let rows = collapse.items()[0]
            .content()
            .as_any()
            .downcast_ref::<PaletteRows>()
            .unwrap();
        assert_eq!(rows.rows.len(), 1);
        assert_eq!(rows.rows[0].tag, "Slider");
        assert!(collapse.bounds().height() <= palette.scroll.viewport_rect().height());
        assert_eq!(rows.rows[0].bounds.min.x, palette.search.bounds().min.x);
        assert_eq!(rows.rows[0].bounds.max.x, palette.search.bounds().max.x);
    }
    #[test]
    fn card_actions_reject_old_document_revision_and_busy_context() {
        let views = fixture();
        let mut row = PaletteRow::new("Button".into(), views.state.clone());
        let lease = row.lease().unwrap();
        let target = row.semantics_children()[0].id;
        views.set_busy(true);
        row.activate(lease);
        assert!(views.drain_actions().is_empty());
        views.set_busy(false);
        row.activate(lease);
        assert!(views.drain_actions().is_empty());
        assert!(
            row.perform_semantics_action(target, &eui::SemanticsAction::Activate)
                .is_none()
        );
        let target = row.semantics_children()[0].id;
        row.perform_semantics_action(target, &eui::SemanticsAction::Activate)
            .unwrap();
        assert!(
            matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create{tag,..}] if tag=="Button")
        );
    }

    #[test]
    fn card_lease_is_stable_through_render_epoch_but_not_author_target_changes() {
        let views = fixture();
        let mut row = PaletteRow::new("Button".into(), views.state.clone());
        let lease = row.lease().unwrap();
        let id = row.semantics_children()[0].id;
        // 真实的嵌套预览帧也使用同一条收集路径。
        let mut frame = eui::UiFrame::default();
        frame.mesh_changed = true;
        views.state.borrow_mut().collect_platform(frame);
        assert!(row.lease() == Some(lease));
        assert_eq!(row.semantics_children()[0].id, id);
        row.perform_semantics_action(id, &eui::SemanticsAction::Activate)
            .unwrap();
        assert_eq!(views.drain_actions().len(), 1);
        let document = views.state.borrow().document.clone();
        views.set_document(document, 5);
        assert_ne!(row.semantics_children()[0].id, id);
        assert!(
            row.perform_semantics_action(id, &eui::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn actual_canvas_and_palette_keep_fresh_virtual_card_through_focus_and_mouse_gesture() {
        let views = fixture();
        let mut registry = WidgetFactoryRegistry::new();
        views.register_factories(&mut registry).unwrap();
        let mut built = eui::declarative::UiDocument::parse(
            "<HBox><UiAuthorCanvas id=\"canvas\"/><UiAuthorPalette id=\"palette\"/></HBox>",
        )
        .unwrap()
        .build(&eui::declarative::StyleSheet::default(), &registry)
        .unwrap();
        let canvas = built.id("canvas").unwrap();
        let mut scene = eui::UiScene::from_boxed(built.take_root());
        scene.set_root_slot_layout(true);
        let mut runtime = eui::UiRuntime::new(scene);
        let size = Vec2::new(900., 600.);
        runtime.update(size);
        fn find<'a>(node: &'a eui::SemanticsNode, label: &str) -> Option<&'a eui::SemanticsNode> {
            if node.semantics.label.as_deref() == Some(label) {
                return Some(node);
            }
            node.children.iter().find_map(|node| find(node, label))
        }
        let search = find(&runtime.scene().semantics_tree().unwrap(), "搜索组件…")
            .unwrap()
            .id;
        for query in ["TextInput", "Label", "Button", ""] {
            runtime.perform_semantics_action(eui::SemanticsActionRequest {
                target: search,
                action: eui::SemanticsAction::SetValue(query.into()),
            });
            runtime.update(size);
            let label = if query == "TextInput" {
                "TextInput · 文本输入"
            } else if query == "Label" {
                "Label · 文本标签"
            } else {
                "Button · 按钮"
            };
            let before = find(&runtime.scene().semantics_tree().unwrap(), label)
                .unwrap()
                .clone();
            assert!(before.bounds.width() > 0. && before.bounds.height() > 0.);
            runtime.focus_widget(canvas);
            runtime.update(size);
            runtime.focus_widget(search);
            runtime.update(size);
            let after = find(&runtime.scene().semantics_tree().unwrap(), label)
                .unwrap()
                .clone();
            assert_eq!(before.id, after.id, "query={query}");
            assert_eq!(before.owner, after.owner);
            let p = (after.bounds.min + after.bounds.max) * 0.5;
            runtime.pointer_moved(p);
            runtime.pointer_pressed();
            runtime.update(size);
            runtime.pointer_released();
            runtime.update(size);
            assert!(
                matches!(
                    views.drain_actions().as_slice(),
                    [UiAuthorAction::Create { revision: 4, .. }]
                ),
                "query={query}"
            );
        }
    }
    #[test]
    fn logic_surface_rejects_fresh_and_old_card_targets_until_layout_returns() {
        let views = fixture();
        let mut row = PaletteRow::new("Button".into(), views.state.clone());
        let old = row.semantics_children()[0].id;
        let lease = row.lease().unwrap();
        views.set_surface(UiAuthorSurface::Logic);
        row.activate(lease);
        assert!(
            row.perform_semantics_action(old, &eui::SemanticsAction::Activate)
                .is_none()
        );
        let fresh = row.semantics_children()[0].id;
        assert!(!row.semantics_children()[0].enabled);
        assert!(
            row.perform_semantics_action(fresh, &eui::SemanticsAction::Activate)
                .is_none()
        );
        assert!(views.drain_actions().is_empty());
        views.set_surface(UiAuthorSurface::Layout);
        assert!(
            row.perform_semantics_action(old, &eui::SemanticsAction::Activate)
                .is_none()
        );
        let fresh = row.semantics_children()[0].id;
        assert!(
            row.perform_semantics_action(fresh, &eui::SemanticsAction::Activate)
                .is_some()
        );
        assert!(
            matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create {tag,..}] if tag=="Button")
        );
    }

    #[test]
    fn palette_row_hover_and_press_use_paint_only_invalidation_and_target_indicator_updates() {
        use ui_editor::layout_document::UiLayoutNode;
        let views = UiAuthorViews::new();
        let registry = ui_editor::layout_document::author_registry();
        let mut root = UiLayoutNode::new("AnchorPanel");
        root.name = "RootCanvas".into();
        let mut doc = LayoutDocument::new("PaletteTarget", root);
        let root_id = doc.root;
        let mut child_box = UiLayoutNode::new("VBox");
        child_box.name = "HeaderBar".into();
        let vbox_id = doc
            .add_node(
                root_id,
                0,
                child_box,
                doc.default_slot(root_id, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        views.set_document(Some(Arc::new(doc)), 1);

        let palette_view = AuthorView::new(Kind::Palette, views.state.clone());
        let mut scene = eui::UiScene::new(palette_view);
        let size = Vec2::new(260., 500.);
        scene.update(size, Default::default());

        let indicator = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .palette_controls
                .as_ref()
                .unwrap()
                .target_indicator_text()
        };
        assert_eq!(indicator(&scene), ("添加到: RootCanvas (AnchorPanel)".into(), true));

        // 切换选中容器后提示条自动更新，且无需布局重排
        views.set_selection(Some(vbox_id));
        views.invalidate_changed_views(&mut scene);
        assert_eq!(indicator(&scene), ("添加到: HeaderBar (VBox)".into(), true));
        let frame = scene.update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(frame.mesh_changed);

        // 悬停第一张卡片触发绘制更新与手型光标，但 0 次布局
        let card_pos = Vec2::new(30., 114.);
        let hover_frame = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: card_pos,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert_eq!(hover_frame.timings.layout_passes, 0);
        assert!(hover_frame.mesh_changed);
        assert_eq!(hover_frame.cursor_icon, Some(eui::CursorIcon::Pointer));

        // 按下卡片触发 pressed 状态重绘，依然 0 次布局
        let press_frame = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: card_pos,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(press_frame.timings.layout_passes, 0);
        assert!(press_frame.mesh_changed);
    }
}
