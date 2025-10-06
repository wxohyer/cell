use std::any::Any;

use math::{Rect, Vec2};
use uuid::Uuid;

/// UI 组件统一使用的 ID 类型
pub type WidgetId = Uuid;

/// 所有 UI 控件必须实现的基础接口
pub trait Widget: Any {
    /// 控件唯一标识
    fn id(&self) -> WidgetId;
    /// 返回在理想情况下的尺寸，用于布局
    fn preferred_size(&self) -> Vec2;
    /// 根据父布局给出的矩形重新计算自身与子控件位置
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    /// 控件在画布上的实际矩形
    fn bounds(&self) -> Rect;
    /// 将绘制命令写入渲染器
    fn render(&self, renderer: &mut crate::renderer::Renderer);
    /// 控件当前是否需要重新生成几何
    fn is_dirty(&self) -> bool;
    /// 渲染完成后清除脏标记
    fn mark_clean(&mut self);
    /// 允许向下转型
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub type WidgetRef = Box<dyn Widget>;

/// 指针状态，用于描述鼠标（或手指）与控件的关系
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub position: Vec2,
    pub pressed: bool,
    pub released: bool,
}

/// 控件更新交互时使用的统一结构
#[derive(Clone, Debug, Default)]
pub struct WidgetInteraction {
    pub pointer: Option<PointerState>,
    pub focus: bool,
    pub activate: bool,
    pub text_edit: Option<TextEditState>,
}

/// 描述文本输入控件在一帧内的编辑指令
#[derive(Clone, Debug, Default)]
pub struct TextEditState {
    /// 新插入的文本（处理连续输入）。
    pub insert: Option<String>,
    /// 需要执行的退格次数。
    pub backspace: usize,
    /// 需要执行的删除次数。
    pub delete: usize,
    /// 光标向左移动的步数。
    pub move_left: usize,
    /// 光标向右移动的步数。
    pub move_right: usize,
    /// 是否将光标移动到文本起始。
    pub move_to_start: bool,
    /// 是否将光标移动到文本末尾。
    pub move_to_end: bool,
    /// 是否提交当前文本内容（通常对应 Enter）。
    pub submit: bool,
}

/// 估算文本尺寸：用于布局阶段的粗略计算
pub fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    let advance = font_size * 0.6;
    let line_height = font_size * 1.2;

    let mut max_width: f32 = 0.0;
    let mut current_width: f32 = 0.0;
    let mut lines = 1;

    for ch in text.chars() {
        if ch == '\n' {
            max_width = max_width.max(current_width);
            current_width = 0.0;
            lines += 1;
        } else {
            current_width += advance;
        }
    }

    max_width = max_width.max(current_width);
    let height = lines as f32 * line_height;
    Vec2::new(max_width, height)
}
