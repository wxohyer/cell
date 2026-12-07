use super::*;
impl ColorPicker {
    pub(super) fn sync_format_selection(&mut self) -> WidgetUpdate {
        let index = self.format_select.selected().unwrap_or(0);
        let format = match index {
            1 => ColorFormat::Rgb,
            2 => ColorFormat::Hsb,
            _ => ColorFormat::Hex,
        };
        if format == self.format {
            return WidgetUpdate::default();
        }
        self.set_format(format);
        WidgetUpdate::default().with_action(
            UiAction::new(self.id, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Index(index)),
        )
    }
    pub fn picker_value(&self) -> Option<&ColorPickerValue> {
        self.picker_value.as_ref()
    }
    pub fn css_value(&self) -> String {
        self.picker_value
            .as_ref()
            .map(ColorPickerValue::to_css)
            .unwrap_or_default()
    }
    /// 解析 CSS 纯色／渐变并沿规范值入口静默设置；非法文本或模式不匹配返回错误。
    pub fn set_css_value(&mut self, text: &str) -> Result<(), String> {
        let value = ColorPickerValue::parse_css(text)?;
        if self.set_picker_value(value) {
            Ok(())
        } else {
            Err("color value is invalid or unavailable in this mode".into())
        }
    }
    /// 只校验并归一化候选值，不修改控件；拒绝非法渐变或模式冲突，禁用 Alpha 时去除透明度。
    pub fn normalize_picker_value(
        &self,
        mut value: Option<ColorPickerValue>,
    ) -> Result<Option<ColorPickerValue>, String> {
        if value.as_ref().is_some_and(|v| {
            !v.is_valid()
                || matches!(
                    (self.mode, v),
                    (ColorPickerMode::Single, ColorPickerValue::Gradient { .. })
                        | (ColorPickerMode::Gradient, ColorPickerValue::Single(_))
                )
        }) {
            return Err("color value is invalid or unavailable in this mode".into());
        }
        if !self.show_alpha {
            if let Some(v) = &mut value {
                let opaque = |c: &mut Color32| {
                    let [r, g, b, _] = c.to_rgba();
                    *c = Color32::from_rgb(r, g, b);
                };
                match v {
                    ColorPickerValue::Single(c) => opaque(c),
                    ColorPickerValue::Gradient { stops, .. } => {
                        for stop in stops {
                            opaque(&mut stop.color)
                        }
                    }
                }
            }
        }
        Ok(value)
    }
    /// 静默接收有效规范值；保持等价绑定回显的精度，实际替换时重置活动色标并同步字段。
    pub fn set_picker_value(&mut self, value: Option<ColorPickerValue>) -> bool {
        let Ok(value) = self.normalize_picker_value(value) else {
            return false;
        };
        if self.picker_value == value {
            return true;
        }
        // 旧接口与规范绑定的回显均保留低于一个字节精度的色相／Alpha。
        if value
            .as_ref()
            .is_some_and(|v| v.to_css() == self.css_value())
        {
            return true;
        }
        let was_gradient = self.is_gradient();
        self.picker_value = value;
        self.active_stop = 0;
        self.load_active_color();
        if !self.show_alpha {
            self.alpha = 1.;
        }
        self.sync_fields(None);
        self.dirty = true;
        if was_gradient != self.is_gradient() {
            self.update_popup_bounds();
            self.layout_dirty |= self.inline_palette;
        }
        true
    }
    /// 返回当前模式配置。
    pub fn mode(&self) -> ColorPickerMode {
        self.mode
    }
    /// 静默切换纯色／渐变能力，必要时恢复对应缓存值并更新弹层布局。
    pub fn set_mode(&mut self, mode: ColorPickerMode) {
        if self.mode != mode {
            self.mode = mode;
            if mode != ColorPickerMode::Both {
                self.select_gradient(mode == ColorPickerMode::Gradient);
            }
            self.update_popup_bounds();
            self.layout_dirty |= self.inline_palette;
            self.dirty = true;
        }
    }
    /// 设置是否允许纯色与渐变切换，通过 set_mode 复用状态转换。
    pub fn set_allow_gradient(&mut self, allow: bool) {
        self.set_mode(if allow {
            ColorPickerMode::Both
        } else {
            ColorPickerMode::Single
        })
    }
    /// 返回当前尺寸等级。
    pub fn size(&self) -> ColorPickerSize {
        self.size
    }
    /// 静默应用触发器高度、色块、圆角与字号预设，变化时请求布局。
    pub fn set_size(&mut self, size: ColorPickerSize) {
        if self.size != size {
            self.size = size;
            self.style.trigger_size.y = match size {
                ColorPickerSize::Small => 24.,
                ColorPickerSize::Middle => 32.,
                ColorPickerSize::Large => 40.,
            };
            self.style.swatch_size = self.style.trigger_size.y - 8.;
            self.style.trigger_corner_radii = CornerRadii::same(match size {
                ColorPickerSize::Small => 4.,
                ColorPickerSize::Middle => 6.,
                ColorPickerSize::Large => 8.,
            });
            self.style.font_size = if size == ColorPickerSize::Large {
                16.
            } else {
                14.
            };
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    pub fn trigger(&self) -> ColorPickerTrigger {
        self.trigger
    }
    /// 设置弹层以点击或悬停触发，不立即打开。
    pub fn set_trigger(&mut self, trigger: ColorPickerTrigger) {
        self.trigger = trigger;
    }
    pub fn placement(&self) -> ColorPickerPlacement {
        self.placement
    }
    /// 设置浮层首选位置并在变化时重新定位。
    pub fn set_placement(&mut self, placement: ColorPickerPlacement) {
        if self.placement != placement {
            self.placement = placement;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    pub fn arrow(&self) -> bool {
        self.arrow
    }
    /// 设置弹层箭头是否显示，仅请求绘制。
    pub fn set_arrow(&mut self, arrow: bool) {
        if self.arrow != arrow {
            self.arrow = arrow;
            self.dirty = true;
        }
    }
    pub fn disabled_format(&self) -> bool {
        self.disabled_format
    }
    /// 禁止或恢复格式切换；禁用时关闭格式子弹层，并更新字段布局。
    pub fn set_disabled_format(&mut self, disabled: bool) {
        if self.disabled_format != disabled {
            self.disabled_format = disabled;
            if disabled {
                self.format_select.set_open(false);
            }
            self.update_sub_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }
    /// 限额裁剪分组及预设数量，替换平铺预设并同步展开状态与布局。
    pub fn set_preset_groups(&mut self, mut groups: Vec<ColorPresetGroup>) {
        groups.truncate(16);
        let mut remaining = 256;
        for g in &mut groups {
            g.label = g.label.chars().take(128).collect();
            g.colors.truncate(remaining);
            remaining -= g.colors.len();
        }
        self.presets = groups
            .iter()
            .flat_map(|g| g.colors.iter().copied())
            .collect();
        self.preset_bounds.resize(
            self.presets.len(),
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        );
        self.group_open = groups.iter().map(|g| g.default_open).collect();
        self.group_bounds = vec![Rect::from_min_max(Vec2::ZERO, Vec2::ZERO); groups.len()];
        self.groups = groups;
        self.update_popup_bounds();
        self.layout_dirty |= self.inline_palette;
        self.dirty = true;
    }
    pub fn preset_groups(&self) -> &[ColorPresetGroup] {
        &self.groups
    }
    pub fn active_stop(&self) -> usize {
        self.active_stop
    }
    /// 仅在有效渐变色标索引内静默切换活动项，并同步 HSVA 与字段。
    pub fn set_active_stop(&mut self, index: usize) -> bool {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.picker_value {
            if index < stops.len() {
                self.active_stop = index;
                self.load_active_color();
                self.sync_fields(None);
                self.dirty = true;
                return true;
            }
        }
        false
    }
    /// 在 0..1 的有限位置插入插值色标；仅渐变且少于 16 个色标时成功。
    pub fn add_stop(&mut self, position: f32) -> bool {
        if !position.is_finite() || !(0.0..=1.).contains(&position) {
            return false;
        }
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.picker_value {
            if stops.len() >= 16 {
                return false;
            }
            let color = sample_stops(stops, position);
            let index = stops.partition_point(|s| s.position <= position);
            stops.insert(index, ColorStop { position, color });
            self.active_stop = index;
            self.load_active_color();
            self.sync_fields(None);
            self.dirty = true;
            return true;
        }
        false
    }
    /// 渐变至少保留两个色标；成功移除后修正活动索引并同步字段。
    pub fn remove_active_stop(&mut self) -> bool {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.picker_value {
            if stops.len() <= 2 {
                return false;
            }
            stops.remove(self.active_stop);
            self.active_stop = self.active_stop.min(stops.len() - 1);
            self.load_active_color();
            self.sync_fields(None);
            self.dirty = true;
            return true;
        }
        false
    }
    pub(super) fn is_gradient(&self) -> bool {
        matches!(self.picker_value, Some(ColorPickerValue::Gradient { .. }))
    }
    pub(super) fn select_gradient(&mut self, gradient: bool) {
        if self.is_gradient() == gradient {
            return;
        }
        let color = self.color();
        match &self.picker_value {
            Some(ColorPickerValue::Single(c)) => self.cached_single = Some(*c),
            Some(v @ ColorPickerValue::Gradient { .. }) => self.cached_gradient = Some(v.clone()),
            None => {}
        }
        self.picker_value = Some(if gradient {
            self.cached_gradient
                .clone()
                .unwrap_or_else(|| ColorPickerValue::Gradient {
                    angle: 90.,
                    stops: vec![
                        ColorStop::new(0., color),
                        ColorStop::new(1., Color32::from_rgb(255, 255, 255)),
                    ],
                })
        } else {
            ColorPickerValue::Single(self.cached_single.unwrap_or(color))
        });
        self.active_stop = 0;
        self.load_active_color();
        self.sync_fields(None);
        self.update_popup_bounds();
        self.dirty = true;
        self.layout_dirty |= self.inline_palette;
    }
    pub(super) fn load_active_color(&mut self) {
        let color = match &self.picker_value {
            None => None,
            Some(ColorPickerValue::Single(c)) => Some(*c),
            Some(ColorPickerValue::Gradient { stops, .. }) => {
                stops.get(self.active_stop).map(|s| s.color)
            }
        };
        self.value = color;
        if let Some(c) = color {
            let (h, s, v, a) = color32_to_hsva(c);
            if s > 0. && v > 0. {
                self.hue = h;
            }
            if v > 0. {
                self.saturation = s;
            }
            self.brightness = v;
            self.alpha = a;
        }
    }
    pub(super) fn store_active_color(&mut self) {
        let Some(color) = self.value else { return };
        match &mut self.picker_value {
            Some(ColorPickerValue::Gradient { stops, .. }) => {
                if let Some(stop) = stops.get_mut(self.active_stop) {
                    stop.color = color
                }
            }
            _ => self.picker_value = Some(ColorPickerValue::Single(color)),
        }
    }
    /// 保存规范值、活动色标和高精度 HSVA，作为当前编辑段的取消基线。
    pub(super) fn begin_edit(&mut self) {
        self.baseline = self.picker_value.clone();
        self.baseline_stop = self.active_stop;
        self.baseline_hsva = [self.hue, self.saturation, self.brightness, self.alpha];
    }
    /// 接受宿主权威值替换，不确认或回滚旧草稿。
    /// 绑定回显不得调用此方法。
    pub fn retire_edit_candidate(&mut self) {
        self.dragging = None;
        self.pointer_down = false;
        self.editing_field = None;
        self.hex_field.retire_text_edit_session(true);
        for field in &mut self.fields {
            field.retire_text_edit_session(true);
        }
        self.begin_edit();
        self.sync_fields(None);
    }
    pub fn has_unconfirmed_edit(&self) -> bool {
        self.dragging.is_some() || self.editing_field.is_some()
    }
    /// 将活动编辑段恢复至基线，退役字段租约并清理错误，返回 EditCancelled 动作；无编辑时无操作。
    pub fn cancel_edit(&mut self) -> WidgetUpdate {
        if self.dragging.take().is_none() && self.editing_field.is_none() {
            return WidgetUpdate::default();
        }
        self.picker_value = self.baseline.clone();
        self.active_stop = self.baseline_stop;
        self.load_active_color();
        [self.hue, self.saturation, self.brightness, self.alpha] = self.baseline_hsva;
        self.pointer_down = false;
        self.editing_field = None;
        self.hex_field.retire_text_edit_session(true);
        self.hex_field.clear_error();
        for field in &mut self.fields {
            field.retire_text_edit_session(true);
            field.clear_error();
        }
        self.sync_fields(None);
        self.dirty = true;
        WidgetUpdate::default().with_action(
            UiAction::new(self.id, UiActionKind::EditCancelled).with_value(self.action_value(None)),
        )
    }
    pub(super) fn action_value(&self, source: Option<UiColorSource>) -> UiActionValue {
        match &self.picker_value {
            Some(ColorPickerValue::Single(c)) => UiActionValue::Color {
                rgba: c.to_rgba(),
                source,
            },
            _ => UiActionValue::Text(self.css_value()),
        }
    }
    pub(super) fn baseline_action(&self) -> UiActionValue {
        match &self.baseline {
            Some(ColorPickerValue::Single(c)) => UiActionValue::Color {
                rgba: c.to_rgba(),
                source: None,
            },
            Some(v) => UiActionValue::Text(v.to_css()),
            None => UiActionValue::Text(String::new()),
        }
    }
    /// 生成当前颜色的完成与编辑确认回执，不写入宿主作品。
    pub(super) fn complete_update(&self) -> WidgetUpdate {
        WidgetUpdate::default()
            .with_action(
                UiAction::new(self.id, UiActionKind::Completed).with_value(self.action_value(None)),
            )
            .with_action(
                UiAction::new(self.id, UiActionKind::EditConfirmed)
                    .with_value(self.action_value(None)),
            )
    }
    pub(super) fn field_count(&self) -> usize {
        if self.format == ColorFormat::Hex {
            1
        } else {
            3
        }
    }
    pub(super) fn active_field_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.field_count()).collect();
        if self.show_alpha {
            v.push(3)
        }
        if self.is_gradient() {
            v.extend([4, 5]);
        }
        v
    }
    pub(super) fn field(&self, index: usize) -> &ColorField {
        if index == 0 && self.format == ColorFormat::Hex {
            &self.hex_field
        } else {
            &self.fields[index]
        }
    }
    pub(super) fn field_mut(&mut self, index: usize) -> &mut ColorField {
        if index == 0 && self.format == ColorFormat::Hex {
            &mut self.hex_field
        } else {
            &mut self.fields[index]
        }
    }
    pub(super) fn sync_fields(&mut self, skip: Option<usize>) {
        let [r, g, b, _] = self.color().to_rgba();
        if self.format == ColorFormat::Hex && skip != Some(0) {
            let text = color_to_hex(self.color(), false)
                .trim_start_matches('#')
                .to_owned();
            self.hex_field.set_text_silent(&text);
            self.hex_field.clear_error();
        }
        let channels = if self.format == ColorFormat::Hsb {
            [
                self.hue as f64 * 360.,
                self.saturation as f64 * 100.,
                self.brightness as f64 * 100.,
            ]
        } else {
            [r as f64, g as f64, b as f64]
        };
        let mut values = [
            channels[0],
            channels[1],
            channels[2],
            self.alpha as f64 * 100.,
            0.,
            0.,
        ];
        if let Some(ColorPickerValue::Gradient { angle, stops }) = &self.picker_value {
            values[4] = *angle as f64;
            values[5] = stops[self.active_stop].position as f64 * 100.;
        }
        for (i, value) in values.into_iter().enumerate() {
            self.fields[i].set_suffix(match i {
                1 | 2 if self.format == ColorFormat::Hsb => "%",
                3 | 5 => "%",
                4 => "°",
                _ => "",
            });
            if skip != Some(i) {
                let max = match i {
                    0 if self.format == ColorFormat::Hsb => 360.,
                    0..=2 if self.format != ColorFormat::Hsb => 255.,
                    4 => 360.,
                    _ => 100.,
                };
                self.fields[i].set_number(value, max);
                self.fields[i].clear_error();
            }
        }
    }
    pub(super) fn apply_field(&mut self, index: usize) -> bool {
        let text = self.field(index).text().trim();
        let number = self
            .field(index)
            .numeric_value()
            .map(|v| v as f32)
            .filter(|v| v.is_finite());
        let numeric = || number;
        match index {
            0 if self.format == ColorFormat::Hex => {
                let Ok(c) = value::parse_color(&format!("#{}", text.trim_start_matches('#')))
                else {
                    return false;
                };
                let (h, s, v, _) = color32_to_hsva(c);
                if s > 0. && v > 0. {
                    self.hue = h;
                }
                self.saturation = s;
                self.brightness = v;
            }
            0..=2 if self.format == ColorFormat::Rgb => {
                let Some(v) = numeric().filter(|v| (0.0..=255.).contains(v)) else {
                    return false;
                };
                let mut c = self.color().to_rgba();
                c[index] = v.round() as u8;
                let (h, s, b, _) =
                    color32_to_hsva(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]));
                if s > 0. && b > 0. {
                    self.hue = h;
                }
                self.saturation = s;
                self.brightness = b;
            }
            0..=2 => {
                let max = if index == 0 { 360. } else { 100. };
                let Some(v) = numeric().filter(|v| (0.0..=max).contains(v)) else {
                    return false;
                };
                match index {
                    0 => self.hue = v / 360.,
                    1 => self.saturation = v / 100.,
                    _ => self.brightness = v / 100.,
                }
            }
            3 => {
                let Some(v) = numeric().filter(|v| (0.0..=100.).contains(v)) else {
                    return false;
                };
                self.alpha = v / 100.;
            }
            4 => {
                let Some(v) = numeric() else { return false };
                if let Some(ColorPickerValue::Gradient { angle, .. }) = &mut self.picker_value {
                    *angle = v.rem_euclid(360.);
                }
            }
            5 => {
                let Some(v) = numeric().filter(|v| (0.0..=100.).contains(v)) else {
                    return false;
                };
                self.move_stop(v / 100.);
            }
            _ => return false,
        }
        if index < 4 {
            self.sync_value_from_hsva();
        }
        self.dirty = true;
        true
    }
    /// 将活动色标位置夹紧到 0..1 后重新排序，保留活动色标身份并同步字段。
    pub(super) fn move_stop(&mut self, position: f32) {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.picker_value {
            stops[self.active_stop].position = position.clamp(0., 1.);
            let active = stops.remove(self.active_stop);
            let i = stops.partition_point(|s| s.position <= active.position);
            stops.insert(i, active);
            self.active_stop = i;
        }
        self.sync_fields(self.editing_field);
        self.dirty = true;
    }
    /// 验证并应用当前字段；无效输入取消编辑并显示错误，有效输入返回完成回执。
    pub(super) fn finish_field(&mut self) -> WidgetUpdate {
        let Some(index) = self.editing_field else {
            return WidgetUpdate::default();
        };
        if !self.apply_field(index) {
            let update = self.cancel_edit();
            self.field_mut(index).set_error("无效颜色数值，已恢复");
            return update;
        }
        self.editing_field = None;
        self.sync_fields(None);
        self.complete_update()
    }
    /// 按来源字段顺序转换标准编辑回执，保留开始、更新、确认和取消的编辑段边界。
    pub(super) fn child_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        let Some(i) = self
            .active_field_indices()
            .into_iter()
            .find(|i| self.field(*i).id() == source)
        else {
            return WidgetUpdate::default();
        };
        let receipts = self.field_mut(i).take_receipts();
        let mut update = WidgetUpdate::default();
        for receipt in receipts {
            match receipt.kind {
                UiActionKind::EditStarted if self.editing_field.is_none() => {
                    self.begin_edit();
                    self.editing_field = Some(i);
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::EditStarted)
                            .with_value(self.baseline_action()),
                    );
                }
                UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented => {
                    if self.editing_field.is_none() {
                        self.begin_edit();
                        self.editing_field = Some(i);
                        update.actions.push(
                            UiAction::new(self.id, UiActionKind::EditStarted)
                                .with_value(self.baseline_action()),
                        );
                    }
                    let before = self.css_value();
                    if self.apply_field(i) {
                        self.field_mut(i).clear_error();
                        if before != self.css_value() {
                            update.actions.push(
                                UiAction::new(self.id, UiActionKind::ValueChanged)
                                    .with_value(self.action_value(None)),
                            );
                        }
                    } else {
                        self.field_mut(i).set_error("无效颜色数值");
                    }
                }
                UiActionKind::EditConfirmed => update.actions.extend(self.finish_field().actions),
                UiActionKind::Submitted if self.field(i).numeric_value().is_none() => {
                    update.actions.extend(self.finish_field().actions)
                }
                UiActionKind::EditCancelled => update.actions.extend(self.cancel_edit().actions),
                _ => {}
            }
        }
        update
    }
}
fn sample_stops(stops: &[ColorStop], position: f32) -> Color32 {
    let Some(first) = stops.first() else {
        return Color32::transparent();
    };
    if position <= first.position {
        return first.color;
    }
    for pair in stops.windows(2) {
        if position <= pair[1].position {
            let t = ((position - pair[0].position)
                / (pair[1].position - pair[0].position).max(f32::EPSILON))
            .clamp(0., 1.);
            let a = pair[0].color.to_rgba();
            let b = pair[1].color.to_rgba();
            let mut out = [0; 4];
            for i in 0..4 {
                out[i] = (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
            }
            return Color32::from_rgba_unmultiplied(out[0], out[1], out[2], out[3]);
        }
    }
    stops.last().map_or(first.color, |stop| stop.color)
}
