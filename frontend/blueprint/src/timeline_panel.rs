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
    Handle {
        track_index: usize,
        channel: usize,
        key_index: usize,
        is_right: bool,
    },
    ScrubLength {
        start_x: f32,
        start_length: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContextSubmenu {
    None,
    HandleType,
    Interpolation,
    EasingType,
}

#[derive(Clone, Copy, Debug)]
struct ContextMenuState {
    anchor: Vec2,
    click_time: f64,
    click_value: f64,
    submenu: ContextSubmenu,
    hovered_main: Option<usize>,
    hovered_item: Option<MenuAction>,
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
    KeyTimeMinus,
    KeyTimePlus,
    KeyValueMinus,
    KeyValuePlus,
    OpenInterpMenu,
    OpenHandleMenu,
    OpenEasingMenu,
    DeleteKey,
    SelectTrack(usize),
    ToggleExpandTrack(usize),
    SelectTrackChannel(usize, usize),
    ToggleChannelVisible(usize, usize),
    MoveTrackUp(usize),
    MoveTrackDown(usize),
    DeleteTrack(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAction {
    CopyKey,
    PasteKey,
    PasteKeyFlipped,
    OpenSubmenu(ContextSubmenu),
    SetHandleType(TimelineHandleType),
    SetInterpMode(TimelineInterpMode),
    SetEasingType(TimelineEasingType),
    InsertKeyAtClick,
    DuplicateKey,
    DeleteKey,
}

#[derive(Clone, Debug)]
struct MenuHitRect {
    rect: Rect,
    action: MenuAction,
    is_submenu_trigger: Option<ContextSubmenu>,
    main_row_index: Option<usize>,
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
    /// 折叠状态的轨道 ID 集合（默认所有多分量轨道均为展开状态）。
    collapsed_tracks: BTreeSet<String>,
    /// 隐藏的曲线分量 `(track_id, channel)`。
    hidden_channels: BTreeSet<(String, usize)>,
    /// 复制的关键帧剪贴板。
    copied_key: Option<TimelineFloatKey>,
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
            collapsed_tracks: BTreeSet::new(),
            hidden_channels: BTreeSet::new(),
            copied_key: None,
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

    fn is_track_expanded(&self, track: &TimelineTrack) -> bool {
        channel_count(&track.kind) > 1 && !self.collapsed_tracks.contains(&track.id)
    }

    fn is_channel_visible(&self, track: &TimelineTrack, channel: usize) -> bool {
        !self.hidden_channels.contains(&(track.id.clone(), channel))
    }

    fn toggle_track_expanded(&mut self, track_index: usize) {
        let Some(track) = self.definition.tracks.get(track_index) else {
            return;
        };
        if channel_count(&track.kind) <= 1 {
            return;
        }
        let id = track.id.clone();
        if !self.collapsed_tracks.remove(&id) {
            self.collapsed_tracks.insert(id);
        }
        self.bump();
    }

    fn toggle_channel_visible(&mut self, track_index: usize, channel: usize) {
        let Some(track) = self.definition.tracks.get(track_index) else {
            return;
        };
        let key = (track.id.clone(), channel);
        if !self.hidden_channels.remove(&key) {
            self.hidden_channels.insert(key);
        }
        self.bump();
    }

    fn select_track_channel(&mut self, track_index: usize, channel: usize) {
        let Some(track) = self.definition.tracks.get(track_index) else {
            return;
        };
        let max_ch = channel_count(&track.kind);
        let ch = channel.min(max_ch.saturating_sub(1));
        let track_changed = self.selected_track != track_index;
        self.selected_track = track_index;
        self.selected_channel = ch;
        // 选中隐藏分量时自动恢复可见
        self.hidden_channels.remove(&(track.id.clone(), ch));
        if self
            .selected_key
            .is_some_and(|sel| sel.track_index != track_index || sel.channel != ch)
        {
            self.selected_key = None;
        }
        if track_changed {
            self.fit_vertical();
        }
        self.bump();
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
            let pad = span * 0.25;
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
        if encoded == self.last_synced_text {
            return;
        }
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
        let removed = self.definition.tracks.remove(index);
        self.collapsed_tracks.remove(&removed.id);
        self.hidden_channels.retain(|(id, _)| id != &removed.id);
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
                if keys.len() >= MAX_TIMELINE_KEYS || keys.iter().any(|k| (k.time - t).abs() < 1e-4)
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
                let v = if is_color {
                    value.clamp(0.0, 1.0)
                } else {
                    value
                };
                let v = (v * 1000.0).round() / 1000.0;
                let Some(keys) = float_keys_mut(&mut track.kind, self.selected_channel) else {
                    return false;
                };
                if keys.len() >= MAX_TIMELINE_KEYS || keys.iter().any(|k| (k.time - t).abs() < 1e-4)
                {
                    return false;
                }
                let pos = keys.partition_point(|k| k.time < t);
                keys.insert(pos, TimelineFloatKey::bezier(t, v));
                recalculate_handles(keys);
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
                recalculate_handles(keys);
            }
        }
        self.selected_key = None;
        self.commit();
        true
    }

    fn copy_selected_key(&mut self) -> bool {
        let Some(sel) = self.selected_key else {
            return false;
        };
        let Some(track) = self.definition.tracks.get(sel.track_index) else {
            return false;
        };
        let Some(key) = float_keys(&track.kind, sel.channel).and_then(|ks| ks.get(sel.key_index))
        else {
            return false;
        };
        self.copied_key = Some(*key);
        self.bump();
        true
    }

    fn paste_key_at(&mut self, target_time: f64, flipped: bool) -> bool {
        if self.read_only {
            return false;
        }
        let Some(mut src) = self.copied_key else {
            return false;
        };
        let Some(track) = self.definition.tracks.get_mut(self.selected_track) else {
            return false;
        };
        let is_color = matches!(track.kind, TimelineTrackKind::Color { .. });
        let Some(keys) = float_keys_mut(&mut track.kind, self.selected_channel) else {
            return false;
        };
        let mut t = ((target_time.max(0.0)) * 1000.0).round() / 1000.0;
        while keys.iter().any(|k| (k.time - t).abs() < 1e-3) {
            t = ((t + 0.1) * 1000.0).round() / 1000.0;
        }
        if keys.len() >= MAX_TIMELINE_KEYS {
            return false;
        }
        let mut v = if flipped { -src.value } else { src.value };
        if is_color {
            v = v.clamp(0.0, 1.0);
        }
        v = (v * 1000.0).round() / 1000.0;
        if flipped {
            let l_dy = src.handle_left[1] - src.value;
            let r_dy = src.handle_right[1] - src.value;
            src.handle_left[1] = src.value - l_dy;
            src.handle_right[1] = src.value - r_dy;
        }
        src.translate_to(t, v);
        let pos = keys.partition_point(|k| k.time < t);
        keys.insert(pos, src);
        recalculate_handles(keys);
        self.selected_key = Some(KeySelection {
            track_index: self.selected_track,
            channel: self.selected_channel,
            key_index: pos,
        });
        self.commit();
        true
    }

    fn duplicate_selected_key(&mut self) -> bool {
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
                let Some(src) = keys.get(sel.key_index).copied() else {
                    return false;
                };
                if keys.len() >= MAX_TIMELINE_KEYS {
                    return false;
                }
                let mut t = ((src.time + 0.25) * 1000.0).round() / 1000.0;
                while keys.iter().any(|k| (k.time - t).abs() < 1e-3) {
                    t = ((t + 0.1) * 1000.0).round() / 1000.0;
                }
                let pos = keys.partition_point(|k| k.time < t);
                keys.insert(pos, TimelineEventKey { time: t });
                self.selected_key = Some(KeySelection {
                    track_index: sel.track_index,
                    channel: 0,
                    key_index: pos,
                });
            }
            _ => {
                let Some(keys) = float_keys_mut(&mut track.kind, sel.channel) else {
                    return false;
                };
                let Some(mut src) = keys.get(sel.key_index).copied() else {
                    return false;
                };
                if keys.len() >= MAX_TIMELINE_KEYS {
                    return false;
                }
                let mut t = ((src.time + 0.25) * 1000.0).round() / 1000.0;
                while keys.iter().any(|k| (k.time - t).abs() < 1e-3) {
                    t = ((t + 0.1) * 1000.0).round() / 1000.0;
                }
                src.translate_to(t, src.value);
                let pos = keys.partition_point(|k| k.time < t);
                keys.insert(pos, src);
                recalculate_handles(keys);
                self.selected_key = Some(KeySelection {
                    track_index: sel.track_index,
                    channel: sel.channel,
                    key_index: pos,
                });
            }
        }
        self.commit();
        true
    }

    fn set_selected_key_handle_type(&mut self, handle_type: TimelineHandleType) -> bool {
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
        key.set_handle_type(handle_type);
        // 切换手柄类型时自动切换为 Bezier 便于直接调节（若原为 Linear/Constant）
        if !key.interp.is_bezier() {
            key.interp = TimelineInterpMode::Bezier;
        }
        recalculate_handles(keys);
        self.commit();
        true
    }

    fn set_selected_key_interp(&mut self, interp: TimelineInterpMode) -> bool {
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
        key.interp = interp;
        if interp.is_bezier() {
            recalculate_handles(keys);
        }
        self.commit();
        true
    }

    fn set_selected_key_easing(&mut self, easing: TimelineEasingType) -> bool {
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
        key.easing = easing;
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
                let t = bounded_key_time(time, min_t, max_t, keys[key_index].time);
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
                let t = bounded_key_time(time, min_t, max_t, keys[key_index].time);
                let v = if is_color {
                    value.clamp(0.0, 1.0)
                } else {
                    value
                };
                let v = (v * 1000.0).round() / 1000.0;
                keys[key_index].translate_to(t, v);
                recalculate_handles(keys);
            }
        }
        self.bump();
        true
    }

    fn update_handle_position(
        &mut self,
        track_index: usize,
        channel: usize,
        key_index: usize,
        is_right: bool,
        time: f64,
        value: f64,
    ) -> bool {
        if self.read_only {
            return false;
        }
        let Some(track) = self.definition.tracks.get_mut(track_index) else {
            return false;
        };
        let Some(keys) = float_keys_mut(&mut track.kind, channel) else {
            return false;
        };
        let Some(key) = keys.get_mut(key_index) else {
            return false;
        };
        let t = (time * 1000.0).round() / 1000.0;
        let v = (value * 1000.0).round() / 1000.0;
        key.drag_handle(is_right, t, v);
        self.bump();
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

    fn selected_float_key(&self) -> Option<TimelineFloatKey> {
        let sel = self.selected_key?;
        let track = self.definition.tracks.get(sel.track_index)?;
        float_keys(&track.kind, sel.channel)?
            .get(sel.key_index)
            .copied()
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
                s.collapsed_tracks.clear();
                s.hidden_channels.clear();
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

    /// 当外部（如撤销/重做、检查器修改）更新了同一节点时同步数据，返回状态是否发生变化。
    pub fn sync(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        title: String,
        serialized: &str,
        read_only: bool,
    ) -> bool {
        let mut s = self.state.borrow_mut();
        if s.node != Some(node)
            || s.context.map(BlueprintEditContext::view_key) != Some(context.view_key())
        {
            return false;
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
        changed
    }

    /// 在同一张蓝图处于瞬态重读或 Busy 窗口时临时切换只读状态，不关闭面板或丢失视口/选中态。
    pub fn set_read_only(&self, read_only: bool) -> bool {
        let mut s = self.state.borrow_mut();
        if s.read_only == read_only {
            return false;
        }
        s.read_only = read_only;
        s.bump();
        true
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

/// 底部面板中的 Blender 风格时间轴曲线编辑器控件。
pub struct BlueprintTimelinePanel {
    id: WidgetId,
    bounds: Rect,
    state: Rc<RefCell<TimelinePanelState>>,
    painted: Cell<u64>,
    dirty: bool,
    drag: Option<DragMode>,
    drag_dirty: bool,
    drag_source: Option<(BlueprintEditContext, NodeId)>,
    hits: RefCell<Vec<HitRect>>,
    menu_hits: RefCell<Vec<MenuHitRect>>,
    menu_rects: RefCell<Vec<Rect>>,
    context_menu: Option<ContextMenuState>,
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
            drag_source: None,
            hits: RefCell::new(Vec::new()),
            menu_hits: RefCell::new(Vec::new()),
            menu_rects: RefCell::new(Vec::new()),
            context_menu: None,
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
        Rect::from_min_max(
            Vec2::new(self.bounds.min.x, y0),
            Vec2::new(self.bounds.max.x, y1),
        )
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
        let top_pad = RULER_H
            + if has_color_bar {
                COLOR_BAR_H + 4.0
            } else {
                4.0
            };
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, (outer.min.y + top_pad).min(outer.max.y)),
            Vec2::new(
                (outer.max.x - 10.0).max(outer.min.x + 42.0),
                (outer.max.y - 10.0).max(outer.min.y + top_pad),
            ),
        )
    }

    fn color_bar_rect(&self) -> Rect {
        let outer = self.canvas_outer_rect();
        let y0 = (outer.min.y + RULER_H + 2.0).min(outer.max.y);
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, y0),
            Vec2::new(
                (outer.max.x - 10.0).max(outer.min.x + 42.0),
                (y0 + COLOR_BAR_H).min(outer.max.y),
            ),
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

    fn track_row_top_y(&self, track_index: usize) -> f32 {
        let s = self.state.borrow();
        let list = self.track_list_rect();
        let mut y = list.min.y + 4.0;
        for (i, track) in s.definition.tracks.iter().enumerate() {
            if i == track_index {
                return y;
            }
            y += TRACK_ROW_H;
            if s.is_track_expanded(track) {
                y += channel_count(&track.kind) as f32 * CHANNEL_ROW_H;
            }
        }
        y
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
            let y = self.track_row_top_y(index);
            let rect = Rect::from_min_max(
                Vec2::new(list.min.x + 38.0, y + 3.0),
                Vec2::new(
                    (list.max.x - 56.0).max(list.min.x + 76.0),
                    y + TRACK_ROW_H - 3.0,
                ),
            );
            self.rename_input.style_mut().min_size = rect.size();
            self.rename_input.layout(rect.min, rect.size());
        } else {
            self.rename_input.layout(self.bounds.min, Vec2::ZERO);
        }
    }

    fn open_context_menu_at(&mut self, anchor: Vec2, submenu: ContextSubmenu) {
        let (click_time, click_value) = {
            let s = self.state.borrow();
            let is_color = s
                .definition
                .tracks
                .get(s.selected_track)
                .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
            let plot = self.plot_rect(is_color);
            (
                Self::x_to_time(&s, plot, anchor.x).max(0.0),
                Self::y_to_val(&s, plot, anchor.y),
            )
        };
        self.context_menu = Some(ContextMenuState {
            anchor,
            click_time,
            click_value,
            submenu,
            hovered_main: None,
            hovered_item: None,
        });
        self.dirty = true;
    }

    fn selected_key_screen_anchor(&self) -> Vec2 {
        let s = self.state.borrow();
        let is_color = s
            .definition
            .tracks
            .get(s.selected_track)
            .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
        let plot = self.plot_rect(is_color);
        if let Some(k) = s.selected_float_key() {
            return Vec2::new(
                Self::time_to_x(&s, plot, k.time) + 12.0,
                Self::val_to_y(&s, plot, k.value),
            );
        }
        (plot.min + plot.max) * 0.5
    }

    fn finish_drag(&mut self, confirmed: bool) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        if self.drag_dirty {
            let mut state = self.state.borrow_mut();
            if confirmed && state.context.zip(state.node) == self.drag_source && !state.read_only {
                state.commit();
            } else {
                // 取消只恢复当前来源的权威值，已提交的修改仍由原路径交付。
                if let Ok(definition) = TimelineDefinition::parse(&state.last_synced_text) {
                    state.definition = definition;
                    state.clamp_selection();
                    state.bump();
                }
            }
        }
        self.drag_dirty = false;
        self.drag_source = None;
        self.dirty = true;
        true
    }

    fn execute_menu_action(&mut self, action: MenuAction, ctx: &mut EventContext<'_>) {
        let menu_snapshot = self.context_menu;
        match action {
            MenuAction::OpenSubmenu(sub) => {
                if let Some(m) = &mut self.context_menu {
                    m.submenu = sub;
                    m.hovered_item = None;
                }
                self.dirty = true;
                ctx.request_paint();
                return;
            }
            MenuAction::CopyKey => {
                self.state.borrow_mut().copy_selected_key();
            }
            MenuAction::PasteKey => {
                let t =
                    menu_snapshot.map_or_else(|| self.state.borrow().cursor_time, |m| m.click_time);
                self.state.borrow_mut().paste_key_at(t, false);
            }
            MenuAction::PasteKeyFlipped => {
                let t =
                    menu_snapshot.map_or_else(|| self.state.borrow().cursor_time, |m| m.click_time);
                self.state.borrow_mut().paste_key_at(t, true);
            }
            MenuAction::SetHandleType(ht) => {
                self.state.borrow_mut().set_selected_key_handle_type(ht);
            }
            MenuAction::SetInterpMode(mode) => {
                self.state.borrow_mut().set_selected_key_interp(mode);
            }
            MenuAction::SetEasingType(easing) => {
                self.state.borrow_mut().set_selected_key_easing(easing);
            }
            MenuAction::InsertKeyAtClick => {
                if let Some(m) = menu_snapshot {
                    self.state
                        .borrow_mut()
                        .insert_key(m.click_time, m.click_value);
                }
            }
            MenuAction::DuplicateKey => {
                self.state.borrow_mut().duplicate_selected_key();
            }
            MenuAction::DeleteKey => {
                self.state.borrow_mut().delete_selected_key();
            }
        }
        self.context_menu = None;
        self.dirty = true;
        ctx.request_paint();
    }

    fn execute_action(&mut self, action: ToolbarAction, ctx: &mut EventContext<'_>) {
        self.context_menu = None;
        match action {
            ToolbarAction::OpenInterpMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::Interpolation);
                ctx.request_paint();
                return;
            }
            ToolbarAction::OpenHandleMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::HandleType);
                ctx.request_paint();
                return;
            }
            ToolbarAction::OpenEasingMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::EasingType);
                ctx.request_paint();
                return;
            }
            _ => {}
        }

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
            ToolbarAction::DeleteKey => {
                s.delete_selected_key();
            }
            ToolbarAction::ToggleExpandTrack(index) => {
                s.toggle_track_expanded(index);
            }
            ToolbarAction::SelectTrackChannel(index, ch) => {
                s.select_track_channel(index, ch);
            }
            ToolbarAction::ToggleChannelVisible(index, ch) => {
                s.toggle_channel_visible(index, ch);
            }
            ToolbarAction::SelectTrack(index) => {
                let now = Instant::now();
                let is_double = self.last_track_click.is_some_and(|(last_idx, at)| {
                    last_idx == index && now.duration_since(at).as_millis() <= 400
                });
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
            ToolbarAction::OpenInterpMenu
            | ToolbarAction::OpenHandleMenu
            | ToolbarAction::OpenEasingMenu => {}
        }
        drop(s);
        self.dirty = true;
        ctx.request_paint();
    }

    fn render_context_menu(
        &self,
        r: &mut Renderer,
        s: &TimelinePanelState,
        menu: ContextMenuState,
    ) {
        let mut mhits = self.menu_hits.borrow_mut();
        let mut mrects = self.menu_rects.borrow_mut();
        mhits.clear();
        mrects.clear();

        let sel_key = s.selected_float_key();
        let has_key = s.selected_key.is_some();
        let has_float_key = sel_key.is_some();
        let has_clipboard = s.copied_key.is_some();

        // 计算主菜单高度：Header + 3 items + sep + 3 submenus + sep + 2 items + sep + 1 item
        let total_h = MENU_HEADER_H + 9.0 * MENU_ITEM_H + 3.0 * MENU_SEP_H + 8.0;
        let max_x = (self.bounds.max.x - MENU_W - 6.0).max(self.bounds.min.x + 4.0);
        let max_y = (self.bounds.max.y - total_h - 6.0).max(self.bounds.min.y + 4.0);
        let ox = menu.anchor.x.clamp(self.bounds.min.x + 4.0, max_x);
        let oy = menu.anchor.y.clamp(self.bounds.min.y + 4.0, max_y);
        let main_rect = Rect::from_min_max(Vec2::new(ox, oy), Vec2::new(ox + MENU_W, oy + total_h));
        mrects.push(main_rect);

        // 阴影与面板背景
        r.draw_rounded_rect(
            Rect::from_min_max(
                main_rect.min + Vec2::new(2.0, 3.0),
                main_rect.max + Vec2::new(2.0, 3.0),
            ),
            6.0,
            Some(Color32::from_rgba_unmultiplied(0, 0, 0, 120)),
            None,
        );
        r.draw_rounded_rect(
            main_rect,
            6.0,
            Some(Color32::from_rgb(32, 34, 39)),
            Some(stroke(Color32::from_rgb(66, 70, 82), 1.0)),
        );

        // 标题栏 F-Curve
        r.draw_text(
            Vec2::new(main_rect.min.x + 12.0, main_rect.min.y + 5.0),
            "F-Curve",
            Color32::from_rgb(142, 148, 162),
            11.0,
            None,
        );
        let mut y = main_rect.min.y + MENU_HEADER_H;
        draw_line(
            r,
            Vec2::new(main_rect.min.x + 6.0, y),
            Vec2::new(main_rect.max.x - 6.0, y),
            stroke(Color32::from_rgb(52, 56, 66), 1.0),
        );
        y += 3.0;

        let mut row_idx = 0usize;
        let mut submenu_trigger_y = y;

        let draw_row = |r: &mut Renderer,
                        mhits: &mut Vec<MenuHitRect>,
                        y: &mut f32,
                        row_idx: &mut usize,
                        label: &str,
                        shortcut: &str,
                        enabled: bool,
                        active_sub: bool,
                        action: MenuAction,
                        sub_trigger: Option<ContextSubmenu>| {
            let idx = *row_idx;
            *row_idx += 1;
            let row_rect = Rect::from_min_max(
                Vec2::new(main_rect.min.x + 4.0, *y),
                Vec2::new(main_rect.max.x - 4.0, *y + MENU_ITEM_H),
            );
            let hovered = menu.hovered_main == Some(idx) || active_sub;
            if hovered && enabled {
                r.draw_rounded_rect(row_rect, 4.0, Some(Color32::from_rgb(64, 96, 146)), None);
            }
            let fg = if !enabled {
                Color32::from_rgb(104, 110, 122)
            } else if hovered {
                Color32::from_rgb(248, 250, 255)
            } else {
                Color32::from_rgb(224, 228, 238)
            };
            r.draw_text(
                Vec2::new(row_rect.min.x + 10.0, row_rect.min.y + 5.0),
                label,
                fg,
                11.5,
                Some(row_rect.width() - 56.0),
            );
            if !shortcut.is_empty() {
                r.draw_text(
                    Vec2::new(row_rect.max.x - 42.0, row_rect.min.y + 5.5),
                    shortcut,
                    if hovered && enabled {
                        Color32::from_rgb(220, 232, 252)
                    } else {
                        Color32::from_rgb(138, 144, 158)
                    },
                    10.5,
                    Some(40.0),
                );
            }
            if enabled {
                mhits.push(MenuHitRect {
                    rect: row_rect,
                    action,
                    is_submenu_trigger: sub_trigger,
                    main_row_index: Some(idx),
                });
            }
            *y += MENU_ITEM_H;
        };

        let draw_sep = |r: &mut Renderer, y: &mut f32| {
            let sy = *y + MENU_SEP_H * 0.5;
            draw_line(
                r,
                Vec2::new(main_rect.min.x + 8.0, sy),
                Vec2::new(main_rect.max.x - 8.0, sy),
                stroke(Color32::from_rgb(52, 56, 66), 1.0),
            );
            *y += MENU_SEP_H;
        };

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "复制",
            "⌘C",
            has_float_key,
            false,
            MenuAction::CopyKey,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "粘贴",
            "⌘V",
            !s.read_only && has_clipboard,
            false,
            MenuAction::PasteKey,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "粘贴翻转",
            "⇧⌘V",
            !s.read_only && has_clipboard,
            false,
            MenuAction::PasteKeyFlipped,
            None,
        );
        draw_sep(r, &mut y);

        if menu.submenu == ContextSubmenu::HandleType {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "手柄类型 Handle Type",
            "V ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::HandleType,
            MenuAction::OpenSubmenu(ContextSubmenu::HandleType),
            Some(ContextSubmenu::HandleType),
        );
        if menu.submenu == ContextSubmenu::Interpolation {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "插值模式 Interpolation",
            "T ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::Interpolation,
            MenuAction::OpenSubmenu(ContextSubmenu::Interpolation),
            Some(ContextSubmenu::Interpolation),
        );
        if menu.submenu == ContextSubmenu::EasingType {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "缓动类型 Easing Type",
            "⌘E ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::EasingType,
            MenuAction::OpenSubmenu(ContextSubmenu::EasingType),
            Some(ContextSubmenu::EasingType),
        );
        draw_sep(r, &mut y);

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "插入关键帧",
            "I",
            !s.read_only,
            false,
            MenuAction::InsertKeyAtClick,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "复制关键帧 Duplicate",
            "⇧D",
            !s.read_only && has_key,
            false,
            MenuAction::DuplicateKey,
            None,
        );
        draw_sep(r, &mut y);

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "删除关键帧",
            "Del",
            !s.read_only && has_key,
            false,
            MenuAction::DeleteKey,
            None,
        );

        // 渲染展开的子菜单
        match menu.submenu {
            ContextSubmenu::None => {}
            ContextSubmenu::HandleType => {
                let sub_w = 168.0;
                let sub_h = TimelineHandleType::ALL.len() as f32 * MENU_ITEM_H + 8.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(r, sub_rect);
                let cur_ht = sel_key.map(|k| k.handle_right_type);
                for (i, ht) in TimelineHandleType::ALL.into_iter().enumerate() {
                    let ry = sub_rect.min.y + 4.0 + i as f32 * MENU_ITEM_H;
                    let item_r = Rect::from_min_max(
                        Vec2::new(sub_rect.min.x + 4.0, ry),
                        Vec2::new(sub_rect.max.x - 4.0, ry + MENU_ITEM_H),
                    );
                    draw_curve_menu_row(
                        r,
                        item_r,
                        menu.hovered_item == Some(MenuAction::SetHandleType(ht)),
                        cur_ht == Some(ht),
                    );
                    draw_handle_menu_icon(r, item_r, ht);
                    r.draw_text(
                        Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                        &format!("{} ({})", ht.label(), ht.english_label()),
                        Color32::from_rgb(230, 234, 244),
                        11.0,
                        Some(item_r.width() - 30.0),
                    );
                    mhits.push(MenuHitRect {
                        rect: item_r,
                        action: MenuAction::SetHandleType(ht),
                        is_submenu_trigger: None,
                        main_row_index: None,
                    });
                }
            }
            ContextSubmenu::Interpolation => {
                // Blender 三栏插值菜单：Interpolation | Easing (by strength) | Dynamic Effects
                let col_w = 140.0;
                let sub_w = col_w * 3.0 + 16.0;
                let max_rows = TimelineInterpMode::EASING_GROUP.len();
                let sub_h = MENU_HEADER_H + max_rows as f32 * MENU_ITEM_H + 10.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(r, sub_rect);
                let cur_mode = sel_key.map(|k| k.interp);

                let columns: [(&str, &[TimelineInterpMode]); 3] = [
                    ("插值", &TimelineInterpMode::INTERPOLATION_GROUP),
                    ("缓动 (按强度)", &TimelineInterpMode::EASING_GROUP),
                    ("动态效果", &TimelineInterpMode::DYNAMIC_GROUP),
                ];
                for (ci, (header, items)) in columns.into_iter().enumerate() {
                    let cx = sub_rect.min.x + 6.0 + ci as f32 * (col_w + 2.0);
                    r.draw_text(
                        Vec2::new(cx + 8.0, sub_rect.min.y + 5.0),
                        header,
                        Color32::from_rgb(144, 152, 168),
                        10.5,
                        Some(col_w - 8.0),
                    );
                    draw_line(
                        r,
                        Vec2::new(cx + 4.0, sub_rect.min.y + MENU_HEADER_H),
                        Vec2::new(cx + col_w - 4.0, sub_rect.min.y + MENU_HEADER_H),
                        stroke(Color32::from_rgb(52, 56, 66), 1.0),
                    );
                    for (ri, &mode) in items.iter().enumerate() {
                        let ry = sub_rect.min.y + MENU_HEADER_H + 4.0 + ri as f32 * MENU_ITEM_H;
                        let item_r = Rect::from_min_max(
                            Vec2::new(cx, ry),
                            Vec2::new(cx + col_w - 2.0, ry + MENU_ITEM_H),
                        );
                        draw_curve_menu_row(
                            r,
                            item_r,
                            menu.hovered_item == Some(MenuAction::SetInterpMode(mode)),
                            cur_mode == Some(mode),
                        );
                        draw_curve_menu_icon(r, item_r, mode, TimelineEasingType::EaseIn);
                        r.draw_text(
                            Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                            &format!("{} {}", mode.label(), mode.english_label()),
                            Color32::from_rgb(230, 234, 244),
                            11.0,
                            Some(item_r.width() - 30.0),
                        );
                        mhits.push(MenuHitRect {
                            rect: item_r,
                            action: MenuAction::SetInterpMode(mode),
                            is_submenu_trigger: None,
                            main_row_index: None,
                        });
                    }
                }
            }
            ContextSubmenu::EasingType => {
                let sub_w = 186.0;
                let sub_h = TimelineEasingType::ALL.len() as f32 * MENU_ITEM_H + 8.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(r, sub_rect);
                let cur_easing = sel_key.map(|k| k.easing);
                for (i, easing) in TimelineEasingType::ALL.into_iter().enumerate() {
                    let ry = sub_rect.min.y + 4.0 + i as f32 * MENU_ITEM_H;
                    let item_r = Rect::from_min_max(
                        Vec2::new(sub_rect.min.x + 4.0, ry),
                        Vec2::new(sub_rect.max.x - 4.0, ry + MENU_ITEM_H),
                    );
                    draw_curve_menu_row(
                        r,
                        item_r,
                        menu.hovered_item == Some(MenuAction::SetEasingType(easing)),
                        cur_easing == Some(easing),
                    );
                    draw_curve_menu_icon(r, item_r, TimelineInterpMode::Quad, easing);
                    r.draw_text(
                        Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                        &format!("{} ({})", easing.label(), easing.english_label()),
                        Color32::from_rgb(230, 234, 244),
                        11.0,
                        Some(item_r.width() - 30.0),
                    );
                    mhits.push(MenuHitRect {
                        rect: item_r,
                        action: MenuAction::SetEasingType(easing),
                        is_submenu_trigger: None,
                        main_row_index: None,
                    });
                }
            }
        }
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
        draw_line(
            r,
            Vec2::new(tb.min.x, tb.max.y),
            Vec2::new(tb.max.x, tb.max.y),
            stroke(Color32::from_rgb(48, 53, 64), 1.0),
        );

        let mut x = tb.min.x + 10.0;
        let cy = tb.min.y + 7.0;
        let btn_h = 20.0;
        r.draw_icon(
            &cell_icons::builtin::editor::DELAY,
            Rect::from_min_max(
                Vec2::new(x, tb.min.y + 9.0),
                Vec2::new(x + 15.0, tb.min.y + 24.0),
            ),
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

        if !s.read_only {
            for (label, accent, action) in [
                (
                    "+ 浮点",
                    Color32::from_rgb(76, 186, 114),
                    ToolbarAction::AddFloat,
                ),
                (
                    "+ 向量",
                    Color32::from_rgb(228, 160, 62),
                    ToolbarAction::AddVector,
                ),
                (
                    "+ 颜色",
                    Color32::from_rgb(206, 108, 198),
                    ToolbarAction::AddColor,
                ),
                (
                    "+ 事件",
                    Color32::from_rgb(224, 88, 88),
                    ToolbarAction::AddEvent,
                ),
            ] {
                let w = 50.0;
                let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
                draw_chip_button(r, rect, label, false, Some(accent));
                hits.push(HitRect { rect, action });
                x += w + 4.0;
            }
            x += 6.0;
        }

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
        draw_chip_button(
            r,
            len_rect,
            &format!("{:.2}s", s.definition.length),
            false,
            None,
        );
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

        for (label, active, action, w) in [
            (
                "末帧",
                s.definition.use_last_keyframe,
                ToolbarAction::ToggleUseLastKey,
                38.0,
            ),
            (
                "自动",
                s.definition.auto_play,
                ToolbarAction::ToggleAutoPlay,
                38.0,
            ),
            (
                "循环",
                s.definition.looping,
                ToolbarAction::ToggleLooping,
                38.0,
            ),
            (
                "忽略膨胀",
                s.definition.ignore_time_dilation,
                ToolbarAction::ToggleIgnoreDilation,
                58.0,
            ),
        ] {
            if x + w + 120.0 > tb.max.x {
                break;
            }
            let rect = Rect::from_min_max(Vec2::new(x, cy), Vec2::new(x + w, cy + btn_h));
            draw_chip_button(r, rect, label, active, None);
            hits.push(HitRect { rect, action });
            x += w + 4.0;
        }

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

        // 2. 次级关键帧属性条（分量选择已移至左侧树形节点，此处仅显示当前选中关键帧属性与快捷菜单入口）
        let sb = self.subbar_rect();
        r.draw_rect(sb, Some(Color32::from_rgb(27, 30, 36)), None);
        draw_line(
            r,
            Vec2::new(sb.min.x, sb.max.y),
            Vec2::new(sb.max.x, sb.max.y),
            stroke(Color32::from_rgb(44, 49, 58), 1.0),
        );
        let mut sx = sb.min.x + 10.0;
        let scy = sb.min.y + 4.0;
        if let Some(track) = s.definition.tracks.get(s.selected_track) {
            if let Some(sel) = s
                .selected_key
                .filter(|sel| sel.track_index == s.selected_track)
            {
                // 显示当前通道标签
                if let Some((ch_name, ch_col)) = channel_meta(&track.kind, sel.channel) {
                    let tag_r =
                        Rect::from_min_max(Vec2::new(sx, scy), Vec2::new(sx + 22.0, scy + 20.0));
                    r.draw_rounded_rect(tag_r, 3.0, Some(ch_col), None);
                    r.draw_text(
                        Vec2::new(tag_r.min.x + 6.0, tag_r.min.y + 3.0),
                        ch_name,
                        Color32::from_rgb(18, 20, 24),
                        11.0,
                        None,
                    );
                    sx += 28.0;
                }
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
                                    Vec2::new(sx + 82.0, scy + 20.0),
                                );
                                draw_chip_button(
                                    r,
                                    interp_rect,
                                    &format!("插值:{}", k.interp.label()),
                                    true,
                                    None,
                                );
                                hits.push(HitRect {
                                    rect: interp_rect,
                                    action: ToolbarAction::OpenInterpMenu,
                                });
                                sx += 86.0;

                                if k.interp.is_bezier() {
                                    let ht_rect = Rect::from_min_max(
                                        Vec2::new(sx + 4.0, scy),
                                        Vec2::new(sx + 88.0, scy + 20.0),
                                    );
                                    draw_chip_button(
                                        r,
                                        ht_rect,
                                        &format!("手柄:{}", k.handle_right_type.label()),
                                        false,
                                        Some(handle_type_color(k.handle_right_type)),
                                    );
                                    hits.push(HitRect {
                                        rect: ht_rect,
                                        action: ToolbarAction::OpenHandleMenu,
                                    });
                                    sx += 92.0;
                                } else if k.interp.supports_easing() {
                                    let ease_rect = Rect::from_min_max(
                                        Vec2::new(sx + 4.0, scy),
                                        Vec2::new(sx + 88.0, scy + 20.0),
                                    );
                                    draw_chip_button(
                                        r,
                                        ease_rect,
                                        &format!("缓动:{}", k.easing.label()),
                                        false,
                                        Some(Color32::from_rgb(106, 178, 228)),
                                    );
                                    hits.push(HitRect {
                                        rect: ease_rect,
                                        action: ToolbarAction::OpenEasingMenu,
                                    });
                                    sx += 92.0;
                                }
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
                    "游标 {:.2}s · {}   (右键打开曲线菜单 · 拖动控制柄调曲线 · 双指滑动平移 · 捏合缩放)",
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

        // 3. 左侧树形轨道与分量列表（Blender Channel Tree 风格）
        let list = self.track_list_rect();
        r.draw_rect(list, Some(Color32::from_rgb(26, 29, 35)), None);
        draw_line(
            r,
            Vec2::new(list.max.x, list.min.y),
            Vec2::new(list.max.x, list.max.y),
            stroke(Color32::from_rgb(48, 53, 64), 1.0),
        );
        r.push_clip(list);
        let mut y = list.min.y + 4.0;
        for (i, track) in s.definition.tracks.iter().enumerate() {
            if y > list.max.y {
                break;
            }
            let multi_ch = channel_count(&track.kind) > 1;
            let expanded = s.is_track_expanded(track);
            let row = Rect::from_min_max(
                Vec2::new(list.min.x + 4.0, y),
                Vec2::new(list.max.x - 4.0, y + TRACK_ROW_H - 2.0),
            );
            let selected = i == s.selected_track;
            r.draw_rounded_rect(
                row,
                4.0,
                Some(if selected {
                    Color32::from_rgb(41, 56, 78)
                } else {
                    Color32::from_rgb(33, 37, 45)
                }),
                selected.then_some(stroke(Color32::from_rgb(72, 118, 188), 1.0)),
            );

            // 展开/折叠三角（仅向量/颜色轨道）
            let mut tx = row.min.x + 4.0;
            if multi_ch {
                let tri_r = Rect::from_min_max(
                    Vec2::new(tx, row.min.y + 3.0),
                    Vec2::new(tx + 14.0, row.max.y - 3.0),
                );
                r.draw_text(
                    Vec2::new(tri_r.min.x + 2.0, tri_r.min.y + 3.0),
                    if expanded { "▾" } else { "▸" },
                    Color32::from_rgb(174, 182, 198),
                    11.0,
                    None,
                );
                hits.push(HitRect {
                    rect: tri_r,
                    action: ToolbarAction::ToggleExpandTrack(i),
                });
                tx += 14.0;
            } else {
                tx += 2.0;
            }

            let (badge, badge_col) = track_badge(&track.kind);
            let badge_rect = Rect::from_min_max(
                Vec2::new(tx, row.min.y + 5.0),
                Vec2::new(tx + 16.0, row.max.y - 5.0),
            );
            r.draw_rounded_rect(badge_rect, 3.0, Some(badge_col), None);
            r.draw_text(
                Vec2::new(badge_rect.min.x + 4.5, badge_rect.min.y + 1.5),
                badge,
                Color32::from_rgb(18, 20, 24),
                10.5,
                None,
            );
            let name_x = badge_rect.max.x + 6.0;
            if self.renaming_track == Some(i) {
                r.render_widget(&self.rename_input);
            } else {
                r.draw_text(
                    Vec2::new(name_x, row.min.y + 6.5),
                    &track.name,
                    Color32::from_rgb(226, 232, 242),
                    11.5,
                    Some((row.max.x - name_x - if s.read_only { 6.0 } else { 54.0 }).max(20.0)),
                );
            }

            if !s.read_only {
                let del_r = Rect::from_min_max(
                    Vec2::new(row.max.x - 18.0, row.min.y + 4.0),
                    Vec2::new(row.max.x - 3.0, row.max.y - 4.0),
                );
                let dn_r = Rect::from_min_max(
                    Vec2::new(del_r.min.x - 16.0, row.min.y + 4.0),
                    Vec2::new(del_r.min.x - 1.0, row.max.y - 4.0),
                );
                let up_r = Rect::from_min_max(
                    Vec2::new(dn_r.min.x - 16.0, row.min.y + 4.0),
                    Vec2::new(dn_r.min.x - 1.0, row.max.y - 4.0),
                );
                r.draw_text(
                    up_r.min + Vec2::new(2.5, 2.0),
                    "↑",
                    Color32::from_rgb(154, 162, 178),
                    10.5,
                    None,
                );
                r.draw_text(
                    dn_r.min + Vec2::new(2.5, 2.0),
                    "↓",
                    Color32::from_rgb(154, 162, 178),
                    10.5,
                    None,
                );
                r.draw_text(
                    del_r.min + Vec2::new(2.5, 1.5),
                    "×",
                    Color32::from_rgb(218, 108, 108),
                    11.5,
                    None,
                );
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
                Vec2::new(badge_rect.min.x, row.min.y),
                Vec2::new(
                    if s.read_only {
                        row.max.x
                    } else {
                        row.max.x - 52.0
                    },
                    row.max.y,
                ),
            );
            hits.push(HitRect {
                rect: select_r,
                action: ToolbarAction::SelectTrack(i),
            });
            y += TRACK_ROW_H;

            // 展开的子分量节点（向量 X/Y/Z 或 颜色 R/G/B/A）
            if expanded {
                let ch_count = channel_count(&track.kind);
                for ch in 0..ch_count {
                    if y > list.max.y {
                        break;
                    }
                    let Some((ch_label, ch_color)) = channel_meta(&track.kind, ch) else {
                        continue;
                    };
                    let ch_row = Rect::from_min_max(
                        Vec2::new(list.min.x + 18.0, y),
                        Vec2::new(list.max.x - 4.0, y + CHANNEL_ROW_H - 2.0),
                    );
                    let ch_selected = i == s.selected_track && ch == s.selected_channel;
                    let visible = s.is_channel_visible(track, ch);
                    r.draw_rounded_rect(
                        ch_row,
                        3.0,
                        Some(if ch_selected {
                            Color32::from_rgb(48, 72, 104)
                        } else {
                            Color32::from_rgb(30, 33, 40)
                        }),
                        ch_selected.then_some(stroke(ch_color, 1.0)),
                    );
                    // Blender 风格左侧分量色条
                    r.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(ch_row.min.x + 1.0, ch_row.min.y + 2.0),
                            Vec2::new(ch_row.min.x + 5.0, ch_row.max.y - 2.0),
                        ),
                        Some(if visible {
                            ch_color
                        } else {
                            Color32::from_rgb(80, 86, 98)
                        }),
                        None,
                    );
                    let full_ch_label = format!("{} 分量", ch_label);
                    r.draw_text(
                        Vec2::new(ch_row.min.x + 11.0, ch_row.min.y + 4.5),
                        &full_ch_label,
                        if !visible {
                            Color32::from_rgb(106, 112, 126)
                        } else if ch_selected {
                            Color32::from_rgb(244, 248, 255)
                        } else {
                            Color32::from_rgb(198, 206, 220)
                        },
                        11.0,
                        Some(ch_row.width() - 36.0),
                    );
                    // 可见性切换按钮
                    let eye_r = Rect::from_min_max(
                        Vec2::new(ch_row.max.x - 22.0, ch_row.min.y + 2.0),
                        Vec2::new(ch_row.max.x - 4.0, ch_row.max.y - 2.0),
                    );
                    r.draw_text(
                        Vec2::new(eye_r.min.x + 4.0, eye_r.min.y + 2.5),
                        if visible { "●" } else { "○" },
                        if visible {
                            ch_color
                        } else {
                            Color32::from_rgb(100, 106, 118)
                        },
                        10.5,
                        None,
                    );
                    hits.push(HitRect {
                        rect: eye_r,
                        action: ToolbarAction::ToggleChannelVisible(i, ch),
                    });
                    hits.push(HitRect {
                        rect: Rect::from_min_max(ch_row.min, Vec2::new(eye_r.min.x, ch_row.max.y)),
                        action: ToolbarAction::SelectTrackChannel(i, ch),
                    });
                    y += CHANNEL_ROW_H;
                }
            }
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
            r.draw_rect(ruler, Some(Color32::from_rgb(30, 33, 40)), None);
            draw_line(
                r,
                Vec2::new(ruler.min.x, ruler.max.y),
                Vec2::new(ruler.max.x, ruler.max.y),
                stroke(Color32::from_rgb(52, 57, 68), 1.0),
            );
            r.draw_rect(plot, Some(Color32::from_rgb(36, 38, 44)), None);

            // 超出有效时长的阴影区域
            let eff_x = Self::time_to_x(&s, plot, s.definition.effective_length());
            let zero_x = Self::time_to_x(&s, plot, 0.0);
            if zero_x > plot.min.x {
                r.draw_rect(
                    Rect::from_min_max(plot.min, Vec2::new(zero_x.min(plot.max.x), plot.max.y)),
                    Some(Color32::from_rgba_unmultiplied(16, 18, 22, 115)),
                    None,
                );
            }
            if eff_x < plot.max.x {
                r.draw_rect(
                    Rect::from_min_max(Vec2::new(eff_x.max(plot.min.x), plot.min.y), plot.max),
                    Some(Color32::from_rgba_unmultiplied(16, 18, 22, 115)),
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
                    draw_line(
                        r,
                        Vec2::new(gx, plot.min.y),
                        Vec2::new(gx, plot.max.y),
                        stroke(
                            if is_zero {
                                Color32::from_rgb(105, 114, 130)
                            } else {
                                Color32::from_rgb(50, 54, 64)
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

            if eff_x >= plot.min.x && eff_x <= plot.max.x {
                draw_line(
                    r,
                    Vec2::new(eff_x, plot.min.y),
                    Vec2::new(eff_x, plot.max.y),
                    stroke(Color32::from_rgb(208, 122, 68), 1.5),
                );
            }

            // 值轴网格与刻度
            if !is_event {
                let val_step = nice_step((s.val_max - s.val_min) / 5.0);
                let first_v = (s.val_min / val_step).floor() * val_step;
                let mut v = first_v;
                let mut vguard = 0;
                while v <= s.val_max + val_step && vguard < 60 {
                    let gy = Self::val_to_y(&s, plot, v);
                    if gy >= plot.min.y - 1.0 && gy <= plot.max.y + 1.0 {
                        let is_zero = v.abs() < 1e-6;
                        draw_line(
                            r,
                            Vec2::new(plot.min.x, gy),
                            Vec2::new(plot.max.x, gy),
                            stroke(
                                if is_zero {
                                    Color32::from_rgb(126, 134, 150)
                                } else {
                                    Color32::from_rgb(50, 54, 64)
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
                            Rect::from_min_max(
                                Vec2::new(x0, cbar.min.y),
                                Vec2::new(x1 + 0.5, cbar.max.y),
                            ),
                            Some(col),
                            None,
                        );
                    }
                }
                r.draw_rect(cbar, None, Some(stroke(Color32::from_rgb(70, 76, 88), 1.0)));
            }

            // 绘制当前轨道曲线、贝塞尔控制柄与关键帧
            r.push_clip(plot);
            if let Some(track) = track {
                match &track.kind {
                    TimelineTrackKind::Float { keys } => {
                        draw_curve(r, &s, plot, keys, Color32::from_rgb(142, 228, 78), 2.2);
                        draw_bezier_handles(r, &s, plot, keys, s.selected_track, 0, s.selected_key);
                        draw_float_keys(
                            r,
                            &s,
                            plot,
                            keys,
                            s.selected_track,
                            0,
                            s.selected_key,
                            true,
                        );
                    }
                    TimelineTrackKind::Vector { x, y, z } => {
                        let curves = [
                            (0, x, Color32::from_rgb(232, 92, 92)),
                            (1, y, Color32::from_rgb(122, 224, 96)),
                            (2, z, Color32::from_rgb(86, 156, 236)),
                        ];
                        // 先画非激活可见曲线，再画激活曲线保证前景清晰
                        for (ch, keys, col) in curves {
                            if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                                let dim =
                                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 125);
                                draw_curve(r, &s, plot, keys, dim, 1.2);
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    false,
                                );
                            }
                        }
                        for (ch, keys, col) in curves {
                            if ch == s.selected_channel && s.is_channel_visible(track, ch) {
                                draw_curve(r, &s, plot, keys, col, 2.3);
                                draw_bezier_handles(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                );
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    true,
                                );
                            }
                        }
                    }
                    TimelineTrackKind::Color { r: cr, g, b, a } => {
                        let curves = [
                            (0, cr, Color32::from_rgb(232, 92, 92)),
                            (1, g, Color32::from_rgb(122, 224, 96)),
                            (2, b, Color32::from_rgb(86, 156, 236)),
                            (3, a, Color32::from_rgb(196, 202, 214)),
                        ];
                        for (ch, keys, col) in curves {
                            if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                                let dim =
                                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 125);
                                draw_curve(r, &s, plot, keys, dim, 1.2);
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    false,
                                );
                            }
                        }
                        for (ch, keys, col) in curves {
                            if ch == s.selected_channel && s.is_channel_visible(track, ch) {
                                draw_curve(r, &s, plot, keys, col, 2.3);
                                draw_bezier_handles(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                );
                                draw_float_keys(
                                    r,
                                    &s,
                                    plot,
                                    keys,
                                    s.selected_track,
                                    ch,
                                    s.selected_key,
                                    true,
                                );
                            }
                        }
                    }
                    TimelineTrackKind::Event { keys } => {
                        let mid_y = (plot.min.y + plot.max.y) * 0.5;
                        draw_line(
                            r,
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
                            draw_line(
                                r,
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

            // 播放预览游标线（Blender 风格蓝色标头游标）
            let cx = Self::time_to_x(&s, plot, s.cursor_time);
            if cx >= plot.min.x && cx <= plot.max.x {
                draw_line(
                    r,
                    Vec2::new(cx, ruler.min.y),
                    Vec2::new(cx, plot.max.y),
                    stroke(Color32::from_rgb(86, 146, 232), 1.6),
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        Vec2::new(cx - 16.0, ruler.min.y + 1.0),
                        Vec2::new(cx + 16.0, ruler.max.y - 2.0),
                    ),
                    3.0,
                    Some(Color32::from_rgb(72, 126, 212)),
                    None,
                );
                r.draw_text(
                    Vec2::new(cx - 12.0, ruler.min.y + 4.0),
                    &format!("{:.1}", s.cursor_time),
                    Color32::from_rgb(245, 248, 255),
                    10.0,
                    Some(26.0),
                );
            }
            r.pop_clip();
        }

        // 5. 顶层悬浮右键菜单（F-Curve Context Menu）
        if let Some(menu) = self.context_menu {
            self.render_context_menu(r, &s, menu);
        } else {
            self.menu_hits.borrow_mut().clear();
            self.menu_rects.borrow_mut().clear();
        }

        r.pop_clip();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        // 重命名输入框事件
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

        // 复制 / 粘贴命令（⌘C / ⌘V）
        if let UiEventKind::Command(cmd) = &event.kind {
            match cmd.command {
                UiCommand::Copy => {
                    if self.state.borrow_mut().copy_selected_key() {
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }
                UiCommand::Paste => {
                    let t = self.state.borrow().cursor_time;
                    if self.state.borrow_mut().paste_key_at(t, false) {
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }
                _ => {}
            }
        }

        // 键盘功能键：Escape / Delete / Backspace
        if let UiEventKind::Key(k) = &event.kind {
            if k.key == UiKey::Escape {
                if self.finish_drag(false) {
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }

                if self.context_menu.take().is_some() {
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                if self.renaming_track.is_some() {
                    self.finish_rename(false);
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return;
                }
            }
            if matches!(k.key, UiKey::Delete | UiKey::Backspace) {
                self.context_menu = None;
                if self.state.borrow_mut().delete_selected_key() {
                    self.dirty = true;
                    ctx.request_paint();
                }
                ctx.stop_propagation();
                return;
            }
        }

        // Blender 风格单键快捷键（非重命名状态）：V=手柄类型、T=插值模式、E=缓动类型、I=插入关键帧、D=复制关键帧、X=删除关键帧
        if let UiEventKind::Text(t) = &event.kind {
            if self.renaming_track.is_none() && t.text.len() == 1 {
                match t.text.as_bytes()[0].to_ascii_lowercase() {
                    b'v' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::HandleType);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b't' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::Interpolation);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'e' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::EasingType);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'i' => {
                        let (ct, val) = {
                            let s = self.state.borrow();
                            let v = s
                                .definition
                                .tracks
                                .get(s.selected_track)
                                .and_then(|tr| float_keys(&tr.kind, s.selected_channel))
                                .map_or(0.0, |ks| sample_float_keys(ks, s.cursor_time));
                            (s.cursor_time, v)
                        };
                        if self.state.borrow_mut().insert_key(ct, val) {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'd' => {
                        if self.state.borrow_mut().duplicate_selected_key() {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'x' => {
                        if self.state.borrow_mut().delete_selected_key() {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }

        // 触控板捏合（Pinch）缩放时间轴
        if let UiEventKind::Zoom { position, factor } = &event.kind {
            let outer = self.canvas_outer_rect();
            if contains(outer, *position) && factor.is_finite() && *factor > 0.0 {
                self.context_menu = None;
                let mut s = self.state.borrow_mut();
                let is_color = s
                    .definition
                    .tracks
                    .get(s.selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                let anchor = Self::x_to_time(&s, plot, position.x);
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

        // 双指滑动平移画布
        if let Some(wheel) = editor_input::wheel(event) {
            let outer = self.canvas_outer_rect();
            if contains(outer, wheel.position) {
                self.context_menu = None;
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

        // 当右键菜单打开时，优先处理菜单悬停与点击
        if self.context_menu.is_some() {
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let hit = self
                        .menu_hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|hit| contains(hit.rect, pointer.position))
                        .map(|hit| (hit.main_row_index, hit.is_submenu_trigger, hit.action));
                    if let Some(menu) = &mut self.context_menu {
                        let previous = (menu.hovered_main, menu.hovered_item, menu.submenu);
                        menu.hovered_item =
                            hit.and_then(|(row, _, action)| row.is_none().then_some(action));
                        if let Some((Some(row), submenu, _)) = hit {
                            menu.hovered_main = Some(row);
                            menu.submenu = submenu.unwrap_or(ContextSubmenu::None);
                        } else if menu.submenu == ContextSubmenu::None {
                            menu.hovered_main = None;
                        }
                        if previous != (menu.hovered_main, menu.hovered_item, menu.submenu) {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    ctx.stop_propagation();
                    return;
                }
                editor_input::PointerPhase::Leave => {
                    if let Some(menu) = &mut self.context_menu {
                        menu.hovered_item = None;
                        menu.hovered_main = None;
                    }
                    self.dirty = true;
                    ctx.request_paint();
                    return;
                }
                editor_input::PointerPhase::Begin => {
                    let hit_menu = self
                        .menu_hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|h| contains(h.rect, pointer.position))
                        .map(|h| h.action);
                    if let Some(action) = hit_menu
                        && pointer.button == eui::PointerButton::Primary
                    {
                        self.execute_menu_action(action, ctx);
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                    let inside_panel = self
                        .menu_rects
                        .borrow()
                        .iter()
                        .any(|r| contains(*r, pointer.position));
                    if inside_panel {
                        ctx.stop_propagation();
                        return;
                    }
                    // 点击菜单外部关闭菜单（如果是右键，则允许在下方重新打开新位置菜单）
                    self.context_menu = None;
                    self.dirty = true;
                    ctx.request_paint();
                    if pointer.button == eui::PointerButton::Primary {
                        ctx.stop_propagation();
                        return;
                    }
                }
                _ => {}
            }
        }

        match pointer.phase {
            editor_input::PointerPhase::Begin => {
                if self.renaming_track.is_some() {
                    self.finish_rename(true);
                    ctx.request_layout();
                }

                // 工具栏 / 左侧树列表命中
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
                            let state = self.state.borrow();
                            let start_length = state.definition.length;
                            let source = state.context.zip(state.node);
                            drop(state);
                            self.drag = Some(DragMode::ScrubLength {
                                start_x: pointer.position.x,
                                start_length,
                            });
                            self.drag_dirty = false;
                            self.drag_source = source;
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

                let ruler = self.ruler_rect();
                let is_color = self
                    .state
                    .borrow()
                    .definition
                    .tracks
                    .get(self.state.borrow().selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);

                // 右键打开 Blender F-Curve 上下文菜单（若命中关键帧则先选中它）
                if pointer.button == eui::PointerButton::Secondary {
                    if contains(plot, pointer.position) {
                        let hit_key = {
                            let s = self.state.borrow();
                            hit_test_key(&s, plot, pointer.position)
                        };
                        if let Some(sel) = hit_key {
                            let mut s = self.state.borrow_mut();
                            s.selected_track = sel.track_index;
                            s.selected_channel = sel.channel;
                            s.selected_key = Some(sel);
                            s.bump();
                        }
                        self.open_context_menu_at(pointer.position, ContextSubmenu::None);
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }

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
                    // 1. 优先命中当前选中贝塞尔关键帧的左右控制柄
                    let hit_handle = {
                        let s = self.state.borrow();
                        hit_test_handle(&s, plot, pointer.position)
                    };
                    if let Some((sel, is_right)) = hit_handle {
                        let s = self.state.borrow();
                        if !s.read_only {
                            let source = s.context.zip(s.node);
                            drop(s);
                            self.drag = Some(DragMode::Handle {
                                track_index: sel.track_index,
                                channel: sel.channel,
                                key_index: sel.key_index,
                                is_right,
                            });
                            self.drag_dirty = false;
                            self.drag_source = source;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }

                    // 2. 命中关键帧（支持当前曲线及其他可见分量曲线）
                    let hit_key = {
                        let s = self.state.borrow();
                        hit_test_key(&s, plot, pointer.position)
                    };
                    if let Some(sel) = hit_key {
                        let mut s = self.state.borrow_mut();
                        s.selected_track = sel.track_index;
                        s.selected_channel = sel.channel;
                        s.selected_key = Some(sel);
                        s.bump();
                        if !s.read_only {
                            self.drag = Some(DragMode::Key {
                                track_index: sel.track_index,
                                channel: sel.channel,
                                key_index: sel.key_index,
                            });
                            self.drag_dirty = false;
                            self.drag_source = s.context.zip(s.node);
                            ctx.capture_pointer();
                        }
                        self.dirty = true;
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }

                    // 3. 双击或 Shift+单击插入关键帧
                    let now = Instant::now();
                    let is_double = self.last_canvas_click.is_some_and(|(at, pos)| {
                        now.duration_since(at).as_millis() <= 400
                            && pos.distance(pointer.position) <= 8.0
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

                    // 4. 空白处单击取消关键帧选中并定位游标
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
                if self.drag_source.is_some() && {
                    let state = self.state.borrow();
                    state.read_only || state.context.zip(state.node) != self.drag_source
                } {
                    self.finish_drag(false);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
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
                    DragMode::Handle {
                        track_index,
                        channel,
                        key_index,
                        is_right,
                    } => {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.update_handle_position(track_index, channel, key_index, is_right, t, v)
                        {
                            self.drag_dirty = true;
                        }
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
                if self.finish_drag(pointer.phase == editor_input::PointerPhase::End) {
                    ctx.release_pointer();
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

// 密集关键帧可能没有合法的毫秒网格点，此时保留原时间，仍可编辑值。
fn bounded_key_time(time: f64, minimum: f64, maximum: f64, original: f64) -> f64 {
    let low = (minimum * 1000.0).ceil();
    let high = (maximum * 1000.0).floor();
    if low > high || !time.is_finite() {
        original
    } else {
        (time * 1000.0).round().clamp(low, high) / 1000.0
    }
}

fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

fn place_submenu_rect(bounds: Rect, main: Rect, trigger_y: f32, w: f32, h: f32) -> Rect {
    let right_x = main.max.x + 2.0;
    let x = if right_x + w <= bounds.max.x - 4.0 {
        right_x
    } else {
        (main.min.x - w - 2.0).max(bounds.min.x + 4.0)
    };
    let max_y = (bounds.max.y - h - 4.0).max(bounds.min.y + 4.0);
    let y = trigger_y.clamp(bounds.min.y + 4.0, max_y);
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + h))
}

fn draw_menu_panel_bg(r: &mut Renderer, rect: Rect) {
    r.draw_rounded_rect(
        Rect::from_min_max(
            rect.min + Vec2::new(2.0, 3.0),
            rect.max + Vec2::new(2.0, 3.0),
        ),
        6.0,
        Some(Color32::from_rgba_unmultiplied(0, 0, 0, 120)),
        None,
    );
    r.draw_rounded_rect(
        rect,
        6.0,
        Some(Color32::from_rgb(32, 34, 39)),
        Some(stroke(Color32::from_rgb(66, 70, 82), 1.0)),
    );
}

/// 悬停和当前关键帧设置分别显示，便于对照即将选择的类型。
fn draw_curve_menu_row(r: &mut Renderer, row: Rect, hovered: bool, selected: bool) {
    if hovered || selected {
        let color = if hovered {
            Color32::from_rgb(60, 105, 161)
        } else {
            Color32::from_rgb(48, 70, 103)
        };
        r.draw_rounded_rect(row, 4.0, Some(color), None);
    }
}

/// 图标直接展示 Cell 实际使用的插值或缓动曲线。
fn draw_curve_menu_icon(
    r: &mut Renderer,
    row: Rect,
    interp: TimelineInterpMode,
    easing: TimelineEasingType,
) {
    let mut first = TimelineFloatKey::with_interp(0.0, 0.0, interp);
    first.easing = easing;
    let keys = [first, TimelineFloatKey::linear(1.0, 1.0)];
    let base = row.min + Vec2::new(7.0, 17.0);
    let mut previous = base;
    for step in 1..=16 {
        let t = f64::from(step) / 16.0;
        let y = sample_float_keys(&keys, t).clamp(-0.25, 1.25) as f32;
        let point = base + Vec2::new(14.0 * t as f32, -10.0 * y);
        draw_line(
            r,
            previous,
            point,
            stroke(Color32::from_rgb(154, 203, 248), 1.15),
        );
        previous = point;
    }
}

/// 标出关键帧及两侧控制点，区分对齐、折线和自动手柄。
fn draw_handle_menu_icon(r: &mut Renderer, row: Rect, kind: TimelineHandleType) {
    let center = row.min + Vec2::new(14.0, 12.0);
    let (left, right) = match kind {
        TimelineHandleType::Free => (Vec2::new(-7., 4.), Vec2::new(7., 2.)),
        TimelineHandleType::Aligned => (Vec2::new(-7., 5.), Vec2::new(7., -5.)),
        TimelineHandleType::Vector => (Vec2::new(-7., 5.), Vec2::new(7., 5.)),
        TimelineHandleType::Auto => (Vec2::new(-6., 3.), Vec2::new(6., -3.)),
        TimelineHandleType::AutoClamped => (Vec2::new(-7., 0.), Vec2::new(7., 0.)),
    };
    let color = handle_type_color(kind);
    draw_line(r, center + left, center, stroke(color, 1.0));
    draw_line(r, center, center + right, stroke(color, 1.0));
    for point in [center + left, center, center + right] {
        r.draw_rounded_rect(
            Rect::from_min_max(point - Vec2::splat(1.5), point + Vec2::splat(1.5)),
            1.0,
            Some(color),
            None,
        );
    }
}

fn handle_type_color(ht: TimelineHandleType) -> Color32 {
    match ht {
        TimelineHandleType::Free => Color32::from_rgb(228, 92, 92),
        TimelineHandleType::Aligned => Color32::from_rgb(138, 224, 96),
        TimelineHandleType::Vector => Color32::from_rgb(86, 198, 206),
        TimelineHandleType::Auto => Color32::from_rgb(232, 192, 82),
        TimelineHandleType::AutoClamped => Color32::from_rgb(236, 152, 74),
    }
}

/// 按屏幕位移 `screen_delta` 平移时间轴与值轴视口。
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

fn channel_meta(kind: &TimelineTrackKind, ch: usize) -> Option<(&'static str, Color32)> {
    match (kind, ch) {
        (TimelineTrackKind::Vector { .. }, 0) => Some(("X", Color32::from_rgb(232, 92, 92))),
        (TimelineTrackKind::Vector { .. }, 1) => Some(("Y", Color32::from_rgb(122, 224, 96))),
        (TimelineTrackKind::Vector { .. }, 2) => Some(("Z", Color32::from_rgb(86, 156, 236))),
        (TimelineTrackKind::Color { .. }, 0) => Some(("R", Color32::from_rgb(232, 92, 92))),
        (TimelineTrackKind::Color { .. }, 1) => Some(("G", Color32::from_rgb(122, 224, 96))),
        (TimelineTrackKind::Color { .. }, 2) => Some(("B", Color32::from_rgb(86, 156, 236))),
        (TimelineTrackKind::Color { .. }, 3) => Some(("A", Color32::from_rgb(196, 202, 214))),
        _ => None,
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

fn float_keys_mut(
    kind: &mut TimelineTrackKind,
    channel: usize,
) -> Option<&mut Vec<TimelineFloatKey>> {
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
    let border = accent.filter(|_| !active).unwrap_or_else(|| {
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
    let samples = ((plot.width() / 3.0).round() as usize).clamp(48, 320);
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

/// 绘制 Blender 风格贝塞尔控制柄（选中关键帧高亮显示，其余贝塞尔关键帧弱化显示）。
fn draw_bezier_handles(
    r: &mut Renderer,
    s: &TimelinePanelState,
    plot: Rect,
    keys: &[TimelineFloatKey],
    track_index: usize,
    channel: usize,
    selected: Option<KeySelection>,
) {
    for (ki, key) in keys.iter().enumerate() {
        let prev_is_bezier = ki > 0 && keys[ki - 1].interp.is_bezier();
        let cur_is_bezier = key.interp.is_bezier();
        if !prev_is_bezier && !cur_is_bezier {
            continue;
        }
        let is_sel = selected
            == Some(KeySelection {
                track_index,
                channel,
                key_index: ki,
            });
        let center = Vec2::new(
            BlueprintTimelinePanel::time_to_x(s, plot, key.time),
            BlueprintTimelinePanel::val_to_y(s, plot, key.value),
        );

        let draw_arm = |r: &mut Renderer, handle: [f64; 2], ht: TimelineHandleType| {
            let hp = Vec2::new(
                BlueprintTimelinePanel::time_to_x(s, plot, handle[0]),
                BlueprintTimelinePanel::val_to_y(s, plot, handle[1]),
            );
            let base = handle_type_color(ht);
            let line_col = if is_sel {
                base
            } else {
                Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 105)
            };
            draw_line(
                r,
                center,
                hp,
                stroke(line_col, if is_sel { 1.6 } else { 1.0 }),
            );
            let rad = if is_sel { 4.2 } else { 3.0 };
            let cap_rect = Rect::from_min_max(hp - Vec2::splat(rad), hp + Vec2::splat(rad));
            r.draw_rounded_rect(
                cap_rect,
                rad,
                Some(Color32::from_rgb(26, 28, 34)),
                Some(stroke(
                    if is_sel {
                        Color32::from_rgb(245, 248, 255)
                    } else {
                        line_col
                    },
                    if is_sel { 1.6 } else { 1.1 },
                )),
            );
        };

        if prev_is_bezier || is_sel {
            draw_arm(r, key.handle_left, key.handle_left_type);
        }
        if cur_is_bezier || is_sel {
            draw_arm(r, key.handle_right, key.handle_right_type);
        }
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
    is_active_channel: bool,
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
            Color32::from_rgb(255, 168, 56)
        } else if !is_active_channel {
            Color32::from_rgba_unmultiplied(180, 186, 198, 140)
        } else {
            match key.interp {
                TimelineInterpMode::Constant => Color32::from_rgb(242, 198, 92),
                TimelineInterpMode::Linear => Color32::from_rgb(236, 240, 248),
                TimelineInterpMode::Bezier => Color32::from_rgb(142, 232, 134),
                _ => Color32::from_rgb(112, 196, 248),
            }
        };
        let radius = if is_sel {
            5.2
        } else if is_active_channel {
            4.2
        } else {
            3.2
        };
        draw_diamond(r, pos, radius, fill);
    }
}

fn draw_diamond(r: &mut Renderer, center: Vec2, radius: f32, fill: Color32) {
    let rect = Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
    r.draw_rounded_rect(
        rect,
        radius * 0.45,
        Some(fill),
        Some(stroke(Color32::from_rgb(16, 18, 22), 1.3)),
    );
}

fn hit_test_handle(
    s: &TimelinePanelState,
    plot: Rect,
    point: Vec2,
) -> Option<(KeySelection, bool)> {
    let sel = s.selected_key?;
    let track = s.definition.tracks.get(sel.track_index)?;
    let keys = float_keys(&track.kind, sel.channel)?;
    let key = keys.get(sel.key_index)?;
    let prev_is_bezier = sel.key_index > 0 && keys[sel.key_index - 1].interp.is_bezier();
    let cur_is_bezier = key.interp.is_bezier();
    if !prev_is_bezier && !cur_is_bezier {
        return None;
    }
    let lp = Vec2::new(
        BlueprintTimelinePanel::time_to_x(s, plot, key.handle_left[0]),
        BlueprintTimelinePanel::val_to_y(s, plot, key.handle_left[1]),
    );
    let rp = Vec2::new(
        BlueprintTimelinePanel::time_to_x(s, plot, key.handle_right[0]),
        BlueprintTimelinePanel::val_to_y(s, plot, key.handle_right[1]),
    );
    let dl = point.distance(lp);
    let dr = point.distance(rp);
    if dl <= HANDLE_HIT_RADIUS && dl <= dr {
        Some((sel, false))
    } else if dr <= HANDLE_HIT_RADIUS {
        Some((sel, true))
    } else {
        None
    }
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
            // 先检测当前激活通道，再检测同一轨道的其他可见分量通道
            let ch_count = channel_count(&track.kind);
            let mut order = Vec::with_capacity(ch_count);
            if s.is_channel_visible(track, s.selected_channel) {
                order.push(s.selected_channel);
            }
            for ch in 0..ch_count {
                if ch != s.selected_channel && s.is_channel_visible(track, ch) {
                    order.push(ch);
                }
            }
            for ch in order {
                let Some(keys) = float_keys(&track.kind, ch) else {
                    continue;
                };
                for (ki, k) in keys.iter().enumerate() {
                    let pos = Vec2::new(
                        BlueprintTimelinePanel::time_to_x(s, plot, k.time),
                        BlueprintTimelinePanel::val_to_y(s, plot, k.value),
                    );
                    if point.distance(pos) <= KEY_HIT_RADIUS {
                        return Some(KeySelection {
                            track_index: s.selected_track,
                            channel: ch,
                            key_index: ki,
                        });
                    }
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
    fn keyframe_insert_handle_drag_interp_easing_and_copy_paste_work() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(test_context(), node, "曲线".into(), DEFAULT_TIMELINE, false);

        {
            let mut s = handle.state.borrow_mut();
            assert!(s.insert_key(2.5, 0.75));
            let sel = s.selected_key.expect("插入后应自动选中新关键帧");
            assert_eq!(sel.key_index, 1);

            // 设置句柄类型并拖动控制柄
            assert!(s.set_selected_key_handle_type(TimelineHandleType::Free));
            assert!(s.update_handle_position(0, 0, 1, true, 3.2, 1.4));
            assert!(s.set_selected_key_interp(TimelineInterpMode::Bounce));
            assert!(s.set_selected_key_easing(TimelineEasingType::EaseInOut));

            // 复制并粘贴关键帧
            assert!(s.copy_selected_key());
            assert!(s.paste_key_at(4.0, false));
            let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
                panic!("预期浮点轨");
            };
            assert_eq!(keys.len(), 4);
            assert_eq!(keys[1].interp, TimelineInterpMode::Bounce);
            assert_eq!(keys[1].easing, TimelineEasingType::EaseInOut);
            assert_eq!(keys[1].handle_right_type, TimelineHandleType::Free);
            assert!((keys[1].handle_right[1] - 1.4).abs() < 1e-6);
            assert_eq!(keys[2].time, 4.0);
            assert_eq!(keys[2].interp, TimelineInterpMode::Bounce);

            assert!(s.delete_selected_key());
            let TimelineTrackKind::Float { keys } = &s.definition.tracks[0].kind else {
                panic!("预期浮点轨");
            };
            assert_eq!(keys.len(), 3);
        }
        assert!(handle.take_pending_edit().is_some());
    }

    #[test]
    fn vector_tree_channel_selection_edits_y_and_z_independently() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(
            test_context(),
            node,
            "向量轨".into(),
            DEFAULT_TIMELINE,
            false,
        );

        {
            let mut s = handle.state.borrow_mut();
            assert!(s.add_track('V'));
            let vec_idx = s.selected_track;
            // 默认展开向量轨道
            assert!(s.is_track_expanded(&s.definition.tracks[vec_idx]));

            // 选中 Y 分量并插入关键帧
            s.select_track_channel(vec_idx, 1);
            assert_eq!(s.selected_channel, 1);
            assert!(s.insert_key(2.0, 3.5));

            // 选中 Z 分量并插入关键帧
            s.select_track_channel(vec_idx, 2);
            assert_eq!(s.selected_channel, 2);
            assert!(s.insert_key(3.0, -2.0));

            let TimelineTrackKind::Vector { x, y, z } = &s.definition.tracks[vec_idx].kind else {
                panic!("预期向量轨");
            };
            assert_eq!(x.len(), 2);
            assert_eq!(y.len(), 2);
            assert_eq!(y[1].value, 3.5);
            assert_eq!(z.len(), 2);
            assert_eq!(z[1].value, -2.0);
        }
    }

    #[test]
    fn right_click_opens_blender_context_menu_and_applies_mode() {
        let handle = BlueprintTimelineHandle::new();
        let mut ids = SystemIdGenerator;
        let node: NodeId = ids.generate();
        handle.open(
            test_context(),
            node,
            "右键菜单".into(),
            DEFAULT_TIMELINE,
            false,
        );
        let mut scene = eui::UiScene::new(handle.widget());
        let size = Vec2::new(860.0, 360.0);
        scene.update(size, eui::UiInput::default());

        // 计算第一个关键帧在屏幕上的位置并右键点击
        let key_pos = {
            let panel = scene
                .root()
                .as_any()
                .downcast_ref::<BlueprintTimelinePanel>()
                .unwrap();
            let plot = panel.plot_rect(false);
            let s = handle.state.borrow();
            Vec2::new(
                BlueprintTimelinePanel::time_to_x(&s, plot, 0.0),
                BlueprintTimelinePanel::val_to_y(&s, plot, 0.0),
            )
        };

        scene.update_with_event(
            size,
            eui::UiInput::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: eui::PointerEventKind::Down,
                button: eui::PointerButton::Secondary,
                position: key_pos,
                pressed: true,
                modifiers: Default::default(),
            }),
        );

        assert_eq!(
            handle.state.borrow().selected_key,
            Some(KeySelection {
                track_index: 0,
                channel: 0,
                key_index: 0
            })
        );
        let center = |scene: &eui::UiScene, action| {
            let panel = scene
                .root()
                .as_any()
                .downcast_ref::<BlueprintTimelinePanel>()
                .unwrap();
            let hits = panel.menu_hits.borrow();
            let row = hits.iter().find(|hit| hit.action == action).unwrap();
            (row.rect.min + row.rect.max) * 0.5
        };
        let send = |scene: &mut eui::UiScene, kind, button, position| {
            scene.update_with_event(
                size,
                eui::UiInput::default(),
                UiEventKind::Pointer(eui::PointerEvent {
                    kind,
                    button,
                    position,
                    pressed: false,
                    modifiers: Default::default(),
                }),
            );
        };
        use eui::{PointerButton, PointerEventKind};
        for (submenu, choice) in [
            (
                ContextSubmenu::Interpolation,
                MenuAction::SetInterpMode(TimelineInterpMode::Bounce),
            ),
            (
                ContextSubmenu::EasingType,
                MenuAction::SetEasingType(TimelineEasingType::EaseIn),
            ),
            (
                ContextSubmenu::HandleType,
                MenuAction::SetHandleType(TimelineHandleType::Vector),
            ),
        ] {
            let trigger = center(&scene, MenuAction::OpenSubmenu(submenu));
            send(
                &mut scene,
                PointerEventKind::Move,
                PointerButton::Primary,
                trigger,
            );
            let row = center(&scene, choice);
            send(
                &mut scene,
                PointerEventKind::Move,
                PointerButton::Primary,
                row,
            );
            let panel = scene
                .root()
                .as_any()
                .downcast_ref::<BlueprintTimelinePanel>()
                .unwrap();
            assert_eq!(panel.context_menu.unwrap().hovered_item, Some(choice));
            assert!(handle.take_pending_edit().is_none());
            send(
                &mut scene,
                PointerEventKind::Down,
                PointerButton::Secondary,
                row,
            );
            assert!(handle.take_pending_edit().is_none());
            send(
                &mut scene,
                PointerEventKind::Down,
                PointerButton::Primary,
                row,
            );
            assert!(handle.take_pending_edit().is_some());
            assert!(handle.take_pending_edit().is_none());
            send(
                &mut scene,
                PointerEventKind::Down,
                PointerButton::Secondary,
                key_pos,
            );
        }
        let state = handle.state.borrow();
        let key = state.selected_float_key().unwrap();
        assert_eq!(key.handle_right_type, TimelineHandleType::Vector);
        assert!(key.interp.is_bezier());
    }

    #[test]
    fn canceled_timeline_drag_restores_definition_without_an_edit() {
        let handle = BlueprintTimelineHandle::new();
        let context = test_context();
        let node = SystemIdGenerator.generate();
        handle.open(context, node, "取消拖动".into(), DEFAULT_TIMELINE, false);
        let mut panel = handle.widget();
        let original = handle.state.borrow().definition.length;
        panel.drag = Some(DragMode::ScrubLength {
            start_x: 0.,
            start_length: original,
        });
        panel.drag_source = Some((context, node));
        panel.drag_dirty = true;
        handle.state.borrow_mut().definition.length = original + 2.;
        assert!(panel.finish_drag(false));
        assert_eq!(handle.state.borrow().definition.length, original);
        assert!(handle.take_pending_edit().is_none());
    }

    #[test]
    fn dense_key_time_retains_the_original_when_there_is_no_valid_slot() {
        assert_eq!(bounded_key_time(0.008, 0.005, 0.003, 0.004), 0.004);
        assert_eq!(bounded_key_time(0.0094, 0.0042, 0.0094, 0.006), 0.009);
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
        handle.open(
            test_context(),
            node,
            "平移测试".into(),
            DEFAULT_TIMELINE,
            false,
        );
        let mut scene = eui::UiScene::new(handle.widget());
        let size = Vec2::new(800.0, 320.0);
        scene.update(size, eui::UiInput::default());

        let (t0_min, t0_max, v0_min, v0_max) = {
            let s = handle.state.borrow();
            (s.time_min, s.time_max, s.val_min, s.val_max)
        };
        let t_span = t0_max - t0_min;
        let v_span = v0_max - v0_min;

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
        handle.open(
            test_context(),
            node,
            "缩放测试".into(),
            DEFAULT_TIMELINE,
            false,
        );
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
        assert!(
            (BlueprintTimelinePanel::x_to_time(&s, plot, pointer.x) - anchor_before).abs() < 1e-6
        );
    }

    #[test]
    fn transient_read_only_preserves_viewport_selection_and_sync_reports_changes() {
        let handle = BlueprintTimelineHandle::new();
        let ctx = test_context();
        let node: NodeId = SystemIdGenerator.generate();
        handle.open(ctx, node, "门曲线".into(), DEFAULT_TIMELINE, false);

        let (encoded, time_min, time_max, sel_key) = {
            let mut s = handle.state.borrow_mut();
            assert!(s.add_track('V'));
            s.select_track_channel(1, 1);
            assert!(s.insert_key(2.0, 0.75));
            s.time_min = 0.5;
            s.time_max = 3.5;
            (
                s.last_synced_text.clone(),
                s.time_min,
                s.time_max,
                s.selected_key,
            )
        };
        assert!(handle.take_pending_edit().is_some());

        // 瞬态切换只读：返回 true，重复调用幂等返回 false，并保留目标/视口/选中态
        assert!(handle.set_read_only(true));
        assert!(!handle.set_read_only(true));
        assert_eq!(handle.target(), Some((ctx.view_key(), node)));
        {
            let mut s = handle.state.borrow_mut();
            assert!(s.read_only);
            assert!(!s.add_track('F'));
            assert!(!s.insert_key(3.0, 1.0));
            assert_eq!(s.selected_track, 1);
            assert_eq!(s.selected_channel, 1);
            assert_eq!(s.selected_key, sel_key);
            assert_eq!(s.time_min, time_min);
            assert_eq!(s.time_max, time_max);
        }
        assert!(handle.take_pending_edit().is_none());

        // 权威快照恢复后 sync 解锁只读且仅在状态变化时返回 true
        assert!(handle.sync(ctx, node, "门曲线".into(), &encoded, false));
        assert!(!handle.sync(ctx, node, "门曲线".into(), &encoded, false));
        {
            let mut s = handle.state.borrow_mut();
            assert!(!s.read_only);
            assert_eq!(s.selected_track, 1);
            assert_eq!(s.selected_channel, 1);
            assert_eq!(s.selected_key, sel_key);
            assert_eq!(s.time_min, time_min);
            assert_eq!(s.time_max, time_max);
            assert!(s.insert_key(3.0, 1.0));
        }
        assert!(handle.take_pending_edit().is_some());
    }

    #[test]
    fn delete_and_backspace_without_selected_key_still_stop_propagation() {
        struct BubbleSpy {
            id: WidgetId,
            bounds: Rect,
            child: BlueprintTimelinePanel,
            bubbled_keys: Rc<RefCell<Vec<UiKey>>>,
        }

        impl Widget for BubbleSpy {
            fn id(&self) -> WidgetId {
                self.id
            }
            fn bounds(&self) -> Rect {
                self.bounds
            }
            fn preferred_size(&self) -> Vec2 {
                self.child.preferred_size()
            }
            fn layout(&mut self, origin: Vec2, size: Vec2) {
                self.bounds = Rect::from_min_max(origin, origin + size);
                self.child.layout(origin, size);
            }
            fn render(&self, r: &mut Renderer) {
                self.child.render(r);
            }
            fn invalidation(&self) -> eui::WidgetInvalidation {
                self.child.invalidation()
            }
            fn mark_clean(&mut self) {
                self.child.mark_clean();
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
            fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
                visitor(&self.child);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
                visitor(&mut self.child);
            }
            fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
                if ctx.phase() == UiEventPhase::Bubble
                    && let UiEventKind::Key(k) = &event.kind
                {
                    self.bubbled_keys.borrow_mut().push(k.key);
                }
            }
        }

        let handle = BlueprintTimelineHandle::new();
        let node: NodeId = SystemIdGenerator.generate();
        handle.open(test_context(), node, "删除拦截".into(), DEFAULT_TIMELINE, false);
        assert!(handle.state.borrow().selected_key.is_none());

        let bubbled = Rc::new(RefCell::new(Vec::new()));
        let child = handle.widget();
        let child_id = child.id();
        let mut scene = eui::UiScene::new(BubbleSpy {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            child,
            bubbled_keys: bubbled.clone(),
        });
        let size = Vec2::new(800.0, 320.0);
        scene.update(size, eui::UiInput::default());
        scene.request_focus(child_id);
        scene.update(size, eui::UiInput::default());

        for key in [UiKey::Delete, UiKey::Backspace] {
            scene.update_with_event(
                size,
                eui::UiInput::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    modifiers: Default::default(),
                    repeat_count: 0,
                }),
            );
        }
        assert!(
            bubbled.borrow().is_empty(),
            "未选中关键帧时 Delete/Backspace 也不应冒泡到蓝图画布误删 Timeline 节点"
        );
    }
}
