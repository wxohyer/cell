//! Transient, non-interactive copies of removed nodes. No document or history writes.
use super::*;
use crate::pin_effects::DissolveConfig;

const MAX_GHOSTS: usize = 8;
const MAX_WIRES: usize = 32;
const MAX_PARTICLES: usize = 3200;

#[derive(Default)]
pub(super) struct Dissolves {
    ghosts: Vec<Ghost>,
    wires: Vec<RetractingWire>,
    looping: bool,
}

struct Ghost {
    node: BlueprintNode,
    icon: Option<eui::IconRef>,
    title: Option<String>,
    elapsed: f32,
}

impl State {
    pub(super) fn observe_removed_nodes(
        &mut self,
        next: &BlueprintEditor,
        context: BlueprintEditContext,
    ) {
        // A pending command can retire the edit lease while the old graph is still
        // displayed. Compare presentation identities independently of write access.
        let previous = self.pin_effects.displayed_graph.replace(context.view_key());
        if self.read_only || previous != Some(context.view_key()) {
            self.pin_effects.dissolve = Dissolves::default();
            return;
        }
        let Some(old) = &self.author.document else {
            return;
        };
        let fx = &mut self.pin_effects.dissolve;
        fx.ghosts.retain(|g| next.node(g.node.id).is_none());
        if old.nodes.len() <= next.nodes.len() {
            return;
        }
        let live: BTreeSet<_> = next.nodes.iter().map(|n| n.id).collect();
        let mut removed = Vec::new();
        for node in old.nodes.iter().rev() {
            if live.contains(&node.id)
                || !crate::organization_view::node_visible(old, self.org.group_scope, node.id)
            {
                continue;
            }
            if let Some(g) = self.viewport.geometry.as_ref() {
                let pos = g.origin + node.position * g.scale;
                if !rects_overlap(
                    Rect::from_min_max(pos, pos + BlueprintPaint::projected_size(node) * g.scale),
                    g.bounds,
                ) {
                    continue;
                }
            }
            removed.push(Ghost {
                node: node.clone(),
                icon: self.input_event_icon(node.id).cloned(),
                title: self.variable_access_title(node).map(str::to_owned),
                elapsed: 0.,
            });
            if removed.len() == MAX_GHOSTS {
                break;
            }
        }
        // 删除节点时，同步让与存活节点相连的连线从被删节点一端执行 0.5s 收回淡出动画。
        let mut removed_wires = Vec::new();
        if !removed.is_empty()
            && let Some(g) = self.viewport.geometry.as_ref()
        {
            let scope = self.org.group_scope;
            for edge in &old.connections {
                let from_removed = !live.contains(&edge.from_node);
                let to_removed = !live.contains(&edge.to_node);
                if from_removed == to_removed {
                    continue;
                }
                let (Some(from), Some(to)) = (old.node(edge.from_node), old.node(edge.to_node))
                else {
                    continue;
                };
                let (Some(start), Some(end)) = (
                    BlueprintPaint::pin_screen_position(
                        from,
                        from.position,
                        edge.from_pin,
                        g.origin,
                        g.scale,
                    ),
                    BlueprintPaint::pin_screen_position(
                        to,
                        to.position,
                        edge.to_pin,
                        g.origin,
                        g.scale,
                    ),
                ) else {
                    continue;
                };
                let Some((start, end)) = crate::organization_view::wire_endpoints(
                    old, scope, edge, start, end, g.origin, g.scale,
                ) else {
                    continue;
                };
                let route = crate::organization_view::route_for_edge(old, edge)
                    .filter(|_| crate::organization_view::edge_inside_scope(old, scope, edge));
                let paths =
                    crate::organization_view::wire_paths(start, end, route, g.origin, g.scale);
                if paths.is_empty() {
                    continue;
                }
                let data_type = from
                    .pin(edge.from_pin)
                    .map(|p| p.data_type)
                    .unwrap_or(blueprint_editor::PinType::Any);
                removed_wires.push(RetractingWire {
                    context,
                    paths,
                    data_type,
                    origin: g.origin,
                    scale: g.scale,
                    bounds: g.bounds,
                    retract_from_start: from_removed,
                    elapsed: 0.,
                });
                if removed_wires.len() == MAX_WIRES {
                    break;
                }
            }
        }
        let fx = &mut self.pin_effects.dissolve;
        fx.ghosts.truncate(MAX_GHOSTS - removed.len());
        fx.ghosts.extend(removed.into_iter().rev());
        if !removed_wires.is_empty() {
            fx.wires
                .truncate(MAX_WIRES.saturating_sub(removed_wires.len()));
            fx.wires.extend(removed_wires);
        }
    }
}

impl BlueprintViews {
    /// Loop a presentation-only deletion on a read-only sample canvas.
    pub fn set_dissolve_preview(&self, target: Option<NodeId>) {
        let mut s = self.state.borrow_mut();
        if !s.read_only {
            return;
        }
        let fx = target.and_then(|id| {
            let node = s.author.document.as_ref()?.node(id)?.clone();
            Some(Ghost {
                title: s.variable_access_title(&node).map(str::to_owned),
                node,
                icon: s.input_event_icon(id).cloned(),
                elapsed: -0.32,
            })
        });
        s.pin_effects.dissolve = Dissolves {
            looping: fx.is_some(),
            ghosts: fx.into_iter().collect(),
            wires: Vec::new(),
        };
        s.pin_effects.epoch = s.pin_effects.epoch.wrapping_add(1);
    }
}

impl Dissolves {
    pub(super) fn preview(&self) -> Option<NodeId> {
        self.ghosts
            .first()
            .filter(|_| self.looping)
            .map(|g| g.node.id)
    }
    pub(super) fn active(&self) -> bool {
        !self.ghosts.is_empty() || !self.wires.is_empty()
    }
    pub(super) fn advance(&mut self, delta: f32, theme: eui::MotionTheme, duration: f32) -> bool {
        if !self.active() {
            return false;
        }
        if !theme.enabled || theme.reduced_motion {
            *self = Self::default();
            return true;
        }
        let step = if delta.is_finite() {
            delta.clamp(0., 0.1)
        } else {
            0.
        };
        self.ghosts.retain_mut(|g| {
            g.elapsed += step;
            if self.looping && g.elapsed > duration + 0.35 {
                g.elapsed = -0.42
            }
            self.looping || g.elapsed < duration
        });
        self.wires.retain_mut(|w| {
            w.elapsed += step;
            w.elapsed < RetractingWire::DURATION
        });
        true
    }

    pub(super) fn draw(
        &self,
        r: &mut Renderer,
        viewport: Rect,
        origin: Vec2,
        scale: f32,
        c: DissolveConfig,
        colors: crate::blueprint_theme::CanvasColors,
    ) {
        if !self.active() {
            return;
        }
        for wire in &self.wires {
            if (wire.origin - origin).length_squared() >= 1.0
                || (wire.scale - scale).abs() >= 0.001
            {
                continue;
            }
            let opacity = wire.opacity();
            for path in wire.retracted_paths() {
                BlueprintPaint::draw_wire_polyline(
                    colors,
                    r,
                    &path,
                    wire.data_type,
                    opacity,
                    scale,
                );
            }
        }
        if self.ghosts.is_empty() {
            return;
        }
        let count = (c.particles as usize).min(MAX_PARTICLES / self.ghosts.len());
        let canvas_bg = colors.grid_style().background;
        for g in &self.ghosts {
            let t = (g.elapsed / c.duration).max(0.);
            if t >= 1. {
                continue;
            }
            let p = origin + g.node.position * scale;
            let (p, size) = if BlueprintPaint::is_get(&g.node) {
                let rect = BlueprintPaint::get_rect(&g.node, g.title.as_deref(), p, scale);
                (rect.min, rect.size())
            } else {
                (
                    p,
                    BlueprintPaint::compact_size(&g.node)
                        .unwrap_or_else(|| BlueprintPaint::projected_size(&g.node))
                        * scale,
                )
            };
            if size.x <= 1.0 || size.y <= 1.0 {
                continue;
            }
            let header_tint = colors.header(g.node.template, g.node.enabled);
            let accent_bright = blend_rgb(
                header_tint,
                colors.effect(colors.palette.accent, Color32::from_rgb(205, 248, 255)),
                0.58,
            );
            let header_ratio = if BlueprintPaint::headerless_formula(&g.node) {
                0.
            } else if BlueprintPaint::is_method_boundary(g.node.template) {
                (BlueprintPaint::interface_header_height(g.node.size.y) * scale / size.y)
                    .clamp(0.15, 0.55)
            } else {
                (crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.node_header_height * scale
                    / size.y)
                    .clamp(0.12, 0.45)
            };

            let reverse = c.drift < 0.;
            let sign = if reverse { -1. } else { 1. };
            // 顺风向（默认从右向左扫过节点，粒子向右侧飘散；反向漂移时从左向右扫过）。
            let edge = |u: f32| p.x + size.x * (if reverse { u } else { 1. - u });
            const SWEEP: f32 = 0.52;
            let raw_sweep = (t / SWEEP).clamp(0., 1.);
            // 柔和缓入缓出扫频，避免机械匀速刀切感。
            let sweep = raw_sweep * raw_sweep * (3. - 2. * raw_sweep);
            let cut = edge(sweep);

            // 1. 绘制尚存的节点本体，并在裁切边缘用多层有机噪点蚀刻打破硬直线。
            if sweep < 1. {
                let mut clip = viewport;
                if sweep > 0. {
                    if reverse {
                        clip.min.x = clip.min.x.max(cut);
                    } else {
                        clip.max.x = clip.max.x.min(cut);
                    }
                }
                if clip.max.x > clip.min.x {
                    r.push_clip(clip);
                    BlueprintPaint::draw_node_with_pin_state_and_header(
                        colors,
                        r,
                        &BTreeSet::new(),
                        viewport,
                        &g.node,
                        false,
                        g.node.position,
                        (origin, scale),
                        crate::blueprint_paint::NodeHeader {
                            icon: g.icon.as_ref(),
                            title: g.title.as_deref(),
                        },
                    );
                    r.pop_clip();
                }

                // 在尚未裁切的一侧沿前沿做有机锯齿侵蚀 + 纤细节点同色光丝边缘。
                if t > 0.005 {
                    let edge_fade = (raw_sweep * 6.0).min(1.0) * ((1.0 - raw_sweep) * 5.0).min(1.0);
                    let bands = ((size.y / (3.2 * scale).max(2.0)).round() as usize).clamp(18, 56);
                    let band_h = size.y / bands as f32;
                    for i in 0..bands {
                        let v = (i as f32 + 0.5) / bands as f32;
                        let y = p.y + v * size.y;
                        let n = fbm2(v * 6.5 + sweep * 2.2, sweep * 3.8 + 1.7);
                        let bite = (n - 0.35).max(0.0) * (14.0 * scale).min(size.x * 0.22);
                        if bite > 0.5 {
                            // 用背景底色轻咬合节点边缘，形成自然崩解锯齿。
                            let cx = cut - sign * bite * 0.5;
                            let nibble = Rect::from_center_size(
                                Vec2::new(cx, y),
                                Vec2::new(bite + 1.0, band_h * 1.15),
                            );
                            r.draw_rounded_rect(
                                nibble,
                                (band_h * 0.45).min(bite * 0.5),
                                Some(canvas_bg.with_alpha((225. * edge_fade) as u8)),
                                None,
                            );
                        }
                        if c.glow > 0.02 && n > 0.42 {
                            let seam_x = cut - sign * bite;
                            let energy = ((n - 0.42) / 0.58).clamp(0.0, 1.0) * edge_fade * c.glow;
                            let seam_col = if v <= header_ratio {
                                blend_rgb(
                                    header_tint,
                                    colors.effect(
                                        colors.palette.text,
                                        Color32::from_rgb(240, 252, 255),
                                    ),
                                    0.72,
                                )
                            } else {
                                accent_bright
                            };
                            let core_r = (1.15 * scale * (0.7 + 0.8 * energy)).clamp(0.8, 3.2);
                            r.draw_circle(
                                Vec2::new(seam_x, y),
                                core_r,
                                Some(seam_col.with_alpha((175. * energy).round() as u8)),
                                None,
                            );
                            if energy > 0.48 {
                                r.draw_circle(
                                    Vec2::new(seam_x, y),
                                    core_r * 2.3,
                                    Some(seam_col.with_alpha((42. * energy).round() as u8)),
                                    None,
                                );
                            }
                        }
                    }
                }
            }

            if t <= 0. {
                continue;
            }

            // 预收集引脚在归一化高度上的颜色，供边缘粒子采样真实引脚色。
            let mut pin_samples: Vec<(bool, f32, Color32)> = Vec::new();
            for pin_index in 0..g.node.pin_count() {
                if let (Some(pin), Some(off)) =
                    (g.node.pin(pin_index), BlueprintPaint::pin_offset(&g.node, pin_index))
                {
                    let py = (off.y * scale / size.y).clamp(0.0, 1.0);
                    let is_output = pin.direction == blueprint_editor::PinDirection::Output;
                    pin_samples.push((is_output, py, colors.pin(pin.data_type)));
                }
            }

            // 2. 连贯二维涡流风场驱动的多尺度微粒化散。
            for i in 0..count {
                let seed = i as u32;
                let rnd = |ch: u32| noise(seed.wrapping_mul(17).wrapping_add(ch));
                let u = rnd(1);
                let v = rnd(2);

                // 用空间相干 fbm2 扰动释放时机，让粒子成缕、成团地从节点表面剥离。
                let spatial = fbm2(u * 5.2 + 0.7, v * 4.4 + 1.3);
                let release_u = (u + (spatial - 0.5) * 0.24).clamp(0.0, 1.0);
                let release_t = release_u * SWEEP;
                let life = (1.0 - release_t).max(0.24) * (0.52 + rnd(3) * 0.48);
                let age = t - release_t;
                if age < 0.0 || age >= life {
                    continue;
                }
                let a = (age / life).clamp(0.0, 1.0);

                // 起步零速平滑加速剥离，避免粒子凭空跳出。
                let accel = a.powf(1.38);
                let speed_var = 0.45 + 0.85 * spatial + 0.30 * rnd(4);
                let swirl_x = (fbm2(u * 3.6 + a * 1.4, v * 3.6 + 4.1) - 0.5) * 2.0;
                let swirl_y = (fbm2(u * 3.6 + 9.2, v * 3.6 - a * 1.6) - 0.5) * 2.0;
                let turb_amp = c.turbulence * a.powf(1.15) * (1.0 - 0.35 * a);
                let offset = Vec2::new(
                    c.drift * accel * speed_var + swirl_x * turb_amp,
                    -c.lift * accel * (0.35 + 0.90 * rnd(5)) + swirl_y * turb_amp,
                );
                let pos = Vec2::new(edge(u), p.y + size.y * v) + offset * scale;

                // 平滑淡入（前 10%）与柔和三次方淡出，边缘不突兀。
                let fade_in = (a / 0.10).clamp(0.0, 1.0);
                let fade_out = (1.0 - a).powf(2.1);
                let alpha_f = fade_in * fade_out;
                if alpha_f <= 0.015 {
                    continue;
                }

                // 按节点表面真实位置采样材质颜色（标题栏 / 边框 / 深色主体 / 引脚 / 文本高光）。
                let base_color = sample_node_surface_color(
                    colors,
                    (u, v),
                    reverse,
                    header_ratio,
                    header_tint,
                    &pin_samples,
                    rnd(6),
                );
                let kind = rnd(7);
                let is_spark = kind > 0.92;
                let is_flake = !is_spark && kind > 0.70;

                // 释放瞬间带极短暂的电离提亮，随后回归节点本色尘埃。
                let flash = ((1.0 - a * 5.0).clamp(0.0, 1.0)) * c.glow * 0.45;
                let color = if is_spark {
                    blend_rgb(
                        accent_bright,
                        colors.effect(colors.palette.text, Color32::from_rgb(242, 252, 255)),
                        0.55,
                    )
                } else if flash > 0.01 {
                    blend_rgb(base_color, accent_bright, flash)
                } else {
                    base_color
                };

                let size_scale = (1.0 - 0.68 * a * a).max(0.18);
                if is_spark {
                    let r_core = (scale * c.size * (0.32 + 0.38 * rnd(8)) * size_scale)
                        .clamp(0.7, 3.2);
                    let a_u8 = (235.0 * alpha_f).round() as u8;
                    if c.glow > 0.05 {
                        let halo_alpha = (72.0 * c.glow * alpha_f).round() as u8;
                        if halo_alpha > 0 {
                            r.draw_circle(
                                pos,
                                r_core * 2.4,
                                Some(accent_bright.with_alpha(halo_alpha)),
                                None,
                            );
                        }
                    }
                    r.draw_circle(pos, r_core, Some(color.with_alpha(a_u8)), None);
                } else if is_flake {
                    // 细小翻滚碎屑（非巨大菱形，收敛在精致微粒尺度）。
                    let half = (scale * c.size * (0.48 + 0.52 * rnd(8)) * size_scale)
                        .clamp(0.8, 4.2);
                    let angle = rnd(9) * std::f32::consts::TAU + a * (2.6 + rnd(10) * 3.4) * sign;
                    let (sin, cos) = angle.sin_cos();
                    let ax = Vec2::new(cos, sin) * half;
                    let ay = Vec2::new(-sin, cos) * (half * (0.45 + 0.45 * rnd(11)));
                    let a_u8 = (215.0 * alpha_f).round() as u8;
                    r.draw_polygon(
                        &[pos + ax + ay, pos - ax + ay, pos - ax - ay, pos + ax - ay],
                        Some(color.with_alpha(a_u8)),
                        None,
                    );
                } else {
                    // 主体为极细密的柔和尘埃微粒（Telegram / Mirage 质感）。
                    let r_dust = (scale * c.size * (0.26 + 0.48 * rnd(8)) * size_scale)
                        .clamp(0.65, 3.0);
                    let a_u8 = (205.0 * alpha_f).round() as u8;
                    r.draw_circle(pos, r_dust, Some(color.with_alpha(a_u8)), None);
                }
            }
        }
    }
}

/// 根据粒子在节点上的归一化坐标 `(u, v)` 采样对应区域的真实节点材质色。
fn sample_node_surface_color(
    colors: crate::blueprint_theme::CanvasColors,
    (u, v): (f32, f32),
    reverse: bool,
    header_ratio: f32,
    header_tint: Color32,
    pin_samples: &[(bool, f32, Color32)],
    jitter: f32,
) -> Color32 {
    let x_norm = if reverse { u } else { 1.0 - u };
    // 左右边缘引脚色采样
    if x_norm < 0.08 || x_norm > 0.92 {
        let on_right = x_norm > 0.5;
        for &(is_output, py, pcol) in pin_samples {
            if is_output == on_right && (v - py).abs() < 0.08 {
                return pcol;
            }
        }
    }
    // 节点外边框微亮轮廓
    if x_norm < 0.035 || x_norm > 0.965 || v < 0.03 || v > 0.97 {
        return blend_rgb(
            colors.effect(colors.outline(), Color32::from_rgb(76, 86, 102)),
            header_tint,
            if v <= header_ratio { 0.55 } else { 0.22 },
        );
    }
    // 标题栏区域（含浅色标题字微粒）
    if v <= header_ratio {
        if jitter > 0.78 && x_norm > 0.08 && x_norm < 0.68 && v > header_ratio * 0.24 && v < header_ratio * 0.76 {
            return colors.effect(colors.palette.text, Color32::from_rgb(224, 232, 244));
        }
        return if jitter > 0.5 {
            blend_rgb(
                header_tint,
                colors.effect(colors.palette.text, Color32::from_rgb(235, 242, 250)),
                (jitter - 0.5) * 0.24,
            )
        } else {
            blend_rgb(
                header_tint,
                colors.effect(colors.palette.canvas, Color32::from_rgb(16, 20, 26)),
                (0.5 - jitter) * 0.30,
            )
        };
    }
    // 主体深色面板（混入少量引脚文字浅灰尘粒）
    if jitter > 0.86 && (x_norm < 0.42 || x_norm > 0.58) {
        return colors.effect(colors.palette.muted, Color32::from_rgb(176, 186, 200));
    }
    blend_rgb(
        colors.effect(colors.palette.surface, Color32::from_rgb(28, 32, 40)),
        colors.effect(colors.palette.elevated, Color32::from_rgb(56, 64, 78)),
        jitter,
    )
}

fn blend_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// 连续二维值噪声，用于驱动成缕涡流风场与有机锯齿侵蚀边。
fn value_noise2(x: f32, y: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let hash = |cx: i32, cy: i32| -> f32 {
        noise(
            (cx as u32).wrapping_mul(374_761_393)
                ^ (cy as u32).wrapping_mul(668_265_263),
        )
    };
    let a = hash(ix, iy);
    let b = hash(ix + 1, iy);
    let c = hash(ix, iy + 1);
    let d = hash(ix + 1, iy + 1);
    let top = a + (b - a) * ux;
    let bottom = c + (d - c) * ux;
    top + (bottom - top) * uy
}

/// 双八度分形噪声（`[0.0, 1.0]`）。
fn fbm2(x: f32, y: f32) -> f32 {
    0.65 * value_noise2(x, y) + 0.35 * value_noise2(x * 2.1 + 13.7, y * 2.1 + 7.3)
}

// Stable seeds keep trajectories continuous across repaint, zoom and scrubbing.
fn noise(mut x: u32) -> f32 {
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}
