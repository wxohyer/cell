//! Transient node-deletion dissolve visual effect (Telegram / Mirage style).
//!
//! Domain-agnostic port of Blueprint's node deletion dissolve effect:
//! - Smooth-step sweep clipping the remaining node shell;
//! - Multi-band `fbm2` organic jagged edge erosion + glowing ionization seam;
//! - Coherent 2D swirl-field multi-scale particle disintegration (sparks, tumbling micro-flakes,
//!   and fine dust) sampling the deleted node's true header, border, body, and pin colors.

use eui::{Renderer, StrokeStyle};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};

use crate::camera::GraphCamera;
use crate::model::{GraphNodeView, NodeKey, PinDirection};

/// Maximum number of simultaneously dissolving node ghosts.
pub const MAX_DISSOLVE_GHOSTS: usize = 8;
/// Total particle budget across all active dissolving ghosts.
pub const MAX_DISSOLVE_PARTICLES: usize = 3200;

/// Configuration for node/wire deletion visual effects (enabled by default).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DissolveConfig {
    /// Master toggle for deletion visual effects (node dissolve + wire retraction). Defaults to `true`.
    pub enabled: bool,
    /// Total dissolve duration in seconds (`0.25..=3.0`).
    pub duration: f32,
    /// Target particle count per dissolving node (`80..=1600`, capped by total budget).
    pub particles: f32,
    /// Base particle size in logical pixels at `zoom = 1.0` (`1.0..=10.0`).
    pub size: f32,
    /// Horizontal wind drift distance in world pixels (`-320..=320`).
    pub drift: f32,
    /// Upward lift distance in world pixels (`-160..=320`).
    pub lift: f32,
    /// 2D curl/fbm2 turbulence amplitude in world pixels (`0..=120`).
    pub turbulence: f32,
    /// Seam & spark ionization glow intensity (`0.0..=1.0`).
    pub glow: f32,
}

impl Default for DissolveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duration: 0.85,
            particles: 520.0,
            size: 2.25,
            drift: 115.0,
            lift: 58.0,
            turbulence: 28.0,
            glow: 0.65,
        }
    }
}

/// Snapshot of a single pin on a deleted node for rendering & edge particle color sampling.
#[derive(Clone, Debug, PartialEq)]
pub struct DissolvingNodePin {
    pub is_output: bool,
    pub normalized_y: f32,
    pub color: Color32,
    pub label: String,
}

/// Non-interactive transient snapshot of a deleted node undergoing dissolve disintegration.
#[derive(Clone, Debug, PartialEq)]
pub struct DissolvingNode {
    pub key: NodeKey,
    pub title: String,
    pub world_rect: Rect,
    pub header_color: Color32,
    pub header_height_world: f32,
    pub corner_radius_world: f32,
    pub pins: Vec<DissolvingNodePin>,
    pub elapsed: f32,
}

impl DissolvingNode {
    /// Captures a visual snapshot from a [`GraphNodeView`] immediately prior to deletion.
    pub fn from_node_view(
        node: &GraphNodeView,
        header_height_world: f32,
        corner_radius_world: f32,
        pin_row_gap_world: f32,
    ) -> Self {
        let world_rect = node.world_rect();
        let h = world_rect.size().y.max(1.0);
        let mut pins = Vec::with_capacity(node.inputs.len() + node.outputs.len());
        let start_y = header_height_world + 16.0;
        for (idx, pin) in node.inputs.iter().enumerate() {
            let py = ((start_y + idx as f32 * pin_row_gap_world) / h).clamp(0.05, 0.95);
            pins.push(DissolvingNodePin {
                is_output: pin.direction == PinDirection::Output,
                normalized_y: py,
                color: pin.color,
                label: pin.label.clone(),
            });
        }
        for (idx, pin) in node.outputs.iter().enumerate() {
            let py = ((start_y + idx as f32 * pin_row_gap_world) / h).clamp(0.05, 0.95);
            pins.push(DissolvingNodePin {
                is_output: pin.direction == PinDirection::Output,
                normalized_y: py,
                color: pin.color,
                label: pin.label.clone(),
            });
        }
        Self {
            key: node.key,
            title: node.title.clone(),
            world_rect,
            header_color: node.header_color,
            header_height_world,
            corner_radius_world,
            pins,
            elapsed: 0.0,
        }
    }
}

/// Manages active dissolving node ghosts across frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeDissolveState {
    ghosts: Vec<DissolvingNode>,
}

impl NodeDissolveState {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        !self.ghosts.is_empty()
    }

    #[inline]
    pub fn ghosts(&self) -> &[DissolvingNode] {
        &self.ghosts
    }

    #[inline]
    pub fn clear(&mut self) {
        self.ghosts.clear();
    }

    /// Spawns a dissolve ghost for a deleted node if the effect is enabled and motion is not reduced.
    pub fn spawn_from_node(
        &mut self,
        node: &GraphNodeView,
        header_height_world: f32,
        corner_radius_world: f32,
        pin_row_gap_world: f32,
        config: &DissolveConfig,
        reduced_motion: bool,
    ) -> bool {
        if !config.enabled || reduced_motion {
            return false;
        }
        if self.ghosts.len() >= MAX_DISSOLVE_GHOSTS {
            self.ghosts.remove(0);
        }
        self.ghosts.push(DissolvingNode::from_node_view(
            node,
            header_height_world,
            corner_radius_world,
            pin_row_gap_world,
        ));
        true
    }

    /// Advances all active dissolve animations by `dt` seconds.
    /// Returns `true` if any dissolve state changed or remains active.
    pub fn advance(&mut self, dt: f32, config: &DissolveConfig, reduced_motion: bool) -> bool {
        if self.ghosts.is_empty() {
            return false;
        }
        if !config.enabled || reduced_motion {
            self.ghosts.clear();
            return true;
        }
        let step = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let duration = config.duration.max(0.05);
        self.ghosts.retain_mut(|g| {
            g.elapsed += step;
            g.elapsed < duration
        });
        true
    }
}

/// Paints all active dissolving node ghosts onto `renderer` inside `viewport_bounds`.
pub fn paint_dissolving_nodes(
    renderer: &mut Renderer,
    viewport_bounds: Rect,
    camera: &GraphCamera,
    ghosts: &[DissolvingNode],
    config: &DissolveConfig,
    dark_theme: bool,
    canvas_bg: Color32,
) {
    if ghosts.is_empty() || !config.enabled {
        return;
    }

    let duration = config.duration.max(0.05);
    let count = (config.particles.round().max(1.0) as usize)
        .min(MAX_DISSOLVE_PARTICLES / ghosts.len().max(1));
    let scale = camera.zoom.max(0.05);
    let origin = viewport_bounds.min;

    let (body_fill, body_elevated, border_col, text_col, muted_col, accent_col) = if dark_theme {
        (
            Color32::from_rgb(28, 32, 40),
            Color32::from_rgb(56, 64, 78),
            Color32::from_rgb(76, 86, 102),
            Color32::from_rgb(235, 242, 250),
            Color32::from_rgb(176, 186, 200),
            Color32::from_rgb(110, 218, 255),
        )
    } else {
        (
            Color32::from_rgb(248, 250, 253),
            Color32::from_rgb(232, 238, 248),
            Color32::from_rgb(168, 180, 198),
            Color32::from_rgb(24, 32, 46),
            Color32::from_rgb(92, 106, 126),
            Color32::from_rgb(56, 146, 232),
        )
    };

    for g in ghosts {
        let t = (g.elapsed / duration).max(0.0);
        if t >= 1.0 {
            continue;
        }
        let min_scr = origin + camera.world_to_screen(g.world_rect.min);
        let max_scr = origin + camera.world_to_screen(g.world_rect.max);
        let node_rect = Rect::from_min_max(min_scr, max_scr);
        let size = node_rect.size();
        if size.x <= 1.0 || size.y <= 1.0 {
            continue;
        }
        if node_rect.max.x < viewport_bounds.min.x - 360.0
            || node_rect.min.x > viewport_bounds.max.x + 360.0
            || node_rect.max.y < viewport_bounds.min.y - 360.0
            || node_rect.min.y > viewport_bounds.max.y + 360.0
        {
            continue;
        }

        let p = node_rect.min;
        let header_tint = g.header_color;
        let accent_bright = blend_rgb(header_tint, accent_col, 0.58);
        let header_h_px = (g.header_height_world * scale).min(size.y * 0.5);
        let header_ratio = (header_h_px / size.y).clamp(0.12, 0.48);

        let reverse = config.drift < 0.0;
        let sign = if reverse { -1.0 } else { 1.0 };
        // Default: sweep right-to-left across the node while particles drift rightward.
        let edge = |u: f32| p.x + size.x * (if reverse { u } else { 1.0 - u });
        const SWEEP: f32 = 0.52;
        let raw_sweep = (t / SWEEP).clamp(0.0, 1.0);
        let sweep = raw_sweep * raw_sweep * (3.0 - 2.0 * raw_sweep);
        let cut = edge(sweep);

        // 1. Remaining node shell clipped at the disintegration front + organic fbm2 jagged erosion.
        if sweep < 1.0 {
            let mut clip = viewport_bounds;
            if sweep > 0.0 {
                if reverse {
                    clip.min.x = clip.min.x.max(cut);
                } else {
                    clip.max.x = clip.max.x.min(cut);
                }
            }
            if clip.max.x > clip.min.x {
                renderer.push_clip(clip);
                let corner_r = (g.corner_radius_world * scale).clamp(2.0, 24.0);
                // Node card body
                renderer.draw_rounded_rect(
                    node_rect,
                    CornerRadii::uniform(corner_r),
                    Some(body_fill),
                    Some(StrokeStyle::new(border_col, (1.15 * scale).clamp(0.8, 2.2))),
                );
                // Colored header strip
                let hdr_rect = Rect::from_min_max(p, Vec2::new(node_rect.max.x, p.y + header_h_px));
                renderer.draw_rounded_rect(
                    hdr_rect,
                    CornerRadii::new(corner_r, corner_r, 0.0, 0.0),
                    Some(header_tint),
                    None,
                );
                // Node title
                let font_px = (12.5 * scale).clamp(6.0, 28.0);
                if font_px >= 7.5 && !g.title.is_empty() {
                    renderer.draw_text(
                        p + Vec2::new(10.0 * scale, (header_h_px - font_px) * 0.45),
                        &g.title,
                        Color32::white(),
                        font_px,
                        Some((size.x - 20.0 * scale).max(8.0)),
                    );
                }
                // Pin dots
                let pin_r = (4.5 * scale).clamp(1.8, 9.0);
                for pin in &g.pins {
                    let px = if pin.is_output {
                        node_rect.max.x - 10.0 * scale
                    } else {
                        p.x + 10.0 * scale
                    };
                    let py = p.y + pin.normalized_y * size.y;
                    renderer.draw_circle(Vec2::new(px, py), pin_r, Some(pin.color), None);
                }
                renderer.pop_clip();
            }

            // Organic fbm2 jagged erosion nibbles + ionized seam glow along `cut`.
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
                        let cx = cut - sign * bite * 0.5;
                        let nibble = Rect::from_center_size(
                            Vec2::new(cx, y),
                            Vec2::new(bite + 1.0, band_h * 1.15),
                        );
                        renderer.draw_rounded_rect(
                            nibble,
                            CornerRadii::uniform((band_h * 0.45).min(bite * 0.5)),
                            Some(color_with_alpha_u8(canvas_bg, (225.0 * edge_fade).round() as u8)),
                            None,
                        );
                    }
                    if config.glow > 0.02 && n > 0.42 {
                        let seam_x = cut - sign * bite;
                        let energy = ((n - 0.42) / 0.58).clamp(0.0, 1.0) * edge_fade * config.glow;
                        let seam_col = if v <= header_ratio {
                            blend_rgb(header_tint, text_col, 0.72)
                        } else {
                            accent_bright
                        };
                        let core_r = (1.15 * scale * (0.7 + 0.8 * energy)).clamp(0.8, 3.2);
                        renderer.draw_circle(
                            Vec2::new(seam_x, y),
                            core_r,
                            Some(color_with_alpha_u8(seam_col, (175.0 * energy).round() as u8)),
                            None,
                        );
                        if energy > 0.48 {
                            renderer.draw_circle(
                                Vec2::new(seam_x, y),
                                core_r * 2.3,
                                Some(color_with_alpha_u8(seam_col, (42.0 * energy).round() as u8)),
                                None,
                            );
                        }
                    }
                }
            }
        }

        if t <= 0.0 {
            continue;
        }

        // 2. Coherent 2D fbm2 swirl-field multi-scale particle disintegration.
        for i in 0..count {
            let seed = i as u32;
            let rnd = |ch: u32| noise(seed.wrapping_mul(17).wrapping_add(ch));
            let u = rnd(1);
            let v = rnd(2);

            let spatial = fbm2(u * 5.2 + 0.7, v * 4.4 + 1.3);
            let release_u = (u + (spatial - 0.5) * 0.24).clamp(0.0, 1.0);
            let release_t = release_u * SWEEP;
            let life = (1.0 - release_t).max(0.24) * (0.52 + rnd(3) * 0.48);
            let age = t - release_t;
            if age < 0.0 || age >= life {
                continue;
            }
            let a = (age / life).clamp(0.0, 1.0);

            let accel = a.powf(1.38);
            let speed_var = 0.45 + 0.85 * spatial + 0.30 * rnd(4);
            let swirl_x = (fbm2(u * 3.6 + a * 1.4, v * 3.6 + 4.1) - 0.5) * 2.0;
            let swirl_y = (fbm2(u * 3.6 + 9.2, v * 3.6 - a * 1.6) - 0.5) * 2.0;
            let turb_amp = config.turbulence * a.powf(1.15) * (1.0 - 0.35 * a);
            let offset = Vec2::new(
                config.drift * accel * speed_var + swirl_x * turb_amp,
                -config.lift * accel * (0.35 + 0.90 * rnd(5)) + swirl_y * turb_amp,
            );
            let pos = Vec2::new(edge(u), p.y + size.y * v) + offset * scale;

            let fade_in = (a / 0.10).clamp(0.0, 1.0);
            let fade_out = (1.0 - a).powf(2.1);
            let alpha_f = fade_in * fade_out;
            if alpha_f <= 0.015 {
                continue;
            }

            let base_color = sample_node_surface_color(
                (u, v),
                reverse,
                header_ratio,
                header_tint,
                body_fill,
                body_elevated,
                border_col,
                text_col,
                muted_col,
                canvas_bg,
                &g.pins,
                rnd(6),
            );
            let kind = rnd(7);
            let is_spark = kind > 0.92;
            let is_flake = !is_spark && kind > 0.70;

            let flash = ((1.0 - a * 5.0).clamp(0.0, 1.0)) * config.glow * 0.45;
            let color = if is_spark {
                blend_rgb(accent_bright, text_col, 0.55)
            } else if flash > 0.01 {
                blend_rgb(base_color, accent_bright, flash)
            } else {
                base_color
            };

            let size_scale = (1.0 - 0.68 * a * a).max(0.18);
            if is_spark {
                let r_core =
                    (scale * config.size * (0.32 + 0.38 * rnd(8)) * size_scale).clamp(0.7, 3.2);
                let a_u8 = (235.0 * alpha_f).round() as u8;
                if config.glow > 0.05 {
                    let halo_alpha = (72.0 * config.glow * alpha_f).round() as u8;
                    if halo_alpha > 0 {
                        renderer.draw_circle(
                            pos,
                            r_core * 2.4,
                            Some(color_with_alpha_u8(accent_bright, halo_alpha)),
                            None,
                        );
                    }
                }
                renderer.draw_circle(pos, r_core, Some(color_with_alpha_u8(color, a_u8)), None);
            } else if is_flake {
                let half =
                    (scale * config.size * (0.48 + 0.52 * rnd(8)) * size_scale).clamp(0.8, 4.2);
                let angle = rnd(9) * std::f32::consts::TAU + a * (2.6 + rnd(10) * 3.4) * sign;
                let (sin, cos) = angle.sin_cos();
                let ax = Vec2::new(cos, sin) * half;
                let ay = Vec2::new(-sin, cos) * (half * (0.45 + 0.45 * rnd(11)));
                let a_u8 = (215.0 * alpha_f).round() as u8;
                renderer.draw_polygon(
                    &[pos + ax + ay, pos - ax + ay, pos - ax - ay, pos + ax - ay],
                    Some(color_with_alpha_u8(color, a_u8)),
                    None,
                );
            } else {
                let r_dust =
                    (scale * config.size * (0.26 + 0.48 * rnd(8)) * size_scale).clamp(0.65, 3.0);
                let a_u8 = (205.0 * alpha_f).round() as u8;
                renderer.draw_circle(pos, r_dust, Some(color_with_alpha_u8(color, a_u8)), None);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sample_node_surface_color(
    (u, v): (f32, f32),
    reverse: bool,
    header_ratio: f32,
    header_tint: Color32,
    body_fill: Color32,
    body_elevated: Color32,
    border_col: Color32,
    text_col: Color32,
    muted_col: Color32,
    canvas_bg: Color32,
    pins: &[DissolvingNodePin],
    jitter: f32,
) -> Color32 {
    let x_norm = if reverse { u } else { 1.0 - u };
    if x_norm < 0.08 || x_norm > 0.92 {
        let on_right = x_norm > 0.5;
        for pin in pins {
            if pin.is_output == on_right && (v - pin.normalized_y).abs() < 0.08 {
                return pin.color;
            }
        }
    }
    if x_norm < 0.035 || x_norm > 0.965 || v < 0.03 || v > 0.97 {
        return blend_rgb(
            border_col,
            header_tint,
            if v <= header_ratio { 0.55 } else { 0.22 },
        );
    }
    if v <= header_ratio {
        if jitter > 0.78
            && x_norm > 0.08
            && x_norm < 0.68
            && v > header_ratio * 0.24
            && v < header_ratio * 0.76
        {
            return text_col;
        }
        return if jitter > 0.5 {
            blend_rgb(header_tint, text_col, (jitter - 0.5) * 0.24)
        } else {
            blend_rgb(header_tint, canvas_bg, (0.5 - jitter) * 0.30)
        };
    }
    if jitter > 0.86 && (x_norm < 0.42 || x_norm > 0.58) {
        return muted_col;
    }
    blend_rgb(body_fill, body_elevated, jitter)
}

#[inline]
fn color_with_alpha_u8(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

#[inline]
fn blend_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn value_noise2(x: f32, y: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let hash = |cx: i32, cy: i32| -> f32 {
        noise(
            (cx as u32).wrapping_mul(374_761_393) ^ (cy as u32).wrapping_mul(668_265_263),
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

fn fbm2(x: f32, y: f32) -> f32 {
    0.65 * value_noise2(x, y) + 0.35 * value_noise2(x * 2.1 + 13.7, y * 2.1 + 7.3)
}

fn noise(mut x: u32) -> f32 {
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphPinView, PinKey, PinShape};

    fn sample_node(id: u64) -> GraphNodeView {
        let key = NodeKey(id);
        GraphNodeView {
            key,
            title: format!("Node {id}"),
            subtitle: None,
            category: "Test".into(),
            position: Vec2::new(100.0, 80.0),
            size: Vec2::new(220.0, 130.0),
            header_color: Color32::from_rgb(64, 152, 232),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![GraphPinView {
                key: PinKey(id * 10 + 1),
                node: key,
                label: "In".into(),
                direction: PinDirection::Input,
                shape: PinShape::Circle,
                color: Color32::from_rgb(76, 209, 132),
                type_tag: "f32".into(),
                connected: true,
                has_inline_slot: false,
                local_offset: None,
            }],
            outputs: vec![GraphPinView {
                key: PinKey(id * 10 + 2),
                node: key,
                label: "Out".into(),
                direction: PinDirection::Output,
                shape: PinShape::Circle,
                color: Color32::from_rgb(245, 194, 66),
                type_tag: "f32".into(),
                connected: false,
                has_inline_slot: false,
                local_offset: None,
            }],
        }
    }

    #[test]
    fn default_dissolve_config_is_enabled_with_blueprint_defaults() {
        let cfg = DissolveConfig::default();
        assert!(cfg.enabled, "删除特效默认必须开启");
        assert!((cfg.duration - 0.85).abs() < 1e-5);
        assert!((cfg.particles - 520.0).abs() < 1e-5);
        assert!((cfg.drift - 115.0).abs() < 1e-5);
    }

    #[test]
    fn dissolve_lifecycle_spawns_advances_and_respects_toggle_and_reduced_motion() {
        let mut state = NodeDissolveState::new();
        let node = sample_node(1);
        let mut cfg = DissolveConfig::default();

        // Disabled toggle spawns nothing.
        cfg.enabled = false;
        assert!(!state.spawn_from_node(&node, 30.0, 10.0, 26.0, &cfg, false));
        assert!(!state.is_active());

        // Reduced motion spawns nothing.
        cfg.enabled = true;
        assert!(!state.spawn_from_node(&node, 30.0, 10.0, 26.0, &cfg, true));
        assert!(!state.is_active());

        // Normal spawn & advance to completion.
        assert!(state.spawn_from_node(&node, 30.0, 10.0, 26.0, &cfg, false));
        assert_eq!(state.ghosts().len(), 1);
        assert_eq!(state.ghosts()[0].pins.len(), 2);

        for _ in 0..5 {
            assert!(state.advance(0.1, &cfg, false));
        }
        assert!(state.is_active());
        for _ in 0..5 {
            state.advance(0.1, &cfg, false);
        }
        assert!(!state.is_active(), "超过 duration 后溶解残影应自动清理");

        // Toggling off mid-flight clears immediately.
        assert!(state.spawn_from_node(&node, 30.0, 10.0, 26.0, &cfg, false));
        cfg.enabled = false;
        assert!(state.advance(0.016, &cfg, false));
        assert!(!state.is_active());
    }
}
