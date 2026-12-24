//! DockPanel 停靠项管理、分割器计算、拖拽与样式辅助方法实现。

use super::*;

impl DockPanel {
    pub fn new() -> Self {
        let mut panel = Self::with_style(DockPanelStyle::from_theme(&Theme::default()));
        panel.theme_managed = true;
        panel
    }

    /// 归一化显式停靠样式并创建空区域和分隔条状态。
    pub fn with_style(mut style: DockPanelStyle) -> Self {
        style.normalize_layout_metrics();
        Self {
            id: Uuid::new_v4(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            top: None,
            bottom: None,
            left: None,
            right: None,
            center: None,
            center_slot: None,
            padding_override: None,
            last_layout_error: None,
            splitters: Vec::new(),
            hovered_region: None,
            drag_state: None,
            dirty: true,
            layout_dirty: true,
            in_layout: false,
            theme_managed: false,
            declarative_managed: false,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn style(&self) -> &DockPanelStyle {
        &self.style
    }

    /// 取得显式停靠样式可变借用，退出主题托管并使布局失效。
    pub fn style_mut(&mut self) -> &mut DockPanelStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub(super) fn reset_splitter_interaction(&mut self) {
        // 替换或移除区域会使分隔条与拖动所有权失效。
        self.splitters.clear();
        self.hovered_region = None;
        self.drag_state = None;
    }

    /// 替换顶部区域及尺寸策略，退役可能引用旧区域的分隔条手势。
    pub fn set_top(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.top = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换底部区域及尺寸策略，退役旧分隔条索引和拖动所有权。
    pub fn set_bottom(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.bottom = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换左侧区域及尺寸策略，并请求重新布局。
    pub fn set_left(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.left = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 替换右侧区域及尺寸策略，并请求重新布局。
    pub fn set_right(&mut self, item: DockItem) -> WidgetId {
        self.reset_splitter_interaction();
        let id = item.widget.id();
        self.right = Some(DockChild::from_item(item));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    pub fn set_center<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.center_slot = None;
        self.center = Some(Box::new(widget));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 接管中心区域动态控件，替换后使区域分配和分隔条状态失效。
    pub fn set_center_widget(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.center_slot = None;
        self.center = Some(widget);
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 将子节点放入 Dock 区域，不改变区域自身的尺寸策略。
    pub fn set_item_with_slot(
        &mut self,
        region: DockRegion,
        item: DockItem,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        validate_dock_slot(item.widget.as_ref(), &slot)?;
        let id = match region {
            DockRegion::Top => self.set_top(item),
            DockRegion::Bottom => self.set_bottom(item),
            DockRegion::Left => self.set_left(item),
            DockRegion::Right => self.set_right(item),
            DockRegion::Center => self.set_center_widget(item.widget),
        };
        self.set_slot(id, slot)?;
        Ok(id)
    }

    /// 将中心控件与已校验父侧 Slot 一起安装，失败保留原区域。
    pub fn set_center_widget_with_slot(
        &mut self,
        widget: WidgetRef,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        validate_dock_slot(widget.as_ref(), &slot)?;
        let id = self.set_center_widget(widget);
        self.set_slot(id, slot)?;
        Ok(id)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&OverlaySlot> {
        for child in [&self.top, &self.bottom, &self.left, &self.right]
            .into_iter()
            .flatten()
        {
            if child.id() == id {
                return child
                    .slot
                    .as_ref()
                    .filter(|(owner, _)| *owner == id)
                    .map(|(_, slot)| slot);
            }
        }
        self.center.as_ref().filter(|child| child.id() == id)?;
        self.center_slot
            .as_ref()
            .filter(|(owner, _)| *owner == id)
            .map(|(_, slot)| slot)
    }

    /// 值非法或旧子节点不支持该策略时，保留此前 Slot。
    pub fn set_slot(&mut self, id: WidgetId, slot: OverlaySlot) -> Result<bool, LayoutError> {
        slot.validate()?;
        for child in [
            &mut self.top,
            &mut self.bottom,
            &mut self.left,
            &mut self.right,
        ]
        .into_iter()
        .flatten()
        {
            if child.id() == id {
                validate_dock_slot(child.widget.as_ref(), &slot)?;
                child.slot = Some((id, slot));
                self.layout_dirty = true;
                self.dirty = true;
                return Ok(true);
            }
        }
        if let Some(child) = &self.center
            && child.id() == id
        {
            validate_dock_slot(child.as_ref(), &slot)?;
            self.center_slot = Some((id, slot));
            self.layout_dirty = true;
            self.dirty = true;
            return Ok(true);
        }
        Ok(false)
    }

    /// 验证四边留白后使区域布局重新计算。
    pub fn set_padding(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.padding_override = Some(padding);
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    pub fn padding(&self) -> Insets {
        self.padding_override.unwrap_or(Insets {
            left: self.style.padding.x,
            right: self.style.padding.x,
            top: self.style.padding.y,
            bottom: self.style.padding.y,
        })
    }

    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_layout_error.as_ref()
    }

    /// 移出整个停靠区域并退役旧分隔条索引/拖动状态。
    pub fn remove(&mut self, region: DockRegion) -> Option<WidgetRef> {
        self.reset_splitter_interaction();
        self.dirty = true;
        self.layout_dirty = true;
        match region {
            DockRegion::Top => self.top.take().map(|child| child.widget),
            DockRegion::Bottom => self.bottom.take().map(|child| child.widget),
            DockRegion::Left => self.left.take().map(|child| child.widget),
            DockRegion::Right => self.right.take().map(|child| child.widget),
            DockRegion::Center => {
                self.center_slot = None;
                self.center.take()
            }
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        if let Some(child) = self.top.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.bottom.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.left.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.right.as_mut()
            && child.id() == id
        {
            return Some(child.widget_mut());
        }
        if let Some(child) = self.center.as_mut()
            && child.id() == id
        {
            return Some(child.as_mut());
        }
        None
    }

    pub fn top_mut(&mut self) -> Option<&mut WidgetRef> {
        self.top.as_mut().map(|child| &mut child.widget)
    }

    pub fn bottom_mut(&mut self) -> Option<&mut WidgetRef> {
        self.bottom.as_mut().map(|child| &mut child.widget)
    }

    pub fn left_mut(&mut self) -> Option<&mut WidgetRef> {
        self.left.as_mut().map(|child| &mut child.widget)
    }

    pub fn right_mut(&mut self) -> Option<&mut WidgetRef> {
        self.right.as_mut().map(|child| &mut child.widget)
    }

    pub fn center_mut(&mut self) -> Option<&mut WidgetRef> {
        self.center.as_mut()
    }

    pub fn top(&self) -> Option<&dyn Widget> {
        self.top.as_ref().map(|child| child.widget())
    }

    pub fn bottom(&self) -> Option<&dyn Widget> {
        self.bottom.as_ref().map(|child| child.widget())
    }

    pub fn left(&self) -> Option<&dyn Widget> {
        self.left.as_ref().map(|child| child.widget())
    }

    pub fn right(&self) -> Option<&dyn Widget> {
        self.right.as_ref().map(|child| child.widget())
    }

    /// 返回应用子节点 Slot 之前的最近区域分配。
    pub fn region_rect(&self, region: DockRegion) -> Option<Rect> {
        match region {
            DockRegion::Top => self.top.as_ref().map(|child| child.region_bounds),
            DockRegion::Bottom => self.bottom.as_ref().map(|child| child.region_bounds),
            DockRegion::Left => self.left.as_ref().map(|child| child.region_bounds),
            DockRegion::Right => self.right.as_ref().map(|child| child.region_bounds),
            DockRegion::Center => self.center.as_ref().map(|_| self.content_bounds),
        }
    }

    pub fn center(&self) -> Option<&dyn Widget> {
        self.center.as_ref().map(|child| child.as_ref())
    }

    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }

    pub(crate) fn hit_test_splitter(&self, position: Vec2) -> bool {
        self.splitter_at(position).is_some()
    }

    pub(super) fn splitter_at(&self, position: Vec2) -> Option<&Splitter> {
        self.splitters
            .iter()
            .find(|splitter| splitter.contains(position))
    }

    pub(super) fn splitter_for_region(&self, region: DockRegion) -> Option<&Splitter> {
        self.splitters
            .iter()
            .find(|splitter| splitter.region == region)
    }

    fn cursor_for_axis(axis: SplitterAxis) -> CursorIcon {
        match axis {
            SplitterAxis::Horizontal => CursorIcon::NsResize,
            SplitterAxis::Vertical => CursorIcon::EwResize,
        }
    }

    fn begin_drag(&mut self, region: DockRegion, axis: SplitterAxis, position: Vec2) -> bool {
        let Some(baseline_size) = self.current_size(region) else {
            return false;
        };
        let boundary = self.splitter_boundary_for_region(region);
        let grab_offset = match axis {
            SplitterAxis::Horizontal => position.y - boundary,
            SplitterAxis::Vertical => position.x - boundary,
        };
        self.hovered_region = Some(region);
        self.drag_state = Some(DragState {
            region,
            axis,
            grab_offset,
            baseline_size,
        });
        self.dirty = true;
        true
    }

    pub(super) fn cancel_drag(&mut self, relayout_now: bool) -> bool {
        let Some(drag) = self.drag_state.take() else {
            return false;
        };
        let restored = self.apply_splitter_delta(drag.region, drag.baseline_size, relayout_now);
        self.dirty = true;
        if restored {
            self.layout_dirty = true;
        }
        true
    }

    /// 处理由 `UiScene` 路由到 Target 阶段的指针与键盘取消事件。
    /// 仅在真正命中分隔条时捕获指针，且 `PointerLeave` 绝不打断已捕获的拖拽。
    pub(super) fn handle_target_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                if self.cancel_drag(false) {
                    ctx.release_pointer();
                    ctx.set_cursor_icon(CursorIcon::Default);
                    ctx.request_layout();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Cancel {
                    if self.cancel_drag(false) {
                        ctx.release_pointer();
                        ctx.set_cursor_icon(CursorIcon::Default);
                        ctx.request_layout();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }
                if pointer.kind == PointerEventKind::Leave {
                    // 拖拽捕获期间光标移出 DockPanel 或滑过子区域触发 Leave 时，
                    // 严禁丢失拖拽状态；仅在空闲悬停态清理高亮。
                    if self.drag_state.is_none() && self.hovered_region.take().is_some() {
                        self.dirty = true;
                        ctx.set_cursor_icon(CursorIcon::Default);
                        ctx.request_paint();
                    }
                    return;
                }
                if pointer.button != PointerButton::Primary {
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down => {
                        if let Some(splitter) = self.splitter_at(pointer.position) {
                            let region = splitter.region;
                            let axis = splitter.axis;
                            if self.begin_drag(region, axis, pointer.position) {
                                ctx.capture_pointer();
                                ctx.set_cursor_icon(Self::cursor_for_axis(axis));
                                ctx.request_paint();
                                ctx.stop_propagation();
                            }
                        }
                    }
                    PointerEventKind::Move => {
                        if let Some(drag) = self.drag_state {
                            let mut resized = None;
                            if let Some(target) = self.compute_drag_target(drag, pointer.position)
                                && self.apply_splitter_delta(drag.region, target, false)
                            {
                                self.dirty = true;
                                self.layout_dirty = true;
                                resized = self
                                    .current_size(drag.region)
                                    .map(|size| (drag.region, size));
                            }
                            if !pointer.pressed {
                                // 若鼠标在窗口外松开导致未收到 Up，Move(pressed=false) 收口释放。
                                self.drag_state = None;
                                self.hovered_region =
                                    self.splitter_at(pointer.position).map(|s| s.region);
                                self.dirty = true;
                                ctx.release_pointer();
                                ctx.set_cursor_icon(
                                    self.hovered_region
                                        .and_then(|r| self.splitter_for_region(r))
                                        .map(|s| Self::cursor_for_axis(s.axis))
                                        .unwrap_or(CursorIcon::Default),
                                );
                            } else {
                                ctx.set_cursor_icon(Self::cursor_for_axis(drag.axis));
                            }
                            if let Some((region, size)) = resized {
                                ctx.apply_widget_update(self.resized_update(
                                    Some(Self::cursor_for_axis(drag.axis)),
                                    Some((region, size)),
                                ));
                            } else {
                                ctx.request_paint();
                            }
                            ctx.stop_propagation();
                        } else {
                            let hit = self
                                .splitter_at(pointer.position)
                                .map(|s| (s.region, s.axis));
                            let next_hovered = hit.map(|(r, _)| r);
                            if next_hovered != self.hovered_region {
                                self.hovered_region = next_hovered;
                                self.dirty = true;
                                ctx.request_paint();
                            }
                            if let Some((_, axis)) = hit {
                                ctx.set_cursor_icon(Self::cursor_for_axis(axis));
                            }
                        }
                    }
                    PointerEventKind::Up => {
                        if let Some(drag) = self.drag_state.take() {
                            let mut resized = None;
                            if let Some(target) = self.compute_drag_target(drag, pointer.position)
                                && self.apply_splitter_delta(drag.region, target, false)
                            {
                                self.layout_dirty = true;
                                resized = self
                                    .current_size(drag.region)
                                    .map(|size| (drag.region, size));
                            }
                            self.hovered_region =
                                self.splitter_at(pointer.position).map(|s| s.region);
                            self.dirty = true;
                            ctx.release_pointer();
                            let cursor = self
                                .hovered_region
                                .and_then(|r| self.splitter_for_region(r))
                                .map(|s| Self::cursor_for_axis(s.axis))
                                .unwrap_or(CursorIcon::Default);
                            ctx.apply_widget_update(self.resized_update(Some(cursor), resized));
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    PointerEventKind::Enter
                    | PointerEventKind::Leave
                    | PointerEventKind::Cancel => {}
                }
            }
            _ => {}
        }
    }

    fn resized_update(
        &self,
        cursor_icon: Option<CursorIcon>,
        resized: Option<(DockRegion, f32)>,
    ) -> WidgetUpdate {
        let mut output = WidgetUpdate {
            cursor_icon,
            layout_requested: resized.is_some(),
            ..WidgetUpdate::default()
        };
        if let Some((region, size)) = resized {
            let ui_region = match region {
                DockRegion::Top => UiDockRegion::Top,
                DockRegion::Bottom => UiDockRegion::Bottom,
                DockRegion::Left => UiDockRegion::Left,
                DockRegion::Right => UiDockRegion::Right,
                DockRegion::Center => return output,
            };
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                    UiActionValue::DockSize {
                        region: ui_region,
                        size,
                    },
                ));
        }
        output
    }

    /// 推进停靠分隔条悬停和拖动（兼容直接单测/无场景驱动接口）；不提交项目作者修改。
    pub fn update_interaction(
        &mut self,
        pointer: Option<crate::widgets::widget::PointerState>,
    ) -> Option<crate::widgets::CursorIcon> {
        self.update_interaction_output(pointer).0
    }

    pub(super) fn update_interaction_output(
        &mut self,
        pointer: Option<crate::widgets::widget::PointerState>,
    ) -> (Option<CursorIcon>, Option<(DockRegion, f32)>) {
        let mut cursor = None;
        let mut resized = None;
        if let Some(pointer) = pointer {
            let hit = self
                .splitter_at(pointer.position)
                .map(|s| (s.region, s.axis));
            let hovered = hit.map(|(r, _)| r);
            if self.drag_state.is_none() && hovered != self.hovered_region {
                self.hovered_region = hovered;
                self.dirty = true;
            }

            if let Some(drag) = self.drag_state {
                cursor = Some(Self::cursor_for_axis(drag.axis));
            } else if let Some((_, axis)) = hit {
                cursor = Some(Self::cursor_for_axis(axis));
            }

            if pointer.pressed
                && self.drag_state.is_none()
                && let Some((region, axis)) = hit
            {
                self.begin_drag(region, axis, pointer.position);
                cursor = Some(Self::cursor_for_axis(axis));
            }

            if let Some(drag) = self.drag_state {
                let mut updated = false;
                if let Some(size) = self.compute_drag_target(drag, pointer.position) {
                    updated = self.apply_splitter_delta(drag.region, size, true);
                }
                if pointer.released {
                    self.drag_state = None;
                    self.hovered_region = hovered;
                }
                if updated {
                    self.dirty = true;
                    self.layout_dirty = true;
                    resized = self
                        .current_size(drag.region)
                        .map(|size| (drag.region, size));
                }
            }

            if pointer.released && self.drag_state.is_some() {
                self.drag_state = None;
                self.dirty = true;
            }
        } else {
            if self.hovered_region.is_some() {
                self.hovered_region = None;
                self.dirty = true;
            }
            if self.drag_state.is_some() {
                self.drag_state = None;
                self.dirty = true;
            }
        }

        (cursor, resized)
    }

    pub(super) fn current_size(&self, region: DockRegion) -> Option<f32> {
        match region {
            DockRegion::Top => self.top.as_ref().map(|child| child.current),
            DockRegion::Bottom => self.bottom.as_ref().map(|child| child.current),
            DockRegion::Left => self.left.as_ref().map(|child| child.current),
            DockRegion::Right => self.right.as_ref().map(|child| child.current),
            DockRegion::Center => None,
        }
    }

    pub(super) fn compute_drag_target(&self, drag: DragState, position: Vec2) -> Option<f32> {
        let value = match drag.axis {
            SplitterAxis::Horizontal => position.y - drag.grab_offset,
            SplitterAxis::Vertical => position.x - drag.grab_offset,
        };
        // 与 layout() 使用完全一致的 padding，消除存在 padding 时拖拽首帧坐标跳变。
        let padding = self.padding();
        Some(match drag.region {
            DockRegion::Top => value - self.bounds.min.y - padding.top,
            DockRegion::Bottom => self.bounds.max.y - value - padding.bottom,
            DockRegion::Left => value - self.bounds.min.x - padding.left,
            DockRegion::Right => self.bounds.max.x - value - padding.right,
            DockRegion::Center => return None,
        })
    }

    pub(super) fn apply_splitter_delta(
        &mut self,
        region: DockRegion,
        size: f32,
        relayout_now: bool,
    ) -> bool {
        let available = match region {
            DockRegion::Top => self.available_for_top(),
            DockRegion::Bottom => self.available_for_bottom(),
            DockRegion::Left => self.available_for_left(),
            DockRegion::Right => self.available_for_right(),
            DockRegion::Center => return false,
        };

        let changed = match region {
            DockRegion::Top => self
                .top
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Bottom => self
                .bottom
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Left => self
                .left
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Right => self
                .right
                .as_mut()
                .map(|child| child.set_current(size, available))
                .unwrap_or(false),
            DockRegion::Center => false,
        };

        if changed && relayout_now && !self.in_layout {
            let size = self.bounds.size();
            self.layout(self.bounds.min, size);
        }

        changed
    }

    pub(super) fn splitter_boundary_for_region(&self, region: DockRegion) -> f32 {
        match region {
            DockRegion::Top => self
                .top
                .as_ref()
                .map(|child| child.region_bounds.max.y)
                .unwrap_or(self.bounds.min.y),
            DockRegion::Bottom => self
                .bottom
                .as_ref()
                .map(|child| child.region_bounds.min.y)
                .unwrap_or(self.bounds.max.y),
            DockRegion::Left => self
                .left
                .as_ref()
                .map(|child| child.region_bounds.max.x)
                .unwrap_or(self.bounds.min.x),
            DockRegion::Right => self
                .right
                .as_ref()
                .map(|child| child.region_bounds.min.x)
                .unwrap_or(self.bounds.max.x),
            DockRegion::Center => 0.0,
        }
    }

    pub(super) fn available_for_top(&self) -> f32 {
        let mut total = (self.bounds.height() - self.padding().total().y).max(0.0);
        if let Some(child) = &self.bottom {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .top
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    pub(super) fn available_for_bottom(&self) -> f32 {
        let mut total = (self.bounds.height() - self.padding().total().y).max(0.0);
        if let Some(child) = &self.top {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .bottom
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    pub(super) fn available_for_left(&self) -> f32 {
        let mut total = (self.bounds.width() - self.padding().total().x).max(0.0);
        if let Some(child) = &self.right {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .left
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    pub(super) fn available_for_right(&self) -> f32 {
        let mut total = (self.bounds.width() - self.padding().total().x).max(0.0);
        if let Some(child) = &self.left {
            total -= child.current;
            if child.resizable {
                total -= self.style.splitter_size;
            }
        }
        if self
            .right
            .as_ref()
            .map(|child| child.resizable)
            .unwrap_or(false)
        {
            total -= self.style.splitter_size;
        }
        total.max(0.0)
    }

    pub(super) fn rebuild_splitters(&mut self, splitters: Vec<Splitter>) {
        if self.splitters.len() != splitters.len()
            || self.splitters.iter().zip(splitters.iter()).any(|(a, b)| {
                a.region != b.region || a.visual.min != b.visual.min || a.visual.max != b.visual.max
            })
        {
            self.splitters = splitters;
            self.dirty = true;
        } else {
            self.splitters = splitters;
        }
    }
}

impl DockPanel {
    #[cfg(test)]
    pub(super) fn apply_event_state_impl(&mut self, interaction: EventState) -> WidgetUpdate {
        let (cursor_icon, resized) = self.update_interaction_output(interaction.pointer);
        self.resized_update(cursor_icon, resized)
    }

    /// 仅在悬停或拖拽激活时绘制居中的圆角胶囊握柄，静止态保持干净发丝线。
    pub(super) fn render_splitter_pill(
        &self,
        renderer: &mut Renderer,
        rect: Rect,
        axis: SplitterAxis,
        active: bool,
    ) {
        let length = match axis {
            SplitterAxis::Horizontal => (rect.width() * 0.16).clamp(18.0, 36.0).min(rect.width()),
            SplitterAxis::Vertical => (rect.height() * 0.16).clamp(18.0, 36.0).min(rect.height()),
        };
        if length < 8.0 {
            return;
        }
        let thickness = if active { 2.0 } else { 1.5 };
        let center = (rect.min + rect.max) * 0.5;
        let size = match axis {
            SplitterAxis::Horizontal => Vec2::new(length, thickness),
            SplitterAxis::Vertical => Vec2::new(thickness, length),
        };
        let pill = Rect::from_center_size(center, size);
        let pill_color =
            Color32::from_rgba_unmultiplied(255, 255, 255, if active { 215 } else { 155 });
        renderer.draw_rounded_rect(pill, thickness * 0.5, Some(pill_color), None);
    }

    pub(super) fn splitter_highlight_rect(&self, splitter: &Splitter) -> Rect {
        let center = (splitter.visual.min + splitter.visual.max) * 0.5;
        let highlight_size = self
            .style
            .splitter_highlight_size
            .max(self.style.splitter_size)
            .max(2.0);
        let size = match splitter.axis {
            SplitterAxis::Horizontal => Vec2::new(splitter.visual.width(), highlight_size),
            SplitterAxis::Vertical => Vec2::new(highlight_size, splitter.visual.height()),
        };
        Rect::from_center_size(center, size)
    }
}

impl DockPanel {
    pub(super) fn apply_resolved_style(&mut self, style: DockPanelStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: DockPanelStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DockPanelStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.container.border_width == other.container.border_width
            && self.container.corner_radii == other.container.corner_radii
            && self.padding == other.padding
            && self.splitter_size == other.splitter_size
            && self.splitter_highlight_size == other.splitter_highlight_size
            && self.splitter_hit_extend == other.splitter_hit_extend
    }
}

impl DockPanel {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
