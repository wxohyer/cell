//! 可编辑数值控件，支持键盘输入、上下微调和最小/最大值约束。

use math::{Color32, CornerRadii, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    sync::Arc,
};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, TextEditState, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};


mod api;
mod interaction;
mod style;
mod widget_impl;
#[cfg(test)]
mod tests;

pub use style::InputNumberStyle;

/// 报告数字输入的值变化及用户增减操作。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum InputNumberEvent {
    #[default]
    None,
    Changed(f64),
    Incremented(f64),
    Decremented(f64),
}

/// 标识数字输入框的文本区、递增按钮与递减按钮命中区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputRegion {
    Field,
    Increment,
    Decrement,
}

/// 缓存数字文本的测量依据、布局几何和测量标记，供光标与命中复用。
#[derive(Clone, Debug)]
struct NumberGeometry {
    text: String,
    field: Rect,
    font_size: f32,
    padding: Vec2,
    prefix: String,
    geometry: Arc<crate::font::TextGeometry>,
    stamp: crate::font::MeasurementStamp,
    origin: Vec2,
}

/// 控件捕获导出只观察独立于作者状态的绘制状态；
/// 新生成的几何不得替换常规 Scene 当前的命中快照。
struct RestoreNumberExport<'a> {
    input: &'a InputNumber,
    caret: Option<Rect>,
    caret_stamp: Option<crate::font::MeasurementStamp>,
    query: Option<NumberGeometry>,
    painted: Option<NumberGeometry>,
    scroll: f32,
}

impl Drop for RestoreNumberExport<'_> {
    fn drop(&mut self) {
        self.input.caret_rect.set(self.caret);
        self.input.caret_stamp.set(self.caret_stamp);
        *self.input.text_geometry.borrow_mut() = self.query.take();
        *self.input.painted_geometry.borrow_mut() = self.painted.take();
        self.input.text_scroll.set(self.scroll);
    }
}

// 使用最短十进制操作数，避免重复十进制步进累积二进制尾差。
// 受限算术执行溢出检查；无法表示的极值回退到 IEEE 运算。
fn decimal_parts(value: f64) -> Option<(i128, i32)> {
    let text = value.to_string();
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().ok()?;
    let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len() as i32);
    let coefficient = mantissa.replace('.', "").parse().ok()?;
    Some((coefficient, exponent - fraction))
}

fn decimal_step(base: f64, step: f64, count: f64) -> f64 {
    let exact = || -> Option<f64> {
        if !count.is_finite() || count.fract() != 0.0 || count.abs() >= i64::MAX as f64 {
            return None;
        }
        let (base_c, base_e) = decimal_parts(base)?;
        let (step_c, step_e) = decimal_parts(step)?;
        let exponent = base_e.min(step_e);
        let scale =
            |c: i128, e: i32| c.checked_mul(10_i128.checked_pow((e - exponent).try_into().ok()?)?);
        let coefficient = scale(base_c, base_e)?
            .checked_add(scale(step_c, step_e)?.checked_mul(count as i128)?)?;
        format!("{coefficient}e{exponent}").parse().ok()
    };
    exact().unwrap_or(base + step * count)
}

/// 保留数字运行值、文本草稿和编辑租约，组合文本选择与整步按钮拖动。
#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    bounds: Rect,
    control_bounds: Rect,
    field_bounds: Rect,
    increment_bounds: Rect,
    decrement_bounds: Rect,
    style: InputNumberStyle,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    format: Option<String>,
    prefix: String,
    prefix_color: Option<Color32>,
    suffix: String,
    caret_rect: Cell<Option<Rect>>,
    caret_stamp: Cell<Option<crate::font::MeasurementStamp>>,
    hovered: Option<InputRegion>,
    active: Option<InputRegion>,
    dragging: bool,
    drag_origin: Vec2,
    scrub_value: f64,
    scrub_fine: bool,
    drag_to_adjust: bool,
    field_text_mode: bool,
    drag_moved: bool,
    pointer_selecting: bool,
    buffer_modified: bool,
    text_geometry: RefCell<Option<NumberGeometry>>,
    painted_geometry: RefCell<Option<NumberGeometry>>,
    text_scroll: Cell<f32>,
    drag_start_value: f64,
    focused: bool,
    focus_visible: bool,
    edit_buffer: String,
    composition_pending: bool,
    edit_revision: u64,
    edit_session: bool,
    edit_session_value: f64,
    submitted_value: Option<f64>,
    cursor: usize,
    selection_anchor: Option<usize>,
    enabled: bool,
    read_only: bool,
    error: Option<String>,
    motion: InteractionMotion,
    spinner_motion: InteractionMotion,
    upper_motion: InteractionMotion,
    lower_motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for InputNumber {
    fn default() -> Self {
        Self::new()
    }
}


fn decimal_places(format: &str) -> Option<usize> {
    if !format.is_empty() && format.chars().all(|ch| matches!(ch, '0' | '#')) {
        return Some(0);
    }
    if let Some(percent) = format.rfind('%')
        && let Some(dot) = format[percent..].find('.')
    {
        let digits = format[percent + dot + 1..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>();
        if !digits.is_empty() {
            return digits.parse().ok();
        }
    }
    let dot = format.rfind('.')?;
    let digits = format[dot + 1..]
        .chars()
        .take_while(|ch| *ch == '0' || *ch == '#')
        .count();
    (digits > 0).then_some(digits)
}


// 将整个替换内容作为数字草稿验证；逐字符过滤可能悄悄将
// “1e999”或“12oops”等内容变成另一个数字。
fn sanitize_insert(buffer: &str, cursor: usize, insert: &str) -> String {
    let insert = insert.trim();
    if buffer.len().saturating_add(insert.len()) > 1024 || !buffer.is_char_boundary(cursor) {
        return String::new();
    }
    let mut candidate = buffer.to_owned();
    candidate.insert_str(cursor, insert);
    if numeric_draft(&candidate) {
        insert.to_owned()
    } else {
        String::new()
    }
}
fn numeric_draft(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    if bytes.first().is_some_and(|c| matches!(c, b'+' | b'-')) {
        i += 1;
    }
    let start = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - start;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - start;
    }
    if bytes.get(i).is_some_and(|c| matches!(c, b'e' | b'E')) {
        if digits == 0 {
            return false;
        }
        i += 1;
        if bytes.get(i).is_some_and(|c| matches!(c, b'+' | b'-')) {
            i += 1;
        }
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    i == bytes.len()
}


fn rect_contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}
