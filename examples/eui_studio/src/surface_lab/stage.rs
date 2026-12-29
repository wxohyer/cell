//! Surface 实验室实时渲染舞台（Hero 舞台与 2×3 三层材质矩阵 Gallery）。

use super::*;

/// 2×3 三层材质矩阵展墙条目定义。
struct GalleryCardSpec {
    preset_key: &'static str,
    tier_tag: &'static str,
    title: &'static str,
    subtitle: &'static str,
    is_light_card: bool,
    decorations: NodeDecorations,
}

fn build_gallery_specs() -> [GalleryCardSpec; 6] {
    let obsidian_dec = NodeDecorations::empty()
        .with_surface(preset_obsidian_style())
        .with_concentric_padding(14.0);

    let soft_convex_dec = NodeDecorations::empty()
        .with_surface(preset_soft_ui_style(false))
        .with_effect(UiEffect::SoftUiDualShadow {
            highlight_strength: 0.90,
            inset_mode: false,
            depth: 0.85,
        })
        .with_concentric_padding(14.0);

    let soft_inset_dec = NodeDecorations::empty()
        .with_surface(preset_soft_ui_style(true))
        .with_effect(UiEffect::SoftUiDualShadow {
            highlight_strength: 0.84,
            inset_mode: true,
            depth: 0.82,
        })
        .with_concentric_padding(14.0);

    let frosted_dec = NodeDecorations::empty()
        .with_surface(preset_frosted_glass_style())
        .with_effect(UiEffect::BackdropBlur {
            radius: 22.0,
            saturation: 1.38,
            tint: None,
        })
        .with_concentric_padding(14.0);

    let liquid_dec = NodeDecorations::empty()
        .with_surface(preset_liquid_glass_style())
        .with_effect(UiEffect::GlassRefraction {
            blur_radius: 12.0,
            refract_strength: 0.65,
            edge_thickness: 18.0,
            dispersion: 0.48,
            specular_intensity: 0.85,
        })
        .with_concentric_padding(14.0);

    let beam_dec = NodeDecorations::empty()
        .with_surface(preset_border_beam_style())
        .with_effect(UiEffect::BorderBeam {
            color_from: Color32::from_rgb(56, 189, 248),
            color_to: Color32::from_rgb(168, 85, 247),
            speed_rps: 0.38,
            width_px: 2.2,
            tail_ratio: 0.34,
        })
        .with_concentric_padding(14.0);

    [
        GalleryCardSpec {
            preset_key: "eui_dark",
            tier_tag: "CLASS A · 0 RT",
            title: "曜石精密 Obsidian",
            subtitle: "渐变描边 · 1px 发丝线 · erf() 阴影",
            is_light_card: false,
            decorations: obsidian_dec,
        },
        GalleryCardSpec {
            preset_key: "soft_convex",
            tier_tag: "CLASS A · SOFT UI",
            title: "新拟态凸起 Convex",
            subtitle: "SoftUiDualShadow 双光源凸起",
            is_light_card: true,
            decorations: soft_convex_dec,
        },
        GalleryCardSpec {
            preset_key: "soft_inset",
            tier_tag: "CLASS A · SOFT UI",
            title: "新拟态凹槽 Inset",
            subtitle: "SoftUiDualShadow 凹陷内压槽",
            is_light_card: true,
            decorations: soft_inset_dec,
        },
        GalleryCardSpec {
            preset_key: "frosted_glass",
            tier_tag: "CLASS B · O(1) KAWASE",
            title: "霜雾毛玻璃 Frosted",
            subtitle: "BackdropBlur · 同层共享 1 次抓帧",
            is_light_card: false,
            decorations: frosted_dec,
        },
        GalleryCardSpec {
            preset_key: "liquid_glass",
            tier_tag: "CLASS B · REFRACT",
            title: "液态折射 Liquid Glass",
            subtitle: "GlassRefraction · 边缘折射色散",
            is_light_card: false,
            decorations: liquid_dec,
        },
        GalleryCardSpec {
            preset_key: "border_beam",
            tier_tag: "CLASS C · 80B BEAM",
            title: "流光聚焦 BorderBeam",
            subtitle: "稀疏 80B 独立叠加 Batch 实时扫光",
            is_light_card: false,
            decorations: beam_dec,
        },
    ]
}

struct StageBgTextures {
    width: u32,
    height: u32,
    obsidian: Arc<[u8]>,
    warm_paper: Arc<[u8]>,
    grid_stage: Arc<[u8]>,
    soft_aurora: Arc<[u8]>,
}

impl StageBgTextures {
    fn build() -> Self {
        let width: u32 = 320;
        let height: u32 = 200;
        Self {
            width,
            height,
            obsidian: Self::rasterize(width, height, SurfaceLabBackground::Obsidian),
            warm_paper: Self::rasterize(width, height, SurfaceLabBackground::WarmPaper),
            grid_stage: Self::rasterize(width, height, SurfaceLabBackground::GridStage),
            soft_aurora: Self::rasterize(width, height, SurfaceLabBackground::SoftAurora),
        }
    }

    #[inline]
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    }

    #[inline]
    fn ign(x: f32, y: f32) -> f32 {
        let dot = x * 0.067_110_56 + y * 0.005_837_15;
        ((52.982_92 * dot.fract()).fract()) - 0.5
    }

    fn rasterize(width: u32, height: u32, bg: SurfaceLabBackground) -> Arc<[u8]> {
        let mut data = vec![0u8; (width * height * 4) as usize];
        let wf = width as f32;
        let hf = height as f32;
        let aspect = wf / hf;

        for y in 0..height {
            let v = (y as f32 + 0.5) / hf;
            for x in 0..width {
                let u = (x as f32 + 0.5) / wf;
                let rgb = match bg {
                    SurfaceLabBackground::Obsidian => {
                        let base = Self::mix3([0.048, 0.056, 0.088], [0.024, 0.028, 0.048], v);
                        let dx = (u - 0.50) * aspect;
                        let dy = v - 0.28;
                        let r = (dx * dx + dy * dy).sqrt();
                        let glow = (1.0 - Self::smoothstep(0.0, 0.92, r)) * 0.22;
                        let dx2 = (u - 0.78) * aspect;
                        let dy2 = v - 0.74;
                        let r2 = (dx2 * dx2 + dy2 * dy2).sqrt();
                        let glow2 = (1.0 - Self::smoothstep(0.0, 0.72, r2)) * 0.14;
                        [
                            base[0] + glow * 0.28 + glow2 * 0.36,
                            base[1] + glow * 0.48 + glow2 * 0.18,
                            base[2] + glow * 0.96 + glow2 * 0.78,
                        ]
                    }
                    SurfaceLabBackground::WarmPaper => {
                        let base = Self::mix3([0.958, 0.946, 0.925], [0.918, 0.902, 0.875], v);
                        let dx = (u - 0.48) * aspect;
                        let dy = v - 0.34;
                        let r = (dx * dx + dy * dy).sqrt();
                        let lift = (1.0 - Self::smoothstep(0.0, 0.88, r)) * 0.042;
                        [base[0] + lift, base[1] + lift * 0.95, base[2] + lift * 0.85]
                    }
                    SurfaceLabBackground::GridStage => {
                        let base = Self::mix3([0.058, 0.072, 0.114], [0.032, 0.040, 0.068], v);
                        let dx = (u - 0.5) * aspect;
                        let dy = v - 0.45;
                        let r = (dx * dx + dy * dy).sqrt();
                        let glow = (1.0 - Self::smoothstep(0.0, 0.82, r)) * 0.14;
                        [base[0] + glow * 0.25, base[1] + glow * 0.46, base[2] + glow * 0.88]
                    }
                    SurfaceLabBackground::SoftAurora => {
                        let base = Self::mix3([0.045, 0.062, 0.118], [0.028, 0.036, 0.078], v);
                        let d1 = (((u - 0.24) * aspect).powi(2) + (v - 0.28).powi(2)).sqrt();
                        let g1 = (1.0 - Self::smoothstep(0.0, 0.75, d1)) * 0.46;
                        let d2 = (((u - 0.76) * aspect).powi(2) + (v - 0.34).powi(2)).sqrt();
                        let g2 = (1.0 - Self::smoothstep(0.0, 0.78, d2)) * 0.42;
                        let d3 = (((u - 0.50) * aspect).powi(2) + (v - 0.80).powi(2)).sqrt();
                        let g3 = (1.0 - Self::smoothstep(0.0, 0.72, d3)) * 0.34;
                        [
                            base[0] + g1 * 0.16 + g2 * 0.62 + g3 * 0.24,
                            base[1] + g1 * 0.74 + g2 * 0.24 + g3 * 0.56,
                            base[2] + g1 * 0.88 + g2 * 0.94 + g3 * 0.84,
                        ]
                    }
                    SurfaceLabBackground::TransparentCheckerboard => [0.9, 0.9, 0.9],
                };
                let dither = Self::ign(x as f32, y as f32) / 255.0;
                let idx = ((y * width + x) * 4) as usize;
                data[idx] = ((rgb[0] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 1] = ((rgb[1] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 2] = ((rgb[2] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 3] = 255;
            }
        }
        Arc::from(data)
    }
}

/// EUI Studio 中栏实时渲染舞台：支持 Hero 精调舞台与 2×3 三层材质矩阵展墙。
pub struct StudioSurfaceStage {
    id: WidgetId,
    bounds: Rect,
    state: SurfaceLabState,
    surface: Surface,
    motion_theme: MotionTheme,
    bg_textures: StageBgTextures,
    gallery_specs: [GalleryCardSpec; 6],
    gallery_surfaces: [Surface; 6],
    gallery_rects: [Rect; 6],
    hovered_gallery_idx: Option<usize>,
    pending_gallery_preset: Option<&'static str>,
    drag_offset: Vec2,
    dragging: bool,
    drag_start_pointer: Vec2,
    drag_start_offset: Vec2,
    surface_hovered: bool,
    surface_pressed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioSurfaceStage {
    pub fn new() -> Self {
        let state = SurfaceLabState::default();
        let mut surface = Surface::new()
            .with_style(state.style)
            .with_padding(state.padding)
            .with_label(state.active_preset_title.clone());
        surface.set_concentric_preview(state.concentric_preview);
        surface.set_forced_state(state.forced_state);
        let gallery_specs = build_gallery_specs();
        let gallery_surfaces = std::array::from_fn(|idx| {
            let spec = &gallery_specs[idx];
            Surface::new()
                .with_style(spec.decorations.surface.unwrap_or_default())
                .with_padding(14.0)
                .with_label(spec.title)
        });
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(640.0, 480.0)),
            state,
            surface,
            motion_theme: MotionTheme::default(),
            bg_textures: StageBgTextures::build(),
            gallery_specs,
            gallery_surfaces,
            gallery_rects: [Rect::from_min_max(Vec2::ZERO, Vec2::ZERO); 6],
            hovered_gallery_idx: None,
            pending_gallery_preset: None,
            drag_offset: Vec2::ZERO,
            dragging: false,
            drag_start_pointer: Vec2::ZERO,
            drag_start_offset: Vec2::ZERO,
            surface_hovered: false,
            surface_pressed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_state(&mut self, state: SurfaceLabState) {
        let mode_changed = self.state.stage_mode != state.stage_mode;
        self.state = state;
        self.surface.set_style(self.state.style);
        self.surface.set_padding(self.state.padding);
        self.surface
            .set_concentric_preview(self.state.concentric_preview);
        self.surface.set_forced_state(self.state.forced_state);
        self.surface
            .set_label(Some(self.state.active_preset_title.clone()));
        if mode_changed {
            self.layout_dirty = true;
        }
        self.dirty = true;
    }

    pub fn set_telemetry(&mut self, telemetry: SurfaceTelemetrySnapshot) {
        if self.state.telemetry != telemetry {
            self.state.telemetry = telemetry;
            self.dirty = true;
        }
    }

    /// 消费用户在 Gallery 展墙中点击的材质卡片预设键（供 `shell.rs` 同步检查器并切回 Hero）。
    pub fn take_pending_gallery_preset(&mut self) -> Option<&'static str> {
        self.pending_gallery_preset.take()
    }

    pub fn recenter(&mut self) {
        self.drag_offset = Vec2::ZERO;
        self.dragging = false;
        self.layout_stage_items();
        self.dirty = true;
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn gallery_surfaces(&self) -> &[Surface; 6] {
        &self.gallery_surfaces
    }

    fn layout_stage_items(&mut self) {
        let size = self.bounds.size();
        // 1) Hero card centered with generous studio proportions
        let card_w = (size.x * 0.56).clamp(300.0, 470.0);
        let card_h = (size.y * 0.48).clamp(210.0, 300.0);
        let max_dx = ((size.x - card_w) * 0.45).max(0.0);
        let max_dy = ((size.y - card_h) * 0.40).max(0.0);
        self.drag_offset.x = self.drag_offset.x.clamp(-max_dx, max_dx);
        self.drag_offset.y = self.drag_offset.y.clamp(-max_dy, max_dy);
        let origin = Vec2::new(
            self.bounds.min.x + (size.x - card_w) * 0.5 + self.drag_offset.x,
            self.bounds.min.y + (size.y - card_h) * 0.5 + self.drag_offset.y,
        );
        self.surface.set_preferred_size(Vec2::new(card_w, card_h));
        self.surface.layout(origin, Vec2::new(card_w, card_h));

        // 2) 2x3 Gallery grid between top and bottom HUD pills
        let pad_x = 28.0_f32;
        let pad_top = 60.0_f32;
        let pad_bot = 60.0_f32;
        let gap_x = 20.0_f32;
        let gap_y = 20.0_f32;
        let cols = 3usize;
        let rows = 2usize;
        let avail_w = (size.x - pad_x * 2.0 - gap_x * (cols as f32 - 1.0)).max(240.0);
        let avail_h = (size.y - pad_top - pad_bot - gap_y * (rows as f32 - 1.0)).max(180.0);
        let cell_w = (avail_w / cols as f32).clamp(130.0, 270.0);
        let cell_h = (avail_h / rows as f32).clamp(110.0, 195.0);
        let grid_w = cell_w * cols as f32 + gap_x * (cols as f32 - 1.0);
        let grid_h = cell_h * rows as f32 + gap_y * (rows as f32 - 1.0);
        let start_x = self.bounds.min.x + (size.x - grid_w) * 0.5;
        let start_y = self.bounds.min.y + pad_top + ((size.y - pad_top - pad_bot - grid_h) * 0.5).max(0.0);

        for row in 0..rows {
            for col in 0..cols {
                let idx = row * cols + col;
                let x0 = start_x + col as f32 * (cell_w + gap_x);
                let y0 = start_y + row as f32 * (cell_h + gap_y);
                self.gallery_rects[idx] =
                    Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + cell_w, y0 + cell_h));
                let cell_size = Vec2::new(cell_w, cell_h);
                self.gallery_surfaces[idx].set_preferred_size(cell_size);
                self.gallery_surfaces[idx].layout(Vec2::new(x0, y0), cell_size);
            }
        }
    }

    fn draw_background(&self, renderer: &mut Renderer) {
        let r = self.bounds;
        let (w, h) = (self.bg_textures.width, self.bg_textures.height);
        match self.state.background {
            SurfaceLabBackground::Obsidian => {
                renderer.draw_raster(
                    &self.bg_textures.obsidian,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::WarmPaper => {
                renderer.draw_raster(
                    &self.bg_textures.warm_paper,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::GridStage => {
                renderer.draw_raster(
                    &self.bg_textures.grid_stage,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
                let minor = 32.0_f32;
                let minor_col = Color32::from_rgba_unmultiplied(120, 160, 230, 26);
                let major_col = Color32::from_rgba_unmultiplied(150, 195, 255, 52);
                let mut i = 0i32;
                let mut x = r.min.x;
                while x < r.max.x {
                    let col = if i % 4 == 0 { major_col } else { minor_col };
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(x, r.min.y), Vec2::new(x + 1.0, r.max.y)),
                        Some(col),
                        None,
                    );
                    x += minor;
                    i += 1;
                }
                let mut j = 0i32;
                let mut y = r.min.y;
                while y < r.max.y {
                    let col = if j % 4 == 0 { major_col } else { minor_col };
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(r.min.x, y), Vec2::new(r.max.x, y + 1.0)),
                        Some(col),
                        None,
                    );
                    y += minor;
                    j += 1;
                }
            }
            SurfaceLabBackground::SoftAurora => {
                renderer.draw_raster(
                    &self.bg_textures.soft_aurora,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::TransparentCheckerboard => {
                let tile = 16.0_f32;
                let c_light = Color32::from_rgb(232, 236, 242);
                let c_dark = Color32::from_rgb(203, 210, 220);
                renderer.draw_rect(r, Some(c_light), None);
                let cols = (r.width() / tile).ceil().max(0.0) as usize;
                let rows = (r.height() / tile).ceil().max(0.0) as usize;
                for row in 0..rows {
                    for col in 0..cols {
                        if (row + col) % 2 == 1 {
                            let x0 = r.min.x + col as f32 * tile;
                            let y0 = r.min.y + row as f32 * tile;
                            let x1 = (x0 + tile).min(r.max.x);
                            let y1 = (y0 + tile).min(r.max.y);
                            renderer.draw_rect(
                                Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x1, y1)),
                                Some(c_dark),
                                None,
                            );
                        }
                    }
                }
            }
        }
    }

    fn render_hero(&self, renderer: &mut Renderer) {
        let inst = self.surface.build_instance();
        let decorations = self.state.build_decorations();
        let group_id = self.id.as_u64_pair().0 as u32;

        // Animated effective bounds matching live Spring Motion scale + lift
        let sb = Rect::from_min_max(
            Vec2::new(inst.rect[0] - inst.rect[2], inst.rect[1] - inst.rect[3]),
            Vec2::new(inst.rect[0] + inst.rect[2], inst.rect[1] + inst.rect[3]),
        );

        let lum = (self.state.style.fill_color[0]
            + self.state.style.fill_color[1]
            + self.state.style.fill_color[2])
            * self.state.style.fill_color[3].max(0.45);
        let is_light_card = lum > 1.65
            || (self.state.background.is_light() && self.state.style.fill_color[3] < 0.45);

        let (text_col, sub_col, pill_bg, pill_border, inner_bg, inner_border, accent_col) =
            if is_light_card {
                (
                    Color32::from_rgba_unmultiplied(15, 23, 42, 235),
                    Color32::from_rgba_unmultiplied(71, 85, 105, 205),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 16),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 26),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 165),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 22),
                    Color32::from_rgb(37, 99, 235),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(244, 247, 252, 240),
                    Color32::from_rgba_unmultiplied(156, 173, 198, 215),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                    Color32::from_rgb(96, 165, 250),
                )
            };

        let op = (self.state.group_opacity * self.surface.motion_state().opacity_mul.value).clamp(0.0, 1.0);
        let fade = |c: Color32| -> Color32 {
            let [r, g, b, a] = c.to_rgba();
            Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * op).round().clamp(0.0, 255.0) as u8)
        };
        let (text_col, sub_col, pill_bg, pill_border, inner_bg, inner_border, accent_col) = (
            fade(text_col),
            fade(sub_col),
            fade(pill_bg),
            fade(pill_border),
            fade(inner_bg),
            fade(inner_border),
            fade(accent_col),
        );
        let sleep_dot = fade(if self.surface.motion_state().is_sleeping() {
            Color32::from_rgb(52, 211, 153)
        } else {
            Color32::from_rgb(251, 191, 36)
        });

        render_decorated_surface(
            self.surface.bounds(),
            Some(inst),
            &decorations,
            renderer,
            true,
            group_id,
            |r| {
                let pad = self.state.padding.clamp(14.0, 28.0);
                let inner_r = self.state.style.radii.concentric_inset(pad);
                let content_x = sb.min.x + pad;
                let content_w = (sb.width() - pad * 2.0).max(120.0);

                // Row 1: Tier Badge Pill + Spring Status Dot
                let badge_rect = Rect::from_min_max(
                    Vec2::new(content_x, sb.min.y + pad),
                    Vec2::new(content_x + 148.0, sb.min.y + pad + 22.0),
                );
                r.draw_rounded_rect(
                    badge_rect,
                    CornerRadii::uniform(11.0),
                    Some(pill_bg),
                    Some(StrokeStyle::new(pill_border, 1.0)),
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        badge_rect.min + Vec2::new(8.0, 7.5),
                        badge_rect.min + Vec2::new(15.0, 14.5),
                    ),
                    CornerRadii::uniform(3.5),
                    Some(accent_col),
                    None,
                );
                r.draw_text(
                    badge_rect.min + Vec2::new(20.0, 4.5),
                    self.state.active_tier_badge(),
                    text_col,
                    10.5,
                    None,
                );

                // Top-right spring status dot
                let dot_x = sb.max.x - pad - 8.0;
                let dot_y = sb.min.y + pad + 7.0;
                r.draw_rounded_rect(
                    Rect::from_min_max(Vec2::new(dot_x, dot_y), Vec2::new(dot_x + 8.0, dot_y + 8.0)),
                    CornerRadii::uniform(4.0),
                    Some(sleep_dot),
                    None,
                );

                // Row 2: Hero Title & Subtitle
                r.draw_text(
                    Vec2::new(content_x + 2.0, sb.min.y + pad + 34.0),
                    &self.state.active_preset_title,
                    text_col,
                    17.0,
                    None,
                );
                r.draw_text(
                    Vec2::new(content_x + 2.0, sb.min.y + pad + 59.0),
                    "Single-Pass Analytic SDF · Early-Z Pass 1/2 · 96B Compact IR",
                    sub_col,
                    11.0,
                    None,
                );

                // Row 3: Concentric Nested Inner Metric Tiles (R_inner = max(R_outer - pad, 0))
                if self.state.concentric_preview {
                    let tile_h = 62.0_f32;
                    let tile_y0 = (sb.max.y - pad - tile_h).max(sb.min.y + pad + 84.0);
                    let tile_gap = 10.0_f32;
                    let tile_w = ((content_w - tile_gap) * 0.5).max(80.0);
                    let tile_radii = CornerRadii {
                        top_left: inner_r.tl.clamp(6.0, 22.0),
                        top_right: inner_r.tr.clamp(6.0, 22.0),
                        bottom_right: inner_r.br.clamp(6.0, 22.0),
                        bottom_left: inner_r.bl.clamp(6.0, 22.0),
                    };

                    let left_tile = Rect::from_min_max(
                        Vec2::new(content_x, tile_y0),
                        Vec2::new(content_x + tile_w, tile_y0 + tile_h),
                    );
                    let right_tile = Rect::from_min_max(
                        Vec2::new(content_x + tile_w + tile_gap, tile_y0),
                        Vec2::new(content_x + content_w, tile_y0 + tile_h),
                    );

                    r.draw_rounded_rect(
                        left_tile,
                        tile_radii,
                        Some(inner_bg),
                        Some(StrokeStyle::new(inner_border, 1.0)),
                    );
                    r.draw_text(
                        left_tile.min + Vec2::new(12.0, 10.0),
                        "CONCENTRIC R_IN",
                        sub_col,
                        9.5,
                        None,
                    );
                    let r_in_str = format!(
                        "{:.0} px  (Pad {:.0})",
                        inner_r.tl, self.state.padding
                    );
                    r.draw_text(
                        left_tile.min + Vec2::new(12.0, 29.0),
                        &r_in_str,
                        text_col,
                        13.0,
                        None,
                    );

                    r.draw_rounded_rect(
                        right_tile,
                        tile_radii,
                        Some(inner_bg),
                        Some(StrokeStyle::new(inner_border, 1.0)),
                    );
                    r.draw_text(
                        right_tile.min + Vec2::new(12.0, 10.0),
                        "ACTIVE PIPELINE",
                        sub_col,
                        9.5,
                        None,
                    );
                    r.draw_text(
                        right_tile.min + Vec2::new(12.0, 29.0),
                        self.state.active_pipeline_summary(),
                        accent_col,
                        12.5,
                        None,
                    );
                }
            },
        );
    }

    fn render_gallery(&self, renderer: &mut Renderer) {
        let items: Vec<(Rect, &NodeDecorations)> = self
            .gallery_rects
            .iter()
            .zip(self.gallery_specs.iter())
            .map(|(r, spec)| (*r, &spec.decorations))
            .collect();

        // Coalesce Class B sibling cards into 1 shared O(1) Dual Kawase backdrop capture!
        let backdrop_group_id = (self.id.as_u64_pair().0 as u32) ^ 0x5A3C_19F1;
        let group_plan = coalesce_backdrop_groups(&items, backdrop_group_id);
        if let Some(plan) = &group_plan {
            renderer.push_backdrop_snapshot(
                plan.group_id,
                plan.union_bounds,
                plan.max_blur_px,
                plan.need_sharp_src,
            );
        }
        let stage_is_light = self.state.background.is_light();

        for (idx, (rect, spec)) in self
            .gallery_rects
            .iter()
            .zip(self.gallery_specs.iter())
            .enumerate()
        {
            let is_member = group_plan
                .as_ref()
                .is_some_and(|p| p.member_indices.contains(&idx));
            let emit_snapshot = !is_member;
            let hovered = self.hovered_gallery_idx == Some(idx);
            let active = self.state.active_preset_key == spec.preset_key;
            let mut card_decorations = spec.decorations.clone();
            if let Some(surf) = card_decorations.surface.as_mut() {
                surf.shadow.is_light_theme = stage_is_light;
            }

            let (text_col, sub_col, pill_bg, accent) = if spec.is_light_card {
                (
                    Color32::from_rgba_unmultiplied(15, 23, 42, 235),
                    Color32::from_rgba_unmultiplied(71, 85, 105, 205),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 16),
                    Color32::from_rgb(37, 99, 235),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(244, 247, 252, 240),
                    Color32::from_rgba_unmultiplied(168, 184, 210, 215),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    Color32::from_rgb(96, 165, 250),
                )
            };

            render_decorated_node(
                *rect,
                &card_decorations,
                renderer,
                emit_snapshot,
                backdrop_group_id,
                |r| {
                    let pad = 16.0;
                    // Tier pill
                    let pill = Rect::from_min_max(
                        rect.min + Vec2::new(pad, pad),
                        rect.min + Vec2::new(pad + 132.0, pad + 20.0),
                    );
                    r.draw_rounded_rect(pill, CornerRadii::uniform(10.0), Some(pill_bg), None);
                    r.draw_text(
                        pill.min + Vec2::new(8.0, 4.0),
                        spec.tier_tag,
                        accent,
                        9.5,
                        None,
                    );

                    // Title & Subtitle
                    r.draw_text(
                        rect.min + Vec2::new(pad, pad + 32.0),
                        spec.title,
                        text_col,
                        14.0,
                        None,
                    );
                    r.draw_text(
                        rect.min + Vec2::new(pad, pad + 54.0),
                        spec.subtitle,
                        sub_col,
                        10.5,
                        None,
                    );

                    // Footer hint
                    let hint = if hovered {
                        "点击载入 Hero 精调 →"
                    } else if active {
                        "● 当前激活材质"
                    } else {
                        "点击检视材质参数"
                    };
                    let hint_col = if hovered || active { accent } else { sub_col };
                    r.draw_text(
                        Vec2::new(rect.min.x + pad, rect.max.y - pad - 13.0),
                        hint,
                        hint_col,
                        10.5,
                        None,
                    );

                    if hovered || active {
                        let ring_col = if hovered {
                            Color32::from_rgba_unmultiplied(96, 165, 250, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(56, 189, 248, 120)
                        };
                        r.draw_rounded_rect(
                            *rect,
                            CornerRadii::uniform(24.0),
                            None,
                            Some(StrokeStyle::new(ring_col, if hovered { 2.0 } else { 1.25 })),
                        );
                    }
                },
            );
        }
    }

    fn draw_hud(&self, renderer: &mut Renderer) {
        let is_light = self.state.background.is_light();
        let (pill_bg, pill_border, text_col, sleep_col, active_col) = if is_light {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 224),
                Color32::from_rgba_unmultiplied(15, 23, 42, 28),
                Color32::from_rgba_unmultiplied(30, 41, 59, 232),
                Color32::from_rgb(5, 150, 105),
                Color32::from_rgb(217, 119, 6),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(15, 23, 42, 196),
                Color32::from_rgba_unmultiplied(255, 255, 255, 30),
                Color32::from_rgba_unmultiplied(226, 232, 240, 236),
                Color32::from_rgb(52, 211, 153),
                Color32::from_rgb(251, 191, 36),
            )
        };
        let status_col = if self.surface.motion_state().is_sleeping() {
            sleep_col
        } else {
            active_col
        };

        let motion_name = match self.motion_theme.preset {
            MotionPreset::Tool => "利落 Tool",
            MotionPreset::Expressive => "灵动 Expressive",
            MotionPreset::Reduced => "减弱 Reduced",
        };
        let state_name = match self.state.forced_state {
            None => "AUTO",
            Some(SurfaceInteractionState::Rest) => "REST",
            Some(SurfaceInteractionState::Hover) => "HOVER",
            Some(SurfaceInteractionState::Active) => "ACTIVE",
            Some(SurfaceInteractionState::Focus) => "FOCUS",
            Some(SurfaceInteractionState::Disabled) => "DISABLED",
        };
        let mode_label = match self.state.stage_mode {
            SurfaceStageMode::Hero => "Hero 精调",
            SurfaceStageMode::Gallery => "三层矩阵 Gallery (O(1) 共享抓帧)",
        };

        let avail_w = (self.bounds.width() - 28.0).max(240.0);
        let top_w = avail_w.min(620.0);
        let top_hud = Rect::from_min_max(
            self.bounds.min + Vec2::new(14.0, 12.0),
            self.bounds.min + Vec2::new(14.0 + top_w, 40.0),
        );
        renderer.draw_rounded_rect(
            top_hud,
            CornerRadii::uniform(9.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let top_text = format!(
            "{}  ·  {}  ·  状态: {}  ·  动效: {}  ·  {}",
            mode_label,
            self.state.background.label_zh(),
            state_name,
            motion_name,
            self.state.active_tier_badge()
        );
        renderer.draw_text(
            top_hud.min + Vec2::new(10.0, 8.0),
            &top_text,
            text_col,
            11.0,
            None,
        );

        let m = self.surface.motion_state();
        let sleep_label = if m.is_sleeping() {
            "SLEEPING (0%)"
        } else {
            "ACTIVE"
        };
        let t = self.state.telemetry;
        let bot_w = avail_w.min(720.0);
        let bottom_hud = Rect::from_min_max(
            Vec2::new(
                self.bounds.min.x + 14.0,
                (self.bounds.max.y - 40.0).max(self.bounds.min.y + 54.0),
            ),
            Vec2::new(
                self.bounds.min.x + 14.0 + bot_w,
                self.bounds.max.y - 12.0,
            ),
        );
        renderer.draw_rounded_rect(
            bottom_hud,
            CornerRadii::uniform(9.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let bottom_text = format!(
            "Spring: {} ({:.3}x/{:.1}px)  ·  Early-Z P1:{} Opaque / P2:{}△  ·  Sf:{} · Beam:{} · Clip:{}",
            sleep_label,
            m.scale.value,
            m.lift_px.value,
            t.opaque_quad_count,
            t.transparent_tris,
            t.surface_count,
            t.border_beam_count,
            t.fully_clipped_opaque_quads
        );
        renderer.draw_text(
            bottom_hud.min + Vec2::new(10.0, 8.0),
            &bottom_text,
            status_col,
            11.0,
            None,
        );
    }
}

impl Default for StudioSurfaceStage {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for StudioSurfaceStage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(560.0, 440.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(
            constraints.max.x.min(1280.0).max(380.0),
            constraints.max.y.min(920.0).max(360.0),
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_stage_items();
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty || self.surface.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.surface.mark_clean();
        for s in &mut self.gallery_surfaces {
            s.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        match self.state.stage_mode {
            SurfaceStageMode::Hero => visitor(&self.surface),
            SurfaceStageMode::Gallery => {
                for s in &self.gallery_surfaces {
                    visitor(s);
                }
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        match self.state.stage_mode {
            SurfaceStageMode::Hero => visitor(&mut self.surface),
            SurfaceStageMode::Gallery => {
                for s in &mut self.gallery_surfaces {
                    visitor(s);
                }
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        let mut policy = WidgetPolicy::DEFAULT;
        policy.hit_test_behavior = HitTestBehavior::SelfAndChildren;
        let has_live_beam = self.state.border_beam_enabled
            || self.state.stage_mode == SurfaceStageMode::Gallery;
        policy.needs_frame = self.surface.widget_policy().needs_frame || has_live_beam;
        policy
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.motion_theme = theme.motion;
        self.surface.apply_theme(theme);
        self.dirty = true;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let contains = |r: Rect, pt: Vec2| {
            pt.x >= r.min.x && pt.x <= r.max.x && pt.y >= r.min.y && pt.y <= r.max.y
        };

        if self.state.stage_mode == SurfaceStageMode::Gallery {
            match &event.kind {
                UiEventKind::Frame { .. } => {
                    self.motion_theme = ctx.motion_theme();
                }
                UiEventKind::Pointer(p) => match p.kind {
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        let hit = self
                            .gallery_rects
                            .iter()
                            .position(|r| contains(*r, p.position));
                        if hit != self.hovered_gallery_idx {
                            self.hovered_gallery_idx = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered_gallery_idx.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Primary => {
                        if let Some(idx) = self
                            .gallery_rects
                            .iter()
                            .position(|r| contains(*r, p.position))
                        {
                            self.pending_gallery_preset = Some(self.gallery_specs[idx].preset_key);
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
            return;
        }

        let surface_id = self.surface.id();
        let make_ptr_event = |p: &PointerEvent, kind: PointerEventKind| UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind,
                button: p.button,
                position: p.position,
                pressed: p.pressed,
                modifiers: p.modifiers,
            }),
            target: surface_id,
        };

        match &event.kind {
            UiEventKind::Frame { .. } => {
                self.motion_theme = ctx.motion_theme();
            }
            UiEventKind::Pointer(p) => {
                let in_surface = contains(self.surface.bounds(), p.position);
                match p.kind {
                    PointerEventKind::Enter => {
                        if in_surface && !self.surface_hovered {
                            self.surface_hovered = true;
                            let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                            self.surface.handle_event(ctx, &enter_ev);
                        }
                    }
                    PointerEventKind::Move => {
                        if self.dragging {
                            self.drag_offset =
                                self.drag_start_offset + (p.position - self.drag_start_pointer);
                            self.layout_stage_items();
                            self.dirty = true;
                            ctx.request_paint();
                            let move_ev = make_ptr_event(p, PointerEventKind::Move);
                            self.surface.handle_event(ctx, &move_ev);
                        } else if in_surface {
                            if !self.surface_hovered {
                                self.surface_hovered = true;
                                let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                                self.surface.handle_event(ctx, &enter_ev);
                            }
                            let move_ev = make_ptr_event(p, PointerEventKind::Move);
                            self.surface.handle_event(ctx, &move_ev);
                        } else if self.surface_hovered {
                            self.surface_hovered = false;
                            let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                            self.surface.handle_event(ctx, &leave_ev);
                        }
                    }
                    PointerEventKind::Leave => {
                        if self.surface_hovered {
                            self.surface_hovered = false;
                            let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                            self.surface.handle_event(ctx, &leave_ev);
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Primary => {
                        if in_surface {
                            self.dragging = true;
                            self.surface_pressed = true;
                            self.drag_start_pointer = p.position;
                            self.drag_start_offset = self.drag_offset;
                            if !self.surface_hovered {
                                self.surface_hovered = true;
                                let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                                self.surface.handle_event(ctx, &enter_ev);
                            }
                            let down_ev = make_ptr_event(p, PointerEventKind::Down);
                            self.surface.handle_event(ctx, &down_ev);
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Secondary => {
                        if contains(self.bounds, p.position) {
                            self.recenter();
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Up if p.button == PointerButton::Primary => {
                        if self.dragging || self.surface_pressed {
                            self.dragging = false;
                            self.surface_pressed = false;
                            let up_ev = make_ptr_event(p, PointerEventKind::Up);
                            self.surface.handle_event(ctx, &up_ev);
                            if !in_surface && self.surface_hovered {
                                self.surface_hovered = false;
                                let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                                self.surface.handle_event(ctx, &leave_ev);
                            }
                        }
                    }
                    PointerEventKind::Cancel => {
                        self.dragging = false;
                        if self.surface_pressed || self.surface_hovered {
                            self.surface_pressed = false;
                            self.surface_hovered = false;
                            let cancel_ev = make_ptr_event(p, PointerEventKind::Cancel);
                            self.surface.handle_event(ctx, &cancel_ev);
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                self.surface.handle_event(ctx, event);
            }
        }
        if self.surface.invalidation().needs_paint() {
            self.dirty = true;
            ctx.request_paint();
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        self.draw_background(renderer);
        match self.state.stage_mode {
            SurfaceStageMode::Hero => self.render_hero(renderer),
            SurfaceStageMode::Gallery => self.render_gallery(renderer),
        }
        self.draw_hud(renderer);
        renderer.pop_clip();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl WidgetSurface for StudioSurfaceStage {
    fn captures_pointer_before_children(&self, _position: Vec2) -> bool {
        true
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.surface);
        for s in &self.gallery_surfaces {
            visitor(s);
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.surface);
        for s in &mut self.gallery_surfaces {
            visitor(s);
        }
    }
}
