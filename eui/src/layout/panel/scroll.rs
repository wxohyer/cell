use crate::geometry::rect_contains;
use math::{Rect, Vec2};

use crate::layout::metrics;

/// 滚动条主轴，统一横纵轨道与指针坐标计算。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

/// 滚动内容在源坐标裁剪之外预留的虚拟化 overscan 边距（逻辑像素）。
/// 仅在滚动偏移未超出该边距时走 GPU Transform-Only 零重编快路径。
pub(crate) const SCROLL_TRANSFORM_OVERSCAN: f32 = 128.0;

/// 滚动触边橡皮筋最大过冲位移（逻辑像素），严格小于 [`SCROLL_TRANSFORM_OVERSCAN`]
/// 以保证触边拖拽与回弹全程兼容 GPU Transform-Only 零重编快路径。
pub(crate) const SCROLL_OVERSCROLL_MAX_PX: f32 = 64.0;

/// 连续滚轮/触控板触边后启动弹簧回弹前的停留时间（秒）。
/// - macOS 触控板收到 `TouchPhase::Ended` 时直接清零，**0ms 立即回弹**；
/// - 未携带抬手边沿的普通滚轮使用 `0.08s` 兼顾连滚不抖动与松手即回弹。
const SCROLL_OVERSCROLL_HOLD_SECONDS: f32 = 0.08;

/// 普通滚轮/尾迹噪点保持 `hold_timers` 的最小有效增量（逻辑像素），防止微弱惯性尾帧死锁不回弹。
const SCROLL_OVERSCROLL_MIN_HOLD_DELTA: f32 = 1.5;

/// 滚动触边时的基础橡皮筋阻尼系数（随逼近上限渐近衰减）。
const SCROLL_OVERSCROLL_RESISTANCE: f32 = 0.55;

/// 零堆分配的双轴滚动触边橡皮筋/回弹状态，遵循 `MotionTheme` 三种预设：
/// - `Tool`：临界阻尼平滑回弹，零过冲；
/// - `Expressive`：欠阻尼弹性回弹，带温和过冲；
/// - `Reduced`：零过冲硬钳制，立即休眠。
///
/// 保留直接阻尼跟随的干脆手感；每次同向触边输入（即使已顶到 `SCROLL_OVERSCROLL_MAX_PX`）
/// 均保活保持计时器且不在输入当帧扣减，彻底消除尽头 `1~2px` 锯齿抖动；
/// 收到抬手边沿（`release()`）时立刻启动弹簧回弹并忽略随后衰减的惯性尾帧，对齐 macOS 手感。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScrollOverscrollState {
    springs: [animation::SpringState; 2],
    hold_timers: [f32; 2],
    touched_this_frame: [bool; 2],
    rebounding: [bool; 2],
    last_abs_delta: [f32; 2],
    active: bool,
}

impl ScrollOverscrollState {
    #[inline]
    pub(crate) fn offset(&self) -> Vec2 {
        Vec2::new(self.springs[0].value, self.springs[1].value)
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub(crate) fn clear(&mut self) -> bool {
        let changed = self.active
            || self.springs[0].value != 0.0
            || self.springs[1].value != 0.0
            || self.springs[0].velocity != 0.0
            || self.springs[1].velocity != 0.0;
        *self = Self::default();
        changed
    }

    #[inline]
    pub(crate) fn clear_axis(&mut self, axis: ScrollAxis) -> bool {
        let idx = axis_index(axis);
        let changed = self.springs[idx].value != 0.0 || self.springs[idx].velocity != 0.0;
        self.springs[idx].snap_to(0.0);
        self.hold_timers[idx] = 0.0;
        self.touched_this_frame[idx] = false;
        self.rebounding[idx] = false;
        self.last_abs_delta[idx] = 0.0;
        self.refresh_active();
        changed
    }

    /// 滚动手势结束/取消（如触控板双指抬起）：立即清除保持期并启动回弹弹簧。
    pub(crate) fn release(&mut self) -> bool {
        let mut released_any = false;
        for idx in 0..2 {
            let had_hold = self.hold_timers[idx] > 0.0 || self.touched_this_frame[idx];
            self.hold_timers[idx] = 0.0;
            self.touched_this_frame[idx] = false;
            if self.springs[idx].is_active(0.0) {
                self.rebounding[idx] = true;
                released_any = true;
            } else if had_hold {
                released_any = true;
            }
        }
        self.refresh_active();
        released_any
    }

    /// 当用户向回反向滚动时，先消耗已有的过冲位移，返回剩余未消费增量及是否产生视觉变化。
    pub(crate) fn unwind_opposing(&mut self, delta: Vec2, allowed: [bool; 2]) -> (Vec2, bool) {
        let mut remaining = delta;
        let mut changed = false;
        for idx in 0..2 {
            if !allowed[idx] || !remaining[idx].is_finite() || remaining[idx].abs() <= f32::EPSILON
            {
                continue;
            }
            let current = self.springs[idx].value;
            if current.abs() <= f32::EPSILON {
                continue;
            }
            if current * remaining[idx] < 0.0 {
                let before = current;
                if remaining[idx].abs() >= current.abs() {
                    remaining[idx] += current;
                    self.springs[idx].snap_to(0.0);
                    self.hold_timers[idx] = 0.0;
                    self.touched_this_frame[idx] = false;
                    self.rebounding[idx] = false;
                    self.last_abs_delta[idx] = 0.0;
                } else {
                    self.springs[idx].snap_to(current + remaining[idx]);
                    self.hold_timers[idx] = SCROLL_OVERSCROLL_HOLD_SECONDS;
                    self.touched_this_frame[idx] = true;
                    self.rebounding[idx] = false;
                    self.last_abs_delta[idx] = remaining[idx].abs();
                    remaining[idx] = 0.0;
                }
                changed |= (self.springs[idx].value - before).abs() > f32::EPSILON;
            }
        }
        if changed {
            self.refresh_active();
        }
        (remaining, changed)
    }

    /// 在容器已抵达逻辑边界时施加触边橡皮筋阻尼位移；`Reduced` 预设下直接返回 `false`。
    pub(crate) fn apply_overflow(
        &mut self,
        delta: Vec2,
        allowed: [bool; 2],
        theme: crate::MotionTheme,
    ) -> bool {
        if theme.scroll_bounce_spring().is_none() {
            return self.clear();
        }
        let mut changed = false;
        for idx in 0..2 {
            if !allowed[idx] || !delta[idx].is_finite() || delta[idx].abs() <= f32::EPSILON {
                continue;
            }
            let abs_delta = delta[idx].abs();
            // 抬手后正在回弹时，忽略 macOS 紧随其后衰减的惯性尾帧（momentum tail），
            // 确保抬手即回弹而不被惯性尾帧卡住 ~1 秒；若用户再次放回手指大幅拉动则正常接住。
            if self.rebounding[idx] {
                let is_momentum_tail =
                    abs_delta <= self.last_abs_delta[idx] + 2.0 && abs_delta < 28.0;
                self.last_abs_delta[idx] = self.last_abs_delta[idx].min(abs_delta);
                if is_momentum_tail {
                    continue;
                }
                self.rebounding[idx] = false;
            }
            let current = self.springs[idx].value;
            // 位于边界静止态时忽略微弱的惯性尾帧噪点，避免回弹归零后被 `0.15px` 尾迹重新戳出。
            if current.abs() <= f32::EPSILON && abs_delta < SCROLL_OVERSCROLL_MIN_HOLD_DELTA {
                continue;
            }
            self.last_abs_delta[idx] = abs_delta;
            let next = rubber_band_overscroll(current, delta[idx], SCROLL_OVERSCROLL_MAX_PX);
            // 有效施压时即使已顶到饱和上限也无条件保活 hold_timers，并抵消可能残留的反向回弹速度，
            // 防止在尽头处弹簧提前回抽再被下一帧拉回造成 1~2px 快速抖动。
            if abs_delta >= SCROLL_OVERSCROLL_MIN_HOLD_DELTA || current.abs() <= f32::EPSILON {
                self.hold_timers[idx] = SCROLL_OVERSCROLL_HOLD_SECONDS;
                self.touched_this_frame[idx] = true;
            }
            if self.springs[idx].velocity * delta[idx] < 0.0 {
                self.springs[idx].velocity = 0.0;
            }
            if (next - current).abs() > f32::EPSILON {
                self.springs[idx].value = next;
                self.springs[idx].velocity = 0.0;
                changed = true;
            }
        }
        self.refresh_active();
        changed
    }

    /// 推进触边回弹弹簧；仅在视觉偏移实际改变时返回 `true`，收敛后立即清零并休眠。
    pub(crate) fn step(&mut self, delta_seconds: f32, theme: crate::MotionTheme) -> bool {
        if !self.active {
            return false;
        }
        let Some(spec) = theme.scroll_bounce_spring() else {
            return self.clear();
        };
        let dt = if delta_seconds.is_finite() {
            delta_seconds.clamp(0.0, animation::SPRING_MAX_DT)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return false;
        }
        let mut changed = false;
        let mut any_active = false;
        for idx in 0..2 {
            let before = self.springs[idx].value;
            let touched = std::mem::take(&mut self.touched_this_frame[idx]);
            if self.hold_timers[idx] > 0.0 {
                if !touched {
                    self.hold_timers[idx] = (self.hold_timers[idx] - dt).max(0.0);
                }
                any_active |=
                    self.springs[idx].is_active(0.0) || self.hold_timers[idx] > f32::EPSILON;
                continue;
            }
            if !self.springs[idx].is_active(0.0) {
                self.springs[idx].snap_to(0.0);
                self.rebounding[idx] = false;
                self.last_abs_delta[idx] = 0.0;
                continue;
            }
            let still_active = self.springs[idx].step(0.0, dt, spec, false);
            if !still_active {
                self.springs[idx].snap_to(0.0);
                self.rebounding[idx] = false;
                self.last_abs_delta[idx] = 0.0;
            } else {
                any_active = true;
            }
            changed |= (self.springs[idx].value - before).abs() > f32::EPSILON;
        }
        self.active = any_active;
        changed
    }

    fn refresh_active(&mut self) {
        self.active = (0..2).any(|idx| {
            self.springs[idx].is_active(0.0)
                || self.hold_timers[idx] > f32::EPSILON
                || self.touched_this_frame[idx]
        });
    }
}

#[inline]
fn axis_index(axis: ScrollAxis) -> usize {
    match axis {
        ScrollAxis::Horizontal => 0,
        ScrollAxis::Vertical => 1,
    }
}

#[inline]
fn rubber_band_overscroll(current: f32, delta: f32, max_overscroll: f32) -> f32 {
    if !current.is_finite() || !delta.is_finite() || max_overscroll <= f32::EPSILON {
        return 0.0;
    }
    if current * delta >= 0.0 {
        let ratio = (current.abs() / max_overscroll).clamp(0.0, 0.99);
        let resistance = SCROLL_OVERSCROLL_RESISTANCE * (1.0 - ratio).max(0.08);
        (current + delta * resistance).clamp(-max_overscroll, max_overscroll)
    } else {
        (current + delta).clamp(-max_overscroll, max_overscroll)
    }
}

/// 将滚动偏移按物理像素对齐（用于保证 CPU 命中与 GPU 槽位平移一致）。
#[inline]
pub(crate) fn snap_scroll_delta(offset: Vec2, device_scale: f32) -> Vec2 {
    if device_scale.is_finite() && device_scale > 0.0 {
        let inv = 1.0 / device_scale;
        Vec2::new(
            (-offset.x * device_scale).round() * inv,
            (-offset.y * device_scale).round() * inv,
        )
    } else {
        Vec2::new(-offset.x, -offset.y)
    }
}

/// 单个滚动条滑块的视觉与几何快照，用于校验零重编 GPU 平移资格。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollbarThumbSnapshot {
    pub origin: Vec2,
    pub size: Vec2,
    pub opacity: f32,
    pub hovered: bool,
    pub pressed: bool,
}

/// 滚动容器用于校验零重编 GPU Transform-Only 快路径的状态快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollTransformSnapshot {
    pub offset: Vec2,
    pub viewport: Rect,
    pub scroll_only_dirty: bool,
    pub vertical_thumb: Option<ScrollbarThumbSnapshot>,
    pub horizontal_thumb: Option<ScrollbarThumbSnapshot>,
}

impl ScrollbarState {
    pub(crate) fn thumb_snapshot(&self) -> Option<ScrollbarThumbSnapshot> {
        if !self.is_rendered() || self.opacity <= 0.005 {
            return None;
        }
        let thumb = self.widened_rect(self.axis, self.thumb?);
        Some(ScrollbarThumbSnapshot {
            origin: thumb.min,
            size: thumb.size(),
            opacity: self.opacity.clamp(0.0, 1.0),
            hovered: self.thumb_hovered,
            pressed: self.thumb_pressed,
        })
    }
}

/// 单轴归一化滚动模型，拥有最大可滚动距离和受限偏移。
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollMetrics {
    pub max_scroll: f32,
    pub offset: f32,
}

impl ScrollMetrics {
    /// 归一化最大距离并把偏移限制到可滚动范围，内容不足时归零。
    pub fn clamp_offset(&mut self) {
        self.max_scroll = metrics::extent(self.max_scroll);
        if !self.offset.is_finite() {
            self.offset = 0.0;
        }
        if self.max_scroll <= f32::EPSILON {
            self.offset = 0.0;
        } else {
            self.offset = self.offset.clamp(0.0, self.max_scroll);
        }
    }

    /// 设置绝对偏移，返回有效值是否改变。
    pub fn set_offset(&mut self, offset: f32) -> bool {
        let before = self.offset;
        self.offset = metrics::extent(offset);
        self.clamp_offset();
        (self.offset - before).abs() > f32::EPSILON
    }

    /// 设置归一化偏移，返回有效值是否改变。
    pub fn set_fraction(&mut self, fraction: f32) -> bool {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.set_offset(fraction * self.max_scroll)
    }
}

/// 滚动条按压的分类结果：拖动滑块或跳到轨道比例位置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollbarPress {
    Thumb,
    Track { fraction: f32 },
}

/// 单条滚动条的已排列轨道/滑块及瞬态悬停、拖动状态。
/// Panel 和 ScrollView 复用它；取消仅清理手势，不丢弃布局几何。
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarState {
    pub axis: ScrollAxis,
    pub track: Option<Rect>,
    pub thumb: Option<Rect>,
    /// 指针是否位于所属滚动容器内。
    /// 隐藏时保留几何，使指针进入后无需重新布局即可显示滚动条。
    pub container_hovered: bool,
    pub thumb_hovered: bool,
    pub thumb_pressed: bool,
    pub thumb_drag_anchor: f32,
    /// 平滑淡入/淡出透明度（0.0..=1.0），收敛到端点后不再请求重绘。
    pub opacity: f32,
    /// 悬停/拖动时的厚度放大系数（1.0..=1.45），沿垂直于滚动轴向视口内侧轻微加宽。
    pub width_factor: f32,
}

impl Default for ScrollbarState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollbarState {
    pub fn new() -> Self {
        Self {
            axis: ScrollAxis::Vertical,
            track: None,
            thumb: None,
            container_hovered: false,
            thumb_hovered: false,
            thumb_pressed: false,
            thumb_drag_anchor: 0.0,
            opacity: 0.0,
            width_factor: 1.0,
        }
    }

    /// 清空轨道几何与全部瞬态手势状态。
    pub fn reset(&mut self) {
        self.track = None;
        self.thumb = None;
        self.container_hovered = false;
        self.thumb_hovered = false;
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
        self.opacity = 0.0;
        self.width_factor = 1.0;
    }

    /// 清理瞬态指针状态，保留已布局轨道几何。
    pub fn cancel_interaction(&mut self) -> bool {
        let changed =
            self.thumb_hovered || self.thumb_pressed || self.thumb_drag_anchor.abs() > f32::EPSILON;
        self.thumb_hovered = false;
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
        changed
    }

    /// 从统一归一化滚动模型重新计算轨道与滑块几何。
    pub fn layout(
        &mut self,
        axis: ScrollAxis,
        track: Rect,
        viewport_extent: f32,
        content_extent: f32,
        metrics: ScrollMetrics,
        min_thumb_size: f32,
    ) -> bool {
        let track_extent = axis.extent(track);
        let viewport_extent = metrics::extent(viewport_extent);
        let content_extent = metrics::extent(content_extent);
        let min_thumb_size = metrics::extent(min_thumb_size);
        let ratio = if content_extent <= f32::EPSILON {
            1.0
        } else {
            (viewport_extent / content_extent.max(viewport_extent)).clamp(0.0, 1.0)
        };
        let mut thumb_extent = track_extent * ratio;
        thumb_extent = thumb_extent.max(min_thumb_size).min(track_extent);
        let thumb_range = (track_extent - thumb_extent).max(0.0);
        let fraction = if metrics.max_scroll > f32::EPSILON {
            metrics.offset / metrics.max_scroll
        } else {
            0.0
        };
        let thumb_start = axis.start(track) + thumb_range * fraction.clamp(0.0, 1.0);
        let thumb = axis.thumb_rect(track, thumb_start, thumb_extent);
        let changed = self.axis != axis || self.track != Some(track) || self.thumb != Some(thumb);
        self.axis = axis;
        self.track = Some(track);
        self.thumb = Some(thumb);
        changed
    }

    /// 隐藏滚动条，返回可见或瞬态状态是否改变。
    pub fn hide(&mut self) -> bool {
        let changed = self.track.is_some()
            || self.thumb.is_some()
            || self.thumb_hovered
            || self.thumb_pressed
            || self.thumb_drag_anchor.abs() > f32::EPSILON;
        let container_hovered = self.container_hovered;
        self.reset();
        self.container_hovered = container_hovered;
        changed
    }

    /// 按已排列轨道和滑块更新悬停，返回视觉状态是否变化。
    /// 返回包含悬停加宽后的当前滑块矩形，用于一致的绘制裁剪与指针命中。
    pub fn effective_thumb(&self) -> Option<Rect> {
        self.thumb.map(|thumb| self.widened_rect(self.axis, thumb))
    }

    pub fn update_hover(&mut self, position: Vec2) -> bool {
        let hovered = self
            .effective_thumb()
            .map(|thumb| rect_contains(thumb, position))
            .unwrap_or(false);
        let changed = hovered != self.thumb_hovered;
        self.thumb_hovered = hovered;
        changed
    }

    /// 更新所属滚动容器的悬停状态。参考 VS Code 的行为：
    /// 指针进入可滚动容器前隐藏滚动条，但活动拖动期间保持可见。
    pub fn set_container_hovered(&mut self, hovered: bool) -> bool {
        let changed = hovered != self.container_hovered;
        self.container_hovered = hovered;
        changed
    }

    pub fn is_visible(&self) -> bool {
        self.track.is_some() && (self.container_hovered || self.thumb_pressed)
    }

    pub fn target_opacity(&self) -> f32 {
        if self.is_visible() { 1.0 } else { 0.0 }
    }

    pub fn target_width_factor(&self) -> f32 {
        if self.thumb_hovered || self.thumb_pressed {
            1.45
        } else {
            1.0
        }
    }

    /// 滚动条在视觉过渡期间仍需要渲染（包含淡出尾帧）。
    pub fn is_rendered(&self) -> bool {
        self.track.is_some() && (self.is_visible() || self.opacity > 0.005)
    }

    /// 是否正在进行淡入/淡出或悬停加宽过渡；收敛到端点后返回 `false` 以保持 0% 空闲重绘。
    pub fn is_animating(&self) -> bool {
        self.track.is_some()
            && ((self.opacity - self.target_opacity()).abs() > 0.005
                || (self.width_factor - self.target_width_factor()).abs() > 0.005)
    }

    /// 推进滚动条透明度与悬停加宽过渡；有实际数值变化时返回 `true`。
    pub fn step_visual_state(&mut self, delta_seconds: f32) -> bool {
        let dt = if delta_seconds.is_finite() {
            delta_seconds.clamp(0.0, 0.1)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return false;
        }
        let prev_opacity = self.opacity;
        let prev_width = self.width_factor;

        let target_op = self.target_opacity();
        let op_speed = if target_op > self.opacity {
            1.0 / 0.14
        } else {
            1.0 / 0.18
        };
        self.opacity = approach(self.opacity, target_op, op_speed * dt, 0.005);

        let target_w = self.target_width_factor();
        let w_speed = 0.45 / 0.12;
        self.width_factor = approach(self.width_factor, target_w, w_speed * dt, 0.005);

        (self.opacity - prev_opacity).abs() > f32::EPSILON
            || (self.width_factor - prev_width).abs() > f32::EPSILON
    }

    /// 按当前加宽系数向视口内侧（固定远端边缘）扩展滚动条矩形。
    pub fn widened_rect(&self, axis: ScrollAxis, rect: Rect) -> Rect {
        if self.width_factor <= 1.005 {
            return rect;
        }
        match axis {
            ScrollAxis::Vertical => {
                let extra = rect.width().max(0.0) * (self.width_factor - 1.0);
                Rect::from_min_max(Vec2::new(rect.min.x - extra, rect.min.y), rect.max)
            }
            ScrollAxis::Horizontal => {
                let extra = rect.height().max(0.0) * (self.width_factor - 1.0);
                Rect::from_min_max(Vec2::new(rect.min.x, rect.min.y - extra), rect.max)
            }
        }
    }

    /// 可见滚动条外观是否应优先于其下方绘制的可滚动后代命中。
    pub fn captures_pointer_at(&self, position: Vec2) -> bool {
        self.is_visible()
            && (self
                .track
                .map(|track| rect_contains(track, position))
                .unwrap_or(false)
                || self
                    .effective_thumb()
                    .map(|thumb| rect_contains(thumb, position))
                    .unwrap_or(false))
    }

    /// 开始滑块拖动，或返回点击轨道对应的归一化目标位置。
    pub fn pointer_down(&mut self, axis: ScrollAxis, position: Vec2) -> Option<ScrollbarPress> {
        let (track, thumb) = (self.track?, self.thumb?);
        let hit_thumb = self.widened_rect(axis, thumb);
        if rect_contains(hit_thumb, position) {
            self.thumb_pressed = true;
            self.thumb_hovered = true;
            self.thumb_drag_anchor = axis.coordinate(position) - axis.start(thumb);
            return Some(ScrollbarPress::Thumb);
        }
        if !rect_contains(track, position) {
            return None;
        }

        let track_extent = axis.extent(track);
        let thumb_extent = axis.extent(thumb);
        let thumb_range = (track_extent - thumb_extent).max(0.0);
        let target = (axis.coordinate(position) - axis.start(track) - thumb_extent * 0.5)
            .clamp(0.0, thumb_range);
        let fraction = if thumb_range > 0.0 {
            target / thumb_range
        } else {
            0.0
        };
        self.thumb_pressed = true;
        self.thumb_hovered = true;
        self.thumb_drag_anchor = thumb_extent * 0.5;
        Some(ScrollbarPress::Track { fraction })
    }

    /// 轨道按压导致立即重新布局后，刷新拖动锚点。
    pub fn refresh_drag_anchor(&mut self, axis: ScrollAxis, position: Vec2) {
        if let Some(thumb) = self.thumb {
            self.thumb_drag_anchor = axis.coordinate(position) - axis.start(thumb);
        }
    }

    /// 返回活动滑块拖动对应的归一化偏移。
    pub fn drag_fraction(&self, axis: ScrollAxis, position: Vec2) -> Option<f32> {
        if !self.thumb_pressed {
            return None;
        }
        let (track, thumb) = (self.track?, self.thumb?);
        let thumb_range = (axis.extent(track) - axis.extent(thumb)).max(0.0);
        if thumb_range <= f32::EPSILON {
            return Some(0.0);
        }
        let target = (axis.coordinate(position) - self.thumb_drag_anchor - axis.start(track))
            .clamp(0.0, thumb_range);
        Some(target / thumb_range)
    }

    /// 结束滑块按压/拖动，并按释放位置更新悬停。
    pub fn pointer_up(&mut self, position: Vec2) -> bool {
        if !self.thumb_pressed {
            return false;
        }
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
        self.update_hover(position);
        true
    }
}

fn approach(current: f32, target: f32, max_delta: f32, snap_epsilon: f32) -> f32 {
    let diff = target - current;
    if diff.abs() <= max_delta || diff.abs() <= snap_epsilon {
        target
    } else {
        current + diff.signum() * max_delta
    }
}

impl ScrollAxis {
    fn coordinate(self, position: Vec2) -> f32 {
        match self {
            Self::Vertical => position.y,
            Self::Horizontal => position.x,
        }
    }

    fn start(self, rect: Rect) -> f32 {
        self.coordinate(rect.min)
    }

    fn extent(self, rect: Rect) -> f32 {
        match self {
            Self::Vertical => rect.height().max(0.0),
            Self::Horizontal => rect.width().max(0.0),
        }
    }

    fn thumb_rect(self, track: Rect, start: f32, extent: f32) -> Rect {
        match self {
            Self::Vertical => Rect::from_min_max(
                Vec2::new(track.min.x, start),
                Vec2::new(track.max.x, start + extent),
            ),
            Self::Horizontal => Rect::from_min_max(
                Vec2::new(start, track.min.y),
                Vec2::new(start + extent, track.max.y),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_interaction_preserves_geometry_and_clears_transient_state() {
        let track = Rect::from_min_max(math::Vec2::ZERO, math::Vec2::new(10.0, 100.0));
        let thumb = Rect::from_min_max(math::Vec2::ZERO, math::Vec2::new(10.0, 20.0));
        let mut state = ScrollbarState {
            axis: ScrollAxis::Vertical,
            track: Some(track),
            thumb: Some(thumb),
            container_hovered: false,
            thumb_hovered: true,
            thumb_pressed: true,
            thumb_drag_anchor: 4.0,
            opacity: 0.0,
            width_factor: 1.0,
        };

        assert!(state.cancel_interaction());
        assert_eq!(state.track, Some(track));
        assert_eq!(state.thumb, Some(thumb));
        assert!(!state.thumb_hovered);
        assert!(!state.thumb_pressed);
        assert_eq!(state.thumb_drag_anchor, 0.0);
        assert!(!state.cancel_interaction());
    }

    #[test]
    fn scrollbar_visibility_follows_container_hover_but_preserves_active_drag() {
        let mut state = ScrollbarState::new();
        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(!state.is_visible());
        assert!(state.set_container_hovered(true));
        assert!(state.is_visible());
        state.pointer_down(ScrollAxis::Vertical, Vec2::new(4.0, 10.0));
        assert!(state.set_container_hovered(false));
        assert!(state.is_visible());
        state.pointer_up(Vec2::new(40.0, 40.0));
        assert!(!state.is_visible());
    }

    #[test]
    fn hiding_geometry_preserves_container_hover_for_the_next_layout() {
        let mut state = ScrollbarState::new();
        state.set_container_hovered(true);
        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );

        assert!(state.hide());
        assert!(state.container_hovered);
        assert!(!state.is_visible());

        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(state.is_visible());
    }

    #[test]
    fn visible_track_captures_pointer_before_scrollable_content() {
        let mut state = ScrollbarState::new();
        let track = Rect::from_min_max(Vec2::new(92.0, 0.0), Vec2::new(100.0, 100.0));
        state.layout(
            ScrollAxis::Vertical,
            track,
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(!state.captures_pointer_at(Vec2::new(96.0, 20.0)));
        state.set_container_hovered(true);
        assert!(state.captures_pointer_at(Vec2::new(96.0, 20.0)));
        assert!(!state.captures_pointer_at(Vec2::new(80.0, 20.0)));
    }

    #[test]
    fn shared_scrollbar_math_handles_track_press_drag_and_release() {
        let track = Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 100.0));
        let mut state = ScrollbarState::new();
        assert!(state.layout(
            ScrollAxis::Vertical,
            track,
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        ));
        assert_eq!(state.thumb.unwrap().height(), 25.0);
        assert_eq!(
            state.pointer_down(ScrollAxis::Vertical, Vec2::new(5.0, 80.0)),
            Some(ScrollbarPress::Track { fraction: 0.9 })
        );
        assert_eq!(
            state.drag_fraction(ScrollAxis::Vertical, Vec2::new(5.0, 50.0)),
            Some(0.5)
        );
        assert!(state.pointer_up(Vec2::new(50.0, 50.0)));
        assert!(!state.thumb_pressed);
        assert!(!state.thumb_hovered);
    }

    #[test]
    fn invalid_scroll_values_are_normalized_before_geometry() {
        let mut metrics = ScrollMetrics {
            max_scroll: f32::NAN,
            offset: f32::INFINITY,
        };
        metrics.clamp_offset();
        assert_eq!(metrics.max_scroll, 0.0);
        assert_eq!(metrics.offset, 0.0);
        assert!(!metrics.set_fraction(f32::NAN));

        let mut scrollbar = ScrollbarState::new();
        scrollbar.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            f32::NAN,
            f32::INFINITY,
            metrics,
            f32::NAN,
        );
        let thumb = scrollbar.thumb.expect("thumb is laid out");
        assert!(thumb.height().is_finite());
        assert!(thumb.height() >= 0.0);
    }

    #[test]
    fn scrollbar_fade_and_hover_widen_settle_cleanly() {
        let mut state = ScrollbarState::new();
        let track = Rect::from_min_max(Vec2::new(92.0, 0.0), Vec2::new(100.0, 100.0));
        state.layout(
            ScrollAxis::Vertical,
            track,
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(!state.is_animating());
        assert!(!state.is_rendered());

        // Hover container -> fades in and settles at 1.0
        state.set_container_hovered(true);
        assert!(state.is_animating());
        for _ in 0..20 {
            state.step_visual_state(0.016);
        }
        assert_eq!(state.opacity, 1.0);
        assert!(!state.is_animating());

        // Hover thumb -> widens smoothly and settles at 1.45
        state.update_hover(Vec2::new(96.0, 10.0));
        assert!(state.is_animating());
        for _ in 0..20 {
            state.step_visual_state(0.016);
        }
        assert_eq!(state.width_factor, 1.45);
        assert!(!state.is_animating());
        let widened = state.widened_rect(ScrollAxis::Vertical, state.thumb.unwrap());
        assert!(widened.width() > state.thumb.unwrap().width());
        assert_eq!(widened.max.x, state.thumb.unwrap().max.x);
        // Widened inner edge stays hovered and captures pointer without flicker
        let widened_edge = Vec2::new(widened.min.x + 0.5, 10.0);
        assert!(!rect_contains(state.thumb.unwrap(), widened_edge));
        assert!(state.captures_pointer_at(widened_edge));
        assert!(!state.update_hover(widened_edge));
        assert!(state.thumb_hovered);

        // Leave container -> fades out to exact 0.0 and stops requesting frames
        state.update_hover(Vec2::new(10.0, 10.0));
        state.set_container_hovered(false);
        assert!(state.is_animating());
        for _ in 0..30 {
            state.step_visual_state(0.016);
        }
        assert_eq!(state.opacity, 0.0);
        assert_eq!(state.width_factor, 1.0);
        assert!(!state.is_animating());
        assert!(!state.is_rendered());
    }

    #[test]
    fn overscroll_tool_preset_settles_without_overshoot() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::tool();
        assert!(overscroll.apply_overflow(Vec2::new(0.0, 60.0), [false, true], theme));
        assert!(overscroll.is_active());

        let mut peak = 0.0_f32;
        let mut min_after_peak = f32::INFINITY;
        for _ in 0..100 {
            overscroll.step(1.0 / 60.0, theme);
            let y = overscroll.offset().y;
            if y >= peak {
                peak = y;
            } else {
                min_after_peak = min_after_peak.min(y);
            }
        }
        assert!(peak > 0.0 && peak <= SCROLL_OVERSCROLL_MAX_PX);
        assert!(
            min_after_peak >= 0.0,
            "Tool preset must settle without overshoot, got min_after_peak={min_after_peak}"
        );
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());
    }

    #[test]
    fn overscroll_expressive_preset_rebounds_with_elastic_overshoot_and_settles() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::expressive();
        assert!(overscroll.apply_overflow(Vec2::new(0.0, 90.0), [false, true], theme));

        let mut peak = 0.0_f32;
        let mut min_y = f32::INFINITY;
        for _ in 0..140 {
            overscroll.step(1.0 / 60.0, theme);
            let y = overscroll.offset().y;
            peak = peak.max(y);
            min_y = min_y.min(y);
        }
        assert!(peak > 0.0 && peak <= SCROLL_OVERSCROLL_MAX_PX);
        assert!(
            min_y < -0.5,
            "Expressive preset should show subtle elastic overshoot, got min_y={min_y}"
        );
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());
    }

    #[test]
    fn overscroll_reduced_preset_clamps_immediately_and_cancels_active_bounce() {
        let mut overscroll = ScrollOverscrollState::default();
        let reduced = crate::MotionTheme::reduced();
        assert!(!overscroll.apply_overflow(Vec2::new(0.0, 60.0), [false, true], reduced));
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());

        // Switching to Reduced mid-bounce snaps straight back to zero and stops.
        assert!(overscroll.apply_overflow(
            Vec2::new(0.0, 60.0),
            [false, true],
            crate::MotionTheme::expressive()
        ));
        overscroll.step(1.0 / 60.0, crate::MotionTheme::expressive());
        assert!(overscroll.is_active());
        assert!(overscroll.step(1.0 / 60.0, reduced));
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());
    }

    #[test]
    fn overscroll_unwind_opposing_consumes_bounce_before_scrolling() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::tool();
        assert!(overscroll.apply_overflow(Vec2::new(0.0, 40.0), [false, true], theme));
        let pulled = overscroll.offset().y;
        assert!((pulled - 22.0).abs() < 1.0e-4);
        let (remaining, changed) =
            overscroll.unwind_opposing(Vec2::new(0.0, -10.0), [false, true]);
        assert!(changed);
        assert_eq!(remaining.y, 0.0);
        assert!((overscroll.offset().y - (pulled - 10.0)).abs() < 1.0e-4);

        let (remaining2, changed2) =
            overscroll.unwind_opposing(Vec2::new(0.0, -50.0), [false, true]);
        assert!(changed2);
        assert_eq!(overscroll.offset().y, 0.0);
        assert!((remaining2.y + (50.0 - (pulled - 10.0))).abs() < 1.0e-3);
        assert!(!overscroll.is_active());
    }

    #[test]
    fn overscroll_hard_pull_at_limit_is_strictly_monotonic_without_jitter() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::expressive();
        let mut prev = 0.0_f32;
        // Simulate sustained hard pulling past the bottom edge with both trackpad
        // cadence and discrete wheel gaps (including staying pinned at 64.0px).
        for frame in 0..90 {
            if frame % 4 == 0 {
                overscroll.apply_overflow(Vec2::new(0.0, 60.0), [false, true], theme);
            }
            overscroll.step(1.0 / 60.0, theme);
            let cur = overscroll.offset().y;
            assert!(
                cur >= prev - 1.0e-4,
                "overscroll must never jitter backward while pulling hard: frame={frame}, prev={prev}, cur={cur}"
            );
            assert!(cur <= SCROLL_OVERSCROLL_MAX_PX);
            prev = cur;
        }
        assert_eq!(prev, SCROLL_OVERSCROLL_MAX_PX);

        // Releasing must settle cleanly to zero with zero lingering activity.
        for _ in 0..160 {
            overscroll.step(1.0 / 60.0, theme);
        }
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());
    }

    #[test]
    fn overscroll_catching_rebound_mid_air_never_jumps_backward() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::tool();
        overscroll.apply_overflow(Vec2::new(0.0, 200.0), [false, true], theme);
        for _ in 0..10 {
            overscroll.step(1.0 / 60.0, theme);
        }
        // Hold timer expired and spring is actively rebounding back toward 0.
        let mid_rebound = overscroll.offset().y;
        assert!(mid_rebound > 5.0 && mid_rebound < SCROLL_OVERSCROLL_MAX_PX);
        // Catch it mid-air with a small downward pull.
        overscroll.apply_overflow(Vec2::new(0.0, 20.0), [false, true], theme);
        overscroll.step(1.0 / 60.0, theme);
        assert!(
            overscroll.offset().y > mid_rebound,
            "catching a rebounding spring must continue forward without dipping: mid={mid_rebound}, after={}",
            overscroll.offset().y
        );
    }

    #[test]
    fn overscroll_release_rebounds_immediately_ignoring_macos_momentum_tail() {
        let mut overscroll = ScrollOverscrollState::default();
        let theme = crate::MotionTheme::tool();
        // Pull hard to the bottom edge.
        for _ in 0..8 {
            overscroll.apply_overflow(Vec2::new(0.0, 25.0), [false, true], theme);
            overscroll.step(1.0 / 60.0, theme);
        }
        let peak = overscroll.offset().y;
        assert!(peak > 50.0);

        // User lifts fingers: TouchPhase::Ended triggers release().
        assert!(overscroll.release());
        // First step after lift MUST rebound immediately (no 1-second wait).
        overscroll.step(1.0 / 60.0, theme);
        let after_lift = overscroll.offset().y;
        assert!(
            after_lift < peak - 1.0,
            "rebound must start on the very first frame after release: peak={peak}, after_lift={after_lift}"
        );

        // macOS emits ~0.8s of decaying momentum ticks right after TouchPhase::Ended.
        let mut prev = after_lift;
        for i in 0..60 {
            let momentum = (12.0 * 0.88_f32.powi(i)).max(0.15);
            overscroll.apply_overflow(Vec2::new(0.0, momentum), [false, true], theme);
            overscroll.step(1.0 / 60.0, theme);
            let cur = overscroll.offset().y;
            assert!(
                cur <= prev + 1.0e-4,
                "momentum tail must not stall or push back out during rebound: i={i}, prev={prev}, cur={cur}"
            );
            prev = cur;
        }
        assert_eq!(overscroll.offset(), Vec2::ZERO);
        assert!(!overscroll.is_active());
    }
}
