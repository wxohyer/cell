use std::any::Any;
use std::sync::OnceLock;

use fontdue::layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle};
use fontdue::{Font, FontSettings};

use math::{Rect, Vec2};
use uuid::Uuid;

/// UI 组件统一使用的 ID 类型
pub type WidgetId = Uuid;

/// UI 事件在节点树上的传播阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEventPhase {
    /// 捕获阶段：自根节点向目标控件传递事件。
    Capture,
    /// 目标阶段：在实际命中的控件上触发事件。
    Target,
    /// 冒泡阶段：自目标控件的父节点向上冒泡至根节点。
    Bubble,
}

/// 指针事件的具体类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventKind {
    Down,
    Up,
    Move,
}

/// 指针事件负载。
#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub kind: PointerEventKind,
    pub position: Vec2,
    pub pressed: bool,
}

/// UI 事件类型的统一枚举。
#[derive(Clone, Copy, Debug)]
pub enum UiEventKind {
    Pointer(PointerEvent),
}

/// UI 事件对象，记录事件类型与目标控件。
#[derive(Clone, Copy, Debug)]
pub struct UiEvent {
    pub kind: UiEventKind,
    pub target: WidgetId,
}

/// 事件上下文，用于在事件回调中获取状态并控制传播。
pub struct EventContext<'a> {
    phase: UiEventPhase,
    target: WidgetId,
    current: WidgetId,
    path: &'a [WidgetId],
    propagation_stopped: bool,
}

impl<'a> EventContext<'a> {
    pub fn new(
        phase: UiEventPhase,
        target: WidgetId,
        current: WidgetId,
        path: &'a [WidgetId],
    ) -> Self {
        Self {
            phase,
            target,
            current,
            path,
            propagation_stopped: false,
        }
    }

    /// 当前事件所处的传播阶段。
    pub fn phase(&self) -> UiEventPhase {
        self.phase
    }

    /// 当前处理事件的控件 ID。
    pub fn current_target(&self) -> WidgetId {
        self.current
    }

    /// 事件的最终目标控件 ID。
    pub fn target(&self) -> WidgetId {
        self.target
    }

    /// 获取从根节点到目标控件的路径。
    pub fn path(&self) -> &'a [WidgetId] {
        self.path
    }

    /// 在当前阶段阻止事件继续传播。
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// 是否已经请求停止传播。
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }
}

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
    /// 处理从 UI 场景分发的事件，默认实现为空。
    fn handle_event(&mut self, _ctx: &mut EventContext<'_>, _event: &UiEvent) {}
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
    if text.is_empty() {
        return Vec2::new(0.0, 0.0);
    }

    static FONT: OnceLock<Font> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        Font::from_bytes(
            &include_bytes!("../../assets/fonts/simsun.ttf")[..],
            FontSettings::default(),
        )
        .expect("failed to load default UI font")
    });

    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    layout.reset(&LayoutSettings {
        ..Default::default()
    });
    layout.append(
        &[font],
        &TextStyle {
            text,
            px: font_size,
            font_index: 0,
            user_data: 0,
        },
    );

    let mut min = Vec2::new(f32::MAX, f32::MAX);
    let mut max = Vec2::new(f32::MIN, f32::MIN);
    let mut has_glyph = false;

    for glyph in layout.glyphs() {
        if glyph.width == 0 || glyph.height == 0 {
            continue;
        }

        let metrics = font.metrics_indexed(glyph.key.glyph_index, glyph.key.px);
        let x = glyph.x + metrics.xmin as f32;
        let y = glyph.y + metrics.ymin as f32;
        let width = metrics.width as f32;
        let height = metrics.height as f32;

        min.x = min.x.min(x);
        min.y = min.y.min(y);
        max.x = max.x.max(x + width);
        max.y = max.y.max(y + height);

        has_glyph = true;
    }

    if !has_glyph {
        return Vec2::new(0.0, 0.0);
    }

    Vec2::new(max.x - min.x, max.y - min.y)
}
