//! UE 风格蓝图时间轴底部面板编辑器（`BlueprintTimelinePanel`）。
//!
//! 挂接在工作台底部面板（`PanelRegion`）的独立页签中，支持：
//! - 多轨道管理：浮点（Float）、向量（Vector）、颜色（Color）、事件（Event），支持增删、排序、双击重命名
//! - 曲线与事件画布：Linear / Cubic / Constant 插值绘制、颜色渐变预览条、关键帧拖拽/插入/删除、时间标尺游标预览
//! - 视图导航：双指滑动/中右键平移画布、捏合（Pinch）缩放时间轴、适应水平/垂直
//! - 与画布和检查器共享同一份作者属性协议（`blueprint.timeline`），兼容纯蓝图、场景、UI 与预制体内嵌蓝图。

use crate::blueprint_actions::{
    BlueprintEditAction, BlueprintEditContext, BlueprintEditKind, BlueprintGraphViewKey,
};
use crate::input_intent as editor_input;
use blueprint_editor::{
    DEFAULT_TIMELINE, MAX_TIMELINE_KEYS, MAX_TIMELINE_TRACKS, NodeId, TimelineDefinition,
    TimelineEventKey, TimelineFloatKey, TimelineInterpMode, TimelineTrack, TimelineTrackKind,
    sample_float_keys,
};
use cell_semantics::SemanticValue;
use eui::{
    EventContext, Renderer, StrokeStyle, UiEvent, UiEventKind, UiEventPhase, UiKey, Widget,
    WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use web_time::Instant;

const PROPERTY_TIMELINE: &str = "blueprint.timeline";

const TOOLBAR_H: f32 = 34.0;
const SUBBAR_H: f32 = 28.0;
const TRACK_LIST_W: f32 = 204.0;
const RULER_H: f32 = 22.0;
const TRACK_ROW_H: f32 = 30.0;
const COLOR_BAR_H: f32 = 14.0;
const KEY_HIT_RADIUS: f32 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeySelection {
    track_index: usize,
    channel: usize,
    key_index: usize,
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    Cursor,
    Key {
        track_index: usize,
        channel: usize,
        key_index: usize,
    },
    Pan {
        last: Vec2,
    },
    ScrubLength {
        start_x: f32,
        start_length: f64,
    },
}

#[derive(Clone, Debug)]
struct HitRect {
    rect: Rect,
    action: ToolbarAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarAction {
    AddFloat,
    AddVector,
    AddColor,
    AddEvent,
    LengthMinus,
    LengthScrub,
    LengthPlus,
    ToggleUseLastKey,
    ToggleAutoPlay,
    ToggleLooping,
    ToggleIgnoreDilation,
    FitHorizontal,
    FitVertical,
    Close,
    SelectChannel(usize),
    KeyTimeMinus,
    KeyTimePlus,
    KeyValueMinus,
    KeyValuePlus,
    CycleInterp,
    DeleteKey,
    SelectTrack(usize),
    MoveTrackUp(usize),
    MoveTrackDown(usize),
    DeleteTrack(usize),
}

struct TimelinePanelState {
    widget_id: Option<WidgetId>,
    context: Option<BlueprintEditContext>,
    node: Option<NodeId>,
    title: String,
    read_only: bool,
    last_synced_text: String,
    definition: TimelineDefinition,
    selected_track: usize,
    selected_channel: usize,
    selected_key: Option<KeySelection>,
    cursor_time: f64,
    time_min: f64,
    time_max: f64,
    val_min: f64,
    val_max: f64,
    pending_edit: Option<BlueprintEditAction>,
    close_requested: bool,
    epoch: u64,
}

impl Default for TimelinePanelState {
    fn default() -> Self {
        let definition = TimelineDefinition::default();
        let time_max = (definition.length * 1.1).max(1.0);
        Self {
            widget_id: None,
            context: None,
            node: None,
            title: "时间轴".into(),
            read_only: false,
            last_synced_text: DEFAULT_TIMELINE.into(),
            definition,
            selected_track: 0,
            selected_channel: 0,
            selected_key: None,
            cursor_time: 0.0,
            time_min: -0.15,
            time_max,
            val_min: -0.25,
            val_max: 1.25,
            pending_edit: None,
            close_requested: false,
            epoch: 0,
        }
    }
}

impl TimelinePanelState {
    fn bump(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn clamp_selection(&mut self) {
        if self.definition.tracks.is_empty() {
            self.selected_track = 0;
            self.selected_channel = 0;
            self.selected_key = None;
            return;
        }
        if self.selected_track >= self.definition.tracks.len() {
            self.selected_track = self.definition.tracks.len() - 1;
        }
        let max_ch = channel_count(&self.definition.tracks[self.selected_track].kind);
        if self.selected_channel >= max_ch {
            self.selected_channel = 0;
        }
        if let Some(sel) = self.selected_key {
            let valid = self
                .definition
                .tracks
                .get(sel.track_index)
                .is_some_and(|track| {
                    sel.channel < channel_count(&track.kind)
                        && sel.key_index < key_count(track, sel.channel)
                });
            if !valid {
                self.selected_key = None;
            }
        }
    }

    fn fit_horizontal(&mut self) {
        let len = self.definition.length.max(0.5);
        let pad = (len * 0.08).max(0.1);
        self.time_min = -pad;
        self.time_max = len + pad;
        self.bump();
    }

    fn fit_vertical(&mut self) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        if let Some(track) = self.definition.tracks.get(self.selected_track) {
            match &track.kind {
                TimelineTrackKind::Float { keys } => {
                    for k in keys {
                        lo = lo.min(k.value);
                        hi = hi.max(k.value);
                    }
                }
                TimelineTrackKind::Vector { x, y, z } => {
                    for curve in [x, y, z] {
                        for k in curve {
                            lo = lo.min(k.value);
                            hi = hi.max(k.value);
                        }
                    }
                }
                TimelineTrackKind::Color { .. } => {
                    lo = 0.0;
                    hi = 1.0;
                }
                TimelineTrackKind::Event { .. } => {
                    lo = -0.5;
                    hi = 0.5;
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            self.val_min = -0.25;
            self.val_max = 1.25;
        } else {
            let span = (hi - lo).abs().max(0.5);
            let pad = span * 0.2;
            self.val_min = lo - pad;
            self.val_max = hi + pad;
        }
        self.bump();
    }

    fn commit(&mut self) {
        if self.read_only {
            return;
        }
        let (Some(context), Some(node)) = (self.context, self.node) else {
            return;
        };
        if self.definition.validate().is_err() {
            return;
        }
        let encoded = self.definition.encode();
        self.last_synced_text = encoded.clone();
        self.pending_edit = Some(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::SetProperty {
                node,
                name: PROPERTY_TIMELINE.into(),
                value: SemanticValue::Text(encoded),
            },
        });
        self.bump();
    }

    fn add_track(&mut self, kind_tag: char) -> bool {
        if self.read_only || self.definition.tracks.len() >= MAX_TIMELINE_TRACKS {
            return false;
        }
        let length = self.definition.length;
        let track = match kind_tag {
            'F' => {
                let (id, name) = self.definition.next_track_identity("FloatTrack");
                TimelineTrack::new_float(id, name, length)
            }
            'V' => {
                let (id, name) = self.definition.next_track_identity("VectorTrack");
                TimelineTrack::new_vector(id, name, length)
            }
            'C' => {
                let (id, name) = self.definition.next_track_identity("ColorTrack");
                TimelineTrack::new_color(id, name, length)
            }
            'E' => {
                let (id, name) = self.definition.next_track_identity("EventTrack");
                TimelineTrack::new_event(id, name)
            }
            _ => return false,
        };
        self.definition.tracks.push(track);
        self.selected_track = self.definition.tracks.len() - 1;
        self.selected_channel = 0;
        self.selected_key = None;
        self.fit_vertical();
        self.commit();
        true
    }

    fn delete_track(&mut self, index: usize) -> bool {
        if self.read_only || index >= self.definition.tracks.len() {
            return false;
        }
        self.definition.tracks.remove(index);
        self.selected_key = None;
        self.clamp_selection();
        self.commit();
        true
    }

    fn move_track(&mut self, index: usize, delta: isize) -> bool {
        if self.read_only {
            return false;
        }
        let target = index as isize + delta;
        if target < 0 || target as usize >= self.definition.tracks.len() {
            return false;
        }
        let target = target as usize;
        self.definition.tracks.swap(index, target);
        if self.selected_track == index {
            self.selected_track = target;
        } else if self.selected_track == target {
            self.selected_track = index;
        }
        self.selected_key = None;
        self.commit();
        true
    }

    fn rename_track(&mut self, index: usize, new_name: &str) -> bool {
        if self.read_only {
            return false;
        }
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return false;
        }
        let Some(track) = self.definition.tracks.get_mut(index) else {
            return false;
        };
        if track.name == trimmed {
            return false;
        }
        track.name = trimmed.to_owned();
        self.commit();
        true
    }

    fn set_length(&mut self, new_length: f64) -> bool {
        if self.read_only || !new_length.is_finite() {
            return false;
        }
        let clamped = (new_length * 100.0).round() / 100.0;
        let clamped = clamped.clamp(0.1, 10_000.0);
        if (self.definition.length - clamped).abs() < 1e-6 {
            return false;
        }
        self.definition.length = clamped;
        self.commit();
        true
    }

    fn insert_key(&mut self, time: f64, value: f64) -> bool {
        if self.read_only {
            return false;
        }
        let Some(track) = self.definition.tracks.get_mut(self.selected_track) else {
            return false;
        };
        let t = ((time.max(0.0)) * 1000.0).round() / 1000.0;
        match &mut track.kind {
            TimelineTrackKind::Event { keys } => {
                if keys.len() >= MAX_TIMELINE_KEYS
                    || keys.iter().any(|k| (k.time - t).abs() < 1e-4)
                {
                    return false;
                }
                let pos = keys.partition_point(|k| k.time < t);
                keys.insert(pos, TimelineEventKey { time: t });
                self.selected_key = Some(KeySelection {
                    track_index: self.selected_track,
                    channel: 0,
                    key_index: pos,
                });
            }
            _ => {
                let is_color = matches!(track.kind, TimelineTrackKind::Color { .. });
                let v = if is_color { value.clamp(0.0, 1.0) } else { value };
                let v = (v * 1000.0).round() / 1000.0;
                let Some(keys) = float_keys_mut(&mut track.kind, self.selected_channel) else {
                    return false;
                };
                if keys.len() >= MAX_TIMELINE_KEYS
                    || keys.iter().any(|k| (k.time - t).abs() < 1e-4)
                {
                    return false;
                }
                let pos = keys.partition_point(|k| k.time < t);
                keys.insert(pos, TimelineFloatKey::linear(t, v));
                self.selected_key = Some(KeySelection {
                    track_index: self.selected_track,
                    channel: self.selected_channel,
                    key_index: pos,
                });
            }
        }
        self.commit();
        true
    }

    fn delete_selected_key(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(sel) = self.selected_key else {
            return false;
        };
        let Some(track) = self.definition.tracks.get_mut(sel.track_index) else {
            return false;
        };
        match &mut track.kind {
            TimelineTrackKind::Event { keys } => {
                if sel.key_index >= keys.len() {
                    return false;
                }
                keys.remove(sel.key_index);
            }
            _ => {
                let Some(keys) = float_keys_mut(&mut track.kind, sel.channel) else {
                    return false;
                };
                if sel.key_index >= keys.len() {
                    return false;
                }
                keys.remove(sel.key_index);
            }
        }
        self.selected_key = None;
        self.commit();
        true
    }

    fn update_key_position(
        &mut self,
        track_index: usize,
        channel: usize,
        key_index: usize,
        time: f64,
        value: f64,
    ) -> bool {
        if self.read_only {
            return false;
        }
        let Some(track) = self.definition.tracks.get_mut(track_index) else {
            return false;
        };
        match &mut track.kind {
            TimelineTrackKind::Event { keys } => {
                if key_index >= keys.len() {
                    return false;
                }
                let min_t = if key_index > 0 {
                    keys[key_index - 1].time + 0.005
                } else {
                    0.0
                };
                let max_t = if key_index + 1 < keys.len() {
                    keys[key_index + 1].time - 0.005
                } else {
                    1_000_000.0
                };
                let t = (time.clamp(min_t, max_t) * 1000.0).round() / 1000.0;
                keys[key_index].time = t;
            }
            _ => {
                let is_color = matches!(track.kind, TimelineTrackKind::Color { .. });
                let Some(keys) = float_keys_mut(&mut track.kind, channel) else {
                    return false;
                };
                if key_index >= keys.len() {
                    return false;
                }
                let min_t = if key_index > 0 {
                    keys[key_index - 1].time + 0.005
                } else {
                    0.0
                };
                let max_t = if key_index + 1 < keys.len() {
                    keys[key_index + 1].time - 0.005
                } else {
                    1_000_000.0
                };
                let t = (time.clamp(min_t, max_t) * 1000.0).round() / 1000.0;
                let v = if is_color { value.clamp(0.0, 1.0) } else { value };
                let v = (v * 1000.0).round() / 1000.0;
                keys[key_index].time = t;
                keys[key_index].value = v;
            }
        }
        self.bump();
        true
    }

    fn cycle_selected_key_interp(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(sel) = self.selected_key else {
            return false;
        };
        let Some(track) = self.definition.tracks.get_mut(sel.track_index) else {
            return false;
        };
        let Some(keys) = float_keys_mut(&mut track.kind, sel.channel) else {
            return false;
        };
        let Some(key) = keys.get_mut(sel.key_index) else {
            return false;
        };
        key.interp = key.interp.next();
        self.commit();
        true
    }

    fn nudge_selected_key(&mut self, dt: f64, dv: f64) -> bool {
        let Some(sel) = self.selected_key else {
            return false;
        };
        let (cur_t, cur_v) = {
            let Some(track) = self.definition.tracks.get(sel.track_index) else {
                return false;
            };
            match &track.kind {
                TimelineTrackKind::Event { keys } => {
                    let Some(k) = keys.get(sel.key_index) else {
                        return false;
                    };
                    (k.time, 0.0)
                }
                _ => {
                    let Some(k) =
                        float_keys(&track.kind, sel.channel).and_then(|ks| ks.get(sel.key_index))
                    else {
                        return false;
                    };
                    (k.time, k.value)
                }
            }
        };
        if self.update_key_position(
            sel.track_index,
            sel.channel,
            sel.key_index,
            cur_t + dt,
            cur_v + dv,
        ) {
            self.commit();
            true
        } else {
            false
        }
    }
}

/// 底部时间轴编辑器的共享句柄，供宿主（`BlueprintTimelineDock`）打开、同步与收集编辑意图。
#[derive(Clone, Default)]
pub struct BlueprintTimelineHandle {
    state: Rc<RefCell<TimelinePanelState>>,
}

impl BlueprintTimelineHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn widget(&self) -> BlueprintTimelinePanel {
        BlueprintTimelinePanel::new(self.state.clone())
    }

    /// 打开指定 Timeline 节点进行编辑（切换节点时重置视图范围与选中态）。
    pub fn open(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        title: String,
        serialized: &str,
        read_only: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let switching = s.node != Some(node)
            || s.context.map(BlueprintEditContext::view_key) != Some(context.view_key());
        s.context = Some(context);
        s.node = Some(node);
        s.title = if title.trim().is_empty() {
            "时间轴".into()
        } else {
            title
        };
        s.read_only = read_only;
        let text = if serialized.trim().is_empty() {
            DEFAULT_TIMELINE
        } else {
            serialized
        };
        if switching || s.last_synced_text != text {
            s.definition = TimelineDefinition::parse(text).unwrap_or_default();
            s.last_synced_text = text.to_owned();
            if switching {
                s.selected_track = 0;
                s.selected_channel = 0;
                s.selected_key = None;
                s.cursor_time = 0.0;
                s.fit_horizontal();
                s.fit_vertical();
            } else {
                s.clamp_selection();
            }
        }
        s.close_requested = false;
        s.bump();
    }

    /// 当外部（如撤销/重做、检查器修改）更新了同一节点时同步数据。
    pub fn sync(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        title: String,
        serialized: &str,
        read_only: bool,
    ) {
        let mut s = self.state.borrow_mut();
        if s.node != Some(node)
            || s.context.map(BlueprintEditContext::view_key) != Some(context.view_key())
        {
            return;
        }
        let mut changed = false;
        if s.context != Some(context) {
            s.context = Some(context);
            changed = true;
        }
        let next_title = if title.trim().is_empty() {
            "时间轴".into()
        } else {
            title
        };
        if s.title != next_title {
            s.title = next_title;
            changed = true;
        }
        if s.read_only != read_only {
            s.read_only = read_only;
            changed = true;
        }
        let text = if serialized.trim().is_empty() {
            DEFAULT_TIMELINE
        } else {
            serialized
        };
        if s.last_synced_text != text {
            s.definition = TimelineDefinition::parse(text).unwrap_or_default();
            s.last_synced_text = text.to_owned();
            s.clamp_selection();
            changed = true;
        }
        if changed {
            s.bump();
        }
    }

    pub fn clear(&self) {
        let mut s = self.state.borrow_mut();
        s.context = None;
        s.node = None;
        s.pending_edit = None;
        s.close_requested = false;
        s.bump();
    }

    pub fn target(&self) -> Option<(BlueprintGraphViewKey, NodeId)> {
        let s = self.state.borrow();
        Some((s.context?.view_key(), s.node?))
    }

    pub fn take_pending_edit(&self) -> Option<BlueprintEditAction> {
        self.state.borrow_mut().pending_edit.take()
    }

    pub fn take_close_requested(&self) -> bool {
        let mut s = self.state.borrow_mut();
        let req = s.close_requested;
        s.close_requested = false;
        req
    }

    pub fn invalidate_view(&self, scene: &mut eui::UiScene) {
        let Some(id) = self.state.borrow().widget_id else {
            return;
        };
        scene.with_widget_mut_preserving_structure(id, |widget| {
            if let Some(panel) = widget.as_any_mut().downcast_mut::<BlueprintTimelinePanel>() {
                panel.dirty = true;
            }
        });
    }
}

/// 底部面板中的 UE 风格时间轴编辑器控件。
pub struct BlueprintTimelinePanel {
    id: WidgetId,
    bounds: Rect,
    state: Rc<RefCell<TimelinePanelState>>,
    painted: Cell<u64>,
    dirty: bool,
    drag: Option<DragMode>,
    drag_dirty: bool,
    hits: RefCell<Vec<HitRect>>,
    last_canvas_click: Option<(Instant, Vec2)>,
    last_track_click: Option<(usize, Instant)>,
    renaming_track: Option<usize>,
    rename_input: eui::TextInput,
}

impl BlueprintTimelinePanel {
    fn new(state: Rc<RefCell<TimelinePanelState>>) -> Self {
        let id = WidgetId::new_v4();
        state.borrow_mut().widget_id = Some(id);
        let mut rename_input = eui::TextInput::new();
        rename_input.set_enabled(false);
        rename_input.style_mut().font_size = 12.0;
        rename_input.style_mut().padding = Vec2::new(4.0, 2.0);
        rename_input.style_mut().min_size = Vec2::new(40.0, 22.0);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            state,
            painted: Cell::new(0),
            dirty: true,
            drag: None,
            drag_dirty: false,
            hits: RefCell::new(Vec::new()),
            last_canvas_click: None,
            last_track_click: None,
            renaming_track: None,
            rename_input,
        }
    }

    fn toolbar_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                (self.bounds.min.y + TOOLBAR_H).min(self.bounds.max.y),
            ),
        )
    }

    fn subbar_rect(&self) -> Rect {
        let y0 = (self.bounds.min.y + TOOLBAR_H).min(self.bounds.max.y);
        let y1 = (y0 + SUBBAR_H).min(self.bounds.max.y);
        Rect::from_min_max(Vec2::new(self.bounds.min.x, y0), Vec2::new(self.bounds.max.x, y1))
    }

    fn body_rect(&self) -> Rect {
        let y0 = (self.bounds.min.y + TOOLBAR_H + SUBBAR_H).min(self.bounds.max.y);
        Rect::from_min_max(Vec2::new(self.bounds.min.x, y0), self.bounds.max)
    }

    fn track_list_rect(&self) -> Rect {
        let body = self.body_rect();
        let right = (body.min.x + TRACK_LIST_W).min(body.max.x);
        Rect::from_min_max(body.min, Vec2::new(right, body.max.y))
    }

    fn canvas_outer_rect(&self) -> Rect {
        let body = self.body_rect();
        let left = (body.min.x + TRACK_LIST_W).min(body.max.x);
        Rect::from_min_max(Vec2::new(left, body.min.y), body.max)
    }

    fn ruler_rect(&self) -> Rect {
        let outer = self.canvas_outer_rect();
        Rect::from_min_max(
            outer.min,
            Vec2::new(outer.max.x, (outer.min.y + RULER_H).min(outer.max.y)),
        )
    }

    fn plot_rect(&self, has_color_bar: bool) -> Rect {
        let outer = self.canvas_outer_rect();
        let top_pad = RULER_H + if has_color_bar { COLOR_BAR_H + 4.0 } else { 4.0 };
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, (outer.min.y + top_pad).min(outer.max.y)),
            Vec2::new((outer.max.x - 10.0).max(outer.min.x + 42.0), (outer.max.y - 10.0).max(outer.min.y + top_pad)),
        )
    }

    fn color_bar_rect(&self) -> Rect {
        let outer = self.canvas_outer_rect();
        let y0 = (outer.min.y + RULER_H + 2.0).min(outer.max.y);
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, y0),
            Vec2::new((outer.max.x - 10.0).max(outer.min.x + 42.0), (y0 + COLOR_BAR_H).min(outer.max.y)),
        )
    }

    fn time_to_x(s: &TimelinePanelState, plot: Rect, t: f64) -> f32 {
        let span = (s.time_max - s.time_min).max(1e-6);
        plot.min.x + ((t - s.time_min) / span) as f32 * plot.width()
    }

    fn x_to_time(s: &TimelinePanelState, plot: Rect, x: f32) -> f64 {
        let span = (s.time_max - s.time_min).max(1e-6);
        let ratio = ((x - plot.min.x) / plot.width().max(1.0)) as f64;
        s.time_min + ratio * span
    }

    fn val_to_y(s: &TimelinePanelState, plot: Rect, v: f64) -> f32 {
        let span = (s.val_max - s.val_min).max(1e-6);
        plot.max.y - ((v - s.val_min) / span) as f32 * plot.height()
    }

    fn y_to_val(s: &TimelinePanelState, plot: Rect, y: f32) -> f64 {
        let span = (s.val_max - s.val_min).max(1e-6);
        let ratio = ((plot.max.y - y) / plot.height().max(1.0)) as f64;
        s.val_min + ratio * span
    }

    fn begin_rename(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let s = self.state.borrow();
        if s.read_only {
            return;
        }
        let Some(track) = s.definition.tracks.get(index) else {
            return;
        };
        let name = track.name.clone();
        drop(s);
        self.renaming_track = Some(index);
        self.rename_input.set_text(name);
        self.rename_input.select_all();
        self.rename_input.set_enabled(true);
        self.arrange_rename_input();
        self.dirty = true;
        ctx.request_layout();
        ctx.request_focus_for(self.rename_input.id());
    }

    fn finish_rename(&mut self, commit: bool) {
        if let Some(index) = self.renaming_track.take() {
            if commit {
                let text = self.rename_input.text().to_owned();
                self.state.borrow_mut().rename_track(index, &text);
            }
            self.rename_input.set_enabled(false);
            self.rename_input.set_text("");
            self.rename_input.layout(self.bounds.min, Vec2::ZERO);
            self.dirty = true;
        }
    }

    fn arrange_rename_input(&mut self) {
        if let Some(index) = self.renaming_track {
            let list = self.track_list_rect();
            let y = list.min.y + 4.0 + index as f32 * TRACK_ROW_H;
            let rect = Rect::from_min_max(
                Vec2::new(list.min.x + 28.0, y + 3.0),
                Vec2::new((list.max.x - 56.0).max(list.min.x + 70.0), y + TRACK_ROW_H - 3.0),
            );
            self.rename_input.style_mut().min_size = rect.size();
            self.rename_input.layout(rect.min, rect.size());
        } else {
            self.rename_input.layout(self.bounds.min, Vec2::ZERO);
        }
    }

    fn execute_action(&mut self, action: ToolbarAction, ctx: &mut EventContext<'_>) {
        let mut s = self.state.borrow_mut();
        match action {
            ToolbarAction::AddFloat => {
                s.add_track('F');
            }
            ToolbarAction::AddVector => {
                s.add_track('V');
            }
            ToolbarAction::AddColor => {
                s.add_track('C');
            }
            ToolbarAction::AddEvent => {
                s.add_track('E');
            }
            ToolbarAction::LengthMinus => {
                let next = (s.definition.length - 0.5).max(0.1);
                s.set_length(next);
            }
            ToolbarAction::LengthPlus => {
                let next = s.definition.length + 0.5;
                s.set_length(next);
            }
            ToolbarAction::LengthScrub => {}
            ToolbarAction::ToggleUseLastKey => {
                if !s.read_only {
                    s.definition.use_last_keyframe = !s.definition.use_last_keyframe;
                    s.commit();
                }
            }
            ToolbarAction::ToggleAutoPlay => {
                if !s.read_only {
                    s.definition.auto_play = !s.definition.auto_play;
                    s.commit();
                }
            }
            ToolbarAction::ToggleLooping => {
                if !s.read_only {
                    s.definition.looping = !s.definition.looping;
                    s.commit();
                }
            }
            ToolbarAction::ToggleIgnoreDilation => {
                if !s.read_only {
                    s.definition.ignore_time_dilation = !s.definition.ignore_time_dilation;
                    s.commit();
                }
            }
            ToolbarAction::FitHorizontal => {
                s.fit_horizontal();
            }
            ToolbarAction::FitVertical => {
                s.fit_vertical();
            }
            ToolbarAction::Close => {
                s.close_requested = true;
                s.bump();
            }
            ToolbarAction::SelectChannel(ch) => {
                s.selected_channel = ch;
                s.selected_key = None;
                s.bump();
            }
            ToolbarAction::KeyTimeMinus => {
                s.nudge_selected_key(-0.1, 0.0);
            }
            ToolbarAction::KeyTimePlus => {
                s.nudge_selected_key(0.1, 0.0);
            }
            ToolbarAction::KeyValueMinus => {
                s.nudge_selected_key(0.0, -0.1);
            }
            ToolbarAction::KeyValuePlus => {
                s.nudge_selected_key(0.0, 0.1);
            }
            ToolbarAction::CycleInterp => {
                s.cycle_selected_key_interp();
            }
            ToolbarAction::DeleteKey => {
                s.delete_selected_key();
            }
            ToolbarAction::SelectTrack(index) => {
                let now = Instant::now();
                let is_double = self
                    .last_track_click
                    .is_some_and(|(last_idx, at)| last_idx == index && now.duration_since(at).as_millis() <= 400);
                self.last_track_click = Some((index, now));
                if s.selected_track != index {
                    s.selected_track = index;
                    s.selected_channel = 0;
                    s.selected_key = None;
                    s.fit_vertical();
                    s.bump();
                }
                if is_double {
                    drop(s);
                    self.begin_rename(index, ctx);
                    return;
                }
            }
            ToolbarAction::MoveTrackUp(index) => {
                s.move_track(index, -1);
            }
            ToolbarAction::MoveTrackDown(index) => {
                s.move_track(index, 1);
            }
            ToolbarAction::DeleteTrack(index) => {
                s.delete_track(index);
            }
        }
        drop(s);
        self.dirty = true;
        ctx.request_paint();
    }
}

impl Widget for BlueprintTimelinePanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 260.0)
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.arrange_rename_input();
        self.dirty = true;
    }

    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.painted.get() != self.state.borrow().epoch {
            if self.renaming_track.is_some() {
                eui::WidgetInvalidation::Layout
            } else {
                eui::WidgetInvalidation::Paint
            }
        } else {
            eui::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.renaming_track.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.renaming_track.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn render(&self, r: &mut Renderer) {
        let s = self.state.borrow();
        self.painted.set(s.epoch);
        let mut hits = self.hits.borrow_mut();
        hits.clear();

        r.push_clip(self.bounds);
        // 背景
        r.draw_rect(self.bounds, Some(Color32::from_rgb(24, 26, 31)), None);

        // 1. 顶部主工具栏
        let tb = self.toolbar_rect();
        r.draw_rect(tb, Some(Color32::from_rgb(31, 34, 41)), None);
        draw_line(r, 
            Vec2::new(tb.min.x, tb.max.y),
            Vec2::new(tb.max.x, tb.max.y),
            stroke(Color32::from_rgb(48, 53, 64), 1.0),
        );

        let mut x = tb.min.x + 10.0;
        let cy = tb.min.y + 7.0;
        let btn_h = 20.0;
        // 标题与图标
        r.draw_icon(
            &cell_icons::builtin::editor::DELAY,
            Rect::from_min_max(Vec2::new(x, tb.min.y + 9.0), Vec2::new(x + 15.0, tb.min.y + 24.0)),
            Color32::from_rgb(235, 190, 74),
        );
        x += 20.0;
        let title = if s.read_only {
            format!("{} (只读)", s.title)
        } else {
            s.title.clone()
        };
        r.draw_text(
            Vec2::new(x, tb.min.y + 9.0),
            &title,
            Color32::from_rgb(230, 234, 242),
            12.5,
            Some(130.0),
        );
        x += (title.chars().count().min(14) as f32 * 8.0 + 18.0).clamp(64.0, 140.0);

        // + 轨道按钮
        if !s.read_only {
            for (label, accent, action) in [
                ("+ 浮点", Color32::from_rgb(76, 186, 114), ToolbarAction::AddFloat),
                ("+ 向量", Color32::from_rgb(228, 160, 62), ToolbarAction::AddVector),
                ("+ 颜色", Color32::from_rgb(206, 108, 198), ToolbarAction::AddColor),
                ("+ 事件", Color32::from_rgb(224, 88, 88), ToolbarAction::AddEvent),
            ] {
                let w = 50.0;
                let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
                draw_chip_button(r, rect, label, false, Some(accent));
                hits.push(HitRect { rect, action });
                x += w + 4.0;
            }
            x += 6.0;
        }

        // 时长步进与拖拽调值
        r.draw_text(
            Vec2::new(x, tb.min.y + 10.0),
            "时长",
            Color32::from_rgb(162, 170, 184),
            11.5,
            None,
        );
        x += 30.0;
        if !s.read_only {
            let minus = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 18.0, cy + btn_h));
            draw_chip_button(r, minus, "-", false, None);
            hits.push(HitRect {
                rect: minus,
                action: ToolbarAction::LengthMinus,
            });
            x += 20.0;
        }
        let len_rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 48.0, cy + btn_h));
        draw_chip_button(r, len_rect, &format!("{:.2}s", s.definition.length), false, None);
        if !s.read_only {
            hits.push(HitRect {
                rect: len_rect,
                action: ToolbarAction::LengthScrub,
            });
        }
        x += 50.0;
        if !s.read_only {
            let plus = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + 18.0, cy + btn_h));
            draw_chip_button(r, plus, "+", false, None);
            hits.push(HitRect {
                rect: plus,
                action: ToolbarAction::LengthPlus,
            });
            x += 24.0;
        }

        // 四个 UE 风格开关
        for (label, active, action, w) in [
            ("末帧", s.definition.use_last_keyframe, ToolbarAction::ToggleUseLastKey, 38.0),
            ("自动", s.definition.auto_play, ToolbarAction::ToggleAutoPlay, 38.0),
            ("循环", s.definition.looping, ToolbarAction::ToggleLooping, 38.0),
            ("忽略膨胀", s.definition.ignore_time_dilation, ToolbarAction::ToggleIgnoreDilation, 58.0),
        ] {
            if x + w + 120.0 > tb.max.x {
                break;
            }
            let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
            draw_chip_button(r, rect, label, active, None);
            hits.push(HitRect { rect, action });
            x += w + 4.0;
        }

        // 右侧适应视图与关闭按钮
        let close_rect = Rect::from_min_max(
            Vec2::new(tb.max.x - 28.0, cy),
            Vec2::new(tb.max.x - 8.0, cy + btn_h),
        );
        draw_chip_button(r, close_rect, "×", false, None);
        hits.push(HitRect {
            rect: close_rect,
            action: ToolbarAction::Close,
        });

        let fit_v = Rect::from_min_max(
            Vec2::new(close_rect.min.x - 42.0, cy),
            Vec2::new(close_rect.min.x - 6.0, cy + btn_h),
        );
        draw_chip_button(r, fit_v, "适应Y", false, None);
        hits.push(HitRect {
            rect: fit_v,
            action: ToolbarAction::FitVertical,
        });

        let fit_h = Rect::from_min_max(
            Vec2::new(fit_v.min.x - 42.0, cy),
            Vec2::new(fit_v.min.x - 4.0, cy + btn_h),
        );
        draw_chip_button(r, fit_h, "适应X", false, None);
        hits.push(HitRect {
            rect: fit_h,
            action: ToolbarAction::FitHorizontal,
        });

        // 2. 次级关键帧属性条
        let sb = self.subbar_rect();
        r.draw_rect(sb, Some(Color32::from_rgb(27, 30, 36)), None);
        draw_line(r, 
            Vec2::new(sb.min.x, sb.max.y),
            Vec2::new(sb.max.x, sb.max.y),
            stroke(Color32::from_rgb(44, 49, 58), 1.0),
        );
        let mut sx = sb.min.x + 10.0;
        let scy = sb.min.y + 4.0;
        if let Some(track) = s.definition.tracks.get(s.selected_track) {
            // 通道切换（向量 X/Y/Z 或 颜色 R/G/B/A）
            match &track.kind {
                TimelineTrackKind::Vector { .. } => {
                    for (ch, (lbl, col)) in [
                        ("X", Color32::from_rgb(232, 92, 92)),
                        ("Y", Color32::from_rgb(92, 206, 118)),
                        ("Z", Color32::from_rgb(86, 156, 236)),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let rect = Rect::from_min_max(Vec2::new(sx, scy), Vec2::new(sx + 24.0, scy + 20.0));
                        draw_chip_button(r, rect, lbl, s.selected_channel == ch, Some(col));
                        hits.push(HitRect {
                            rect,
                            action: ToolbarAction::SelectChannel(ch),
                        });
                        sx += 27.0;
                    }
                    sx += 8.0;
                }
                TimelineTrackKind::Color { .. } => {
                    for (ch, (lbl, col)) in [
                        ("R", Color32::from_rgb(232, 92, 92)),
                        ("G", Color32::from_rgb(92, 206, 118)),
                        ("B", Color32::from_rgb(86, 156, 236)),
                        ("A", Color32::from_rgb(190, 196, 208)),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let rect = Rect::from_min_max(Vec2::new(sx, scy), Vec2::new(sx + 24.0, scy + 20.0));
                        draw_chip_button(r, rect, lbl, s.selected_channel == ch, Some(col));
                        hits.push(HitRect {
                            rect,
                            action: ToolbarAction::SelectChannel(ch),
                        });
                        sx += 27.0;
                    }
                    sx += 8.0;
                }
                _ => {}
            }

            if let Some(sel) = s.selected_key.filter(|sel| sel.track_index == s.selected_track) {
                match &track.kind {
                    TimelineTrackKind::Event { keys } => {
                        if let Some(k) = keys.get(sel.key_index) {
                            sx = draw_stepper_group(
                                r,
                                &mut hits,
                                sx,
                                scy,
                                "时间",
                                &format!("{:.3}s", k.time),
                                !s.read_only,
                                ToolbarAction::KeyTimeMinus,
                                ToolbarAction::KeyTimePlus,
                            );
                        }
                    }
                    _ => {
                        if let Some(k) = float_keys(&track.kind, sel.channel)
                            .and_then(|ks| ks.get(sel.key_index))
                        {
                            sx = draw_stepper_group(
                                r,
                                &mut hits,
                                sx,
                                scy,
                                "时间",
                                &format!("{:.3}s", k.time),
                                !s.read_only,
                                ToolbarAction::KeyTimeMinus,
                                ToolbarAction::KeyTimePlus,
                            );
                            sx = draw_stepper_group(
                                r,
                                &mut hits,
                                sx + 8.0,
                                scy,
                                "值",
                                &format!("{:.3}", k.value),
                                !s.read_only,
                                ToolbarAction::KeyValueMinus,
                                ToolbarAction::KeyValuePlus,
                            );
                            if !s.read_only {
                                let interp_rect = Rect::from_min_max(
                                    Vec2::new(sx + 8.0, scy),
                                    Vec2::new(sx + 68.0, scy + 20.0),
                                );
                                draw_chip_button(r, interp_rect, k.interp.label(), true, None);
                                hits.push(HitRect {
                                    rect: interp_rect,
                                    action: ToolbarAction::CycleInterp,
                                });
                                sx += 72.0;
                            }
                        }
                    }
                }
                if !s.read_only {
                    let del_rect = Rect::from_min_max(
                        Vec2::new(sx + 6.0, scy),
                        Vec2::new(sx + 58.0, scy + 20.0),
                    );
                    draw_chip_button(
                        r,
                        del_rect,
                        "删除帧",
                        false,
                        Some(Color32::from_rgb(220, 90, 90)),
                    );
                    hits.push(HitRect {
                        rect: del_rect,
                        action: ToolbarAction::DeleteKey,
                    });
                }
            } else {
                let sample_summary = format_track_sample(track, s.cursor_time);
                let hint = format!(
                    "游标 {:.2}s · {}   (双击曲线区添加关键帧 · 双指滑动平移 · 捏合缩放)",
                    s.cursor_time, sample_summary
                );
                r.draw_text(
                    Vec2::new(sx, sb.min.y + 7.0),
                    &hint,
                    Color32::from_rgb(150, 158, 174),
                    11.5,
                    Some((sb.max.x - sx - 8.0).max(0.0)),
                );
            }
        } else {
            r.draw_text(
                Vec2::new(sx, sb.min.y + 7.0),
                "暂无轨道，点击上方 + 浮点 / + 向量 / + 颜色 / + 事件 添加轨道",
                Color32::from_rgb(150, 158, 174),
                11.5,
                None,
            );
        }

        // 3. 左侧轨道列表
        let list = self.track_list_rect();
        r.draw_rect(list, Some(Color32::from_rgb(26, 29, 35)), None);
        draw_line(r, 
            Vec2::new(list.max.x, list.min.y),
            Vec2::new(list.max.x, list.max.y),
            stroke(Color32::from_rgb(48, 53, 64), 1.0),
        );
        r.push_clip(list);
        for (i, track) in s.definition.tracks.iter().enumerate() {
            let y = list.min.y + 4.0 + i as f32 * TRACK_ROW_H;
            if y > list.max.y {
                break;
            }
            let row = Rect::from_min_max(
                Vec2::new(list.min.x + 4.0, y),
                Vec2::new(list.max.x - 4.0, y + TRACK_ROW_H - 2.0),
            );
            let selected = i == s.selected_track;
            r.draw_rounded_rect(
                row,
                4.0,
                Some(if selected {
                    Color32::from_rgb(45, 64, 92)
                } else {
                    Color32::from_rgb(33, 37, 45)
                }),
                selected.then_some(stroke(Color32::from_rgb(76, 134, 214), 1.0)),
            );
            let (badge, badge_col) = track_badge(&track.kind);
            let badge_rect = Rect::from_min_max(
                Vec2::new(row.min.x + 5.0, row.min.y + 5.0),
                Vec2::new(row.min.x + 21.0, row.max.y - 5.0),
            );
            r.draw_rounded_rect(badge_rect, 3.0, Some(badge_col), None);
            r.draw_text(
                Vec2::new(badge_rect.min.x + 4.5, badge_rect.min.y + 2.0),
                badge,
                Color32::from_rgb(18, 20, 24),
                11.0,
                None,
            );
            if self.renaming_track == Some(i) {
                r.render_widget(&self.rename_input);
            } else {
                r.draw_text(
                    Vec2::new(row.min.x + 27.0, row.min.y + 7.0),
                    &track.name,
                    Color32::from_rgb(226, 232, 242),
                    12.0,
                    Some((row.width() - 86.0).max(20.0)),
                );
            }

            if !s.read_only {
                let del_r = Rect::from_min_max(
                    Vec2::new(row.max.x - 19.0, row.min.y + 5.0),
                    Vec2::new(row.max.x - 3.0, row.max.y - 5.0),
                );
                let dn_r = Rect::from_min_max(
                    Vec2::new(del_r.min.x - 17.0, row.min.y + 5.0),
                    Vec2::new(del_r.min.x - 1.0, row.max.y - 5.0),
                );
                let up_r = Rect::from_min_max(
                    Vec2::new(dn_r.min.x - 17.0, row.min.y + 5.0),
                    Vec2::new(dn_r.min.x - 1.0, row.max.y - 5.0),
                );
                r.draw_text(up_r.min + Vec2::new(3.0, 2.0), "↑", Color32::from_rgb(160, 168, 182), 11.0, None);
                r.draw_text(dn_r.min + Vec2::new(3.0, 2.0), "↓", Color32::from_rgb(160, 168, 182), 11.0, None);
                r.draw_text(del_r.min + Vec2::new(3.0, 1.5), "×", Color32::from_rgb(218, 108, 108), 12.0, None);
                hits.push(HitRect {
                    rect: up_r,
                    action: ToolbarAction::MoveTrackUp(i),
                });
                hits.push(HitRect {
                    rect: dn_r,
                    action: ToolbarAction::MoveTrackDown(i),
                });
                hits.push(HitRect {
                    rect: del_r,
                    action: ToolbarAction::DeleteTrack(i),
                });
            }
            let select_r = Rect::from_min_max(
                row.min,
                Vec2::new(
                    if s.read_only {
                        row.max.x
                    } else {
                        row.max.x - 56.0
                    },
                    row.max.y,
                ),
            );
            hits.push(HitRect {
                rect: select_r,
                action: ToolbarAction::SelectTrack(i),
            });
        }
        r.pop_clip();

        // 4. 右侧标尺与曲线画布
        let outer = self.canvas_outer_rect();
        if outer.width() > 48.0 && outer.height() > 36.0 {
            let track = s.definition.tracks.get(s.selected_track);
            let is_color = track.is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
            let is_event = track.is_some_and(|t| matches!(t.kind, TimelineTrackKind::Event { .. }));
            let ruler = self.ruler_rect();
            let plot = self.plot_rect(is_color);

            r.push_clip(outer);
            // 标尺底色
            r.draw_rect(ruler, Some(Color32::from_rgb(30, 33, 40)), None);
            draw_line(r, 
                Vec2::new(ruler.min.x, ruler.max.y),
                Vec2::new(ruler.max.x, ruler.max.y),
                stroke(Color32::from_rgb(52, 57, 68), 1.0),
            );
            // 曲线背景
            r.draw_rect(plot, Some(Color32::from_rgb(38, 41, 48)), None);

            // 超出有效时长的阴影区域
            let eff_x = Self::time_to_x(&s, plot, s.definition.effective_length());
            let zero_x = Self::time_to_x(&s, plot, 0.0);
            if zero_x > plot.min.x {
                r.draw_rect(
                    Rect::from_min_max(plot.min, Vec2::new(zero_x.min(plot.max.x), plot.max.y)),
                    Some(Color32::from_rgba_unmultiplied(16, 18, 22, 110)),
                    None,
                );
            }
            if eff_x < plot.max.x {
                r.draw_rect(
                    Rect::from_min_max(Vec2::new(eff_x.max(plot.min.x), plot.min.y), plot.max),
                    Some(Color32::from_rgba_unmultiplied(16, 18, 22, 110)),
                    None,
                );
            }

            // 时间轴网格与刻度
            let time_step = nice_step((s.time_max - s.time_min) / 8.0);
            let first_t = (s.time_min / time_step).floor() * time_step;
            let mut t = first_t;
            let mut guard = 0;
            while t <= s.time_max + time_step && guard < 80 {
                let gx = Self::time_to_x(&s, plot, t);
                if gx >= plot.min.x - 1.0 && gx <= plot.max.x + 1.0 {
                    let is_zero = t.abs() < 1e-6;
                    draw_line(r, 
                        Vec2::new(gx, plot.min.y),
                        Vec2::new(gx, plot.max.y),
                        stroke(
                            if is_zero {
                                Color32::from_rgb(105, 114, 130)
                            } else {
                                Color32::from_rgb(52, 56, 66)
                            },
                            1.0,
                        ),
                    );
                    r.draw_text(
                        Vec2::new(gx + 3.0, ruler.min.y + 4.0),
                        &format!("{:.2}", if is_zero { 0.0 } else { t }),
                        Color32::from_rgb(164, 172, 188),
                        10.5,
                        None,
                    );
                }
                t += time_step;
                guard += 1;
            }

            // 有效时长红/橙边界线
            if eff_x >= plot.min.x && eff_x <= plot.max.x {
                draw_line(r, 
                    Vec2::new(eff_x, plot.min.y),
                    Vec2::new(eff_x, plot.max.y),
                    stroke(Color32::from_rgb(208, 122, 68), 1.5),
                );
            }

            // 值轴网格与刻度（非事件轨）
            if !is_event {
                let val_step = nice_step((s.val_max - s.val_min) / 5.0);
                let first_v = (s.val_min / val_step).floor() * val_step;
                let mut v = first_v;
                let mut vguard = 0;
                while v <= s.val_max + val_step && vguard < 60 {
                    let gy = Self::val_to_y(&s, plot, v);
                    if gy >= plot.min.y - 1.0 && gy <= plot.max.y + 1.0 {
                        let is_zero = v.abs() < 1e-6;
                        draw_line(r, 
                            Vec2::new(plot.min.x, gy),
                            Vec2::new(plot.max.x, gy),
                            stroke(
                                if is_zero {
                                    Color32::from_rgb(138, 146, 162)
                                } else {
                                    Color32::from_rgb(52, 56, 66)
                                },
                                if is_zero { 1.2 } else { 1.0 },
                            ),
                        );
                        r.draw_text(
                            Vec2::new(outer.min.x + 4.0, gy - 6.0),
                            &format!("{:.2}", if is_zero { 0.0 } else { v }),
                            Color32::from_rgb(154, 162, 178),
                            10.0,
                            Some(36.0),
                        );
                    }
                    v += val_step;
                    vguard += 1;
                }
            }

            // 颜色轨道实时渐变预览条
            if is_color && let Some(track) = track {
                let cbar = self.color_bar_rect();
                let segs = 48usize;
                for i in 0..segs {
                    let u0 = i as f32 / segs as f32;
                    let u1 = (i + 1) as f32 / segs as f32;
                    let x0 = cbar.min.x + u0 * cbar.width();
                    let x1 = cbar.min.x + u1 * cbar.width();
                    let sample_t = Self::x_to_time(&s, plot, (x0 + x1) * 0.5);
                    if let Some([cr, cg, cb, ca]) = track.sample_color(sample_t) {
                        let col = Color32::from_rgba_unmultiplied(
                            (cr * 255.0).round() as u8,
                            (cg * 255.0).round() as u8,
                            (cb * 255.0).round() as u8,
                            (ca * 255.0).round().max(40.0) as u8,
                        );
                        r.draw_rect(
                            Rect::from_min_max(Vec2::new(x0, cbar.min.y), Vec2::new(x1 + 0.5, cbar.max.y)),
                            Some(col),
                            None,
                        );
                    }
                }
                r.draw_rect(cbar, None, Some(stroke(Color32::from_rgb(70, 76, 88), 1.0)));
            }

            // 绘制当前轨道的曲线与关键帧
            r.push_clip(plot);
            if let Some(track) = track {
                match &track.kind {
                    TimelineTrackKind::Float { keys } => {
                        draw_curve(r, &s, plot, keys, Color32::from_rgb(92, 214, 134), 2.0);
                        draw_float_keys(r, &s, plot, keys, s.selected_track, 0, s.selected_key);
                    }
                    TimelineTrackKind::Vector { x, y, z } => {
                        let curves = [
                            (0, x, Color32::from_rgb(232, 92, 92)),
                            (1, y, Color32::from_rgb(92, 206, 118)),
                            (2, z, Color32::from_rgb(86, 156, 236)),
                        ];
                        for (ch, keys, col) in curves {
                            let active = ch == s.selected_channel;
                            draw_curve(r, &s, plot, keys, col, if active { 2.2 } else { 1.1 });
                        }
                        for (ch, keys, _) in curves {
                            if ch == s.selected_channel {
                                draw_float_keys(r, &s, plot, keys, s.selected_track, ch, s.selected_key);
                            }
                        }
                    }
                    TimelineTrackKind::Color { r: cr, g, b, a } => {
                        let curves = [
                            (0, cr, Color32::from_rgb(232, 92, 92)),
                            (1, g, Color32::from_rgb(92, 206, 118)),
                            (2, b, Color32::from_rgb(86, 156, 236)),
                            (3, a, Color32::from_rgb(196, 202, 214)),
                        ];
                        for (ch, keys, col) in curves {
                            let active = ch == s.selected_channel;
                            draw_curve(r, &s, plot, keys, col, if active { 2.2 } else { 1.1 });
                        }
                        for (ch, keys, _) in curves {
                            if ch == s.selected_channel {
                                draw_float_keys(r, &s, plot, keys, s.selected_track, ch, s.selected_key);
                            }
                        }
                    }
                    TimelineTrackKind::Event { keys } => {
                        let mid_y = (plot.min.y + plot.max.y) * 0.5;
                        draw_line(r, 
                            Vec2::new(plot.min.x, mid_y),
                            Vec2::new(plot.max.x, mid_y),
                            stroke(Color32::from_rgb(98, 72, 76), 1.5),
                        );
                        for (ki, k) in keys.iter().enumerate() {
                            let kx = Self::time_to_x(&s, plot, k.time);
                            let selected = s.selected_key
                                == Some(KeySelection {
                                    track_index: s.selected_track,
                                    channel: 0,
                                    key_index: ki,
                                });
                            draw_line(r, 
                                Vec2::new(kx, plot.min.y),
                                Vec2::new(kx, plot.max.y),
                                stroke(
                                    if selected {
                                        Color32::from_rgb(96, 184, 255)
                                    } else {
                                        Color32::from_rgb(224, 88, 88)
                                    },
                                    1.5,
                                ),
                            );
                            draw_diamond(
                                r,
                                Vec2::new(kx, mid_y),
                                6.0,
                                if selected {
                                    Color32::from_rgb(76, 178, 255)
                                } else {
                                    Color32::from_rgb(236, 98, 98)
                                },
                            );
                        }
                    }
                }
            }
            r.pop_clip();

            // 播放预览游标线
            let cx = Self::time_to_x(&s, plot, s.cursor_time);
            if cx >= plot.min.x && cx <= plot.max.x {
                draw_line(r, 
                    Vec2::new(cx, ruler.min.y),
                    Vec2::new(cx, plot.max.y),
                    stroke(Color32::from_rgb(242, 198, 72), 1.5),
                );
                r.draw_rect(
                    Rect::from_min_max(Vec2::new(cx - 4.0, ruler.min.y), Vec2::new(cx + 4.0, ruler.min.y + 8.0)),
                    Some(Color32::from_rgb(242, 198, 72)),
                    None,
                );
            }
            r.pop_clip();
        }
        r.pop_clip();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        // 处理重命名输入框事件
        if ctx.target() == self.rename_input.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.finish_rename(true);
                ctx.request_layout();
                return;
            }
            if ctx.phase() == UiEventPhase::Capture
                && let UiEventKind::Key(k) = &event.kind
            {
                if k.key == UiKey::Enter {
                    self.finish_rename(true);
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
                if k.key == UiKey::Escape {
                    self.finish_rename(false);
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }

        // 键盘快捷键：Delete / Backspace 删除选中关键帧
        if let UiEventKind::Key(k) = &event.kind {
            if matches!(k.key, UiKey::Delete | UiKey::Backspace) {
                if self.state.borrow_mut().delete_selected_key() {
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            if k.key == UiKey::Escape && self.renaming_track.is_some() {
                self.finish_rename(false);
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
        }

        // 触控板捏合（Pinch）缩放时间轴，保持指针位置对应的时间点锚定
        if let UiEventKind::Zoom { position, factor } = &event.kind {
            let outer = self.canvas_outer_rect();
            if contains(outer, *position) && factor.is_finite() && *factor > 0.0 {
                let mut s = self.state.borrow_mut();
                let is_color = s
                    .definition
                    .tracks
                    .get(s.selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                let anchor = Self::x_to_time(&s, plot, position.x);
                // factor > 1 为向外捏合（放大，缩小可见时间跨度），factor < 1 为向内捏合（缩小）
                let span = ((s.time_max - s.time_min) / *factor).clamp(0.1, 100_000.0);
                let ratio = ((position.x - plot.min.x) / plot.width().max(1.0)) as f64;
                s.time_min = anchor - ratio * span;
                s.time_max = s.time_min + span;
                s.bump();
                drop(s);
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }

        // 双指滑动平移画布（与 UI 画布直接操纵方向一致：screen_delta = -wheel.delta）
        if let Some(wheel) = editor_input::wheel(event) {
            let outer = self.canvas_outer_rect();
            if contains(outer, wheel.position) {
                let mut s = self.state.borrow_mut();
                let is_color = s
                    .definition
                    .tracks
                    .get(s.selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                pan_plot(&mut s, plot, -wheel.delta);
                drop(s);
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }

        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };

        match pointer.phase {
            editor_input::PointerPhase::Begin => {
                if self.renaming_track.is_some() {
                    self.finish_rename(true);
                    ctx.request_layout();
                }
                // 先检测工具栏 / 轨道列表命中
                if pointer.button == eui::PointerButton::Primary {
                    let hit_action = self
                        .hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|h| contains(h.rect, pointer.position))
                        .map(|h| h.action);
                    if let Some(action) = hit_action {
                        if action == ToolbarAction::LengthScrub {
                            let start_length = self.state.borrow().definition.length;
                            self.drag = Some(DragMode::ScrubLength {
                                start_x: pointer.position.x,
                                start_length,
                            });
                            self.drag_dirty = false;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.stop_propagation();
                            return;
                        }
                        self.execute_action(action, ctx);
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                }

                let outer = self.canvas_outer_rect();
                if !contains(outer, pointer.position) {
                    return;
                }

                // 中键或右键拖动画布平移
                if pointer.button != eui::PointerButton::Primary {
                    self.drag = Some(DragMode::Pan {
                        last: pointer.position,
                    });
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }

                let ruler = self.ruler_rect();
                let is_color = self
                    .state
                    .borrow()
                    .definition
                    .tracks
                    .get(self.state.borrow().selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);

                // 点击标尺拖动游标
                if contains(ruler, pointer.position) {
                    let mut s = self.state.borrow_mut();
                    s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                    s.bump();
                    self.drag = Some(DragMode::Cursor);
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }

                if contains(plot, pointer.position) {
                    // 命中关键帧？
                    let hit_key = {
                        let s = self.state.borrow();
                        hit_test_key(&s, plot, pointer.position)
                    };
                    if let Some(sel) = hit_key {
                        let mut s = self.state.borrow_mut();
                        s.selected_key = Some(sel);
                        s.bump();
                        if !s.read_only {
                            self.drag = Some(DragMode::Key {
                                track_index: sel.track_index,
                                channel: sel.channel,
                                key_index: sel.key_index,
                            });
                            self.drag_dirty = false;
                            ctx.capture_pointer();
                        }
                        self.dirty = true;
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }

                    // 双击或 Shift+单击插入关键帧
                    let now = Instant::now();
                    let is_double = self.last_canvas_click.is_some_and(|(at, pos)| {
                        now.duration_since(at).as_millis() <= 400 && pos.distance(pointer.position) <= 8.0
                    });
                    self.last_canvas_click = Some((now, pointer.position));
                    if is_double || pointer.modifiers.shift {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.insert_key(t, v) {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }

                    // 空白处单击取消关键帧选中并定位游标
                    let mut s = self.state.borrow_mut();
                    s.selected_key = None;
                    s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                    s.bump();
                    self.dirty = true;
                    ctx.request_focus();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            editor_input::PointerPhase::Update => {
                let Some(mode) = self.drag else {
                    return;
                };
                let is_color = self
                    .state
                    .borrow()
                    .definition
                    .tracks
                    .get(self.state.borrow().selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                match mode {
                    DragMode::Cursor => {
                        let mut s = self.state.borrow_mut();
                        s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                        s.bump();
                    }
                    DragMode::Key {
                        track_index,
                        channel,
                        key_index,
                    } => {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.update_key_position(track_index, channel, key_index, t, v) {
                            self.drag_dirty = true;
                        }
                    }
                    DragMode::Pan { last } => {
                        let delta = pointer.position - last;
                        self.drag = Some(DragMode::Pan {
                            last: pointer.position,
                        });
                        let mut s = self.state.borrow_mut();
                        pan_plot(&mut s, plot, delta);
                    }
                    DragMode::ScrubLength {
                        start_x,
                        start_length,
                    } => {
                        let dx = (pointer.position.x - start_x) as f64;
                        let next = (start_length + dx * 0.05).clamp(0.1, 10_000.0);
                        let rounded = (next * 100.0).round() / 100.0;
                        let mut s = self.state.borrow_mut();
                        if !s.read_only && (s.definition.length - rounded).abs() >= 1e-4 {
                            s.definition.length = rounded;
                            s.bump();
                            self.drag_dirty = true;
                        }
                    }
                }
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
            }
            editor_input::PointerPhase::End
            | editor_input::PointerPhase::Cancel
            | editor_input::PointerPhase::Leave => {
                if let Some(mode) = self.drag.take() {
                    if self.drag_dirty
                        && matches!(mode, DragMode::Key { .. } | DragMode::ScrubLength { .. })
                    {
                        self.state.borrow_mut().commit();
                    }
                    self.drag_dirty = false;
                    ctx.release_pointer();
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            editor_input::PointerPhase::Enter => {}
        }
    }

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: eui::FocusPolicy::Strong,
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}

fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

/// 按屏幕位移 `screen_delta` 平移时间轴与值轴视口（正位移表示内容向屏幕右/下移动）。
fn pan_plot(s: &mut TimelinePanelState, plot: Rect, screen_delta: Vec2) {
    let dt = -(screen_delta.x / plot.width().max(1.0)) as f64 * (s.time_max - s.time_min);
    let dv = (screen_delta.y / plot.height().max(1.0)) as f64 * (s.val_max - s.val_min);
    s.time_min += dt;
    s.time_max += dt;
    s.val_min += dv;
    s.val_max += dv;
    s.bump();
}

fn stroke(color: Color32, width: f32) -> StrokeStyle {
    StrokeStyle { color, width }
}

fn draw_line(r: &mut Renderer, a: Vec2, b: Vec2, style: StrokeStyle) {
    r.draw_polyline(&[a, b], style, false);
}

fn channel_count(kind: &TimelineTrackKind) -> usize {
    match kind {
        TimelineTrackKind::Float { .. } | TimelineTrackKind::Event { .. } => 1,
        TimelineTrackKind::Vector { .. } => 3,
        TimelineTrackKind::Color { .. } => 4,
    }
}

fn key_count(track: &TimelineTrack, channel: usize) -> usize {
    match &track.kind {
        TimelineTrackKind::Event { keys } => keys.len(),
        _ => float_keys(&track.kind, channel).map_or(0, |k| k.len()),
    }
}

fn float_keys(kind: &TimelineTrackKind, channel: usize) -> Option<&[TimelineFloatKey]> {
    match (kind, channel) {
        (TimelineTrackKind::Float { keys }, 0) => Some(keys),
        (TimelineTrackKind::Vector { x, .. }, 0) => Some(x),
        (TimelineTrackKind::Vector { y, .. }, 1) => Some(y),
        (TimelineTrackKind::Vector { z, .. }, 2) => Some(z),
        (TimelineTrackKind::Color { r, .. }, 0) => Some(r),
        (TimelineTrackKind::Color { g, .. }, 1) => Some(g),
        (TimelineTrackKind::Color { b, .. }, 2) => Some(b),
        (TimelineTrackKind::Color { a, .. }, 3) => Some(a),
        _ => None,
    }
}

fn float_keys_mut(kind: &mut TimelineTrackKind, channel: usize) -> Option<&mut Vec<TimelineFloatKey>> {
    match (kind, channel) {
        (TimelineTrackKind::Float { keys }, 0) => Some(keys),
        (TimelineTrackKind::Vector { x, .. }, 0) => Some(x),
        (TimelineTrackKind::Vector { y, .. }, 1) => Some(y),
        (TimelineTrackKind::Vector { z, .. }, 2) => Some(z),
        (TimelineTrackKind::Color { r, .. }, 0) => Some(r),
        (TimelineTrackKind::Color { g, .. }, 1) => Some(g),
        (TimelineTrackKind::Color { b, .. }, 2) => Some(b),
        (TimelineTrackKind::Color { a, .. }, 3) => Some(a),
        _ => None,
    }
}

fn track_badge(kind: &TimelineTrackKind) -> (&'static str, Color32) {
    match kind {
        TimelineTrackKind::Float { .. } => ("F", Color32::from_rgb(76, 186, 114)),
        TimelineTrackKind::Vector { .. } => ("V", Color32::from_rgb(228, 160, 62)),
        TimelineTrackKind::Color { .. } => ("C", Color32::from_rgb(206, 108, 198)),
        TimelineTrackKind::Event { .. } => ("E", Color32::from_rgb(224, 88, 88)),
    }
}

fn format_track_sample(track: &TimelineTrack, seconds: f64) -> String {
    match &track.kind {
        TimelineTrackKind::Float { .. } => {
            format!("值 {:.3}", track.sample_float(seconds).unwrap_or(0.0))
        }
        TimelineTrackKind::Vector { .. } => {
            let [x, y, z] = track.sample_vector(seconds).unwrap_or([0.0; 3]);
            format!("({x:.2}, {y:.2}, {z:.2})")
        }
        TimelineTrackKind::Color { .. } => {
            let [r, g, b, a] = track.sample_color(seconds).unwrap_or([0.0; 4]);
            format!("RGBA({r:.2}, {g:.2}, {b:.2}, {a:.2})")
        }
        TimelineTrackKind::Event { keys } => format!("事件帧 {} 个", keys.len()),
    }
}

fn draw_chip_button(
    r: &mut Renderer,
    rect: Rect,
    label: &str,
    active: bool,
    accent: Option<Color32>,
) {
    let fill = if active {
        Color32::from_rgb(56, 98, 156)
    } else {
        Color32::from_rgb(42, 46, 56)
    };
    let border = accent
        .filter(|_| !active)
        .unwrap_or_else(|| {
            if active {
                Color32::from_rgb(96, 158, 240)
            } else {
                Color32::from_rgb(64, 70, 84)
            }
        });
    r.draw_rounded_rect(rect, 4.0, Some(fill), Some(stroke(border, 1.0)));
    r.draw_text(
        Vec2::new(rect.min.x + 5.0, rect.min.y + 3.5),
        label,
        if active {
            Color32::from_rgb(242, 246, 255)
        } else {
            Color32::from_rgb(212, 218, 230)
        },
        11.0,
        Some((rect.width() - 6.0).max(0.0)),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_stepper_group(
    r: &mut Renderer,
    hits: &mut Vec<HitRect>,
    mut x: f32,
    y: f32,
    label: &str,
    value: &str,
    editable: bool,
    minus_action: ToolbarAction,
    plus_action: ToolbarAction,
) -> f32 {
    r.draw_text(
        Vec2::new(x, y + 3.0),
        label,
        Color32::from_rgb(156, 164, 180),
        11.0,
        None,
    );
    x += label.chars().count() as f32 * 11.0 + 6.0;
    if editable {
        let m = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 18.0, y + 20.0));
        draw_chip_button(r, m, "-", false, None);
        hits.push(HitRect {
            rect: m,
            action: minus_action,
        });
        x += 20.0;
    }
    let val_r = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 56.0, y + 20.0));
    draw_chip_button(r, val_r, value, false, None);
    x += 58.0;
    if editable {
        let p = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 18.0, y + 20.0));
        draw_chip_button(r, p, "+", false, None);
        hits.push(HitRect {
            rect: p,
            action: plus_action,
        });
        x += 20.0;
    }
    x
}

fn draw_curve(
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    color: Color32,
    width: f32,
) {
    if keys.is_empty() {
        return;
    }
    let samples = ((plot.width() / 4.0).round() as usize).clamp(32, 240);
    let mut prev: Option<Vec2> = None;
    for i in 0..=samples {
        let u = i as f32 / samples as f32;
        let px = plot.min.x + u * plot.width();
        let t = BlueprintTimelinePanel::x_to_time(s, plot, px);
        let v = sample_float_keys(keys, t);
        let py = BlueprintTimelinePanel::val_to_y(s, plot, v);
        let pt = Vec2::new(px, py);
        if let Some(p0) = prev {
            draw_line(r, p0, pt, stroke(color, width));
        }
        prev = Some(pt);
    }
}

fn draw_float_keys(
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    track_index: usize,
    channel: usize,
    selected: Option<KeySelection>,
) {
    for (ki, key) in keys.iter().enumerate() {
        let pos = Vec2::new(
            BlueprintTimelinePanel::time_to_x(s, plot, key.time),
            BlueprintTimelinePanel::val_to_y(s, plot, key.value),
        );
        let is_sel = selected
            == Some(KeySelection {
                track_index,
                channel,
                key_index: ki,
            });
        let fill = if is_sel {
            Color32::from_rgb(66, 178, 255)
        } else {
            match key.interp {
                TimelineInterpMode::Linear => Color32::from_rgb(236, 240, 248),
                TimelineInterpMode::Cubic => Color32::from_rgb(138, 232, 168),
                TimelineInterpMode::Constant => Color32::from_rgb(242, 198, 92),
            }
        };
        draw_diamond(r, pos, if is_sel { 5.5 } else { 4.5 }, fill);
    }
}

fn draw_diamond(r: &mut Renderer, center: Vec2, radius: f32, fill: Color32) {
    let rect = Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
    r.draw_rounded_rect(
        rect,
        radius * 0.35,
        Some(fill),
        Some(stroke(Color32::from_rgb(18, 20, 26), 1.2)),
    );
}

fn hit_test_key(s: &TimelinePanelState, plot: Rect, point: Vec2) -> Option<KeySelection> {
    let track = s.definition.tracks.get(s.selected_track)?;
    match &track.kind {
        TimelineTrackKind::Event { keys } => {
            let mid_y = (plot.min.y + plot.max.y) * 0.5;
            for (ki, k) in keys.iter().enumerate() {
                let pos = Vec2::new(BlueprintTimelinePanel::time_to_x(s, plot, k.time), mid_y);
                if (point.x - pos.x).abs() <= KEY_HIT_RADIUS && (point.y - pos.y).abs() <= 24.0 {
                    return Some(KeySelection {
                        track_index: s.selected_track,
                        channel: 0,
                        key_index: ki,
                    });
                }
            }
            None
        }
        _ => {
            let keys = float_keys(&track.kind, s.selected_channel)?;
            for (ki, k) in keys.iter().enumerate() {
                let pos = Vec2::new(
                    BlueprintTimelinePanel::time_to_x(s, plot, k.time),
                    BlueprintTimelinePanel::val_to_y(s, plot, k.value),
                );
                if point.distance(pos) <= KEY_HIT_RADIUS {
                    return Some(KeySelection {
                        track_index: s.selected_track,
                        channel: s.selected_channel,
                        key_index: ki,
                    });
                }
            }
            None
        }
    }
}

fn nice_step(raw: f64) -> f64 {
    let raw = raw.abs().max(1e-4);
    let exp = raw.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = raw / base;
    let step = if frac <= 1.5 {
        1.0
    } else if frac <= 3.0 {
        2.0
    } else if frac <= 7.0 {
        5.0
    } else {
        10.0
    };
    step * base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_actions::BlueprintEditContext;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    fn test_context() -> BlueprintEditContext {
        let mut ids = SystemIdGenerator;
        BlueprintEditContext {
            project: ids.generate(),
            asset: ids.generate(),
            graph: blueprint_editor::GraphTarget::Definition {
                definition: ids.generate(),
                graph: ids.generate(),
            },
            project_revision: Default::default(),
            document_revision: 1,
        }
    }

    #[test]
    fn track_crud_reorder_rename_and_commit_roundtrip() {
        let handle = BlueprintTimelineHandle::new();
        let ctx = test_context();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(ctx, node, "门动画".into(), DEFAULT_TIMELINE, false);

        {
            let mut s = handle.state.borrow_mut();
            assert_eq!(s.definition.tracks.len(), 1);
            assert!(s.add_track('V'));
            assert!(s.add_track('C'));
            assert!(s.add_track('E'));
            assert_eq!(s.definition.tracks.len(), 4);
            assert!(s.move_track(3, -1));
            assert!(matches!(
                s.definition.tracks[2].kind,
                TimelineTrackKind::Event { .. }
            ));
            assert!(s.rename_track(2, "触发音效"));
            assert_eq!(s.definition.tracks[2].name, "触发音效");
            assert!(s.delete_track(1));
            assert_eq!(s.definition.tracks.len(), 3);
        }

        let edit = handle.take_pending_edit().expect("应生成属性编辑动作");
        let BlueprintEditKind::SetProperty {
            node: edit_node,
            name,
            value: SemanticValue::Text(encoded),
        } = edit.kind
        else {
            panic!("预期 SetProperty(Text)");
        };
        assert_eq!(edit_node, node);
        assert_eq!(name, PROPERTY_TIMELINE);
        let reparsed = TimelineDefinition::parse(&encoded).expect("序列化结果必须合法");
        assert_eq!(reparsed.tracks.len(), 3);
        assert_eq!(reparsed.tracks[1].name, "触发音效");
    }

    #[test]
    fn keyframe_insert_drag_interp_and_delete_work() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(test_context(), node, "曲线".into(), DEFAULT_TIMELINE, false);

        {
            let mut s = handle.state.borrow_mut();
            assert!(s.insert_key(2.5, 0.75));
            let sel = s.selected_key.expect("插入后应自动选中新关键帧");
            assert_eq!(sel.key_index, 1);
            assert!(s.cycle_selected_key_interp());
            assert!(s.update_key_position(0, 0, 1, 3.0, 0.9));
            s.commit();
            let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
                panic!("预期浮点轨");
            };
            assert_eq!(keys.len(), 3);
            assert_eq!(keys[1].time, 3.0);
            assert_eq!(keys[1].value, 0.9);
            assert_eq!(keys[1].interp, TimelineInterpMode::Cubic);

            assert!(s.delete_selected_key());
            let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
                panic!("预期浮点轨");
            };
            assert_eq!(keys.len(), 2);
        }
        assert!(handle.take_pending_edit().is_some());
    }

    #[test]
    fn read_only_mode_blocks_mutations() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(test_context(), node, "只读".into(), DEFAULT_TIMELINE, true);
        {
            let mut s = handle.state.borrow_mut();
            assert!(!s.add_track('F'));
            assert!(!s.insert_key(1.0, 0.5));
            assert!(!s.set_length(10.0));
            assert!(!s.rename_track(0, "改名"));
            assert!(!s.delete_track(0));
        }
        assert!(handle.take_pending_edit().is_none());
    }

    #[test]
    fn two_finger_wheel_pans_timeline_canvas_without_changing_span() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(test_context(), node, "平移测试".into(), DEFAULT_TIMELINE, false);
        let mut scene = eui::UiScene::new(handle.widget());
        let size = Vec2::new(800.0, 320.0);
        scene.update(size, eui::UiInput::default());

        let (t0_min, t0_max, v0_min, v0_max) = {
            let s = handle.state.borrow();
            (s.time_min, s.time_max, s.val_min, s.val_max)
        };
        let t_span = t0_max - t0_min;
        let v_span = v0_max - v0_min;

        // 位于右侧曲线画布内，模拟双指滑动（scroll_delta = (-40, 20) 对应内容向右 40px、向上 20px）
        let frame = scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(500.0, 180.0),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-40.0, 20.0),
                ..Default::default()
            },
        );
        assert!(frame.wheel_consumed);

        let s = handle.state.borrow();
        assert!(s.time_min < t0_min, "向右滑动应使时间窗口左移（内容右移）");
        assert!(s.val_min < v0_min, "向上滑动应使值窗口下移（内容上移）");
        assert!(((s.time_max - s.time_min) - t_span).abs() < 1e-9);
        assert!(((s.val_max - s.val_min) - v_span).abs() < 1e-9);
    }

    #[test]
    fn pinch_zoom_scales_time_axis_and_keeps_pointer_anchored() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(test_context(), node, "缩放测试".into(), DEFAULT_TIMELINE, false);
        let mut scene = eui::UiScene::new(handle.widget());
        let size = Vec2::new(800.0, 320.0);
        scene.update(size, eui::UiInput::default());

        let pointer = Vec2::new(520.0, 180.0);
        let plot = scene
            .root()
            .as_any()
            .downcast_ref::<BlueprintTimelinePanel>()
            .unwrap()
            .plot_rect(false);
        let (span_before, anchor_before) = {
            let s = handle.state.borrow();
            (
                s.time_max - s.time_min,
                BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x),
            )
        };

        // 向外捏合（factor = 2.0）应放大时间轴（可见时间跨度减半），且指针处时间不变
        let frame = scene.update_with_event(
            size,
            eui::UiInput::default(),
            UiEventKind::Zoom {
                position: pointer,
                factor: 2.0,
            },
        );
        assert!(frame.wheel_consumed);
        {
            let s = handle.state.borrow();
            let span_after = s.time_max - s.time_min;
            let anchor_after = BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x);
            assert!((span_after - span_before * 0.5).abs() < 1e-6);
            assert!((anchor_after - anchor_before).abs() < 1e-6);
        }

        // 向内捏合（factor = 0.5）应还原时间跨度
        scene.update_with_event(
            size,
            eui::UiInput::default(),
            UiEventKind::Zoom {
                position: pointer,
                factor: 0.5,
            },
        );
        let s = handle.state.borrow();
        assert!(((s.time_max - s.time_min) - span_before).abs() < 1e-6);
        assert!((BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x) - anchor_before).abs() < 1e-6);
    }
}
