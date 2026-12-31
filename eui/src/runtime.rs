use crate::widgets::scene::{UiFocusRequest, UiInputTransaction};
use crate::{UiCommand, UiCommandEvent, UiEventKind, UiImeEvent, UiKey, UiKeyEvent, UiTextEvent};
use input::{
    UiInputCommand, UiInputEvent, UiInputEventKind, UiInputFrame, UiInputKey, UiModifiers,
    UiPointerButton,
};
use math::Vec2;

use crate::{
    style::Theme,
    widgets::{PointerState, UiFrame, UiInput, UiScene},
};

/// 嵌入应用对原始输入事件的过滤回调：返回 `true` 表示事件已被应用认领。
pub(crate) type UiInputFilter<'a> = dyn FnMut(&mut UiScene, &UiInputEvent) -> bool + 'a;

/// 拥有一个 UI Scene 和待消费输入队列，负责保序输入并驱动保留式控件树。
///
/// 标准 `UiInputFrame` 是主要设备无关边界；运行时只维护 UI 交互与帧时间，
/// 不拥有窗口事件循环、GPU 呈现或项目作者状态。
///
/// 调用者可以逐步喂入指针与键盘事件，最后在每帧调用 [`UiRuntime::update`] 来
/// 生成 [`UiFrame`]。如果在处理输出事件时修改了控件树，可再调用 [`UiRuntime::render`]
/// 以重新生成网格数据。
pub struct UiRuntime {
    scene: UiScene,
    pointer_position: Option<Vec2>,
    pointer_down: bool,
    scroll_touch_active: bool,
    scroll_in_momentum: bool,
    events: Vec<UiInputTransaction>,
    delta_seconds: f32,
    platform_actions: Vec<(usize, crate::semantics::QueuedSemanticsAction)>,
}

impl UiRuntime {
    /// 以给定场景创建运行时。
    pub fn new(scene: UiScene) -> Self {
        Self {
            scene,
            pointer_position: None,
            pointer_down: false,
            scroll_touch_active: false,
            scroll_in_momentum: false,
            events: Vec::new(),
            delta_seconds: 0.0,
            platform_actions: Vec::new(),
        }
    }

    /// 把辅助技术动作加入同一条保序事务流。
    pub fn perform_semantics_action(&mut self, request: crate::SemanticsActionRequest) {
        let mut transaction = self.idle_transaction();
        transaction.accessibility = Some(crate::semantics::QueuedSemanticsAction::plain(request));
        self.events.push(transaction);
    }

    /// 在下一份标准输入帧的 `event_count` 个事件之后插入宿主动作。
    /// 宿主收到动作时、继续采集窗口事件前记录该数量；同一位置按到达顺序保留。
    pub fn perform_semantics_action_after_input(
        &mut self,
        request: crate::SemanticsActionRequest,
        event_count: usize,
    ) {
        self.platform_actions.push((
            event_count,
            crate::semantics::QueuedSemanticsAction::plain(request),
        ));
    }

    /// 查询是否还有命令式事务或待插入平台动作，用于避免把受保护操作混入已有输入。
    pub fn has_pending_input_transactions(&self) -> bool {
        !self.events.is_empty() || !self.platform_actions.is_empty()
    }

    /// 把一个独立且带保护条件的动作加入原输入事务流。
    /// 实时保护条件仅在场景实际消费该动作时校验。
    pub fn perform_guarded_semantics_action_after_input(
        &mut self,
        request: crate::SemanticsActionRequest,
        event_count: usize,
        guard: crate::GuardedSemanticsAction,
    ) -> Result<crate::SemanticsDispatchTicket, crate::SemanticsQueueError> {
        use crate::{SemanticsAction as A, SemanticsQueueError as E};
        guard.limits.validate().map_err(|_| E::BudgetExceeded)?;
        if event_count != 0 {
            return Err(E::InvalidPosition);
        }
        if self.has_pending_input_transactions() {
            return Err(E::Busy);
        }
        match &request.action {
            A::Focus | A::Activate => {}
            A::SetValue(value) if value.len() <= guard.limits.string_bytes => {}
            A::SetValue(_) => return Err(E::BudgetExceeded),
            _ => return Err(E::UnsupportedAction),
        }
        let ticket = crate::SemanticsDispatchTicket::new();
        self.platform_actions.push((
            0,
            crate::semantics::QueuedSemanticsAction {
                request,
                guarded: Some((guard, ticket.clone())),
            },
        ));
        Ok(ticket)
    }

    /// 退役尚未发布的交互；已接受的作者 Command 不归此运行时所有。
    pub fn retire_display_input(&mut self) {
        for transaction in self.events.drain(..) {
            if let Some(action) = transaction.accessibility {
                action.reject(crate::SemanticsRejection::TargetUnavailable);
            }
        }
        for (_, action) in self.platform_actions.drain(..) {
            action.reject(crate::SemanticsRejection::TargetUnavailable);
        }
        self.pointer_position = None;
        self.pointer_down = false;
        self.delta_seconds = 0.0;
        self.scene.retire_display_input();
    }

    /// 访问场景以读取布局或层级信息。
    pub fn scene(&self) -> &UiScene {
        &self.scene
    }

    /// 可变访问场景，用于在处理事件时更新控件状态。
    pub fn scene_mut(&mut self) -> &mut UiScene {
        &mut self.scene
    }

    /// 返回当前已应用到托管控件的完整运行时主题。
    pub fn theme(&self) -> Theme {
        self.scene.theme()
    }

    /// 原位切换主题，保留控件树及其状态。
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), crate::style::ThemeValidationError> {
        self.scene.set_theme(theme)
    }

    /// 返回共享字体图集，便于渲染后端同步纹理数据。
    pub fn font_atlas(&self) -> crate::SharedFontAtlas {
        self.scene.font_atlas()
    }

    /// 配置应用字体，保留运行时与控件树。
    pub fn configure_fonts<R>(
        &mut self,
        configure: impl FnOnce(&mut crate::FontManager) -> R,
    ) -> R {
        self.scene.configure_fonts(configure)
    }

    /// 设置显示器缩放倍率，让字体图集按真实设备像素生成。
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        self.scene.set_scale_factor(scale_factor)
    }

    /// 返回共享图片图集。
    pub fn image_atlas(&self) -> crate::SharedImageAtlas {
        self.scene.image_atlas()
    }

    /// 更新指针位置。
    pub fn pointer_moved(&mut self, position: Vec2) {
        self.pointer_position = Some(position);
        self.push_event(UiInputEventKind::PointerMove);
    }

    /// 指针离开画布时调用，清除当前位置。
    pub fn pointer_left(&mut self) {
        self.pointer_position = None;
        self.push_event(UiInputEventKind::PointerLeave);
    }

    /// 指针按下，记录当前帧的按下事件。
    pub fn pointer_pressed(&mut self) {
        self.pointer_down = true;
        self.push_event(UiInputEventKind::PointerButton {
            button: UiPointerButton::Primary,
            pressed: true,
        });
    }

    /// 指针抬起，记录当前帧的抬起事件。
    pub fn pointer_released(&mut self) {
        self.pointer_down = false;
        self.push_event(UiInputEventKind::PointerButton {
            button: UiPointerButton::Primary,
            pressed: false,
        });
    }

    /// 累积下一帧要消费的逻辑像素滚动量。
    pub fn scroll(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.push_event(UiInputEventKind::Wheel(delta));
        }
    }

    /// 累计归一化帧时间，用于交互动画。
    pub fn advance_time(&mut self, delta_seconds: f32) {
        if delta_seconds.is_finite() && delta_seconds >= 0.0 {
            self.delta_seconds += delta_seconds;
        }
    }

    /// 保留场景是否仍需宿主按节奏提供帧，以观察或完成过渡。
    /// 也包括上一份 [`UiFrame`] 生成后应用代码修改的目标状态。
    pub fn needs_frame(&self) -> bool {
        self.scene.needs_frame()
    }

    /// 请求一次完整激活；真实按下/松开由 UiInputCollector 单独表达。
    pub fn activate(&mut self) {
        self.push_key(UiInputKey::Space);
        self.push_key_release(UiInputKey::Space);
    }

    /// 在下一次更新时把可见键盘焦点移到下一个可聚焦控件。
    pub fn focus_next(&mut self) {
        self.push_focus(UiFocusRequest::Next);
    }

    /// 在下一次更新时把可见键盘焦点移到上一个可聚焦控件。
    pub fn focus_previous(&mut self) {
        self.push_focus(UiFocusRequest::Previous);
    }

    /// 在下一次更新时聚焦指定稳定身份的控件。
    pub fn focus_widget(&mut self, widget: crate::WidgetId) {
        self.push_focus(UiFocusRequest::Widget(widget));
    }

    /// 提交当前文本输入内容。
    pub fn submit_text(&mut self) {
        self.push_key(UiInputKey::Enter);
        self.push_key_release(UiInputKey::Enter);
    }

    /// 向文本输入缓冲追加内容。
    pub fn insert_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        self.push_event(UiInputEventKind::Text(filtered));
    }

    /// 执行退格操作。
    pub fn backspace(&mut self) {
        self.push_key(UiInputKey::Backspace);
    }

    /// 执行删除操作。
    pub fn delete(&mut self) {
        self.push_key(UiInputKey::Delete);
    }

    /// 将光标向左移动一步。
    pub fn move_left(&mut self) {
        self.push_key(UiInputKey::ArrowLeft);
    }

    /// 将光标向右移动一步。
    pub fn move_right(&mut self) {
        self.push_key(UiInputKey::ArrowRight);
    }

    /// 将光标移动到文本起始位置。
    pub fn move_to_start(&mut self) {
        self.push_key(UiInputKey::Home);
    }

    /// 将光标移动到文本末尾。
    pub fn move_to_end(&mut self) {
        self.push_key(UiInputKey::End);
    }

    /// 选中当前获得焦点的文本输入框中的全部文字。
    pub fn select_all(&mut self) {
        self.push_event(UiInputEventKind::Command {
            command: UiInputCommand::SelectAll,
            text: None,
        });
    }

    /// 从标准、平台无关的输入快照驱动一帧。
    ///
    /// 这是 EUI 的主要输入边界。平台适配器生成一份 [`UiInputFrame`]，
    /// EUI 直接将其转换为场景输入，不经命令式运行时方法重放。
    pub fn update_with_input(&mut self, size: Vec2, input: &UiInputFrame) -> UiFrame {
        self.update_with_pointer_preparation(size, input, None)
    }

    /// 在每次主键按下、焦点转移之前更新交互资格。此时同批较早的文本和 IME 事件已经生效。
    pub fn update_with_pointer_preparation(
        &mut self,
        size: Vec2,
        input: &UiInputFrame,
        before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
    ) -> UiFrame {
        self.update_with_input_filter(size, input, before_pointer_press, None)
    }

    /// Offers the original canonical input to an embedded application after
    /// earlier transactions settle. A claimed event is omitted from Widget dispatch.
    pub fn update_with_input_filter(
        &mut self,
        size: Vec2,
        input: &UiInputFrame,
        before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
        mut filter: Option<&mut UiInputFilter<'_>>,
    ) -> UiFrame {
        // 本次调用前排队的应用焦点请求先于平台事件流落定。
        // 平台事件流严格按序且只消费一次。
        let mut transactions = std::mem::take(&mut self.events);
        let mut actions = std::mem::take(&mut self.platform_actions);
        if !input.events().is_empty() || !transactions.is_empty() || actions.len() != 1 {
            for (_, action) in &actions {
                action.reject(crate::SemanticsRejection::InputConflict);
            }
        }
        actions.sort_by_key(|(position, _)| *position);
        let mut actions = actions.into_iter().peekable();
        let mut sources = Vec::new();
        for position in 0..=input.events().len() {
            while let Some((_, request)) =
                actions.next_if(|(at, _)| (*at).min(input.events().len()) <= position)
            {
                let mut transaction = self.idle_transaction();
                transaction.accessibility = Some(request);
                transactions.push(transaction);
            }
            if let Some(event) = input.events().get(position) {
                match &event.kind {
                    UiInputEventKind::Gesture {
                        gesture: input::UiGesture::Scroll,
                        phase: input::UiGesturePhase::Started,
                    } => {
                        self.scroll_touch_active = true;
                        self.scroll_in_momentum = false;
                    }
                    UiInputEventKind::Gesture {
                        gesture: input::UiGesture::Scroll,
                        phase: input::UiGesturePhase::Ended | input::UiGesturePhase::Cancelled,
                    } => {
                        self.scroll_touch_active = false;
                    }
                    UiInputEventKind::Gesture {
                        gesture: input::UiGesture::ScrollMomentum,
                        phase: input::UiGesturePhase::Started,
                    } => {
                        self.scroll_touch_active = false;
                        self.scroll_in_momentum = true;
                    }
                    UiInputEventKind::Gesture {
                        gesture: input::UiGesture::ScrollMomentum,
                        phase: input::UiGesturePhase::Ended | input::UiGesturePhase::Cancelled,
                    } => {
                        self.scroll_in_momentum = false;
                    }
                    UiInputEventKind::WindowFocus(false) => {
                        self.scroll_touch_active = false;
                        self.scroll_in_momentum = false;
                    }
                    _ => {}
                }
                let mut transaction = transaction_from_event(event);
                if let Some(tx) = &mut transaction
                    && tx.input.touchpad_scroll
                {
                    tx.input.scroll_touch_active = self.scroll_touch_active;
                    tx.input.scroll_momentum = self.scroll_in_momentum;
                }
                if filter.is_some()
                    && (event.key_binding.is_some()
                        || matches!(
                            event.kind,
                            UiInputEventKind::WindowFocus(_)
                                | UiInputEventKind::PointerButton { .. }
                                | UiInputEventKind::PointerMove
                                | UiInputEventKind::PointerLeave
                                | UiInputEventKind::Wheel(_)
                                | UiInputEventKind::TouchpadScroll(_)
                                | UiInputEventKind::Pinch(_)
                                | UiInputEventKind::Gesture { .. }
                        ))
                {
                    sources.push((transactions.len(), event, transaction.is_none()));
                    transactions.push(transaction.unwrap_or_else(|| self.idle_transaction()));
                } else if let Some(transaction) = transaction {
                    transactions.push(transaction);
                }
            }
        }
        self.pointer_position = input.pointer_position();
        self.pointer_down = input.pointer_down();
        if transactions.is_empty() {
            transactions.push(self.idle_transaction());
        }
        self.delta_seconds = 0.0;
        let filter_active = !sources.is_empty();
        let mut sources = sources.into_iter().peekable();
        let mut observe = |index, scene: &mut UiScene| {
            sources
                .next_if(|(position, _, _)| *position == index)
                .is_some_and(|(_, event, unhandled)| {
                    filter.as_mut().is_some_and(|filter| filter(scene, event)) || unhandled
                })
        };
        self.scene.update_transactions_with_paint_mode(
            size,
            transactions,
            input.delta_seconds(),
            false,
            before_pointer_press,
            filter_active.then_some(&mut observe),
        )
    }

    /// 按调用顺序消费命令式事件，随后推进并绘制一次。
    pub fn update(&mut self, size: Vec2) -> UiFrame {
        let actions = std::mem::take(&mut self.platform_actions);
        if !self.events.is_empty() || actions.len() != 1 {
            for (_, action) in &actions {
                action.reject(crate::SemanticsRejection::InputConflict);
            }
        }
        for (_, request) in actions {
            let mut transaction = self.idle_transaction();
            transaction.accessibility = Some(request);
            self.events.push(transaction);
        }
        let mut transactions = std::mem::take(&mut self.events);
        if transactions.is_empty() {
            transactions.push(self.idle_transaction());
        }
        let delta_seconds = std::mem::take(&mut self.delta_seconds);
        self.scene
            .update_transactions(size, transactions, delta_seconds)
    }

    fn idle_transaction(&self) -> UiInputTransaction {
        UiInputTransaction {
            pointer_move: false,
            input: UiInput {
                pointer: self.pointer_position.map(|position| PointerState {
                    position,
                    pressed: self.pointer_down,
                    released: false,
                }),
                ..UiInput::default()
            },
            focus: None,
            accessibility: None,
            semantic: Some(Vec::new()),
        }
    }

    fn push_event(&mut self, kind: UiInputEventKind) {
        let event = UiInputEvent {
            kind,
            key_binding: None,
            pointer_binding_consumed: false,
            pointer_position: self.pointer_position,
            pointer_meta: input::UiPointerMeta::default(),
            pointer_down: self.pointer_down,
            secondary_pointer_down: false,
            modifiers: UiModifiers::default(),
        };
        if let Some(transaction) = transaction_from_event(&event) {
            self.events.push(transaction);
        }
    }

    fn push_key(&mut self, key: UiInputKey) {
        self.push_event(UiInputEventKind::Key {
            key,
            pressed: true,
            repeat: false,
        });
    }

    fn push_key_release(&mut self, key: UiInputKey) {
        self.push_event(UiInputEventKind::Key {
            key,
            pressed: false,
            repeat: false,
        });
    }

    fn push_focus(&mut self, focus: UiFocusRequest) {
        let mut transaction = self.idle_transaction();
        transaction.focus = Some(focus);
        self.events.push(transaction);
    }

    /// 仅执行布局与绘制，用于在外部修改控件后刷新网格数据。
    pub fn render(&mut self, size: Vec2) -> crate::SharedUiMesh {
        // 场景内部会复用缓存；只有脏标记或窗口尺寸变化时才重新生成网格。
        self.scene.render(size)
    }

    /// 以双网格拆分方式渲染当前场景，避免浮层存在时在 CPU 侧克隆基础网格。
    pub fn render_split(
        &mut self,
        size: Vec2,
    ) -> (crate::SharedUiMesh, Option<crate::SharedUiMesh>) {
        self.scene.render_split(size)
    }

    /// 按稳定选择器查找运行 `WidgetId`。
    pub fn widget_by_test_id(&self, test_id: &str) -> Option<crate::WidgetId> {
        self.scene.widget_by_test_id(test_id)
    }

    /// 按稳定选择器读取当前活动语义树中的节点快照。
    pub fn find_semantics_by_test_id(&self, test_id: &str) -> Option<crate::SemanticsNode> {
        self.scene.find_semantics_by_test_id(test_id)
    }

    /// 按组合条件在当前活动语义树中检索匹配节点。
    pub fn query_semantics(&self, query: &crate::SemanticsQuery<'_>) -> Vec<crate::SemanticsNode> {
        self.scene.query_semantics(query)
    }

    /// 导出带 `test_id`、几何边界、状态与可执行动作的 JSON 语义树。
    pub fn dump_semantics_json(&self) -> Option<serde_json::Value> {
        self.scene.dump_semantics_json()
    }
}

/// 使用与 `UiRuntime::update_with_input` 完全相同的语义映射转换一个标准 Input 事件。
/// 适配器不暴露 Widget 身份、辅助功能授权或平台键码；应用命令返回 None。
pub fn canonical_input_event(event: &UiInputEvent) -> Option<(UiInput, Vec<UiEventKind>)> {
    let transaction = transaction_from_event(event)?;
    let mut events = transaction.semantic.unwrap_or_default();
    match transaction.focus {
        Some(UiFocusRequest::Next) => {
            events.push(UiEventKind::FocusNavigation(input::UiFocusNavigation::Next))
        }
        Some(UiFocusRequest::Previous) => events.push(UiEventKind::FocusNavigation(
            input::UiFocusNavigation::Previous,
        )),
        Some(UiFocusRequest::Widget(_)) => return None,
        None => {}
    }
    Some((transaction.input, events))
}

fn transaction_from_event(event: &UiInputEvent) -> Option<UiInputTransaction> {
    let mut input = UiInput {
        pointer: event.pointer_position.map(|position| PointerState {
            position,
            pressed: event.pointer_down,
            released: false,
        }),
        modifiers: event.modifiers,
        ..UiInput::default()
    };
    let mut focus = None;
    let mut semantic = Vec::new();
    let keypad = event
        .key_binding
        .as_ref()
        .filter(|binding| binding.pressed && !binding.cancelled)
        .and_then(|binding| Some((binding.stroke?.keypad_key()?, binding.repeat)));
    match &event.kind {
        UiInputEventKind::KeyBindingOnly if keypad.is_some() => {}
        UiInputEventKind::Gesture {
            gesture: input::UiGesture::Scroll,
            phase: input::UiGesturePhase::Started,
        } => {
            input.scroll_started = true;
            input.scroll_touch_active = true;
        }
        UiInputEventKind::Gesture {
            gesture: input::UiGesture::Scroll,
            phase: input::UiGesturePhase::Ended | input::UiGesturePhase::Cancelled,
        } => {
            input.scroll_ended = true;
        }
        UiInputEventKind::KeyBindingOnly | UiInputEventKind::Gesture { .. } => return None,
        UiInputEventKind::PointerMove => {}
        UiInputEventKind::PointerLeave => input.pointer = None,
        UiInputEventKind::PointerButton { button, pressed } => match (button, pressed) {
            (UiPointerButton::Primary, true) => input.pointer_pressed = true,
            (UiPointerButton::Primary, false) => {
                if let Some(pointer) = &mut input.pointer {
                    pointer.released = true;
                }
            }
            (UiPointerButton::Secondary, true) => input.secondary_pointer_pressed = true,
            (UiPointerButton::Secondary, false) => input.secondary_pointer_released = true,
            (UiPointerButton::Middle, pressed) => input.middle_pointer = Some(*pressed),
            // 侧键（Back / Forward）暂保留在有序事件流中，供宿主/上层绑定按需消费。
            (UiPointerButton::Back | UiPointerButton::Forward, _) => return None,
        },
        UiInputEventKind::Wheel(delta) => input.scroll_delta = *delta,
        UiInputEventKind::TouchpadScroll(delta) => {
            input.touchpad_scroll = true;
            input.scroll_delta = *delta;
        }
        UiInputEventKind::Pinch(delta) => {
            if delta.is_finite()
                && let Some(position) = event.pointer_position
            {
                semantic.push(UiEventKind::Zoom {
                    position,
                    factor: f64::from(*delta).clamp(-1.0, 1.0).exp(),
                });
            }
        }
        UiInputEventKind::WindowFocus(focused) => input.window_focused = Some(*focused),
        UiInputEventKind::Text(text) => {
            semantic.push(UiEventKind::Text(UiTextEvent { text: text.clone() }))
        }
        UiInputEventKind::Ime(preedit) => semantic.push(UiEventKind::Ime(UiImeEvent {
            preedit: preedit.text.clone(),
            cursor: preedit.cursor,
        })),
        UiInputEventKind::Key {
            key: UiInputKey::Character(key),
            pressed,
            repeat,
        } => {
            semantic.push(UiEventKind::KeyState {
                key: UiInputKey::Character(key.clone()),
                pressed: *pressed,
                repeat: *repeat,
                modifiers: event.modifiers,
            });
        }
        UiInputEventKind::Modifiers => semantic.push(UiEventKind::Modifiers(event.modifiers)),
        UiInputEventKind::Key {
            key,
            pressed: true,
            repeat,
        } => {
            let input_key = key;
            let key = match key {
                UiInputKey::Tab => {
                    focus = Some(if event.modifiers.shift {
                        UiFocusRequest::Previous
                    } else {
                        UiFocusRequest::Next
                    });
                    None
                }
                UiInputKey::Escape => {
                    input.cancel = true;
                    Some(UiKey::Escape)
                }
                UiInputKey::Enter => Some(UiKey::Enter),
                UiInputKey::Space => Some(UiKey::Space),
                UiInputKey::Backspace => Some(UiKey::Backspace),
                UiInputKey::Delete => Some(UiKey::Delete),
                UiInputKey::ArrowLeft => Some(UiKey::ArrowLeft),
                UiInputKey::ArrowRight => Some(UiKey::ArrowRight),
                UiInputKey::ArrowUp => Some(UiKey::ArrowUp),
                UiInputKey::ArrowDown => Some(UiKey::ArrowDown),
                UiInputKey::Home => Some(UiKey::Home),
                UiInputKey::End => Some(UiKey::End),
                UiInputKey::PageUp => Some(UiKey::PageUp),
                UiInputKey::PageDown => Some(UiKey::PageDown),
                UiInputKey::F2 | UiInputKey::Character(_) => return None,
            };
            if let Some(key) = key {
                // 手势与连续调节控件需要独立于操作次数的重复按键边沿；
                // 文本和光标消费者的操作次数仍为一。
                if matches!(
                    key,
                    UiKey::Enter
                        | UiKey::Space
                        | UiKey::ArrowLeft
                        | UiKey::ArrowRight
                        | UiKey::ArrowUp
                        | UiKey::ArrowDown
                        | UiKey::Home
                        | UiKey::End
                        | UiKey::PageUp
                        | UiKey::PageDown
                ) {
                    semantic.push(UiEventKind::KeyState {
                        key: input_key.clone(),
                        pressed: true,
                        repeat: *repeat,
                        modifiers: event.modifiers,
                    });
                }
                semantic.push(UiEventKind::Key(UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: event.modifiers,
                }));
            }
        }
        UiInputEventKind::Command { command, text } => {
            let command = match command {
                UiInputCommand::SelectAll => Some(UiCommand::SelectAll),
                UiInputCommand::Copy => Some(UiCommand::Copy),
                UiInputCommand::Cut => Some(UiCommand::Cut),
                UiInputCommand::Paste => Some(UiCommand::Paste),
                // 应用命令留在 InputFrame 中，禁止重复分发。
                _ => None,
            };
            if let Some(command) = command {
                semantic.push(UiEventKind::Command(UiCommandEvent {
                    command,
                    text: text.clone(),
                }));
            } else if keypad.is_none() {
                return None;
            }
        }
        UiInputEventKind::Key {
            key,
            pressed: false,
            repeat,
        } => {
            // 命名按键的释放用于确认持续的键盘手势。
            // 按下仍只产生一个 UiKey 事件；激活与导航键还携带上述 KeyState 重复元数据。
            semantic.push(UiEventKind::KeyState {
                key: key.clone(),
                pressed: false,
                repeat: *repeat,
                modifiers: event.modifiers,
            });
        }
    }
    if let Some((key, repeat)) = keypad {
        semantic.push(UiEventKind::Keypad {
            key,
            modifiers: event.modifiers,
            repeat,
        });
    }
    Some(UiInputTransaction {
        pointer_move: matches!(event.kind, UiInputEventKind::PointerMove),
        accessibility: None,
        input,
        focus,
        semantic: Some(semantic),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Panel, Text, TextInput, TextStyle};

    #[test]
    fn canonical_adapter_preserves_ime_navigation_and_omits_application_commands() {
        let event = |kind| UiInputEvent {
            kind,
            key_binding: None,
            pointer_binding_consumed: false,
            pointer_position: Some(Vec2::new(4., 8.)),
            pointer_meta: input::UiPointerMeta::default(),
            pointer_down: true,
            secondary_pointer_down: false,
            modifiers: UiModifiers {
                shift: true,
                ..Default::default()
            },
        };
        let (pointer, ime) =
            canonical_input_event(&event(UiInputEventKind::Ime(input::UiImePreedit {
                text: "拼音".into(),
                cursor: Some((0, 6)),
            })))
            .unwrap();
        assert!(pointer.pointer.unwrap().pressed);
        assert!(
            matches!(&ime[..], [UiEventKind::Ime(value)] if value.preedit == "拼音" && value.cursor == Some((0,6)))
        );
        let (_, navigation) = canonical_input_event(&event(UiInputEventKind::Key {
            key: UiInputKey::Tab,
            pressed: true,
            repeat: false,
        }))
        .unwrap();
        assert!(matches!(
            &navigation[..],
            [UiEventKind::FocusNavigation(
                input::UiFocusNavigation::Previous
            )]
        ));
        assert!(
            canonical_input_event(&event(UiInputEventKind::Command {
                command: UiInputCommand::Undo,
                text: None
            }))
            .is_none()
        );
    }

    #[test]
    fn update_resets_transient_flags() {
        let mut panel = Panel::new();
        panel.push(Text::new("hello", TextStyle::default()));
        let mut runtime = UiRuntime::new(UiScene::new(panel));

        runtime.pointer_moved(Vec2::new(10.0, 20.0));
        runtime.pointer_pressed();
        runtime.pointer_released();
        runtime.activate();
        runtime.insert_text("abc");
        runtime.backspace();
        runtime.delete();
        runtime.move_left();
        runtime.move_right();
        runtime.move_to_start();
        runtime.move_to_end();
        runtime.advance_time(0.016);

        let frame = runtime.update(Vec2::new(200.0, 100.0));
        assert!(!frame.mesh.vertices.is_empty() || !frame.mesh.glyphs.is_empty());

        assert!(runtime.events.is_empty());
        assert_eq!(runtime.delta_seconds, 0.0);
        assert_eq!(runtime.pointer_position, Some(Vec2::new(10.0, 20.0)));
        assert!(!runtime.pointer_down);
    }

    #[test]
    fn render_reuses_scene_layout() {
        let mut panel = Panel::new();
        panel.push(Text::new("mesh", TextStyle::default()));
        let mut runtime = UiRuntime::new(UiScene::new(panel));

        let first = runtime.render(Vec2::new(64.0, 64.0));
        assert!(!first.vertices.is_empty() || !first.glyphs.is_empty());

        let cached = runtime.update(Vec2::new(64.0, 64.0));
        assert!(!cached.mesh_changed);
        assert!(std::sync::Arc::ptr_eq(&first, &cached.mesh));

        runtime.pointer_moved(Vec2::new(1.0, 1.0));
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(64.0, 64.0));
        let second = runtime.render(Vec2::new(64.0, 64.0));
        assert!(!second.vertices.is_empty() || !second.glyphs.is_empty());
    }

    #[test]
    fn stable_widget_focus_request_targets_text_input() {
        let mut panel = Panel::new();
        let first = panel.push(TextInput::new());
        let second = panel.push(TextInput::new());
        let mut runtime = UiRuntime::new(UiScene::new(panel));

        runtime.focus_widget(second);
        runtime.update(Vec2::new(480.0, 160.0));

        assert_eq!(runtime.scene().focused_widget(), Some(second));
        assert_ne!(runtime.scene().focused_widget(), Some(first));
    }
}
