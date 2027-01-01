use super::*;

/// 嵌入式逐事务过滤回调：参数为事务序号与场景，返回 `false` 表示跳过该事务。
pub(super) type UiTransactionFilter<'a> = dyn FnMut(usize, &mut UiScene) -> bool + 'a;

impl UiScene {
    /// 根据输入状态驱动控件交互并输出渲染结果
    pub fn update(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        self.update_with_paint_mode(size, input, false)
    }

    /// Update layout and platform state for a scene painted by its embedding renderer.
    /// With delegated surface paint, the returned mesh is empty. `mesh_changed`
    /// reports whether the embedding renderer needs to observe a visual update.
    /// A later ordinary update or render rebuilds the standalone mesh on demand.
    pub fn update_for_embedded_paint(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        self.update_with_paint_mode(size, input, self.surfaces.paint_delegated())
    }

    fn update_with_paint_mode(&mut self, size: Vec2, input: UiInput, defer_paint: bool) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        let mut frame = self.update_transactions_with_paint_mode(
            size,
            vec![UiInputTransaction {
                pointer_move: false,
                accessibility: None,
                input,
                focus: None,
                semantic: None,
            }],
            delta_seconds,
            defer_paint,
            None,
            None,
        );
        if defer_paint {
            frame.mesh = SharedUiMesh::default();
        }
        frame
    }

    /// 向嵌入场景传递一个已归一化的语义事件。
    /// 指针和窗口状态仍经普通输入事务处理。
    pub fn update_with_event(&mut self, size: Vec2, input: UiInput, event: UiEventKind) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                pointer_move: false,
                accessibility: None,
                input,
                focus: None,
                semantic: Some(vec![event]),
            }],
            delta_seconds,
        )
    }

    /// 通过与 UiRuntime 相同的焦点、滚动和保序输入事务路径分发辅助技术动作。
    /// 嵌入场景仍拥有自身控件。
    pub fn update_with_semantics_action(
        &mut self,
        size: Vec2,
        input: UiInput,
        request: crate::SemanticsActionRequest,
    ) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                pointer_move: false,
                input,
                focus: None,
                semantic: None,
                accessibility: Some(crate::semantics::QueuedSemanticsAction::plain(request)),
            }],
            delta_seconds,
        )
    }

    /// 按顺序消费同批输入事务，每次交互后落定路由几何，最后推进一次动画并生成帧。
    /// 字体候选无法准备时拒绝余下交互，避免用失败文本几何处理输入。
    pub(crate) fn update_transactions(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
    ) -> UiFrame {
        self.update_transactions_with_paint_mode(size, inputs, delta_seconds, false, None, None)
    }

    pub(crate) fn update_transactions_with_paint_mode(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
        defer_paint: bool,
        before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
        filter: Option<&mut UiTransactionFilter<'_>>,
    ) -> UiFrame {
        let font = self.resources.font.clone();
        let tooltip_warmup = Rc::clone(&self.tooltip_last_close);
        crate::widgets::tooltip::with_tooltip_warmup(&tooltip_warmup, || {
            crate::widgets::widget::with_font_measurement_context(&font, || {
                self.update_transactions_inner(
                    size,
                    inputs,
                    delta_seconds,
                    defer_paint,
                    before_pointer_press,
                    filter,
                )
            })
        })
    }
    fn update_transactions_inner(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
        defer_paint: bool,
        mut before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
        mut filter: Option<&mut UiTransactionFilter<'_>>,
    ) -> UiFrame {
        if self.resources.font.borrow().last_error().is_some() {
            return self.reject_unpresentable_transactions(&inputs);
        }
        self.refresh_resource_dirtiness();
        self.dirty |= !defer_paint && self.local_paint_deferred;
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        // 宿主在响应菜单动作后可以先 render，再以静止指针进入下一帧。
        // render 清理了绘制脏位，但不能吞掉只由输入事务消费的焦点请求。
        let idle_input = !self.has_pending_focus()
            && filter.is_none()
            && inputs.iter().all(|transaction| {
                transaction.accessibility.is_none()
                    && transaction.focus.is_none()
                    && transaction.semantic.as_ref().is_none_or(Vec::is_empty)
                    && input_is_idle(
                        &transaction.input,
                        self.pointer_router.last_position,
                        self.window_focused,
                    )
            });
        if !size_changed
            && !self.dirty
            && !self.animations_active
            && !self.widget_index_dirty
            && idle_input
        {
            self.last_base_mesh_reused = true;
            let mut frame = UiFrame {
                mesh: Arc::clone(&self.cached_mesh),
                overlay_mesh: self.cached_overlay_mesh.clone(),
                mesh_changed: false,
                animations_active: false,
                timings: UiFrameTimings {
                    base_mesh_reused: true,
                    ..UiFrameTimings::default()
                },
                ..UiFrame::default()
            };

            frame.ime_position = self
                .window_focused
                .then(|| self.focused_text_input_caret_position())
                .flatten();
            return frame;
        }
        let animation_only = !size_changed
            && !self.dirty
            && self.animations_active
            && !self.widget_index_dirty
            && idle_input;
        let active_overlay_animation = animation_only
            && self
                .overlays
                .entries()
                .iter()
                .any(|entry| self.active_widgets.contains(&entry.owner));

        let layout_started = Instant::now();
        // 每帧先同步窗口尺寸和布局，保证命中测试使用的是最新矩形。
        let initial_tree = if animation_only {
            TreeFrameSummary {
                needs_frame: true,
                ..TreeFrameSummary::default()
            }
        } else {
            summarize_tree(self.root.as_ref())
        };
        let needs_layout = size_changed || initial_tree.invalidation.needs_layout();
        let observe_embedded_resize =
            defer_paint && size_changed && idle_input && self.surfaces.tracks_embedded_paint();
        if size_changed {
            self.dirty = true;
            self.damage_full_repaint_pending = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            let font = self.resources.font.clone();
            crate::widgets::widget::with_font_measurement_context(&font, || {
                if observe_embedded_resize && !initial_tree.invalidation.needs_paint() {
                    self.arrange_clean_embedded_root(size);
                } else {
                    self.arrange_root(size);
                }
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || initial_tree.invalidation.needs_paint() {
            if !needs_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = collect_overlay_manager(self.root.as_ref());
            self.refresh_overlay_keyboard_owner();
        }
        let mut layout_elapsed = layout_started.elapsed();
        let interaction_started = Instant::now();

        let mut frame = UiFrame::default();
        let mut scratch = FrameRoutingScratch {
            window_focused: Some(self.window_focused),
            motion_delta_seconds: delta_seconds,
            motion_theme: self.theme.motion,
            ..FrameRoutingScratch::default()
        };
        let mut transaction_layout_passes = 0;
        let mut pending_paint_requested = false;
        let mut pending_paint_owners = HashSet::new();
        let mut input_mesh_preparation = Duration::ZERO;
        let mut input_mesh_changed = false;
        let mut input_base_changed = false;
        self.refresh_overlay_keyboard_owner();
        let mut announced_focus = self.focus.current();
        let mut deferred_capture_surface = None;
        for (transaction_index, transaction) in inputs.iter().enumerate() {
            // 布局可能测量了失败文本；不得对其后备空几何做命中测试，
            // 即使此前事务已重新布局也一样。
            if self.resources.font.borrow().last_error().is_some() {
                return self.reject_unpresentable_transactions(&inputs[transaction_index..]);
            }
            let input = &transaction.input;
            if input.pointer_pressed
                && let Some(prepare) = before_pointer_press.as_mut()
            {
                prepare(self);
            }
            let content_transaction = filter.is_some()
                || transaction.accessibility.is_some()
                || transaction.focus.is_some()
                || transaction
                    .semantic
                    .as_ref()
                    .is_some_and(|events| !events.is_empty())
                || !input_is_idle(
                    input,
                    self.pointer_router.last_position,
                    self.window_focused,
                );
            // A continued resize only reaches the already captured surface.
            // The settled geometry and normal preparation gate are required
            // for every other transaction.
            if content_transaction && deferred_capture_surface.is_none() {
                self.refresh_resource_dirtiness();
                if !self.dirty {
                    self.dirty = pending_paint_requested
                        || tree_invalidation(self.root.as_ref()).needs_paint();
                }
                if self.dirty || self.cached_base_checkpoint.is_none() {
                    // 逻辑测量不准备像素。任何内容事件修改 Widget 前，
                    // 先完成现有 CPU 绘制候选；这不代表 GPU 已呈现，呈现资格仍由宿主负责。
                    let preparation_started = Instant::now();
                    self.prepare_icons_after_layout();
                    if pending_paint_requested && pending_paint_owners.is_empty() {
                        pending_paint_owners.insert(self.root.id());
                    }
                    self.render_after_layout(
                        pending_paint_requested.then_some(&pending_paint_owners),
                    );
                    input_mesh_preparation += preparation_started.elapsed();
                    input_mesh_changed |= !self.last_mesh_reused;
                    input_base_changed |= !self.last_base_mesh_reused;
                    pending_paint_requested = false;
                    pending_paint_owners.clear();
                    if self.resources.font.borrow().last_error().is_some() {
                        self.cached_base_checkpoint = None;
                        self.cached_final_composition = None;
                        self.dirty = true;
                        let mut rejected =
                            self.reject_unpresentable_transactions(&inputs[transaction_index..]);
                        rejected.timings.layout = layout_elapsed;
                        rejected.timings.mesh = input_mesh_preparation;
                        rejected.timings.interaction = interaction_started
                            .elapsed()
                            .saturating_sub(input_mesh_preparation);
                        return rejected;
                    }
                }
            }
            let (scope_changed, focus_changed) = self.settle_modal_focus_scope();
            self.dirty |= scope_changed;
            self.dirty |= focus_changed;
            if let Some(widget) = self.pending_keyboard_focus.take()
                && self
                    .widget_index
                    .focus_order_contains(self.focus.active_roots(), widget)
            {
                self.focus.take_request();
                self.focus.take_traversal();
                self.dirty |= self.focus.set_keyboard_focus(Some(widget));
            }
            let filtered = filter
                .as_mut()
                .is_some_and(|filter| filter(transaction_index, self));
            let neutral = filtered.then(|| UiInputTransaction {
                pointer_move: false,
                input: UiInput {
                    pointer: self
                        .pointer_router
                        .last_position
                        .map(|position| PointerState {
                            position,
                            pressed: input.pointer.is_some_and(|pointer| pointer.pressed)
                                && !input.pointer_pressed,
                            released: false,
                        }),
                    modifiers: input.modifiers,
                    ..Default::default()
                },
                focus: None,
                semantic: Some(Vec::new()),
                accessibility: None,
            });
            let transaction = neutral.as_ref().unwrap_or(transaction);
            let input = &transaction.input;
            // 每个事务的新绘制请求与累计帧记录分开，
            // 防止已经准备过的拥有者在之后的每个门禁重复触发准备。
            let prior_paint_requested = std::mem::take(&mut scratch.event_paint_requested);
            let prior_paint_owners = std::mem::take(&mut scratch.event_paint_owners);
            self.process_focus_requests(
                transaction,
                &mut frame,
                &mut scratch,
                &mut announced_focus,
            );

            self.process_pointer_events(input, deferred_capture_surface, &mut frame, &mut scratch);

            self.process_wheel_event(input, &mut frame, &mut scratch);

            // 指针处理器可以原子地启用子节点并聚焦它。
            if scratch.post_interaction_layout && scratch.event_focus_request.is_some() {
                self.rebuild_widget_index();
            }
            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                &mut announced_focus,
                &mut frame,
                &mut scratch,
            );

            let cancel_consumed = self.process_escape_cancel(input, &mut frame, &mut scratch);

            self.process_semantic_events(transaction, cancel_consumed, &mut frame, &mut scratch);

            // 事件处理器可能在同一事务中启用已有子节点或创建弹层并请求焦点；
            // 必须按目标当前状态校验。
            if scratch.post_interaction_layout && scratch.event_focus_request.is_some() {
                self.rebuild_widget_index();
            }

            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                &mut announced_focus,
                &mut frame,
                &mut scratch,
            );

            self.process_accessibility_and_clipboard(
                transaction,
                &mut frame,
                &mut scratch,
                &mut announced_focus,
            );

            deferred_capture_surface = self.update_deferred_capture_surface(
                &inputs,
                transaction_index,
                transaction.pointer_move,
                deferred_capture_surface,
                &mut scratch,
            );

            // 连续捕获拖拽的 PointerMove 事务：若下一条事务仍是按住状态的 PointerMove，
            // 且没有捕获释放、焦点变化或结构脏标记，将布局与索引重建合并到本帧最后一条移动事件，
            // 避免单帧内多个 pointermove 触发 N 次全树重排。
            let defer_captured_move_layout = scratch.post_interaction_layout
                && transaction.pointer_move
                && !self.widget_index_dirty
                && scratch.pointer_capture_request.is_none()
                && self.pointer_router.capture.is_some()
                && self.focus.current() == announced_focus
                && inputs.get(transaction_index + 1).is_some_and(|next| {
                    next.pointer_move
                        && next.input.pointer.is_some_and(|pointer| pointer.pressed)
                });

            // 下一事件之前提交它会读取的交互几何和作用域，
            // 不推进动画时钟，也不生成中间网格。
            let transaction_layout_started = Instant::now();
            if scratch.post_interaction_layout && !defer_captured_move_layout {
                let font = self.resources.font.clone();
                crate::widgets::widget::with_font_measurement_context(&font, || {
                    self.arrange_root_for(size, &scratch.layout_request_owners);
                });
                scratch.layout_request_owners.clear();
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
                transaction_layout_passes += 1;
                self.dirty = true;
            }
            if !defer_captured_move_layout
                && (scratch.post_interaction_layout
                    || self.widget_index_dirty
                    || scratch.event_paint_requested)
            {
                // 滚动和弹层状态变化可能只使绘制失效；
                // 下一次输入前仍须落定它们在源坐标中的视口。
                if !scratch.post_interaction_layout {
                    let viewport = Rect::from_min_max(Vec2::ZERO, size);
                    prepare_overlays(self.root.as_mut(), viewport, viewport);
                }
                self.rebuild_widget_index();
                self.overlays = collect_overlay_manager(self.root.as_ref());
                self.refresh_overlay_keyboard_owner();
            }
            let (scope_changed, focus_changed) = self.settle_modal_focus_scope();
            self.dirty |= scope_changed;
            self.dirty |= focus_changed;
            self.cancel_invalid_pointer_capture(input.modifiers, &mut frame, &mut scratch);
            let settled = self.focus.current();
            dispatch_focus_transition(
                self.root.as_mut(),
                &self.widget_index,
                announced_focus,
                settled,
                self.focus.origin(),
                &mut frame,
                &mut scratch,
            );
            announced_focus = settled;
            // Escape 和焦点转移可能在没有指针事件时释放捕获。
            if matches!(
                scratch.pointer_capture_request.take(),
                Some(PointerCaptureRequest::Release)
            ) {
                self.pointer_router.capture = None;
            }
            scratch.focused_widget = settled;
            scratch.focus_visible = self.is_focus_visible();
            if !defer_captured_move_layout {
                scratch.post_interaction_layout = false;
            }
            scratch.bounded_semantics_edges = None;
            layout_elapsed += transaction_layout_started.elapsed();
            pending_paint_requested |= scratch.event_paint_requested;
            pending_paint_owners.extend(scratch.event_paint_owners.iter().copied());
            scratch.event_paint_requested |= prior_paint_requested;
            scratch.event_paint_owners.extend(prior_paint_owners);
        }

        let prior_paint_owners = std::mem::take(&mut scratch.event_paint_owners);
        let prior_paint_requested = std::mem::take(&mut scratch.event_paint_requested);
        self.resolve_clipboard_intents(&mut frame, &mut scratch);
        self.apply_clipboard_completions(&mut frame, &mut scratch);
        let completion_paint_requested = scratch.event_paint_requested;
        scratch.event_paint_requested |= prior_paint_requested;

        let advanced_tree = if animation_only {
            advance_active_widget_frames(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.active_widgets,
                &mut frame,
                &mut scratch,
            )
        } else {
            self.active_widgets.clear();
            advance_widget_frames(
                self.root.as_mut(),
                &mut frame,
                &mut scratch,
                &mut self.active_widgets,
            )
        };
        frame.animations_active = advanced_tree.needs_frame;
        self.animations_active = frame.animations_active;
        frame.timings.tree_nodes_visited = initial_tree
            .nodes_visited
            .saturating_add(advanced_tree.nodes_visited);
        frame.timings.widgets_advanced = advanced_tree.widgets_advanced;
        self.dirty |= commit_event_focus_request(
            self.root.as_mut(),
            &self.widget_index,
            &mut self.focus,
            self.window_focused,
            &mut announced_focus,
            &mut frame,
            &mut scratch,
        );

        // 交互或动画可能改变首选尺寸。必须在清除失效标记之前提交这次布局，
        // 否则会出现视觉状态已结束、子树仍停留在上一帧矩形的情况。
        let post_interaction_layout_started = Instant::now();
        if scratch.post_interaction_layout {
            let font = self.resources.font.clone();
            crate::widgets::widget::with_font_measurement_context(&font, || {
                self.arrange_root_for(size, &scratch.layout_request_owners);
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if scratch.post_interaction_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if scratch.event_paint_requested {
            self.dirty = true;
        }
        layout_elapsed += post_interaction_layout_started.elapsed();
        let overlay_state_changed = scratch.post_interaction_layout
            || scratch.event_paint_requested
            || (advanced_tree.invalidation.needs_paint()
                && (!animation_only || active_overlay_animation));
        let observed_in_overlay_walk = overlay_state_changed
            && observe_embedded_resize
            && !scratch.post_interaction_layout
            && !scratch.event_paint_requested
            && self.pointer_router.capture.is_none()
            && self.widget_index.duplicates.is_empty();
        if overlay_state_changed {
            if !scratch.post_interaction_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = if observed_in_overlay_walk {
                collect_overlays_for_embedded_resize(self.root.as_ref(), &mut self.surfaces)
            } else {
                collect_overlay_manager(self.root.as_ref())
            };
            self.refresh_overlay_keyboard_owner();
        }
        let (scope_changed, focus_changed) = self.settle_modal_focus_scope();
        if scope_changed || focus_changed {
            self.dirty = true;
        }
        self.cancel_invalid_pointer_capture(
            inputs
                .last()
                .map(|transaction| transaction.input.modifiers)
                .unwrap_or_default(),
            &mut frame,
            &mut scratch,
        );
        let settled_focus = self.focus.current();
        dispatch_focus_transition(
            self.root.as_mut(),
            &self.widget_index,
            announced_focus,
            settled_focus,
            self.focus.origin(),
            &mut frame,
            &mut scratch,
        );
        scratch.focused_widget = settled_focus;
        scratch.focus_visible = self.is_focus_visible();
        self.dirty |= advanced_tree.invalidation.needs_paint();
        self.prepare_icons_after_layout();
        frame.timings.layout_passes = u32::from(needs_layout)
            + transaction_layout_passes
            + u32::from(scratch.post_interaction_layout);
        frame.timings.layout = layout_elapsed;
        frame.timings.interaction = interaction_started
            .elapsed()
            .saturating_sub(input_mesh_preparation);
        let mesh_started = Instant::now();
        pending_paint_requested |=
            completion_paint_requested || !scratch.event_paint_owners.is_empty();
        pending_paint_owners.extend(scratch.event_paint_owners.iter().copied());
        scratch.event_paint_owners.extend(prior_paint_owners);
        if pending_paint_requested && pending_paint_owners.is_empty() {
            pending_paint_owners.insert(self.root.id());
        }
        let paint_owners = pending_paint_requested.then_some(&pending_paint_owners);
        if defer_paint {
            // Focus and capture callbacks may mutate a widget after the overlay
            // walk. Use the ordinary observation if they could have run.
            let observation_current = observed_in_overlay_walk
                && !scope_changed
                && !focus_changed
                && announced_focus == settled_focus
                && paint_owners.is_none();
            self.defer_embedded_paint(paint_owners, observation_current);
        } else {
            frame.mesh = self.render_after_layout(paint_owners);
            frame.overlay_mesh = self.cached_overlay_mesh.clone();
        }
        frame.mesh_changed = input_mesh_changed || !self.last_mesh_reused;
        frame.timings.mesh_rebuilt = input_mesh_changed || (!defer_paint && frame.mesh_changed);
        frame.timings.base_mesh_reused = !input_base_changed && self.last_base_mesh_reused;
        frame.timings.mesh = input_mesh_preparation + mesh_started.elapsed();
        frame.ime_position = self
            .window_focused
            .then(|| self.focused_text_input_caret_position())
            .flatten();
        frame
    }

    /// 同步模态焦点作用域并落定当前焦点，返回（作用域是否变化，焦点是否变化）。
    fn settle_modal_focus_scope(&mut self) -> (bool, bool) {
        let scopes = collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
        let scope_changed = sync_modal_focus(&mut self.focus, &self.widget_index, &scopes);
        let focus_changed = settle_focus(&mut self.focus, &self.widget_index);
        (scope_changed, focus_changed)
    }

    /// 处理事务中的焦点导航、窗口焦点变化、指针按下焦点、焦点遍历与程序化焦点请求，
    /// 取消失效的指针捕获，并处理外部指针关闭弹层与焦点转移通知。
    fn process_focus_requests(
        &mut self,
        transaction: &UiInputTransaction,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
        announced_focus: &mut Option<WidgetId>,
    ) {
        let input = &transaction.input;
        let navigation = match transaction.focus {
            Some(UiFocusRequest::Next) => Some(input::UiFocusNavigation::Next),
            Some(UiFocusRequest::Previous) => Some(input::UiFocusNavigation::Previous),
            _ => None,
        };
        scratch.focused_widget = self.focus.current();
        scratch.focus_visible = self.window_focused && self.focus.is_visible();
        let navigation_consumed = navigation.is_some_and(|direction| {
            let Some(target) = self.focus.current() else {
                return false;
            };
            let Some(path) = self.widget_index.active_path(target).map(<[_]>::to_vec) else {
                return false;
            };
            dispatch_event_along_path(
                self.root_mut_for_input(),
                &path,
                &UiEvent {
                    kind: UiEventKind::FocusNavigation(direction),
                    target,
                },
                frame,
                scratch,
            )
        });
        match transaction.focus {
            Some(UiFocusRequest::Next) if !navigation_consumed => self.request_focus_next(),
            Some(UiFocusRequest::Previous) if !navigation_consumed => self.request_focus_previous(),
            Some(UiFocusRequest::Next | UiFocusRequest::Previous) => {}
            Some(UiFocusRequest::Widget(id)) => self.request_focus(id),
            None => {}
        }
        let mut window_focus_changed = None;
        if let Some(window_focused) = input.window_focused
            && self.window_focused != window_focused
        {
            self.focus.invalidate_lease();
            self.window_focused = window_focused;
            scratch.window_focused = Some(window_focused);
            window_focus_changed = Some(window_focused);
            self.dirty = true;
        }

        let blocking_overlay_path = input
            .pointer
            .and_then(|pointer| {
                blocking_overlay_path_from_manager(
                    self.root(),
                    &self.widget_index,
                    &self.overlays,
                    pointer.position,
                )
            })
            .unwrap_or_default();

        if input.pointer_pressed {
            let position = input.pointer.map(|pointer| pointer.position);
            if !blocking_overlay_path.is_empty() {
                // 复合输入控件的弹层虽在输入命中边界外，仍属于同一焦点交互；
                // 保持该后代焦点，直到选项收到 Up。
                let retained_focus = self.focus.current().filter(|id| {
                    self.widget_index
                        .active_path(*id)
                        .is_some_and(|path| path.starts_with(&blocking_overlay_path))
                });
                let candidate = retained_focus.or_else(|| {
                    blocking_overlay_path.iter().rev().copied().find(|id| {
                        self.widget_index
                            .active_state(*id)
                            .is_some_and(WidgetState::accepts_pointer_focus)
                    })
                });
                if !preserves_pointer_activation_focus(
                    self.root(),
                    &self.widget_index,
                    &blocking_overlay_path,
                    position,
                ) && self.focus.accepts_path(&blocking_overlay_path)
                    && (candidate.is_some() || self.focus.active_scope().is_none())
                    && self.focus.set_pointer_focus(candidate)
                {
                    self.dirty = true;
                }
            } else {
                let hit_path = input
                    .pointer
                    .and_then(|pointer| hit_test_path(self.root(), pointer.position))
                    .unwrap_or_default();
                let candidate = hit_path.iter().rev().copied().find(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(WidgetState::accepts_pointer_focus)
                });
                if !preserves_pointer_activation_focus(
                    self.root(),
                    &self.widget_index,
                    &hit_path,
                    position,
                ) && self.focus.accepts_path(&hit_path)
                    && (candidate.is_some() || self.focus.active_scope().is_none())
                    && self.focus.set_pointer_focus(candidate)
                {
                    self.dirty = true;
                }
            }
        }

        let pending_focus_traversal = self.focus.take_traversal();
        if pending_focus_traversal != 0 {
            let direction = pending_focus_traversal.signum();
            // 遍历期间索引不变，焦点顺序只构建一次并在各步之间复用。
            let focus_order = self.widget_index.focus_order(self.focus.active_roots());
            for _ in 0..pending_focus_traversal.unsigned_abs() {
                let next = navigate_focus_in_order(&focus_order, self.focus.current(), direction);
                self.focus.set_keyboard_focus(next);
            }
            self.dirty = true;
        }

        if let Some(requested) = self.focus.take_request()
            && self
                .widget_index
                .active_state(requested)
                .is_some_and(WidgetState::accepts_programmatic_focus)
            && self
                .widget_index
                .active_path(requested)
                .is_some_and(|path| self.focus.accepts_path(path))
        {
            self.dirty |= self.focus.set_programmatic_focus(Some(requested));
        }

        scratch.blocking_overlay_path = blocking_overlay_path;
        scratch.focused_widget = self.focus.current();
        scratch.focus_visible = self.is_focus_visible();
        self.cancel_invalid_pointer_capture(input.modifiers, frame, scratch);
        if let Some(window_focused) = window_focus_changed {
            let logical_focus = self.focus.current();
            let (previous, current) = if window_focused {
                (None, logical_focus)
            } else {
                (logical_focus, None)
            };
            dispatch_focus_transition(
                self.root.as_mut(),
                &self.widget_index,
                previous,
                current,
                self.focus.origin(),
                frame,
                scratch,
            );
            if !window_focused {
                let blur_pointer = PointerState {
                    position: self.pointer_router.last_position.unwrap_or(Vec2::ZERO),
                    pressed: false,
                    released: false,
                };
                if let Some(capture_path) = self.pointer_router.capture.take() {
                    let button = self.pointer_router.capture_button;
                    dispatch_pointer_event_on_path(
                        self.root.as_mut(),
                        blur_pointer,
                        button,
                        PointerEventKind::Cancel,
                        &capture_path,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                    scratch.pointer_capture_request = None;
                }
                let previous_hover_path = std::mem::take(&mut self.pointer_router.hover_path);
                if !previous_hover_path.is_empty() {
                    scratch.boundary_release_owner = None;
                    dispatch_pointer_boundary_events(
                        self.root.as_mut(),
                        &previous_hover_path,
                        &[],
                        blur_pointer,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                }
                self.pointer_router.last_position = None;
                self.tooltip_last_close.set(None);
                self.dirty = true;
            }
        }
        if input.pointer_pressed
            && let Some(position) = input.pointer.map(|pointer| pointer.position)
            && let Some(entry) = self
                .overlays
                .topmost_outside_pointer_dismissible(position)
                .cloned()
        {
            self.dirty |= dismiss_overlay_entry(
                self.root.as_mut(),
                &self.widget_index,
                &entry,
                OverlayDismissReason::OutsidePointer,
                Some(position),
                frame,
                scratch,
            );
        }
        let current_focus = self.focus.current();
        let focus_origin = self.focus.origin();
        dispatch_focus_transition(
            self.root.as_mut(),
            &self.widget_index,
            *announced_focus,
            current_focus,
            focus_origin,
            frame,
            scratch,
        );
        *announced_focus = current_focus;
    }

    /// 分发指针悬停边界、主键按下/抬起/移动以及次键、中键事件，并维护指针捕获与悬停路径。
    /// 指针离开窗口时取消捕获并清除悬停。
    fn process_pointer_events(
        &mut self,
        input: &UiInput,
        deferred_capture_surface: Option<(WidgetId, Rect)>,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        if let Some(pointer) = input.pointer {
            let hover_path = if deferred_capture_surface.is_some() {
                // The previous transaction verified that this position
                // still hits the same captured surface after its resize.
                self.pointer_router.hover_path.clone()
            } else if scratch.blocking_overlay_path.is_empty() {
                pointer_event_path(self.root(), pointer.position)
            } else {
                scratch.blocking_overlay_path.clone()
            };
            let previous_hover_path = std::mem::take(&mut self.pointer_router.hover_path);
            let moved = self
                .pointer_router
                .last_position
                .map(|last| last.x != pointer.position.x || last.y != pointer.position.y)
                .unwrap_or(true);
            // `None` 表示保留当前平台光标。只有真实指针事务从 Default 开始，
            // 再由路由控件替换，避免指针静止时动画/统计帧交替显示缩放和默认光标。
            if moved
                || input.pointer_pressed
                || input.secondary_pointer_pressed
                || input.secondary_pointer_released
                || input.middle_pointer.is_some()
                || pointer.released
                || previous_hover_path != hover_path
            {
                frame.cursor_icon = Some(CursorIcon::Default);
            }
            scratch.boundary_release_owner = self
                .pointer_router
                .capture
                .as_ref()
                .filter(|_| self.pointer_router.capture_button == PointerButton::Primary)
                .and_then(|path| path.last().copied());
            let index_was_dirty = self.widget_index_dirty;
            if previous_hover_path != hover_path {
                dispatch_pointer_boundary_events(
                    self.root_mut_for_input(),
                    &previous_hover_path,
                    &hover_path,
                    pointer,
                    input.modifiers,
                    frame,
                    scratch,
                );
            }
            self.pointer_router.hover_path = hover_path.clone();

            if input.pointer_pressed {
                // 旧拥有者清理状态后才移交手势。
                if self.pointer_router.capture_button != PointerButton::Primary
                    && let Some(path) = self.pointer_router.capture.take()
                {
                    let button = self.pointer_router.capture_button;
                    dispatch_pointer_event_on_path(
                        self.root_mut_for_input(),
                        pointer,
                        button,
                        PointerEventKind::Cancel,
                        &path,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                    scratch.pointer_capture_request = None;
                }
                // 按下时记录命中路径；抬起和移动优先复用该路径，实现指针捕获。
                dispatch_pointer_event_on_path(
                    self.root_mut_for_input(),
                    pointer,
                    PointerButton::Primary,
                    PointerEventKind::Down,
                    &hover_path,
                    input.modifiers,
                    frame,
                    scratch,
                );
                self.pointer_router.capture = match scratch.pointer_capture_request.take() {
                    Some(request) => pointer_capture_path(&hover_path, request),
                    None => None,
                };
                self.pointer_router.capture_button = PointerButton::Primary;
            }
            if pointer.released
                && (self.pointer_router.capture.is_none()
                    || self.pointer_router.capture_button == PointerButton::Primary)
            {
                let captured = self.pointer_router.capture.take();
                let path = captured.as_deref().unwrap_or(&hover_path);
                dispatch_pointer_event_on_path(
                    self.root_mut_for_input(),
                    pointer,
                    PointerButton::Primary,
                    PointerEventKind::Up,
                    path,
                    input.modifiers,
                    frame,
                    scratch,
                );
                // 匹配的指针释放结束后不得保留指针捕获。
                scratch.pointer_capture_request = None;
                self.pointer_router.capture = None;
            }

            // Down/Up 已携带当前指针位置，
            // 同一输入事务不再合成多余的 Move。
            if moved
                && !input.pointer_pressed
                && !pointer.released
                && !input.secondary_pointer_pressed
                && !input.secondary_pointer_released
                && input.middle_pointer.is_none()
            {
                let captured = self.pointer_router.capture.clone();
                let path = captured.as_deref().unwrap_or(&hover_path);
                let button = if self.pointer_router.capture.is_some() {
                    self.pointer_router.capture_button
                } else {
                    PointerButton::Primary
                };
                dispatch_pointer_event_on_path(
                    self.root_mut_for_input(),
                    pointer,
                    button,
                    PointerEventKind::Move,
                    path,
                    input.modifiers,
                    frame,
                    scratch,
                );
                if scratch.captured_move_layout_surface.is_some()
                    && previous_hover_path == hover_path
                {
                    // No boundary callbacks ran, and the capture owner
                    // declared that the size change preserves routing.
                    self.widget_index_dirty = index_was_dirty;
                }
                if let Some(request) = scratch.pointer_capture_request.take() {
                    self.pointer_router.capture = pointer_capture_path(path, request);
                }
            }
            for (button, mut down, mut up) in [
                (
                    PointerButton::Secondary,
                    input.secondary_pointer_pressed,
                    input.secondary_pointer_released,
                ),
                (
                    PointerButton::Middle,
                    input.middle_pointer == Some(true),
                    input.middle_pointer == Some(false),
                ),
            ] {
                if button == PointerButton::Middle {
                    down = down
                        && hover_path.last().is_some_and(|&target| {
                            self.with_widget(target, |widget| {
                                widget.widget_policy().accepts_middle_pointer
                            })
                            .unwrap_or(false)
                        });
                    up = up
                        && self.pointer_router.capture.is_some()
                        && self.pointer_router.capture_button == button;
                }
                if down {
                    // 旧拥有者清理状态后才移交手势。
                    if self.pointer_router.capture_button != button
                        && let Some(path) = self.pointer_router.capture.take()
                    {
                        let old_button = self.pointer_router.capture_button;
                        dispatch_pointer_event_on_path(
                            self.root_mut_for_input(),
                            pointer,
                            old_button,
                            PointerEventKind::Cancel,
                            &path,
                            input.modifiers,
                            frame,
                            scratch,
                        );
                        scratch.pointer_capture_request = None;
                    }
                    dispatch_pointer_event_on_path(
                        self.root_mut_for_input(),
                        pointer,
                        button,
                        PointerEventKind::Down,
                        &hover_path,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                    self.pointer_router.capture = scratch
                        .pointer_capture_request
                        .take()
                        .and_then(|request| pointer_capture_path(&hover_path, request));
                    self.pointer_router.capture_button = button;
                }
                if up
                    && (self.pointer_router.capture.is_none()
                        || self.pointer_router.capture_button == button)
                {
                    let captured = self.pointer_router.capture.take();
                    let path = captured.as_deref().unwrap_or(&hover_path);
                    dispatch_pointer_event_on_path(
                        self.root_mut_for_input(),
                        pointer,
                        button,
                        PointerEventKind::Up,
                        path,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                    scratch.pointer_capture_request = None;
                    self.pointer_router.capture = None;
                }
            }
            self.pointer_router.last_position = Some(pointer.position);
        } else {
            if self.pointer_router.last_position.is_some() {
                frame.cursor_icon = Some(CursorIcon::Default);
            }
            if !input.pointer_pressed
                && let Some(path) = self.pointer_router.capture.take()
            {
                let position = self.pointer_router.last_position.unwrap_or(Vec2::ZERO);
                let button = self.pointer_router.capture_button;
                dispatch_pointer_event_on_path(
                    self.root_mut_for_input(),
                    PointerState {
                        position,
                        pressed: false,
                        released: false,
                    },
                    button,
                    PointerEventKind::Cancel,
                    &path,
                    input.modifiers,
                    frame,
                    scratch,
                );
                scratch.pointer_capture_request = None;
            }
            let previous_hover_path = std::mem::take(&mut self.pointer_router.hover_path);
            if !previous_hover_path.is_empty() {
                let pointer = PointerState {
                    position: self.pointer_router.last_position.unwrap_or(Vec2::ZERO),
                    pressed: false,
                    released: false,
                };
                scratch.boundary_release_owner = None;
                dispatch_pointer_boundary_events(
                    self.root_mut_for_input(),
                    &previous_hover_path,
                    &[],
                    pointer,
                    input.modifiers,
                    frame,
                    scratch,
                );
            }
            self.pointer_router.last_position = None;
        }
    }

    /// 将滚轮/触控板滚动增量沿指针命中路径分发，并记录是否被消费。
    fn process_wheel_event(
        &mut self,
        input: &UiInput,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        let position = input
            .pointer
            .map(|pointer| pointer.position)
            .or(self.pointer_router.last_position);
        let blocking_overlay_owner = position
            .and_then(|pos| self.overlays.topmost_blocking(pos).map(|entry| entry.owner));
        let pointer_path = if input.scroll_started
            || input.scroll_ended
            || input.scroll_delta.length_squared() > f32::EPSILON
        {
            position.map(|pos| {
                if !scratch.blocking_overlay_path.is_empty() {
                    scratch.blocking_overlay_path.clone()
                } else if let Some(overlay_path) = blocking_overlay_path_from_manager(
                    self.root(),
                    &self.widget_index,
                    &self.overlays,
                    pos,
                ) {
                    overlay_path
                } else {
                    pointer_event_path(self.root(), pos)
                }
            })
        } else {
            None
        };
        // 当存在阻断式浮层（Select/Dropdown/Modal/Drawer/Window 等）时，
        // 滚动与手势周期仅限浮层自身及其内部后代，禁止穿透到背后的祖先 ScrollView/Panel。
        let scroll_path: Option<&[WidgetId]> = pointer_path.as_deref().map(|path| {
            if let Some(owner) = blocking_overlay_owner
                && let Some(idx) = path.iter().rposition(|&id| id == owner)
            {
                &path[idx..]
            } else {
                path
            }
        });

        if input.scroll_started {
            let mut targets: Vec<WidgetId> = self.active_widgets.iter().copied().collect();
            if let Some(path) = scroll_path {
                for &id in path {
                    if !targets.contains(&id) {
                        targets.push(id);
                    }
                }
            }
            for id in targets {
                let _ = self.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(sv) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::widgets::ScrollView>()
                    {
                        sv.begin_scroll_gesture();
                    } else if let Some(panel) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::layout::panel::Panel>()
                    {
                        panel.begin_scroll_gesture();
                    }
                });
            }
        }

        if input.scroll_delta.length_squared() > f32::EPSILON {
            if let (Some(position), Some(path), Some(bounded_scroll_path)) =
                (position, pointer_path.as_ref(), scroll_path)
            {
                if let Some(&target) = path.last() {
                    let prev_index_dirty = self.widget_index_dirty;
                    let prev_paths_dirty = self.widget_paths_dirty;
                    let prev_dirty = self.dirty;
                    scratch.wheel_bubble_barrier = blocking_overlay_owner;
                    let touchpad_consumed = input.touchpad_scroll
                        && dispatch_event_along_path(
                            self.root.as_mut(),
                            path,
                            &UiEvent {
                                kind: UiEventKind::TouchpadScroll {
                                    position,
                                    delta: input.scroll_delta,
                                    modifiers: input.modifiers,
                                },
                                target,
                            },
                            frame,
                            scratch,
                        );
                    if touchpad_consumed {
                        scratch.wheel_bubble_barrier = None;
                        self.notify_widget_state_change();
                        frame.wheel_consumed = true;
                    } else {
                        let wheel_delta = if !input.touchpad_scroll
                            && input.modifiers.shift
                            && input.scroll_delta.x.abs() <= f32::EPSILON
                            && input.scroll_delta.y.abs() > f32::EPSILON
                        {
                            Vec2::new(input.scroll_delta.y, 0.0)
                        } else {
                            input.scroll_delta
                        };
                        let event = UiEvent {
                            kind: UiEventKind::Wheel(UiWheelEvent {
                                position,
                                delta: wheel_delta,
                            }),
                            target,
                        };
                        let stopped = dispatch_event_along_path(
                            self.root.as_mut(),
                            path,
                            &event,
                            frame,
                            scratch,
                        );
                        scratch.wheel_bubble_barrier = None;
                        let scroll_result = if stopped {
                            ScrollDispatchResult::Unconsumed
                        } else {
                            scroll_along_path(
                                self.root.as_mut(),
                                bounded_scroll_path,
                                wheel_delta,
                                input.scroll_touch_active,
                                input.scroll_momentum,
                                scratch.motion_theme,
                            )
                        };
                        let scrolled = scroll_result != ScrollDispatchResult::Unconsumed;
                        frame.wheel_consumed |= stopped
                            || scroll_result == ScrollDispatchResult::Scrolled
                            || blocking_overlay_owner.is_some();
                        let pure_scroll = !stopped
                            && scrolled
                            && self.overlays.entries().is_empty()
                            && !scratch.post_interaction_layout
                            && !scratch.event_paint_requested
                            && scratch.event_focus_request.is_none()
                            && scratch.pointer_capture_request.is_none();
                        if pure_scroll {
                            // Pure scroll never alters widget IDs, paths, or overlays; keep
                            // index/path caches valid to avoid 3 full-tree walks per wheel frame.
                            self.widget_index_dirty = prev_index_dirty;
                            self.widget_paths_dirty = prev_paths_dirty;
                            self.dirty = true;
                        } else if stopped || scrolled {
                            self.notify_widget_state_change();
                        } else {
                            self.dirty = prev_dirty;
                        }
                    }
                }
            } else if self
                .overlays
                .entries()
                .iter()
                .any(|entry| entry.pointer_policy == crate::OverlayPointerPolicy::BlockAll)
            {
                frame.wheel_consumed = true;
            }
        }
        if input.scroll_ended || input.window_focused == Some(false) {
            let mut targets: Vec<WidgetId> = self.active_widgets.iter().copied().collect();
            if let Some(path) = scroll_path {
                for &id in path {
                    if !targets.contains(&id) {
                        targets.push(id);
                    }
                }
            }
            let mut released_any = false;
            for id in targets {
                if let Some(true) = self.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(sv) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::widgets::ScrollView>()
                    {
                        sv.release_overscroll()
                    } else if let Some(panel) = widget
                        .as_any_mut()
                        .downcast_mut::<crate::layout::panel::Panel>()
                    {
                        panel.release_overscroll()
                    } else {
                        false
                    }
                }) {
                    released_any = true;
                }
            }
            if released_any {
                self.dirty = true;
            }
        }
    }

    /// 处理 Escape/取消：依次尝试关闭非穿透弹层、取消指针捕获、关闭穿透弹层，返回是否已消费取消。
    fn process_escape_cancel(
        &mut self,
        input: &UiInput,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) -> bool {
        let escape_overlay = if input.cancel {
            self.overlays.topmost_escape_dismissible().cloned()
        } else {
            None
        };
        let cancel_consumed = escape_overlay
            .as_ref()
            .filter(|entry| entry.pointer_policy != crate::OverlayPointerPolicy::PassThrough)
            .is_some_and(|entry| {
                dismiss_overlay_entry(
                    self.root.as_mut(),
                    &self.widget_index,
                    entry,
                    OverlayDismissReason::Escape,
                    None,
                    frame,
                    scratch,
                )
            });
        let cancel_consumed = cancel_consumed
            || input.cancel
                && self
                    .pointer_router
                    .capture
                    .as_ref()
                    .and_then(|path| path.last())
                    .is_some_and(|&id| {
                        self.with_widget(id, |widget| {
                            widget.widget_policy().escape_cancels_pointer_capture
                        })
                        .unwrap_or(false)
                    })
                && {
                    let path = self.pointer_router.capture.take().expect("capture checked");
                    let position = self.pointer_router.last_position.unwrap_or(Vec2::ZERO);
                    let button = self.pointer_router.capture_button;
                    dispatch_pointer_event_on_path(
                        self.root_mut_for_input(),
                        PointerState {
                            position,
                            pressed: false,
                            released: false,
                        },
                        button,
                        PointerEventKind::Cancel,
                        &path,
                        input.modifiers,
                        frame,
                        scratch,
                    );
                    scratch.pointer_capture_request = None;
                    true
                };
        let cancel_consumed = cancel_consumed
            || escape_overlay
                .as_ref()
                .filter(|entry| entry.pointer_policy == crate::OverlayPointerPolicy::PassThrough)
                .is_some_and(|entry| {
                    dismiss_overlay_entry(
                        self.root.as_mut(),
                        &self.widget_index,
                        entry,
                        OverlayDismissReason::Escape,
                        None,
                        frame,
                        scratch,
                    )
                });
        self.dirty |= cancel_consumed;
        cancel_consumed
    }

    /// 刷新弹层键盘拥有者，并把语义事件（含缩放）分发给对应目标或沿键盘路径分发。
    fn process_semantic_events(
        &mut self,
        transaction: &UiInputTransaction,
        cancel_consumed: bool,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        let input = &transaction.input;
        self.refresh_overlay_keyboard_owner();
        scratch.overlay_keyboard_target = self.overlay_keyboard_owner;
        let focused_id = self.overlay_keyboard_owner.or(self.focus.current());
        if let Some(events) = &transaction.semantic {
            for kind in events {
                if let UiEventKind::Zoom { position, .. } = kind {
                    let blocking_overlay_owner = self
                        .overlays
                        .topmost_blocking(*position)
                        .map(|entry| entry.owner);
                    let path = if !scratch.blocking_overlay_path.is_empty() {
                        scratch.blocking_overlay_path.clone()
                    } else if let Some(overlay_path) = blocking_overlay_path_from_manager(
                        self.root(),
                        &self.widget_index,
                        &self.overlays,
                        *position,
                    ) {
                        overlay_path
                    } else {
                        pointer_event_path(self.root(), *position)
                    };
                    if let Some(&target) = path.last() {
                        scratch.wheel_bubble_barrier = blocking_overlay_owner;
                        let stopped = dispatch_event_along_path(
                            self.root_mut_for_input(),
                            &path,
                            &UiEvent {
                                target,
                                kind: kind.clone(),
                            },
                            frame,
                            scratch,
                        );
                        scratch.wheel_bubble_barrier = None;
                        frame.wheel_consumed |= stopped || blocking_overlay_owner.is_some();
                    }
                    continue;
                }
                if cancel_consumed
                    && matches!(
                        kind,
                        UiEventKind::Key(UiKeyEvent {
                            key: UiKey::Escape,
                            ..
                        })
                    )
                {
                    continue;
                }
                let target = self
                    .overlay_keyboard_owner
                    .or(self.focus.current())
                    .unwrap_or_else(|| self.root.id());
                let path = self
                    .widget_index
                    .active_path(target)
                    .map(<[_]>::to_vec)
                    .unwrap_or_else(|| vec![self.root.id()]);
                dispatch_event_along_path(
                    self.root.as_mut(),
                    &path,
                    &UiEvent {
                        target,
                        kind: kind.clone(),
                    },
                    frame,
                    scratch,
                );
            }
        } else {
            dispatch_semantic_input_events(
                self.root.as_mut(),
                &self.widget_index,
                focused_id,
                input,
                input.cancel && !cancel_consumed,
                frame,
                scratch,
            );
        }
    }

    /// 分发排队的辅助技术动作，并解析本事务产生的剪贴板意图。
    fn process_accessibility_and_clipboard(
        &mut self,
        transaction: &UiInputTransaction,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
        announced_focus: &mut Option<WidgetId>,
    ) {
        if let Some(request) = &transaction.accessibility {
            self.dispatch_queued_accessibility(request, frame, scratch, announced_focus);
        }
        if !scratch.clipboard_intents.is_empty() && self.overlay_keyboard_owner.is_some() {
            self.refresh_overlay_keyboard_owner();
        }
        self.resolve_clipboard_intents(frame, scratch);
    }

    /// 判断本事务结束后是否可以延后捕获表面的重新布局，返回下一事务可复用的延后捕获表面。
    fn update_deferred_capture_surface(
        &mut self,
        inputs: &[UiInputTransaction],
        transaction_index: usize,
        pointer_move: bool,
        mut deferred_capture_surface: Option<(WidgetId, Rect)>,
        scratch: &mut FrameRoutingScratch,
    ) -> Option<(WidgetId, Rect)> {
        let capture_surface = scratch
            .captured_move_layout_surface
            .take()
            .or(deferred_capture_surface);
        deferred_capture_surface = capture_surface.filter(|surface| {
            pointer_move
                && !scratch.post_interaction_layout
                && !scratch.event_paint_requested
                && !self.widget_index_dirty
                && self.overlays.entries().is_empty()
                && self.pointer_router.capture_button == PointerButton::Primary
                && scratch.pointer_capture_request.is_none()
                && self.pointer_router.capture.as_deref()
                    == Some(self.pointer_router.hover_path.as_slice())
                && self.pointer_router.hover_path.last() == Some(&surface.0)
                && inputs.get(transaction_index + 1).is_some_and(|next| {
                    next.pointer_move
                        && next.input.pointer.is_some_and(|pointer| {
                            pointer.pressed
                                && hits_pending_capture_surface(
                                    self.root(),
                                    pointer.position,
                                    *surface,
                                    &self.pointer_router.hover_path,
                                )
                        })
                })
        });
        scratch.post_interaction_layout |=
            capture_surface.is_some() && deferred_capture_surface.is_none();
        deferred_capture_surface
    }

    fn focused_text_input_caret_position(&self) -> Option<Vec2> {
        let focused = self.focus.current()?;
        let path = self.widget_index.active_path(focused)?;
        fn caret_on_path(
            widget: &dyn Widget,
            path: &[WidgetId],
            translation: Vec2,
        ) -> Option<Vec2> {
            if path.first() != Some(&widget.id()) {
                return None;
            }
            let translation = overlay_owner_translation(widget, translation);
            if path.len() == 1 {
                return widget
                    .ime_cursor_rect()
                    .map(|rect| Vec2::new(rect.min.x, rect.max.y) + translation);
            }
            // 滚动容器在绘制和输入路由时平移保留子节点；
            // 平台输入法候选窗口使用相同坐标空间。
            let child_translation = translation + widget.children_translation();
            let mut caret = None;
            widget.visit_children(&mut |child| {
                if child.id() == path[1] {
                    caret = caret_on_path(child, &path[1..], child_translation);
                }
            });
            caret
        }
        caret_on_path(self.root(), path, Vec2::ZERO)
    }
}

pub(super) fn input_is_idle(
    input: &UiInput,
    last_pointer_position: Option<Vec2>,
    window_focused: bool,
) -> bool {
    if input.pointer_pressed
        || input.secondary_pointer_pressed
        || input.secondary_pointer_released
        || input.middle_pointer.is_some()
        || input.activate
        || input.cancel
        || input.text_edit.is_some()
        || input.scroll_delta.length_squared() > f32::EPSILON
        || input.scroll_started
        || input.scroll_ended
        || input
            .window_focused
            .is_some_and(|focused| focused != window_focused)
    {
        return false;
    }
    match input.pointer {
        Some(pointer) => {
            !pointer.pressed && !pointer.released && last_pointer_position == Some(pointer.position)
        }
        None => last_pointer_position.is_none(),
    }
}

pub(super) fn tree_invalidation_excluding(
    widget: &dyn Widget,
    excluded_roots: &HashSet<WidgetId>,
) -> WidgetInvalidation {
    if excluded_roots.is_empty() {
        return tree_invalidation(widget);
    }
    if excluded_roots.contains(&widget.id()) {
        return WidgetInvalidation::Clean;
    }
    let mut invalidation = widget.invalidation();
    if invalidation == WidgetInvalidation::Layout {
        return invalidation;
    }
    widget.visit_children(&mut |child| {
        if invalidation != WidgetInvalidation::Layout {
            invalidation = invalidation.max(tree_invalidation_excluding(child, excluded_roots));
        }
    });
    invalidation
}

/// 一次树推进收集的失效、动画和访问计数，避免为各状态重复遍历整树。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TreeFrameSummary {
    pub(super) invalidation: WidgetInvalidation,
    pub(super) needs_frame: bool,
    pub(super) nodes_visited: u64,
    pub(super) widgets_advanced: u64,
}

pub(super) fn summarize_tree(widget: &dyn Widget) -> TreeFrameSummary {
    let mut summary = TreeFrameSummary {
        invalidation: widget.invalidation(),
        needs_frame: widget.needs_frame(),
        nodes_visited: 1,
        widgets_advanced: 0,
    };
    widget.visit_children(&mut |child| {
        let child = summarize_tree(child);
        summary.invalidation = summary.invalidation.max(child.invalidation);
        summary.needs_frame |= child.needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(child.nodes_visited);
    });
    summary
}

/// 仅绘制的命令刷新可能在上次更新的活动登记落定后开启工作；
/// 此处只发现这些变化，不执行控件代码。
pub(super) fn collect_active_widgets(widget: &dyn Widget, active: &mut HashSet<WidgetId>) {
    if widget.needs_frame() {
        active.insert(widget.id());
    }
    widget.visit_children(&mut |child| collect_active_widgets(child, active));
}

impl Theme {
    /// 将当前场景已校验的主题传给新挂载的控件树，包括折叠或隐藏的后代。
    /// 整个场景换肤仍使用 UI 运行时的 set_theme，以校验令牌并更新声明式样式。
    pub fn apply_to_subtree(&self, widget: &mut dyn Widget) {
        widget.apply_theme(self);
        widget.visit_all_children_mut(&mut |child| self.apply_to_subtree(child));
    }
}

#[cfg(test)]
pub(super) fn append_overlay_layer(base: &mut UiMesh, layer: UiMesh, _bounds: &[Rect]) {
    if layer.is_empty() {
        return;
    }
    let mut compositor = cell_graphics::UiMeshBuilder::new();
    compositor.append_mesh(base);
    compositor.append_mesh(&layer);
    *base = compositor.finish();
}

#[cfg(test)]
pub(super) fn blocking_overlay_path(widget: &dyn Widget, position: Vec2) -> Option<Vec<WidgetId>> {
    let overlays = collect_overlay_manager(widget);
    let index = WidgetTreeIndex::build(widget);
    blocking_overlay_path_from_manager(widget, &index, &overlays, position)
}

fn dispatch_widget_frame(
    widget: &mut dyn Widget,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) {
    let widget_id = widget.id();
    let path = [widget_id];
    let event = UiEvent {
        kind: UiEventKind::Frame {
            delta_seconds: scratch.motion_delta_seconds,
        },
        target: widget_id,
    };
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Target,
        widget_id,
        widget_id,
        &path,
        scratch.focused_widget,
        scratch.focus_visible,
        scratch.motion_theme,
    );
    ctx.set_window_focused(scratch.window_focused.unwrap_or(true));
    widget.handle_event(&mut ctx, &event);
    let (_stopped, output) = ctx.finish();
    merge_event_output(frame, scratch, output, widget_id, &event);
}

/// 只推进活动动画/计时器，并在同次遍历汇总树状态，
/// 避免更新全部控件后再为动画与失效状态各扫描一次全树。
fn advance_widget_frames(
    widget: &mut dyn Widget,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    active_widgets: &mut HashSet<WidgetId>,
) -> TreeFrameSummary {
    let widget_id = widget.id();
    let mut widgets_advanced = 0;
    // 状态变化可能在 `needs_frame()` 为 true 前改变动画目标，
    // 例如 reduced-motion Drawer 从稳定状态开始关闭。
    // 先推进脏控件一次以观察新目标；之后纯动画帧仍跳过干净且不活动的控件。
    if widget.needs_frame() || widget.invalidation().needs_paint() || scratch.event_paint_requested
    {
        dispatch_widget_frame(widget, frame, scratch);
        widgets_advanced = 1;
    }

    let mut summary = TreeFrameSummary {
        invalidation: widget.invalidation(),
        needs_frame: widget.needs_frame(),
        nodes_visited: 1,
        widgets_advanced,
    };
    if summary.needs_frame {
        active_widgets.insert(widget_id);
    }
    widget.visit_children_mut(&mut |child| {
        let child = advance_widget_frames(child, frame, scratch, active_widgets);
        summary.invalidation = summary.invalidation.max(child.invalidation);
        summary.needs_frame |= child.needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(child.nodes_visited);
        summary.widgets_advanced = summary
            .widgets_advanced
            .saturating_add(child.widgets_advanced);
    });
    summary
}

/// 推进持久活动动画登记，无需遍历全树。
/// 公开修改 API 会标记 Scene 为脏，因此只有上一帧活动控件是唯一可能变化来源时才走此路径。
fn advance_active_widget_frames(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    active_widgets: &mut HashSet<WidgetId>,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) -> TreeFrameSummary {
    let paths = active_widgets
        .iter()
        .filter_map(|id| index.active_path(*id).map(|path| (*id, path.to_vec())))
        .collect::<Vec<_>>();
    active_widgets.clear();

    let mut summary = TreeFrameSummary::default();
    for (widget_id, path) in paths {
        let Some((invalidation, needs_frame)) = visit_widget_mut_on_path(root, &path, |widget| {
            dispatch_widget_frame(widget, frame, scratch);
            (widget.invalidation(), widget.needs_frame())
        }) else {
            continue;
        };
        summary.invalidation = summary.invalidation.max(invalidation);
        summary.needs_frame |= needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(1);
        summary.widgets_advanced = summary.widgets_advanced.saturating_add(1);
        if needs_frame {
            active_widgets.insert(widget_id);
        }
    }
    summary
}
