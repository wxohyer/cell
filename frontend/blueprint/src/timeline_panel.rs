//! Blender Graph Editor 风格蓝图时间轴底部面板编辑器（`BlueprintTimelinePanel`）。
//!
//! 挂接在工作台底部面板（`PanelRegion`）的独立页签中，支持：
//! - 左侧树形轨道与分量列表：浮点（Float）、向量（Vector 展开 X/Y/Z）、颜色（Color 展开 R/G/B/A）、事件（Event），支持分量显隐、增删、排序、双击重命名
//! - Blender F-Curve 曲线画布：5 种控制柄（自由/对齐/矢量/自动/自动钳制）交互拖拽、13 种插值模式与 4 种缓动类型
//! - 右键上下文菜单（F-Curve Menu）：复制/粘贴/翻转粘贴、Handle Type、Interpolation Mode（三栏）、Easing Type、插入/复制/删除关键帧
//! - 视图导航：双指滑动平移画布、捏合（Pinch）缩放时间轴、适应水平/垂直
//! - 与画布和检查器共享同一份作者属性协议（`blueprint.timeline`），兼容纯蓝图、场景、UI 与预制体内嵌蓝图。

use crate::blueprint_actions::{
    BlueprintEditAction, BlueprintEditContext, BlueprintEditKind, BlueprintGraphViewKey,
};
use crate::input_intent as editor_input;
use blueprint_editor::{
    DEFAULT_TIMELINE, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS, NodeId, TimelineDefinition,
    TimelineEasingType, TimelineEventKey, TimelineFloatKey, TimelineHandleType, TimelineInterpMode,
    TimelineTrack, TimelineTrackKind, recalculate_handles, sample_float_keys,
};
use cell_semantics::SemanticValue;
use eui::{
    EventContext, Renderer, StrokeStyle, UiCommand, UiEvent, UiEventKind, UiEventPhase, UiKey,
    Widget, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use web_time::Instant;

const PROPERTY_TIMELINE: &str = "blueprint.timeline";

const TOOLBAR_H: f32 = 34.0;
const SUBBAR_H: f32 = 28.0;
const TRACK_LIST_W: f32 = 216.0;
const RULER_H: f32 = 22.0;
const TRACK_ROW_H: f32 = 28.0;
const CHANNEL_ROW_H: f32 = 24.0;
const COLOR_BAR_H: f32 = 14.0;
const KEY_HIT_RADIUS: f32 = 9.0;
const HANDLE_HIT_RADIUS: f32 = 8.0;

const MENU_W: f32 = 196.0;
const MENU_ITEM_H: f32 = 24.0;
const MENU_HEADER_H: f32 = 22.0;
const MENU_SEP_H: f32 = 7.0;


mod context_menu;
mod paint;
mod panel;
mod state;
mod widget_impl;

use paint::{
    bounded_key_time, channel_count, contains, draw_line, float_keys, float_keys_mut,
    handle_type_color, hit_test_handle, hit_test_key, key_count, pan_plot, stroke,
};
use state::{
    ContextMenuState, ContextSubmenu, DragMode, HitRect, KeySelection, MenuAction, MenuHitRect,
    TimelinePanelState, ToolbarAction,
};

pub use panel::BlueprintTimelinePanel;
pub use state::BlueprintTimelineHandle;

#[cfg(test)]
mod tests;
