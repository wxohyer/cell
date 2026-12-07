use std::any::Any;

use math::{Rect, Vec2};

use crate::{
    motion::MotionTheme,
    renderer::Renderer,
    style::Theme,
    widgets::overlay::{OverlayDescriptor, OverlayDismissReason},
};

use super::{
    PointerEventKind, UiEventPhase,
    event_context::EventContext,
    interaction::EventState,
    runtime_update::WidgetUpdate,
    state::{
        ActivationFocusPolicy, FocusPolicy, LayoutParticipation, WidgetSemantics, WidgetState,
        WidgetVisibility,
    },
    ui_event::{UiEvent, UiEventKind},
    widget_id::WidgetId,
};

/// 父布局在测量阶段提供的最小与最大逻辑尺寸；构造函数负责归一化区间。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConstraints {
    pub min: Vec2,
    pub max: Vec2,
}

impl LayoutConstraints {
    pub fn new(min: Vec2, max: Vec2) -> Self {
        let min = Vec2::new(min.x.max(0.0), min.y.max(0.0));
        let max = Vec2::new(max.x.max(min.x), max.y.max(min.y));
        Self { min, max }
    }

    pub fn loose(max: Vec2) -> Self {
        Self::new(Vec2::ZERO, max)
    }

    pub fn tight(size: Vec2) -> Self {
        let size = Vec2::new(size.x.max(0.0), size.y.max(0.0));
        Self {
            min: size,
            max: size,
        }
    }

    pub fn constrain(self, size: Vec2) -> Vec2 {
        let size = Vec2::new(
            if size.x.is_finite() {
                size.x.max(0.0)
            } else {
                self.min.x
            },
            if size.y.is_finite() {
                size.y.max(0.0)
            } else {
                self.min.y
            },
        );
        Vec2::new(
            size.x.clamp(self.min.x, self.max.x),
            size.y.clamp(self.min.y, self.max.y),
        )
    }

    /// 移除对称留边，并保持归一化后的最小／最大尺寸边界。
    pub fn deflate(self, padding: Vec2) -> Self {
        let padding = Vec2::new(
            if padding.x.is_finite() {
                padding.x.max(0.0)
            } else {
                0.0
            },
            if padding.y.is_finite() {
                padding.y.max(0.0)
            } else {
                0.0
            },
        );
        let delta = padding * 2.0;
        Self::new(
            Vec2::new(
                (self.min.x - delta.x).max(0.0),
                (self.min.y - delta.y).max(0.0),
            ),
            Vec2::new(
                (self.max.x - delta.x).max(0.0),
                (self.max.y - delta.y).max(0.0),
            ),
        )
    }
}

/// 使控件当前状态呈现出来所需的最低刷新级别。
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum WidgetInvalidation {
    /// 缓存的布局与绘制输出仍然有效。
    #[default]
    Clean,
    /// 需要重新生成绘制几何，但现有布局边界仍然有效。
    Paint,
    /// 期望尺寸或排列后的边界可能变化，需要重新布局及绘制。
    Layout,
}

/// 指定行内表面及后代的命中参与方式；与可见性和启用状态相互独立。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HitTestBehavior {
    #[default]
    SelfAndChildren,
    ChildrenOnly,
    None,
}

impl WidgetInvalidation {
    pub fn needs_paint(self) -> bool {
        self >= Self::Paint
    }

    pub fn needs_layout(self) -> bool {
        self >= Self::Layout
    }
}

/// 保留节点的统一布局、绘制、路由输入及状态观察接口。
///
/// 具体控件拥有自身展示和临时交互状态；Scene 统一管理路径、焦点、捕获与浮层栈。
/// 用户结果通过 UiAction 交付宿主，作品确认、历史与持久化不由 Widget 接管。
pub trait Widget: Any {
    /// Escape cancels this widget's active pointer capture before keyboard focus routing.
    fn escape_cancels_pointer_capture(&self) -> bool {
        false
    }

    /// 返回具体 Rust 类型名，供诊断与导出节点命名。
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// 返回文本编辑状态快照，用于校验延后执行的剪贴板编辑。
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        None
    }
    /// 在宿主程序化切换前退役临时编辑。文本控件可抑制紧随其后的一次失焦提交，
    /// 普通用户失焦行为保持不变；不产生 Action，也不改变已声明的提交策略。
    fn retire_text_edit_session(&mut self, _suppress_blur_once: bool) {}
    /// 仅在捕获的编辑修订仍有效时应用已确认的剪贴板读写。
    fn apply_clipboard_edit(&mut self, _edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        None
    }
    /// 子控件完成延后剪贴板编辑后通知组合祖先；
    /// 不得重放原始输入事件或再次应用编辑。
    fn descendant_clipboard_edited(&mut self, _source: WidgetId) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 子控件经辅助技术修改值或选择后，同步组合控件状态。
    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_clipboard_edited(source)
    }
    /// 子控件执行显式语义清空后同步组合控件。空字符串 SetValue 仍属普通编辑；
    /// 默认实现转发到原有语义编辑通知，保持现有组合控件行为。
    fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        self.descendant_semantics_edited(source)
    }
    /// 仅在宿主确认已复制捕获的文本后调用。
    fn clipboard_copy_completed(&mut self, _text: &str) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 控件唯一标识。
    fn id(&self) -> WidgetId;
    /// 返回在理想情况下的尺寸，用于布局。
    fn preferred_size(&self) -> Vec2;
    /// 在给定约束下测量期望尺寸，不分配最终坐标。
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    /// 显式声明支持精确 Slot 排列；旧控件在实现该合同前保留固有布局行为。
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::LegacyIntrinsic
    }
    /// 使用父 Slot 解析器提供的已知尺寸测量；父布局须先校验上下文。
    /// 默认实现遇到无效输入返回零尺寸。
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        self.measure(input.constraints)
    }
    /// 分配解析后的 Slot 矩形；支持 Slot 的实现必须将此矩形保留为实际边界，
    /// 命中几何也必须与之保持一致。
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange(rect);
    }
    /// 根据父布局给出的矩形重新计算自身与子控件位置。
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    /// 分配父布局排列阶段产生的最终矩形；默认转交 `layout`。
    fn arrange(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    /// 声明此控件是否占据流式／网格布局中的位置。
    fn layout_participation(&self) -> LayoutParticipation {
        LayoutParticipation::Flow
    }
    /// 控件在画布上的实际矩形。
    fn bounds(&self) -> Rect;
    /// 布局、绘制、输入、焦点和语义共同读取的可见性。
    fn visibility(&self) -> WidgetVisibility {
        WidgetVisibility::Visible
    }
    /// 声明控件当前是否可响应用户交互。
    fn is_enabled(&self) -> bool {
        true
    }
    /// 将绘制命令写入渲染器。
    fn render(&self, renderer: &mut Renderer);
    /// Report a conservative paint envelope in the same coordinate system as `bounds`.
    /// Include all descendants, strokes and effects. Two inherited clips that agree
    /// inside the envelope must produce identical paint. Leave this unknown when
    /// the widget cannot establish that guarantee.
    fn surface_paint_bounds(&self, _font_scale: f32) -> Option<Rect> {
        None
    }
    /// Whether repainting this widget can change a descendant surface's paint
    /// independently of the descendant state and the renderer's tracked clip and transform.
    fn paint_affects_descendant_surfaces(&self) -> bool {
        true
    }
    /// 描述此控件拥有的可见 Portal／浮层；无浮层时返回 None。
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        None
    }
    /// 浮层可见的行内触发区域，使用所有者的保留坐标。
    /// Scene 按祖先命中边界平移和裁剪此矩形；按下该区域时保留弹层，
    /// 并沿真实子路径路由，不扩张弹层边界或改变指针阻断策略。
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        None
    }
    /// 此浮层模态焦点作用域允许的附加保留根；所有者子树始终包含在内。
    /// 只有可见的 `focus_scope` 浮层使用这些根，更高模态作用域替换整个允许集合；
    /// 拒绝位于另一可见模态作用域内部的外部根。
    /// 这些根影响焦点、键盘上下文、捕获有效性及辅助功能，
    /// 指针阻断仍按浮层描述符的边界处理。
    fn overlay_focus_roots(&self) -> &[WidgetId] {
        &[]
    }
    /// 应用全局 Overlay Manager 选定的关闭操作。
    /// 返回 `None` 表示此控件没有可关闭的浮层。
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        None
    }
    /// 绘制脱离行内布局的浮层部分；同时拥有行内内容的控件须单独实现 `render`。
    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render(renderer);
    }
    /// 提供用于定位浮层的场景视口，由 Scene 在布局后调用；
    /// 没有独立浮层内容的控件可保留默认空实现。
    fn prepare_overlay(&mut self, _viewport: Rect) {}
    /// 允许锚定弹层使用完整场景可用边界定位。坐标仍相对所有者，包含滚动平移；
    /// 此选项只影响弹层定位，不将整个控件改为 Portal。
    fn overlay_escapes_parent_clip(&self) -> bool {
        false
    }
    /// 在渲染器借用图集前声明此控件可见的图标请求。
    fn collect_icon_requests(&self, _collector: &mut crate::IconRequestCollector) {}
    /// 返回平台 IME 候选窗使用的逻辑像素光标矩形。
    fn ime_cursor_rect(&self) -> Option<Rect> {
        None
    }
    /// 控件当前是否需要重新生成几何。
    fn is_dirty(&self) -> bool;
    /// 报告此节点自身的失效级别，不包含后代；默认将脏状态视为 Layout。
    fn invalidation(&self) -> WidgetInvalidation {
        if self.is_dirty() {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    /// 渲染完成后清除脏标记。
    fn mark_clean(&mut self);
    /// 按绘制顺序访问活动的结构子节点。
    fn visit_children(&self, _visitor: &mut dyn FnMut(&dyn Widget)) {}
    /// 按绘制顺序访问活动的结构子节点。
    fn visit_children_mut(&mut self, _visitor: &mut dyn FnMut(&mut dyn Widget)) {}
    /// 访问所有拥有的子节点，包括非活动页面，供身份查找和保留状态维护使用。
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.visit_children(visitor);
    }
    /// [`Widget::visit_all_children`] 的可变访问形式；必须覆盖隐藏、折叠和非活动子树。
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_children_mut(visitor);
    }
    /// 此节点在没有新输入时仍需要下一帧，则返回 true。
    fn needs_frame(&self) -> bool {
        false
    }
    /// 声明此节点是否参与顺序键盘焦点导航。
    fn is_focusable(&self) -> bool {
        false
    }
    /// 声明控件参与指针聚焦与顺序焦点导航的方式。
    fn focus_policy(&self) -> FocusPolicy {
        if self.is_focusable() {
            FocusPolicy::Strong
        } else {
            FocusPolicy::None
        }
    }
    /// Tab 导航先按此稳定键排序，再按结构绘制顺序排序。
    fn tab_index(&self) -> i32 {
        0
    }
    /// 打开的浮层可接管键盘／文本命令，同时保留原文本编辑焦点。
    /// 仅考虑活动模态根内符合条件的浮层；焦点作用域所有者仍沿正常后代路径路由键盘。
    fn captures_overlay_keyboard(&self) -> bool {
        false
    }

    /// 声明激活动作时是否保留当前编辑焦点；
    /// 不禁用 Tab 导航或程序／辅助技术显式发起的 Focus。
    fn activation_focus_policy(&self) -> ActivationFocusPolicy {
        ActivationFocusPolicy::Default
    }

    /// `TargetPosition` 自身命中时判断是否保留焦点。坐标已还原到保留布局，后代目标沿原策略路由。
    fn preserves_pointer_focus_at(&self, _position: Vec2) -> bool {
        false
    }

    /// 声明此节点当前是否参与指针命中测试。
    fn hit_test_visible(&self) -> bool {
        true
    }
    /// 指定自身表面与后代的命中参与方式；仍须满足公共可见性和启用门禁。
    fn hit_test_behavior(&self) -> HitTestBehavior {
        HitTestBehavior::SelfAndChildren
    }
    /// 局部工具层可阻断禁用控件，同时不向其分发输入；
    /// 旧控件树保留原有穿透行为。
    fn blocks_disabled_descendants(&self) -> bool {
        false
    }
    /// Associate a form caption with this field. Containers and custom controls with their own
    /// naming contract decline by default; this never makes a label another focus target.
    fn set_field_label(&mut self, _label: crate::semantics::FieldLabel) -> bool {
        false
    }
    /// 返回此控件的平台无关辅助功能信息。
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::default()
    }
    /// 显式支持有预算的观察者；不能回退到会分配内存的旧 semantics 入口。
    /// 未接入的未知／自定义控件仍拒绝有界观察。
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Err(crate::SemanticsSnapshotError::UnsupportedWidget)
    }
    /// 按保留子节点顺序提供常数时间的结构槽索引；非活动槽可返回 None，
    /// 遍历前对每个槽计入预算。祖先可支持遍历而不公开自身语义；
    /// 返回 None 明确拒绝有界遍历。
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        None
    }
    /// 常数时间读取已校验索引的活动子槽；不分配完整子列表。
    fn bounded_semantics_child(&self, _index: usize) -> Option<&dyn Widget> {
        None
    }
    /// 有界子槽的可变访问形式，遵循相同索引与活动性约定。
    fn bounded_semantics_child_mut(&mut self, _index: usize) -> Option<&mut dyn Widget> {
        None
    }
    /// 为有界子槽提供附加裁剪，使用父级保留坐标（在 `children_translation` 之前）。
    /// 查询只读且为常数时间；None 不增加裁剪，空矩形表示子节点没有可见像素。
    /// 调用前须用 `bounded_semantics_child_count` 校验槽索引。
    /// 此方法不声明额外滚动视口，也不改变事件路由。
    fn bounded_semantics_child_clip(&self, _index: usize) -> Option<Rect> {
        None
    }
    /// 在给定预算内返回当前可观察的选择候选；不支持选择的控件默认返回空集合。
    fn bounded_select_options(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        Ok(Vec::new())
    }
    /// 返回此控件拥有的稳定虚拟行／页签／条目；
    /// Scene 另行加入保留子节点，此处不得重复列出。
    fn semantics_children(&self) -> Vec<super::state::SemanticsNode> {
        Vec::new()
    }
    /// 通过控件正常动作辅助入口执行已声明支持的语义命令；
    /// None 允许 Scene 回退到共享焦点／激活路由。
    fn perform_semantics_action(
        &mut self,
        _target: WidgetId,
        _action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        None
    }
    /// 可选的保留后代，在所有者语义操作后接收焦点；
    /// Scene 负责校验可见性、启用状态、祖先关系与焦点作用域。
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        None
    }
    /// 返回场景服务读取的公共状态，无需向具体控件类型转型。
    fn widget_state(&self) -> WidgetState {
        WidgetState {
            id: self.id(),
            bounds: self.bounds(),
            visibility: self.visibility(),
            layout_participation: self.layout_participation(),
            enabled: self.is_enabled(),
            hit_test_visible: self.hit_test_visible(),
            invalidation: self.invalidation(),
            focus_policy: self.focus_policy(),
            activation_focus_policy: self.activation_focus_policy(),
            tab_index: self.tab_index(),
            semantics: self.semantics(),
        }
    }
    /// 可选裁剪，限制节点中能够向子节点路由命中的区域。
    fn hit_test_children_clip(&self) -> Option<Rect> {
        None
    }
    /// 应用于后代绘制坐标的平移，不改变其保留布局几何；
    /// 滚动容器借此移动子树，无需重新测量或布局子节点。
    fn children_translation(&self) -> Vec2 {
        Vec2::ZERO
    }
    /// 允许节点自身装饰（分隔条、页签栏）在遍历子节点前优先取得命中。
    fn captures_pointer_before_children(&self, _position: Vec2) -> bool {
        false
    }
    /// 应用单个路由事件的归一状态，并产生控件无关的输出；
    /// 默认 `handle_event` 使用此适配入口，不构成独立的场景分发路径。
    fn apply_event_state(
        &mut self,
        _interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 推进动画与计时器，不为路由控件重放输入。
    fn update_frame(&mut self, _delta_seconds: f32, _motion_theme: MotionTheme) -> WidgetUpdate {
        WidgetUpdate::default()
    }
    /// 查询已排列控件是否可接收滚轮输入；此查询只读，
    /// 不得消费滚动量或改变滚动位置。
    fn accepts_wheel_input(&self) -> bool {
        false
    }
    /// 按位置判断仅占控件部分区域的装饰是否接收滚轮；
    /// 位置使用此控件排列后的坐标空间。
    fn accepts_wheel_input_at(&self, _position: Vec2) -> bool {
        self.accepts_wheel_input()
    }
    /// 尝试消费逻辑像素滚动增量；返回 true 表示已消费，由调用方据此决定是否继续向祖先传递。
    fn handle_scroll(&mut self, _delta: Vec2) -> bool {
        false
    }
    /// 只应用此控件自身拥有的运行主题角色，并保留显式样式覆盖；
    /// Scene 统一遍历完整保留树传播主题，此方法不递归普通子节点。
    fn apply_theme(&mut self, _theme: &Theme) {}
    /// 允许向下转型。
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// 通过共享归一化入口处理单个路由事件。默认实现在 Target 阶段
    /// 对 Down 请求捕获，对 Up／Cancel 请求释放；可转换的事件交给 `apply_event_state`。
    /// 自定义状态机须处理取消及失效，不得将捕获／释放请求误当作作品事务。
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }
}

/// 简化 `Box<dyn Widget>` 的类型别名。
pub type WidgetRef = Box<dyn Widget>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_constraints_normalize_and_constrain_each_axis() {
        let constraints = LayoutConstraints::new(Vec2::new(20.0, 10.0), Vec2::new(5.0, 40.0));
        assert_eq!(constraints.min, Vec2::new(20.0, 10.0));
        assert_eq!(constraints.max, Vec2::new(20.0, 40.0));
        assert_eq!(
            constraints.constrain(Vec2::new(100.0, 0.0)),
            Vec2::new(20.0, 10.0)
        );

        let tight = LayoutConstraints::tight(Vec2::new(64.0, 32.0));
        assert_eq!(tight.constrain(Vec2::ZERO), Vec2::new(64.0, 32.0));

        let inner = LayoutConstraints::new(Vec2::new(20.0, 12.0), Vec2::new(100.0, 80.0))
            .deflate(Vec2::new(8.0, 10.0));
        assert_eq!(inner.min, Vec2::new(4.0, 0.0));
        assert_eq!(inner.max, Vec2::new(84.0, 60.0));
        assert_eq!(
            constraints.constrain(Vec2::new(f32::NAN, f32::INFINITY)),
            constraints.min
        );
    }
}
