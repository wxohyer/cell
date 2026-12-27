//! 可拖动、可调整大小的窗口控件。

use math::{Rect, Vec2};
use uuid::Uuid;

use super::widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate};
use crate::layout::{Panel, PanelStyle};
use crate::renderer::Renderer;
use crate::motion::MotionTheme;
use crate::style::Theme;

mod interaction;
mod layout;
mod render;
mod state;

use layout::{icon_rect, nonnegative_size, rect_contains};
use state::{
    GestureState, ResizeEdges, WindowChromeBounds, WindowChromeInteraction, WindowGeometry,
    WindowModel, WindowSurfaceMotion,
};
pub use state::{WindowEvent, WindowStyle};

// 最大化／还原走正式图标库 key；折叠 chevron 与关闭 X 手绘，
// 不强制基础 EUI 加载可选的内置 SVG 图标包。
const MAXIMIZE_ICON: crate::IconRef = crate::IconRef::from_static("cell/navigation/fullscreen");
const RESTORE_ICON: crate::IconRef = crate::IconRef::from_static("cell/navigation/fit-view");

/// 拥有标题装饰、内容 Panel 及移动／缩放／折叠／最大化状态的浮动窗口；保留内容身份并向宿主报告操作结果。
pub struct Window {
    id: WidgetId,
    maximize_button_id: WidgetId,
    close_button_id: WidgetId,
    model: WindowModel,
    geometry: WindowGeometry,
    style: WindowStyle,
    chrome_interaction: WindowChromeInteraction,
    gesture: GestureState,
    pointer_down: bool,
    motion_theme: MotionTheme,
    surface_motion: WindowSurfaceMotion,
}

impl Window {
    /// 创建主题管理且打开的浮动窗口，内容由内部 Panel 保留，默认允许折叠、关闭和缩放。
    pub fn new(title: impl Into<String>) -> Self {
        Self::themed(
            title.into(),
            WindowStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(title: impl Into<String>, style: WindowStyle) -> Self {
        Self::themed(title.into(), style, false)
    }

    fn themed(title: String, style: WindowStyle, theme_managed: bool) -> Self {
        // 内容 Panel 只做滚动与布局容器，不自带表面：单表面窗口里
        // 再套一层 surface＋边框＋阴影正是旧版「窗中窗」的来源。
        // 留边由 WindowStyle::content_padding 统一给出，Panel padding 归零。
        let mut content_style = PanelStyle::from_theme(&Theme::default());
        content_style.background = None;
        content_style.border_color = None;
        content_style.border_width = 0.0;
        content_style.shadow = None;
        let mut content = Panel::with_style(content_style);
        content.set_padding(0.0);
        content.set_spacing(8.0);

        let mut window = Self {
            id: Uuid::new_v4(),
            maximize_button_id: Uuid::new_v4(),
            close_button_id: Uuid::new_v4(),
            model: WindowModel {
                title,
                subtitle: String::new(),
                title_icon: None,
                content,
                open: true,
                collapsed: false,
                title_bar: true,
                closable: true,
                maximizable: false,
                maximized: false,
                collapsible: true,
                resizable: true,
                constrain_to_parent: false,
                allow_hscroll: false,
                allow_vscroll: true,
                theme_managed,
                dirty: true,
            },
            geometry: WindowGeometry {
                position: Vec2::ZERO,
                world_position: Vec2::ZERO,
                size: Vec2::new(320.0, 260.0),
                min_size: Vec2::new(220.0, 140.0),
                normal_geometry: None,
                has_parent_layout: false,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                parent_origin: Vec2::ZERO,
                chrome_bounds: WindowChromeBounds::default(),
            },
            style,
            chrome_interaction: WindowChromeInteraction::default(),
            gesture: GestureState::Idle,
            pointer_down: false,
            motion_theme: MotionTheme::default(),
            surface_motion: WindowSurfaceMotion::default(),
        };
        window.recalculate_bounds();
        window
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// 返回当前标题文本。
    pub fn title(&self) -> &str {
        &self.model.title
    }

    /// 静默替换标题；变化标脏，不发出窗口操作 Action。
    pub fn set_title(&mut self, title: impl Into<String>) {
        let new_title = title.into();
        if self.model.title != new_title {
            self.model.title = new_title;
            self.model.dirty = true;
        }
    }

    /// 返回当前副标题文本。
    pub fn subtitle(&self) -> &str {
        &self.model.subtitle
    }

    /// 静默替换副标题；变化标脏，不发出窗口操作 Action。
    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        let subtitle = subtitle.into();
        if self.model.subtitle != subtitle {
            self.model.subtitle = subtitle;
            self.model.dirty = true;
        }
    }

    /// 静默替换标题图标并重算装饰几何，变化标脏。
    pub fn set_title_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.model.title_icon != icon {
            self.model.title_icon = icon;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 显式启用标题栏最大化／还原按钮；其他窗口保持原有装饰。
    pub fn set_maximizable(&mut self, enabled: bool) {
        if self.model.maximizable != enabled {
            if !enabled {
                self.set_maximized(false);
            }
            self.model.maximizable = enabled;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.maximize_hovered = false;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 查询窗口是否最大化。
    pub fn is_maximized(&self) -> bool {
        self.model.maximized
    }

    /// 在最近排列的宿主范围内最大化，保留原内容对象。
    /// 可在首次布局前调用，几何在布局阶段解析。
    pub fn set_maximized(&mut self, maximized: bool) {
        if !self.model.maximizable || self.model.maximized == maximized {
            return;
        }
        self.model.maximized = maximized;
        self.surface_motion.wake();
        self.gesture = GestureState::Idle;
        self.chrome_interaction.hover_edges = ResizeEdges::default();
        self.chrome_interaction.resize_hovered = false;
        if maximized {
            self.geometry.normal_geometry = Some((self.geometry.position, self.geometry.size));
            self.model.collapsed = false;
            if self.geometry.has_parent_layout {
                self.geometry.position = Vec2::ZERO;
                self.geometry.size = nonnegative_size(self.geometry.chrome_bounds.parent.size());
            }
        } else if let Some((position, size)) = self.geometry.normal_geometry.take() {
            self.geometry.position = position;
            self.geometry.size = size;
            if self.geometry.has_parent_layout {
                self.clamp_geometry_to_parent();
            }
        }
        self.recalculate_bounds();
        self.model.dirty = true;
    }

    /// 返回最大化／还原按钮的布局边界。
    pub fn maximize_button_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.maximize_button
    }

    /// 返回当前窗口底板使用的 `SurfaceStyle`。
    pub fn surface_style(&self) -> crate::widgets::surface::SurfaceStyle {
        self.style.surface
    }

    /// 显式定制窗口的 `Surface` 底板材质，同时关闭默认主题覆盖。
    pub fn set_surface_style(&mut self, surface: crate::widgets::surface::SurfaceStyle) {
        self.style.surface = surface;
        self.model.theme_managed = false;
        self.model.dirty = true;
    }

    pub fn style(&self) -> &WindowStyle {
        &self.style
    }

    /// 取得样式的可变引用并停止默认主题接管；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut WindowStyle {
        self.model.theme_managed = false;
        self.model.dirty = true;
        &mut self.style
    }

    /// 静默设置相对父区域的位置并重算边界；最大化期间只更新还原位置。
    pub fn set_position(&mut self, position: Vec2) {
        if self.model.maximized {
            if let Some((normal_position, _)) = &mut self.geometry.normal_geometry {
                *normal_position = position;
            }
            return;
        }
        if (self.geometry.position - position).length_squared() > f32::EPSILON {
            self.geometry.position = position;
            self.geometry.world_position = self.geometry.parent_origin + self.geometry.position;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 返回相对父区域的位置。
    pub fn position(&self) -> Vec2 {
        self.geometry.position
    }

    /// 静默设置尺寸并服从最小尺寸及已启用的父区域约束；最大化期间只更新还原尺寸。
    pub fn set_size(&mut self, size: Vec2) {
        if self.model.maximized {
            if let Some((_, normal_size)) = &mut self.geometry.normal_geometry {
                *normal_size = Vec2::new(
                    size.x.max(self.geometry.min_size.x),
                    size.y.max(self.geometry.min_size.y),
                );
            }
            return;
        }
        let mut new_size = Vec2::new(
            size.x.max(self.geometry.min_size.x),
            size.y.max(self.geometry.min_size.y),
        );
        if (self.geometry.size - new_size).length_squared() > f32::EPSILON {
            if self.model.constrain_to_parent {
                let available =
                    self.geometry.chrome_bounds.parent.max - self.geometry.world_position;
                new_size.x = new_size.x.min(available.x.max(self.geometry.min_size.x));
                new_size.y = new_size.y.min(available.y.max(self.geometry.min_size.y));
            }
            self.geometry.size = new_size;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    pub fn size(&self) -> Vec2 {
        self.geometry.size
    }

    /// 更新最小尺寸并重新应用当前或还原尺寸，不发出用户缩放结果。
    pub fn set_min_size(&mut self, min_size: Vec2) {
        self.geometry.min_size = min_size;
        let normal_size = self
            .geometry
            .normal_geometry
            .map_or(self.geometry.size, |(_, size)| size);
        self.set_size(normal_size);
    }

    /// 查询当前打开状态。
    pub fn is_open(&self) -> bool {
        self.model.open
    }

    /// 静默开关窗口可见状态并标脏，不发出用户 Closed Action。
    pub fn set_open(&mut self, open: bool) {
        if self.model.open != open {
            self.model.open = open;
            if open {
                self.surface_motion.trigger_open(self.motion_theme);
            } else {
                self.surface_motion.reset_closed();
            }
            self.model.dirty = true;
        }
    }

    /// 查询窗口当前是否折叠。
    pub fn is_collapsed(&self) -> bool {
        self.model.collapsed
    }

    /// 静默投影折叠状态并重算边界；最大化时忽略折叠请求。
    pub fn set_collapsed(&mut self, collapsed: bool) {
        if self.model.maximized && collapsed {
            return;
        }
        if self.model.collapsed != collapsed {
            self.model.collapsed = collapsed;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 切换标题栏并重算边界；关闭标题栏时终止移动手势。
    pub fn set_title_bar(&mut self, enabled: bool) {
        if self.model.title_bar != enabled {
            self.model.title_bar = enabled;
            if !enabled && matches!(self.gesture, GestureState::Dragging { .. }) {
                self.gesture = GestureState::Idle;
            }
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 配置关闭按钮并清除其按压状态，变化重算装饰边界。
    pub fn set_closable(&mut self, closable: bool) {
        if self.model.closable != closable {
            self.model.closable = closable;
            self.chrome_interaction.close_pressed = false;
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 配置折叠能力；禁用时同时展开并重算边界。
    pub fn set_collapsible(&mut self, collapsible: bool) {
        if self.model.collapsible != collapsible {
            self.model.collapsible = collapsible;
            if !collapsible {
                self.model.collapsed = false;
            }
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 配置缩放能力；禁用时结束缩放并清空活动边，变化重算边界。
    pub fn set_resizable(&mut self, resizable: bool) {
        if self.model.resizable != resizable {
            self.model.resizable = resizable;
            if !resizable && self.gesture.is_resizing() {
                self.gesture = GestureState::Idle;
            }
            self.recalculate_bounds();
            self.model.dirty = true;
        }
    }

    /// 配置后续几何更新是否受父区域约束；变化仅标脏，不立即钳制现有几何。
    pub fn set_constrain_to_parent(&mut self, constrain: bool) {
        if self.model.constrain_to_parent != constrain {
            self.model.constrain_to_parent = constrain;
            self.model.dirty = true;
        }
    }

    /// 配置内容 Panel 的水平滚动能力，变化标脏并在后续布局同步。
    pub fn set_horizontal_scroll(&mut self, enabled: bool) {
        if self.model.allow_hscroll != enabled {
            self.model.allow_hscroll = enabled;
            self.model.dirty = true;
        }
    }

    /// 配置内容 Panel 的垂直滚动能力，变化标脏并在后续布局同步。
    pub fn set_vertical_scroll(&mut self, enabled: bool) {
        if self.model.allow_vscroll != enabled {
            self.model.allow_vscroll = enabled;
            self.model.dirty = true;
        }
    }

    pub fn content(&self) -> &Panel {
        &self.model.content
    }

    /// 取得保留内容 Panel 的可变引用；本方法自身不标脏，实际变更由 Panel 的失效协议报告。
    pub fn content_mut(&mut self) -> &mut Panel {
        &mut self.model.content
    }

    /// 返回当前标题栏边界。
    pub fn title_bar_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.title_bar
    }

    /// 返回当前折叠按钮边界。
    pub fn collapse_button_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.collapse_button
    }

    /// 返回当前关闭按钮边界。
    pub fn close_button_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.close_button
    }

    /// 返回已排列内容区域。
    pub fn content_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.content
    }

    /// 返回当前右下缩放手柄边界。
    pub fn resize_handle_bounds(&self) -> Rect {
        self.geometry.chrome_bounds.resize_handle
    }
}

impl Widget for Window {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        self.handle_window_event(ctx, event);
    }

    fn preferred_size(&self) -> Vec2 {
        if self.model.collapsed {
            Vec2::new(self.geometry.size.x, self.style.title_bar_height)
        } else {
            self.geometry.size
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_window(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.geometry.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_window(renderer);
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.model.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.model.dirty = false;
        if self.model.open && !self.model.collapsed {
            self.model.content.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.model.open && !self.model.collapsed {
            visitor(&self.model.content);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.model.open && !self.model.collapsed {
            visitor(&mut self.model.content);
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.motion_theme = theme.motion;
        if self.model.theme_managed {
            self.style = WindowStyle::from_theme(theme);
            self.model.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            layout_participation: crate::widgets::widget::LayoutParticipation::Overlay,
            visibility: {
                if self.model.open {
                    crate::widgets::widget::WidgetVisibility::Visible
                } else {
                    crate::widgets::widget::WidgetVisibility::Collapsed
                }
            },
            hit_test_visible: self.is_open(),
            needs_frame: self.model.open && !self.surface_motion.is_sleeping(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Window {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.model
            .open
            .then_some(super::overlay::OverlayDescriptor {
                kind: super::overlay::OverlayKind::Window,
                bounds: self.geometry.bounds,
                pointer_policy: super::overlay::OverlayPointerPolicy::BlockWithin,
                dismiss_policy: super::overlay::OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: true,
                creates_stacking_context: true,
            })
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Window {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Dialog,
            label: Some(self.model.title.clone()),
            expanded: Some(!self.model.collapsed),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Dialog,
            label: Some(budget.copy_text(&self.model.title)?),
            expanded: Some(!self.model.collapsed),
            ..Default::default()
        })
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.model.open || !self.model.title_bar {
            return Vec::new();
        }
        let mut children = Vec::with_capacity(2);
        for (id, bounds, label, enabled) in [
            (
                self.maximize_button_id,
                self.geometry.chrome_bounds.maximize_button,
                if self.model.maximized {
                    "还原"
                } else {
                    "最大化"
                },
                self.model.maximizable,
            ),
            (
                self.close_button_id,
                self.geometry.chrome_bounds.close_button,
                "关闭",
                self.model.closable,
            ),
        ] {
            if enabled {
                children.push(crate::SemanticsNode {
                    id,
                    owner: self.id,
                    bounds,
                    enabled: true,
                    clips_children: false,
                    focused: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(label.into()),
                        actions: vec![crate::SemanticsActionKind::Activate],
                        ..Default::default()
                    },
                    children: Vec::new(),
                });
            }
        }
        children
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.model.open || !self.model.title_bar || *action != crate::SemanticsAction::Activate
        {
            return None;
        }
        let mut event = WindowEvent::default();
        if target == self.maximize_button_id && self.model.maximizable {
            let before_position = self.geometry.position;
            let before_size = self.geometry.size;
            self.set_maximized(!self.model.maximized);
            event.maximized = Some(self.model.maximized);
            event.resized = self.geometry.size != before_size;
            event.moved = self.geometry.position != before_position;
        } else if target == self.close_button_id && self.model.closable {
            self.set_open(false);
            self.gesture = GestureState::Idle;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.close_pressed = false;
            event.closed = true;
        } else {
            return None;
        }
        Some(self.update_from_window_event(event))
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.model.open && !self.model.collapsed))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 && self.model.open && !self.model.collapsed {
            Some(&self.model.content)
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 && self.model.open && !self.model.collapsed {
            Some(&mut self.model.content)
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Window {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if !self.model.open || !self.model.title_bar {
            return;
        }
        if let Some(icon) = &self.model.title_icon {
            collector.request(icon, self.geometry.chrome_bounds.title_icon);
        }
        if self.model.maximizable {
            let icon = if self.model.maximized {
                RESTORE_ICON
            } else {
                MAXIMIZE_ICON
            };
            collector.request(
                &icon,
                icon_rect(self.geometry.chrome_bounds.maximize_button),
            );
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.model.content);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.model.content);
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.geometry.chrome_bounds.content)
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        // 紧凑内容留边允许子控件延伸到缩放手柄处。后代命中前只预留真实窗口装饰区域；
        // 内容点击须保留正常 Target，不能启动窗口手势。
        self.model.open
            && (self.hit_test_resize(position).any()
                || (self.model.title_bar
                    && rect_contains(self.geometry.chrome_bounds.title_bar, position)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiActionKind;

    #[test]
    fn constrained_window_shrinks_with_host_and_keeps_close_control_accessible() {
        let mut window = Window::new("viewport constrained");
        window.set_constrain_to_parent(true);
        window.set_size(Vec2::new(900., 700.));
        window.set_position(Vec2::new(500., 500.));
        let origin = Vec2::new(24., 35.);
        for viewport in [Vec2::new(420., 260.), Vec2::new(160., 100.)] {
            window.layout(origin, viewport);
            assert!(window.bounds().min.x >= origin.x && window.bounds().min.y >= origin.y);
            assert!(
                window.bounds().max.x <= origin.x + viewport.x
                    && window.bounds().max.y <= origin.y + viewport.y
            );
            let close = window.close_button_bounds();
            assert!(close.width() > 0. && close.height() > 0.);
            assert!(close.min.x >= origin.x && close.min.y >= origin.y);
            assert!(close.max.x <= origin.x + viewport.x && close.max.y <= origin.y + viewport.y);
            assert!(window.content_bounds().width() > 0. && window.content_bounds().height() > 0.);
        }
        window.layout(origin, Vec2::new(640., 480.));
        window.set_size(Vec2::new(500., 300.));
        window.layout(origin, Vec2::new(640., 480.));
        assert_eq!(window.size(), Vec2::new(500., 300.));
    }

    #[test]
    fn position_remains_relative_to_parent_after_layout() {
        let mut window = Window::new("test");
        let relative = Vec2::new(24.0, 36.0);
        let parent_origin = Vec2::new(100.0, 80.0);
        window.set_position(relative);

        window.layout(parent_origin, Vec2::new(640.0, 480.0));

        assert_eq!(window.position(), relative);
        assert_eq!(window.bounds().min, parent_origin + relative);
    }
    fn pointer(
        scene: &mut crate::UiScene,
        position: Vec2,
        down: bool,
        pressed: bool,
        released: bool,
    ) -> crate::UiFrame {
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                pointer: Some(super::super::widget::PointerState {
                    position,
                    pressed: down,
                    released,
                }),
                pointer_pressed: pressed,
                ..Default::default()
            },
        )
    }
    fn routed_window() -> (crate::UiScene, WidgetId) {
        let mut window = Window::new("captured resize");
        window.set_position(Vec2::new(40., 30.));
        window.set_size(Vec2::new(260., 180.));
        window.set_min_size(Vec2::new(100., 80.));
        window.set_constrain_to_parent(true);
        let id = window.id();
        let mut scene = crate::UiScene::from_boxed(Box::new(window));
        scene.update(Vec2::new(800., 600.), Default::default());
        (scene, id)
    }
    fn corner(scene: &crate::UiScene, id: WidgetId) -> Vec2 {
        scene
            .with_widget(id, |widget| {
                let bounds = widget
                    .as_any()
                    .downcast_ref::<Window>()
                    .unwrap()
                    .resize_handle_bounds();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap()
    }
    fn size(scene: &crate::UiScene, id: WidgetId) -> Vec2 {
        scene
            .with_widget(id, |widget| {
                widget.as_any().downcast_ref::<Window>().unwrap().size()
            })
            .unwrap()
    }
    #[test]
    fn routed_shrink_then_outward_expand_keeps_capture_across_pointer_leave() {
        let (mut scene, id) = routed_window();
        let original = size(&scene, id);
        let start = corner(&scene, id);
        assert_eq!(scene.hit_test_widget(start), Some(id));
        pointer(&mut scene, start, true, true, false);
        let end = start - Vec2::new(40., 30.);
        assert!(
            pointer(&mut scene, end, true, false, false)
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        pointer(&mut scene, end, false, false, true);
        let shrunk = size(&scene, id);
        assert!(shrunk.x < original.x && shrunk.y < original.y);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(25., 20.);
        // 捕获的 Move 到来前，实际指针已位于原 Window 外。
        assert_ne!(scene.hit_test_widget(end), Some(id));
        assert!(
            pointer(&mut scene, end, true, false, false)
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        pointer(&mut scene, end, false, false, true);
        let grown = size(&scene, id);
        assert!(grown.x > shrunk.x && grown.y > shrunk.y);
        scene.with_widget(id, |widget| {
            let window = widget.as_any().downcast_ref::<Window>().unwrap();
            assert!(!window.gesture.is_active() && !window.pointer_down);
        });
    }
    #[test]
    fn routed_window_geometry_rearranges_content_immediately_and_idle_stays_clean() {
        let (mut scene, id) = routed_window();
        let assert_content =
            |scene: &crate::UiScene| {
                scene.with_widget(id, |widget| {
                let window = widget.as_any().downcast_ref::<Window>().unwrap();
                assert_eq!(window.content().bounds(), window.content_bounds(),
                    "routed geometry must arrange the actual child viewport in the same frame");
            }).unwrap();
            };
        assert_content(&scene);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start - Vec2::new(40., 30.);
        let resized = pointer(&mut scene, end, true, false, false);
        assert!(
            resized
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        assert!(resized.timings.layout_passes > 0);
        assert_content(&scene);
        pointer(&mut scene, end, false, false, true);
        let title = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Window>()
                    .unwrap()
                    .title_bar_bounds()
            })
            .unwrap();
        let start = title.min + Vec2::new(80., 12.);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(25., 20.);
        let moved = pointer(&mut scene, end, true, false, false);
        assert!(
            moved
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Moved)
        );
        assert!(moved.timings.layout_passes > 0);
        assert_content(&scene);
        pointer(&mut scene, end, false, false, true);
        scene.update(Vec2::new(800., 600.), Default::default());
        let idle = scene.update(Vec2::new(800., 600.), Default::default());
        assert_eq!(
            idle.timings.layout_passes, 0,
            "an unchanged window must not relayout every frame"
        );
    }
    #[test]
    fn routed_capture_cancellation_ends_resize_and_a_new_gesture_can_start() {
        let (mut scene, id) = routed_window();
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        scene.with_widget(id, |widget| {
            let window = widget.as_any().downcast_ref::<Window>().unwrap();
            assert!(!window.gesture.is_active() && !window.pointer_down);
        });
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        );
        let before = size(&scene, id);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(15., 10.);
        pointer(&mut scene, end, true, false, false);
        pointer(&mut scene, end, false, false, true);
        let after = size(&scene, id);
        assert!(after.x > before.x && after.y > before.y);
    }

    #[test]
    fn opening_window_keeps_surface_opaque_on_frame_zero_and_syncs_custom_style() {
        let mut win = Window::new("Custom Floating");
        win.set_open(false);
        win.set_open(true);
        let inst = win.build_surface_instance();
        assert!(
            inst.concentric_cfg[3] >= 0.99,
            "Surface opacity_mul must stay >= 0.99 on Frame 0 after set_open(true), got {}",
            inst.concentric_cfg[3]
        );
        assert!(
            !win.surface_motion.is_sleeping(),
            "non-reduced open should still wake elevation settle motion"
        );

        // Mutating style.background / style.border_color directly (legacy callers) must propagate to SurfaceInstance.
        let custom = win.style_mut();
        custom.background = math::Color32::from_rgb(24, 30, 38);
        custom.border_color = math::Color32::from_rgb(73, 91, 110);
        custom.border_width = 1.5;
        let dark_inst = win.build_surface_instance();
        assert!(
            (dark_inst.fill_color[0] - 24.0 / 255.0).abs() < 0.01
                && (dark_inst.fill_color[1] - 30.0 / 255.0).abs() < 0.01
                && (dark_inst.fill_color[2] - 38.0 / 255.0).abs() < 0.01,
            "customized background must sync to SurfaceInstance fill_color: {:?}",
            dark_inst.fill_color
        );
        assert!(
            (dark_inst.shape_cfg[1] - 1.5).abs() < 0.01,
            "customized border_width must sync to SurfaceInstance stroke width: {}",
            dark_inst.shape_cfg[1]
        );
        assert_eq!(
            dark_inst.bg_ambient[3], 0.0,
            "dark custom background must flip shadow is_light_theme to 0.0"
        );
    }
}
