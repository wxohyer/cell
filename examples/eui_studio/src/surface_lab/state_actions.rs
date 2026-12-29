//! SurfaceLabState 状态同步、预设切换、导出与表单事件处理。

use super::*;

impl SurfaceLabState {
    pub fn sync_ambient_color(&mut self) {
        self.style.shadow.is_light_theme = self.background.is_light();
        if self.ambient_tint_enabled {
            self.style.shadow.ambient_rgb = self.background.ambient_shadow_rgb();
            if self.style.shadow.ambient_tint_mix < 0.05 {
                self.style.shadow.ambient_tint_mix = 0.48;
            }
        } else {
            self.style.shadow.ambient_rgb = [0.0, 0.0, 0.0];
            self.style.shadow.ambient_tint_mix = 0.0;
        }
    }

    /// 构建当前 Hero 卡片的三层 `NodeDecorations` 描述（Class A + B + C）。
    pub fn build_decorations(&self) -> NodeDecorations {
        let mut dec = NodeDecorations::empty()
            .with_surface(self.style)
            .with_concentric_padding(self.padding);

        if self.soft_ui_enabled {
            dec.push_effect(UiEffect::SoftUiDualShadow {
                highlight_strength: self.soft_ui_highlight,
                inset_mode: self.soft_ui_inset,
                depth: self.soft_ui_depth,
            });
        }

        match self.backdrop_mode {
            SurfaceBackdropMode::None => {}
            SurfaceBackdropMode::BackdropBlur => {
                dec.push_effect(UiEffect::BackdropBlur {
                    radius: self.backdrop_blur_radius,
                    saturation: self.backdrop_saturation,
                    tint: None,
                });
            }
            SurfaceBackdropMode::GlassRefraction => {
                dec.push_effect(UiEffect::GlassRefraction {
                    blur_radius: self.backdrop_blur_radius.min(18.0),
                    refract_strength: self.glass_refraction,
                    edge_thickness: 20.0,
                    dispersion: self.glass_dispersion,
                    specular_intensity: 0.85,
                });
            }
        }

        if self.border_beam_enabled {
            dec.push_effect(UiEffect::BorderBeam {
                color_from: Color32::from_rgb(56, 189, 248), // #38bdf8
                color_to: Color32::from_rgb(168, 85, 247),   // #a855f7
                speed_rps: self.border_beam_speed,
                width_px: self.border_beam_width,
                tail_ratio: self.border_beam_tail,
            });
        }

        if self.group_opacity < 0.995 {
            dec.push_effect(UiEffect::GroupOpacity(self.group_opacity));
        }

        dec
    }

    pub fn active_tier_badge(&self) -> &'static str {
        let dec = self.build_decorations();
        let cls = dec.classify_for_leaf(true);
        if cls.border_beam.is_some() {
            "Class C · 80B 流光"
        } else if cls.needs_filter_layer {
            "Class C · 离屏滤波"
        } else if cls.needs_backdrop_pass {
            match self.backdrop_mode {
                SurfaceBackdropMode::GlassRefraction => "Class B · 液态折射",
                _ => "Class B · 共享 Kawase",
            }
        } else if self.soft_ui_enabled {
            "Class A · Soft UI"
        } else {
            "Class A · 0 RT SDF"
        }
    }

    pub fn active_pipeline_summary(&self) -> &'static str {
        let dec = self.build_decorations();
        let cls = dec.classify_for_leaf(true);
        match cls.highest_tier {
            Some(EffectTier::ClassC) if cls.border_beam.is_some() => "96B IR + 80B BEAM",
            Some(EffectTier::ClassC) => "FILTER LAYER RT",
            Some(EffectTier::ClassB) => "O(1) KAWASE + 96B",
            _ => "96B IR · 0 RT",
        }
    }

    pub fn apply_preset(&mut self, preset: &str) -> bool {
        let mode_keep = self.stage_mode;
        let telemetry_keep = self.telemetry;
        let ok = match preset {
            "eui_dark" | "obsidian" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                true
            }
            "warm_paper" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "warm_paper".to_owned();
                self.active_preset_title = "温润浅纸 · Warm Paper".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_warm_paper_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.shadow_enabled = true;
                self.ambient_tint_enabled = true;
                true
            }
            "frosted_glass" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "frosted_glass".to_owned();
                self.active_preset_title = "霜雾毛玻璃 · Frosted Kawase".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                self.style = preset_frosted_glass_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.backdrop_mode = SurfaceBackdropMode::BackdropBlur;
                self.backdrop_blur_radius = 22.0;
                self.backdrop_saturation = 1.38;
                self.sync_ambient_color();
                true
            }
            "liquid_glass" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "liquid_glass".to_owned();
                self.active_preset_title = "液态折射 · Liquid Glass".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                self.style = preset_liquid_glass_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.backdrop_mode = SurfaceBackdropMode::GlassRefraction;
                self.backdrop_blur_radius = 12.0;
                self.glass_refraction = 0.65;
                self.glass_dispersion = 0.48;
                self.sync_ambient_color();
                true
            }
            "soft_convex" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "soft_convex".to_owned();
                self.active_preset_title = "新拟态凸起 · Soft UI Convex".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_soft_ui_style(false);
                self.saved_shadow_strength = self.style.shadow.strength;
                self.soft_ui_enabled = true;
                self.soft_ui_inset = false;
                self.soft_ui_highlight = 0.90;
                self.soft_ui_depth = 0.85;
                self.sync_ambient_color();
                true
            }
            "soft_inset" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "soft_inset".to_owned();
                self.active_preset_title = "新拟态凹槽 · Soft UI Inset".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_soft_ui_style(true);
                self.saved_shadow_strength = self.style.shadow.strength;
                self.soft_ui_enabled = true;
                self.soft_ui_inset = true;
                self.soft_ui_highlight = 0.84;
                self.soft_ui_depth = 0.82;
                self.sync_ambient_color();
                true
            }
            "border_beam" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "border_beam".to_owned();
                self.active_preset_title = "流光聚焦 · Sparse BorderBeam".to_owned();
                self.background = SurfaceLabBackground::Obsidian;
                self.style = preset_border_beam_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.border_beam_enabled = true;
                self.border_beam_speed = 0.38;
                self.border_beam_width = 2.2;
                self.border_beam_tail = 0.34;
                self.sync_ambient_color();
                true
            }
            "node_selected" | "neon_focus" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "node_selected".to_owned();
                self.active_preset_title = "高亮聚焦 · Neon Focus".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                let mut st = preset_border_beam_style();
                st.focus_ring.color = [0.38, 0.74, 1.0];
                st.focus_ring.width_px = 2.5;
                st.focus_ring.gap_px = 4.0;
                self.saved_shadow_strength = st.shadow.strength;
                self.style = st;
                self.forced_state = Some(SurfaceInteractionState::Focus);
                self.sync_ambient_color();
                true
            }
            "asym_badge" | "asymmetric" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "asym_badge".to_owned();
                self.active_preset_title = "不对称斜角 · Asymmetric".to_owned();
                self.background = SurfaceLabBackground::GridStage;
                let mut st = preset_obsidian_style();
                st.radii = SurfaceCornerRadii::new(40.0, 12.0, 40.0, 12.0);
                st.squircle = 0.75;
                st.stroke.width = 2.0;
                st.stroke.align = StrokeAlign::Center;
                self.saved_shadow_strength = st.shadow.strength;
                self.style = st;
                self.lock_radii = false;
                self.padding = 14.0;
                self.sync_ambient_color();
                true
            }
            "reset" => {
                *self = Self::default();
                self.telemetry = telemetry_keep;
                true
            }
            _ => false,
        };
        ok
    }

    pub fn forced_state_index(&self) -> usize {
        match self.forced_state {
            None => 0,
            Some(SurfaceInteractionState::Rest) => 1,
            Some(SurfaceInteractionState::Hover) => 2,
            Some(SurfaceInteractionState::Active) => 3,
            Some(SurfaceInteractionState::Focus) => 4,
            Some(SurfaceInteractionState::Disabled) => 5,
        }
    }

    pub fn set_forced_state_index(&mut self, idx: usize) {
        self.forced_state = match idx {
            1 => Some(SurfaceInteractionState::Rest),
            2 => Some(SurfaceInteractionState::Hover),
            3 => Some(SurfaceInteractionState::Active),
            4 => Some(SurfaceInteractionState::Focus),
            5 => Some(SurfaceInteractionState::Disabled),
            _ => None,
        };
    }

    pub fn stroke_align_index(&self) -> usize {
        match self.style.stroke.align {
            StrokeAlign::Inside => 0,
            StrokeAlign::Center => 1,
            StrokeAlign::Outside => 2,
        }
    }

    pub fn set_stroke_align_index(&mut self, idx: usize) {
        self.style.stroke.align = match idx {
            1 => StrokeAlign::Center,
            2 => StrokeAlign::Outside,
            _ => StrokeAlign::Inside,
        };
    }

    pub fn to_rust_snippet(&self) -> String {
        let mut out = self.style.to_rust_snippet();
        if self.soft_ui_enabled || self.backdrop_mode != SurfaceBackdropMode::None || self.border_beam_enabled {
            out.push_str("\n// L3 NodeDecorations 三层特效链式修饰\nlet decorated = container\n    .surface(style)\n");
            if self.soft_ui_enabled {
                out.push_str(&format!(
                    "    .effect(UiEffect::SoftUiDualShadow {{ highlight_strength: {:.2}, inset_mode: {}, depth: {:.2} }})\n",
                    self.soft_ui_highlight, self.soft_ui_inset, self.soft_ui_depth
                ));
            }
            match self.backdrop_mode {
                SurfaceBackdropMode::None => {}
                SurfaceBackdropMode::BackdropBlur => {
                    out.push_str(&format!(
                        "    .effect(UiEffect::BackdropBlur {{ radius: {:.1}, saturation: {:.2}, tint: None }})\n",
                        self.backdrop_blur_radius, self.backdrop_saturation
                    ));
                }
                SurfaceBackdropMode::GlassRefraction => {
                    out.push_str(&format!(
                        "    .effect(UiEffect::GlassRefraction {{ blur_radius: {:.1}, refract_strength: {:.2}, edge_thickness: 20.0, dispersion: {:.2}, specular_intensity: 0.85 }})\n",
                        self.backdrop_blur_radius.min(18.0),
                        self.glass_refraction,
                        self.glass_dispersion
                    ));
                }
            }
            if self.border_beam_enabled {
                out.push_str(&format!(
                    "    .effect(UiEffect::BorderBeam {{ color_from: Color32::from_rgb(56, 189, 248), color_to: Color32::from_rgb(168, 85, 247), speed_rps: {:.2}, width_px: {:.1}, tail_ratio: {:.2} }})\n",
                    self.border_beam_speed, self.border_beam_width, self.border_beam_tail
                ));
            }
            if self.group_opacity < 0.995 {
                out.push_str(&format!(
                    "    .effect(UiEffect::GroupOpacity({:.2}))\n",
                    self.group_opacity
                ));
            }
            out.push_str(&format!("    .concentric_padding({:.0});\n", self.padding));
        }
        out
    }

    pub fn to_json_string(&self) -> String {
        self.style.to_json_string()
    }

    /// 生成可直接粘贴到 `.eui.xml` 的声明式属性糖代码片段。
    pub fn to_xml_snippet(&self) -> String {
        let surface_token = match self.backdrop_mode {
            SurfaceBackdropMode::BackdropBlur | SurfaceBackdropMode::GlassRefraction => "glass",
            SurfaceBackdropMode::None => {
                if self.style.radii.tl >= 22.0 {
                    "elevated"
                } else {
                    "card"
                }
            }
        };
        let mut effects = Vec::new();
        if self.soft_ui_enabled {
            if self.soft_ui_inset {
                effects.push(format!(
                    "soft-ui-inset({:.2}, {:.2})",
                    self.soft_ui_highlight, self.soft_ui_depth
                ));
            } else {
                effects.push(format!(
                    "soft-ui({:.2}, {:.2})",
                    self.soft_ui_highlight, self.soft_ui_depth
                ));
            }
        }
        match self.backdrop_mode {
            SurfaceBackdropMode::None => {}
            SurfaceBackdropMode::BackdropBlur => {
                effects.push(format!(
                    "backdrop-blur({:.0}, {:.2})",
                    self.backdrop_blur_radius, self.backdrop_saturation
                ));
            }
            SurfaceBackdropMode::GlassRefraction => {
                effects.push(format!(
                    "glass-refraction({:.0}, {:.2}, 20, {:.2})",
                    self.backdrop_blur_radius.min(18.0),
                    self.glass_refraction,
                    self.glass_dispersion
                ));
            }
        }
        if self.border_beam_enabled {
            effects.push(format!(
                "border-beam(#38bdf8, #a855f7, {:.2}, {:.1}, {:.2})",
                self.border_beam_speed, self.border_beam_width, self.border_beam_tail
            ));
        }
        if self.group_opacity < 0.995 {
            effects.push(format!("opacity({:.2})", self.group_opacity));
        }

        let effect_attr = if effects.is_empty() {
            String::new()
        } else {
            format!(" effect=\"{}\"", effects.join(", "))
        };
        format!(
            "<Column surface=\"{surface_token}\"{effect_attr} concentric-padding=\"{:.0}\">\n  <Label text=\"{}\"/>\n</Column>",
            self.padding, self.active_preset_title
        )
    }

    pub fn push_to_view_model(&self, vm: &mut BTreeMap<String, UiValue>) {
        let r = self.style.radii;
        let inner = r.concentric_inset(self.padding);

        vm.insert(
            "demo.surface.tier_badge".into(),
            UiValue::Text(self.active_tier_badge().to_owned()),
        );
        let ez_mode = if self.telemetry.gpu_early_z_active {
            "GPU"
        } else {
            "SEG"
        };
        vm.insert(
            "demo.surface.telemetry_pass".into(),
            UiValue::Text(format!(
                "{ez_mode} · P1:{} · P2:{}△",
                self.telemetry.opaque_quad_count, self.telemetry.transparent_tris
            )),
        );
        vm.insert(
            "demo.surface.telemetry_batches".into(),
            UiValue::Text(format!(
                "Sf:{} · Beam:{} · Clip:{}",
                self.telemetry.surface_count,
                self.telemetry.border_beam_count,
                self.telemetry.fully_clipped_opaque_quads
            )),
        );
        vm.insert(
            "demo.surface.telemetry_ir".into(),
            UiValue::Text(format!(
                "{} · {:.1}ms",
                self.active_pipeline_summary(),
                self.telemetry.frame_ms
            )),
        );

        // Class A / B / C Three-Tier Effect Controls
        vm.insert(
            "demo.surface.soft_ui_en".into(),
            UiValue::Bool(self.soft_ui_enabled),
        );
        vm.insert(
            "demo.surface.soft_ui_inset".into(),
            UiValue::Bool(self.soft_ui_inset),
        );
        vm.insert(
            "demo.surface.soft_ui_hi".into(),
            UiValue::Number((self.soft_ui_highlight * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.soft_ui_hi_val".into(),
            UiValue::Text(format!("{:.0}%", self.soft_ui_highlight * 100.0)),
        );
        vm.insert(
            "demo.surface.soft_ui_depth".into(),
            UiValue::Number((self.soft_ui_depth * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.soft_ui_depth_val".into(),
            UiValue::Text(format!("{:.0}%", self.soft_ui_depth * 100.0)),
        );
        vm.insert(
            "demo.surface.backdrop_blur".into(),
            UiValue::Number(self.backdrop_blur_radius as f64),
        );
        vm.insert(
            "demo.surface.backdrop_blur_val".into(),
            UiValue::Text(format!("{:.0} px", self.backdrop_blur_radius)),
        );
        vm.insert(
            "demo.surface.glass_refract".into(),
            UiValue::Number((self.glass_refraction * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.glass_refract_val".into(),
            UiValue::Text(format!("{:.0}%", self.glass_refraction * 100.0)),
        );
        vm.insert(
            "demo.surface.beam_en".into(),
            UiValue::Bool(self.border_beam_enabled),
        );
        vm.insert(
            "demo.surface.beam_speed".into(),
            UiValue::Number((self.border_beam_speed * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.beam_speed_val".into(),
            UiValue::Text(format!("{:.2} rps", self.border_beam_speed)),
        );
        vm.insert(
            "demo.surface.beam_width".into(),
            UiValue::Number((self.border_beam_width * 10.0) as f64),
        );
        vm.insert(
            "demo.surface.beam_width_val".into(),
            UiValue::Text(format!("{:.1} px", self.border_beam_width)),
        );
        vm.insert(
            "demo.surface.group_opacity".into(),
            UiValue::Number((self.group_opacity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.group_opacity_val".into(),
            UiValue::Text(format!("{:.0}%", self.group_opacity * 100.0)),
        );

        vm.insert("demo.surface.lock_radii".into(), UiValue::Bool(self.lock_radii));
        vm.insert(
            "demo.surface.concentric".into(),
            UiValue::Bool(self.concentric_preview),
        );
        vm.insert(
            "demo.surface.padding".into(),
            UiValue::Number(self.padding as f64),
        );
        vm.insert(
            "demo.surface.padding_val".into(),
            UiValue::Text(format!("{:.0} px", self.padding)),
        );
        vm.insert(
            "demo.surface.concentric_readout".into(),
            UiValue::Text(format!(
                "[{:.0}, {:.0}, {:.0}, {:.0}] px",
                inner.tl, inner.tr, inner.br, inner.bl
            )),
        );

        vm.insert("demo.surface.r_tl".into(), UiValue::Number(r.tl as f64));
        vm.insert("demo.surface.r_tr".into(), UiValue::Number(r.tr as f64));
        vm.insert("demo.surface.r_br".into(), UiValue::Number(r.br as f64));
        vm.insert("demo.surface.r_bl".into(), UiValue::Number(r.bl as f64));
        vm.insert(
            "demo.surface.r_tl_val".into(),
            UiValue::Text(format!("{:.0} px", r.tl)),
        );
        vm.insert(
            "demo.surface.r_tr_val".into(),
            UiValue::Text(format!("{:.0} px", r.tr)),
        );
        vm.insert(
            "demo.surface.r_br_val".into(),
            UiValue::Text(format!("{:.0} px", r.br)),
        );
        vm.insert(
            "demo.surface.r_bl_val".into(),
            UiValue::Text(format!("{:.0} px", r.bl)),
        );

        vm.insert(
            "demo.surface.squircle".into(),
            UiValue::Number((self.style.squircle * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.squircle_val".into(),
            UiValue::Text(format!("{:.2}", self.style.squircle)),
        );

        // Stroke & Hairline
        vm.insert(
            "demo.surface.stroke_w".into(),
            UiValue::Number(self.style.stroke.width as f64),
        );
        vm.insert(
            "demo.surface.stroke_w_val".into(),
            UiValue::Text(format!("{:.1} px", self.style.stroke.width)),
        );
        vm.insert(
            "demo.surface.stroke_grad".into(),
            UiValue::Number((self.style.stroke.gradient_strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.stroke_grad_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.stroke.gradient_strength * 100.0)),
        );
        vm.insert(
            "demo.surface.hairline".into(),
            UiValue::Number((self.style.inner_glow.hairline_strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.hairline_val".into(),
            UiValue::Text(format!(
                "{:.0}%",
                self.style.inner_glow.hairline_strength * 100.0
            )),
        );

        // Inner glow
        vm.insert(
            "demo.surface.ig_int".into(),
            UiValue::Number((self.style.inner_glow.intensity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.ig_int_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.inner_glow.intensity * 100.0)),
        );
        vm.insert(
            "demo.surface.ig_spread".into(),
            UiValue::Number(self.style.inner_glow.spread_px as f64),
        );
        vm.insert(
            "demo.surface.ig_spread_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.inner_glow.spread_px)),
        );
        vm.insert(
            "demo.surface.ig_angle".into(),
            UiValue::Number(self.style.inner_glow.light_angle_deg as f64),
        );
        vm.insert(
            "demo.surface.ig_angle_val".into(),
            UiValue::Text(format!("{:.0}°", self.style.inner_glow.light_angle_deg)),
        );
        vm.insert(
            "demo.surface.ig_warmth".into(),
            UiValue::Number((self.style.inner_glow.warmth * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.ig_warmth_val".into(),
            UiValue::Text(format!("{:+.0}", self.style.inner_glow.warmth * 100.0)),
        );

        // Outer glow
        vm.insert(
            "demo.surface.og_int".into(),
            UiValue::Number((self.style.outer_glow.intensity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.og_int_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.outer_glow.intensity * 100.0)),
        );
        vm.insert(
            "demo.surface.og_spread".into(),
            UiValue::Number(self.style.outer_glow.radius_px as f64),
        );
        vm.insert(
            "demo.surface.og_spread_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.outer_glow.radius_px)),
        );

        // Shadow & Dither
        vm.insert(
            "demo.surface.shadow_en".into(),
            UiValue::Bool(self.shadow_enabled),
        );
        vm.insert(
            "demo.surface.shadow_legacy".into(),
            UiValue::Bool(self.style.shadow.legacy_hard_mode),
        );
        vm.insert(
            "demo.surface.shadow_ambient_tint".into(),
            UiValue::Bool(self.ambient_tint_enabled),
        );
        vm.insert(
            "demo.surface.shadow_key_op".into(),
            UiValue::Number((self.style.shadow.strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_op_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.shadow.strength * 100.0)),
        );
        vm.insert(
            "demo.surface.shadow_key_blur".into(),
            UiValue::Number(self.style.shadow.blur_radius as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_blur_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.shadow.blur_radius)),
        );
        vm.insert(
            "demo.surface.shadow_key_x".into(),
            UiValue::Number(self.style.shadow.offset[0] as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_x_val".into(),
            UiValue::Text(format!("{:+.0} px", self.style.shadow.offset[0])),
        );
        vm.insert(
            "demo.surface.shadow_key_y".into(),
            UiValue::Number(self.style.shadow.offset[1] as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_y_val".into(),
            UiValue::Text(format!("{:+.0} px", self.style.shadow.offset[1])),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix".into(),
            UiValue::Number((self.style.shadow.ambient_tint_mix * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix_val".into(),
            UiValue::Text(format!(
                "{:.0}%",
                self.style.shadow.ambient_tint_mix * 100.0
            )),
        );
        vm.insert(
            "demo.surface.dither".into(),
            UiValue::Number((self.style.dither_strength * 1000.0) as f64),
        );
        vm.insert(
            "demo.surface.dither_val".into(),
            UiValue::Text(format!("{:.3}", self.style.dither_strength)),
        );
    }

    pub fn pull_from_view_model(&mut self, vm: &BTreeMap<String, UiValue>) -> bool {
        let mut dirty = false;
        let read_f32 = |key: &str, cur: f32| -> Option<f32> {
            match vm.get(key) {
                Some(UiValue::Number(n)) if (*n as f32 - cur).abs() > 1e-4 => Some(*n as f32),
                _ => None,
            }
        };
        let read_bool = |key: &str, cur: bool| -> Option<bool> {
            match vm.get(key) {
                Some(UiValue::Bool(b)) if *b != cur => Some(*b),
                _ => None,
            }
        };

        // Three-Tier Effects
        let mut soft_ui_en_changed = false;
        if let Some(b) = read_bool("demo.surface.soft_ui_en", self.soft_ui_enabled) {
            self.soft_ui_enabled = b;
            soft_ui_en_changed = true;
            dirty = true;
        }
        if let Some(b) = read_bool("demo.surface.soft_ui_inset", self.soft_ui_inset) {
            self.soft_ui_inset = b;
            if b && !soft_ui_en_changed {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.soft_ui_hi", self.soft_ui_highlight * 100.0) {
            self.soft_ui_highlight = (v / 100.0).clamp(0.0, 1.5);
            if !soft_ui_en_changed && self.soft_ui_highlight > 0.01 {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.soft_ui_depth", self.soft_ui_depth * 100.0) {
            self.soft_ui_depth = (v / 100.0).clamp(0.0, 1.5);
            if !soft_ui_en_changed && self.soft_ui_depth > 0.01 {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.backdrop_blur", self.backdrop_blur_radius) {
            self.backdrop_blur_radius = v.clamp(2.0, 48.0);
            if self.backdrop_mode == SurfaceBackdropMode::None {
                self.backdrop_mode = SurfaceBackdropMode::BackdropBlur;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.glass_refract", self.glass_refraction * 100.0) {
            self.glass_refraction = (v / 100.0).clamp(0.0, 1.0);
            if self.glass_refraction > 0.01 && self.backdrop_mode != SurfaceBackdropMode::GlassRefraction {
                self.backdrop_mode = SurfaceBackdropMode::GlassRefraction;
            }
            dirty = true;
        }
        let mut beam_en_changed = false;
        if let Some(b) = read_bool("demo.surface.beam_en", self.border_beam_enabled) {
            self.border_beam_enabled = b;
            beam_en_changed = true;
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.beam_speed", self.border_beam_speed * 100.0) {
            self.border_beam_speed = (v / 100.0).clamp(0.05, 1.5);
            if !beam_en_changed {
                self.border_beam_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.beam_width", self.border_beam_width * 10.0) {
            self.border_beam_width = (v / 10.0).clamp(1.0, 6.0);
            if !beam_en_changed {
                self.border_beam_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.group_opacity", self.group_opacity * 100.0) {
            self.group_opacity = (v / 100.0).clamp(0.2, 1.0);
            dirty = true;
        }

        let mut lock_radii_changed = false;
        if let Some(b) = read_bool("demo.surface.lock_radii", self.lock_radii) {
            self.lock_radii = b;
            lock_radii_changed = true;
            if b {
                let v = self.style.radii.tl;
                self.style.radii = SurfaceCornerRadii::all(v);
            }
            dirty = true;
        }
        if let Some(b) = read_bool("demo.surface.concentric", self.concentric_preview) {
            self.concentric_preview = b;
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.padding", self.padding) {
            self.padding = v.clamp(0.0, 48.0);
            dirty = true;
        }

        if !lock_radii_changed {
            let prev_r = self.style.radii;
            let new_tl = read_f32("demo.surface.r_tl", prev_r.tl);
            let new_tr = read_f32("demo.surface.r_tr", prev_r.tr);
            let new_br = read_f32("demo.surface.r_br", prev_r.br);
            let new_bl = read_f32("demo.surface.r_bl", prev_r.bl);
            if self.lock_radii {
                if let Some(v) = new_tl.or(new_tr).or(new_br).or(new_bl) {
                    self.style.radii = SurfaceCornerRadii::all(v.clamp(0.0, 96.0));
                    dirty = true;
                }
            } else {
                if let Some(v) = new_tl {
                    self.style.radii.tl = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_tr {
                    self.style.radii.tr = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_br {
                    self.style.radii.br = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_bl {
                    self.style.radii.bl = v.clamp(0.0, 96.0);
                    dirty = true;
                }
            }
        }

        if let Some(v) = read_f32("demo.surface.squircle", self.style.squircle * 100.0) {
            self.style.squircle = (v / 100.0).clamp(0.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.stroke_w", self.style.stroke.width) {
            self.style.stroke.width = v.clamp(0.0, 16.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.stroke_grad",
            self.style.stroke.gradient_strength * 100.0,
        ) {
            self.style.stroke.gradient_strength = (v / 100.0).clamp(0.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.hairline",
            self.style.inner_glow.hairline_strength * 100.0,
        ) {
            self.style.inner_glow.hairline_strength = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_int",
            self.style.inner_glow.intensity * 100.0,
        ) {
            self.style.inner_glow.intensity = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.ig_spread", self.style.inner_glow.spread_px) {
            self.style.inner_glow.spread_px = v.clamp(1.0, 64.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_angle",
            self.style.inner_glow.light_angle_deg,
        ) {
            self.style.inner_glow.light_angle_deg = v.clamp(0.0, 360.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_warmth",
            self.style.inner_glow.warmth * 100.0,
        ) {
            self.style.inner_glow.warmth = (v / 100.0).clamp(-1.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.og_int",
            self.style.outer_glow.intensity * 100.0,
        ) {
            self.style.outer_glow.intensity = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.og_spread", self.style.outer_glow.radius_px) {
            self.style.outer_glow.radius_px = v.clamp(2.0, 80.0);
            dirty = true;
        }

        let mut shadow_en_changed = false;
        if let Some(b) = read_bool("demo.surface.shadow_en", self.shadow_enabled) {
            self.shadow_enabled = b;
            shadow_en_changed = true;
            if b {
                self.style.shadow.strength = self.saved_shadow_strength.max(0.25);
            } else {
                if self.style.shadow.strength > 0.01 {
                    self.saved_shadow_strength = self.style.shadow.strength;
                }
                self.style.shadow.strength = 0.0;
            }
            dirty = true;
        }
        if let Some(b) = read_bool(
            "demo.surface.shadow_legacy",
            self.style.shadow.legacy_hard_mode,
        ) {
            self.style.shadow.legacy_hard_mode = b;
            dirty = true;
        }
        let mut ambient_tint_changed = false;
        if let Some(b) = read_bool(
            "demo.surface.shadow_ambient_tint",
            self.ambient_tint_enabled,
        ) {
            self.ambient_tint_enabled = b;
            ambient_tint_changed = true;
            self.sync_ambient_color();
            dirty = true;
        }
        if !shadow_en_changed
            && let Some(v) = read_f32(
                "demo.surface.shadow_key_op",
                self.style.shadow.strength * 100.0,
            )
        {
            self.style.shadow.strength = (v / 100.0).clamp(0.0, 1.5);
            if self.style.shadow.strength > 0.01 {
                self.saved_shadow_strength = self.style.shadow.strength;
                self.shadow_enabled = true;
            } else {
                self.shadow_enabled = false;
            }
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.shadow_key_blur",
            self.style.shadow.blur_radius,
        ) {
            self.style.shadow.blur_radius = v.clamp(2.0, 80.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.shadow_key_x", self.style.shadow.offset[0]) {
            self.style.shadow.offset[0] = v.clamp(-24.0, 24.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.shadow_key_y", self.style.shadow.offset[1]) {
            self.style.shadow.offset[1] = v.clamp(-24.0, 48.0);
            dirty = true;
        }
        if !ambient_tint_changed
            && let Some(v) = read_f32(
                "demo.surface.shadow_tint_mix",
                self.style.shadow.ambient_tint_mix * 100.0,
            )
        {
            self.style.shadow.ambient_tint_mix = (v / 100.0).clamp(0.0, 1.0);
            self.ambient_tint_enabled = self.style.shadow.ambient_tint_mix > 0.01;
            if self.ambient_tint_enabled {
                self.style.shadow.ambient_rgb = self.background.ambient_shadow_rgb();
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.dither", self.style.dither_strength * 1000.0) {
            self.style.dither_strength = (v / 1000.0).clamp(0.0, 0.04);
            dirty = true;
        }

        dirty
    }
}
