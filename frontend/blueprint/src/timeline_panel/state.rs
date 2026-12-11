//! 时间轴面板状态模型、关键帧/轨道编辑逻辑与外部句柄。

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeySelection {
    pub(super) track_index: usize,
    pub(super) channel: usize,
    pub(super) key_index: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum DragMode {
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
pub(super) enum ContextSubmenu {
    None,
    HandleType,
    Interpolation,
    EasingType,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ContextMenuState {
    pub(super) anchor: Vec2,
    pub(super) click_time: f64,
    pub(super) click_value: f64,
    pub(super) submenu: ContextSubmenu,
    pub(super) hovered_main: Option<usize>,
    pub(super) hovered_item: Option<MenuAction>,
}

#[derive(Clone, Debug)]
pub(super) struct HitRect {
    pub(super) rect: Rect,
    pub(super) action: ToolbarAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolbarAction {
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
pub(super) enum MenuAction {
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
pub(super) struct MenuHitRect {
    pub(super) rect: Rect,
    pub(super) action: MenuAction,
    pub(super) is_submenu_trigger: Option<ContextSubmenu>,
    pub(super) main_row_index: Option<usize>,
}

pub(super) struct TimelinePanelState {
    pub(super) widget_id: Option<WidgetId>,
    pub(super) context: Option<BlueprintEditContext>,
    pub(super) node: Option<NodeId>,
    pub(super) title: String,
    pub(super) read_only: bool,
    pub(super) last_synced_text: String,
    pub(super) definition: TimelineDefinition,
    pub(super) selected_track: usize,
    pub(super) selected_channel: usize,
    pub(super) selected_key: Option<KeySelection>,
    /// 折叠状态的轨道 ID 集合（默认所有多分量轨道均为展开状态）。
    pub(super) collapsed_tracks: BTreeSet<String>,
    /// 隐藏的曲线分量 `(track_id, channel)`。
    pub(super) hidden_channels: BTreeSet<(String, usize)>,
    /// 复制的关键帧剪贴板。
    pub(super) copied_key: Option<TimelineFloatKey>,
    pub(super) cursor_time: f64,
    pub(super) time_min: f64,
    pub(super) time_max: f64,
    pub(super) val_min: f64,
    pub(super) val_max: f64,
    pub(super) pending_edit: Option<BlueprintEditAction>,
    pub(super) close_requested: bool,
    pub(super) epoch: u64,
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
    pub(super) fn bump(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(super) fn is_track_expanded(&self, track: &TimelineTrack) -> bool {
        channel_count(&track.kind) > 1 && !self.collapsed_tracks.contains(&track.id)
    }

    pub(super) fn is_channel_visible(&self, track: &TimelineTrack, channel: usize) -> bool {
        !self.hidden_channels.contains(&(track.id.clone(), channel))
    }

    pub(super) fn toggle_track_expanded(&mut self, track_index: usize) {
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

    pub(super) fn toggle_channel_visible(&mut self, track_index: usize, channel: usize) {
        let Some(track) = self.definition.tracks.get(track_index) else {
            return;
        };
        let key = (track.id.clone(), channel);
        if !self.hidden_channels.remove(&key) {
            self.hidden_channels.insert(key);
        }
        self.bump();
    }

    pub(super) fn select_track_channel(&mut self, track_index: usize, channel: usize) {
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

    pub(super) fn clamp_selection(&mut self) {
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

    pub(super) fn fit_horizontal(&mut self) {
        let len = self.definition.length.max(0.5);
        let pad = (len * 0.08).max(0.1);
        self.time_min = -pad;
        self.time_max = len + pad;
        self.bump();
    }

    pub(super) fn fit_vertical(&mut self) {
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

    pub(super) fn commit(&mut self) {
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

    pub(super) fn add_track(&mut self, kind_tag: char) -> bool {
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

    pub(super) fn delete_track(&mut self, index: usize) -> bool {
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

    pub(super) fn move_track(&mut self, index: usize, delta: isize) -> bool {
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

    pub(super) fn rename_track(&mut self, index: usize, new_name: &str) -> bool {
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

    pub(super) fn set_length(&mut self, new_length: f64) -> bool {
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

    pub(super) fn insert_key(&mut self, time: f64, value: f64) -> bool {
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

    pub(super) fn delete_selected_key(&mut self) -> bool {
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

    pub(super) fn copy_selected_key(&mut self) -> bool {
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

    pub(super) fn paste_key_at(&mut self, target_time: f64, flipped: bool) -> bool {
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

    pub(super) fn duplicate_selected_key(&mut self) -> bool {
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

    pub(super) fn set_selected_key_handle_type(&mut self, handle_type: TimelineHandleType) -> bool {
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

    pub(super) fn set_selected_key_interp(&mut self, interp: TimelineInterpMode) -> bool {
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

    pub(super) fn set_selected_key_easing(&mut self, easing: TimelineEasingType) -> bool {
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

    pub(super) fn update_key_position(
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

    pub(super) fn update_handle_position(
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

    pub(super) fn nudge_selected_key(&mut self, dt: f64, dv: f64) -> bool {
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

    pub(super) fn selected_float_key(&self) -> Option<TimelineFloatKey> {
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
    pub(super) state: Rc<RefCell<TimelinePanelState>>,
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
