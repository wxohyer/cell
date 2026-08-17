use eui::widgets::ScrollView;
use eui::{
    Button, ButtonStyle, Inspector, ListItem, ListView, ListViewStyle, Modal, ModalStyle, Renderer,
    StrokeStyle, TextInput, TextInputStyle, TreeView, Widget, WidgetId, WidgetInvalidation,
};
use math::{CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::output_view::ConsoleOutputView;
use crate::stats::{ActiveStatGroups, StatOverlay, StatSnapshot};
use crate::theme::SrgbColor as Color32;

#[derive(Clone, Copy)]
pub struct WorkspaceIds {
    pub workspace: WidgetId,
    pub namespace_tree: WidgetId,
    pub output_scroll: WidgetId,
    pub output_view: WidgetId,
    pub filter: WidgetId,
    pub suggestions: WidgetId,
    pub command: WidgetId,
    pub execute: WidgetId,
    pub popup: WidgetId,
    pub popup_suggestions: WidgetId,
    pub popup_command: WidgetId,
    pub popup_execute: WidgetId,
    pub clear: WidgetId,
    pub inspector: WidgetId,
}

pub struct ConsoleWorkspace {
    id: WidgetId,
    bounds: Rect,
    session_list: ListView,
    namespace_tree: TreeView,
    namespace_filter: TextInput,
    output_scroll: ScrollView,
    filter: TextInput,
    suggestions: ListView,
    command: TextInput,
    execute: Button,
    popup: Modal,
    clear: Button,
    inspector: Inspector,
    stat_overlay: StatOverlay,
    dirty: bool,
}

impl ConsoleWorkspace {
    pub fn new(mut namespace_tree: TreeView, mut inspector: Inspector) -> (Self, WorkspaceIds) {
        apply_editor_tree_style(&mut namespace_tree);
        apply_editor_inspector_style(&mut inspector);

        let mut session_style = compact_list_style();
        session_style.min_width = 204.0;
        session_style.row_height = 30.0;
        let mut session_list = ListView::with_style(session_style);
        let active = session_list.add_item(
            ListItem::new("cell_app · local")
                .with_key("local")
                .with_secondary("已连接 · active"),
        );
        session_list.set_selected(Some(active));

        let mut namespace_filter = TextInput::with_style(input_style(Vec2::new(204.0, 26.0)));
        namespace_filter.set_placeholder("搜索变量");

        let output = ConsoleOutputView::new();
        let output_view = output.id();
        let mut output_scroll = ScrollView::with_content(Box::new(output));
        output_scroll.set_padding(Vec2::ZERO);
        output_scroll.set_allow_horizontal_scroll(false);
        {
            let style = output_scroll.style_mut();
            style.background = Some(Color32::from_rgb(20, 20, 20));
            style.border_color = Some(Color32::from_rgb(52, 52, 52));
            style.border_width = 1.0;
            style.corner_radii = CornerRadii::same(0.0);
            style.shadow = None;
            style.scrollbar.thickness = 9.0;
            style.scrollbar.padding = 2.0;
            style.scrollbar.track_color = Color32::from_rgba_unmultiplied(40, 40, 40, 150);
            style.scrollbar.thumb_color = Color32::from_rgba_unmultiplied(112, 112, 112, 190);
            style.scrollbar.thumb_hover_color = Color32::from_rgba_unmultiplied(142, 142, 142, 220);
            style.scrollbar.thumb_pressed_color = Color32::from_rgb(22, 139, 210);
            style.scrollbar.track_corner_radii = CornerRadii::same(2.0);
            style.scrollbar.thumb_corner_radii = CornerRadii::same(2.0);
        }

        let mut filter = TextInput::with_style(input_style(Vec2::new(238.0, 22.0)));
        filter.set_placeholder("过滤输出日志");

        let mut suggestion_style = compact_list_style();
        suggestion_style.min_width = 620.0;
        suggestion_style.row_height = 22.0;
        suggestion_style.background = Some(Color32::from_rgb(24, 24, 24));
        let suggestions = ListView::with_style(suggestion_style);

        let mut command = TextInput::with_style(input_style(Vec2::new(680.0, 28.0)));
        command.set_placeholder("输入命令或变量名称");

        let execute = Button::new("执行").with_style(primary_button_style());
        let popup = ConsoleCommandPopup::new();
        let popup_suggestions = popup.suggestions.id();
        let popup_command = popup.command.id();
        let popup_execute = popup.execute.id();
        let mut popup = Modal::with_style(
            Box::new(popup),
            ModalStyle {
                overlay_color: Color32::from_rgba_unmultiplied(0, 0, 0, 176),
                content_padding: Vec2::new(48.0, 48.0),
                dismiss_on_background: true,
            },
        );
        popup.set_visible(false);
        let clear = Button::new("清空").with_style(secondary_button_style());
        let stat_overlay = StatOverlay::new();
        let workspace = Uuid::new_v4();

        let ids = WorkspaceIds {
            workspace,
            namespace_tree: namespace_tree.id(),
            output_scroll: output_scroll.id(),
            output_view,
            filter: filter.id(),
            suggestions: suggestions.id(),
            command: command.id(),
            execute: execute.id(),
            popup: popup.id(),
            popup_suggestions,
            popup_command,
            popup_execute,
            clear: clear.id(),
            inspector: inspector.id(),
        };

        (
            Self {
                id: workspace,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                session_list,
                namespace_tree,
                namespace_filter,
                output_scroll,
                filter,
                suggestions,
                command,
                execute,
                popup,
                clear,
                inspector,
                stat_overlay,
                dirty: true,
            },
            ids,
        )
    }

    pub fn set_stats(&mut self, active: ActiveStatGroups, snapshot: StatSnapshot) {
        self.stat_overlay.set_stats(active, snapshot);
        self.dirty = true;
    }
}

impl Widget for ConsoleWorkspace {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(1440.0, 900.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }

        let shell_height = 62.0;
        let status_height = 22.0;
        let tab_height = 28.0;
        let left_width = if max_size.x < 1200.0 { 210.0 } else { 232.0 };
        let right_width = if max_size.x < 1200.0 { 290.0 } else { 320.0 };
        let command_height = 100.0;
        let content_top = origin.y + shell_height;
        let panel_content_top = content_top + tab_height;
        let content_bottom = origin.y + max_size.y - status_height;
        let center_left = origin.x + left_width;
        let center_right = origin.x + max_size.x - right_width;
        let center_width = (center_right - center_left).max(320.0);

        self.clear.layout(
            Vec2::new(origin.x + max_size.x - 90.0, origin.y + 31.0),
            Vec2::new(78.0, 24.0),
        );
        self.session_list.layout(
            Vec2::new(origin.x + 8.0, panel_content_top + 22.0),
            Vec2::new(left_width - 16.0, 34.0),
        );
        self.namespace_filter.layout(
            Vec2::new(origin.x + 8.0, panel_content_top + 84.0),
            Vec2::new(left_width - 16.0, 26.0),
        );
        self.namespace_tree.layout(
            Vec2::new(origin.x + 8.0, panel_content_top + 118.0),
            Vec2::new(
                left_width - 16.0,
                (content_bottom - panel_content_top - 126.0).max(160.0),
            ),
        );
        self.filter.layout(
            Vec2::new(center_right - 248.0, content_top + 3.0),
            Vec2::new(238.0, 22.0),
        );

        let output_top = panel_content_top;
        let output_bottom = content_bottom - command_height;
        self.output_scroll.layout(
            Vec2::new(center_left, output_top),
            Vec2::new(center_width, (output_bottom - output_top).max(160.0)),
        );

        self.suggestions.layout(
            Vec2::new(center_left + 8.0, output_bottom + 6.0),
            Vec2::new((center_width - 16.0).max(240.0), 46.0),
        );
        self.command.layout(
            Vec2::new(center_left + 8.0, content_bottom - 40.0),
            Vec2::new((center_width - 98.0).max(220.0), 28.0),
        );
        self.execute.layout(
            Vec2::new(center_right - 82.0, content_bottom - 40.0),
            Vec2::new(74.0, 28.0),
        );
        self.inspector.layout(
            Vec2::new(center_right, panel_content_top),
            Vec2::new(right_width, content_bottom - panel_content_top),
        );
        self.stat_overlay.layout(
            Vec2::new(origin.x + max_size.x - 264.0, content_top + 12.0),
            Vec2::new(252.0, 238.0),
        );
        self.popup.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let size = self.bounds.size();
        let menu_height = 24.0;
        let shell_height = 62.0;
        let status_height = 22.0;
        let tab_height = 28.0;
        let left_width = if size.x < 1200.0 { 210.0 } else { 232.0 };
        let right_width = if size.x < 1200.0 { 290.0 } else { 320.0 };
        let center_right = self.bounds.max.x - right_width;
        let center_left = self.bounds.min.x + left_width;
        let content_top = self.bounds.min.y + shell_height;
        let panel_content_top = content_top + tab_height;
        let content_bottom = self.bounds.max.y - status_height;
        let output_bottom = content_bottom - 100.0;
        let line = Color32::from_rgb(52, 52, 52);

        renderer.draw_rect(self.bounds, Some(Color32::from_rgb(18, 18, 18)), None);
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(self.bounds.max.x, self.bounds.min.y + menu_height),
            ),
            Some(Color32::from_rgb(21, 21, 21)),
            None,
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x, self.bounds.min.y + menu_height),
                Vec2::new(self.bounds.max.x, content_top),
            ),
            Some(Color32::from_rgb(32, 32, 32)),
            Some(StrokeStyle::new(line, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x, content_top),
                Vec2::new(self.bounds.min.x + left_width, content_bottom),
            ),
            Some(Color32::from_rgb(27, 27, 27)),
            Some(StrokeStyle::new(line, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(center_right, content_top),
                Vec2::new(self.bounds.max.x, content_bottom),
            ),
            Some(Color32::from_rgb(27, 27, 27)),
            Some(StrokeStyle::new(line, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(center_left, content_top),
                Vec2::new(center_right, panel_content_top),
            ),
            Some(Color32::from_rgb(32, 32, 32)),
            Some(StrokeStyle::new(line, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(center_left, panel_content_top),
                Vec2::new(center_right, output_bottom),
            ),
            Some(Color32::from_rgb(20, 20, 20)),
            None,
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(center_left, output_bottom),
                Vec2::new(center_right, content_bottom),
            ),
            Some(Color32::from_rgb(27, 27, 27)),
            Some(StrokeStyle::new(line, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x, content_bottom),
                self.bounds.max,
            ),
            Some(Color32::from_rgb(32, 32, 32)),
            Some(StrokeStyle::new(line, 1.0)),
        );

        for (left, right) in [
            (self.bounds.min.x, center_left),
            (center_left, center_right),
            (center_right, self.bounds.max.x),
        ] {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left, content_top),
                    Vec2::new(right, panel_content_top),
                ),
                Some(Color32::from_rgb(32, 32, 32)),
                Some(StrokeStyle::new(line, 1.0)),
            );
        }
        for (left, width) in [
            (self.bounds.min.x, 136.0),
            (center_left, 94.0),
            (center_right, 66.0),
        ] {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left, panel_content_top - 1.0),
                    Vec2::new(left + width, panel_content_top),
                ),
                Some(Color32::from_rgb(22, 139, 210)),
                None,
            );
        }

        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 12.0, self.bounds.min.y + 7.0),
            "File    Edit    Window    Tools    Help",
            Color32::from_rgb(166, 166, 166),
            10.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 42.0, self.bounds.min.y + 7.0),
            "Cell",
            Color32::from_rgb(128, 128, 128),
            9.5,
            None,
        );
        renderer.draw_rounded_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 10.0, self.bounds.min.y + 32.0),
                Vec2::new(self.bounds.min.x + 32.0, self.bounds.min.y + 54.0),
            ),
            CornerRadii::same(2.0),
            Some(Color32::from_rgb(22, 139, 210)),
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 14.0, self.bounds.min.y + 38.0),
            ">_",
            Color32::from_rgb(16, 16, 16),
            10.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 42.0, self.bounds.min.y + 38.0),
            "Cell EUI Console",
            Color32::from_rgb(210, 210, 210),
            12.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 185.0, self.bounds.min.y + 39.0),
            "●  cell_app · local",
            Color32::from_rgb(112, 188, 132),
            10.0,
            None,
        );

        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 10.0, content_top + 8.0),
            "Console Variables",
            Color32::from_rgb(210, 210, 210),
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(center_left + 10.0, content_top + 8.0),
            "Output Log",
            Color32::from_rgb(210, 210, 210),
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(center_right + 10.0, content_top + 8.0),
            "Details",
            Color32::from_rgb(210, 210, 210),
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 10.0, panel_content_top + 6.0),
            "SESSION",
            Color32::from_rgb(126, 126, 126),
            9.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 10.0, panel_content_top + 68.0),
            "NAMESPACES",
            Color32::from_rgb(126, 126, 126),
            9.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 10.0, content_bottom + 6.0),
            "●  local 已连接     最大输出 2048     过滤：全部",
            Color32::from_rgb(141, 141, 141),
            9.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 178.0, content_bottom + 6.0),
            "macOS · ` 聚焦控制台",
            Color32::from_rgb(141, 141, 141),
            9.5,
            None,
        );

        self.output_scroll.render(renderer);
        self.session_list.render(renderer);
        self.namespace_tree.render(renderer);
        self.namespace_filter.render(renderer);
        self.filter.render(renderer);
        self.suggestions.render(renderer);
        self.command.render(renderer);
        self.execute.render(renderer);
        self.clear.render(renderer);
        self.inspector.render(renderer);
        self.stat_overlay.render(renderer);
        self.popup.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.session_list.is_dirty()
            || self.namespace_tree.is_dirty()
            || self.namespace_filter.is_dirty()
            || self.output_scroll.is_dirty()
            || self.filter.is_dirty()
            || self.suggestions.is_dirty()
            || self.command.is_dirty()
            || self.execute.is_dirty()
            || self.popup.is_dirty()
            || self.clear.is_dirty()
            || self.inspector.is_dirty()
            || self.stat_overlay.is_dirty()
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.session_list.mark_clean();
        self.namespace_tree.mark_clean();
        self.namespace_filter.mark_clean();
        self.output_scroll.mark_clean();
        self.filter.mark_clean();
        self.suggestions.mark_clean();
        self.command.mark_clean();
        self.execute.mark_clean();
        self.popup.mark_clean();
        self.clear.mark_clean();
        self.inspector.mark_clean();
        self.stat_overlay.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.output_scroll);
        visitor(&self.session_list);
        visitor(&self.namespace_tree);
        visitor(&self.namespace_filter);
        visitor(&self.filter);
        visitor(&self.suggestions);
        visitor(&self.command);
        visitor(&self.execute);
        visitor(&self.clear);
        visitor(&self.inspector);
        visitor(&self.popup);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.output_scroll);
        visitor(&mut self.session_list);
        visitor(&mut self.namespace_tree);
        visitor(&mut self.namespace_filter);
        visitor(&mut self.filter);
        visitor(&mut self.suggestions);
        visitor(&mut self.command);
        visitor(&mut self.execute);
        visitor(&mut self.clear);
        visitor(&mut self.inspector);
        visitor(&mut self.popup);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct ConsoleCommandPopup {
    id: WidgetId,
    bounds: Rect,
    suggestions: ListView,
    command: TextInput,
    execute: Button,
    dirty: bool,
}

impl ConsoleCommandPopup {
    fn new() -> Self {
        let mut suggestion_style = compact_list_style();
        suggestion_style.min_width = 760.0;
        suggestion_style.row_height = 26.0;
        suggestion_style.background = Some(Color32::from_rgb(24, 24, 24));

        let mut command = TextInput::with_style(input_style(Vec2::new(680.0, 32.0)));
        command.set_placeholder("输入 Console 命令…");

        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            suggestions: ListView::with_style(suggestion_style),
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
        Vec2::new(860.0, 190.0)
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
        self.suggestions.layout(
            Vec2::new(inner_left, origin.y + 86.0),
            Vec2::new((inner_right - inner_left).max(240.0), 90.0),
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
        self.suggestions.render(renderer);
        self.command.render(renderer);
        self.execute.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.suggestions.is_dirty()
            || self.command.is_dirty()
            || self.execute.is_dirty()
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.is_dirty() {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.suggestions.mark_clean();
        self.command.mark_clean();
        self.execute.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.suggestions);
        visitor(&self.command);
        visitor(&self.execute);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.suggestions);
        visitor(&mut self.command);
        visitor(&mut self.execute);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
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
    style.connector_color = Color32::from_rgb(55, 55, 55);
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
