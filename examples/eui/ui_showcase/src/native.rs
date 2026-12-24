use eui::WidgetExt;
use eui::widgets::ScrollView;
use eui::{
    Button, ColorPicker, ContextMenu, ContextMenuStylePatch, DeclarativeError, Divider,
    DividerOrientation, HBox, Image, ImageStyle, Inspector, InspectorCategory, InspectorProperty,
    InspectorValue, Label, LabelStyle, MenuItem, MenuItemKind, Modal, ModalStyle, Panel,
    Popconfirm, Popover, PopoverStyle, ProgressBar, Renderer, Select, SelectOption, StrokeStyle,
    Text, TextStyle, VBox, Widget, WidgetFactoryRegistry, WidgetId, WidgetInvalidation, WidgetRef,
    Window, WrapBox,
};
use eui_components::{
    ActivityBadge, ActivityBar, ActivityGroup, ActivityIcon, ActivityItem, EditorWorkspaceShell,
    EditorWorkspaceShellStyle, LogEntry, LogKind, LogView, SideBarHost, StatOverlay,
    WorkspaceChrome, WorkspacePane, register_declarative_factories,
};
use math::{Color32, CornerRadii, Rect, Vec2};

const TEXT: Color32 = Color32::from_rgb(231, 237, 245);
const MUTED: Color32 = Color32::from_rgb(147, 160, 178);
const ACCENT: Color32 = Color32::from_rgb(63, 178, 255);
const SURFACE: Color32 = Color32::from_rgb(26, 31, 39);
const BORDER: Color32 = Color32::from_rgb(58, 69, 83);

pub fn register_factories(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    register_declarative_factories(registry)?;
    registry.register("GeneralNative", |_, _| factory(build_general_native()))?;
    registry.register(
        "NavigationNative",
        |_, _| factory(build_navigation_native()),
    )?;
    registry.register("DataEntryNative", |_, _| factory(build_data_entry_native()))?;
    registry.register("DataDisplayNative", |_, _| {
        factory(build_data_display_native())
    })?;
    registry.register("LayoutNative", |_, _| factory(build_layout_native()))?;
    registry.register("FeedbackOverlayStage", |_, _| {
        factory(Box::new(FeedbackOverlayStage::new()))
    })?;
    registry.register("DynamicWrapPreview", |_, _| {
        factory(Box::new(build_dynamic_wrap_preview()))
    })?;
    registry.register("FloatingWindowStage", |_, _| {
        factory(Box::new(FloatingWindowStage::new()))
    })?;
    registry.register("LogViewPreview", |_, _| factory(build_log_view()))?;
    registry.register("LiveStatOverlay", |_, _| {
        factory(Box::new(StatOverlay::new()))
    })?;
    registry.register("WorkspaceShellPreview", |_, _| {
        factory(build_workspace_shell())
    })?;
    Ok(())
}

fn factory(widget: WidgetRef) -> Result<WidgetRef, DeclarativeError> {
    Ok(widget)
}

fn build_general_native() -> WidgetRef {
    let mut root = row();

    let mut text_card = card("Text · Rust API");
    text_card.push(Text::new(
        "Heading / body / caption / code",
        TextStyle {
            color: TEXT,
            font_size: 14.0,
            ..TextStyle::default()
        },
    ));
    text_card.push(caption("Text 使用通用文本管线。"));
    root.push(text_card);

    let mut image_card = card("Image · empty state");
    let mut image = Image::new(None);
    *image.style_mut() = ImageStyle {
        background: Some(Color32::from_rgb(17, 22, 29)),
        desired_size: Some(Vec2::new(180.0, 72.0)),
        min_size: Some(Vec2::new(180.0, 72.0)),
        ..ImageStyle::default()
    };
    image_card.push(image);
    image_card.push(caption("未绑定资源时保持显式空态。"));
    root.push(image_card);

    let mut divider_card = card("Divider");
    divider_card.push(Label::new("上方内容"));
    divider_card.push(Divider::new(DividerOrientation::Horizontal));
    divider_card.push(Label::new("下方内容"));
    root.push(divider_card);
    Box::new(root)
}

fn build_navigation_native() -> WidgetRef {
    Box::new(NavigationContextPreview::new())
}

/// An explicit trigger keeps the real BlockAll menu inactive until a user opens it.
/// The popup is a retained child, but does not contribute to the preview's flow size.
pub(crate) struct NavigationContextPreview {
    id: WidgetId,
    content: HBox,
    trigger: WidgetId,
    menu: ContextMenu,
    grid_item: eui::MenuItemId,
    sort_name: eui::MenuItemId,
    sort_recent: eui::MenuItemId,
    bounds: Rect,
    viewport: Option<Rect>,
    dirty: bool,
}

impl NavigationContextPreview {
    fn new() -> Self {
        let mut content = row();
        let mut menu_card = card("ContextMenu · 分组 / 状态 / 级联");
        let trigger = Button::new("打开上下文菜单");
        let trigger_id = trigger.id();
        menu_card.push(trigger);
        menu_card.push(caption("选择条目／外部点击／Escape 关闭"));
        content.push(menu_card);
        let mut note = card("Navigation coverage");
        note.push(caption("Menu / Dropdown / TabView / SegmentedControl"));
        note.push(caption("在本页上方使用声明式 XML 构建。"));
        note.push(caption("ContextMenu 的 Rust / XML 均可配置级联。"));
        content.push(note);
        let mut menu = ContextMenu::themed();
        menu.set_style_patch(ContextMenuStylePatch {
            min_width: eui::StyleOverride::Override(220.0),
            font_size: eui::StyleOverride::Override(13.0),
            ..Default::default()
        })
        .expect("valid menu demo style");
        menu.add_item(MenuItem::group_heading("编辑操作"));
        menu.add_item(MenuItem::new("新建组件示例").with_key("create"));
        menu.add_item(
            MenuItem::new("复制 Rust API")
                .with_key("copy")
                .with_shortcut("⌘C"),
        );
        menu.add_item(MenuItem::separator());
        let grid = MenuItem::checkbox("显示网格", true).with_key("grid");
        let grid_item = grid.id;
        menu.add_item(grid);
        let by_name = MenuItem::radio("按名称排序", "sort", true).with_key("sort-name");
        let sort_name = by_name.id;
        menu.add_item(by_name);
        let by_recent = MenuItem::radio("按最近使用排序", "sort", false).with_key("sort-recent");
        let sort_recent = by_recent.id;
        menu.add_item(by_recent);
        menu.add_item(
            MenuItem::new("更多操作").with_key("more").with_children([
                MenuItem::new("在此处查看详情").with_key("details"),
                MenuItem::new("删除示例")
                    .with_key("delete")
                    .with_danger(true),
            ]),
        );
        let mut disabled = MenuItem::new("未实现的平台操作");
        disabled.enabled = false;
        menu.add_item(disabled);
        menu.set_visible(false);
        Self {
            id: Panel::new().id(),
            content,
            trigger: trigger_id,
            menu,
            grid_item,
            sort_name,
            sort_recent,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: None,
            dirty: true,
        }
    }

    pub(crate) fn handles_actions(&self, actions: &[eui::UiAction]) -> bool {
        actions.iter().any(|action| {
            (action.source == self.trigger && action.kind == eui::UiActionKind::Activated)
                || (action.source == self.menu.id()
                    && matches!(
                        action.kind,
                        eui::UiActionKind::SelectionChanged | eui::UiActionKind::Dismissed
                    ))
        })
    }

    pub(crate) fn handle_actions(&mut self, actions: &[eui::UiAction]) -> bool {
        for action in actions {
            if action.source == self.trigger && action.kind == eui::UiActionKind::Activated {
                if let Some(trigger) = self.trigger_bounds() {
                    self.menu.open_at(
                        Vec2::new(trigger.min.x, trigger.max.y + 4.),
                        self.viewport.unwrap_or(self.bounds),
                    );
                }
                self.dirty = true;
            } else if action.source == self.menu.id()
                && action.kind == eui::UiActionKind::SelectionChanged
            {
                // 演示设置由Host确认后回投；菜单本身不假定业务写入成功。
                if let eui::UiActionValue::Selection {
                    key: Some(eui::UiSelectionKey::StableId(id)),
                    ..
                } = &action.value
                {
                    if *id == self.grid_item {
                        let _ = self.menu.update_item(*id, |item| {
                            if let MenuItemKind::Checkbox { checked } = &mut item.kind {
                                *checked = !*checked;
                            }
                        });
                    } else if *id == self.sort_name || *id == self.sort_recent {
                        let mut items = self.menu.items().to_vec();
                        for item in &mut items {
                            if let MenuItemKind::Radio { group, checked } = &mut item.kind {
                                if group.as_str() == "sort" {
                                    *checked = item.id == *id;
                                }
                            }
                        }
                        let _ = self.menu.set_items(items);
                    }
                }
                // The menu reports the real choice; this preview Host owns
                // the selection-close lifecycle, in the same action order.
                self.menu.set_visible(false);
                self.dirty = true;
            }
        }
        self.handles_actions(actions)
    }

    fn trigger_bounds(&self) -> Option<Rect> {
        fn find(widget: &dyn Widget, id: WidgetId) -> Option<Rect> {
            if widget.id() == id {
                return Some(widget.bounds());
            }
            let mut result = None;
            widget.visit_children(&mut |child| {
                if result.is_none() {
                    result = find(child, id);
                }
            });
            result
        }
        find(&self.content, self.trigger)
    }

    fn place_menu(&mut self) {
        if self.menu.is_visible() {
            self.menu
                .fit_to_viewport(self.viewport.unwrap_or(self.bounds));
        }
    }

    #[cfg(test)]
    pub(crate) fn trigger_id(&self) -> WidgetId {
        self.trigger
    }
    #[cfg(test)]
    pub(crate) fn menu_id(&self) -> WidgetId {
        self.menu.id()
    }
    #[cfg(test)]
    pub(crate) fn menu_visible(&self) -> bool {
        self.menu.is_visible()
    }
    #[cfg(test)]
    pub(crate) fn menu_item_bounds(&self, index: usize) -> Option<Rect> {
        self.menu.item_bounds(index)
    }
    #[cfg(test)]
    pub(crate) fn menu_bounds(&self) -> Rect {
        self.menu.bounds()
    }
}

impl Widget for NavigationContextPreview {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.content.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.content.layout(origin, max_size);
        self.bounds = self.content.bounds();
        self.place_menu();
        self.dirty = true;
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.content);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.content.invalidation() == WidgetInvalidation::Layout {
            WidgetInvalidation::Layout
        } else if self.dirty || self.content.is_dirty() || self.menu.is_dirty() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.content.mark_clean();
        self.menu.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.content);
        visitor(&self.menu);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.content);
        visitor(&mut self.menu);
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
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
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
}

impl eui::WidgetSurface for NavigationContextPreview {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

impl eui::OverlayWidget for NavigationContextPreview {
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = Some(viewport);
        self.place_menu();
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }
}

impl eui::BoundedSemanticsWidget for NavigationContextPreview {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics::with_role(eui::SemanticsRole::Group).with_label("ContextMenu 示例")
    }
}

fn build_data_entry_native() -> WidgetRef {
    let mut root = row();

    let mut select_card = card("Select");
    let mut select = Select::from_options(vec![
        SelectOption::new("desktop", "Desktop"),
        SelectOption::new("web", "Web"),
        SelectOption::new("all", "All targets"),
        SelectOption::new("soon", "Coming soon").with_disabled(true),
    ]);
    select.set_value(Some("desktop"));
    select.set_allow_clear(true);
    select.set_show_search(true);
    select_card.push(select);
    select_card.push(caption("稳定 value / 搜索 / 清除 / 禁用项"));
    root.push(select_card);

    let mut color_card = card("ColorPicker");
    let mut picker = ColorPicker::new();
    picker.set_color(ACCENT);
    picker.set_allow_clear(true);
    picker.set_presets(vec![
        ACCENT,
        Color32::from_rgb(88, 216, 139),
        Color32::from_rgb(242, 184, 75),
        Color32::from_rgb(235, 93, 100),
    ]);
    color_card.push(picker);
    color_card.push(caption("Palette / Hue / Alpha / format / presets"));
    root.push(color_card);
    Box::new(root)
}

fn build_data_display_native() -> WidgetRef {
    let mut root = row();

    let mut inspector = Inspector::new("Component Details");
    inspector.set_subtitle("组合 Widget · 可搜索 / 收藏 / 重置");
    inspector.set_categories(vec![
        InspectorCategory::new("identity", "标识")
            .with_property(
                InspectorProperty::new(
                    "component.name",
                    "名称",
                    InspectorValue::Text("PrimaryButton".into()),
                )
                .with_description("设计器和自动化使用的友好名称")
                .with_default(InspectorValue::Text("Button".into()))
                .with_favorite(true),
            )
            .with_property(
                InspectorProperty::new("component.enabled", "启用", InspectorValue::Boolean(true))
                    .with_default(InspectorValue::Boolean(true)),
            ),
        InspectorCategory::new("layout", "布局")
            .with_property(
                InspectorProperty::new(
                    "layout.position",
                    "位置",
                    InspectorValue::Vector2([24.0, 48.0]),
                )
                .with_default(InspectorValue::Vector2([0.0, 0.0])),
            )
            .with_property(
                InspectorProperty::new(
                    "layout.mode",
                    "模式",
                    InspectorValue::Choice {
                        selected: 0,
                        options: vec!["自动".into(), "固定".into(), "填充".into()],
                    },
                )
                .with_advanced(true),
            ),
    ]);
    inspector.style_mut().min_size = Vec2::new(390.0, 420.0);
    root.push(inspector);

    let mut note = card("Data display coverage");
    note.push(caption("Badge / ListView / TreeView"));
    note.push(caption("Inspector / DetailsPanel / Collapse"));
    note.push(caption("以上控件由本页声明式示例覆盖。"));
    root.push(note);
    Box::new(root)
}

fn build_layout_native() -> WidgetRef {
    let mut root = row();

    let mut scroll_content = VBox::new();
    scroll_content.set_spacing(4.0);
    for row_index in 1..=8 {
        scroll_content.push(caption(format!("ScrollView row {row_index:02}")));
    }
    let mut scroll = ScrollView::with_content(Box::new(scroll_content));
    scroll.set_padding(Vec2::splat(8.0));
    scroll.set_allow_vertical_scroll(true);
    let mut scroll_card = card("ScrollView");
    scroll_card.push(scroll);
    root.push(scroll_card);

    let mut note = card("Container interaction");
    note.push(caption("下方测试台可动态增删 WrapBox 子项并调整间距。"));
    note.push(caption(
        "Floating Window 独立进入场景浮层，不占用线性布局。",
    ));
    root.push(note);
    Box::new(root)
}

fn build_dynamic_wrap_preview() -> WrapBox {
    let mut wrap = WrapBox::new();
    wrap.set_padding(Vec2::splat(8.0));
    wrap.set_spacing(Vec2::new(8.0, 8.0));
    for index in 1..=6 {
        wrap.push(dynamic_chip(index));
    }
    wrap
}

pub(crate) fn dynamic_chip(index: usize) -> Label {
    Label::with_style(
        format!("Item {index:02}"),
        LabelStyle {
            text_color: TEXT,
            background: Some(if index.is_multiple_of(3) {
                Color32::from_rgb(31, 67, 83)
            } else {
                Color32::from_rgb(35, 43, 53)
            }),
            border_color: Some(if index.is_multiple_of(3) {
                ACCENT
            } else {
                BORDER
            }),
            padding: Vec2::new(12.0, 8.0),
            font_size: 11.0,
            min_size: Some(Vec2::new(70.0 + (index % 4) as f32 * 26.0, 32.0)),
            ..LabelStyle::default()
        },
    )
}

pub(crate) struct FeedbackOverlayStage {
    id: WidgetId,
    bounds: Rect,
    popover: Popover,
    popconfirm: Popconfirm,
    modal: Modal,
    dirty: bool,
}

impl FeedbackOverlayStage {
    fn new() -> Self {
        let id = Panel::new().id();
        let popover = Popover::with_style(
            "Popover 是临时信息层；点击舞台外部关闭。",
            PopoverStyle {
                size: Vec2::new(250.0, 116.0),
                background_color: Color32::from_rgb(34, 42, 52),
                text_color: TEXT,
                border_color: Some(BORDER),
                ..PopoverStyle::default()
            },
        );
        let mut popconfirm = Popconfirm::new("确认清除当前视觉验收记录？");
        popconfirm.set_button_labels("确认", "取消");
        let modal_content = Box::new(Label::with_style(
            "Modal 内容区\n点击遮罩关闭，背景控件不会收到这次点击。",
            LabelStyle {
                text_color: TEXT,
                background: Some(Color32::from_rgb(28, 35, 44)),
                border_color: Some(BORDER),
                padding: Vec2::new(24.0, 20.0),
                min_size: Some(Vec2::new(420.0, 110.0)),
                ..LabelStyle::default()
            },
        ));
        let mut modal = Modal::with_style(
            modal_content,
            ModalStyle {
                content_padding: Vec2::splat(18.0),
                ..ModalStyle::default()
            },
        );
        modal.set_visible(false);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            popover,
            popconfirm,
            modal,
            dirty: true,
        }
    }

    pub(crate) fn show_popover(&mut self) {
        self.popconfirm.set_visible(false);
        self.modal.set_visible(false);
        self.popover.set_visible(true);
    }

    pub(crate) fn show_popconfirm(&mut self) {
        self.popover.set_visible(false);
        self.modal.set_visible(false);
        self.popconfirm.set_visible(true);
    }

    pub(crate) fn show_modal(&mut self) {
        self.popover.set_visible(false);
        self.popconfirm.set_visible(false);
        self.modal.set_visible(true);
    }

    #[cfg(test)]
    pub(crate) fn popover_visible(&self) -> bool {
        self.popover.is_visible()
    }
}

impl Widget for FeedbackOverlayStage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(760.0, 166.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(max_size.x, max_size.y.min(166.0));
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.popover
            .layout(origin + Vec2::new(18.0, 12.0), Vec2::new(250.0, 116.0));
        self.popconfirm
            .layout(origin + Vec2::new(292.0, 8.0), Vec2::new(300.0, 140.0));
        self.modal.layout(origin, size);
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(8.0),
            Some(Color32::from_rgb(17, 22, 29)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(16.0, 142.0),
            "OVERLAY STAGE · 浮层关闭时保持空白，打开后由 Scene 统一置顶",
            MUTED,
            10.0,
            Some((self.bounds.width() - 32.0).max(0.0)),
        );
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else if self.popover.is_dirty() || self.popconfirm.is_dirty() || self.modal.is_dirty() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.popover.mark_clean();
        self.popconfirm.mark_clean();
        self.modal.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.popover);
        visitor(&self.popconfirm);
        visitor(&self.modal);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.popover);
        visitor(&mut self.popconfirm);
        visitor(&mut self.modal);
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
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for FeedbackOverlayStage {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

pub(crate) struct FloatingWindowStage {
    id: WidgetId,
    bounds: Rect,
    window: Window,
    dirty: bool,
}

impl FloatingWindowStage {
    fn new() -> Self {
        let id = Panel::new().id();
        let mut window = Window::new("Floating Window · Layer 20");
        window.set_position(Vec2::new(170.0, 34.0));
        window.set_size(Vec2::new(440.0, 220.0));
        window.set_min_size(Vec2::new(320.0, 170.0));
        window.set_constrain_to_parent(true);
        window.set_resizable(true);
        window.set_open(false);
        {
            let style = window.style_mut();
            style.background = Color32::from_rgb(24, 30, 38);
            style.title_bar_color = Color32::from_rgb(34, 43, 54);
            style.border_color = Color32::from_rgb(73, 91, 110);
            style.title_text_color = TEXT;
            style.title_font_size = 14.0;
            style.corner_radii = CornerRadii::same(10.0);
            style.title_bar_corner_radii = CornerRadii::new(10.0, 10.0, 0.0, 0.0);
        }
        window.content_mut().style_mut().background = Some(Color32::from_rgb(24, 30, 38));
        window.content_mut().style_mut().border_color = None;
        window.content_mut().push(caption(
            "可拖动、缩放、折叠和关闭；始终位于页面普通控件之上。",
        ));
        let mut progress = ProgressBar::new(0.0, 100.0);
        progress.set_value(72.0);
        progress.style_mut().preferred_size = Vec2::new(360.0, 20.0);
        progress.style_mut().fill_color = ACCENT;
        window.content_mut().push(progress);
        window
            .content_mut()
            .push(chip("Window content · isolated stacking context"));
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            window,
            dirty: true,
        }
    }

    pub(crate) fn open_window(&mut self) {
        self.window.set_open(true);
        self.window.set_collapsed(false);
    }

    #[cfg(test)]
    pub(crate) fn window_is_open(&self) -> bool {
        self.window.is_open()
    }
}

impl Widget for FloatingWindowStage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(820.0, 290.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(max_size.x, max_size.y.min(290.0));
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.window.layout(origin, size);
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(8.0),
            Some(Color32::from_rgb(17, 22, 29)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        for step in 1..6 {
            let y = self.bounds.min.y + step as f32 * 44.0;
            renderer.draw_polyline(
                &[
                    Vec2::new(self.bounds.min.x + 12.0, y),
                    Vec2::new(self.bounds.max.x - 12.0, y),
                ],
                StrokeStyle::new(Color32::from_rgba_unmultiplied(58, 69, 83, 90), 1.0),
                false,
            );
        }
        renderer.draw_text(
            self.bounds.min + Vec2::new(16.0, 14.0),
            "WINDOW STAGE · 打开后可拖动窗口覆盖这段底层文字，文字不应穿透窗口",
            MUTED,
            10.0,
            Some((self.bounds.width() - 32.0).max(0.0)),
        );
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.window.invalidation()
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.window.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.window);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.window);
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
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for FloatingWindowStage {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

fn build_log_view() -> WidgetRef {
    let mut log = LogView::new();
    log.set_follow_tail(false);
    log.set_rows([
        LogEntry::new(1, LogKind::Command, "cargo test -p ui_showcase"),
        LogEntry::new(2, LogKind::Success, "declarative document built"),
        LogEntry::new(3, LogKind::Pending, "desktop visual review waiting"),
        LogEntry::new(4, LogKind::Info, "Web acceptance is tracked separately"),
        LogEntry::new(5, LogKind::Error, "example error row for palette review"),
        LogEntry::new(
            6,
            LogKind::Info,
            "virtual range reads the active renderer clip",
        ),
        LogEntry::new(7, LogKind::Success, "incremental append keeps cached rows"),
        LogEntry::new(
            8,
            LogKind::Pending,
            "follow-tail pauses after manual scrolling",
        ),
        LogEntry::new(
            9,
            LogKind::Info,
            "Command+A and Command+C are routed by EUI",
        ),
        LogEntry::new(10, LogKind::Success, "50,000 row benchmark available"),
    ]);
    Box::new(log)
}

fn build_workspace_shell() -> WidgetRef {
    let pane = |title: &str, content: &str| {
        WorkspacePane::new(
            title,
            Box::new(Label::with_style(
                content,
                LabelStyle {
                    text_color: MUTED,
                    padding: Vec2::new(12.0, 10.0),
                    font_size: 11.0,
                    ..LabelStyle::default()
                },
            )),
        )
    };
    let mut sidebar = SideBarHost::new();
    for (key, title, content) in [
        (
            "explorer",
            "EXPLORER",
            "CELL\n  app\n  eui\n  examples\n  docs",
        ),
        ("search", "SEARCH", "Search files\nNo query entered"),
        ("source", "SOURCE CONTROL", "Changes\nWorking tree clean"),
        ("debug", "RUN AND DEBUG", "Create a launch configuration"),
    ] {
        sidebar.add_page(
            key,
            title,
            Box::new(Label::with_style(
                content,
                LabelStyle {
                    text_color: MUTED,
                    padding: Vec2::new(12.0, 10.0),
                    font_size: 11.0,
                    ..LabelStyle::default()
                },
            )),
        );
    }
    sidebar.set_active_key("explorer");

    let mut activity = ActivityBar::new();
    for item in [
        ActivityItem::new("explorer", "Explorer", ActivityIcon::glyph("▱"))
            .with_keybinding("⇧⌘E")
            .with_order(0),
        ActivityItem::new("search", "Search", ActivityIcon::glyph("⌕"))
            .with_badge(ActivityBadge::Count(9))
            .with_keybinding("⇧⌘F")
            .with_order(1),
        ActivityItem::new("source", "Source Control", ActivityIcon::glyph("⑂")).with_order(2),
        ActivityItem::new("debug", "Run and Debug", ActivityIcon::glyph("▷")).with_order(3),
        ActivityItem::new("account", "Accounts", ActivityIcon::glyph("●"))
            .with_group(ActivityGroup::Global)
            .with_order(0),
        ActivityItem::new("settings", "Manage", ActivityIcon::glyph("⚙"))
            .with_group(ActivityGroup::Global)
            .with_order(1),
    ] {
        activity.add_item(item);
    }
    activity.set_active_key(Some("explorer"));

    let style = EditorWorkspaceShellStyle {
        preferred_size: Vec2::new(920.0, 330.0),
        left_width: 220.0,
        right_width: 220.0,
        compact_left_width: 160.0,
        compact_right_width: 190.0,
        ..EditorWorkspaceShellStyle::default()
    };
    let mut shell = EditorWorkspaceShell::new(
        WorkspacePane::new("Explorer", Box::new(sidebar)),
        pane("Preview", "EditorWorkspaceShell 中央预览区"),
        pane("Inspector", "Theme: Dark\nScale: 100%\nPlatform: Desktop"),
    )
    .with_style(style)
    .with_chrome(WorkspaceChrome {
        menu_text: "File    View    Tools    Help".to_owned(),
        title: "Composite Workspace Preview".to_owned(),
        target: "Desktop".to_owned(),
        status_left: "eui_components".to_owned(),
        status_right: "review".to_owned(),
    });
    shell.set_activity_bar(Some(Box::new(activity)));
    Box::new(shell)
}

fn row() -> HBox {
    let mut row = HBox::new();
    row.set_spacing(14.0);
    row.set_padding(Vec2::ZERO);
    row
}

fn card(title: impl Into<String>) -> Panel {
    let mut card = Panel::new();
    card.set_padding(14.0);
    card.set_spacing(10.0);
    card.style_mut().background = Some(SURFACE);
    card.style_mut().border_color = Some(BORDER);
    card.style_mut().shadow = None;
    card.push(section(title));
    card
}

fn section(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: TEXT,
            padding: Vec2::ZERO,
            font_size: 14.0,
            ..LabelStyle::default()
        },
    )
}

fn caption(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: MUTED,
            padding: Vec2::new(0.0, 2.0),
            font_size: 11.0,
            ..LabelStyle::default()
        },
    )
}

fn chip(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: TEXT,
            background: Some(Color32::from_rgb(35, 43, 53)),
            border_color: Some(BORDER),
            padding: Vec2::new(10.0, 6.0),
            font_size: 11.0,
            ..LabelStyle::default()
        },
    )
}
