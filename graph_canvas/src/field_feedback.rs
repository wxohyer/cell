//! Domain-agnostic distance-field pin micro-interactions (`PinFieldFeedback`).
//!
//! Provides two independent, toggleable distance-field responses while dragging a wire tip:
//! 1. **Compatible Pin Attraction (Magnetic Fusion)**: smoothly pulls the active wire tip toward
//!    nearby compatible pins (larger capture radius for execution/flow pins vs data pins) and
//!    blends the preview wire color toward the target pin with a soft highlight ramp.
//! 2. **Incompatible Pin Repulsion**: pushes the wire tip gently away from incompatible pins
//!    respecting a minimum gap and bounded brush displacement, emitting a red warning intensity
//!    channel so the user gets immediate tactile & visual feedback before release.
//!
//! Strictly domain-agnostic — zero dependency on `blueprint*`, `db`, or any VM crate.

use math::{Color32, Vec2};
use serde::{Deserialize, Serialize};

use crate::delegate::ConnectDecision;
use crate::model::PinKey;

/// Configuration for domain-agnostic pin attraction (fusion) and incompatible pin repulsion.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinFieldConfig {
    // --- Compatible Pin Attraction ---
    /// Master switch for compatible pin magnetic attraction.
    pub attraction_enabled: bool,
    /// Capture radius in world units for data pins (default `18.5`).
    pub data_attract_radius_world: f32,
    /// Capture radius in world units for execution/flow pins (default `48.0`).
    pub exec_attract_radius_world: f32,
    /// Magnetic pull strength for data pins (`0.0..=1.0`, default `0.20`).
    pub data_magnetic_pull: f32,
    /// Magnetic pull strength for execution/flow pins (`0.0..=1.0`, default `0.28`).
    pub exec_magnetic_pull: f32,
    /// Distance-field falloff softness (`0.05..=2.0`, default `0.45`).
    pub softness: f32,
    /// How strongly the dragged wire blends toward the target pin color (`0.0..=1.0`, default `0.65`).
    pub target_color_mix: f32,

    // --- Incompatible Pin Repulsion ---
    /// Master switch for incompatible pin/node repulsion.
    pub repulsion_enabled: bool,
    /// Repulsion field activation radius in world units (default `20.0`).
    pub repulsion_range_world: f32,
    /// Minimum enforced clearance gap from an incompatible pin center (default `0.1`).
    pub repulsion_min_gap_world: f32,
    /// Local push brush diameter/radius in world units (default `38.0`).
    pub brush_size_world: f32,
    /// Hard cap on total repulsion displacement in world units (default `15.08`).
    pub brush_limit_world: f32,
    /// Brush pressure factor (`0.0..=1.0`, default `0.67`).
    pub pressure: f32,
    /// Relaxation damping coefficient per iteration (`0.0..=1.0`, default `0.77`).
    pub coefficient: f32,
    /// Iterative constraint passes (`1..=6`, default `2`).
    pub iterations: u8,
}

impl Default for PinFieldConfig {
    fn default() -> Self {
        Self {
            attraction_enabled: true,
            data_attract_radius_world: 18.5,
            exec_attract_radius_world: 48.0,
            data_magnetic_pull: 0.20,
            exec_magnetic_pull: 0.28,
            softness: 0.45,
            target_color_mix: 0.65,
            repulsion_enabled: true,
            repulsion_range_world: 20.0,
            repulsion_min_gap_world: 0.1,
            brush_size_world: 38.0,
            brush_limit_world: 15.08,
            pressure: 0.67,
            coefficient: 0.77,
            iterations: 2,
        }
    }
}

/// One nearby pin evaluated by [`PinFieldFeedback::evaluate`].
#[derive(Clone, Debug)]
pub struct PinFieldCandidate {
    pub pin: PinKey,
    pub world_pos: Vec2,
    pub is_exec: bool,
    pub color: Color32,
    pub decision: ConnectDecision,
}

/// Resolved tip position, attraction/repulsion telemetry, and blended wire preview color.
#[derive(Clone, Debug, PartialEq)]
pub struct PinFieldOutcome {
    /// Final world-space wire tip after applying attraction and/or repulsion.
    pub resolved_world_tip: Vec2,
    /// Closest compatible pin currently pulling the tip, if any.
    pub attracted_pin: Option<PinKey>,
    /// Normalized attraction intensity (`0.0..=1.0`) for glow/highlight ramps.
    pub attraction_strength: f32,
    /// Closest incompatible pin currently repelling the tip, if any.
    pub repelled_pin: Option<PinKey>,
    /// Normalized repulsion intensity (`0.0..=1.0`) for red warning ring/wire feedback.
    pub repulsion_strength: f32,
    /// Smoothly blended wire preview color (source -> compatible target or red warning).
    pub blended_color: Color32,
}

fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Smoothstep helper `t * t * (3 - 2t)`.
#[inline]
fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates domain-agnostic compatible pin attraction & incompatible pin repulsion fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct PinFieldFeedback {
    pub config: PinFieldConfig,
}

impl PinFieldFeedback {
    pub fn new(config: PinFieldConfig) -> Self {
        Self { config }
    }

    /// Evaluates the field at `raw_world_tip` against `candidates` for a wire dragged from `source_color`.
    ///
    /// When both `attraction_enabled` and `repulsion_enabled` are `false`, returns
    /// `resolved_world_tip == raw_world_tip` with zero offset and untouched `source_color`.
    pub fn evaluate(
        &self,
        raw_world_tip: Vec2,
        source_color: Color32,
        candidates: &[PinFieldCandidate],
    ) -> PinFieldOutcome {
        let cfg = self.config;
        let mut tip = raw_world_tip;
        let mut attracted_pin = None;
        let mut attraction_strength = 0.0_f32;
        let mut attracted_color = source_color;

        // 1. Compatible pin magnetic attraction (strongest eligible candidate wins).
        if cfg.attraction_enabled {
            let softness = cfg.softness.clamp(0.05, 2.0);
            let mut best: Option<(&PinFieldCandidate, f32, f32)> = None;
            for cand in candidates {
                if !cand.decision.is_allowed() {
                    continue;
                }
                let radius = if cand.is_exec {
                    cfg.exec_attract_radius_world.max(1.0)
                } else {
                    cfg.data_attract_radius_world.max(1.0)
                };
                let dist = (cand.world_pos - raw_world_tip).length();
                if dist >= radius {
                    continue;
                }
                let norm = (1.0 - dist / radius).clamp(0.0, 1.0);
                // Softness shapes the magnetic ramp (lower softness -> sharper snap).
                let shaped = smoothstep01(norm).powf(softness.max(0.15));
                let pull_gain = if cand.is_exec {
                    cfg.exec_magnetic_pull.clamp(0.0, 1.0)
                } else {
                    cfg.data_magnetic_pull.clamp(0.0, 1.0)
                };
                let weight = (shaped * (0.35 + pull_gain * 1.4)).clamp(0.0, 1.0);
                if best.is_none_or(|(_, prev_w, _)| weight > prev_w) {
                    best = Some((cand, weight, shaped));
                }
            }

            if let Some((cand, pull_t, strength)) = best {
                tip = raw_world_tip + (cand.world_pos - raw_world_tip) * pull_t;
                attracted_pin = Some(cand.pin);
                attraction_strength = strength;
                attracted_color = cand.color;
            }
        }

        // 2. Incompatible pin repulsion (bounded iterative brush displacement).
        let mut repelled_pin = None;
        let mut repulsion_strength = 0.0_f32;
        if cfg.repulsion_enabled {
            let range = cfg.repulsion_range_world.max(0.5);
            let min_gap = cfg.repulsion_min_gap_world.max(0.0);
            let brush_r = cfg.brush_size_world.max(range);
            let limit = cfg.brush_limit_world.max(0.0);
            let pressure = cfg.pressure.clamp(0.0, 1.0);
            let coeff = cfg.coefficient.clamp(0.05, 1.0);
            let iters = cfg.iterations.clamp(1, 6);

            let origin = tip;
            for _ in 0..iters {
                let mut total_push = Vec2::ZERO;
                for cand in candidates {
                    if cand.decision.is_allowed() {
                        continue;
                    }
                    let delta = tip - cand.world_pos;
                    let dist = delta.length();
                    let effective_r = range.min(brush_r);
                    if dist >= effective_r {
                        continue;
                    }
                    let dir = if dist > 1.0e-4 {
                        delta / dist
                    } else {
                        Vec2::new(1.0, 0.0)
                    };
                    let target_dist = effective_r + min_gap;
                    let penetration = (target_dist - dist).max(0.0);
                    let falloff = smoothstep01(1.0 - dist / effective_r.max(1.0e-4));
                    let step = penetration * pressure * coeff * (0.4 + 0.6 * falloff);
                    total_push += dir * step;
                    if falloff > repulsion_strength {
                        repulsion_strength = falloff;
                        repelled_pin = Some(cand.pin);
                    }
                }

                tip += total_push;
                // Enforce hard displacement limit around pre-repulsion tip.
                let disp = tip - origin;
                let disp_len = disp.length();
                if limit > 0.0 && disp_len > limit {
                    tip = origin + disp * (limit / disp_len);
                }
            }
        }

        // 3. Color blend: compatible target tint vs red warning feedback.
        let warn_red = Color32::from_rgb(246, 68, 76);
        let blended_color = if repulsion_strength > 0.05 && attraction_strength <= 0.05 {
            lerp_color32(source_color, warn_red, (repulsion_strength * 0.85).clamp(0.0, 1.0))
        } else if attraction_strength > 0.01 {
            lerp_color32(
                source_color,
                attracted_color,
                (attraction_strength * cfg.target_color_mix.clamp(0.0, 1.0)).clamp(0.0, 1.0),
            )
        } else {
            source_color
        };

        PinFieldOutcome {
            resolved_world_tip: tip,
            attracted_pin,
            attraction_strength,
            repelled_pin,
            repulsion_strength,
            blended_color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_pin_attraction_pulls_tip_smoothly_and_blends_color() {
        let fb = PinFieldFeedback::default();
        let src_col = Color32::from_rgb(80, 160, 255);
        let tgt_col = Color32::from_rgb(76, 209, 132);
        let raw_tip = Vec2::new(100.0, 100.0);
        let cand = PinFieldCandidate {
            pin: PinKey(42),
            world_pos: Vec2::new(110.0, 100.0), // 10 world units away (< 18.5 data radius)
            is_exec: false,
            color: tgt_col,
            decision: ConnectDecision::Allow,
        };

        let out = fb.evaluate(raw_tip, src_col, &[cand]);
        assert_eq!(out.attracted_pin, Some(PinKey(42)));
        assert!(out.attraction_strength > 0.1);
        assert!(
            out.resolved_world_tip.x > raw_tip.x && out.resolved_world_tip.x <= 110.0,
            "tip should move smoothly toward compatible pin, got {:?}",
            out.resolved_world_tip
        );
        assert_ne!(out.blended_color, src_col, "color should blend toward target");
        assert_eq!(out.repelled_pin, None);
    }

    #[test]
    fn incompatible_pin_repulsion_pushes_away_within_brush_limit() {
        let fb = PinFieldFeedback::default();
        let src_col = Color32::from_rgb(80, 160, 255);
        let raw_tip = Vec2::new(105.0, 100.0);
        let cand = PinFieldCandidate {
            pin: PinKey(99),
            world_pos: Vec2::new(100.0, 100.0), // 5 units away (< 20.0 repulsion_range)
            is_exec: false,
            color: Color32::from_rgb(245, 194, 66),
            decision: ConnectDecision::Reject {
                reason: "Type mismatch".into(),
            },
        };

        let out = fb.evaluate(raw_tip, src_col, &[cand]);
        assert_eq!(out.repelled_pin, Some(PinKey(99)));
        assert!(out.repulsion_strength > 0.3);
        assert!(
            out.resolved_world_tip.x > raw_tip.x,
            "repulsion must push tip away (+X) from incompatible pin, got {:?}",
            out.resolved_world_tip
        );
        let disp = (out.resolved_world_tip - raw_tip).length();
        assert!(
            disp <= fb.config.brush_limit_world + 1.0e-3,
            "displacement {disp} must respect brush_limit_world {}",
            fb.config.brush_limit_world
        );
        assert!(
            out.blended_color.r() > src_col.r(),
            "repulsion must tint wire toward warning red"
        );
    }

    #[test]
    fn disabled_field_produces_zero_offset() {
        let fb = PinFieldFeedback::new(PinFieldConfig {
            attraction_enabled: false,
            repulsion_enabled: false,
            ..PinFieldConfig::default()
        });
        let src_col = Color32::from_rgb(92, 184, 255);
        let raw_tip = Vec2::new(104.0, 100.0);
        let candidates = vec![
            PinFieldCandidate {
                pin: PinKey(1),
                world_pos: Vec2::new(100.0, 100.0),
                is_exec: true,
                color: Color32::from_rgb(255, 255, 255),
                decision: ConnectDecision::Allow,
            },
            PinFieldCandidate {
                pin: PinKey(2),
                world_pos: Vec2::new(106.0, 100.0),
                is_exec: false,
                color: Color32::from_rgb(246, 68, 76),
                decision: ConnectDecision::Reject {
                    reason: "Incompatible".into(),
                },
            },
        ];

        let out = fb.evaluate(raw_tip, src_col, &candidates);
        assert_eq!(out.resolved_world_tip, raw_tip);
        assert_eq!(out.attracted_pin, None);
        assert_eq!(out.repelled_pin, None);
        assert_eq!(out.blended_color, src_col);
    }
}
