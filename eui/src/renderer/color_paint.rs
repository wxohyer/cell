use super::*;

fn color_paint_rect_valid(rect: Rect) -> bool {
    [
        rect.min.x,
        rect.min.y,
        rect.max.x,
        rect.max.y,
        rect.width(),
        rect.height(),
    ]
    .into_iter()
    .all(f32::is_finite)
        && rect.width() > 0.0
        && rect.height() > 0.0
}

const COLOR_PAINT_CONTOUR_MAX: usize = 36;

struct ColorPaintContour {
    points: [Vec2; COLOR_PAINT_CONTOUR_MAX],
    len: usize,
}

impl ColorPaintContour {
    #[inline]
    fn as_slice(&self) -> &[Vec2] {
        &self.points[..self.len]
    }
}

fn color_paint_contour(rect: Rect, radius: f32) -> ColorPaintContour {
    let radius = radius
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    let mut points = [Vec2::ZERO; COLOR_PAINT_CONTOUR_MAX];
    if radius == 0.0 {
        let corners = rect.corners();
        points[..4].copy_from_slice(&corners);
        return ColorPaintContour { points, len: 4 };
    }
    let corners = [
        (
            Vec2::new(rect.min.x + radius, rect.min.y + radius),
            std::f32::consts::PI,
        ),
        (
            Vec2::new(rect.max.x - radius, rect.min.y + radius),
            std::f32::consts::PI * 1.5,
        ),
        (Vec2::new(rect.max.x - radius, rect.max.y - radius), 0.0),
        (
            Vec2::new(rect.min.x + radius, rect.max.y - radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    let mut len = 0;
    for (center, start) in corners {
        for segment in 0..=8 {
            let angle = start + segment as f32 * (std::f32::consts::FRAC_PI_2 / 8.0);
            let (sin, cos) = angle.sin_cos();
            points[len] = center + Vec2::new(cos, sin) * radius;
            len += 1;
        }
    }
    ColorPaintContour { points, len }
}

fn color_paint_rgba(color: Color32) -> [f32; 4] {
    color.to_rgba().map(|channel| channel as f32 / 255.0)
}

fn color_paint_premultiplied(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = color_paint_rgba(color);
    [r * a, g * a, b * a, a]
}

fn color_paint_offset(point: Vec2, direction: Vec2, center: Vec2, extent: f32) -> f32 {
    let delta = point - center;
    0.5 + (delta.x * direction.x + delta.y * direction.y) / extent
}

fn color_paint_clip_into(
    contour: &[Vec2],
    output: &mut Vec<Vec2>,
    direction: Vec2,
    center: Vec2,
    extent: f32,
    boundary: f32,
    keep_upper: bool,
) {
    output.clear();
    let Some(mut previous) = contour.last().copied() else {
        return;
    };
    let mut previous_offset = color_paint_offset(previous, direction, center, extent);
    let mut previous_inside = if keep_upper {
        previous_offset >= boundary
    } else {
        previous_offset <= boundary
    };
    for &current in contour {
        let current_offset = color_paint_offset(current, direction, center, extent);
        let current_inside = if keep_upper {
            current_offset >= boundary
        } else {
            current_offset <= boundary
        };
        if current_inside != previous_inside {
            let t =
                ((boundary - previous_offset) / (current_offset - previous_offset)).clamp(0.0, 1.0);
            output.push(previous + (current - previous) * t);
        }
        if current_inside {
            output.push(current);
        }
        previous = current;
        previous_offset = current_offset;
        previous_inside = current_inside;
    }
}

impl<'a> Renderer<'a> {
    pub(super) fn push_gradient_quad(
        &mut self,
        rect: Rect,
        mode: f32,
        data: [f32; 4],
        uv_min: Vec2,
        uv_max: Vec2,
    ) {
        let clip = self.current_clip();
        self.builder.add_quad_with_attributes(
            rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, 255),
            uv_min,
            uv_max,
            mode,
            data,
            clip,
        );
    }

    /// 绘制 HSV 明度/饱和度色板的矩形版本。
    pub fn draw_color_picker_palette(&mut self, rect: Rect, hue: f32, alpha: f32) {
        self.push_gradient_quad(
            rect,
            2.0,
            [hue, alpha, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制圆角 HSV 色板；轮廓开销固定，不随色板尺寸增长。
    pub fn draw_color_picker_palette_rounded(
        &mut self,
        rect: Rect,
        hue: f32,
        alpha: f32,
        radius: f32,
    ) {
        self.draw_color_picker_shape(rect, radius, 2.0, [hue, alpha, 0.0, 0.0]);
    }

    /// 绘制无圆角色相条，沿用当前裁剪。
    pub fn draw_color_picker_hue_bar(&mut self, rect: Rect, alpha: f32) {
        self.push_gradient_quad(
            rect,
            3.0,
            [alpha, 0.0, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制指定圆角的色相条。
    pub fn draw_color_picker_hue_bar_rounded(&mut self, rect: Rect, alpha: f32, radius: f32) {
        self.draw_color_picker_shape(rect, radius, 3.0, [alpha, 0.0, 0.0, 0.0]);
    }

    /// 绘制透明度渐变条的矩形版本。
    pub fn draw_color_picker_alpha_bar(
        &mut self,
        rect: Rect,
        hue: f32,
        saturation: f32,
        value: f32,
    ) {
        self.push_gradient_quad(
            rect,
            4.0,
            [hue, saturation, value, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制圆角透明度渐变条并保持目标颜色的 sRGB 语义。
    pub fn draw_color_picker_alpha_bar_rounded(
        &mut self,
        rect: Rect,
        hue: f32,
        saturation: f32,
        value: f32,
        radius: f32,
    ) {
        self.draw_color_picker_shape(rect, radius, 4.0, [hue, saturation, value, 0.0]);
    }

    pub(super) fn draw_color_picker_shape(
        &mut self,
        rect: Rect,
        radius: f32,
        mode: f32,
        data: [f32; 4],
    ) {
        if !color_paint_rect_valid(rect)
            || !radius.is_finite()
            || data.iter().any(|value| !value.is_finite())
            || !self.is_rect_visible(rect)
        {
            return;
        }
        if radius <= 0.0 {
            self.push_gradient_quad(rect, mode, data, Vec2::ZERO, Vec2::splat(1.0));
            return;
        }
        let contour = color_paint_contour(rect, radius);
        let mut vertices =
            [cell_graphics::Vertex::new(Vec2::ZERO, Color32::white()); COLOR_PAINT_CONTOUR_MAX];
        for (dst, &position) in vertices.iter_mut().zip(contour.as_slice().iter()) {
            *dst = cell_graphics::Vertex::new(position, Color32::white())
                .with_uv(Vec2::new(
                    (position.x - rect.min.x) / rect.width(),
                    (position.y - rect.min.y) / rect.height(),
                ))
                .with_mode(mode)
                .with_data(data);
        }
        self.builder
            .add_convex_polygon_with_attributes(&vertices[..contour.len], self.current_clip());
    }

    /// 程序化棋盘格：用一个四边形绘制全部格子。
    pub fn draw_color_picker_checkerboard(
        &mut self,
        rect: Rect,
        size: f32,
        light: Color32,
        dark: Color32,
    ) {
        self.draw_color_picker_checkerboard_rounded(rect, size, light, dark, 0.0);
    }

    /// 绘制指定圆角的程序化棋盘格，不按单元格扩张几何。
    pub fn draw_color_picker_checkerboard_rounded(
        &mut self,
        rect: Rect,
        size: f32,
        light: Color32,
        dark: Color32,
        radius: f32,
    ) {
        if !color_paint_rect_valid(rect)
            || !size.is_finite()
            || size <= 0.0
            || !radius.is_finite()
            || !self.is_rect_visible(rect)
        {
            return;
        }
        let uv_max = Vec2::new(rect.width() / size, rect.height() / size);
        if !uv_max.x.is_finite() || !uv_max.y.is_finite() {
            return;
        }
        // 顶点颜色由渲染适配器解码；浮点数据中的第二种棋盘色
        // 必须使用相同的线性表示。
        let [r, g, b, a] = dark.to_rgba();
        let data = [
            math::linear_f32_from_gamma_u8(r),
            math::linear_f32_from_gamma_u8(g),
            math::linear_f32_from_gamma_u8(b),
            a as f32 / 255.0,
        ];
        let clip = self.current_clip();
        if radius <= 0.0 {
            self.builder.add_quad_with_attributes(
                rect,
                light,
                Vec2::ZERO,
                uv_max,
                COLOR_CHECKERBOARD_MODE,
                data,
                clip,
            );
            return;
        }
        let contour = color_paint_contour(rect, radius);
        let mut vertices = [cell_graphics::Vertex::new(Vec2::ZERO, light); COLOR_PAINT_CONTOUR_MAX];
        for (dst, &position) in vertices.iter_mut().zip(contour.as_slice().iter()) {
            *dst = cell_graphics::Vertex::new(position, light)
                .with_uv((position - rect.min) / size)
                .with_mode(COLOR_CHECKERBOARD_MODE)
                .with_data(data);
        }
        self.builder
            .add_convex_polygon_with_attributes(&vertices[..contour.len], clip);
    }

    /// 在预乘 sRGB 空间中按精确分段插值绘制最多 16 个已排序色标。
    /// CSS 角度以 90 度表示从左到右；色标或几何非法时整体拒绝，不产生部分绘制。
    pub fn draw_color_picker_gradient(&mut self, rect: Rect, stops: &[(f32, Color32)], angle: f32) {
        self.draw_color_picker_gradient_rounded(rect, stops, angle, 0.0);
    }

    /// 按有界色标绘制圆角线性渐变；输入校验失败时不追加几何。
    pub fn draw_color_picker_gradient_rounded(
        &mut self,
        rect: Rect,
        stops: &[(f32, Color32)],
        angle: f32,
        radius: f32,
    ) {
        self.draw_linear_gradient_rounded(rect, stops, angle, radius);
    }

    /// 按已排序色标绘制通用圆角线性渐变，复用颜色面板的既有几何与颜色插值。
    ///
    /// CSS 角度 90 度表示从左到右，最多 16 个色标；非法输入整体拒绝。
    /// 圆角沿用现有轮廓采样渐变，未新增解析 AA；裁剪与颜色面板绘制保持兼容。
    pub fn draw_linear_gradient_rounded(
        &mut self,
        rect: Rect,
        stops: &[(f32, Color32)],
        angle: f32,
        radius: f32,
    ) {
        if !color_paint_rect_valid(rect)
            || !angle.is_finite()
            || !radius.is_finite()
            || stops.is_empty()
            || stops.len() > COLOR_GRADIENT_MAX_STOPS
            || stops
                .iter()
                .any(|(offset, _)| !offset.is_finite() || !(0.0..=1.0).contains(offset))
            || stops.windows(2).any(|pair| pair[0].0 > pair[1].0)
            || !self.is_rect_visible(rect)
        {
            return;
        }
        let radians = angle.rem_euclid(360.0).to_radians();
        let (x, y) = radians.sin_cos();
        let direction = Vec2::new(
            if x.abs() < 1.0e-6 { 0.0 } else { x },
            if y.abs() < 1.0e-6 { 0.0 } else { -y },
        );
        let extent = direction.x.abs() * rect.width() + direction.y.abs() * rect.height();
        if !extent.is_finite() || extent <= 0.0 {
            return;
        }
        let center = rect.min + rect.size() * 0.5;
        let contour = color_paint_contour(rect, radius);
        let scratch_cap = contour.len + 4;
        let mut poly_upper = Vec::with_capacity(scratch_cap);
        let mut poly_band = Vec::with_capacity(scratch_cap);
        let mut vertices = Vec::with_capacity(scratch_cap);
        let mut previous = (0.0, stops[0].1);
        for current in stops
            .iter()
            .copied()
            .chain(std::iter::once((1.0, stops[stops.len() - 1].1)))
        {
            if current.0 > previous.0 {
                color_paint_clip_into(
                    contour.as_slice(),
                    &mut poly_upper,
                    direction,
                    center,
                    extent,
                    previous.0,
                    true,
                );
                color_paint_clip_into(
                    &poly_upper,
                    &mut poly_band,
                    direction,
                    center,
                    extent,
                    current.0,
                    false,
                );
                let start = color_paint_premultiplied(previous.1);
                let end = color_paint_premultiplied(current.1);
                vertices.clear();
                vertices.extend(poly_band.iter().copied().map(|position| {
                    let offset = color_paint_offset(position, direction, center, extent);
                    let t = ((offset - previous.0) / (current.0 - previous.0)).clamp(0.0, 1.0);
                    let data =
                        std::array::from_fn(|index| start[index] + (end[index] - start[index]) * t);
                    cell_graphics::Vertex::new(position, Color32::white())
                        .with_mode(COLOR_LINEAR_GRADIENT_MODE)
                        .with_data(data)
                }));
                self.builder
                    .add_convex_polygon_with_attributes(&vertices, self.current_clip());
            }
            previous = current;
        }
    }

    /// 在逻辑矩形内按显式 UV 和 tint 提交图片四边形。
    pub fn draw_image_quad(&mut self, rect: Rect, uv_min: Vec2, uv_max: Vec2, tint: Color32) {
        let clip = self.current_clip();
        self.builder
            .add_quad_with_attributes(rect, tint, uv_min, uv_max, IMAGE_MODE, [0.0; 4], clip);
    }

    #[allow(clippy::too_many_arguments)]
    /// 按源像素边框拆分九宫格，保留角和边框比例后绘制到目标矩形。
    pub fn draw_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        tint: Color32,
        flip_x: bool,
        flip_y: bool,
    ) {
        self.draw_nine_slice_mode(
            rect, info, slice, tint, flip_x, flip_y, IMAGE_MODE, [0.0; 4],
        );
    }

    /// 以距离场填充模式绘制九宫格背景。
    pub fn draw_sdf_fill_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        color: Color32,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            color,
            false,
            false,
            SDF_FILL_MODE,
            [distance_range.max(1.0e-3), 0.0, 0.0, 0.0],
        );
    }

    /// 以距离场描边模式绘制九宫格边框。
    pub fn draw_sdf_stroke_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        stroke: Stroke,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            stroke.color,
            false,
            false,
            SDF_STROKE_MODE,
            [distance_range.max(1.0e-3), stroke.width.max(0.0), 0.0, 0.0],
        );
    }

    /// 以距离场发光模式绘制九宫格外观。
    pub fn draw_sdf_glow_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        width: f32,
        color: Color32,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            color,
            false,
            false,
            SDF_GLOW_MODE,
            [distance_range.max(1.0e-3), width.max(0.0), 0.0, 0.0],
        );
    }

    /// 将两个解析圆盘绘制为平滑最小值合并的 SDF 场。
    /// 四边形仅给出保守包围范围，片元着色器在局部像素空间计算并集。
    pub fn draw_sdf_fusion(
        &mut self,
        source: Vec2,
        target: Vec2,
        source_radius: f32,
        target_radius: f32,
        softness: f32,
        color: Color32,
    ) {
        if ![
            source.x,
            source.y,
            target.x,
            target.y,
            source_radius,
            target_radius,
            softness,
        ]
        .into_iter()
        .all(f32::is_finite)
            || color.a() == 0
        {
            return;
        }
        let source_radius = source_radius.max(0.0);
        let target_radius = target_radius.max(0.0);
        // The caller already transformed softness into screen units.
        let softness = softness.clamp(0.0001, 8192.0);
        let glow_extent = (source_radius.min(target_radius) * 0.42).clamp(1.5, 4.5);
        // 平滑并集最多使每个圆盘向外扩展 k/4；
        // 还需为高亮边缘和有色外发光留出空间。
        let feather = 2.0 + softness * 0.25 + glow_extent;
        let min = Vec2::new(
            (source.x - source_radius).min(target.x - target_radius) - feather,
            (source.y - source_radius).min(target.y - target_radius) - feather,
        );
        let max = Vec2::new(
            (source.x + source_radius).max(target.x + target_radius) + feather,
            (source.y + source_radius).max(target.y + target_radius) + feather,
        );
        let rect = Rect::from_min_max(min, max);
        self.builder.add_quad_with_attributes(
            rect,
            color,
            rect.min - source,
            rect.max - source,
            SDF_FUSION_MODE - softness,
            [
                target.x - source.x,
                target.y - source.y,
                source_radius,
                target_radius,
            ],
            self.current_clip(),
        );
    }

    /// 在片元着色器中以 Photoshop「向前推」液化位移场绘制发生排斥形变的圆形引脚。
    /// `push_a` / `push_b` 编码最多两个排斥源的推挤方向与压力（向量方向为笔刷方向、长度为笔刷压力），
    /// `brush_radius_ratio` 控制笔刷半径，`brush_offset_ratio` 控制笔刷位置（沿反推方向距圆心的半径倍数）。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sdf_repulsion(
        &mut self,
        center: Vec2,
        radius: f32,
        push_a: Vec2,
        push_b: Vec2,
        brush_radius_ratio: f32,
        brush_offset_ratio: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if ![
            center.x,
            center.y,
            radius,
            push_a.x,
            push_a.y,
            push_b.x,
            push_b.y,
            brush_radius_ratio,
            brush_offset_ratio,
        ]
        .into_iter()
        .all(f32::is_finite)
            || radius <= 0.0
        {
            return;
        }
        let max_push_px = (push_a.length() + push_b.length()) * radius;
        let stroke_pad = stroke.map_or(0.0, |s| s.width.max(0.0) * 0.5);
        let half_extent = radius + max_push_px + stroke_pad + 3.0;
        let rect = Rect::from_min_max(
            center - Vec2::splat(half_extent),
            center + Vec2::splat(half_extent),
        );
        let uv_extent = half_extent / radius;
        let uv_min = Vec2::splat(-uv_extent);
        let uv_max = Vec2::splat(uv_extent);
        let radius_q = (brush_radius_ratio * 10.0).round().clamp(5.0, 99.0);
        let offset_q = (brush_offset_ratio * 20.0).round().clamp(0.0, 99.0);
        let packed = offset_q * 100.0 + radius_q;
        let data = [push_a.x, push_a.y, push_b.x, push_b.y];
        let clip = self.current_clip();

        if let Some(fill_color) = fill
            && fill_color.a() > 0
        {
            self.builder.add_quad_with_attributes(
                rect,
                fill_color,
                uv_min,
                uv_max,
                SDF_REPULSION_MODE + packed + 0.75,
                data,
                clip,
            );
        }
        if let Some(stroke_style) = stroke
            && stroke_style.width.is_finite()
            && stroke_style.width > 0.0
            && stroke_style.color.a() > 0
        {
            let half_stroke_ratio = (stroke_style.width * 0.5 / radius).clamp(0.02, 0.48);
            self.builder.add_quad_with_attributes(
                rect,
                stroke_style.color,
                uv_min,
                uv_max,
                SDF_REPULSION_MODE + packed + half_stroke_ratio,
                data,
                clip,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_nine_slice_mode(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        tint: Color32,
        flip_x: bool,
        flip_y: bool,
        mode: f32,
        data: [f32; 4],
    ) {
        let size = rect.size();
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let image_width = info.size.x.max(1.0);
        let image_height = info.size.y.max(1.0);
        let (source_left, source_right) =
            fit_borders(slice.left.max(0.0), slice.right.max(0.0), image_width);
        let (source_top, source_bottom) =
            fit_borders(slice.top.max(0.0), slice.bottom.max(0.0), image_height);
        let (mut left, mut right) = if flip_x {
            (source_right, source_left)
        } else {
            (source_left, source_right)
        };
        let (mut top, mut bottom) = if flip_y {
            (source_bottom, source_top)
        } else {
            (source_top, source_bottom)
        };
        (left, right) = fit_borders(left, right, size.x);
        (top, bottom) = fit_borders(top, bottom, size.y);

        let cols = [
            rect.min.x,
            rect.min.x + left,
            rect.max.x - right,
            rect.max.x,
        ];
        let rows = [
            rect.min.y,
            rect.min.y + top,
            rect.max.y - bottom,
            rect.max.y,
        ];
        let uv_width = info.uv_max.x - info.uv_min.x;
        let uv_height = info.uv_max.y - info.uv_min.y;
        let mut u = [
            info.uv_min.x,
            info.uv_min.x + uv_width * (source_left / image_width),
            info.uv_max.x - uv_width * (source_right / image_width),
            info.uv_max.x,
        ];
        let mut v = [
            info.uv_min.y,
            info.uv_min.y + uv_height * (source_top / image_height),
            info.uv_max.y - uv_height * (source_bottom / image_height),
            info.uv_max.y,
        ];
        if flip_x {
            u.reverse();
        }
        if flip_y {
            v.reverse();
        }
        let clip = self.current_clip();
        self.builder.add_nine_slice_grid(
            cols,
            rows,
            u,
            v,
            tint,
            mode,
            data,
            slice.fill_center,
            clip,
        );
    }
}
