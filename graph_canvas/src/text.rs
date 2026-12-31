//! Zoom-decoupled graph text layout, MSDF/SDF primary track, `< 8-9px` smooth fade-out,
//! optional `150ms` settle dual-track (`MSDF -> ALPHA8`), and OpenType `tnum` tabular numerals.

use std::collections::HashSet;
use std::collections::hash_map::{Entry, HashMap};
use std::sync::Arc;

use cell_graphics::{
    GLYPH_MODE_ALPHA8, GLYPH_MODE_MSDF, GLYPH_MODE_SDF, pack_glyph_sdf_params,
};
use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};
use web_time::{Duration, Instant};

use crate::camera::GraphCamera;
use crate::model::{GraphCommentView, GraphNodeView, NodeKey};

/// Effective screen font size below which node labels smoothly fade to 0 opacity.
pub const TEXT_FADE_MIN_PX: f32 = 8.0;
/// Effective screen font size at which node labels reach full opacity.
pub const TEXT_FADE_FULL_PX: f32 = 9.5;
/// 双轨模式下停稳后重烘 `ALPHA8` 清晰字形的延迟（毫秒）。
pub const TEXT_SETTLE_REBAKE_MS: u64 = 150;
/// 文本布局缓存条目上限：避免长时间编辑/反复增删节点导致缓存无限增长。
pub const MAX_TEXT_CACHE_ENTRIES: usize = 65_536;

/// Text rendering track policy for smooth fast zooming.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoomTextTrackMode {
    /// Primary MSDF/SDF track: shape once at `zoom = 1.0`, scale via GPU matrix only.
    #[default]
    MsdfPrimary,
    /// Legacy discrete `ALPHA8` track (used for side-by-side comparison in `graph_studio`).
    Alpha8Legacy,
    /// Dual-track: `MSDF` while actively zooming, re-bakes crisp pixel-sized `ALPHA8` after `150ms` settle.
    DynamicMsdfStaticAlpha8,
}

/// Configuration for canvas text zoom behavior.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoomTextConfig {
    pub track_mode: ZoomTextTrackMode,
    pub fade_min_px: f32,
    pub fade_full_px: f32,
    pub settle_rebake_ms: u64,
    pub stem_darkening: f32,
    pub sdf_px_range: f32,
    /// Enable `< 8-9px` smooth LOD fade-out for node/pin labels (A/B toggle).
    pub lod_fade_enabled: bool,
    /// Enable OpenType `tnum` (tabular numerals) for live numeric readouts to avoid jitter.
    pub enable_tabular_nums: bool,
}

impl Default for ZoomTextConfig {
    fn default() -> Self {
        Self {
            track_mode: ZoomTextTrackMode::MsdfPrimary,
            fade_min_px: TEXT_FADE_MIN_PX,
            fade_full_px: TEXT_FADE_FULL_PX,
            settle_rebake_ms: TEXT_SETTLE_REBAKE_MS,
            stem_darkening: 0.12,
            sdf_px_range: 4.0,
            lod_fade_enabled: true,
            enable_tabular_nums: true,
        }
    }
}

/// Semantic kind of label inside the graph canvas (comment group titles stay visible longer).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphLabelKind {
    NodeTitle,
    NodeSubtitle,
    PinLabel,
    LiveNumeric,
    GroupCommentTitle,
}

/// 在逻辑倍率 `zoom = 1.0` 下缓存的缩放无关文本排版结果（缩放过程零重排）。
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedLabelRun {
    pub text: String,
    pub base_font_size: f32,
    pub max_width_world: f32,
    /// 在 `zoom = 1.0` 下预断行的只读共享切片（每帧投影走 `Arc::clone`，零字符串深拷贝）。
    pub lines: Arc<[String]>,
    pub logical_size: Vec2,
    pub opentype_tnum: bool,
}

/// 仅对视口内可见标签发出的逐帧投影文本命令。
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedGraphLabel {
    pub owner: NodeKey,
    pub kind: GraphLabelKind,
    pub screen_origin: Vec2,
    pub effective_font_px: f32,
    pub scale_factor: f32,
    pub opacity: f32,
    pub color: Color32,
    pub glyph_mode: u8,
    pub packed_sdf_params: u32,
    pub opentype_tnum: bool,
    /// 为 true 时相对 `screen_origin.x` 右对齐（例如输出引脚标签）。
    pub right_aligned: bool,
    pub lines: Arc<[String]>,
}

/// Bundled per-frame viewport & style inputs for [`ZoomDecoupledTextCache::project_visible_labels`].
#[derive(Clone, Copy, Debug)]
pub struct TextProjectParams<'a> {
    pub camera: &'a GraphCamera,
    pub visible_world: Rect,
    pub dark_theme: bool,
    pub config: &'a ZoomTextConfig,
    pub now: Instant,
}

/// Cache decoupling shaping/line-breaking from `zoom` and driving `MSDF` vs `ALPHA8` dual-track.
pub struct ZoomDecoupledTextCache {
    shaped: HashMap<(NodeKey, u32), ShapedLabelRun>,
    last_zoom: f32,
    last_zoom_change: Instant,
    settled_alpha8_active: bool,
    shape_invocations: u64,
    cache_hits: u64,
}

impl Default for ZoomDecoupledTextCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ZoomDecoupledTextCache {
    pub fn new() -> Self {
        Self {
            shaped: HashMap::new(),
            last_zoom: 1.0,
            last_zoom_change: Instant::now(),
            settled_alpha8_active: false,
            shape_invocations: 0,
            cache_hits: 0,
        }
    }

    /// 更新可选 `DynamicMsdfStaticAlpha8`（`150ms` 停稳）双轨模式的计时器，并返回当前字形模式。
    pub fn observe_zoom(&mut self, zoom: f32, config: &ZoomTextConfig, now: Instant) -> u8 {
        if zoom.is_finite() && (zoom - self.last_zoom).abs() > 1.0e-4 {
            self.last_zoom = zoom;
            self.last_zoom_change = now;
            self.settled_alpha8_active = false;
        }
        match config.track_mode {
            ZoomTextTrackMode::MsdfPrimary => {
                // 切离双轨模式后立即复位停稳标志，避免遥测读到陈旧状态。
                self.settled_alpha8_active = false;
                GLYPH_MODE_MSDF
            }
            ZoomTextTrackMode::Alpha8Legacy => {
                self.settled_alpha8_active = false;
                GLYPH_MODE_ALPHA8
            }
            ZoomTextTrackMode::DynamicMsdfStaticAlpha8 => {
                let elapsed = now.saturating_duration_since(self.last_zoom_change);
                if elapsed >= Duration::from_millis(config.settle_rebake_ms) {
                    self.settled_alpha8_active = true;
                    GLYPH_MODE_ALPHA8
                } else {
                    self.settled_alpha8_active = false;
                    GLYPH_MODE_MSDF
                }
            }
        }
    }

    #[inline]
    pub fn is_settled_alpha8(&self) -> bool {
        self.settled_alpha8_active
    }

    #[inline]
    pub fn shape_invocations(&self) -> u64 {
        self.shape_invocations
    }

    #[inline]
    pub fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    /// 返回当前缓存的排版条目数。
    #[inline]
    pub fn len(&self) -> usize {
        self.shaped.len()
    }

    /// 返回当前排版缓存是否为空。
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.shaped.is_empty()
    }

    /// 清空全部缓存条目（切换图或重置场景时调用）。
    pub fn clear(&mut self) {
        self.shaped.clear();
        self.settled_alpha8_active = false;
    }

    /// 移除指定节点或分组拥有的全部标签缓存条目（删除节点时回收内存）。
    pub fn remove_owner(&mut self, owner: NodeKey) {
        self.shaped.retain(|&(k, _), _| k != owner);
    }

    /// 仅保留仍存活节点/分组的标签缓存条目（批量删除或全图同步后回收陈旧条目）。
    pub fn retain_owners(&mut self, live_owners: &HashSet<NodeKey>) {
        self.shaped.retain(|&(k, _), _| live_owners.contains(&k));
    }

    /// Shapes & word-wraps text ONCE at `zoom = 1.0` and caches the result across all zooms.
    pub fn shape_once_at_unit_zoom(
        &mut self,
        owner: NodeKey,
        slot_hash: u32,
        text: &str,
        base_font_size: f32,
        max_width_world: f32,
        opentype_tnum: bool,
    ) -> &ShapedLabelRun {
        let key = (owner, slot_hash);
        let build_run = || {
            let avg_char_w = (base_font_size * if opentype_tnum { 0.62 } else { 0.56 }).max(1.0);
            let max_chars = ((max_width_world / avg_char_w).floor() as usize).max(4);
            let mut lines = Vec::new();
            let mut current = String::new();
            for word in text.split_whitespace() {
                if !current.is_empty()
                    && current.chars().count() + 1 + word.chars().count() > max_chars
                {
                    lines.push(std::mem::take(&mut current));
                }
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
            }
            if !current.is_empty() || lines.is_empty() {
                lines.push(current);
            }
            let max_line_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
            let logical_size = Vec2::new(
                (max_line_chars as f32 * avg_char_w).min(max_width_world),
                lines.len() as f32 * base_font_size * 1.25,
            );
            ShapedLabelRun {
                text: text.to_owned(),
                base_font_size,
                max_width_world,
                lines: Arc::from(lines),
                logical_size,
                opentype_tnum,
            }
        };

        // 容量硬上限保护：若调用方未显式调用 remove_owner/retain_owners，防止长时间编辑无限泄漏。
        if self.shaped.len() >= MAX_TEXT_CACHE_ENTRIES && !self.shaped.contains_key(&key) {
            self.shaped.clear();
        }

        match self.shaped.entry(key) {
            Entry::Occupied(mut occupied) => {
                let existing = occupied.get();
                let is_hit = existing.text == text
                    && (existing.base_font_size - base_font_size).abs() < 1.0e-4
                    && (existing.max_width_world - max_width_world).abs() < 1.0e-2
                    && existing.opentype_tnum == opentype_tnum;
                if is_hit {
                    self.cache_hits += 1;
                } else {
                    self.shape_invocations += 1;
                    occupied.insert(build_run());
                }
                occupied.into_mut()
            }
            Entry::Vacant(vacant) => {
                self.shape_invocations += 1;
                vacant.insert(build_run())
            }
        }
    }

    /// Computes smooth fade-out opacity for effective screen pixel size (`< 8-9px`).
    /// Group comment titles stay legible down to macro overview zoom so navigation context remains clear.
    #[inline]
    pub fn effective_opacity(
        kind: GraphLabelKind,
        effective_px: f32,
        config: &ZoomTextConfig,
    ) -> f32 {
        if !config.lod_fade_enabled {
            return 1.0;
        }
        match kind {
            GraphLabelKind::GroupCommentTitle => {
                // Keep group titles readable even when zoomed far out; only fade below 4.5px.
                let t = ((effective_px - 4.0) / 2.0).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            }
            _ => {
                let lo = config.fade_min_px.max(1.0);
                let hi = config.fade_full_px.max(lo + 0.25);
                let t = ((effective_px - lo) / (hi - lo)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            }
        }
    }

    /// Projects visible node & group labels using cached `zoom = 1.0` shaping and active glyph mode.
    pub fn project_visible_labels(
        &mut self,
        nodes: &[GraphNodeView],
        comments: &[GraphCommentView],
        params: &TextProjectParams<'_>,
    ) -> Vec<ProjectedGraphLabel> {
        let camera = params.camera;
        let visible_world = params.visible_world;
        let dark_theme = params.dark_theme;
        let config = params.config;
        let now = params.now;
        let mode = self.observe_zoom(camera.zoom, config, now);
        let packed_sdf_params = pack_glyph_sdf_params(
            mode,
            if mode == GLYPH_MODE_MSDF || mode == GLYPH_MODE_SDF {
                config.stem_darkening
            } else {
                0.0
            },
            config.sdf_px_range,
        );
        let mut out = Vec::new();
        let zoom = camera.zoom;

        let title_col = if dark_theme {
            Color32::from_rgb(236, 241, 248)
        } else {
            Color32::from_rgb(22, 28, 38)
        };
        let pin_col = if dark_theme {
            Color32::from_rgb(186, 198, 214)
        } else {
            Color32::from_rgb(56, 68, 84)
        };

        // 1. Comment group titles (kept visible at macro zoom).
        for c in comments {
            if c.rect.max.x < visible_world.min.x
                || c.rect.min.x > visible_world.max.x
                || c.rect.max.y < visible_world.min.y
                || c.rect.min.y > visible_world.max.y
            {
                continue;
            }
            let base_px = 16.0;
            let eff_px = base_px * zoom;
            let opacity = Self::effective_opacity(GraphLabelKind::GroupCommentTitle, eff_px, config);
            if opacity <= 0.01 {
                continue;
            }
            let lines = Arc::clone(
                &self
                    .shape_once_at_unit_zoom(
                        c.key,
                        0,
                        &c.title,
                        base_px,
                        c.rect.size().x - 20.0,
                        false,
                    )
                    .lines,
            );
            out.push(ProjectedGraphLabel {
                owner: c.key,
                kind: GraphLabelKind::GroupCommentTitle,
                screen_origin: camera.world_to_screen(c.rect.min + Vec2::new(12.0, 10.0)),
                effective_font_px: eff_px,
                scale_factor: zoom,
                opacity,
                color: title_col,
                glyph_mode: mode,
                packed_sdf_params,
                opentype_tnum: false,
                right_aligned: false,
                lines,
            });
        }

        // 2. Visible node titles & pin labels (reusing node viewport culling).
        for node in nodes {
            let r = node.world_rect();
            if r.max.x < visible_world.min.x
                || r.min.x > visible_world.max.x
                || r.max.y < visible_world.min.y
                || r.min.y > visible_world.max.y
            {
                continue;
            }

            let title_base = 13.0;
            let title_eff = title_base * zoom;
            let title_opacity = Self::effective_opacity(GraphLabelKind::NodeTitle, title_eff, config);
            if title_opacity > 0.01 {
                let lines = Arc::clone(
                    &self
                        .shape_once_at_unit_zoom(
                            node.key,
                            1,
                            &node.title,
                            title_base,
                            node.size.x - 20.0,
                            false,
                        )
                        .lines,
                );
                let hc = node.header_color;
                let header_luma =
                    0.299 * f32::from(hc.r()) + 0.587 * f32::from(hc.g()) + 0.114 * f32::from(hc.b());
                let node_title_col = if header_luma > 175.0 {
                    Color32::from_rgb(22, 28, 38)
                } else {
                    Color32::from_rgb(246, 249, 255)
                };
                out.push(ProjectedGraphLabel {
                    owner: node.key,
                    kind: GraphLabelKind::NodeTitle,
                    screen_origin: camera.world_to_screen(node.position + Vec2::new(12.0, 9.0)),
                    effective_font_px: title_eff,
                    scale_factor: zoom,
                    opacity: title_opacity * if node.dimmed { 0.45 } else { 1.0 },
                    color: node_title_col,
                    glyph_mode: mode,
                    packed_sdf_params,
                    opentype_tnum: false,
                    right_aligned: false,
                    lines,
                });
            }

            let pin_base = 11.5;
            let pin_eff = pin_base * zoom;
            let pin_opacity = Self::effective_opacity(GraphLabelKind::PinLabel, pin_eff, config);
            if pin_opacity > 0.01 {
                for (idx, pin) in node.inputs.iter().enumerate() {
                    let y = 34.0 + 18.0 + idx as f32 * 26.0 - 7.0;
                    let is_numeric = pin.type_tag == "float" || pin.type_tag == "int";
                    let use_tnum = config.enable_tabular_nums && is_numeric;
                    let lines = Arc::clone(
                        &self
                            .shape_once_at_unit_zoom(
                                node.key,
                                100 + idx as u32,
                                &pin.label,
                                pin_base,
                                node.size.x * 0.55,
                                use_tnum,
                            )
                            .lines,
                    );
                    out.push(ProjectedGraphLabel {
                        owner: node.key,
                        kind: if use_tnum {
                            GraphLabelKind::LiveNumeric
                        } else {
                            GraphLabelKind::PinLabel
                        },
                        screen_origin: camera.world_to_screen(node.position + Vec2::new(18.0, y)),
                        effective_font_px: pin_eff,
                        scale_factor: zoom,
                        opacity: pin_opacity * if node.dimmed { 0.45 } else { 1.0 },
                        color: pin_col,
                        glyph_mode: mode,
                        packed_sdf_params,
                        opentype_tnum: use_tnum,
                        right_aligned: false,
                        lines,
                    });
                }
                for (idx, pin) in node.outputs.iter().enumerate() {
                    let y = 34.0 + 18.0 + idx as f32 * 26.0 - 7.0;
                    let is_numeric = pin.type_tag == "float" || pin.type_tag == "int";
                    let use_tnum = config.enable_tabular_nums && is_numeric;
                    let lines = Arc::clone(
                        &self
                            .shape_once_at_unit_zoom(
                                node.key,
                                200 + idx as u32,
                                &pin.label,
                                pin_base,
                                node.size.x * 0.55,
                                use_tnum,
                            )
                            .lines,
                    );
                    out.push(ProjectedGraphLabel {
                        owner: node.key,
                        kind: if use_tnum {
                            GraphLabelKind::LiveNumeric
                        } else {
                            GraphLabelKind::PinLabel
                        },
                        screen_origin: camera
                            .world_to_screen(node.position + Vec2::new(node.size.x - 18.0, y)),
                        effective_font_px: pin_eff,
                        scale_factor: zoom,
                        opacity: pin_opacity * if node.dimmed { 0.45 } else { 1.0 },
                        color: pin_col,
                        glyph_mode: mode,
                        packed_sdf_params,
                        opentype_tnum: use_tnum,
                        right_aligned: true,
                        lines,
                    });
                }
            }
        }

        out
    }
}

/// Formats a live numeric value with fixed-width tabular alignment (paired with OpenType `tnum`).
pub fn format_tabular_numeric(value: f64, decimals: usize) -> String {
    format!("{value:>8.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphPinView, PinDirection, PinShape};

    fn test_node() -> GraphNodeView {
        GraphNodeView {
            key: NodeKey(42),
            title: "Principled BSDF".into(),
            subtitle: None,
            category: "Shader".into(),
            position: Vec2::new(10.0, 20.0),
            size: Vec2::new(200.0, 130.0),
            header_color: Color32::from_rgb(72, 168, 128),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![GraphPinView {
                key: crate::model::PinKey(1),
                node: NodeKey(42),
                direction: PinDirection::Input,
                label: "Roughness 0.42".into(),
                type_tag: "float".into(),
                color: Color32::from_rgb(160, 160, 160),
                shape: PinShape::Circle,
                connected: false,
                has_inline_slot: false,
                local_offset: None,
            }],
            outputs: vec![],
        }
    }

    #[test]
    fn zoom_does_not_reshape_cached_labels_and_fades_below_8px() {
        let mut text_cache = ZoomDecoupledTextCache::new();
        let config = ZoomTextConfig::default();
        let node = test_node();
        let comment = GraphCommentView {
            key: NodeKey(99),
            title: "Material Group".into(),
            rect: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(300.0, 200.0)),
            tint: Color32::from_rgba_unmultiplied(60, 120, 200, 40),
            selected: false,
        };
        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(500.0, 500.0));
        let now = Instant::now();

        let mut cam = GraphCamera::default();
        cam.zoom = 1.0;
        let labels_1x = text_cache.project_visible_labels(
            &[node.clone()],
            &[comment.clone()],
            &TextProjectParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                config: &config,
                now,
            },
        );
        let shapes_after_first = text_cache.shape_invocations();
        assert!(labels_1x.iter().any(|l| l.kind == GraphLabelKind::NodeTitle));
        assert!(labels_1x.iter().all(|l| l.glyph_mode == GLYPH_MODE_MSDF));
        assert!(labels_1x.iter().any(|l| l.opentype_tnum));

        // Rapid zoom to 2.2x must reuse cached shaping (zero new shape_invocations!).
        cam.zoom = 2.2;
        let _ = text_cache.project_visible_labels(
            &[node.clone()],
            &[comment.clone()],
            &TextProjectParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                config: &config,
                now,
            },
        );
        assert_eq!(
            text_cache.shape_invocations(),
            shapes_after_first,
            "zooming must not re-shape text"
        );

        // Zoom out to 0.45x (node title effective 5.85px < 8px -> faded out, but group title 7.2px stays!).
        cam.zoom = 0.45;
        let labels_macro = text_cache.project_visible_labels(
            &[node],
            &[comment],
            &TextProjectParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                config: &config,
                now,
            },
        );
        assert!(
            !labels_macro.iter().any(|l| l.kind == GraphLabelKind::NodeTitle),
            "node title < 8px must smoothly fade out"
        );
        assert!(
            labels_macro
                .iter()
                .any(|l| l.kind == GraphLabelKind::GroupCommentTitle),
            "group comment title must remain visible at macro zoom"
        );
    }

    #[test]
    fn dual_track_switches_from_msdf_to_alpha8_after_150ms_settle() {
        let mut cache = ZoomDecoupledTextCache::new();
        let config = ZoomTextConfig {
            track_mode: ZoomTextTrackMode::DynamicMsdfStaticAlpha8,
            ..Default::default()
        };
        let t0 = Instant::now();
        let mode_zooming = cache.observe_zoom(1.35, &config, t0);
        assert_eq!(mode_zooming, GLYPH_MODE_MSDF);
        assert!(!cache.is_settled_alpha8());

        let mode_mid = cache.observe_zoom(1.35, &config, t0 + Duration::from_millis(80));
        assert_eq!(mode_mid, GLYPH_MODE_MSDF);

        let mode_settled = cache.observe_zoom(1.35, &config, t0 + Duration::from_millis(160));
        assert_eq!(mode_settled, GLYPH_MODE_ALPHA8);
        assert!(cache.is_settled_alpha8());

        // 切回纯 MSDF 主轨后，is_settled_alpha8 必须立即清零，不能残留旧状态。
        let msdf_cfg = ZoomTextConfig {
            track_mode: ZoomTextTrackMode::MsdfPrimary,
            ..Default::default()
        };
        let mode_msdf = cache.observe_zoom(1.35, &msdf_cfg, t0 + Duration::from_millis(180));
        assert_eq!(mode_msdf, GLYPH_MODE_MSDF);
        assert!(
            !cache.is_settled_alpha8(),
            "切回 MsdfPrimary 后停稳标记必须清零"
        );
    }

    #[test]
    fn projected_lines_share_arc_and_owner_eviction_releases_entries() {
        let mut cache = ZoomDecoupledTextCache::new();
        let config = ZoomTextConfig::default();
        let node = test_node();
        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(500.0, 500.0));
        let now = Instant::now();
        let cam = GraphCamera::default();

        let first = cache.project_visible_labels(
            &[node.clone()],
            &[],
            &TextProjectParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                config: &config,
                now,
            },
        );
        let second = cache.project_visible_labels(
            &[node.clone()],
            &[],
            &TextProjectParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                config: &config,
                now,
            },
        );
        assert!(!first.is_empty());
        assert!(
            Arc::ptr_eq(&first[0].lines, &second[0].lines),
            "重复投影必须共享 Arc<[String]>，禁止逐帧深拷贝"
        );
        assert!(cache.len() >= 2);

        // 按存活集合与按单节点分别验证缓存回收。
        let mut keep = HashSet::new();
        keep.insert(node.key);
        cache.retain_owners(&keep);
        assert!(cache.len() >= 2);

        cache.remove_owner(node.key);
        assert!(cache.is_empty(), "移除对应 owner 后缓存应全部释放");
    }
}
