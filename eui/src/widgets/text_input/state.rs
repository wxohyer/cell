use super::*;
use std::borrow::Cow;

/// 输入框尺寸预设，统一字体、留边和装饰槽尺寸。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// 输入框表面与边框的视觉形态，不改变文本编辑语义。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputVariant {
    #[default]
    Outlined,
    Filled,
    Borderless,
    Underlined,
}

/// 宿主指定的校验展示状态，不直接修改文本或判定提交结果。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputStatus {
    #[default]
    None,
    Error,
    Warning,
}

/// 长度与计数的单位策略：UTF-16 单元或扩展字素簇。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputCountMode {
    #[default]
    Utf16,
    Graphemes,
}

/// 输入框装饰区域的局部操作身份，用于清空或密码显隐按压匹配。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DecorationAction {
    Clear,
    Reveal,
}

/// 文本输入控件的外观配置，包括字体、背景与光标样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputStyle {
    pub font_size: f32,
    pub font_weight: crate::FontWeight,
    pub padding: Vec2,
    pub min_size: Vec2,
    pub background: Color32,
    pub background_hover: Color32,
    pub background_focus: Color32,
    pub background_read_only: Color32,
    pub background_disabled: Color32,
    pub border_hover: Color32,
    pub border_warning: Color32,
    pub background_filled: Color32,
    pub background_filled_hover: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_error: Color32,
    pub focus_ring_warning: Color32,
    pub border_color: Color32,
    pub border_focus: Color32,
    pub border_disabled: Color32,
    pub border_error: Color32,
    pub border_width: f32,
    /// 输入框四角半径；设置为零时等价于普通矩形。
    pub corner_radii: CornerRadii,
    pub text_color: Color32,
    pub text_read_only: Color32,
    pub text_disabled: Color32,
    pub placeholder_color: Color32,
    pub caret_color: Color32,
    pub caret_width: f32,
    pub selection_color: Color32,
    pub error_color: Color32,
    pub error_font_size: f32,
    pub error_gap: f32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
}

impl TextInputStyle {
    /// 从主题生成 medium／outlined 的输入样式快照。
    pub fn from_theme(theme: &Theme) -> Self {
        Self::from_theme_with(theme, TextInputSize::Medium, TextInputVariant::Outlined)
    }

    /// 按主题、尺寸与表面形态生成输入框样式快照，不持有编辑状态。
    pub fn from_theme_with(theme: &Theme, size: TextInputSize, variant: TextInputVariant) -> Self {
        let palette = theme.palette;
        let (height, font_size, padding, radius) = match size {
            TextInputSize::Small => (24.0, 14.0, Vec2::new(7.0, 0.0), 4.0),
            TextInputSize::Medium => (32.0, 14.0, Vec2::new(11.0, 4.0), 6.0),
            TextInputSize::Large => (40.0, 16.0, Vec2::new(11.0, 7.0), 8.0),
        };
        Self {
            font_size,
            font_weight: crate::FontWeight::REGULAR,
            padding,
            min_size: Vec2::new(220.0, height),
            background: palette.field,
            background_hover: lerp_color(palette.field, palette.elevated, 0.28),
            background_focus: palette.field,
            background_read_only: palette.field,
            background_disabled: multiply_alpha(palette.field, 0.65),
            border_hover: lerp_color(palette.accent, palette.field, 0.2),
            border_warning: palette.warning,
            background_filled: lerp_color(palette.field, palette.text, 0.04),
            background_filled_hover: lerp_color(palette.field, palette.text, 0.06),
            focus_ring_color: multiply_alpha(palette.accent, 0.1),
            focus_ring_error: multiply_alpha(palette.danger, 0.06),
            focus_ring_warning: multiply_alpha(palette.warning, 0.1),
            border_color: palette.border,
            border_focus: palette.accent,
            border_disabled: multiply_alpha(palette.border, 0.55),
            border_error: palette.danger,
            border_width: 1.0,
            corner_radii: CornerRadii::same(if variant == TextInputVariant::Underlined {
                0.0
            } else {
                radius
            }),
            text_color: palette.text,
            text_read_only: palette.text,
            text_disabled: multiply_alpha(palette.muted, 0.55),
            placeholder_color: palette.muted,
            caret_color: palette.accent,
            caret_width: 1.5,
            selection_color: multiply_alpha(palette.accent, 0.28),
            error_color: palette.danger,
            error_font_size: 12.0,
            error_gap: 4.0,
            focus_ring_width: 2.0,
            focus_ring_gap: 0.0,
        }
    }

    /// 比较影响输入测量和排列的字段，供样式应用区分 Layout 与 Paint。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.padding == other.padding
            && self.min_size == other.min_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.caret_width == other.caret_width
            && self.error_font_size == other.error_font_size
            && self.error_gap == other.error_gap
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 一次文本编辑更新的变更与提交结果；仅报告交互，不执行宿主作品提交。
#[derive(Clone, Debug, Default)]
pub struct TextInputEvent {
    pub cleared: bool,
    pub changed: bool,
    pub submitted: bool,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
    pub clipboard_intents: Vec<crate::ClipboardIntent>,
}

/// 文本编辑的派生测量候选，保存显示／源文本映射、字体戳与命中几何；不作为文本权威。
#[derive(Clone, Debug)]
pub(super) struct EditingGeometry {
    pub(super) text: String,
    pub(super) source: String,
    pub(super) masked: bool,
    pub(super) font_size: f32,
    pub(super) font_weight: crate::FontWeight,
    pub(super) field: Rect,
    pub(super) padding: Vec2,
    pub(super) multiline: bool,
    pub(super) geometry: Arc<crate::font::TextGeometry>,
    pub(super) stamp: crate::font::MeasurementStamp,
    pub(super) origin: Vec2,
}

/// 最近一次成功 CPU 绘制候选的命中快照；不作为可复用测量结果，
/// 每次新绘制仍重新查询逻辑测量服务。
#[derive(Clone, Debug)]
pub(super) struct PaintedEditingGeometry {
    pub(super) editing: EditingGeometry,
    pub(super) source_preedit: String,
}

/// 文本输入控件的模型数据、装饰配置、门禁标志与脏标记。
#[derive(Clone, Debug)]
pub(super) struct TextInputModel {
    pub(super) text: String,
    pub(super) placeholder: Option<String>,
    pub(super) theme: Theme,
    pub(super) size: TextInputSize,
    pub(super) variant: TextInputVariant,
    pub(super) status: TextInputStatus,
    pub(super) prefix: Option<String>,
    pub(super) suffix: Option<String>,
    pub(super) prefix_icon: Option<crate::IconRef>,
    pub(super) suffix_icon: Option<crate::IconRef>,
    pub(super) allow_clear: bool,
    // 组合字段可在禁止键入时保留自身清空意图；
    // None 颜色沿用普通 TextInput 配色，无需迁移样式。
    pub(super) decoration_icon_color: Option<Color32>,
    pub(super) decoration_clear_color: Option<Color32>,
    pub(super) clear_in_read_only: bool,
    pub(super) show_count: bool,
    pub(super) max_length: Option<usize>,
    pub(super) count_max: Option<usize>,
    pub(super) count_mode: TextInputCountMode,
    pub(super) password_reveal: bool,
    pub(super) password_visible: std::rc::Rc<Cell<bool>>,
    pub(super) enabled: bool,
    pub(super) read_only: bool,
    pub(super) password: bool,
    pub(super) submit_on_blur: bool,
    pub(super) error: Option<String>,
    pub(super) multiline: bool,
    pub(super) theme_style: Option<fn(&crate::Theme, &mut TextInputStyle)>,
    pub(super) theme_managed: bool,
    pub(super) declarative_managed: bool,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
}

/// 文本输入控件的布局区域、光标及字体测量缓存。
#[derive(Clone, Debug)]
pub(super) struct TextInputGeometry {
    pub(super) bounds: Rect,
    pub(super) field_bounds: Rect,
    pub(super) caret_rect: Cell<Option<Rect>>,
    pub(super) caret_stamp: Cell<Option<crate::font::MeasurementStamp>>,
    pub(super) editing_geometry: RefCell<Option<EditingGeometry>>,
    pub(super) painted_geometry: RefCell<Option<PaintedEditingGeometry>>,
    pub(super) preferred_column: Option<f32>,
    pub(super) text_scroll: Cell<Vec2>,
}

impl Default for TextInputGeometry {
    fn default() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            bounds: zero,
            field_bounds: zero,
            caret_rect: Cell::new(None),
            caret_stamp: Cell::new(None),
            editing_geometry: RefCell::new(None),
            painted_geometry: RefCell::new(None),
            preferred_column: None,
            text_scroll: Cell::new(Vec2::ZERO),
        }
    }
}

/// 局部输入缓冲撤销/重做历史的最大条数。
pub(super) const MAX_UNDO_HISTORY: usize = 64;

/// 局部输入缓冲快照（仅属控件自身输入草稿，不代表作品 Undo 栈）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TextUndoSnapshot {
    pub(super) text: String,
    pub(super) cursor: usize,
    pub(super) selection_anchor: Option<usize>,
}

/// 连续输入归并策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextUndoCoalesce {
    Insert,
    Delete,
    Boundary,
}

/// 文本编辑光标、IME 组合态、焦点、局部撤销栈与修订状态。
#[derive(Clone, Debug, Default)]
pub(super) struct TextInputEditState {
    pub(super) edit_revision: u64,
    pub(super) cursor: usize,
    pub(super) preedit: String,
    pub(super) preedit_cursor: Option<(usize, usize)>,
    pub(super) selection_anchor: Option<usize>,
    pub(super) enter_pressed: bool,
    pub(super) focused: bool,
    pub(super) focus_visible: bool,
    pub(super) hovered: bool,
    pub(super) suppress_blur_once: bool,
    pub(super) undo_stack: Vec<TextUndoSnapshot>,
    pub(super) redo_stack: Vec<TextUndoSnapshot>,
    pub(super) last_undo_kind: Option<TextUndoCoalesce>,
    pub(super) last_click_at: Option<web_time::Instant>,
    pub(super) last_click_pos: Vec2,
    pub(super) click_count: u8,
}

/// 互斥的指针选区与装饰按压手势状态机。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum GestureState {
    #[default]
    Idle,
    SelectingText,
    PressingDecoration(DecorationAction),
}

impl GestureState {
    pub(super) fn is_selecting(&self) -> bool {
        matches!(self, Self::SelectingText)
    }

    pub(super) fn pressed_decoration(&self) -> Option<DecorationAction> {
        match self {
            Self::PressingDecoration(action) => Some(*action),
            _ => None,
        }
    }
}

macro_rules! property {
    ($set:ident,$get:ident,$field:ident,$ty:ty) => {
        pub fn $get(&self) -> $ty {
            self.model.$field
        }
        pub fn $set(&mut self, value: $ty) {
            if self.model.$field != value {
                self.model.$field = value;
                self.decorations_changed();
            }
        }
    };
}

impl TextInput {
    /// 创建接受默认主题传播的空单行输入框，默认启用且可编辑。
    pub fn new() -> Self {
        Self::themed(TextInputStyle::from_theme(&Theme::default()), true)
    }

    /// 以调用方拥有的完整样式创建空单行输入框，默认主题不覆盖该样式。
    pub fn with_style(style: TextInputStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: TextInputStyle, theme_managed: bool) -> Self {
        let visible = std::rc::Rc::new(Cell::new(false));
        Self {
            id: Uuid::new_v4(),
            field_label: None,
            model: TextInputModel {
                text: String::new(),
                placeholder: None,
                theme: Theme::default(),
                size: TextInputSize::default(),
                variant: TextInputVariant::default(),
                status: TextInputStatus::default(),
                prefix: None,
                suffix: None,
                prefix_icon: None,
                suffix_icon: None,
                allow_clear: false,
                decoration_icon_color: None,
                decoration_clear_color: None,
                clear_in_read_only: false,
                show_count: false,
                max_length: None,
                count_max: None,
                count_mode: TextInputCountMode::default(),
                password_reveal: false,
                password_visible: visible,
                enabled: true,
                read_only: false,
                password: false,
                submit_on_blur: false,
                error: None,
                multiline: false,
                theme_managed,
                theme_style: None,
                declarative_managed: false,
                dirty: true,
                layout_dirty: true,
            },
            geometry: TextInputGeometry::default(),
            style,
            edit: TextInputEditState::default(),
            gesture: GestureState::Idle,
            reveal_button: None,
            context_menu: crate::widgets::edit_context_menu::EditContextMenu::default(),
            motion: InteractionMotion::default(),
        }
    }

    /// 静默设置占位文案；变化只请求 Paint，不改变文本缓冲。
    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let new_placeholder = placeholder.into();
        if self.model.placeholder.as_deref() != Some(new_placeholder.as_str()) {
            self.model.placeholder = Some(new_placeholder);
            self.model.dirty = true;
        }
    }

    /// 返回真实编辑缓冲；密码模式下此入口仅供可信宿主使用。
    pub fn text(&self) -> &str {
        &self.model.text
    }

    /// 静默投影宿主文本；同值保留实时选区及组合输入，实际变化将光标移到末尾、清空局部撤销栈并退役旧编辑会话。
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        // 受控绑定的回显必须保留当前选择与组合输入。
        if self.model.text == text {
            return;
        }
        self.model.text = text;
        self.edit.cursor = self.model.text.len();
        self.clear_undo_history();
        self.retire_edit_session(false);
        self.model.layout_dirty |= self.model.multiline;
    }

    /// 替换宿主拥有的投影，不产生用户编辑 Action。
    /// 即使新文本等于旧缓冲，也退役选择、组合输入、局部撤销栈和延后剪贴板编辑修订；
    /// 保留焦点和已声明的失焦策略。
    pub fn set_text_silent(&mut self, text: impl Into<String>) {
        self.model.text = text.into();
        self.edit.cursor = self.model.text.len();
        self.clear_undo_history();
        self.retire_edit_session(false);
    }

    /// 查询局部输入缓冲是否可执行撤销。
    pub fn can_undo(&self) -> bool {
        self.model.enabled && !self.model.read_only && !self.edit.undo_stack.is_empty()
    }

    /// 查询局部输入缓冲是否可执行重做。
    pub fn can_redo(&self) -> bool {
        self.model.enabled && !self.model.read_only && !self.edit.redo_stack.is_empty()
    }

    /// 清空局部输入缓冲的撤销/重做历史。
    pub fn clear_undo_history(&mut self) {
        self.edit.undo_stack.clear();
        self.edit.redo_stack.clear();
        self.edit.last_undo_kind = None;
    }

    /// 执行局部输入缓冲撤销（不代表应用级作品 Undo）。
    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        self.cancel_composition();
        let Some(snapshot) = self.edit.undo_stack.pop() else {
            return false;
        };
        let current = self.undo_snapshot();
        if self.edit.redo_stack.len() >= MAX_UNDO_HISTORY {
            self.edit.redo_stack.remove(0);
        }
        self.edit.redo_stack.push(current);
        self.apply_undo_snapshot(snapshot);
        true
    }

    /// 执行局部输入缓冲重做（不代表应用级作品 Redo）。
    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        self.cancel_composition();
        let Some(snapshot) = self.edit.redo_stack.pop() else {
            return false;
        };
        let current = self.undo_snapshot();
        if self.edit.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.edit.undo_stack.remove(0);
        }
        self.edit.undo_stack.push(current);
        self.apply_undo_snapshot(snapshot);
        true
    }

    pub(super) fn undo_snapshot(&self) -> TextUndoSnapshot {
        TextUndoSnapshot {
            text: self.model.text.clone(),
            cursor: self.edit.cursor,
            selection_anchor: self.edit.selection_anchor,
        }
    }

    pub(super) fn record_undo_before(&mut self, kind: TextUndoCoalesce) {
        self.edit.redo_stack.clear();
        if kind == TextUndoCoalesce::Boundary
            || self.edit.last_undo_kind != Some(kind)
            || self.edit.undo_stack.is_empty()
        {
            if self.edit.undo_stack.len() >= MAX_UNDO_HISTORY {
                self.edit.undo_stack.remove(0);
            }
            let snapshot = self.undo_snapshot();
            self.edit.undo_stack.push(snapshot);
        }
        self.edit.last_undo_kind = Some(kind);
    }

    pub(super) fn break_undo_coalesce(&mut self) {
        self.edit.last_undo_kind = None;
    }

    fn apply_undo_snapshot(&mut self, snapshot: TextUndoSnapshot) {
        self.model.text = snapshot.text;
        self.edit.cursor = clamp_grapheme_index(&self.model.text, snapshot.cursor);
        self.edit.selection_anchor = snapshot
            .selection_anchor
            .map(|anchor| clamp_grapheme_index(&self.model.text, anchor))
            .filter(|&anchor| anchor != self.edit.cursor);
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.edit.last_undo_kind = None;
        self.geometry.preferred_column = None;
        self.geometry.caret_rect.set(None);
        self.model.layout_dirty |= self.model.multiline;
        self.model.dirty = true;
    }

    /// 在宿主切换前取消临时编辑。抑制只作用于会话仍聚焦期间的下一次实际失焦；
    /// 新用户交互会清除此抑制，不改变已声明的失焦提交策略。
    pub fn retire_edit_session(&mut self, suppress_blur_once: bool) {
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.edit.preedit.clear();
        self.edit.preedit_cursor = None;
        self.edit.enter_pressed = false;
        self.edit.selection_anchor = None;
        self.gesture = GestureState::Idle;
        self.close_context_menu();
        self.geometry.preferred_column = None;
        self.geometry.caret_rect.set(None);
        *self.geometry.editing_geometry.borrow_mut() = None;
        self.geometry.painted_geometry.borrow_mut().take();
        self.geometry.text_scroll.set(Vec2::ZERO);
        self.edit.suppress_blur_once = suppress_blur_once && self.edit.focused;
        self.model.layout_dirty |= self.model.multiline;
        self.model.dirty = true;
    }

    /// 返回真实文本中的 UTF-8 字节光标位置。
    pub fn cursor(&self) -> usize {
        self.edit.cursor
    }

    /// 返回尚未提交的 IME 组合文本，不属于编辑正文。
    pub fn preedit(&self) -> &str {
        &self.edit.preedit
    }

    /// 报告是否存在尚未确认的组合输入，不暴露组合文本。
    pub fn has_pending_composition(&self) -> bool {
        !self.edit.preedit.is_empty()
    }

    /// 查询本控件保存的逻辑焦点状态。
    pub fn is_focused(&self) -> bool {
        self.edit.focused
    }

    /// 配置普通失焦是否产生提交结果；不立即提交，也不修改一次性失焦抑制。
    pub fn set_submit_on_blur(&mut self, enabled: bool) {
        self.model.submit_on_blur = enabled;
    }

    /// 查询当前是否应绘制焦点提示。
    pub fn is_focus_visible(&self) -> bool {
        self.edit.focus_visible
    }

    /// 查询文本输入的启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.model.enabled
    }

    // 权限切换使剪贴板回执和菜单中的可用操作过期；保留历史，但不跨边界合并输入。
    fn edit_permissions_changed(&mut self) {
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.break_undo_coalesce();
        self.close_context_menu();
    }

    /// 静默切换门禁并推进编辑修订；禁用时清除焦点、选区、组合输入和装饰按压，不更改正文。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.model.enabled == enabled {
            return;
        }
        self.edit_permissions_changed();
        self.model.enabled = enabled;
        if let Some(button) = &mut self.reveal_button {
            button.set_enabled(enabled && self.model.password && self.model.password_reveal);
        }
        if !enabled {
            self.edit.hovered = false;
            self.edit.focused = false;
            self.edit.focus_visible = false;
            self.gesture = GestureState::Idle;
            self.edit.selection_anchor = None;
            self.cancel_composition();
            self.motion.snap_to(false, false, false);
        }
        self.model.dirty = true;
    }

    /// 查询文本输入是否只读；选择与复制沿控件独立策略处理。
    pub fn is_read_only(&self) -> bool {
        self.model.read_only
    }

    /// 静默切换只读并使旧剪贴板修订失效；进入只读时终止指针选择、装饰按压及组合输入，保留正文。
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.model.read_only != read_only {
            self.edit_permissions_changed();
            self.model.read_only = read_only;
            if read_only {
                self.gesture = GestureState::Idle;
                self.cancel_composition();
            }
            self.model.dirty = true;
        }
    }

    /// 密码模式对每个扩展字素簇显示一个圆点；
    /// 真实缓冲仅供可信应用／绑定所有者访问。
    pub fn is_password(&self) -> bool {
        self.model.password
    }

    /// 切换密码掩码模式并推进编辑修订；退出时关闭明文显示，清理派生几何及滚动并请求 Layout。
    pub fn set_password(&mut self, password: bool) {
        if self.model.password != password {
            self.model.password = password;
            if !password {
                self.model.password_visible.set(false);
            }
            self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
            self.clear_undo_history();
            self.geometry.editing_geometry.borrow_mut().take();
            self.geometry.painted_geometry.borrow_mut().take();
            self.geometry.text_scroll.set(Vec2::ZERO);
            self.decorations_changed();
        }
    }

    /// 返回当前显示文本；非掩码模式直接借用源文本，避免每次绘制或几何校验都复制整段字符串。
    pub(super) fn display_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.model.password && !self.model.password_visible.get() {
            Cow::Owned("•".repeat(text.graphemes(true).count()))
        } else {
            Cow::Borrowed(text)
        }
    }

    /// 将真实文本字节位置投影到当前密码掩码显示串，保持扩展字素边界。
    pub(super) fn display_byte(&self, text: &str, byte: usize) -> usize {
        if self.model.password && !self.model.password_visible.get() {
            text[..clamp_grapheme_index(text, byte)]
                .graphemes(true)
                .count()
                * '•'.len_utf8()
        } else {
            byte
        }
    }

    /// 将掩码显示串字节位置映射回真实文本字素边界，明文模式保持字节位置。
    pub(super) fn source_byte(&self, text: &str, byte: usize) -> usize {
        if self.model.password && !self.model.password_visible.get() {
            text.grapheme_indices(true)
                .nth(byte / '•'.len_utf8())
                .map_or(text.len(), |(i, _)| i)
        } else {
            byte
        }
    }

    /// 返回宿主设置的错误文案。
    pub fn error(&self) -> Option<&str> {
        self.model.error.as_deref()
    }

    /// 静默设置错误文案；变化请求 Layout 与重绘，不判定业务提交是否成功。
    pub fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.model.error.as_deref() != Some(message.as_str()) {
            self.model.error = Some(message);
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    /// 清除宿主错误文案；有变化时请求 Layout 与重绘。
    pub fn clear_error(&mut self) {
        if self.model.error.take().is_some() {
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    /// 将字节位置钳到有效字素边界，清空选区并推进编辑修订；不修改正文。
    pub fn set_cursor(&mut self, cursor: usize) {
        self.geometry.preferred_column = None;
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.set_cursor_internal(cursor);
        self.edit.selection_anchor = None;
    }

    /// 返回当前选中的 UTF-8 字节范围；没有有效选区时返回 `None`。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.edit.selection_anchor?;
        if anchor == self.edit.cursor {
            return None;
        }
        Some(anchor.min(self.edit.cursor)..anchor.max(self.edit.cursor))
    }

    /// 选中输入框中的全部文字。
    pub fn select_all(&mut self) {
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.edit.selection_anchor = Some(0);
        self.edit.cursor = self.model.text.len();
        self.model.dirty = true;
    }

    /// 查询是否允许多行文本布局和输入。
    pub fn is_multiline(&self) -> bool {
        self.model.multiline
    }

    /// 静默切换多行模式，变化推进编辑修订并请求 Layout；现有正文不作转换。
    pub fn set_multiline(&mut self, multiline: bool) {
        if self.model.multiline != multiline {
            self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
            self.model.multiline = multiline;
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    /// 返回当前解析后的输入框样式。
    pub fn style(&self) -> &TextInputStyle {
        &self.style
    }

    theme_style_setter!(TextInputStyle, model);

    /// 取得样式可变引用并转为调用方完整拥有，退出主题和声明式管理；立即请求 Layout 与重绘。
    pub fn style_mut(&mut self) -> &mut TextInputStyle {
        self.model.theme_managed = false;
        self.model.declarative_managed = false;
        self.model.dirty = true;
        self.model.layout_dirty = true;
        &mut self.style
    }

    /// 返回最近有效绘制的光标矩形；活动字体测量戳已变化时拒绝返回陈旧几何。
    pub fn caret_rect(&self) -> Option<Rect> {
        let caret = self.geometry.caret_rect.get()?;
        super::super::widget::active_font_measurement_stamp()
            .is_none_or(|stamp| self.geometry.caret_stamp.get() == Some(stamp))
            .then_some(caret)
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.model.enabled && self.edit.hovered,
            self.model.enabled && self.gesture.is_selecting(),
            self.model.enabled && self.edit.focused,
            delta_seconds,
            theme,
        ) {
            self.model.dirty = true;
        }
    }

    /// 原地应用最终样式，按度量差异失效，并保留现有样式所有权与编辑状态。
    pub(crate) fn apply_resolved_style(&mut self, style: TextInputStyle) {
        if self.style == style {
            return;
        }
        self.model.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        if let Some(button) = &mut self.reveal_button {
            button.configure(&self.style);
        }
        self.model.dirty = true;
    }

    /// 应用声明式完整样式并标记声明式所有权；实际布局与绘制失效由已解析样式入口决定。
    pub(crate) fn set_declarative_style(&mut self, style: TextInputStyle) {
        self.model.theme_managed = false;
        self.model.declarative_managed = true;
        self.apply_resolved_style(style);
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.model.declarative_managed
    }

    /// 仅供内部组合控件使用的策略；普通 TextInput 默认行为保持不变。
    #[cfg(feature = "time-picker")]
    pub(crate) fn set_composite_decorations(
        &mut self,
        icon: Option<Color32>,
        clear: Option<Color32>,
        clear_in_read_only: bool,
    ) {
        let geometry_changed = self.model.clear_in_read_only != clear_in_read_only;
        if self.model.decoration_icon_color == icon
            && self.model.decoration_clear_color == clear
            && !geometry_changed
        {
            return;
        }
        self.model.decoration_icon_color = icon;
        self.model.decoration_clear_color = clear;
        self.model.clear_in_read_only = clear_in_read_only;
        if geometry_changed {
            self.decorations_changed();
        } else {
            self.model.dirty = true;
        }
    }

    #[cfg(feature = "time-picker")]
    pub(crate) fn composite_clear_bounds(&self) -> Option<Rect> {
        self.decoration_rect(DecorationAction::Clear)
    }

    /// 返回宿主设置的校验展示状态。
    pub fn status(&self) -> TextInputStatus {
        self.model.status
    }

    /// 静默切换校验外观，变化只请求 Paint，不修改文本或提交结果。
    pub fn set_status(&mut self, status: TextInputStatus) {
        if self.model.status != status {
            self.model.status = status;
            self.model.dirty = true;
        }
    }

    property!(set_allow_clear, allow_clear, allow_clear, bool);
    property!(set_show_count, show_count, show_count, bool);
    property!(set_max_length, max_length, max_length, Option<usize>);
    property!(set_count_max, count_max, count_max, Option<usize>);
    property!(set_count_mode, count_mode, count_mode, TextInputCountMode);

    pub fn size(&self) -> TextInputSize {
        self.model.size
    }

    /// 应用输入尺寸预设并更新字体、留边、最小高度和圆角，通过统一样式入口传播失效。
    pub fn set_size(&mut self, size: TextInputSize) {
        if self.model.size != size {
            self.model.size = size;
            if self.model.theme_managed {
                self.refresh_theme_style();
                self.decorations_changed();
                return;
            }
            let preset =
                TextInputStyle::from_theme_with(&self.model.theme, size, self.model.variant);
            let mut style = self.style;
            style.font_size = preset.font_size;
            style.padding = preset.padding;
            style.min_size.y = preset.min_size.y;
            style.corner_radii = preset.corner_radii;
            self.apply_resolved_style(style);
            self.decorations_changed();
        }
    }

    /// 返回当前展示形态。
    pub fn variant(&self) -> TextInputVariant {
        self.model.variant
    }

    /// 静默切换表面形态并刷新主题相关样式，不改变编辑缓冲。
    pub fn set_variant(&mut self, variant: TextInputVariant) {
        if self.model.variant != variant {
            self.model.variant = variant;
            self.refresh_theme_style();
            self.decorations_changed();
        }
    }

    pub(super) fn refresh_theme_style(&mut self) {
        if self.model.theme_managed {
            let mut style = TextInputStyle::from_theme_with(
                &self.model.theme,
                self.model.size,
                self.model.variant,
            );
            if let Some(customize) = self.model.theme_style {
                customize(&self.model.theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }

    pub(crate) fn set_declarative_style_with(
        &mut self,
        style: TextInputStyle,
        size: TextInputSize,
        variant: TextInputVariant,
    ) {
        let metadata_changed = self.model.size != size || self.model.variant != variant;
        self.model.size = size;
        self.model.variant = variant;
        self.set_declarative_style(style);
        self.model.dirty |= metadata_changed;
    }

    /// 返回可见前缀文本，不包含在编辑正文中。
    pub fn prefix(&self) -> Option<&str> {
        self.model.prefix.as_deref()
    }

    /// 返回可见后缀文本，不包含在编辑正文中。
    pub fn suffix(&self) -> Option<&str> {
        self.model.suffix.as_deref()
    }

    /// 保存前缀展示文本，空串仍保留为 Some；变化使装饰几何和 Layout 失效。
    pub fn set_prefix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.model.prefix.as_ref() != Some(&text) {
            self.model.prefix = Some(text);
            self.decorations_changed();
        }
    }

    /// 保存后缀展示文本，空串仍保留为 Some；变化使装饰几何和 Layout 失效。
    pub fn set_suffix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.model.suffix.as_ref() != Some(&text) {
            self.model.suffix = Some(text);
            self.decorations_changed();
        }
    }

    /// 移除前缀展示；有变化时更新装饰几何。
    pub fn clear_prefix(&mut self) {
        if self.model.prefix.take().is_some() {
            self.decorations_changed();
        }
    }

    /// 移除后缀展示；有变化时更新装饰几何。
    pub fn clear_suffix(&mut self) {
        if self.model.suffix.take().is_some() {
            self.decorations_changed();
        }
    }

    /// 返回前缀图标引用。
    pub fn prefix_icon(&self) -> Option<&crate::IconRef> {
        self.model.prefix_icon.as_ref()
    }

    /// 返回后缀图标引用。
    pub fn suffix_icon(&self) -> Option<&crate::IconRef> {
        self.model.suffix_icon.as_ref()
    }

    /// 静默替换前缀图标，变化使装饰几何和 Layout 失效。
    pub fn set_prefix_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.model.prefix_icon != icon {
            self.model.prefix_icon = icon;
            self.decorations_changed();
        }
    }

    /// 静默替换后缀图标，变化使装饰几何和 Layout 失效。
    pub fn set_suffix_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.model.suffix_icon != icon {
            self.model.suffix_icon = icon;
            self.decorations_changed();
        }
    }

    /// 查询是否启用密码显隐按钮。
    pub fn has_password_reveal(&self) -> bool {
        self.model.password_reveal
    }

    /// 切换显隐按钮能力，变化重建装饰几何；不改变真实文本。
    pub fn set_password_reveal(&mut self, reveal: bool) {
        if self.model.password_reveal != reveal {
            self.model.password_reveal = reveal;
            self.decorations_changed();
        }
    }

    /// 查询密码模式下是否正在显示明文。
    pub fn is_password_visible(&self) -> bool {
        self.model.password && self.model.password_visible.get()
    }

    /// 静默设置密码显示标志，变化只请求 Paint；真实文本保持不变。
    pub fn set_password_visible(&mut self, visible: bool) {
        if self.model.password && self.model.password_visible.get() != visible {
            self.model.password_visible.set(visible);
            self.geometry.editing_geometry.borrow_mut().take();
            self.geometry.caret_rect.set(None);
            self.model.dirty = true;
        }
    }

    /// 按当前计数模式返回实际文本长度。
    pub fn count(&self) -> usize {
        match self.model.count_mode {
            TextInputCountMode::Utf16 => self.model.text.encode_utf16().count(),
            TextInputCountMode::Graphemes => self.model.text.graphemes(true).count(),
        }
    }

    /// 查询实际文本长度是否超过独立展示计数上限。
    pub fn count_exceeded(&self) -> bool {
        self.model.count_max.is_some_and(|max| self.count() > max)
    }

    pub(super) fn count_label(&self) -> String {
        let max = self.model.count_max.or_else(|| {
            (self.model.count_mode == TextInputCountMode::Utf16)
                .then_some(self.model.max_length)
                .flatten()
        });
        match max {
            Some(max) => format!("{} / {max}", self.count()),
            None => self.count().to_string(),
        }
    }
}
