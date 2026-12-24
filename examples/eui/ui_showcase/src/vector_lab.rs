//! Bounded, event-driven comparison of the shared SVG vector and raster paths.
use std::{any::Any, sync::Arc};

use cell_graphics::{
    svg::{SvgDocument, VectorGeometry},
    vector_cache::VectorCache,
};
use eui::{
    Button, ButtonStyle, Label, LabelStyle, LayoutConstraints, Renderer, Theme, UiAction,
    UiActionKind, Widget, WidgetId, WidgetInvalidation,
};
use math::{Color32, Rect, Vec2};

const CACHE_BYTES: usize = 4 * 1024 * 1024;
const SOURCE_BUDGET: usize = 1024 * 1024;
const BASE_SIZE: f32 = 64.0;
const MAX_RASTER_EDGE: u32 = 512;
const MAX_VECTOR_EDGE: u32 = 1024;
const HEIGHT: f32 = 790.0;
#[derive(Clone, Copy, PartialEq, Eq)]
enum SampleId {
    Hole,
    OpenFill,
    Arc,
    Transform,
    Stroke,
    LinearGradient,
    RadialGradient,
    InlineStyle,
    Invalid,
}

const SAMPLES: [(SampleId, &str, &[u8]); 9] = [
    (
        SampleId::Hole,
        "孔洞 · evenodd",
        include_bytes!("../assets/svg/hole.svg"),
    ),
    (
        SampleId::OpenFill,
        "开放路径填充",
        include_bytes!("../assets/svg/open-fill.svg"),
    ),
    (
        SampleId::Arc,
        "圆弧",
        include_bytes!("../assets/svg/arcs.svg"),
    ),
    (
        SampleId::Transform,
        "组合变换",
        include_bytes!("../assets/svg/transforms.svg"),
    ),
    (
        SampleId::Stroke,
        "圆角描边",
        include_bytes!("../assets/svg/stroke.svg"),
    ),
    (
        SampleId::LinearGradient,
        "线性渐变",
        include_bytes!("../assets/svg/gradient.svg"),
    ),
    (
        SampleId::RadialGradient,
        "径向渐变 · 偏心",
        include_bytes!("../assets/svg/radial-gradient.svg"),
    ),
    (
        SampleId::InlineStyle,
        "内联样式",
        include_bytes!("../assets/svg/inline-style.svg"),
    ),
    (
        SampleId::Invalid,
        "非法输入",
        include_bytes!("../assets/svg/invalid.svg"),
    ),
];
const ZOOM: usize = 0;
const VECTOR_TITLE: usize = 1;
const VECTOR_STATE: usize = 3;
const RASTER_STATE: usize = 4;
const STATS: usize = 5;
const HINT: usize = 6;
const GPU_STATS: usize = 7;

#[derive(Clone, Copy)]
enum Command {
    Zoom(f32),
    ZoomBy(f32),
    Pan(f32, f32),
    Rotate,
    Reset,
    Repeat,
}

pub struct VectorLab {
    id: WidgetId,
    bounds: Rect,
    theme: Theme,
    samples: Vec<Button>,
    controls: Vec<(Command, Button)>,
    labels: Vec<Label>,
    selected: usize,
    documents: Vec<Option<Arc<SvgDocument>>>,
    source_errors: Vec<Option<String>>,
    cache: VectorCache,
    geometry: Option<Arc<VectorGeometry>>,
    raster: Option<Arc<[u8]>>,
    raster_edge: u32,
    dpr: f32,
    zoom: f32,
    pan: Vec2,
    radians: f32,
    parses: u64,
    rasterizations: u64,
    gpu_stats: [u64; 6],
    // Avoid regeneration after theme, scroll, and parent relayout.
    prepared: Option<(usize, u32)>,
    viewports: [Rect; 2],
    dirty: bool,
}

impl VectorLab {
    pub fn new() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: WidgetId::new_v4(), bounds: zero, theme: Theme::default(),
            samples: SAMPLES.iter().map(|(_,name,_)| Button::new(*name)).collect(),
            controls: [
                (Command::Zoom(0.25), "25%"), (Command::Zoom(1.0), "100%"),
                (Command::Zoom(4.0), "400%"), (Command::Zoom(8.0), "800%"),
                (Command::ZoomBy(0.5), "−"), (Command::ZoomBy(2.0), "+"),
                (Command::Reset, "复位"),
                (Command::Pan(-20.0,0.0), "左移"), (Command::Pan(20.0,0.0), "右移"),
                (Command::Pan(0.0,-20.0), "上移"), (Command::Pan(0.0,20.0), "下移"),
                (Command::Rotate, "旋转 30°"), (Command::Repeat, "复用 ×1000"),
            ].into_iter().map(|(command,label)| (command,Button::new(label))).collect(),
            labels: ["", "矢量 · GPU 局部 MSAA 合成", "光栅 · CPU 栅格化", "", "", "",
                "同源、同缩放与旋转；原色 SVG 不随主题染色。\n光栅最长边限制 512 物理像素，超出后放大现有像素。\n线性与偏心径向渐变同步对照，径向样本含非等比变换；非法输入清空旧结果。\n性能为累计操作计数，不代表 GPU 时间；空闲时不轮询或准备资源。",
                "GPU · 还没有图形准备记录",
            ].into_iter().map(Label::new).collect(),
            selected: 0, documents: (0..SAMPLES.len()).map(|_|None).collect(),
            source_errors: vec![None; SAMPLES.len()], cache: VectorCache::new(CACHE_BYTES),
            geometry: None, raster: None, raster_edge: 0, dpr:1.0, zoom:1.0, pan:Vec2::ZERO,
            radians:0.0, parses:0, rasterizations:0, gpu_stats:[0;6], prepared:None, viewports:[zero;2], dirty:true,
        }
    }

    pub fn set_dpr(&mut self, dpr: f32) {
        if dpr.is_finite() && dpr > 0.0 && dpr != self.dpr {
            self.dpr = dpr;
            if self.prepared.is_some() {
                self.prepare();
            }
            self.dirty = true;
        }
    }

    /// Host-provided counters only. Cache hits deliberately do not participate:
    /// repainting this label may itself cause a harmless GPU cache hit.
    pub fn set_gpu_stats(&mut self, values: [u64; 6]) -> bool {
        if self.gpu_stats == values {
            return false;
        }
        self.gpu_stats = values;
        let [
            preparations,
            geometry_upload_bytes,
            vector_bytes,
            raster_bytes,
            geometry_bytes,
            msaa_bytes,
        ] = values;
        self.labels[GPU_STATS].set_text(format!(
            "宿主 GPU 矢量准备 {preparations} 次 · 几何上传 {geometry_upload_bytes} B\nGPU 当前：矢量 {vector_bytes} B · 光栅 {raster_bytes} B · 几何 {geometry_bytes} B · MSAA {msaa_bytes} B"
        ));
        self.dirty = true;
        true
    }

    fn target_edge(&self) -> u32 {
        (BASE_SIZE * self.zoom * self.dpr).ceil().max(1.0) as u32
    }

    fn prepare(&mut self) {
        let edge = self.target_edge();
        if self.prepared == Some((self.selected, edge)) {
            return;
        }
        let reuse_raster = self
            .prepared
            .is_some_and(|(sample, _)| sample == self.selected)
            && self.raster.is_some()
            && self.raster_edge == edge.min(MAX_RASTER_EDGE);
        self.prepared = Some((self.selected, edge));
        self.geometry = None;
        if !reuse_raster {
            self.raster = None;
            self.raster_edge = 0;
        }
        if self.documents[self.selected].is_none() && self.source_errors[self.selected].is_none() {
            self.parses += 1;
            match SvgDocument::parse(SAMPLES[self.selected].2, SOURCE_BUDGET) {
                Ok(doc) => self.documents[self.selected] = Some(Arc::new(doc)),
                Err(error) => self.source_errors[self.selected] = Some(error.to_string()),
            }
        }
        if let Some(doc) = &self.documents[self.selected] {
            let density = edge as f32 / doc.size().0.max(doc.size().1) as f32;
            if edge > MAX_VECTOR_EDGE {
                self.labels[VECTOR_STATE].set_text(format!(
                    "矢量未提交 · 需要 {edge} 物理像素\n超过 {MAX_VECTOR_EDGE} 上限，请降低倍率。"
                ));
            } else {
                match self.cache.prepare(doc, density, false) {
                    Ok(geometry) => {
                        self.labels[VECTOR_STATE].set_text(format!(
                            "{} 顶点 · {} 三角形",
                            geometry.vertices.len(),
                            geometry.indices.len() / 3
                        ));
                        self.geometry = Some(geometry);
                    }
                    Err(error) => {
                        self.labels[VECTOR_STATE].set_text(format!("矢量未生成\n{error}"))
                    }
                }
            }
            self.raster_edge = edge.min(MAX_RASTER_EDGE);
            let pixels = if reuse_raster {
                Ok(self.raster.clone().unwrap())
            } else {
                self.rasterizations += 1;
                doc.rasterize(self.raster_edge, self.raster_edge, false)
                    .map(Arc::<[u8]>::from)
            };
            match pixels {
                Ok(pixels) => {
                    self.raster = Some(pixels);
                    self.labels[RASTER_STATE].set_text(format!(
                        "{} × {} 物理像素{}",
                        self.raster_edge,
                        self.raster_edge,
                        if edge > MAX_RASTER_EDGE {
                            "\n已达到 512 上限 · 当前为像素放大"
                        } else {
                            "\n按当前显示密度生成"
                        }
                    ));
                }
                Err(error) => self.labels[RASTER_STATE].set_text(format!("光栅未生成\n{error}")),
            }
        } else {
            let reason = self.source_errors[self.selected]
                .as_deref()
                .unwrap_or("未解析");
            self.labels[VECTOR_STATE].set_text(format!("输入被拒绝\n{reason}"));
            self.labels[RASTER_STATE].set_text("输入被拒绝 · 无光栅结果");
        }
        self.refresh_labels();
    }

    fn refresh_labels(&mut self) {
        self.labels[ZOOM].set_text(format!(
            "{} · 缩放 {:.0}% · DPR {:.2} · 旋转 {:.0}° · 位移 ({:.0}, {:.0})",
            SAMPLES[self.selected].1,
            self.zoom * 100.0,
            self.dpr,
            self.radians.to_degrees(),
            self.pan.x,
            self.pan.y
        ));
        let stats = self.cache.stats();
        self.labels[STATS].set_text(format!("解析 {} 次 · 三角化 {} 次 · 缓存命中 {} 次 · 光栅化 {} 次\nCPU 几何缓存 {} / {} KiB · 当前光栅 {} KiB",
            self.parses,stats.tessellations,stats.hits,self.rasterizations,stats.bytes/1024,CACHE_BYTES/1024,
            self.raster.as_ref().map_or(0,|pixels| pixels.len()/1024)));
        self.dirty = true;
    }

    pub fn handle_actions(&mut self, actions: &[UiAction]) -> bool {
        let mut handled = false;
        for action in actions {
            if action.kind != UiActionKind::Activated {
                continue;
            }
            if let Some(index) = self
                .samples
                .iter()
                .position(|button| button.id() == action.source)
            {
                if self.selected != index {
                    self.selected = index;
                    self.prepare();
                }
                self.refresh_styles();
                handled = true;
            } else if let Some(command) = self
                .controls
                .iter()
                .find_map(|(command, button)| (button.id() == action.source).then_some(*command))
            {
                self.execute(command);
                handled = true;
            }
        }
        handled
    }

    fn execute(&mut self, command: Command) {
        match command {
            Command::Zoom(zoom) => self.zoom = zoom,
            Command::ZoomBy(factor) => self.zoom = (self.zoom * factor).clamp(0.25, 8.0),
            Command::Pan(x, y) => {
                self.pan.x = (self.pan.x + x).clamp(-256.0, 256.0);
                self.pan.y = (self.pan.y + y).clamp(-256.0, 256.0);
            }
            Command::Rotate => {
                self.radians = (self.radians + std::f32::consts::PI / 6.0) % std::f32::consts::TAU
            }
            Command::Reset => {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
                self.radians = 0.0;
            }
            Command::Repeat => {
                if let Some(doc) = &self.documents[self.selected] {
                    let density = self.target_edge() as f32 / doc.size().0.max(doc.size().1) as f32;
                    // A rejected source is not sent through expensive tessellation again.
                    if self.geometry.is_some() {
                        for _ in 0..1000 {
                            let _ = self.cache.prepare(doc, density, false);
                        }
                    }
                }
            }
        }
        self.prepare();
        self.refresh_labels();
    }

    fn refresh_styles(&mut self) {
        for (index, button) in self.samples.iter_mut().enumerate() {
            let mut style = ButtonStyle::from_theme(&self.theme)
                .with_font_size(12.0)
                .with_padding(Vec2::new(8.0, 5.0))
                .with_min_size(Vec2::new(44.0, 28.0));
            if index == self.selected {
                style.normal.border_color = Some(self.theme.palette.accent);
                style.normal.text_color = self.theme.palette.accent;
            }
            *button.style_mut() = style;
        }
        for (_, button) in &mut self.controls {
            *button.style_mut() = ButtonStyle::from_theme(&self.theme)
                .with_font_size(12.0)
                .with_padding(Vec2::new(6.0, 5.0))
                .with_min_size(Vec2::new(44.0, 28.0));
        }
    }

    fn image_rect(&self, viewport: Rect) -> Rect {
        let size = Vec2::new(BASE_SIZE * self.zoom, BASE_SIZE * self.zoom);
        let origin = (viewport.min + viewport.max - size) * 0.5 + self.pan;
        Rect::from_min_max(origin, origin + size)
    }
}

impl Widget for VectorLab {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(950.0, HEIGHT)
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(950.0, HEIGHT))
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + Vec2::new(max_size.x, HEIGHT));
        let x = origin.x;
        let y = origin.y;
        let w = max_size.x;
        for (index, button) in self.samples.iter_mut().enumerate() {
            button.layout(
                Vec2::new(x, y + 134.0 + index as f32 * 38.0),
                Vec2::new(136.0, 30.0),
            );
        }
        for (index, (_, button)) in self.controls.iter_mut().enumerate() {
            let (column, row) = if index < 7 {
                (index, 0)
            } else {
                (index - 7, 1)
            };
            button.layout(
                Vec2::new(x + column as f32 * 88.0, y + row as f32 * 38.0),
                Vec2::new(80.0, 30.0),
            );
        }
        self.labels[ZOOM].layout(Vec2::new(x, y + 80.0), Vec2::new(w, 24.0));
        let col_w = ((w - 164.0) / 2.0).max(100.0);
        for index in 0..2 {
            let cx = x + 148.0 + index as f32 * (col_w + 16.0);
            self.labels[VECTOR_TITLE + index]
                .layout(Vec2::new(cx, y + 110.0), Vec2::new(col_w, 24.0));
            self.viewports[index] =
                Rect::from_min_max(Vec2::new(cx, y + 140.0), Vec2::new(cx + col_w, y + 480.0));
            self.labels[VECTOR_STATE + index]
                .layout(Vec2::new(cx, y + 490.0), Vec2::new(col_w, 76.0));
        }
        self.labels[STATS].layout(Vec2::new(x, y + 580.0), Vec2::new(w, 48.0));
        self.labels[GPU_STATS].layout(Vec2::new(x, y + 636.0), Vec2::new(w, 48.0));
        self.labels[HINT].layout(Vec2::new(x, y + 696.0), Vec2::new(w, 84.0));
        self.prepare();
    }
    fn render(&self, renderer: &mut Renderer) {
        for (index, viewport) in self.viewports.iter().enumerate() {
            if !renderer.is_rect_visible(*viewport) {
                continue;
            }
            renderer.push_clip(*viewport);
            renderer.draw_rect(*viewport, Some(self.theme.palette.field), None);
            let rect = self.image_rect(*viewport);
            if index == 0 {
                if let Some(geometry) = &self.geometry {
                    renderer.draw_vector_rotated(geometry, rect, Color32::white(), self.radians);
                }
            } else if let Some(raster) = &self.raster {
                renderer.draw_raster_rotated(
                    raster,
                    self.raster_edge,
                    self.raster_edge,
                    rect,
                    Color32::white(),
                    self.radians,
                );
            }
            renderer.pop_clip();
        }
        self.visit_children(&mut |child| renderer.render_widget(child));
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for button in &self.samples {
            visitor(button);
        }
        for (_, button) in &self.controls {
            visitor(button);
        }
        for label in &self.labels {
            visitor(label);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for button in &mut self.samples {
            visitor(button);
        }
        for (_, button) in &mut self.controls {
            visitor(button);
        }
        for label in &mut self.labels {
            visitor(label);
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.refresh_styles();
        for label in &mut self.labels {
            let mut style = LabelStyle::from_theme(theme);
            style.font_size = 12.0;
            style.padding = Vec2::ZERO;
            *label.style_mut() = style;
        }
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for VectorLab {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        self.measure(input.constraints)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::WidgetExt;

    fn laid_out() -> VectorLab {
        let mut lab = VectorLab::new();
        lab.apply_theme(&Theme::dark());
        lab.layout(Vec2::ZERO, Vec2::new(950.0, HEIGHT));
        lab
    }

    fn select(lab: &mut VectorLab, index: usize) {
        assert!(lab.handle_actions(&[UiAction::new(
            lab.samples[index].id(),
            UiActionKind::Activated
        )]));
    }

    fn sample_index(id: SampleId) -> usize {
        SAMPLES
            .iter()
            .position(|sample| sample.0 == id)
            .expect("registered fixture")
    }

    #[test]
    fn source_preparation_is_lazy_and_pan_rotation_theme_reuse_both_outputs() {
        let mut lab = VectorLab::new();
        lab.set_dpr(2.0);
        assert_eq!(lab.parses, 0);
        lab.layout(Vec2::ZERO, Vec2::new(950.0, HEIGHT));
        let geometry = lab.geometry.clone().unwrap();
        let raster = lab.raster.clone().unwrap();
        let parses = lab.parses;
        let tessellations = lab.cache.stats().tessellations;
        let rasterizations = lab.rasterizations;
        lab.execute(Command::Pan(20.0, 0.0));
        lab.execute(Command::Rotate);
        lab.apply_theme(&Theme::light());
        lab.layout(Vec2::new(12.0, -300.0), Vec2::new(950.0, HEIGHT));
        assert!(Arc::ptr_eq(&geometry, lab.geometry.as_ref().unwrap()));
        assert!(Arc::ptr_eq(&raster, lab.raster.as_ref().unwrap()));
        assert_eq!(
            (
                lab.parses,
                lab.cache.stats().tessellations,
                lab.rasterizations
            ),
            (parses, tessellations, rasterizations)
        );
        lab.execute(Command::Repeat);
        assert_eq!(lab.cache.stats().tessellations, tessellations);
        assert_eq!(lab.cache.stats().hits, 1000);
    }

    #[test]
    fn high_zoom_and_dpr_cap_raster_and_reuse_capped_pixels() {
        let mut lab = laid_out();
        lab.set_dpr(2.0);
        lab.execute(Command::Zoom(4.0));
        let raster = lab.raster.clone().unwrap();
        let rasterizations = lab.rasterizations;
        lab.execute(Command::Zoom(8.0));
        assert_eq!(lab.target_edge(), 1024);
        assert_eq!(lab.raster_edge, 512);
        assert_eq!(lab.raster.as_ref().unwrap().len(), 512 * 512 * 4);
        assert!(Arc::ptr_eq(&raster, lab.raster.as_ref().unwrap()));
        assert_eq!(lab.rasterizations, rasterizations);
        assert!(lab.labels[RASTER_STATE].text().contains("上限"));
        assert!(lab.cache.stats().bytes <= CACHE_BYTES);
        lab.execute(Command::ZoomBy(2.0));
        assert_eq!(lab.zoom, 8.0);
        lab.set_dpr(f32::NAN);
        assert_eq!(lab.dpr, 2.0);
    }

    #[test]
    fn supported_samples_and_invalid_source_clear_previous_outputs_and_recover() {
        let mut lab = laid_out();
        for (index, sample) in SAMPLES
            .iter()
            .enumerate()
            .filter(|(_, sample)| sample.0 != SampleId::Invalid)
        {
            select(&mut lab, index);
            assert!(
                lab.geometry.is_some(),
                "{}: {}",
                sample.1,
                lab.labels[VECTOR_STATE].text()
            );
            assert!(lab.raster.is_some());
        }
        select(&mut lab, sample_index(SampleId::Invalid));
        assert!(lab.geometry.is_none());
        assert!(lab.raster.is_none());
        assert!(lab.labels[VECTOR_STATE].text().contains("拒绝"));
        let parses = lab.parses;
        lab.execute(Command::Zoom(2.0));
        assert_eq!(lab.parses, parses);
        select(&mut lab, sample_index(SampleId::LinearGradient));
        assert!(lab.geometry.is_some() && lab.raster.is_some());
        assert_eq!(lab.parses, parses);
    }

    #[test]
    fn gradient_pan_rotation_and_theme_preserve_prepared_resources() {
        let mut lab = laid_out();
        for id in [SampleId::LinearGradient, SampleId::RadialGradient] {
            select(&mut lab, sample_index(id));
            let geometry = lab.geometry.clone().expect("supported gradient geometry");
            let raster = lab.raster.clone().expect("gradient raster comparison");
            let before = (
                lab.parses,
                lab.rasterizations,
                lab.cache.stats().tessellations,
            );
            lab.execute(Command::Pan(20.0, 0.0));
            lab.execute(Command::Rotate);
            lab.apply_theme(&Theme::light());
            lab.layout(Vec2::ZERO, Vec2::new(950.0, HEIGHT));
            assert!(Arc::ptr_eq(&geometry, lab.geometry.as_ref().unwrap()));
            assert!(Arc::ptr_eq(&raster, lab.raster.as_ref().unwrap()));
            assert_eq!(
                before,
                (
                    lab.parses,
                    lab.rasterizations,
                    lab.cache.stats().tessellations
                )
            );
        }
    }

    #[test]
    fn final_controls_and_diagnostics_stay_inside_natural_height() {
        let mut lab = laid_out();
        for width in [750.0, 950.0, 1250.0] {
            lab.layout(Vec2::new(32.0, -200.0), Vec2::new(width, HEIGHT));
            lab.visit_children(&mut |child| {
                assert!(child.bounds().max.y <= lab.bounds().max.y);
                assert!(child.bounds().max.x <= lab.bounds().max.x);
            });
            assert!(lab.viewports[0].max.x < lab.viewports[1].min.x);
        }
    }

    #[test]
    fn unchanged_gpu_observations_stay_clean_without_preparing_resources() {
        let mut lab = laid_out();
        let before = (
            lab.parses,
            lab.rasterizations,
            lab.cache.stats().tessellations,
        );
        let values = [2, 1200, 65536, 16384, 1200, 262144];
        assert!(lab.set_gpu_stats(values));
        assert!(lab.labels[GPU_STATS].text().contains("65536 B"));
        lab.mark_clean();
        assert!(!lab.set_gpu_stats(values));
        assert!(!lab.is_dirty());
        assert_eq!(
            before,
            (
                lab.parses,
                lab.rasterizations,
                lab.cache.stats().tessellations
            )
        );
    }

    #[test]
    fn dpr_three_vector_limit_is_explicit_and_lower_zoom_recovers() {
        let mut lab = laid_out();
        lab.set_dpr(3.0);
        let parses = lab.parses;
        let tessellations = lab.cache.stats().tessellations;
        lab.execute(Command::Zoom(8.0));
        assert_eq!(lab.target_edge(), 1536);
        assert!(lab.geometry.is_none());
        assert!(lab.raster.is_some());
        assert_eq!(lab.raster_edge, 512);
        assert!(lab.labels[VECTOR_STATE].text().contains("1024 上限"));
        assert_eq!(lab.cache.stats().tessellations, tessellations);
        lab.execute(Command::Zoom(1.0));
        assert!(lab.geometry.is_some());
        assert_eq!(lab.raster_edge, 192);
        assert_eq!(lab.parses, parses);
        assert!(!lab.labels[VECTOR_STATE].text().contains("上限"));
    }
}
