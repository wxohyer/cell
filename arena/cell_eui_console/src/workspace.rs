use eui::layout::panel::ScrollbarStyle;
use eui::{
    AutoCompleteStyle, Button, ButtonStyle, Inspector, LayoutSupport, ListItem, ListView,
    ListViewStyle, MeasureInput, Modal, ModalStyle, Renderer, StrokeStyle, TextInput,
    TextInputStyle, TreeView, Widget, WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSurface,
};
use eui_components::{
    CommandInput, EditorWorkspaceShell, LogView, StatOverlay, WorkspaceChrome, WorkspacePane,
};
use math::{CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::theme::SrgbColor as Color32;

#[derive(Clone, Copy)]
pub struct WorkspaceIds {
    pub namespace_tree: WidgetId,
    pub output_view: WidgetId,
    pub filter: WidgetId,
    pub command: WidgetId,
    pub execute: WidgetId,
    pub popup: WidgetId,
    pub popup_command: WidgetId,
    pub popup_execute: WidgetId,
    pub clear: WidgetId,
    pub inspector: WidgetId,
    pub stat_overlay: WidgetId,
}

pub fn build_workspace(
    mut namespace_tree: TreeView,
    mut inspector: Inspector,
) -> (EditorWorkspaceShell, WorkspaceIds) {
    apply_editor_tree_style(&mut namespace_tree);
    apply_editor_inspector_style(&mut inspector);

    let mut session_style = compact_list_style();
    session_style.min_width = 204.0;
    session_style.row_height = 30.0;
    let mut session_list = ListView::with_style(session_style);
    let active = session_list.add_item(
        ListItem::new("cell_eui_console · local")
            .with_key("local")
            .with_secondary("已连接 · active"),
    );
    session_list.set_selected(Some(active));

    let mut namespace_filter = TextInput::with_style(input_style(Vec2::new(204.0, 26.0)));
    namespace_filter.set_placeholder("搜索变量");
    let namespace_tree_id = namespace_tree.id();
    let left = ConsoleLeftPane::new(session_list, namespace_tree, namespace_filter);

    let mut output = LogView::new();
    let output_view = output.id();
    {
        let style = output.scroll_style_mut();
        style.background = Some(Color32::from_rgb(20, 20, 20));
        style.border_color = Some(Color32::from_rgb(52, 52, 52));
        style.border_width = 1.0;
        style.corner_radii = CornerRadii::same(0.0);
        style.shadow = None;
        style.scrollbar.thickness = 9.0;
        style.scrollbar.padding = 2.0;
        style.scrollbar.track_color = Color32::from_rgba_unmultiplied(40, 40, 40, 150);
        style.scrollbar.thumb_color =
            Color32::from_rgba_unmultiplied(112, 112, 112, ScrollbarStyle::IDLE_ALPHA);
        style.scrollbar.thumb_hover_color =
            Color32::from_rgba_unmultiplied(142, 142, 142, ScrollbarStyle::HOVER_ALPHA);
        style.scrollbar.thumb_pressed_color =
            Color32::from_rgba_unmultiplied(22, 139, 210, ScrollbarStyle::PRESSED_ALPHA);
        style.scrollbar.track_corner_radii = CornerRadii::same(2.0);
        style.scrollbar.thumb_corner_radii = CornerRadii::same(2.0);
    }

    let mut command = CommandInput::with_style(command_input_style(Vec2::new(680.0, 28.0)));
    command.set_placeholder("输入命令或变量名称");
    let command_id = command.id();
    let execute = Button::new("执行").with_style(primary_button_style());
    let execute_id = execute.id();
    let center = ConsoleCenterPane::new(output, command, execute);

    let mut filter = TextInput::with_style(input_style(Vec2::new(238.0, 22.0)));
    filter.set_placeholder("过滤输出日志");
    let filter_id = filter.id();
    let clear = Button::new("清空").with_style(secondary_button_style());
    let clear_id = clear.id();

    let popup = ConsoleCommandPopup::new();
    let popup_command = popup.command.id();
    let popup_execute = popup.execute.id();
    let mut popup = Modal::with_style(
        Box::new(popup),
        ModalStyle {
            overlay_color: Color32::from_rgba_unmultiplied(0, 0, 0, 176),
            content_padding: Vec2::new(48.0, 48.0),
            dismiss_on_background: true,
            dismiss_on_escape: true,
        },
    );
    popup.set_visible(false);
    let popup_id = popup.id();

    let stat_overlay = StatOverlay::new();
    let stat_overlay_id = stat_overlay.id();
    let inspector_id = inspector.id();

    let mut shell = EditorWorkspaceShell::new(
        WorkspacePane::new("Console Variables", Box::new(left)).with_tab_width(136.0),
        WorkspacePane::new("Output Log", Box::new(center)).with_tab_width(94.0),
        WorkspacePane::new("Details", Box::new(inspector)).with_tab_width(66.0),
    )
    .with_chrome(WorkspaceChrome {
        title: "Cell EUI Console".to_owned(),
        target: "●  cell_eui_console · local".to_owned(),
        status_left: "●  local 已连接     最大输出 2048     过滤：全部".to_owned(),
        status_right: "macOS · ` 聚焦控制台".to_owned(),
        ..WorkspaceChrome::default()
    });
    shell.set_header_action(Some(Box::new(clear)));
    shell.set_center_accessory(Some(Box::new(filter)));
    shell.set_overlay(Some(Box::new(stat_overlay)));
    shell.set_modal(Some(Box::new(popup)));
    (
        shell,
        WorkspaceIds {
            namespace_tree: namespace_tree_id,
            output_view,
            filter: filter_id,
            command: command_id,
            execute: execute_id,
            popup: popup_id,
            popup_command,
            popup_execute,
            clear: clear_id,
            inspector: inspector_id,
            stat_overlay: stat_overlay_id,
        },
    )
}

struct ConsoleLeftPane {
    id: WidgetId,
    bounds: Rect,
    session_list: ListView,
    namespace_tree: TreeView,
    namespace_filter: TextInput,
    dirty: bool,
}

impl ConsoleLeftPane {
    fn new(session_list: ListView, namespace_tree: TreeView, namespace_filter: TextInput) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            session_list,
            namespace_tree,
            namespace_filter,
            dirty: true,
        }
    }
}

impl Widget for ConsoleLeftPane {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(232.0, 760.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.session_list.layout(
            origin + Vec2::new(8.0, 22.0),
            Vec2::new(max_size.x - 16.0, 34.0),
        );
        self.namespace_filter.layout(
            origin + Vec2::new(8.0, 84.0),
            Vec2::new(max_size.x - 16.0, 26.0),
        );
        self.namespace_tree.layout(
            origin + Vec2::new(8.0, 118.0),
            Vec2::new(max_size.x - 16.0, (max_size.y - 126.0).max(160.0)),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_text(
            self.bounds.min + Vec2::new(10.0, 6.0),
            "SESSION",
            Color32::from_rgb(126, 126, 126),
            9.0,
            None,
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(10.0, 68.0),
            "NAMESPACES",
            Color32::from_rgb(126, 126, 126),
            9.0,
            None,
        );
        renderer.render_widget(&self.session_list);
        renderer.render_widget(&self.namespace_filter);
        renderer.render_widget(&self.namespace_tree);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.session_list
                .invalidation()
                .max(self.namespace_filter.invalidation())
                .max(self.namespace_tree.invalidation())
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.session_list.mark_clean();
        self.namespace_tree.mark_clean();
        self.namespace_filter.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.session_list);
        visitor(&self.namespace_filter);
        visitor(&self.namespace_tree);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.session_list);
        visitor(&mut self.namespace_filter);
        visitor(&mut self.namespace_tree);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl WidgetSurface for ConsoleLeftPane {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

struct ConsoleCenterPane {
    id: WidgetId,
    bounds: Rect,
    output: LogView,
    command: CommandInput,
    execute: Button,
    dirty: bool,
}

impl ConsoleCenterPane {
    fn new(output: LogView, command: CommandInput, execute: Button) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            output,
            command,
            execute,
            dirty: true,
        }
    }
}

impl Widget for ConsoleCenterPane {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(888.0, 760.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        let output_bottom = origin.y + max_size.y - 48.0;
        self.output.layout(
            origin,
            Vec2::new(max_size.x, (output_bottom - origin.y).max(160.0)),
        );
        self.command.layout(
            Vec2::new(origin.x + 8.0, origin.y + max_size.y - 38.0),
            Vec2::new((max_size.x - 98.0).max(220.0), 28.0),
        );
        self.execute.layout(
            Vec2::new(origin.x + max_size.x - 82.0, origin.y + max_size.y - 38.0),
            Vec2::new(74.0, 28.0),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x, self.bounds.max.y - 48.0),
                self.bounds.max,
            ),
            Some(Color32::from_rgb(27, 27, 27)),
            Some(StrokeStyle::new(Color32::from_rgb(52, 52, 52), 1.0)),
        );
        renderer.render_widget(&self.output);
        renderer.render_widget(&self.command);
        renderer.render_widget(&self.execute);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.output
                .invalidation()
                .max(self.command.invalidation())
                .max(self.execute.invalidation())
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.output.mark_clean();
        self.command.mark_clean();
        self.execute.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.output);
        visitor(&self.command);
        visitor(&self.execute);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.output);
        visitor(&mut self.command);
        visitor(&mut self.execute);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl WidgetSurface for ConsoleCenterPane {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

struct ConsoleCommandPopup {
    id: WidgetId,
    bounds: Rect,
    command: CommandInput,
    execute: Button,
    dirty: bool,
}

impl ConsoleCommandPopup {
    fn new() -> Self {
        let mut command = CommandInput::with_style(command_input_style(Vec2::new(680.0, 32.0)));
        command.set_placeholder("输入 Console 命令…");
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            command,
            execute: Button::new("执行").with_style(primary_button_style()),
            dirty: true,
        }
    }
}

impl Widget for ConsoleCommandPopup {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(860.0, 96.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        let inner_left = origin.x + 14.0;
        let inner_right = origin.x + max_size.x - 14.0;
        self.command.layout(
            Vec2::new(inner_left, origin.y + 44.0),
            Vec2::new((inner_right - inner_left - 88.0).max(220.0), 32.0),
        );
        self.execute.layout(
            Vec2::new(inner_right - 78.0, origin.y + 46.0),
            Vec2::new(78.0, 28.0),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(2.0),
            Some(Color32::from_rgb(32, 32, 32)),
            Some(StrokeStyle::new(Color32::from_rgb(70, 70, 70), 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(self.bounds.max.x, self.bounds.min.y + 2.0),
            ),
            Some(Color32::from_rgb(22, 139, 210)),
            None,
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(14.0, 14.0),
            "Console Command",
            Color32::from_rgb(210, 210, 210),
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 134.0, self.bounds.min.y + 14.0),
            "~ / Esc 关闭",
            Color32::from_rgb(125, 125, 125),
            9.5,
            None,
        );
        renderer.render_widget(&self.command);
        renderer.render_widget(&self.execute);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.command.invalidation().max(self.execute.invalidation())
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.command.mark_clean();
        self.execute.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.command);
        visitor(&self.execute);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.command);
        visitor(&mut self.execute);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl WidgetSurface for ConsoleCommandPopup {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

fn input_style(min_size: Vec2) -> TextInputStyle {
    TextInputStyle {
        min_size,
        font_size: 10.5,
        padding: Vec2::new(7.0, 4.0),
        background: Color32::from_rgb(17, 17, 17),
        background_hover: Color32::from_rgb(22, 22, 22),
        background_focus: Color32::from_rgb(17, 17, 17),
        border_color: Color32::from_rgb(59, 59, 59),
        border_focus: Color32::from_rgb(22, 139, 210),
        corner_radii: CornerRadii::same(2.0),
        text_color: Color32::from_rgb(210, 210, 210),
        placeholder_color: Color32::from_rgb(112, 112, 112),
        caret_color: Color32::from_rgb(22, 139, 210),
        ..TextInputStyle::default()
    }
}

fn command_input_style(min_size: Vec2) -> AutoCompleteStyle {
    AutoCompleteStyle {
        input: input_style(min_size),
        popup_gap: 3.0,
        option_height: 26.0,
        max_visible_options: 6,
        popup_background: Color32::from_rgb(24, 24, 24),
        popup_border: Color32::from_rgb(59, 59, 59),
        hover_background: Color32::from_rgba_unmultiplied(22, 139, 210, 48),
        text_color: Color32::from_rgb(210, 210, 210),
        secondary_color: Color32::from_rgb(125, 125, 125),
        ..AutoCompleteStyle::default()
    }
}

fn compact_list_style() -> ListViewStyle {
    ListViewStyle {
        background: Some(Color32::from_rgb(27, 27, 27)),
        border_color: None,
        border_width: 0.0,
        padding: Vec2::new(1.0, 1.0),
        row_height: 24.0,
        row_spacing: 0.0,
        font_size: 10.5,
        secondary_font_size: 9.0,
        text_color: Color32::from_rgb(210, 210, 210),
        secondary_text_color: Color32::from_rgb(125, 125, 125),
        hover_color: Color32::from_rgb(40, 40, 40),
        selected_color: Color32::from_rgb(48, 48, 48),
        selection_indicator_color: Color32::from_rgb(22, 139, 210),
        ..ListViewStyle::default()
    }
}

fn primary_button_style() -> ButtonStyle {
    let mut style = ButtonStyle {
        min_size: Vec2::new(74.0, 28.0),
        padding: Vec2::new(8.0, 4.0),
        font_size: 10.5,
        corner_radii: CornerRadii::same(2.0),
        ..ButtonStyle::default()
    };
    style.normal.background = Color32::from_rgb(36, 72, 94);
    style.normal.border_color = Some(Color32::from_rgb(22, 139, 210));
    style.normal.text_color = Color32::from_rgb(220, 235, 244);
    style.hover.background = Color32::from_rgb(43, 87, 113);
    style
}

fn secondary_button_style() -> ButtonStyle {
    let mut style = ButtonStyle {
        min_size: Vec2::new(78.0, 24.0),
        padding: Vec2::new(8.0, 3.0),
        font_size: 10.0,
        corner_radii: CornerRadii::same(2.0),
        ..ButtonStyle::default()
    };
    style.normal.background = Color32::from_rgb(43, 43, 43);
    style.normal.border_color = Some(Color32::from_rgb(69, 69, 69));
    style.normal.text_color = Color32::from_rgb(190, 190, 190);
    style.hover.background = Color32::from_rgb(52, 52, 52);
    style
}

fn apply_editor_tree_style(tree: &mut TreeView) {
    let style = tree.style_mut();
    style.background = Some(Color32::from_rgb(27, 27, 27));
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::same(0.0);
    style.padding = Vec2::new(2.0, 2.0);
    style.row_height = 24.0;
    style.row_spacing = 0.0;
    style.font_size = 10.5;
    style.indent = 14.0;
    style.text_color = Color32::from_rgb(200, 200, 200);
    style.disabled_text_color = Color32::from_rgb(100, 100, 100);
    style.hover_color = Color32::from_rgb(40, 40, 40);
    style.selected_color = Color32::from_rgb(48, 48, 48);
    style.pressed_color = Color32::from_rgb(55, 55, 55);
    style.toggle_background = Color32::from_rgb(27, 27, 27);
    style.toggle_border = Color32::from_rgb(72, 72, 72);
    style.toggle_icon_color = Color32::from_rgb(166, 166, 166);
    style.indent_guide_color = Color32::from_rgb(55, 55, 55);
    style.row_corner_radius = 0.0;
    style.focus_ring_color = Color32::from_rgb(22, 139, 210);
}

fn apply_editor_inspector_style(inspector: &mut Inspector) {
    let style = inspector.style_mut();
    style.padding = Vec2::new(8.0, 6.0);
    style.header_height = 58.0;
    style.category_height = 26.0;
    style.row_height = 30.0;
    style.label_width = 98.0;
    style.background = Color32::from_rgb(27, 27, 27);
    style.header_background = Color32::from_rgb(32, 32, 32);
    style.category_background = Color32::from_rgb(40, 40, 40);
    style.row_background = Color32::from_rgb(27, 27, 27);
    style.empty_background = Color32::from_rgb(20, 20, 20);
    style.border_color = Color32::from_rgb(52, 52, 52);
    style.row_separator = Color32::from_rgb(42, 42, 42);
    style.title_color = Color32::from_rgb(210, 210, 210);
    style.category_text_color = Color32::from_rgb(194, 194, 194);
    style.label_color = Color32::from_rgb(150, 150, 150);
    style.value_color = Color32::from_rgb(210, 210, 210);
    style.muted_color = Color32::from_rgb(112, 112, 112);
    style.accent_color = Color32::from_rgb(22, 139, 210);
    style.title_offset = Vec2::new(10.0, 10.0);
    style.subtitle_offset = Vec2::new(10.0, 34.0);
    style.title_font_size = 12.0;
    style.subtitle_font_size = 9.5;
}
