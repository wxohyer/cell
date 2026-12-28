//! L3 Sparse Node Decorations, Three-Tier `UiEffect` Classification, and Container-Decoupled
//! Builder Modifiers (`DecoratedWidget<W>` / `WidgetDecorationsExt`).
//!
//! Architecture invariants:
//! - L1 layout containers (`LinearPanel`/`Column`/`Row`/`Grid`/`Stack`/`Padding`) stay pure.
//! - L2 `Surface` stays a pure visual primitive.
//! - L3 `NodeDecorations` attaches `Option<SurfaceStyle>` + `Option<Box<EffectStack>>` sparsely
//!   (95% of nodes hold `None` = zero heap allocation; 1–2 effects use inline storage inside the
//!   single `Box<EffectStack>` without a second `Vec` heap indirection).
//! - Three-tier effect routing:
//!   - **Class A** (zero RT, single-pass SDF inline): `InnerGlow`, `OuterGlow`, `BorderStroke`,
//!     `FocusRing`, `TopHairline`, `SoftUiDualShadow`.
//!   - **Class B** (backdrop pixel dependent — local capture + shared 1/2 -> 1/4 Dual Kawase
//!     pyramid, drawn BEFORE sharp children/text): `BackdropBlur`, `GlassRefraction`.
//!   - **Class C** (self + subtree pixel dependent — offscreen `FilterLayer` / sparse overlay):
//!     `LayerBlur`, `GroupOpacity`, `BorderBeam`, `CustomPostFx`.
//! - Hit-testing is strictly bound to `bounds()` (never inflated by shadow/glow expansion margins).

use cell_graphics::{SurfaceDrawCmd, SurfaceInstance, pack_rgba8_unorm};
use math::{Color32, CornerRadii as MathCornerRadii, Rect, Vec2};

use crate::frame::{BackdropEffect, BlurEffect, SurfaceEffects};
use crate::renderer::Renderer;
use crate::style::Theme;
use crate::widgets::surface::style::{
    CornerRadii, SurfaceFocusRing, SurfaceInnerGlow, SurfaceOuterGlow, SurfaceStroke, SurfaceStyle,
};
use crate::widgets::{
    EventContext, HitTestBehavior, LayoutConstraints, UiEvent, Widget, WidgetId,
    WidgetInvalidation, WidgetPolicy, WidgetRef,
};

/// Three-tier execution cost & GPU pass tier for [`UiEffect`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum EffectTier {
    /// Zero RT switch, single-pass SDF inline inside `Surface`.
    ClassA = 0,
    /// Backdrop pixel dependent: local capture + shared Dual Kawase pyramid before children.
    ClassB = 1,
    /// Subtree/self pixel dependent: offscreen `FilterLayer` post-fx or sparse overlay batch.
    ClassC = 2,
}

/// Unified three-tier visual effect descriptor attached to [`NodeDecorations`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UiEffect {
    // ---- Class A: zero RT, single-pass SDF inline ----
    InnerGlow(SurfaceInnerGlow),
    OuterGlow(SurfaceOuterGlow),
    BorderStroke(SurfaceStroke),
    FocusRing(SurfaceFocusRing),
    TopHairline {
        strength: f32,
    },
    /// Soft UI / Neumorphism dual shadow (reuses `surface_fx.w` + `focus_ring_geom.z` in `surface.wgsl`).
    SoftUiDualShadow {
        /// Top-left bright rim/shadow strength (`0.0..=1.5`).
        highlight_strength: f32,
        /// `true` = concave inset dual shadow; `false` = raised convex dual shadow.
        inset_mode: bool,
        /// Depth multiplier (`0.0..=1.5`, default `0.75`).
        depth: f32,
    },

    // ---- Class B: backdrop pixel dependent ----
    BackdropBlur {
        radius: f32,
        saturation: f32,
        tint: Option<Color32>,
    },
    GlassRefraction {
        blur_radius: f32,
        refract_strength: f32,
        edge_thickness: f32,
        dispersion: f32,
        specular_intensity: f32,
    },

    // ---- Class C: self + subtree pixel dependent ----
    LayerBlur {
        radius: f32,
    },
    GroupOpacity(f32),
    /// Animated running border beam rendered in a dedicated sparse overlay batch (not a container widget).
    BorderBeam {
        color_from: Color32,
        color_to: Color32,
        speed_rps: f32,
        width_px: f32,
        tail_ratio: f32,
    },
    CustomPostFx {
        id: u32,
        params: [f32; 4],
    },
}

impl UiEffect {
    /// Returns the execution tier (`ClassA`, `ClassB`, or `ClassC`).
    #[inline]
    pub const fn tier(&self) -> EffectTier {
        match self {
            Self::InnerGlow(_)
            | Self::OuterGlow(_)
            | Self::BorderStroke(_)
            | Self::FocusRing(_)
            | Self::TopHairline { .. }
            | Self::SoftUiDualShadow { .. } => EffectTier::ClassA,
            Self::BackdropBlur { .. } | Self::GlassRefraction { .. } => EffectTier::ClassB,
            Self::LayerBlur { .. }
            | Self::GroupOpacity(_)
            | Self::BorderBeam { .. }
            | Self::CustomPostFx { .. } => EffectTier::ClassC,
        }
    }
}

/// Inline-2 small effect stack stored inside `Option<Box<EffectStack>>`.
///
/// Avoids a second heap allocation (`Box<Vec<...>>`) for the common 1–2 effect case without
/// introducing external `smallvec` dependencies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectStack {
    inline: [Option<UiEffect>; 2],
    inline_len: u8,
    overflow: Vec<UiEffect>,
}

impl EffectStack {
    pub const fn new() -> Self {
        Self {
            inline: [None, None],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    pub fn push(&mut self, effect: UiEffect) {
        if (self.inline_len as usize) < self.inline.len() {
            self.inline[self.inline_len as usize] = Some(effect);
            self.inline_len += 1;
        } else {
            self.overflow.push(effect);
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inline_len as usize + self.overflow.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &UiEffect> {
        self.inline[..self.inline_len as usize]
            .iter()
            .flatten()
            .chain(self.overflow.iter())
    }

    pub fn clear(&mut self) {
        self.inline = [None, None];
        self.inline_len = 0;
        self.overflow.clear();
    }

    /// Replaces any existing `UiEffect::BorderBeam` entries with `next` (or removes them if `None`).
    pub fn set_border_beam(&mut self, next: Option<UiEffect>) {
        let mut kept = Vec::new();
        for fx in self.iter().copied() {
            if !matches!(fx, UiEffect::BorderBeam { .. }) {
                kept.push(fx);
            }
        }
        self.clear();
        for fx in kept {
            self.push(fx);
        }
        if let Some(beam) = next {
            self.push(beam);
        }
    }
}

/// Classification summary produced by [`classify_effects`] for the render planner.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct EffectClassification {
    pub has_class_a: bool,
    pub backdrop: Option<UiEffect>,
    pub layer_blur_radius: Option<f32>,
    pub group_opacity: Option<f32>,
    pub border_beam: Option<UiEffect>,
    pub custom_post_fx: Option<(u32, [f32; 4])>,
    pub needs_backdrop_pass: bool,
    pub needs_filter_layer: bool,
    pub highest_tier: Option<EffectTier>,
}

/// Declarative / theme-reactive preset base for [`SurfaceThemeBinding`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Default)]
pub enum SurfacePreset {
    #[default]
    Default,
    Card,
    Elevated,
    FloatingWindow,
    Glass,
    Soft,
}

impl SurfacePreset {
    /// Resolves this preset against the active [`Theme`].
    pub fn resolve(self, theme: &Theme) -> SurfaceStyle {
        match self {
            Self::Default => SurfaceStyle::from_theme(theme),
            Self::Card => {
                let mut s = SurfaceStyle::from_theme(theme);
                s.radii = CornerRadii::all(12.0);
                s.shadow.blur_radius = 18.0;
                s.shadow.offset = [0.0, 8.0];
                s.shadow.strength = 0.55;
                s
            }
            Self::Elevated => {
                let mut s = SurfaceStyle::from_theme(theme);
                s.radii = CornerRadii::all(20.0);
                s.shadow.blur_radius = 28.0;
                s.shadow.offset = [0.0, 14.0];
                s.shadow.strength = 0.78;
                s
            }
            Self::FloatingWindow => SurfaceStyle::floating_window(theme),
            Self::Glass => {
                let mut s = SurfaceStyle::from_theme(theme);
                s.radii = CornerRadii::all(14.0);
                s.fill_color[3] = 0.62;
                s.glass_frost = 0.45;
                s.inner_glow.hairline_strength = 0.9;
                s
            }
            Self::Soft => {
                let mut s = SurfaceStyle::from_theme(theme);
                s.radii = CornerRadii::all(14.0);
                s.stroke.width = 0.0;
                s.fill_grad_strength = 0.0;
                s.glass_frost = 0.0;
                s
            }
        }
    }
}

/// Theme-reactive [`SurfaceStyle`] recipe storing a base [`SurfacePreset`] plus explicit overrides
/// so [`DecoratedWidget::apply_theme`] can re-resolve colors cleanly on Dark <-> Light switches.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SurfaceThemeBinding {
    pub preset: SurfacePreset,
    pub radii: Option<CornerRadii>,
    pub fill_color: Option<[f32; 4]>,
    pub stroke_color: Option<[f32; 4]>,
    pub stroke_width: Option<f32>,
    pub opacity: Option<f32>,
    pub squircle: Option<f32>,
    pub glass_frost: Option<f32>,
}

impl SurfaceThemeBinding {
    pub const fn new(preset: SurfacePreset) -> Self {
        Self {
            preset,
            radii: None,
            fill_color: None,
            stroke_color: None,
            stroke_width: None,
            opacity: None,
            squircle: None,
            glass_frost: None,
        }
    }

    /// Rebuilds the concrete [`SurfaceStyle`] for `theme`, re-applying explicit overrides.
    pub fn resolve(&self, theme: &Theme) -> SurfaceStyle {
        let mut s = self.preset.resolve(theme);
        if let Some(radii) = self.radii {
            s.radii = radii;
        }
        if let Some(fill) = self.fill_color {
            s.fill_color = fill;
        }
        if let Some(stroke) = self.stroke_color {
            s.stroke.color = stroke;
        }
        if let Some(w) = self.stroke_width {
            s.stroke.width = w;
        }
        if let Some(alpha) = self.opacity {
            s.fill_color[3] = alpha;
        }
        if let Some(sq) = self.squircle {
            s.squircle = sq;
        }
        if let Some(frost) = self.glass_frost {
            s.glass_frost = frost;
        }
        s
    }
}

/// Sparse L3 visual decoration bundle attachable to any widget or pure layout container.
///
/// When `surface.is_none() && effects.is_none()`, incurs zero heap allocations and zero draw calls.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeDecorations {
    pub surface: Option<SurfaceStyle>,
    /// Optional theme-reactive binding that re-resolves `surface` whenever `apply_theme` runs.
    pub surface_theme: Option<SurfaceThemeBinding>,
    pub effects: Option<Box<EffectStack>>,
    /// Optional padding hint (px) used to compute concentric inner radii `R_inner = max(R_outer - pad, 0)`.
    pub concentric_padding: Option<f32>,
}

impl NodeDecorations {
    pub const fn empty() -> Self {
        Self {
            surface: None,
            surface_theme: None,
            effects: None,
            concentric_padding: None,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.surface.is_none() && self.effects.as_ref().is_none_or(|s| s.is_empty())
    }

    pub fn with_surface(mut self, style: SurfaceStyle) -> Self {
        self.surface = Some(style);
        self.surface_theme = None;
        self
    }

    pub fn with_themed_surface(mut self, binding: SurfaceThemeBinding, theme: &Theme) -> Self {
        self.surface = Some(binding.resolve(theme));
        self.surface_theme = Some(binding);
        self
    }

    /// Re-resolves theme-bound surface decorations when the active theme changes.
    pub fn apply_theme(&mut self, theme: &Theme) {
        if let Some(binding) = self.surface_theme {
            self.surface = Some(binding.resolve(theme));
        }
    }

    pub fn with_effect(mut self, effect: UiEffect) -> Self {
        self.push_effect(effect);
        self
    }

    pub fn with_concentric_padding(mut self, padding_px: f32) -> Self {
        self.concentric_padding = Some(padding_px.max(0.0));
        self
    }

    pub fn push_effect(&mut self, effect: UiEffect) {
        self.effects
            .get_or_insert_with(|| Box::new(EffectStack::new()))
            .push(effect);
    }

    pub fn iter_effects(&self) -> impl Iterator<Item = &UiEffect> {
        self.effects.as_deref().into_iter().flat_map(EffectStack::iter)
    }

    pub fn border_beam(&self) -> Option<UiEffect> {
        self.iter_effects()
            .copied()
            .find(|fx| matches!(fx, UiEffect::BorderBeam { .. }))
    }

    pub fn set_border_beam(&mut self, next: Option<UiEffect>) {
        if let Some(stack) = self.effects.as_deref_mut() {
            stack.set_border_beam(next);
        } else if let Some(beam) = next {
            self.push_effect(beam);
        }
    }

    /// Computes concentric inner corner radii for child surfaces: `R_inner = max(R_outer - padding, 0)`.
    pub fn concentric_inner_radii(&self, padding_px: f32) -> CornerRadii {
        self.surface
            .map(|s| s.radii.concentric_inset(padding_px))
            .unwrap_or(CornerRadii::ZERO)
    }

    /// Classifies attached effects into Class A / B / C planner flags.
    pub fn classify(&self) -> EffectClassification {
        classify_effects(self)
    }

    /// Classifies attached effects with single-leaf `GroupOpacity` zero-RT optimization:
    /// when `is_single_leaf` is true and no `LayerBlur` / `CustomPostFx` is present,
    /// `GroupOpacity` folds directly into `SurfaceInstance.opacity_mul` without allocating a `FilterLayer` RT.
    pub fn classify_for_leaf(&self, is_single_leaf: bool) -> EffectClassification {
        let mut cls = classify_effects(self);
        if is_single_leaf
            && cls.layer_blur_radius.is_none()
            && cls.custom_post_fx.is_none()
            && cls.group_opacity.is_some()
        {
            cls.needs_filter_layer = false;
            if cls.highest_tier == Some(EffectTier::ClassC) && cls.border_beam.is_none() {
                cls.highest_tier = if cls.needs_backdrop_pass {
                    Some(EffectTier::ClassB)
                } else if cls.has_class_a {
                    Some(EffectTier::ClassA)
                } else {
                    None
                };
            }
        }
        cls
    }

    /// Applies all Class A effects directly onto a 240B [`SurfaceInstance`] in-place (zero RT).
    pub fn apply_class_a_to_instance(&self, inst: &mut SurfaceInstance) {
        for fx in self.iter_effects() {
            match *fx {
                UiEffect::InnerGlow(ig) => {
                    inst.inner_spec = [
                        ig.intensity.max(0.0),
                        ig.spread_px.max(1.0),
                        ig.light_angle_deg.to_radians(),
                        ig.warmth.clamp(-1.0, 1.0),
                    ];
                    inst.edge_cfg[1] = ig.hairline_strength.max(0.0);
                }
                UiEffect::OuterGlow(og) => {
                    inst.outer_glow = [og.color[0], og.color[1], og.color[2], og.intensity.max(0.0)];
                    inst.edge_cfg[0] = og.radius_px.max(1.0);
                }
                UiEffect::BorderStroke(st) => {
                    inst.shape_cfg[1] = st.width.max(0.0);
                    inst.shape_cfg[2] = st.align.as_f32();
                    inst.stroke_color = st.color;
                    inst.edge_cfg[2] = st.gradient_strength.clamp(0.0, 1.0);
                }
                UiEffect::FocusRing(fr) => {
                    inst.focus_ring_cfg = [fr.color[0], fr.color[1], fr.color[2], 1.0];
                    inst.focus_ring_geom[0] = fr.gap_px.max(0.0);
                    inst.focus_ring_geom[1] = fr.width_px.max(0.0);
                }
                UiEffect::TopHairline { strength } => {
                    inst.edge_cfg[1] = strength.max(0.0);
                }
                UiEffect::SoftUiDualShadow {
                    highlight_strength,
                    inset_mode,
                    depth,
                } => {
                    let hi = highlight_strength.clamp(0.0, 1.5);
                    let d = depth.clamp(0.0, 1.5);
                    if inset_mode {
                        inst.surface_fx[3] = hi;
                        inst.focus_ring_geom[2] = d;
                    } else {
                        // Convex Soft UI: modulate top-left highlight and key shadow relief by `depth`
                        // (normalized so default depth ~0.8 preserves baseline elevation).
                        let relief = (0.35 + 0.85 * d).clamp(0.2, 1.8);
                        inst.surface_fx[3] = (hi * relief).clamp(0.0, 1.5);
                        inst.focus_ring_geom[2] = 0.0;
                        inst.shadow_offset[0] *= relief;
                        inst.shadow_offset[1] *= relief;
                        inst.shadow_offset[2] = (inst.shadow_offset[2] * (0.65 + 0.45 * d)).clamp(2.0, 96.0);
                        inst.shadow_offset[3] = (inst.shadow_offset[3] * relief).clamp(0.0, 1.5);
                    }
                }
                UiEffect::BackdropBlur { .. }
                | UiEffect::GlassRefraction { .. }
                | UiEffect::LayerBlur { .. }
                | UiEffect::GroupOpacity(_)
                | UiEffect::BorderBeam { .. }
                | UiEffect::CustomPostFx { .. } => {}
            }
        }
    }

    /// Emits a deterministic [`SurfaceDrawCmd`] plan for this node (useful for planner inspection & tests).
    pub fn plan_draw_cmds(
        &self,
        rect: Rect,
        instance_index: u32,
        clip_idx: u16,
        group_id: u32,
    ) -> Vec<SurfaceDrawCmd> {
        let cls = self.classify();
        let mut cmds = Vec::new();
        let bounds_arr = [rect.min.x, rect.min.y, rect.max.x, rect.max.y];
        let radii_arr = self
            .surface
            .map(|s| s.radii.to_array())
            .unwrap_or([0.0; 4]);

        if cls.needs_filter_layer {
            cmds.push(SurfaceDrawCmd::BeginFilterLayer {
                layer_id: group_id,
                bounds: bounds_arr,
                blur_radius: cls.layer_blur_radius.unwrap_or(0.0),
                opacity: cls.group_opacity.unwrap_or(1.0),
            });
        }

        if let Some(backdrop) = cls.backdrop {
            match backdrop {
                UiEffect::BackdropBlur { radius, .. } => {
                    cmds.push(SurfaceDrawCmd::BackdropCapture {
                        group_id,
                        bounds: bounds_arr,
                        max_blur_px: radius.clamp(1.0, 100.0),
                        need_sharp_src: false,
                    });
                    cmds.push(SurfaceDrawCmd::BackdropComposite {
                        group_id,
                        rect: bounds_arr,
                        radii: radii_arr,
                        is_glass: false,
                    });
                }
                UiEffect::GlassRefraction { blur_radius, .. } => {
                    cmds.push(SurfaceDrawCmd::BackdropCapture {
                        group_id,
                        bounds: bounds_arr,
                        max_blur_px: blur_radius.clamp(4.0, 100.0),
                        need_sharp_src: true,
                    });
                    cmds.push(SurfaceDrawCmd::BackdropComposite {
                        group_id,
                        rect: bounds_arr,
                        radii: radii_arr,
                        is_glass: true,
                    });
                }
                _ => {}
            }
        }

        if self.surface.is_some() || cls.has_class_a {
            cmds.push(SurfaceDrawCmd::Surface {
                instance_index,
                clip_idx,
            });
        }

        if let Some(UiEffect::BorderBeam {
            color_from,
            color_to,
            speed_rps,
            width_px,
            tail_ratio,
        }) = cls.border_beam
        {
            let to_arr = |c: Color32| {
                [
                    c.r() as f32 / 255.0,
                    c.g() as f32 / 255.0,
                    c.b() as f32 / 255.0,
                    c.a() as f32 / 255.0,
                ]
            };
            cmds.push(SurfaceDrawCmd::BorderBeamOverlay {
                rect: bounds_arr,
                radii: radii_arr,
                color_from_rgba8: pack_rgba8_unorm(to_arr(color_from)),
                color_to_rgba8: pack_rgba8_unorm(to_arr(color_to)),
                width_px,
                speed_rps,
                tail_ratio,
            });
        }

        if cls.needs_filter_layer {
            cmds.push(SurfaceDrawCmd::EndFilterLayer { layer_id: group_id });
        }

        cmds
    }
}

/// Pure function classifying a node's [`NodeDecorations`] into Class A / B / C pass requirements.
pub fn classify_effects(decorations: &NodeDecorations) -> EffectClassification {
    let mut cls = EffectClassification::default();
    let mut promote = |tier: EffectTier| {
        cls.highest_tier = Some(match cls.highest_tier {
            Some(cur) if cur >= tier => cur,
            _ => tier,
        });
    };

    if decorations.surface.is_some() {
        cls.has_class_a = true;
        promote(EffectTier::ClassA);
    }

    for fx in decorations.iter_effects() {
        promote(fx.tier());
        match *fx {
            UiEffect::InnerGlow(_)
            | UiEffect::OuterGlow(_)
            | UiEffect::BorderStroke(_)
            | UiEffect::FocusRing(_)
            | UiEffect::TopHairline { .. }
            | UiEffect::SoftUiDualShadow { .. } => {
                cls.has_class_a = true;
            }
            UiEffect::BackdropBlur { radius, .. } if radius > 0.0 => {
                if cls.backdrop.is_none() {
                    cls.backdrop = Some(*fx);
                    cls.needs_backdrop_pass = true;
                }
            }
            UiEffect::GlassRefraction { .. } => {
                if cls.backdrop.is_none() {
                    cls.backdrop = Some(*fx);
                    cls.needs_backdrop_pass = true;
                }
            }
            UiEffect::LayerBlur { radius } if radius > 0.0 => {
                cls.layer_blur_radius = Some(
                    cls.layer_blur_radius
                        .map_or(radius, |prev| prev.max(radius)),
                );
                cls.needs_filter_layer = true;
            }
            UiEffect::GroupOpacity(alpha) => {
                let a = alpha.clamp(0.0, 1.0);
                cls.group_opacity = Some(cls.group_opacity.map_or(a, |prev| prev * a));
                if a < 0.999 {
                    cls.needs_filter_layer = true;
                }
            }
            UiEffect::BorderBeam { .. } => {
                if cls.border_beam.is_none() {
                    cls.border_beam = Some(*fx);
                }
            }
            UiEffect::CustomPostFx { id, params } => {
                cls.custom_post_fx = Some((id, params));
                cls.needs_filter_layer = true;
            }
            UiEffect::BackdropBlur { .. } | UiEffect::LayerBlur { .. } => {}
        }
    }

    cls
}

/// Pure L3 visual decorator wrapping ANY L1 layout container or leaf widget without creating
/// a monolithic `SurfaceContainer`.
///
/// Layout is delegated 100% to `inner`; hit-testing stays strictly inside `bounds()` (isolated
/// from shadow/glow expansion margins).
pub struct DecoratedWidget<W> {
    id: WidgetId,
    inner: W,
    decorations: NodeDecorations,
    bounds: Rect,
    dirty: bool,
}

impl<W: Widget> DecoratedWidget<W> {
    pub fn new(inner: W, decorations: NodeDecorations) -> Self {
        Self {
            id: WidgetId::new_v4(),
            inner,
            decorations,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn surface(mut self, style: SurfaceStyle) -> Self {
        self.decorations.surface = Some(style);
        self.dirty = true;
        self
    }

    pub fn effect(mut self, effect: UiEffect) -> Self {
        self.decorations.push_effect(effect);
        self.dirty = true;
        self
    }

    pub fn concentric_padding(mut self, padding_px: f32) -> Self {
        self.decorations.concentric_padding = Some(padding_px.max(0.0));
        self.dirty = true;
        self
    }

    pub fn decorations(&self) -> &NodeDecorations {
        &self.decorations
    }

    pub fn decorations_mut(&mut self) -> &mut NodeDecorations {
        self.dirty = true;
        &mut self.decorations
    }

    pub fn inner(&self) -> &W {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Hit-test check strictly bounded to layout geometry (isolated from shadow/glow margins).
    #[inline]
    pub fn contains_hit_point(&self, point: Vec2) -> bool {
        point.x >= self.bounds.min.x && point.x <= self.bounds.max.x && point.y >= self.bounds.min.y && point.y <= self.bounds.max.y
    }

    /// Renders this decorated node with explicit shared backdrop snapshot control so sibling
    /// Class B cards in a coalesced [`BackdropGroupPlan`] can share 1 `O(1)` backdrop capture.
    pub fn render_with_shared_backdrop(
        &self,
        renderer: &mut Renderer,
        emit_snapshot: bool,
        group_id: u32,
    ) {
        render_decorated_node(
            self.bounds,
            &self.decorations,
            renderer,
            emit_snapshot,
            group_id,
            |r| self.inner.render(r),
        );
    }
}

/// Renders a decorated UI region through the three-tier Class A / B / C pipeline.
pub fn render_decorated_node(
    rect: Rect,
    decorations: &NodeDecorations,
    renderer: &mut Renderer,
    emit_snapshot: bool,
    group_id: u32,
    render_inner: impl FnOnce(&mut Renderer),
) {
    render_decorated_surface(
        rect,
        None,
        decorations,
        renderer,
        emit_snapshot,
        group_id,
        render_inner,
    );
}

/// Renders a decorated UI region with an optional pre-built animated [`SurfaceInstance`]
/// (preserving Spring Motion scale, lift, and pointer specular) through the Class A / B / C pipeline.
pub fn render_decorated_surface(
    rect: Rect,
    pre_built_instance: Option<SurfaceInstance>,
    decorations: &NodeDecorations,
    renderer: &mut Renderer,
    emit_snapshot: bool,
    group_id: u32,
    render_inner: impl FnOnce(&mut Renderer),
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    if decorations.is_empty() && pre_built_instance.is_none() {
        render_inner(renderer);
        return;
    }

    let cls = decorations.classify();
    let mut filter_layer_id = None;

    // 1) Class C: Open offscreen FilterLayer if LayerBlur is requested.
    if let Some(radius) = cls.layer_blur_radius.filter(|&r| r > 0.0) {
        filter_layer_id = renderer.begin_filter_layer(rect, BlurEffect::Uniform { radius });
    }

    // 2) Class B: Draw refracted / blurred backdrop base BEFORE sharp child controls & text.
    let radii = decorations
        .surface
        .map(|s| s.radii)
        .unwrap_or(CornerRadii::ZERO);
    let (effective_rect, math_radii): (Rect, MathCornerRadii) =
        if let Some(inst) = pre_built_instance {
            let cx = inst.rect[0];
            let cy = inst.rect[1];
            let hw = inst.rect[2].max(0.0);
            let hh = inst.rect[3].max(0.0);
            (
                Rect::from_min_max(Vec2::new(cx - hw, cy - hh), Vec2::new(cx + hw, cy + hh)),
                MathCornerRadii {
                    top_left: inst.corner_radii[0],
                    top_right: inst.corner_radii[1],
                    bottom_right: inst.corner_radii[2],
                    bottom_left: inst.corner_radii[3],
                },
            )
        } else {
            (rect, radii.into())
        };
    let effective_squircle = pre_built_instance
        .as_ref()
        .map(|inst| inst.shape_cfg[0])
        .or_else(|| decorations.surface.map(|s| s.squircle))
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    if let Some(backdrop) = cls.backdrop {
        let mut fx = SurfaceEffects::default();
        let mut tint_fill = None;
        match backdrop {
            UiEffect::BackdropBlur {
                radius,
                saturation,
                tint,
            } => {
                fx.backdrop = Some(BackdropEffect::BackgroundBlur {
                    blur: BlurEffect::Uniform { radius },
                    saturation,
                });
                tint_fill = tint;
            }
            UiEffect::GlassRefraction {
                blur_radius,
                refract_strength,
                edge_thickness,
                dispersion,
                ..
            } => {
                // `BackdropEffect::Glass::depth` expects a normalized [0.0, 1.0] bevel factor
                // (not raw pixel thickness), otherwise bevel_width saturates to 42% of the card
                // and produces a 45-degree diagonal interior crease.
                let normalized_depth = (edge_thickness / 100.0).clamp(0.06, 0.35);
                fx.backdrop = Some(BackdropEffect::Glass {
                    refraction: refract_strength,
                    depth: normalized_depth,
                    dispersion,
                    frost: (blur_radius / 28.0).clamp(0.0, 1.0),
                    angle_deg: -45.0,
                });
            }
            _ => {}
        }
        renderer.draw_rounded_surface_with_shared_backdrop_squircle(
            effective_rect,
            math_radii,
            effective_squircle,
            tint_fill,
            None,
            None,
            Some(fx),
            emit_snapshot,
            group_id,
        );
    }

    // 3) Class A: Single-pass analytic SDF Surface (zero RT switch).
    if let Some(mut instance) = pre_built_instance {
        if let Some(op) = cls.group_opacity {
            instance.concentric_cfg[3] = (instance.concentric_cfg[3] * op).clamp(0.0, 1.0);
        }
        decorations.apply_class_a_to_instance(&mut instance);
        renderer.draw_surface(instance);
    } else if decorations.surface.is_some() || cls.has_class_a {
        let base_style = decorations.surface.unwrap_or_default();
        let opacity_mul = cls.group_opacity.unwrap_or(1.0);
        let mut instance = base_style.build_instance(
            rect,
            1.0,
            0.0,
            Vec2::ZERO,
            0.0,
            0.0,
            0.0,
            opacity_mul,
            false,
            decorations.concentric_padding.unwrap_or(0.0),
        );
        decorations.apply_class_a_to_instance(&mut instance);
        renderer.draw_surface(instance);
    }

    // 4) Render sharp child controls / text on top of backdrop & surface.
    render_inner(renderer);

    // 4.5) Class C sparse overlay: BorderBeam drawn above children in its own instanced batch.
    if let Some(UiEffect::BorderBeam {
        color_from,
        color_to,
        speed_rps,
        width_px,
        tail_ratio,
    }) = cls.border_beam
    {
        renderer.draw_border_beam_with_squircle(
            effective_rect,
            math_radii,
            effective_squircle,
            color_from,
            color_to,
            width_px,
            speed_rps,
            tail_ratio,
        );
    }

    // 5) Close offscreen FilterLayer if opened.
    if let Some(id) = filter_layer_id {
        renderer.end_filter_layer(id);
    }
}

impl DecoratedWidget<WidgetRef> {
    /// Wraps a type-erased [`WidgetRef`] with L3 [`NodeDecorations`] (used by XML/DSL
    /// declarative `surface="..."` / `effect="..."` expansion).
    pub fn new_boxed(inner: WidgetRef, decorations: NodeDecorations) -> Self {
        let bounds = inner.bounds();
        Self {
            id: WidgetId::new_v4(),
            inner,
            decorations,
            bounds,
            dirty: true,
        }
    }

    pub fn decorations(&self) -> &NodeDecorations {
        &self.decorations
    }

    pub fn decorations_mut(&mut self) -> &mut NodeDecorations {
        self.dirty = true;
        &mut self.decorations
    }

    pub fn inner(&self) -> &dyn Widget {
        self.inner.as_ref()
    }

    pub fn inner_mut(&mut self) -> &mut dyn Widget {
        self.inner.as_mut()
    }

    pub fn render_with_shared_backdrop(
        &self,
        renderer: &mut Renderer,
        emit_snapshot: bool,
        group_id: u32,
    ) {
        render_decorated_node(
            self.bounds,
            &self.decorations,
            renderer,
            emit_snapshot,
            group_id,
            |r| self.inner.render(r),
        );
    }
}

/// Coalesced same-layer Class B backdrop snapshot plan (`O(N)` cards -> `O(1)` shared Dual Kawase pyramid).
#[derive(Clone, Debug, PartialEq)]
pub struct BackdropGroupPlan {
    pub group_id: u32,
    /// Union bounding box expanded by `max_blur_px` for a single shared backdrop capture.
    pub union_bounds: Rect,
    pub max_blur_px: f32,
    pub need_sharp_src: bool,
    /// Indices into the input slice belonging to this shared backdrop group.
    pub member_indices: Vec<usize>,
}

/// Coalesces sibling same-layer Class B (`BackdropBlur` / `GlassRefraction`) nodes into a single
/// shared [`BackdropGroupPlan`] so N sibling glass cards emit 1 backdrop snapshot instead of N.
pub fn coalesce_backdrop_groups(
    items: &[(Rect, &NodeDecorations)],
    group_id: u32,
) -> Option<BackdropGroupPlan> {
    let mut min_pt = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut max_pt = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut max_blur = 0.0_f32;
    let mut need_sharp_src = false;
    let mut members = Vec::new();

    for (idx, (rect, dec)) in items.iter().enumerate() {
        let cls = dec.classify();
        let Some(backdrop) = cls.backdrop else {
            continue;
        };
        let (blur, sharp) = match backdrop {
            UiEffect::BackdropBlur { radius, .. } => (radius.clamp(1.0, 100.0), false),
            UiEffect::GlassRefraction {
                blur_radius,
                refract_strength,
                ..
            } => (
                (blur_radius.clamp(4.0, 100.0) + refract_strength.clamp(0.0, 1.0) * 44.0).ceil(),
                true,
            ),
            _ => continue,
        };
        min_pt = Vec2::new(min_pt.x.min(rect.min.x), min_pt.y.min(rect.min.y));
        max_pt = Vec2::new(max_pt.x.max(rect.max.x), max_pt.y.max(rect.max.y));
        max_blur = max_blur.max(blur);
        need_sharp_src |= sharp;
        members.push(idx);
    }

    if members.is_empty() {
        return None;
    }

    let pad = Vec2::splat(max_blur);
    Some(BackdropGroupPlan {
        group_id,
        union_bounds: Rect::from_min_max(min_pt - pad, max_pt + pad),
        max_blur_px: max_blur,
        need_sharp_src,
        member_indices: members,
    })
}

impl<W: Widget + 'static> Widget for DecoratedWidget<W> {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.inner.preferred_size()
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.inner.measure(constraints)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.inner.layout(origin, max_size);
        self.bounds = self.inner.bounds();
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            self.inner.invalidation()
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.inner.mark_clean();
    }

    fn widget_policy(&self) -> WidgetPolicy {
        let mut policy = self.inner.widget_policy();
        // Keep decorator transparent to pointer hit-testing so inner layout/controls receive events directly.
        policy.hit_test_behavior = HitTestBehavior::ChildrenOnly;
        if self.decorations.classify().border_beam.is_some() {
            policy.needs_frame = true;
        }
        policy
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.inner);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.inner);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.decorations.apply_theme(theme);
        self.inner.apply_theme(theme);
        self.dirty = true;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.inner.handle_event(ctx, event);
    }


    fn render(&self, renderer: &mut Renderer) {
        self.render_with_shared_backdrop(renderer, true, self.id.as_u64_pair().0 as u32);
    }
}

impl Widget for DecoratedWidget<WidgetRef> {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.inner.preferred_size()
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.inner.measure(constraints)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.inner.layout(origin, max_size);
        self.bounds = self.inner.bounds();
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            self.inner.invalidation()
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.inner.mark_clean();
    }

    fn widget_policy(&self) -> WidgetPolicy {
        let mut policy = self.inner.widget_policy();
        policy.hit_test_behavior = HitTestBehavior::ChildrenOnly;
        if self.decorations.classify().border_beam.is_some() {
            policy.needs_frame = true;
        }
        policy
    }


    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.inner.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.inner.as_mut());
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.decorations.apply_theme(theme);
        self.inner.apply_theme(theme);
        self.dirty = true;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.inner.handle_event(ctx, event);
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_with_shared_backdrop(renderer, true, self.id.as_u64_pair().0 as u32);
    }
}

/// Chainable Rust Builder extension for attaching L3 `Surface` / `UiEffect` decorations
/// to any pure L1 container (`LinearPanel`, `Grid`, `Stack`, `Padding`) or leaf widget.
pub trait WidgetDecorationsExt: Widget + Sized {
    fn surface(self, style: SurfaceStyle) -> DecoratedWidget<Self> {
        DecoratedWidget::new(self, NodeDecorations::empty().with_surface(style))
    }

    fn effect(self, effect: UiEffect) -> DecoratedWidget<Self> {
        DecoratedWidget::new(self, NodeDecorations::empty().with_effect(effect))
    }

    fn decorations(self, decorations: NodeDecorations) -> DecoratedWidget<Self> {
        DecoratedWidget::new(self, decorations)
    }
}

impl<W: Widget + Sized> WidgetDecorationsExt for W {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Text, TextStyle};

    #[test]
    fn empty_decorations_allocate_zero_heap_and_emit_zero_cmds() {
        let dec = NodeDecorations::empty();
        assert!(dec.is_empty());
        assert!(dec.effects.is_none());
        assert!(dec.surface.is_none());
        let cls = dec.classify();
        assert_eq!(cls.highest_tier, None);
        assert!(!cls.needs_backdrop_pass);
        assert!(!cls.needs_filter_layer);
        let cmds = dec.plan_draw_cmds(Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 40.0)), 0, 0, 1);
        assert!(cmds.is_empty());
    }

    #[test]
    fn classify_effects_separates_class_a_b_c_accurately() {
        let class_a = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::SoftUiDualShadow {
                highlight_strength: 0.7,
                inset_mode: true,
                depth: 0.8,
            });
        let ca = class_a.classify();
        assert_eq!(ca.highest_tier, Some(EffectTier::ClassA));
        assert!(ca.has_class_a);
        assert!(!ca.needs_backdrop_pass);
        assert!(!ca.needs_filter_layer);

        let class_b = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::GlassRefraction {
                blur_radius: 14.0,
                refract_strength: 0.45,
                edge_thickness: 12.0,
                dispersion: 0.25,
                specular_intensity: 0.8,
            });
        let cb = class_b.classify();
        assert_eq!(cb.highest_tier, Some(EffectTier::ClassB));
        assert!(cb.needs_backdrop_pass);
        assert!(!cb.needs_filter_layer);

        let class_c = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::LayerBlur { radius: 8.0 })
            .with_effect(UiEffect::BorderBeam {
                color_from: Color32::from_rgb(80, 160, 255),
                color_to: Color32::from_rgb(180, 100, 255),
                speed_rps: 0.4,
                width_px: 2.0,
                tail_ratio: 0.35,
            });
        let cc = class_c.classify();
        assert_eq!(cc.highest_tier, Some(EffectTier::ClassC));
        assert!(cc.needs_filter_layer);
        assert_eq!(cc.layer_blur_radius, Some(8.0));
        assert!(cc.border_beam.is_some());
    }

    #[test]
    fn planner_orders_backdrop_before_surface_and_filter_layer_wrapping() {
        let dec = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::BackdropBlur {
                radius: 16.0,
                saturation: 1.25,
                tint: None,
            })
            .with_effect(UiEffect::LayerBlur { radius: 6.0 });
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(210.0, 120.0));
        let cmds = dec.plan_draw_cmds(rect, 3, 7, 99);
        assert!(matches!(cmds[0], SurfaceDrawCmd::BeginFilterLayer { layer_id: 99, .. }));
        assert!(matches!(cmds[1], SurfaceDrawCmd::BackdropCapture { group_id: 99, .. }));
        assert!(matches!(cmds[2], SurfaceDrawCmd::BackdropComposite { group_id: 99, is_glass: false, .. }));
        assert!(matches!(cmds[3], SurfaceDrawCmd::Surface { instance_index: 3, clip_idx: 7 }));
        assert!(matches!(cmds[4], SurfaceDrawCmd::EndFilterLayer { layer_id: 99 }));
    }

    #[test]
    fn decorated_widget_isolates_hit_test_from_shadow_expansion() {
        let mut decorated = Text::new("Hello", TextStyle::default())
            .surface(SurfaceStyle::default())
            .effect(UiEffect::SoftUiDualShadow {
                highlight_strength: 0.8,
                inset_mode: false,
                depth: 0.6,
            });
        decorated.layout(Vec2::new(100.0, 100.0), Vec2::new(200.0, 60.0));
        let b = decorated.bounds();
        assert!(decorated.contains_hit_point((b.min + b.max) * 0.5));
        // Point inside shadow expansion margin (15px below rect) MUST NOT hit-test!
        assert!(!decorated.contains_hit_point(Vec2::new(b.min.x + 4.0, b.max.y + 15.0)));
    }

    #[test]
    fn single_leaf_group_opacity_skips_filter_layer_rt() {
        let dec = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::GroupOpacity(0.55));
        assert!(dec.classify().needs_filter_layer);
        let leaf_cls = dec.classify_for_leaf(true);
        assert!(!leaf_cls.needs_filter_layer);
        assert_eq!(leaf_cls.group_opacity, Some(0.55));
        assert_eq!(leaf_cls.highest_tier, Some(EffectTier::ClassA));
    }

    #[test]
    fn coalesce_backdrop_groups_merges_sibling_glass_cards_into_one_capture() {
        let blur_card = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::BackdropBlur {
                radius: 16.0,
                saturation: 1.2,
                tint: None,
            });
        let glass_card = NodeDecorations::empty()
            .with_surface(SurfaceStyle::default())
            .with_effect(UiEffect::GlassRefraction {
                blur_radius: 12.0,
                refract_strength: 0.5,
                edge_thickness: 10.0,
                dispersion: 0.2,
                specular_intensity: 0.8,
            });
        let plain_card = NodeDecorations::empty().with_surface(SurfaceStyle::default());

        let items = [
            (Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 120.0)), &blur_card),
            (Rect::from_min_max(Vec2::new(130.0, 20.0), Vec2::new(230.0, 120.0)), &plain_card),
            (Rect::from_min_max(Vec2::new(250.0, 40.0), Vec2::new(350.0, 160.0)), &glass_card),
        ];
        let plan = coalesce_backdrop_groups(&items, 77).expect("should coalesce 2 Class B cards");
        assert_eq!(plan.group_id, 77);
        assert_eq!(plan.member_indices, vec![0, 2]);
        assert!(plan.need_sharp_src);
        assert!(plan.union_bounds.min.x < 10.0 && plan.union_bounds.max.x > 350.0);
    }

    #[test]
    fn decorated_widget_with_border_beam_requests_frame() {
        use crate::Panel;
        let static_panel = Panel::new().surface(SurfaceStyle::default());
        assert!(
            !static_panel.widget_policy().needs_frame,
            "static Surface decorator must stay 0% idle"
        );

        let beam_panel = Panel::new()
            .surface(SurfaceStyle::default())
            .effect(UiEffect::BorderBeam {
                color_from: Color32::from_rgb(56, 189, 248),
                color_to: Color32::from_rgb(168, 85, 247),
                speed_rps: 0.4,
                width_px: 2.0,
                tail_ratio: 0.3,
            });
        assert!(
            beam_panel.widget_policy().needs_frame,
            "BorderBeam decorator must report needs_frame = true for continuous animation"
        );
    }

    #[test]
    fn render_decorated_surface_propagates_squircle_to_glass_and_border_beam_and_normalizes_depth() {
        let mut style = SurfaceStyle::default();
        style.squircle = 0.74;
        let dec = NodeDecorations::empty()
            .with_surface(style)
            .with_effect(UiEffect::GlassRefraction {
                blur_radius: 12.0,
                refract_strength: 0.65,
                edge_thickness: 20.0,
                dispersion: 0.45,
                specular_intensity: 0.85,
            })
            .with_effect(UiEffect::BorderBeam {
                color_from: Color32::from_rgb(56, 189, 248),
                color_to: Color32::from_rgb(168, 85, 247),
                speed_rps: 0.36,
                width_px: 2.2,
                tail_ratio: 0.32,
            });
        let rect = Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(310.0, 210.0));
        let mut font = crate::font::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        render_decorated_surface(rect, None, &dec, &mut renderer, true, 1, |_| {});
        let mesh = renderer.into_mesh();

        // 1) Glass effect param normalizes edge_thickness (20.0 -> 0.20) and packs squircle in p3[1]
        assert_eq!(mesh.effect_params.len(), 1);
        let glass_p = mesh.effect_params[0];
        assert!(
            (glass_p.p2[1] - 0.20).abs() < 1e-4,
            "Glass depth must be normalized from pixel edge_thickness, got {}",
            glass_p.p2[1]
        );
        assert!(
            (glass_p.p3[1] - 0.74).abs() < 1e-4,
            "Glass p3[1] must carry Surface squircle, got {}",
            glass_p.p3[1]
        );

        // 2) BorderBeam packs squircle bits in colors[2]
        assert_eq!(mesh.border_beams.len(), 1);
        let beam_squircle = f32::from_bits(mesh.border_beams[0].colors[2]);
        assert!(
            (beam_squircle - 0.74).abs() < 1e-4,
            "BorderBeam colors[2] must carry Surface squircle, got {}",
            beam_squircle
        );
    }

    #[test]
    fn soft_ui_convex_depth_modulates_shadow_and_highlight() {
        let style = SurfaceStyle::default();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 120.0));
        let base_inst = style.build_instance(rect, 1.0, 0.0, Vec2::ZERO, 0.0, 0.0, 0.0, 1.0, false, 0.0);

        let dec_shallow = NodeDecorations::empty()
            .with_surface(style)
            .with_effect(UiEffect::SoftUiDualShadow {
                highlight_strength: 0.8,
                inset_mode: false,
                depth: 0.2,
            });
        let dec_deep = NodeDecorations::empty()
            .with_surface(style)
            .with_effect(UiEffect::SoftUiDualShadow {
                highlight_strength: 0.8,
                inset_mode: false,
                depth: 1.4,
            });

        let mut inst_shallow = base_inst;
        let mut inst_deep = base_inst;
        dec_shallow.apply_class_a_to_instance(&mut inst_shallow);
        dec_deep.apply_class_a_to_instance(&mut inst_deep);

        assert!(inst_deep.surface_fx[3] > inst_shallow.surface_fx[3]);
        assert!(inst_deep.shadow_offset[3] > inst_shallow.shadow_offset[3]);
        assert!(inst_deep.shadow_offset[2] > inst_shallow.shadow_offset[2]);
        assert_eq!(inst_deep.focus_ring_geom[2], 0.0);
    }
}
