//! Legacy `Frame` 3-Tier Migration Bridge (`ZeroDraw` / `FlatRectFastPath` / `FullSurface`).
//!
//! Enables gradual, zero-regression migration from legacy [`crate::Frame`] to [`SurfaceStyle`]
//! and [`NodeDecorations`] without breaking existing containers or incurring unnecessary SDF ALU
//! on simple flat rectangles.

use math::Color32;

use crate::frame::{BackdropEffect, BlurEffect, Frame, FrameBrush};
use crate::style::Theme;
use crate::widgets::surface::decorations::{NodeDecorations, UiEffect};
use crate::widgets::surface::style::{CornerRadii, StrokeAlign, SurfaceStyle};

/// Three-tier render route for migrating legacy [`Frame`] instances.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum FrameMigrationRoute {
    /// No visible fill, stroke, shadow, or surface effects -> emit 0 draw calls.
    ZeroDraw,
    /// Solid fill + optional uniform/square thin border, no shadow/effects/independent radii ->
    /// keep lightweight flat-rect fast path.
    FlatRectFastPath,
    /// Shadows, independent corner radii, inner/outer effects, backdrop blur/glass, or layer blur ->
    /// route through single-pass SDF `Surface` + `NodeDecorations`.
    FullSurface,
}

#[inline]
fn has_visible_fill(frame: &Frame) -> bool {
    match frame.brush() {
        FrameBrush::None => false,
        FrameBrush::Solid(c) => c.a() > 0,
        FrameBrush::NineSlice(b) => b.tint.a() > 0,
        FrameBrush::SdfNineSlice(b) => b.fill.a() > 0 || b.stroke.is_some() || b.glow.is_some(),
    }
}

#[inline]
fn has_visible_stroke(frame: &Frame) -> bool {
    frame
        .stroke()
        .is_some_and(|s| s.width > 0.0 && s.color.a() > 0)
}

#[inline]
fn has_visible_shadow(frame: &Frame) -> bool {
    let sh = frame.shadow();
    sh.color.a() > 0
        && (sh.blur > 0.0
            || sh.spread.abs() > f32::EPSILON
            || sh.offset.length_squared() > f32::EPSILON)
}

#[inline]
fn has_independent_radii(frame: &Frame) -> bool {
    let r = frame.rounding();
    (r.top_left - r.top_right).abs() > 0.01
        || (r.top_left - r.bottom_right).abs() > 0.01
        || (r.top_left - r.bottom_left).abs() > 0.01
}

/// Classifies a legacy [`Frame`] into the optimal migration route (`ZeroDraw` / `FlatRectFastPath` / `FullSurface`).
pub fn classify_legacy_frame(frame: &Frame) -> FrameMigrationRoute {
    let fill = has_visible_fill(frame);
    let stroke = has_visible_stroke(frame);
    let shadow = has_visible_shadow(frame);
    let effects = frame.effects().is_some_and(|e| !e.is_empty());

    if !fill && !stroke && !shadow && !effects {
        return FrameMigrationRoute::ZeroDraw;
    }

    let is_plain_solid_or_none = matches!(frame.brush(), FrameBrush::None | FrameBrush::Solid(_));
    let thin_stroke = frame.stroke().is_none_or(|s| s.width <= 2.0);
    if is_plain_solid_or_none && thin_stroke && !shadow && !effects && !has_independent_radii(frame) {
        return FrameMigrationRoute::FlatRectFastPath;
    }

    FrameMigrationRoute::FullSurface
}

#[inline]
fn color_to_f32(c: Color32) -> [f32; 4] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}

impl SurfaceStyle {
    /// Converts a legacy [`Frame`] into an equivalent [`SurfaceStyle`] anchored to `theme`.
    pub fn from_legacy_frame(frame: &Frame, theme: &Theme) -> Self {
        let mut style = Self::from_theme(theme);
        style.radii = CornerRadii::from(frame.rounding());
        style.squircle = 0.0; // Preserve exact legacy circular arc corners by default
        style.fill_grad_strength = 0.0;
        style.glass_frost = 0.0;
        style.inner_glow.intensity = 0.0;
        style.inner_glow.hairline_strength = 0.0;
        style.outer_glow.intensity = 0.0;

        style.fill_color = match frame.brush() {
            FrameBrush::Solid(c) => color_to_f32(c),
            FrameBrush::SdfNineSlice(b) => color_to_f32(b.fill),
            FrameBrush::None | FrameBrush::NineSlice(_) => [0.0, 0.0, 0.0, 0.0],
        };

        if let Some(stroke) = frame.stroke().filter(|s| s.width > 0.0 && s.color.a() > 0) {
            style.stroke.width = stroke.width;
            style.stroke.align = StrokeAlign::Inside;
            style.stroke.color = color_to_f32(stroke.color);
            style.stroke.gradient_strength = 0.0;
        } else {
            style.stroke.width = 0.0;
            style.stroke.color = [0.0; 4];
        }

        let sh = frame.shadow();
        if has_visible_shadow(frame) {
            style.shadow.offset = [sh.offset.x, sh.offset.y];
            style.shadow.blur_radius = sh.blur.max(2.0);
            style.shadow.strength = (sh.color.a() as f32 / 255.0) * 1.25;
            style.shadow.ambient_tint_mix = 0.25;
        } else {
            style.shadow.strength = 0.0;
            style.shadow.blur_radius = 0.0;
            style.shadow.offset = [0.0, 0.0];
        }

        style
    }
}

impl NodeDecorations {
    /// Bridges a legacy [`Frame`] (including `SurfaceEffects`) into a three-tier [`NodeDecorations`].
    pub fn from_legacy_frame(frame: &Frame, theme: &Theme) -> Self {
        if classify_legacy_frame(frame) == FrameMigrationRoute::ZeroDraw {
            return Self::empty();
        }

        let mut dec = Self::empty().with_surface(SurfaceStyle::from_legacy_frame(frame, theme));

        if let Some(fx) = frame.effects() {
            if let Some(backdrop) = fx.backdrop {
                match backdrop {
                    BackdropEffect::BackgroundBlur { blur, saturation } => {
                        let radius = match blur {
                            BlurEffect::Uniform { radius } => radius,
                            BlurEffect::Progressive { start, end, .. } => start.max(end),
                        };
                        dec.push_effect(UiEffect::BackdropBlur {
                            radius,
                            saturation,
                            tint: None,
                        });
                    }
                    BackdropEffect::Glass {
                        refraction,
                        depth,
                        dispersion,
                        frost,
                        ..
                    } => {
                        dec.push_effect(UiEffect::GlassRefraction {
                            blur_radius: (frost.clamp(0.0, 1.0) * 28.0).max(4.0),
                            refract_strength: refraction,
                            edge_thickness: depth,
                            dispersion,
                            specular_intensity: 0.75,
                        });
                    }
                }
            }
            if let Some(layer_blur) = fx.layer_blur {
                let radius = match layer_blur {
                    BlurEffect::Uniform { radius } => radius,
                    BlurEffect::Progressive { start, end, .. } => start.max(end),
                };
                if radius > 0.0 {
                    dec.push_effect(UiEffect::LayerBlur { radius });
                }
            }
            if let Some(inner) = fx.inner_shadow.filter(|s| s.is_visible()) {
                dec.push_effect(UiEffect::SoftUiDualShadow {
                    highlight_strength: 0.35,
                    inset_mode: true,
                    depth: (inner.color.a() as f32 / 255.0).clamp(0.15, 1.2),
                });
            }
        }

        dec
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Shadow, SurfaceEffects};
    use crate::widgets::surface::decorations::EffectTier;
    use math::{CornerRadii as MathRadii, Stroke, Vec2};

    #[test]
    fn classifies_legacy_frames_across_all_three_routes() {
        assert_eq!(
            classify_legacy_frame(&Frame::none()),
            FrameMigrationRoute::ZeroDraw
        );

        let flat = Frame::none()
            .with_fill(Color32::from_rgb(30, 34, 42))
            .with_stroke(Stroke::new(1.0, Color32::from_rgb(60, 66, 80)))
            .with_rounding(8.0);
        assert_eq!(
            classify_legacy_frame(&flat),
            FrameMigrationRoute::FlatRectFastPath
        );

        let shadowed = flat.with_shadow(Shadow {
            offset: Vec2::new(0.0, 8.0),
            blur: 16.0,
            spread: 0.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
        });
        assert_eq!(
            classify_legacy_frame(&shadowed),
            FrameMigrationRoute::FullSurface
        );

        let asymmetric = Frame::none()
            .with_fill(Color32::from_rgb(30, 34, 42))
            .with_rounding(MathRadii::new(16.0, 16.0, 4.0, 4.0));
        assert_eq!(
            classify_legacy_frame(&asymmetric),
            FrameMigrationRoute::FullSurface
        );
    }

    #[test]
    fn bridges_legacy_frame_with_backdrop_and_layer_blur_into_node_decorations() {
        let theme = Theme::default();
        let fx = SurfaceEffects::default()
            .with_backdrop(Some(BackdropEffect::BackgroundBlur {
                blur: BlurEffect::Uniform { radius: 18.0 },
                saturation: 1.3,
            }))
            .with_layer_blur(Some(BlurEffect::Uniform { radius: 6.0 }));
        let frame = Frame::none()
            .with_fill(Color32::from_rgba_unmultiplied(24, 28, 36, 180))
            .with_rounding(14.0)
            .with_effects(Some(fx));

        assert_eq!(
            classify_legacy_frame(&frame),
            FrameMigrationRoute::FullSurface
        );
        let dec = NodeDecorations::from_legacy_frame(&frame, &theme);
        let cls = dec.classify();
        assert_eq!(cls.highest_tier, Some(EffectTier::ClassC));
        assert!(cls.needs_backdrop_pass);
        assert!(cls.needs_filter_layer);
        assert_eq!(cls.layer_blur_radius, Some(6.0));
    }
}
