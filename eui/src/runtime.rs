use input::{UiFocusNavigation, UiInputFrame, UiModifiers};
use math::Vec2;

use crate::{
    style::Theme,
    widgets::{PointerState, TextEditState, UiFrame, UiInput, UiScene},
};

/// 控制 UI 场景运行时状态的封装，负责聚合输入并驱动保留模式控件树。
///
/// 调用者可以逐步喂入指针与键盘事件，最后在每帧调用 [`UiRuntime::update`] 来
/// 生成 [`UiFrame`]。如果在处理输出事件时修改了控件树，可再调用 [`UiRuntime::render`]
/// 以重新生成网格数据。
pub struct UiRuntime {
    scene: UiScene,
    pointer_position: Option<Vec2>,
    pointer_down: bool,
    pointer_pressed_event: bool,
    pointer_released_event: bool,
    activate_requested: bool,
    text_edit_state: TextEditState,
    text_edit_pending: bool,
    scroll_delta: Vec2,
    delta_seconds: f32,
}

impl UiRuntime {
    /// 以给定场景创建运行时。
    pub fn new(scene: UiScene) -> Self {
        Self {
            scene,
            pointer_position: None,
            pointer_down: false,
            pointer_pressed_event: false,
            pointer_released_event: false,
            activate_requested: false,
            text_edit_state: TextEditState::default(),
            text_edit_pending: false,
            scroll_delta: Vec2::ZERO,
            delta_seconds: 0.0,
        }
    }

    /// 访问场景以读取布局或层级信息。
    pub fn scene(&self) -> &UiScene {
        &self.scene
    }

    /// 可变访问场景，用于在处理事件时更新控件状态。
    pub fn scene_mut(&mut self) -> &mut UiScene {
        &mut self.scene
    }

    /// Returns the complete runtime theme currently applied to managed widgets.
    pub fn theme(&self) -> Theme {
        self.scene.theme()
    }

    /// Applies a new theme without rebuilding the widget tree or losing state.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), crate::style::ThemeValidationError> {
        self.scene.set_theme(theme)
    }

    /// 返回共享字体图集，便于渲染后端同步纹理数据。
    pub fn font_atlas(&self) -> crate::SharedFontAtlas {
        self.scene.font_atlas()
    }

    /// Configures application fonts while preserving the runtime and widget tree.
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
    }

    /// 指针离开画布时调用，清除当前位置。
    pub fn pointer_left(&mut self) {
        self.pointer_position = None;
    }

    /// 指针按下，记录当前帧的按下事件。
    pub fn pointer_pressed(&mut self) {
        self.pointer_down = true;
        self.pointer_pressed_event = true;
    }

    /// 指针抬起，记录当前帧的抬起事件。
    pub fn pointer_released(&mut self) {
        self.pointer_down = false;
        self.pointer_released_event = true;
    }

    /// 累积下一帧要消费的逻辑像素滚动量。
    pub fn scroll(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.scroll_delta += delta;
        }
    }

    /// Accumulates normalized frame time for interaction animations.
    pub fn advance_time(&mut self, delta_seconds: f32) {
        if delta_seconds.is_finite() && delta_seconds >= 0.0 {
            self.delta_seconds += delta_seconds;
        }
    }

    /// Whether the retained scene still needs a paced host frame to observe or
    /// finish a transition. This includes targets changed by application code
    /// after the previous [`UiFrame`](crate::UiFrame) was produced.
    pub fn needs_frame(&self) -> bool {
        self.scene.needs_frame()
    }

    /// 请求触发激活事件（通常对应 Space/Enter）。
    pub fn activate(&mut self) {
        self.activate_requested = true;
    }

    /// Moves visible keyboard focus to the next focusable widget on the next update.
    pub fn focus_next(&mut self) {
        self.scene.request_focus_next();
    }

    /// Moves visible keyboard focus to the previous focusable widget on the next update.
    pub fn focus_previous(&mut self) {
        self.scene.request_focus_previous();
    }

    /// Focuses one stable widget on the next update.
    pub fn focus_widget(&mut self, widget: crate::WidgetId) {
        self.scene.request_focus(widget);
    }

    /// 提交当前文本输入内容。
    pub fn submit_text(&mut self) {
        self.text_edit_state.submit = true;
        self.text_edit_pending = true;
    }

    /// 向文本输入缓冲追加内容。
    pub fn insert_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        let insert = self.text_edit_state.insert.get_or_insert_with(String::new);
        insert.push_str(&filtered);
        self.text_edit_pending = true;
    }

    /// 执行退格操作。
    pub fn backspace(&mut self) {
        self.text_edit_state.backspace += 1;
        self.text_edit_pending = true;
    }

    /// 执行删除操作。
    pub fn delete(&mut self) {
        self.text_edit_state.delete += 1;
        self.text_edit_pending = true;
    }

    /// 将光标向左移动一步。
    pub fn move_left(&mut self) {
        self.text_edit_state.move_left += 1;
        self.text_edit_pending = true;
    }

    /// 将光标向右移动一步。
    pub fn move_right(&mut self) {
        self.text_edit_state.move_right += 1;
        self.text_edit_pending = true;
    }

    /// 将光标移动到文本起始位置。
    pub fn move_to_start(&mut self) {
        self.text_edit_state.move_to_start = true;
        self.text_edit_pending = true;
    }

    /// 将光标移动到文本末尾。
    pub fn move_to_end(&mut self) {
        self.text_edit_state.move_to_end = true;
        self.text_edit_pending = true;
    }

    /// 选中当前获得焦点的文本输入框中的全部文字。
    pub fn select_all(&mut self) {
        self.text_edit_state.select_all = true;
        self.text_edit_pending = true;
    }

    /// Drives one frame from the canonical, platform-independent input snapshot.
    ///
    /// This is the primary input boundary for EUI. Platform adapters produce a
    /// single [`UiInputFrame`], and EUI converts it directly into scene input
    /// without replaying the frame through imperative runtime methods.
    pub fn update_with_input(&mut self, size: Vec2, input: &UiInputFrame) -> UiFrame {
        for navigation in input.focus_navigation() {
            match navigation {
                UiFocusNavigation::Next => self.scene.request_focus_next(),
                UiFocusNavigation::Previous => self.scene.request_focus_previous(),
            }
        }

        let pointer = input.pointer_position().map(|position| PointerState {
            position,
            pressed: input.pointer_down(),
            released: input.pointer_released(),
        });
        let text_edit = text_edit_from_input(input);

        self.scene.update(
            size,
            UiInput {
                pointer,
                pointer_pressed: input.pointer_pressed(),
                secondary_pointer_pressed: input.secondary_pointer_pressed(),
                secondary_pointer_released: input.secondary_pointer_released(),
                activate: input.activate_requested(),
                cancel: input.cancel_requested(),
                text_edit,
                scroll_delta: input.scroll_delta(),
                delta_seconds: input.delta_seconds(),
                modifiers: input.modifiers(),
                window_focused: input.window_focused(),
            },
        )
    }

    /// 推进一帧，根据累积的输入驱动场景并返回渲染结果与控件事件。
    pub fn update(&mut self, size: Vec2) -> UiFrame {
        // 输入在这里集中消费一次，之后由场景统一命中测试和分发事件。
        let pointer = self.pointer_position.map(|position| PointerState {
            position,
            pressed: self.pointer_down,
            released: self.pointer_released_event,
        });

        let text_edit = if self.text_edit_pending {
            Some(self.text_edit_state.clone())
        } else {
            None
        };

        let frame = self.scene.update(
            size,
            UiInput {
                pointer,
                pointer_pressed: self.pointer_pressed_event,
                secondary_pointer_pressed: false,
                secondary_pointer_released: false,
                activate: self.activate_requested,
                cancel: false,
                text_edit,
                scroll_delta: self.scroll_delta,
                delta_seconds: self.delta_seconds,
                modifiers: UiModifiers::default(),
                window_focused: None,
            },
        );

        self.pointer_pressed_event = false;
        self.pointer_released_event = false;
        self.activate_requested = false;
        self.text_edit_state = TextEditState::default();
        self.text_edit_pending = false;
        self.scroll_delta = Vec2::ZERO;
        self.delta_seconds = 0.0;

        frame
    }

    /// 仅执行布局与绘制，用于在外部修改控件后刷新网格数据。
    pub fn render(&mut self, size: Vec2) -> crate::SharedUiMesh {
        // 场景内部会复用缓存；只有脏标记或窗口尺寸变化时才重新生成网格。
        self.scene.render(size)
    }
}

fn text_edit_from_input(input: &UiInputFrame) -> Option<TextEditState> {
    let mut inserted = input.inserted_text().to_owned();
    if let Some(paste) = input.paste_text() {
        inserted.push_str(paste);
    }
    let state = TextEditState {
        insert: (!inserted.is_empty()).then_some(inserted),
        backspace: input.backspace_count() as usize,
        delete: input.delete_count() as usize,
        move_left: input.move_left_count() as usize,
        move_right: input.move_right_count() as usize,
        move_up: input.move_up_count() as usize,
        move_down: input.move_down_count() as usize,
        move_to_start: input.move_to_start_requested(),
        move_to_end: input.move_to_end_requested(),
        select_all: input.select_all_requested(),
        submit: input.text_submitted(),
        preedit: input.ime_preedit().map(|preedit| preedit.text.clone()),
        preedit_cursor: input.ime_preedit().and_then(|preedit| preedit.cursor),
        copy: input.copy_requested(),
        cut: input.cut_requested(),
        paste: input
            .paste_requested()
            .then(|| input.paste_text().unwrap_or_default().to_owned()),
    };
    (state.insert.is_some()
        || state.backspace != 0
        || state.delete != 0
        || state.move_left != 0
        || state.move_right != 0
        || state.move_up != 0
        || state.move_down != 0
        || state.move_to_start
        || state.move_to_end
        || state.select_all
        || state.submit
        || state.preedit.is_some()
        || state.copy
        || state.cut
        || state.paste.is_some())
    .then_some(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Panel, Text, TextInput, TextStyle};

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

        assert!(!runtime.pointer_pressed_event);
        assert!(!runtime.pointer_released_event);
        assert!(!runtime.activate_requested);
        assert!(runtime.text_edit_state.insert.is_none());
        assert_eq!(runtime.text_edit_state.backspace, 0);
        assert_eq!(runtime.text_edit_state.delete, 0);
        assert_eq!(runtime.text_edit_state.move_left, 0);
        assert_eq!(runtime.text_edit_state.move_right, 0);
        assert!(!runtime.text_edit_state.move_to_start);
        assert!(!runtime.text_edit_state.move_to_end);
        assert!(!runtime.text_edit_state.submit);
        assert!(!runtime.text_edit_pending);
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
