//! 独立的粒子系统上下文属性编辑器（ParticleInspector），不含实时烟火逻辑。
use super::curve_preview::{ColorRampWidget, SizeCurveWidget};
use super::hierarchy::ParticleSelection;
use crate::effect_author_inspector::{
    EffectApplyRequest, EffectAuthorDecision, EffectAuthorFrame, EffectAuthorVersion,
    EffectSubmissionResult, EffectViewLease,
};
use cell_3d::{
    asset::{AssetData, AssetDocument, LocalId},
    effects::{
        BlendMode, Burst, CurveKey, EffectAnchor, EffectAsset, EffectOutput, EffectPath,
        EffectTransform, Emitter, Flipbook, FlipbookOrder, FlipbookSampling, Motion,
        ParticleSpace, PlayMode, ResourceKind, SurfaceGeometry, UvTransform,
    },
};
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, WidgetId, WidgetRef,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumField {
    // Global
    DurationTicks,
    Seed,
    // Emitter
    EmitWinStart,
    EmitWinEnd,
    EmitRate,
    EmitLifeMin,
    EmitLifeMax,
    EmitTx,
    EmitTy,
    EmitTz,
    BurstTick,
    BurstCount,
    SpeedMin,
    SpeedMax,
    ConeDegrees,
    AccelX,
    AccelY,
    AccelZ,
    PathRadius,
    SizeKeyU,
    SizeKeyVal,
    ColorKeyU,
    ColorR,
    ColorG,
    ColorB,
    ColorA,
    OutputIntensity,
    UvScrollU,
    UvScrollV,
    FbCols,
    FbRows,
    FbCount,
    // Path Bezier segment control points
    PathP0X,
    PathP0Y,
    PathP0Z,
    PathP1X,
    PathP1Y,
    PathP1Z,
    PathP2X,
    PathP2Y,
    PathP2Z,
    PathP3X,
    PathP3Y,
    PathP3Z,
    // Anchor
    AnchorTx,
    AnchorTy,
    AnchorTz,
    AnchorSx,
    AnchorSy,
    AnchorSz,
    // Surface
    SurfWinStart,
    SurfWinEnd,
    SurfIntensity,
    SurfQuadW,
    SurfQuadH,
    // Volume
    VolExtinction,
    VolDensity,
    VolNoiseScale,
    VolFlowFreq,
    VolRed,
    VolGreen,
    VolBlue,
    VolSmoke,
    VolSoot,
    VolBillow,
}

struct FieldSpec {
    field: NumField,
    label: &'static str,
    min: f64,
    max: f64,
    step: f64,
    integer: bool,
}

const fn fspec(
    field: NumField,
    label: &'static str,
    min: f64,
    max: f64,
    step: f64,
    integer: bool,
) -> FieldSpec {
    FieldSpec {
        field,
        label,
        min,
        max,
        step,
        integer,
    }
}

struct Baseline {
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    hash: db::BlobId,
    definition: EffectAsset,
}

/// 粒子编辑器的右侧上下文属性表单，按 `ParticleSelection` 切换面板。
pub struct ParticleInspector {
    status: WidgetId,
    section_title: WidgetId,
    // Context visibility wrappers
    global_section: WidgetId,
    emitter_section: WidgetId,
    ballistic_section: WidgetId,
    path_motion_section: WidgetId,
    flipbook_section: WidgetId,
    path_section: WidgetId,
    anchor_section: WidgetId,
    surface_section: WidgetId,
    volume_section: WidgetId,
    info_section: WidgetId,
    info_label: WidgetId,
    // Select & checkbox & structural action widgets
    play_mode: WidgetId,
    emit_duplicate: WidgetId,
    emit_delete: WidgetId,
    emit_anchor: WidgetId,
    emit_motion: WidgetId,
    emit_path: WidgetId,
    emit_burst: WidgetId,
    burst_add: WidgetId,
    burst_remove: WidgetId,
    size_curve_preview: WidgetId,
    emit_size_key: WidgetId,
    size_key_add: WidgetId,
    size_key_remove: WidgetId,
    color_ramp_preview: WidgetId,
    emit_color_key: WidgetId,
    color_key_add: WidgetId,
    color_key_remove: WidgetId,
    emit_texture: WidgetId,
    emit_blend: WidgetId,
    emit_flipbook: WidgetId,
    path_segment: WidgetId,
    path_seg_add: WidgetId,
    path_seg_remove: WidgetId,
    path_delete: WidgetId,
    anchor_delete: WidgetId,
    surf_blend: WidgetId,
    vol_quality: WidgetId,
    vol_phase: WidgetId,
    // Numeric inputs
    numbers: Vec<(FieldSpec, WidgetId)>,
    // Footer actions
    apply: WidgetId,
    cancel: WidgetId,
    retry: WidgetId,
    verify: WidgetId,
    // State
    selected: ParticleSelection,
    burst_index: usize,
    size_key_index: usize,
    color_key_index: usize,
    path_seg_index: usize,
    vol_color_index: usize,
    baseline: Option<Baseline>,
    draft: Option<EffectAsset>,
    writable: bool,
    pending: bool,
    submitted: bool,
    unknown: bool,
    dirty: bool,
    message: Option<String>,
    source_error: Option<String>,
    preview_generation: u64,
    preview_authorized: bool,
    editing: Option<(WidgetId, EffectAuthorVersion, EffectViewLease)>,
    option_generation: u64,
}

impl ParticleInspector {
    pub fn new() -> (WidgetRef, Self) {
        let mut root = eui::VBox::new();
        root.set_padding(math::Vec2::splat(10.));
        root.set_spacing(7.);

        let status = root.push(eui::Label::new("正在读取粒子作者状态…"));
        let section_title = root.push(eui::Label::new("粒子属性"));

        let mut numbers = Vec::new();
        let mut add_num = |parent: &mut eui::VBox, spec: FieldSpec| {
            parent.push(eui::Label::new(spec.label));
            let mut input = eui::InputNumber::new();
            input.set_bounds(Some(spec.min), Some(spec.max));
            input.set_step(spec.step);
            input.set_format(if spec.integer { "#" } else { "#.###" });
            input.set_drag_to_adjust(true);
            let id = parent.push(input);
            numbers.push((spec, id));
            id
        };

        // 1. Global section
        let mut global_box = eui::VBox::new();
        global_box.set_spacing(6.);
        global_box.push(eui::Label::new("播放模式"));
        let play_mode = global_box.push(eui::Select::new(vec![]));
        add_num(
            &mut global_box,
            fspec(NumField::DurationTicks, "总时长 (ticks · 120Hz)", 1., 7200., 12., true),
        );
        add_num(
            &mut global_box,
            fspec(NumField::Seed, "随机种子", 0., u32::MAX as f64, 1., true),
        );
        stretch_rows(&mut global_box);
        let global_section = push_vis(&mut root, Box::new(global_box), false);

        // 2. Emitter section
        let mut emit_box = eui::VBox::new();
        emit_box.set_spacing(6.);

        let mut emit_header_btns = eui::HBox::new();
        emit_header_btns.set_spacing(6.);
        let emit_duplicate = emit_header_btns.push(eui::Button::new("复制发射器"));
        let emit_delete = emit_header_btns.push(eui::Button::new("删除发射器"));
        emit_box.push(emit_header_btns);

        let mut emit_basic = eui::VBox::new();
        emit_basic.set_spacing(5.);
        emit_basic.push(eui::Label::new("绑定锚点"));
        let emit_anchor = emit_basic.push(eui::Select::new(vec![]));
        add_num(&mut emit_basic, fspec(NumField::EmitWinStart, "发射窗口起点 (tick)", 0., 7199., 1., true));
        add_num(&mut emit_basic, fspec(NumField::EmitWinEnd, "发射窗口终点 (tick)", 1., 7200., 1., true));
        add_num(&mut emit_basic, fspec(NumField::EmitRate, "发射速率 (个/秒)", 0., 4096., 5., true));
        add_num(&mut emit_basic, fspec(NumField::EmitLifeMin, "最短生命期 (tick)", 1., 3600., 1., true));
        add_num(&mut emit_basic, fspec(NumField::EmitLifeMax, "最长生命期 (tick)", 1., 3600., 1., true));
        add_num(&mut emit_basic, fspec(NumField::EmitTx, "局部偏移 · X", -10000., 10000., 0.05, false));
        add_num(&mut emit_basic, fspec(NumField::EmitTy, "局部偏移 · Y", -10000., 10000., 0.05, false));
        add_num(&mut emit_basic, fspec(NumField::EmitTz, "局部偏移 · Z", -10000., 10000., 0.05, false));
        stretch_rows(&mut emit_basic);

        // Bursts sub-group
        let mut burst_box = eui::VBox::new();
        burst_box.set_spacing(5.);
        burst_box.push(eui::Label::new("当前爆发项"));
        let emit_burst = burst_box.push(eui::Select::new(vec![]));
        add_num(&mut burst_box, fspec(NumField::BurstTick, "触发时刻 (tick)", 0., 7199., 1., true));
        add_num(&mut burst_box, fspec(NumField::BurstCount, "爆发粒子数", 1., 4096., 5., true));
        let mut burst_btns = eui::HBox::new();
        burst_btns.set_spacing(6.);
        let burst_add = burst_btns.push(eui::Button::new("+ 添加爆发"));
        let burst_remove = burst_btns.push(eui::Button::new("删除爆发"));
        burst_box.push(burst_btns);
        stretch_rows(&mut burst_box);

        // Motion sub-group
        let mut motion_box = eui::VBox::new();
        motion_box.set_spacing(5.);
        motion_box.push(eui::Label::new("运动类型"));
        let emit_motion = motion_box.push(eui::Select::new(vec![]));

        let mut ballistic_box = eui::VBox::new();
        ballistic_box.set_spacing(5.);
        add_num(&mut ballistic_box, fspec(NumField::SpeedMin, "初速度下限", 0., 100., 0.1, false));
        add_num(&mut ballistic_box, fspec(NumField::SpeedMax, "初速度上限", 0., 100., 0.1, false));
        add_num(&mut ballistic_box, fspec(NumField::ConeDegrees, "发射锥角 (°)", 0., 180., 1., false));
        add_num(&mut ballistic_box, fspec(NumField::AccelX, "加速度 · X", -100., 100., 0.1, false));
        add_num(&mut ballistic_box, fspec(NumField::AccelY, "加速度 · Y", -100., 100., 0.1, false));
        add_num(&mut ballistic_box, fspec(NumField::AccelZ, "加速度 · Z", -100., 100., 0.1, false));
        stretch_rows(&mut ballistic_box);
        let ballistic_section = push_vis(&mut motion_box, Box::new(ballistic_box), true);

        let mut path_motion_box = eui::VBox::new();
        path_motion_box.set_spacing(5.);
        path_motion_box.push(eui::Label::new("绑定路径"));
        let emit_path = path_motion_box.push(eui::Select::new(vec![]));
        add_num(&mut path_motion_box, fspec(NumField::PathRadius, "径向散布半径", 0., 1., 0.01, false));
        stretch_rows(&mut path_motion_box);
        let path_motion_section = push_vis(&mut motion_box, Box::new(path_motion_box), false);
        stretch_rows(&mut motion_box);

        // Curves sub-group (with visual previews + keyframe u + add/remove)
        let mut curve_box = eui::VBox::new();
        curve_box.set_spacing(5.);
        curve_box.push(eui::Label::new("尺寸曲线关键帧 (Size Over Life)"));
        let size_curve_preview = curve_box.push(SizeCurveWidget::new());
        let emit_size_key = curve_box.push(eui::Select::new(vec![]));
        let mut size_btns = eui::HBox::new();
        size_btns.set_spacing(6.);
        let size_key_add = size_btns.push(eui::Button::new("+ 尺寸帧"));
        let size_key_remove = size_btns.push(eui::Button::new("删除尺寸帧"));
        curve_box.push(size_btns);
        add_num(&mut curve_box, fspec(NumField::SizeKeyU, "尺寸帧位置 u (0..1)", 0.001, 0.999, 0.05, false));
        add_num(&mut curve_box, fspec(NumField::SizeKeyVal, "粒子尺寸", 0., 10., 0.02, false));

        curve_box.push(eui::Label::new("颜色曲线关键帧 (Color Over Life)"));
        let color_ramp_preview = curve_box.push(ColorRampWidget::new());
        let emit_color_key = curve_box.push(eui::Select::new(vec![]));
        let mut color_btns = eui::HBox::new();
        color_btns.set_spacing(6.);
        let color_key_add = color_btns.push(eui::Button::new("+ 颜色帧"));
        let color_key_remove = color_btns.push(eui::Button::new("删除颜色帧"));
        curve_box.push(color_btns);
        add_num(&mut curve_box, fspec(NumField::ColorKeyU, "颜色帧位置 u (0..1)", 0.001, 0.999, 0.05, false));
        add_num(&mut curve_box, fspec(NumField::ColorR, "线性颜色 · R", 0., 1., 0.02, false));
        add_num(&mut curve_box, fspec(NumField::ColorG, "线性颜色 · G", 0., 1., 0.02, false));
        add_num(&mut curve_box, fspec(NumField::ColorB, "线性颜色 · B", 0., 1., 0.02, false));
        add_num(&mut curve_box, fspec(NumField::ColorA, "透明度 · A", 0., 1., 0.02, false));
        stretch_rows(&mut curve_box);

        // Output sub-group
        let mut output_box = eui::VBox::new();
        output_box.set_spacing(5.);
        output_box.push(eui::Label::new("贴图资源"));
        let emit_texture = output_box.push(eui::Select::new(vec![]));
        output_box.push(eui::Label::new("混合模式"));
        let emit_blend = output_box.push(eui::Select::new(vec![]));
        add_num(&mut output_box, fspec(NumField::OutputIntensity, "发光强度", 0., 16., 0.1, false));
        add_num(&mut output_box, fspec(NumField::UvScrollU, "UV 卷动 · U/s", -64., 64., 0.05, false));
        add_num(&mut output_box, fspec(NumField::UvScrollV, "UV 卷动 · V/s", -64., 64., 0.05, false));
        let emit_flipbook = output_box.push(eui::Checkbox::new("启用 Flipbook 序列帧"));
        let mut fb_box = eui::VBox::new();
        fb_box.set_spacing(5.);
        add_num(&mut fb_box, fspec(NumField::FbCols, "图集列数 (columns)", 1., 32., 1., true));
        add_num(&mut fb_box, fspec(NumField::FbRows, "图集行数 (rows)", 1., 32., 1., true));
        add_num(&mut fb_box, fspec(NumField::FbCount, "有效帧数 (frame_count)", 1., 1024., 1., true));
        stretch_rows(&mut fb_box);
        let flipbook_section = push_vis(&mut output_box, Box::new(fb_box), false);
        stretch_rows(&mut output_box);

        let mut emit_collapse = eui::Collapse::new();
        emit_collapse.set_bordered(false);
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_basic", "基础与发射", emit_basic))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_motion", "运动模式 (Motion)", motion_box))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_curves", "生命周期曲线", curve_box))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_bursts", "爆发 (Bursts)", burst_box))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_output", "渲染输出与贴图", output_box))
            .expect("unique section");
        let _ = emit_collapse.set_expanded("emit_basic", true);
        let _ = emit_collapse.set_expanded("emit_motion", true);
        emit_box.push(emit_collapse);
        stretch_rows(&mut emit_box);
        let emitter_section = push_vis(&mut root, Box::new(emit_box), true);

        // 3. Path Bezier section
        let mut path_box = eui::VBox::new();
        path_box.set_spacing(5.);
        let mut path_btns = eui::HBox::new();
        path_btns.set_spacing(6.);
        let path_seg_add = path_btns.push(eui::Button::new("+ 追加段"));
        let path_seg_remove = path_btns.push(eui::Button::new("删除段"));
        let path_delete = path_btns.push(eui::Button::new("删除路径"));
        path_box.push(path_btns);
        path_box.push(eui::Label::new("当前贝塞尔段（编辑 P0/P3 自动保持 C⁰ 连续）"));
        let path_segment = path_box.push(eui::Select::new(vec![]));
        add_num(&mut path_box, fspec(NumField::PathP0X, "起点 P0 · X", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP0Y, "起点 P0 · Y", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP0Z, "起点 P0 · Z", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP1X, "控制点 P1 · X", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP1Y, "控制点 P1 · Y", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP1Z, "控制点 P1 · Z", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP2X, "控制点 P2 · X", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP2Y, "控制点 P2 · Y", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP2Z, "控制点 P2 · Z", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP3X, "终点 P3 · X", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP3Y, "终点 P3 · Y", -10000., 10000., 0.05, false));
        add_num(&mut path_box, fspec(NumField::PathP3Z, "终点 P3 · Z", -10000., 10000., 0.05, false));
        stretch_rows(&mut path_box);
        let path_section = push_vis(&mut root, Box::new(path_box), false);

        // 4. Anchor section
        let mut anchor_box = eui::VBox::new();
        anchor_box.set_spacing(5.);
        let anchor_delete = anchor_box.push(eui::Button::new("删除锚点"));
        add_num(&mut anchor_box, fspec(NumField::AnchorTx, "预览位置 · X", -10000., 10000., 0.05, false));
        add_num(&mut anchor_box, fspec(NumField::AnchorTy, "预览位置 · Y", -10000., 10000., 0.05, false));
        add_num(&mut anchor_box, fspec(NumField::AnchorTz, "预览位置 · Z", -10000., 10000., 0.05, false));
        add_num(&mut anchor_box, fspec(NumField::AnchorSx, "预览缩放 · X", 0.001, 100., 0.05, false));
        add_num(&mut anchor_box, fspec(NumField::AnchorSy, "预览缩放 · Y", 0.001, 100., 0.05, false));
        add_num(&mut anchor_box, fspec(NumField::AnchorSz, "预览缩放 · Z", 0.001, 100., 0.05, false));
        stretch_rows(&mut anchor_box);
        let anchor_section = push_vis(&mut root, Box::new(anchor_box), false);

        // 5. Surface section
        let mut surf_box = eui::VBox::new();
        surf_box.set_spacing(5.);
        add_num(&mut surf_box, fspec(NumField::SurfWinStart, "显示窗口起点 (tick)", 0., 7199., 1., true));
        add_num(&mut surf_box, fspec(NumField::SurfWinEnd, "显示窗口终点 (tick)", 1., 7200., 1., true));
        surf_box.push(eui::Label::new("混合模式"));
        let surf_blend = surf_box.push(eui::Select::new(vec![]));
        add_num(&mut surf_box, fspec(NumField::SurfIntensity, "发光强度", 0., 16., 0.1, false));
        add_num(&mut surf_box, fspec(NumField::SurfQuadW, "Quad 宽度", 0.001, 10., 0.05, false));
        add_num(&mut surf_box, fspec(NumField::SurfQuadH, "Quad 高度", 0.001, 10., 0.05, false));
        stretch_rows(&mut surf_box);
        let surface_section = push_vis(&mut root, Box::new(surf_box), false);

        // 6. Volume section
        let mut vol_box = eui::VBox::new();
        vol_box.set_spacing(5.);
        vol_box.push(eui::Label::new("采样质量"));
        let vol_quality = vol_box.push(eui::Select::new(vec![]));
        vol_box.push(eui::Label::new("气体颜色关键帧"));
        let vol_phase = vol_box.push(eui::Select::new(vec![]));
        add_num(&mut vol_box, fspec(NumField::VolExtinction, "消光系数", 0., 10000., 1., false));
        add_num(&mut vol_box, fspec(NumField::VolDensity, "体积密度", 0., 100., 0.05, false));
        add_num(&mut vol_box, fspec(NumField::VolNoiseScale, "噪声尺度", 0.001, 100000., 1., false));
        add_num(&mut vol_box, fspec(NumField::VolFlowFreq, "流动频率", 0., 10000., 0.1, false));
        add_num(&mut vol_box, fspec(NumField::VolRed, "气体颜色 · R", 0., 16., 0.01, false));
        add_num(&mut vol_box, fspec(NumField::VolGreen, "气体颜色 · G", 0., 16., 0.01, false));
        add_num(&mut vol_box, fspec(NumField::VolBlue, "气体颜色 · B", 0., 16., 0.01, false));
        add_num(&mut vol_box, fspec(NumField::VolSmoke, "烟气密度", 0., 100., 0.05, false));
        add_num(&mut vol_box, fspec(NumField::VolSoot, "烟灰浓度", 0., 100., 0.05, false));
        add_num(&mut vol_box, fspec(NumField::VolBillow, "翻卷强度", 0., 100., 0.01, false));
        stretch_rows(&mut vol_box);
        let volume_section = push_vis(&mut root, Box::new(vol_box), false);

        // 7. Info section (Resource summary)
        let mut info_box = eui::VBox::new();
        info_box.set_spacing(5.);
        let info_label = info_box.push(eui::Label::new("选中资源详情"));
        stretch_rows(&mut info_box);
        let info_section = push_vis(&mut root, Box::new(info_box), false);

        // 8. Footer actions
        root.push(eui::Label::new("调整为本地草稿，点击应用后写入项目。"));
        let apply = root.push(eui::Button::new("应用参数"));
        let cancel = root.push(eui::Button::new("取消草稿"));
        let retry = root.push(eui::Button::new("重读作者参数"));
        let verify = root.push(eui::Button::new("核实写入结果"));
        stretch_rows(&mut root);

        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(root));
        scroll.set_allow_horizontal_scroll(false);

        (
            Box::new(scroll),
            Self {
                status,
                section_title,
                global_section,
                emitter_section,
                ballistic_section,
                path_motion_section,
                flipbook_section,
                path_section,
                anchor_section,
                surface_section,
                volume_section,
                info_section,
                info_label,
                play_mode,
                emit_duplicate,
                emit_delete,
                emit_anchor,
                emit_motion,
                emit_path,
                emit_burst,
                burst_add,
                burst_remove,
                size_curve_preview,
                emit_size_key,
                size_key_add,
                size_key_remove,
                color_ramp_preview,
                emit_color_key,
                color_key_add,
                color_key_remove,
                emit_texture,
                emit_blend,
                emit_flipbook,
                path_segment,
                path_seg_add,
                path_seg_remove,
                path_delete,
                anchor_delete,
                surf_blend,
                vol_quality,
                vol_phase,
                numbers,
                apply,
                cancel,
                retry,
                verify,
                selected: ParticleSelection::Global,
                burst_index: 0,
                size_key_index: 0,
                color_key_index: 0,
                path_seg_index: 0,
                vol_color_index: 0,
                baseline: None,
                draft: None,
                writable: false,
                pending: false,
                submitted: false,
                unknown: false,
                dirty: false,
                message: None,
                source_error: None,
                preview_generation: 0,
                preview_authorized: false,
                editing: None,
                option_generation: 0,
            },
        )
    }

    pub fn is_writable(&self) -> bool {
        self.writable && !self.pending && !self.submitted && !self.unknown
    }

    pub fn selected(&self) -> &ParticleSelection {
        &self.selected
    }

    pub fn set_selected(&mut self, ui: &mut DeclarativeUi, selection: ParticleSelection) {
        let clamped = self
            .draft
            .as_ref()
            .map_or(selection.clone(), |d| selection.clamp(d));
        if self.selected != clamped {
            self.selected = clamped;
            self.burst_index = 0;
            self.size_key_index = 0;
            self.color_key_index = 0;
            self.path_seg_index = 0;
            self.vol_color_index = 0;
            self.retire_inputs(ui);
            self.refresh(ui);
        }
    }

    pub fn add_emitter(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        if draft.emitters.len() >= 8 {
            self.message = Some("发射器数量已达上限（8 个）".into());
            self.refresh(ui);
            return false;
        }
        let Some(anchor) = draft.anchors.first().map(|a| a.id.clone()) else {
            self.message = Some("当前粒子资产缺少锚点，无法新建发射器".into());
            self.refresh(ui);
            return false;
        };
        let Some(texture) = draft
            .resources
            .iter()
            .find(|r| r.kind == ResourceKind::Texture)
            .map(|r| r.id.clone())
        else {
            self.message = Some("当前粒子资产缺少贴图资源，无法新建发射器".into());
            self.refresh(ui);
            return false;
        };
        let id = next_unique_id("emitter", draft.emitters.iter().map(|e| &e.id));
        let dur = draft.duration_ticks;
        let (life_min, life_max, win_end) = if draft.play_mode == PlayMode::Once {
            let lmax = 60.min((dur / 2).max(1));
            let lmin = (lmax / 2).max(1);
            let wend = dur.saturating_sub(lmax).max(1);
            (lmin, lmax, wend)
        } else {
            let lmax = 60.min(dur).max(1);
            let lmin = (lmax / 2).max(1);
            (lmin, lmax, dur)
        };
        draft.emitters.push(Emitter {
            id,
            anchor,
            transform: EffectTransform::default(),
            space: ParticleSpace::AnchorLocal,
            window: [0, win_end],
            rate_per_second: 40,
            bursts: Vec::new(),
            lifetime_ticks: [life_min, life_max],
            motion: Motion::Ballistic {
                speed: [1.0, 2.5],
                cone_degrees: 30.,
                acceleration: [0., -2.0, 0.],
            },
            output: EffectOutput {
                texture,
                blend: BlendMode::Additive,
                intensity: 1.0,
                uv: None,
                flipbook: None,
            },
            size_over_life: vec![
                CurveKey { u: 0., value: 0.2 },
                CurveKey { u: 1., value: 0.05 },
            ],
            color_over_life: vec![
                CurveKey {
                    u: 0.,
                    value: [1., 0.9, 0.6, 1.],
                },
                CurveKey {
                    u: 1.,
                    value: [0.8, 0.3, 0.1, 0.],
                },
            ],
        });
        let idx = draft.emitters.len() - 1;
        self.selected = ParticleSelection::Emitter(idx);
        self.burst_index = 0;
        self.size_key_index = 0;
        self.color_key_index = 0;
        self.retire_inputs(ui);
        self.mark_dirty();
        self.refresh(ui);
        true
    }

    pub fn add_path(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        let total_points: usize = draft.paths.iter().map(|p| p.segments.len() * 4).sum();
        if draft.paths.len() >= 8 || total_points + 4 > 256 {
            self.message = Some("路径数量或总控制点已达上限（最多 8 条 / 256 点）".into());
            self.refresh(ui);
            return false;
        }
        let id = next_unique_id("path", draft.paths.iter().map(|p| &p.id));
        draft.paths.push(EffectPath {
            id,
            segments: vec![[
                [0., 0., 0.],
                [0.4, 0.8, 0.],
                [0.8, 1.0, 0.],
                [1.4, 0.4, 0.],
            ]],
        });
        let idx = draft.paths.len() - 1;
        self.selected = ParticleSelection::Path(idx);
        self.path_seg_index = 0;
        self.retire_inputs(ui);
        self.mark_dirty();
        self.refresh(ui);
        true
    }

    pub fn add_anchor(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        if draft.anchors.len() >= 8 {
            self.message = Some("锚点数量已达上限（8 个）".into());
            self.refresh(ui);
            return false;
        }
        let id = next_unique_id("anchor", draft.anchors.iter().map(|a| &a.id));
        draft.anchors.push(EffectAnchor {
            id,
            preview_transform: EffectTransform::default(),
        });
        let idx = draft.anchors.len() - 1;
        self.selected = ParticleSelection::Anchor(idx);
        self.retire_inputs(ui);
        self.mark_dirty();
        self.refresh(ui);
        true
    }

    pub fn draft(&self) -> Option<&EffectAsset> {
        self.draft.as_ref()
    }

    pub fn retire(&mut self, ui: &mut DeclarativeUi) {
        self.preview_authorized = false;
        self.baseline = None;
        self.draft = None;
        self.dirty = false;
        self.submitted = false;
        self.writable = false;
        self.message = None;
        self.retire_inputs(ui);
        self.refresh(ui);
    }

    pub fn report_error(&mut self, ui: &mut DeclarativeUi, message: String) {
        self.message = Some(message);
        self.refresh(ui);
    }

    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted || self.pending || self.unknown || !self.has_unconfirmed_draft() {
            return false;
        }
        self.cancel_draft(ui);
        self.refresh(ui);
        true
    }

    fn cancel_draft(&mut self, ui: &mut DeclarativeUi) {
        self.retire_inputs(ui);
        self.draft = self.baseline.as_ref().map(|b| b.definition.clone());
        if let Some(d) = &self.draft {
            self.selected = self.selected.clamp(d);
        }
        self.burst_index = 0;
        self.size_key_index = 0;
        self.color_key_index = 0;
        self.path_seg_index = 0;
        self.dirty = false;
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        self.editing = None;
        for (_, id) in &self.numbers {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit()
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(*id, true);
        }
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: Option<EffectAuthorFrame<'_>>) {
        let Some(frame) = frame else {
            self.preview_authorized = false;
            self.writable = false;
            self.refresh(ui);
            return;
        };
        if !frame.writable && !frame.pending && !frame.unknown && self.dirty {
            self.cancel_draft(ui);
        }
        self.unknown = frame.unknown;
        self.writable = frame.writable;
        self.pending = frame.pending;
        self.source_error = frame.error.map(str::to_owned);
        self.preview_authorized = frame.author.is_some() && frame.error.is_none();
        if let Some(author) = frame.author {
            let version = EffectAuthorVersion {
                project: frame.project,
                asset: frame.asset,
                project_revision: frame.project_revision,
                author_revision: author.document.revision,
            };
            if self
                .baseline
                .as_ref()
                .is_none_or(|b| b.version != version || b.lease != frame.lease)
            {
                self.retire_inputs(ui);
                match AssetDocument::decode(&author.document.bytes).map(|d| d.data) {
                    Ok(AssetData::Effect(definition)) if definition.fire.is_none() => {
                        let initial_sel = if !definition.emitters.is_empty() {
                            ParticleSelection::Emitter(0)
                        } else if !definition.volumes.is_empty() {
                            ParticleSelection::Volume(0)
                        } else {
                            ParticleSelection::Global
                        };
                        self.selected = if self.baseline.is_some() {
                            self.selected.clamp(&definition)
                        } else {
                            initial_sel
                        };
                        self.draft = Some(definition.clone());
                        self.baseline = Some(Baseline {
                            version,
                            lease: frame.lease,
                            hash: db::BlobId::for_bytes(&author.document.bytes),
                            definition,
                        });
                        self.preview_generation = self.preview_generation.wrapping_add(1);
                        self.option_generation = self.option_generation.wrapping_add(1);
                        self.burst_index = 0;
                        self.size_key_index = 0;
                        self.color_key_index = 0;
                        self.path_seg_index = 0;
                        self.vol_color_index = 0;
                        self.dirty = false;
                        self.submitted = false;
                        self.unknown = frame.unknown;
                        self.message = None;
                    }
                    Ok(_) => {
                        self.baseline = None;
                        self.draft = None;
                    }
                    Err(error) => {
                        self.baseline = None;
                        self.draft = None;
                        self.source_error = Some(error.to_string());
                    }
                }
            }
        } else {
            self.writable = false;
        }
        self.refresh(ui);
    }

    pub fn complete(
        &mut self,
        ui: &mut DeclarativeUi,
        version: EffectAuthorVersion,
        lease: EffectViewLease,
        result: EffectSubmissionResult,
    ) {
        if self
            .baseline
            .as_ref()
            .is_none_or(|b| b.version != version || b.lease != lease)
        {
            return;
        }
        match result {
            EffectSubmissionResult::Applied => {
                self.submitted = true;
                self.message = Some("已确认；等待新作者状态，保存将发布项目".into());
            }
            EffectSubmissionResult::NoChange => {
                self.submitted = false;
                self.dirty = false;
                self.message = Some("参数没有变化".into());
            }
            EffectSubmissionResult::Rejected(error) => {
                self.submitted = false;
                self.message = Some(error);
            }
            EffectSubmissionResult::Unknown(error) => {
                self.submitted = true;
                self.unknown = true;
                self.message = Some(format!("结果尚未确定，保留原命令，未重试：{error}"));
            }
        }
        self.refresh(ui);
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<EffectAuthorDecision> {
        let num_pos = self.numbers.iter().position(|(_, id)| *id == action.source);
        let is_known = num_pos.is_some()
            || [
                self.play_mode,
                self.emit_duplicate,
                self.emit_delete,
                self.emit_anchor,
                self.emit_motion,
                self.emit_path,
                self.emit_burst,
                self.burst_add,
                self.burst_remove,
                self.size_curve_preview,
                self.emit_size_key,
                self.size_key_add,
                self.size_key_remove,
                self.color_ramp_preview,
                self.emit_color_key,
                self.color_key_add,
                self.color_key_remove,
                self.emit_texture,
                self.emit_blend,
                self.emit_flipbook,
                self.path_segment,
                self.path_seg_add,
                self.path_seg_remove,
                self.path_delete,
                self.anchor_delete,
                self.surf_blend,
                self.vol_quality,
                self.vol_phase,
                self.apply,
                self.cancel,
                self.retry,
                self.verify,
            ]
            .contains(&action.source);
        if !is_known {
            return None;
        }

        if action.kind == UiActionKind::Activated && !self.pending {
            if action.source == self.retry && !self.unknown {
                return Some(EffectAuthorDecision::Retry);
            }
            if action.source == self.verify && self.unknown {
                return Some(EffectAuthorDecision::Verify);
            }
        }
        if action.kind == UiActionKind::EditCancelled && !self.submitted {
            self.cancel_draft(ui);
            self.refresh(ui);
            return Some(EffectAuthorDecision::Updated);
        }
        if !self.is_writable() {
            return Some(EffectAuthorDecision::Updated);
        }

        if let Some(pos) = num_pos {
            return self.handle_number_action(ui, action, pos);
        }

        if action.kind == UiActionKind::Activated {
            if action.source == self.cancel {
                self.cancel_draft(ui);
                self.refresh(ui);
                return Some(EffectAuthorDecision::Updated);
            }
            if action.source == self.apply {
                return self.handle_apply(ui);
            }
            self.handle_button_action(ui, action.source);
        } else if action.kind == UiActionKind::ValueChanged && action.source == self.emit_flipbook {
            if let (UiActionValue::Bool(enabled), ParticleSelection::Emitter(ei), Some(draft)) =
                (&action.value, &self.selected, &mut self.draft)
                && let Some(e) = draft.emitters.get_mut(*ei)
            {
                if *enabled && e.output.flipbook.is_none() {
                    e.output.flipbook = Some(Flipbook {
                        columns: 4,
                        rows: 4,
                        first_frame: 0,
                        frame_count: 16,
                        padding_pixels: 0,
                        order: FlipbookOrder::RowMajorTopLeft,
                        sampling: FlipbookSampling::Lifetime,
                    });
                    self.mark_dirty();
                } else if !*enabled && e.output.flipbook.is_some() {
                    e.output.flipbook = None;
                    self.mark_dirty();
                }
            }
        } else if action.kind == UiActionKind::SelectionChanged {
            if action.source == self.size_curve_preview {
                if let (UiActionValue::Selection { index, .. }, ParticleSelection::Emitter(ei), Some(draft)) =
                    (&action.value, &self.selected, &self.draft)
                    && let Some(e) = draft.emitters.get(*ei)
                    && *index < e.size_over_life.len()
                {
                    self.size_key_index = *index;
                    self.retire_inputs(ui);
                }
            } else if action.source == self.color_ramp_preview {
                if let (UiActionValue::Selection { index, .. }, ParticleSelection::Emitter(ei), Some(draft)) =
                    (&action.value, &self.selected, &self.draft)
                    && let Some(e) = draft.emitters.get(*ei)
                    && *index < e.color_over_life.len()
                {
                    self.color_key_index = *index;
                    self.retire_inputs(ui);
                }
            } else {
                self.handle_select_action(ui, action);
            }
        }

        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }

    fn handle_button_action(&mut self, ui: &mut DeclarativeUi, source: WidgetId) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if source == self.emit_duplicate {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(orig) = draft.emitters.get(ei).cloned()
            {
                if draft.emitters.len() >= 8 {
                    self.message = Some("发射器数量已达上限（8 个）".into());
                    return;
                }
                let mut cloned = orig;
                cloned.id = next_unique_id(
                    cloned.id.as_str(),
                    draft.emitters.iter().map(|e| &e.id),
                );
                draft.emitters.push(cloned);
                self.selected = ParticleSelection::Emitter(draft.emitters.len() - 1);
                self.burst_index = 0;
                self.size_key_index = 0;
                self.color_key_index = 0;
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.emit_delete {
            if let ParticleSelection::Emitter(ei) = self.selected
                && ei < draft.emitters.len()
            {
                if draft.emitters.len() == 1
                    && draft.surfaces.is_empty()
                    && draft.volumes.is_empty()
                {
                    self.message = Some("至少需保留一个解析层（发射器/表面/体积）".into());
                    return;
                }
                draft.emitters.remove(ei);
                self.selected = self.selected.clamp(draft);
                self.burst_index = 0;
                self.size_key_index = 0;
                self.color_key_index = 0;
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.burst_add {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
                && e.bursts.len() < 16
            {
                let next_tick = e
                    .bursts
                    .last()
                    .map_or(e.window[0], |b| (b.tick + 1).min(e.window[1].saturating_sub(1)));
                if !e.bursts.iter().any(|b| b.tick == next_tick) && next_tick < e.window[1] {
                    e.bursts.push(Burst {
                        tick: next_tick,
                        count: 24,
                    });
                    e.bursts.sort_by_key(|b| b.tick);
                    self.burst_index = e
                        .bursts
                        .iter()
                        .position(|b| b.tick == next_tick)
                        .unwrap_or(0);
                    self.mark_dirty();
                }
            }
        } else if source == self.burst_remove {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
                && self.burst_index < e.bursts.len()
            {
                e.bursts.remove(self.burst_index);
                self.burst_index = self.burst_index.min(e.bursts.len().saturating_sub(1));
                self.mark_dirty();
            }
        } else if source == self.size_key_add {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
                && e.size_over_life.len() < 16
                && e.size_over_life.len() >= 2
            {
                let left = self.size_key_index.min(e.size_over_life.len() - 2);
                let right = left + 1;
                let u = (e.size_over_life[left].u + e.size_over_life[right].u) * 0.5;
                if u > e.size_over_life[left].u && u < e.size_over_life[right].u {
                    let val = (e.size_over_life[left].value + e.size_over_life[right].value) * 0.5;
                    e.size_over_life.insert(right, CurveKey { u, value: val });
                    self.size_key_index = right;
                    self.retire_inputs(ui);
                    self.mark_dirty();
                }
            }
        } else if source == self.size_key_remove {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
            {
                if self.size_key_index == 0 || self.size_key_index + 1 >= e.size_over_life.len() {
                    self.message = Some("端点关键帧 (u=0 / u=1) 不可删除".into());
                    return;
                }
                e.size_over_life.remove(self.size_key_index);
                self.size_key_index = self.size_key_index.saturating_sub(1);
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.color_key_add {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
                && e.color_over_life.len() < 16
                && e.color_over_life.len() >= 2
            {
                let left = self.color_key_index.min(e.color_over_life.len() - 2);
                let right = left + 1;
                let u = (e.color_over_life[left].u + e.color_over_life[right].u) * 0.5;
                if u > e.color_over_life[left].u && u < e.color_over_life[right].u {
                    let a = e.color_over_life[left].value;
                    let b = e.color_over_life[right].value;
                    let value = [
                        (a[0] + b[0]) * 0.5,
                        (a[1] + b[1]) * 0.5,
                        (a[2] + b[2]) * 0.5,
                        (a[3] + b[3]) * 0.5,
                    ];
                    e.color_over_life.insert(right, CurveKey { u, value });
                    self.color_key_index = right;
                    self.retire_inputs(ui);
                    self.mark_dirty();
                }
            }
        } else if source == self.color_key_remove {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitters.get_mut(ei)
            {
                if self.color_key_index == 0 || self.color_key_index + 1 >= e.color_over_life.len()
                {
                    self.message = Some("端点关键帧 (u=0 / u=1) 不可删除".into());
                    return;
                }
                e.color_over_life.remove(self.color_key_index);
                self.color_key_index = self.color_key_index.saturating_sub(1);
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.path_seg_add {
            let total_points: usize = draft.paths.iter().map(|p| p.segments.len() * 4).sum();
            if let ParticleSelection::Path(pi) = self.selected
                && let Some(p) = draft.paths.get_mut(pi)
            {
                if p.segments.len() >= 16 || total_points + 4 > 256 {
                    self.message = Some("路径段数或总控制点已达上限（单路径 ≤ 16 段 / 全局 ≤ 256 点）".into());
                    return;
                }
                let start = p.segments.last().map_or([0., 0., 0.], |s| s[3]);
                p.segments.push([
                    start,
                    [start[0] + 0.4, start[1] + 0.6, start[2]],
                    [start[0] + 0.8, start[1] + 0.6, start[2]],
                    [start[0] + 1.2, start[1], start[2]],
                ]);
                self.path_seg_index = p.segments.len() - 1;
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.path_seg_remove {
            if let ParticleSelection::Path(pi) = self.selected
                && let Some(p) = draft.paths.get_mut(pi)
            {
                if p.segments.len() <= 1 {
                    self.message = Some("路径至少需保留 1 段贝塞尔曲线".into());
                    return;
                }
                let idx = self.path_seg_index.min(p.segments.len() - 1);
                p.segments.remove(idx);
                if idx > 0 && idx < p.segments.len() {
                    // 保持 C0 连续
                    p.segments[idx][0] = p.segments[idx - 1][3];
                }
                self.path_seg_index = idx.min(p.segments.len() - 1);
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.path_delete {
            if let ParticleSelection::Path(pi) = self.selected
                && let Some(path_id) = draft.paths.get(pi).map(|p| p.id.clone())
            {
                let referenced = draft.emitters.iter().any(|e| {
                    matches!(&e.motion, Motion::Path { path, .. } if path == &path_id)
                });
                if referenced {
                    self.message = Some("该路径仍被发射器引用，请先切换发射器运动类型或绑定其他路径".into());
                    return;
                }
                draft.paths.remove(pi);
                self.selected = self.selected.clamp(draft);
                self.path_seg_index = 0;
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        } else if source == self.anchor_delete {
            if let ParticleSelection::Anchor(ai) = self.selected
                && let Some(anchor_id) = draft.anchors.get(ai).map(|a| a.id.clone())
            {
                if draft.anchors.len() <= 1 {
                    self.message = Some("粒子资产至少需保留 1 个锚点".into());
                    return;
                }
                let referenced = draft.emitters.iter().any(|e| e.anchor == anchor_id)
                    || draft.surfaces.iter().any(|s| s.anchor == anchor_id)
                    || draft.volumes.iter().any(|v| v.anchor == anchor_id);
                if referenced {
                    self.message = Some("该锚点仍被发射器/表面/体积层引用，无法删除".into());
                    return;
                }
                draft.anchors.remove(ai);
                self.selected = self.selected.clamp(draft);
                self.retire_inputs(ui);
                self.mark_dirty();
            }
        }
    }

    fn handle_number_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
        pos: usize,
    ) -> Option<EffectAuthorDecision> {
        let baseline = self.baseline.as_ref()?;
        let key = (action.source, baseline.version, baseline.lease);
        if action.kind == UiActionKind::EditStarted {
            self.editing = Some(key);
            return Some(EffectAuthorDecision::Updated);
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) && let UiActionValue::Number(value) = action.value
        {
            if self.editing != Some(key) {
                return Some(EffectAuthorDecision::Updated);
            }
            if action.kind == UiActionKind::EditConfirmed {
                self.editing = None;
            }
            let spec = &self.numbers[pos].0;
            if !value.is_finite()
                || value < spec.min
                || value > spec.max
                || (spec.integer && value.fract() != 0.)
            {
                self.message = Some("请输入范围内的有限数值".into());
            } else {
                let field = spec.field;
                match self.write_number(field, value) {
                    Ok(true) => self.mark_dirty(),
                    Ok(false) => {}
                    Err(msg) => self.message = Some(msg),
                }
            }
        }
        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }

    fn handle_select_action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) {
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return;
        };
        let Some((generation, value)) = key.split_once(':') else {
            return;
        };
        if generation.parse::<u64>().ok() != Some(self.option_generation) {
            return;
        }
        let Some(draft) = &mut self.draft else {
            return;
        };

        if action.source == self.play_mode {
            draft.play_mode = if value == "once" {
                PlayMode::Once
            } else {
                PlayMode::Periodic
            };
            self.mark_dirty();
        } else if action.source == self.emit_anchor {
            if let (ParticleSelection::Emitter(ei), Ok(ai)) = (&self.selected, value.parse::<usize>())
                && let (Some(anchor_id), Some(e)) = (
                    draft.anchors.get(ai).map(|a| a.id.clone()),
                    draft.emitters.get_mut(*ei),
                )
            {
                e.anchor = anchor_id;
                self.mark_dirty();
            }
        } else if action.source == self.emit_motion {
            if let ParticleSelection::Emitter(ei) = &self.selected {
                let first_path = draft.paths.first().map(|p| p.id.clone());
                if let Some(e) = draft.emitters.get_mut(*ei) {
                    if value == "path" {
                        if let Some(pid) = first_path {
                            e.motion = Motion::Path {
                                path: pid,
                                radius: 0.15,
                            };
                            self.mark_dirty();
                        } else {
                            self.message = Some("当前粒子资产没有路径，请先点击左侧「+路径」".into());
                        }
                    } else if value == "ballistic" {
                        e.motion = Motion::Ballistic {
                            speed: [1.0, 2.5],
                            cone_degrees: 30.,
                            acceleration: [0., -2.0, 0.],
                        };
                        self.mark_dirty();
                    }
                }
            }
        } else if action.source == self.emit_path {
            if let (ParticleSelection::Emitter(ei), Ok(pi)) = (&self.selected, value.parse::<usize>())
                && let Some(pid) = draft.paths.get(pi).map(|p| p.id.clone())
                && let Some(e) = draft.emitters.get_mut(*ei)
                && let Motion::Path { path, .. } = &mut e.motion
            {
                *path = pid;
                self.mark_dirty();
            }
        } else if action.source == self.emit_burst {
            if let Ok(idx) = value.parse::<usize>() {
                self.burst_index = idx;
                self.retire_inputs(ui);
            }
        } else if action.source == self.emit_size_key {
            if let Ok(idx) = value.parse::<usize>() {
                self.size_key_index = idx;
                self.retire_inputs(ui);
            }
        } else if action.source == self.emit_color_key {
            if let Ok(idx) = value.parse::<usize>() {
                self.color_key_index = idx;
                self.retire_inputs(ui);
            }
        } else if action.source == self.path_segment {
            if let Ok(idx) = value.parse::<usize>() {
                self.path_seg_index = idx;
                self.retire_inputs(ui);
            }
        } else if action.source == self.emit_texture {
            let tex_id = draft
                .resources
                .iter()
                .filter(|r| r.kind == ResourceKind::Texture)
                .nth(value.parse::<usize>().unwrap_or(usize::MAX))
                .map(|r| r.id.clone());
            if let (ParticleSelection::Emitter(ei), Some(tid)) = (&self.selected, tex_id)
                && let Some(e) = draft.emitters.get_mut(*ei)
            {
                e.output.texture = tid;
                self.mark_dirty();
            }
        } else if action.source == self.emit_blend {
            if let ParticleSelection::Emitter(ei) = &self.selected
                && let Some(e) = draft.emitters.get_mut(*ei)
            {
                e.output.blend = if value == "additive" {
                    BlendMode::Additive
                } else {
                    BlendMode::Alpha
                };
                self.mark_dirty();
            }
        } else if action.source == self.surf_blend {
            if let ParticleSelection::Surface(si) = &self.selected
                && let Some(s) = draft.surfaces.get_mut(*si)
            {
                s.output.blend = if value == "additive" {
                    BlendMode::Additive
                } else {
                    BlendMode::Alpha
                };
                self.mark_dirty();
            }
        } else if action.source == self.vol_quality {
            if let (ParticleSelection::Volume(vi), Ok(steps)) = (&self.selected, value.parse::<u32>())
                && [32, 48, 72, 96, 128].contains(&steps)
                && let Some(v) = draft.volumes.get_mut(*vi)
            {
                v.ray_steps = steps;
                self.mark_dirty();
            }
        } else if action.source == self.vol_phase {
            if let Ok(idx) = value.parse::<usize>() {
                self.vol_color_index = idx;
                self.retire_inputs(ui);
            }
        }
    }

    fn handle_apply(&mut self, ui: &mut DeclarativeUi) -> Option<EffectAuthorDecision> {
        if self.editing.is_some()
            || self.numbers.iter().any(|(_, id)| {
                ui.runtime()
                    .scene()
                    .with_widget(*id, |w| {
                        w.as_any()
                            .downcast_ref::<eui::InputNumber>()
                            .unwrap()
                            .error()
                            .is_some()
                    })
                    .unwrap_or(true)
            })
        {
            self.message = Some("请先确认或修正当前数值输入".into());
            self.refresh(ui);
            return Some(EffectAuthorDecision::Updated);
        }
        let definition = self.draft.as_ref()?;
        match definition.validate_committed() {
            Err(error) => {
                self.message = Some(error.to_string());
                self.refresh(ui);
                Some(EffectAuthorDecision::Updated)
            }
            Ok(()) => {
                let baseline = self.baseline.as_ref()?;
                if definition == &baseline.definition {
                    self.dirty = false;
                    self.message = Some("参数没有变化".into());
                    self.refresh(ui);
                    Some(EffectAuthorDecision::Updated)
                } else {
                    let request = EffectApplyRequest {
                        version: baseline.version,
                        lease: baseline.lease,
                        original_hash: baseline.hash,
                        definition: definition.clone(),
                    };
                    self.submitted = true;
                    self.message = Some("正在确认粒子参数…".into());
                    self.refresh(ui);
                    Some(EffectAuthorDecision::Apply(Box::new(request)))
                }
            }
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty = self
            .baseline
            .as_ref()
            .zip(self.draft.as_ref())
            .is_some_and(|(b, d)| &b.definition != d);
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.option_generation = self.option_generation.wrapping_add(1);
    }

    pub fn has_unconfirmed_draft(&self) -> bool {
        !self.submitted && (self.dirty || self.editing.is_some())
    }

    pub fn preview_candidate(&self) -> Option<(EffectAuthorVersion, u64, &EffectAsset)> {
        if !self.preview_authorized || self.unknown {
            return None;
        }
        Some((
            self.baseline.as_ref()?.version,
            self.preview_generation,
            self.draft.as_ref()?,
        ))
    }

    fn read_number(&self, field: NumField) -> Option<f64> {
        let d = self.draft.as_ref()?;
        match field {
            NumField::DurationTicks => Some(f64::from(d.duration_ticks)),
            NumField::Seed => Some(f64::from(d.seed)),
            NumField::EmitWinStart
            | NumField::EmitWinEnd
            | NumField::EmitRate
            | NumField::EmitLifeMin
            | NumField::EmitLifeMax
            | NumField::EmitTx
            | NumField::EmitTy
            | NumField::EmitTz
            | NumField::BurstTick
            | NumField::BurstCount
            | NumField::SpeedMin
            | NumField::SpeedMax
            | NumField::ConeDegrees
            | NumField::AccelX
            | NumField::AccelY
            | NumField::AccelZ
            | NumField::PathRadius
            | NumField::SizeKeyU
            | NumField::SizeKeyVal
            | NumField::ColorKeyU
            | NumField::ColorR
            | NumField::ColorG
            | NumField::ColorB
            | NumField::ColorA
            | NumField::OutputIntensity
            | NumField::UvScrollU
            | NumField::UvScrollV
            | NumField::FbCols
            | NumField::FbRows
            | NumField::FbCount => {
                let ParticleSelection::Emitter(ei) = self.selected else {
                    return None;
                };
                let e = d.emitters.get(ei)?;
                match field {
                    NumField::EmitWinStart => Some(f64::from(e.window[0])),
                    NumField::EmitWinEnd => Some(f64::from(e.window[1])),
                    NumField::EmitRate => Some(f64::from(e.rate_per_second)),
                    NumField::EmitLifeMin => Some(f64::from(e.lifetime_ticks[0])),
                    NumField::EmitLifeMax => Some(f64::from(e.lifetime_ticks[1])),
                    NumField::EmitTx => Some(e.transform.translation[0]),
                    NumField::EmitTy => Some(e.transform.translation[1]),
                    NumField::EmitTz => Some(e.transform.translation[2]),
                    NumField::BurstTick => e.bursts.get(self.burst_index).map(|b| f64::from(b.tick)),
                    NumField::BurstCount => {
                        e.bursts.get(self.burst_index).map(|b| f64::from(b.count))
                    }
                    NumField::SpeedMin => match e.motion {
                        Motion::Ballistic { speed, .. } => Some(speed[0]),
                        _ => None,
                    },
                    NumField::SpeedMax => match e.motion {
                        Motion::Ballistic { speed, .. } => Some(speed[1]),
                        _ => None,
                    },
                    NumField::ConeDegrees => match e.motion {
                        Motion::Ballistic { cone_degrees, .. } => Some(cone_degrees),
                        _ => None,
                    },
                    NumField::AccelX => match e.motion {
                        Motion::Ballistic { acceleration, .. } => Some(acceleration[0]),
                        _ => None,
                    },
                    NumField::AccelY => match e.motion {
                        Motion::Ballistic { acceleration, .. } => Some(acceleration[1]),
                        _ => None,
                    },
                    NumField::AccelZ => match e.motion {
                        Motion::Ballistic { acceleration, .. } => Some(acceleration[2]),
                        _ => None,
                    },
                    NumField::PathRadius => match e.motion {
                        Motion::Path { radius, .. } => Some(radius),
                        _ => None,
                    },
                    NumField::SizeKeyU => {
                        if self.size_key_index > 0
                            && self.size_key_index + 1 < e.size_over_life.len()
                        {
                            Some(e.size_over_life[self.size_key_index].u)
                        } else {
                            None
                        }
                    }
                    NumField::SizeKeyVal => e.size_over_life.get(self.size_key_index).map(|k| k.value),
                    NumField::ColorKeyU => {
                        if self.color_key_index > 0
                            && self.color_key_index + 1 < e.color_over_life.len()
                        {
                            Some(e.color_over_life[self.color_key_index].u)
                        } else {
                            None
                        }
                    }
                    NumField::ColorR => e
                        .color_over_life
                        .get(self.color_key_index)
                        .map(|k| k.value[0]),
                    NumField::ColorG => e
                        .color_over_life
                        .get(self.color_key_index)
                        .map(|k| k.value[1]),
                    NumField::ColorB => e
                        .color_over_life
                        .get(self.color_key_index)
                        .map(|k| k.value[2]),
                    NumField::ColorA => e
                        .color_over_life
                        .get(self.color_key_index)
                        .map(|k| k.value[3]),
                    NumField::OutputIntensity => Some(e.output.intensity),
                    NumField::UvScrollU => Some(e.output.uv.unwrap_or_default().scroll_per_second[0]),
                    NumField::UvScrollV => Some(e.output.uv.unwrap_or_default().scroll_per_second[1]),
                    NumField::FbCols => e.output.flipbook.map(|f| f64::from(f.columns)),
                    NumField::FbRows => e.output.flipbook.map(|f| f64::from(f.rows)),
                    NumField::FbCount => e.output.flipbook.map(|f| f64::from(f.frame_count)),
                    _ => unreachable!(),
                }
            }
            NumField::PathP0X
            | NumField::PathP0Y
            | NumField::PathP0Z
            | NumField::PathP1X
            | NumField::PathP1Y
            | NumField::PathP1Z
            | NumField::PathP2X
            | NumField::PathP2Y
            | NumField::PathP2Z
            | NumField::PathP3X
            | NumField::PathP3Y
            | NumField::PathP3Z => {
                let ParticleSelection::Path(pi) = self.selected else {
                    return None;
                };
                let p = d.paths.get(pi)?;
                let seg = p.segments.get(self.path_seg_index)?;
                let (pt, axis) = path_field_coords(field)?;
                Some(seg[pt][axis])
            }
            NumField::AnchorTx
            | NumField::AnchorTy
            | NumField::AnchorTz
            | NumField::AnchorSx
            | NumField::AnchorSy
            | NumField::AnchorSz => {
                let ParticleSelection::Anchor(ai) = self.selected else {
                    return None;
                };
                let a = d.anchors.get(ai)?;
                Some(match field {
                    NumField::AnchorTx => a.preview_transform.translation[0],
                    NumField::AnchorTy => a.preview_transform.translation[1],
                    NumField::AnchorTz => a.preview_transform.translation[2],
                    NumField::AnchorSx => a.preview_transform.scale[0],
                    NumField::AnchorSy => a.preview_transform.scale[1],
                    NumField::AnchorSz => a.preview_transform.scale[2],
                    _ => unreachable!(),
                })
            }
            NumField::SurfWinStart
            | NumField::SurfWinEnd
            | NumField::SurfIntensity
            | NumField::SurfQuadW
            | NumField::SurfQuadH => {
                let ParticleSelection::Surface(si) = self.selected else {
                    return None;
                };
                let s = d.surfaces.get(si)?;
                match field {
                    NumField::SurfWinStart => Some(f64::from(s.window[0])),
                    NumField::SurfWinEnd => Some(f64::from(s.window[1])),
                    NumField::SurfIntensity => Some(s.output.intensity),
                    NumField::SurfQuadW => match s.geometry {
                        SurfaceGeometry::Quad { size } => Some(size[0]),
                        _ => None,
                    },
                    NumField::SurfQuadH => match s.geometry {
                        SurfaceGeometry::Quad { size } => Some(size[1]),
                        _ => None,
                    },
                    _ => unreachable!(),
                }
            }
            NumField::VolExtinction
            | NumField::VolDensity
            | NumField::VolNoiseScale
            | NumField::VolFlowFreq
            | NumField::VolRed
            | NumField::VolGreen
            | NumField::VolBlue
            | NumField::VolSmoke
            | NumField::VolSoot
            | NumField::VolBillow => {
                let ParticleSelection::Volume(vi) = self.selected else {
                    return None;
                };
                let v = d.volumes.get(vi)?;
                Some(match field {
                    NumField::VolExtinction => v.optics.extinction,
                    NumField::VolDensity => v.optics.density,
                    NumField::VolNoiseScale => v.noise.scale,
                    NumField::VolFlowFreq => v.noise.flow_frequency,
                    NumField::VolRed => v.color_over_phase.get(self.vol_color_index)?.value[0],
                    NumField::VolGreen => v.color_over_phase.get(self.vol_color_index)?.value[1],
                    NumField::VolBlue => v.color_over_phase.get(self.vol_color_index)?.value[2],
                    NumField::VolSmoke => v.optics.smoke_density,
                    NumField::VolSoot => v.optics.soot,
                    NumField::VolBillow => v.optics.billow,
                    _ => unreachable!(),
                })
            }
        }
    }

    fn write_number(&mut self, field: NumField, value: f64) -> Result<bool, String> {
        let Some(d) = self.draft.as_mut() else {
            return Ok(false);
        };
        match field {
            NumField::DurationTicks => {
                d.duration_ticks = value as u32;
                Ok(true)
            }
            NumField::Seed => {
                d.seed = value as u32;
                Ok(true)
            }
            NumField::EmitWinStart
            | NumField::EmitWinEnd
            | NumField::EmitRate
            | NumField::EmitLifeMin
            | NumField::EmitLifeMax
            | NumField::EmitTx
            | NumField::EmitTy
            | NumField::EmitTz
            | NumField::BurstTick
            | NumField::BurstCount
            | NumField::SpeedMin
            | NumField::SpeedMax
            | NumField::ConeDegrees
            | NumField::AccelX
            | NumField::AccelY
            | NumField::AccelZ
            | NumField::PathRadius
            | NumField::SizeKeyU
            | NumField::SizeKeyVal
            | NumField::ColorKeyU
            | NumField::ColorR
            | NumField::ColorG
            | NumField::ColorB
            | NumField::ColorA
            | NumField::OutputIntensity
            | NumField::UvScrollU
            | NumField::UvScrollV
            | NumField::FbCols
            | NumField::FbRows
            | NumField::FbCount => {
                let ParticleSelection::Emitter(ei) = self.selected else {
                    return Ok(false);
                };
                let Some(e) = d.emitters.get_mut(ei) else {
                    return Ok(false);
                };
                match field {
                    NumField::EmitWinStart => {
                        e.window[0] = value as u32;
                        Ok(true)
                    }
                    NumField::EmitWinEnd => {
                        e.window[1] = value as u32;
                        Ok(true)
                    }
                    NumField::EmitRate => {
                        e.rate_per_second = value as u32;
                        Ok(true)
                    }
                    NumField::EmitLifeMin => {
                        e.lifetime_ticks[0] = value as u32;
                        Ok(true)
                    }
                    NumField::EmitLifeMax => {
                        e.lifetime_ticks[1] = value as u32;
                        Ok(true)
                    }
                    NumField::EmitTx => {
                        e.transform.translation[0] = value;
                        Ok(true)
                    }
                    NumField::EmitTy => {
                        e.transform.translation[1] = value;
                        Ok(true)
                    }
                    NumField::EmitTz => {
                        e.transform.translation[2] = value;
                        Ok(true)
                    }
                    NumField::BurstTick => {
                        if let Some(b) = e.bursts.get_mut(self.burst_index) {
                            b.tick = value as u32;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::BurstCount => {
                        if let Some(b) = e.bursts.get_mut(self.burst_index) {
                            b.count = value as u32;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::SpeedMin => {
                        if let Motion::Ballistic { speed, .. } = &mut e.motion {
                            speed[0] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::SpeedMax => {
                        if let Motion::Ballistic { speed, .. } = &mut e.motion {
                            speed[1] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::ConeDegrees => {
                        if let Motion::Ballistic { cone_degrees, .. } = &mut e.motion {
                            *cone_degrees = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::AccelX => {
                        if let Motion::Ballistic { acceleration, .. } = &mut e.motion {
                            acceleration[0] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::AccelY => {
                        if let Motion::Ballistic { acceleration, .. } = &mut e.motion {
                            acceleration[1] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::AccelZ => {
                        if let Motion::Ballistic { acceleration, .. } = &mut e.motion {
                            acceleration[2] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::PathRadius => {
                        if let Motion::Path { radius, .. } = &mut e.motion {
                            *radius = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::SizeKeyU => {
                        if self.size_key_index > 0
                            && self.size_key_index + 1 < e.size_over_life.len()
                        {
                            let lo = e.size_over_life[self.size_key_index - 1].u;
                            let hi = e.size_over_life[self.size_key_index + 1].u;
                            if value <= lo || value >= hi {
                                return Err(format!("关键帧位置 u 需严格位于 ({lo:.3}, {hi:.3}) 之间"));
                            }
                            e.size_over_life[self.size_key_index].u = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::SizeKeyVal => {
                        if let Some(k) = e.size_over_life.get_mut(self.size_key_index) {
                            k.value = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::ColorKeyU => {
                        if self.color_key_index > 0
                            && self.color_key_index + 1 < e.color_over_life.len()
                        {
                            let lo = e.color_over_life[self.color_key_index - 1].u;
                            let hi = e.color_over_life[self.color_key_index + 1].u;
                            if value <= lo || value >= hi {
                                return Err(format!("关键帧位置 u 需严格位于 ({lo:.3}, {hi:.3}) 之间"));
                            }
                            e.color_over_life[self.color_key_index].u = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::ColorR | NumField::ColorG | NumField::ColorB | NumField::ColorA => {
                        let ch = match field {
                            NumField::ColorR => 0,
                            NumField::ColorG => 1,
                            NumField::ColorB => 2,
                            _ => 3,
                        };
                        if let Some(k) = e.color_over_life.get_mut(self.color_key_index) {
                            k.value[ch] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::OutputIntensity => {
                        e.output.intensity = value;
                        Ok(true)
                    }
                    NumField::UvScrollU | NumField::UvScrollV => {
                        let uv = e.output.uv.get_or_insert_with(UvTransform::default);
                        uv.scroll_per_second[usize::from(matches!(field, NumField::UvScrollV))] =
                            value;
                        Ok(true)
                    }
                    NumField::FbCols | NumField::FbRows | NumField::FbCount => {
                        if let Some(fb) = &mut e.output.flipbook {
                            match field {
                                NumField::FbCols => fb.columns = value as u32,
                                NumField::FbRows => fb.rows = value as u32,
                                _ => fb.frame_count = value as u32,
                            }
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    _ => unreachable!(),
                }
            }
            NumField::PathP0X
            | NumField::PathP0Y
            | NumField::PathP0Z
            | NumField::PathP1X
            | NumField::PathP1Y
            | NumField::PathP1Z
            | NumField::PathP2X
            | NumField::PathP2Y
            | NumField::PathP2Z
            | NumField::PathP3X
            | NumField::PathP3Y
            | NumField::PathP3Z => {
                let ParticleSelection::Path(pi) = self.selected else {
                    return Ok(false);
                };
                let Some(p) = d.paths.get_mut(pi) else {
                    return Ok(false);
                };
                let si = self.path_seg_index;
                if si >= p.segments.len() {
                    return Ok(false);
                }
                let Some((pt, axis)) = path_field_coords(field) else {
                    return Ok(false);
                };
                p.segments[si][pt][axis] = value;
                // 保持相邻贝塞尔段 C0 连续
                if pt == 0 && si > 0 {
                    p.segments[si - 1][3][axis] = value;
                } else if pt == 3 && si + 1 < p.segments.len() {
                    p.segments[si + 1][0][axis] = value;
                }
                Ok(true)
            }
            NumField::AnchorTx
            | NumField::AnchorTy
            | NumField::AnchorTz
            | NumField::AnchorSx
            | NumField::AnchorSy
            | NumField::AnchorSz => {
                let ParticleSelection::Anchor(ai) = self.selected else {
                    return Ok(false);
                };
                let Some(a) = d.anchors.get_mut(ai) else {
                    return Ok(false);
                };
                match field {
                    NumField::AnchorTx => a.preview_transform.translation[0] = value,
                    NumField::AnchorTy => a.preview_transform.translation[1] = value,
                    NumField::AnchorTz => a.preview_transform.translation[2] = value,
                    NumField::AnchorSx => a.preview_transform.scale[0] = value,
                    NumField::AnchorSy => a.preview_transform.scale[1] = value,
                    NumField::AnchorSz => a.preview_transform.scale[2] = value,
                    _ => unreachable!(),
                }
                Ok(true)
            }
            NumField::SurfWinStart
            | NumField::SurfWinEnd
            | NumField::SurfIntensity
            | NumField::SurfQuadW
            | NumField::SurfQuadH => {
                let ParticleSelection::Surface(si) = self.selected else {
                    return Ok(false);
                };
                let Some(s) = d.surfaces.get_mut(si) else {
                    return Ok(false);
                };
                match field {
                    NumField::SurfWinStart => {
                        s.window[0] = value as u32;
                        Ok(true)
                    }
                    NumField::SurfWinEnd => {
                        s.window[1] = value as u32;
                        Ok(true)
                    }
                    NumField::SurfIntensity => {
                        s.output.intensity = value;
                        Ok(true)
                    }
                    NumField::SurfQuadW => {
                        if let SurfaceGeometry::Quad { size } = &mut s.geometry {
                            size[0] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    NumField::SurfQuadH => {
                        if let SurfaceGeometry::Quad { size } = &mut s.geometry {
                            size[1] = value;
                            Ok(true)
                        } else {
                            Ok(false)
                        }
                    }
                    _ => unreachable!(),
                }
            }
            NumField::VolExtinction
            | NumField::VolDensity
            | NumField::VolNoiseScale
            | NumField::VolFlowFreq
            | NumField::VolRed
            | NumField::VolGreen
            | NumField::VolBlue
            | NumField::VolSmoke
            | NumField::VolSoot
            | NumField::VolBillow => {
                let ParticleSelection::Volume(vi) = self.selected else {
                    return Ok(false);
                };
                let Some(v) = d.volumes.get_mut(vi) else {
                    return Ok(false);
                };
                match field {
                    NumField::VolExtinction => v.optics.extinction = value,
                    NumField::VolDensity => v.optics.density = value,
                    NumField::VolNoiseScale => v.noise.scale = value,
                    NumField::VolFlowFreq => v.noise.flow_frequency = value,
                    NumField::VolRed => {
                        if let Some(k) = v.color_over_phase.get_mut(self.vol_color_index) {
                            k.value[0] = value;
                        } else {
                            return Ok(false);
                        }
                    }
                    NumField::VolGreen => {
                        if let Some(k) = v.color_over_phase.get_mut(self.vol_color_index) {
                            k.value[1] = value;
                        } else {
                            return Ok(false);
                        }
                    }
                    NumField::VolBlue => {
                        if let Some(k) = v.color_over_phase.get_mut(self.vol_color_index) {
                            k.value[2] = value;
                        } else {
                            return Ok(false);
                        }
                    }
                    NumField::VolSmoke => v.optics.smoke_density = value,
                    NumField::VolSoot => v.optics.soot = value,
                    NumField::VolBillow => v.optics.billow = value,
                    _ => unreachable!(),
                }
                Ok(true)
            }
        }
    }

    fn refresh(&self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let enabled = self.is_writable();
        let opt_gen = self.option_generation;

        let is_global = matches!(self.selected, ParticleSelection::Global);
        let is_emitter = matches!(self.selected, ParticleSelection::Emitter(_));
        let is_path = matches!(self.selected, ParticleSelection::Path(_));
        let is_anchor = matches!(self.selected, ParticleSelection::Anchor(_));
        let is_surface = matches!(self.selected, ParticleSelection::Surface(_));
        let is_volume = matches!(self.selected, ParticleSelection::Volume(_));
        let is_info = matches!(self.selected, ParticleSelection::Resource(_));

        for (id, visible) in [
            (self.global_section, is_global),
            (self.emitter_section, is_emitter),
            (self.path_section, is_path),
            (self.anchor_section, is_anchor),
            (self.surface_section, is_surface),
            (self.volume_section, is_volume),
            (self.info_section, is_info),
        ] {
            set_vis(scene, id, visible);
        }

        let title = match (&self.selected, &self.draft) {
            (ParticleSelection::Global, Some(d)) => format!("全局设置 · {}", d.name),
            (ParticleSelection::Emitter(i), Some(d)) => d
                .emitters
                .get(*i)
                .map_or("粒子发射器".into(), |e| format!("发射器 · {}", e.id.as_str())),
            (ParticleSelection::Path(i), Some(d)) => d
                .paths
                .get(*i)
                .map_or("路径".into(), |p| format!("路径 · {}", p.id.as_str())),
            (ParticleSelection::Anchor(i), Some(d)) => d
                .anchors
                .get(*i)
                .map_or("锚点".into(), |a| format!("锚点 · {}", a.id.as_str())),
            (ParticleSelection::Surface(i), Some(d)) => d
                .surfaces
                .get(*i)
                .map_or("表面层".into(), |s| format!("表面 · {}", s.id.as_str())),
            (ParticleSelection::Volume(i), Some(d)) => d
                .volumes
                .get(*i)
                .map_or("体积层".into(), |v| format!("体积 · {}", v.id.as_str())),
            (ParticleSelection::Resource(i), Some(d)) => d
                .resources
                .get(*i)
                .map_or("资源槽".into(), |r| format!("资源 · {}", r.id.as_str())),
            _ => "粒子属性".into(),
        };
        set_label(scene, self.section_title, &title);

        if let Some(d) = &self.draft {
            // Global select
            set_select(
                scene,
                self.play_mode,
                vec![
                    eui::SelectOption::new(format!("{opt_gen}:periodic"), "Periodic（周期无缝循环）"),
                    eui::SelectOption::new(format!("{opt_gen}:once"), "Once（有限播放）"),
                ],
                Some(&format!(
                    "{opt_gen}:{}",
                    if d.play_mode == PlayMode::Once {
                        "once"
                    } else {
                        "periodic"
                    }
                )),
                enabled,
            );

            // Emitter selects & sub-sections
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = d.emitters.get(ei)
            {
                let can_delete_emitter =
                    !(d.emitters.len() == 1 && d.surfaces.is_empty() && d.volumes.is_empty());
                set_btn_enabled(scene, self.emit_duplicate, enabled && d.emitters.len() < 8);
                set_btn_enabled(scene, self.emit_delete, enabled && can_delete_emitter);

                let anchor_opts: Vec<_> = d
                    .anchors
                    .iter()
                    .enumerate()
                    .map(|(i, a)| eui::SelectOption::new(format!("{opt_gen}:{i}"), a.id.as_str()))
                    .collect();
                let anchor_val = d
                    .anchors
                    .iter()
                    .position(|a| a.id == e.anchor)
                    .map(|i| format!("{opt_gen}:{i}"));
                set_select(scene, self.emit_anchor, anchor_opts, anchor_val.as_deref(), enabled);

                let is_ballistic = matches!(e.motion, Motion::Ballistic { .. });
                set_vis(scene, self.ballistic_section, is_ballistic);
                set_vis(scene, self.path_motion_section, !is_ballistic);
                set_select(
                    scene,
                    self.emit_motion,
                    vec![
                        eui::SelectOption::new(format!("{opt_gen}:ballistic"), "Ballistic（弹道/锥形）"),
                        eui::SelectOption::new(format!("{opt_gen}:path"), "Path（沿贝塞尔路径）"),
                    ],
                    Some(&format!(
                        "{opt_gen}:{}",
                        if is_ballistic { "ballistic" } else { "path" }
                    )),
                    enabled,
                );

                let path_opts: Vec<_> = d
                    .paths
                    .iter()
                    .enumerate()
                    .map(|(i, p)| eui::SelectOption::new(format!("{opt_gen}:{i}"), p.id.as_str()))
                    .collect();
                let path_val = match &e.motion {
                    Motion::Path { path, .. } => d
                        .paths
                        .iter()
                        .position(|p| p.id == *path)
                        .map(|i| format!("{opt_gen}:{i}")),
                    _ => None,
                };
                set_select(
                    scene,
                    self.emit_path,
                    path_opts,
                    path_val.as_deref(),
                    enabled && !d.paths.is_empty(),
                );

                let burst_opts: Vec<_> = e
                    .bursts
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            format!("#{} · tick {} ({} 个)", i + 1, b.tick, b.count),
                        )
                    })
                    .collect();
                let burst_val = (!e.bursts.is_empty()).then(|| format!("{opt_gen}:{}", self.burst_index));
                set_select(
                    scene,
                    self.emit_burst,
                    burst_opts,
                    burst_val.as_deref(),
                    enabled && !e.bursts.is_empty(),
                );
                set_btn_enabled(scene, self.burst_add, enabled && e.bursts.len() < 16);
                set_btn_enabled(scene, self.burst_remove, enabled && !e.bursts.is_empty());

                scene.with_widget_mut_preserving_structure(self.size_curve_preview, |w| {
                    w.as_any_mut()
                        .downcast_mut::<SizeCurveWidget>()
                        .unwrap()
                        .set_curve(&e.size_over_life, self.size_key_index);
                });
                let size_opts: Vec<_> = e
                    .size_over_life
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            format!("#{} · u={:.0}% ({:.2})", i + 1, k.u * 100., k.value),
                        )
                    })
                    .collect();
                set_select(
                    scene,
                    self.emit_size_key,
                    size_opts,
                    Some(&format!("{opt_gen}:{}", self.size_key_index)),
                    enabled,
                );
                set_btn_enabled(scene, self.size_key_add, enabled && e.size_over_life.len() < 16);
                set_btn_enabled(
                    scene,
                    self.size_key_remove,
                    enabled
                        && self.size_key_index > 0
                        && self.size_key_index + 1 < e.size_over_life.len(),
                );

                scene.with_widget_mut_preserving_structure(self.color_ramp_preview, |w| {
                    w.as_any_mut()
                        .downcast_mut::<ColorRampWidget>()
                        .unwrap()
                        .set_ramp(&e.color_over_life, self.color_key_index);
                });
                let color_opts: Vec<_> = e
                    .color_over_life
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            format!("#{} · u={:.0}%", i + 1, k.u * 100.),
                        )
                    })
                    .collect();
                set_select(
                    scene,
                    self.emit_color_key,
                    color_opts,
                    Some(&format!("{opt_gen}:{}", self.color_key_index)),
                    enabled,
                );
                set_btn_enabled(
                    scene,
                    self.color_key_add,
                    enabled && e.color_over_life.len() < 16,
                );
                set_btn_enabled(
                    scene,
                    self.color_key_remove,
                    enabled
                        && self.color_key_index > 0
                        && self.color_key_index + 1 < e.color_over_life.len(),
                );

                let tex_list: Vec<_> = d
                    .resources
                    .iter()
                    .filter(|r| r.kind == ResourceKind::Texture)
                    .collect();
                let tex_opts: Vec<_> = tex_list
                    .iter()
                    .enumerate()
                    .map(|(i, r)| eui::SelectOption::new(format!("{opt_gen}:{i}"), r.id.as_str()))
                    .collect();
                let tex_val = tex_list
                    .iter()
                    .position(|r| r.id == e.output.texture)
                    .map(|i| format!("{opt_gen}:{i}"));
                set_select(scene, self.emit_texture, tex_opts, tex_val.as_deref(), enabled);

                set_select(
                    scene,
                    self.emit_blend,
                    vec![
                        eui::SelectOption::new(format!("{opt_gen}:alpha"), "Alpha（透明混合）"),
                        eui::SelectOption::new(format!("{opt_gen}:additive"), "Additive（叠加发光）"),
                    ],
                    Some(&format!(
                        "{opt_gen}:{}",
                        if e.output.blend == BlendMode::Additive {
                            "additive"
                        } else {
                            "alpha"
                        }
                    )),
                    enabled,
                );

                let fb_on = e.output.flipbook.is_some();
                scene.with_widget_mut_preserving_structure(self.emit_flipbook, |w| {
                    let cb = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                    cb.set_checked(fb_on);
                    cb.set_enabled(enabled);
                });
                set_vis(scene, self.flipbook_section, fb_on);
            }

            // Path section
            if let ParticleSelection::Path(pi) = self.selected
                && let Some(p) = d.paths.get(pi)
            {
                let total_points: usize = d.paths.iter().map(|path| path.segments.len() * 4).sum();
                let seg_opts: Vec<_> = (0..p.segments.len())
                    .map(|i| eui::SelectOption::new(format!("{opt_gen}:{i}"), format!("第 {} 段", i + 1)))
                    .collect();
                let seg_val = Some(format!("{opt_gen}:{}", self.path_seg_index.min(p.segments.len().saturating_sub(1))));
                set_select(scene, self.path_segment, seg_opts, seg_val.as_deref(), enabled);
                set_btn_enabled(
                    scene,
                    self.path_seg_add,
                    enabled && p.segments.len() < 16 && total_points + 4 <= 256,
                );
                set_btn_enabled(scene, self.path_seg_remove, enabled && p.segments.len() > 1);
                set_btn_enabled(scene, self.path_delete, enabled);
            }

            // Anchor delete button
            if let ParticleSelection::Anchor(_) = self.selected {
                set_btn_enabled(scene, self.anchor_delete, enabled && d.anchors.len() > 1);
            }

            // Surface select
            if let ParticleSelection::Surface(si) = self.selected
                && let Some(s) = d.surfaces.get(si)
            {
                set_select(
                    scene,
                    self.surf_blend,
                    vec![
                        eui::SelectOption::new(format!("{opt_gen}:alpha"), "Alpha"),
                        eui::SelectOption::new(format!("{opt_gen}:additive"), "Additive"),
                    ],
                    Some(&format!(
                        "{opt_gen}:{}",
                        if s.output.blend == BlendMode::Additive {
                            "additive"
                        } else {
                            "alpha"
                        }
                    )),
                    enabled,
                );
            }

            // Volume selects
            if let ParticleSelection::Volume(vi) = self.selected
                && let Some(v) = d.volumes.get(vi)
            {
                let q_opts = [32, 48, 72, 96, 128]
                    .map(|s| eui::SelectOption::new(format!("{opt_gen}:{s}"), format!("{s} 步")))
                    .to_vec();
                set_select(
                    scene,
                    self.vol_quality,
                    q_opts,
                    Some(&format!("{opt_gen}:{}", v.ray_steps)),
                    enabled,
                );
                let p_opts: Vec<_> = v
                    .color_over_phase
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        eui::SelectOption::new(format!("{opt_gen}:{i}"), format!("{:.1}%", k.u * 100.))
                    })
                    .collect();
                set_select(
                    scene,
                    self.vol_phase,
                    p_opts,
                    Some(&format!("{opt_gen}:{}", self.vol_color_index)),
                    enabled,
                );
            }

            // Resource summary
            if let ParticleSelection::Resource(ri) = self.selected
                && let Some(r) = d.resources.get(ri)
            {
                set_label(
                    scene,
                    self.info_label,
                    &format!("资源槽：{}\n类型：{:?}\n保持原授权资源闭包引用", r.id.as_str(), r.kind),
                );
            }
        }

        // Refresh all numeric fields
        for (spec, id) in &self.numbers {
            let val = self.read_number(spec.field);
            scene.with_widget_mut_preserving_structure(*id, |w| {
                let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                if !input.has_unconfirmed_edit() {
                    input.set_value(val.unwrap_or(0.));
                }
                input.set_enabled(enabled && val.is_some());
            });
        }

        let validation_err = self
            .draft
            .as_ref()
            .and_then(|d| d.validate().err())
            .map(|e| e.to_string());
        set_btn_enabled(
            scene,
            self.apply,
            enabled && self.dirty && validation_err.is_none(),
        );
        set_btn_enabled(scene, self.cancel, enabled && self.dirty);
        set_btn_enabled(scene, self.retry, !self.pending && !self.unknown);
        set_btn_enabled(scene, self.verify, !self.pending && self.unknown);

        let message = self
            .message
            .as_deref()
            .or(validation_err.as_deref())
            .or(self.source_error.as_deref())
            .unwrap_or(if self.baseline.is_none() {
                "正在读取粒子作者状态…"
            } else if self.dirty {
                "本地草稿预览中（尚未应用）"
            } else {
                "当前粒子作者参数 · 已同步"
            });
        set_label(scene, self.status, message);
    }

    #[cfg(test)]
    pub(crate) fn number_widget(&self, field: NumField) -> WidgetId {
        self.numbers
            .iter()
            .find(|(s, _)| s.field == field)
            .expect("registered field")
            .1
    }

    #[cfg(test)]
    pub(crate) fn apply_button(&self) -> WidgetId {
        self.apply
    }

    #[cfg(test)]
    pub(crate) fn cancel_button(&self) -> WidgetId {
        self.cancel
    }

    #[cfg(test)]
    pub(crate) fn burst_add_button(&self) -> WidgetId {
        self.burst_add
    }

    #[cfg(test)]
    pub(crate) fn emit_duplicate_button(&self) -> WidgetId {
        self.emit_duplicate
    }

    #[cfg(test)]
    pub(crate) fn emit_delete_button(&self) -> WidgetId {
        self.emit_delete
    }

    #[cfg(test)]
    pub(crate) fn size_key_add_button(&self) -> WidgetId {
        self.size_key_add
    }

    #[cfg(test)]
    pub(crate) fn size_key_remove_button(&self) -> WidgetId {
        self.size_key_remove
    }

    #[cfg(test)]
    pub(crate) fn color_key_add_button(&self) -> WidgetId {
        self.color_key_add
    }

    #[cfg(test)]
    pub(crate) fn path_seg_add_button(&self) -> WidgetId {
        self.path_seg_add
    }

    #[cfg(test)]
    pub(crate) fn path_delete_button(&self) -> WidgetId {
        self.path_delete
    }

    #[cfg(test)]
    pub(crate) fn anchor_delete_button(&self) -> WidgetId {
        self.anchor_delete
    }

    #[cfg(test)]
    pub(crate) fn emit_motion_select(&self) -> WidgetId {
        self.emit_motion
    }

    #[cfg(test)]
    pub(crate) fn option_generation(&self) -> u64 {
        self.option_generation
    }

    #[cfg(test)]
    pub(crate) fn size_curve_preview_widget(&self) -> WidgetId {
        self.size_curve_preview
    }

    #[cfg(test)]
    pub(crate) fn color_ramp_preview_widget(&self) -> WidgetId {
        self.color_ramp_preview
    }
}

fn path_field_coords(field: NumField) -> Option<(usize, usize)> {
    Some(match field {
        NumField::PathP0X => (0, 0),
        NumField::PathP0Y => (0, 1),
        NumField::PathP0Z => (0, 2),
        NumField::PathP1X => (1, 0),
        NumField::PathP1Y => (1, 1),
        NumField::PathP1Z => (1, 2),
        NumField::PathP2X => (2, 0),
        NumField::PathP2Y => (2, 1),
        NumField::PathP2Z => (2, 2),
        NumField::PathP3X => (3, 0),
        NumField::PathP3Y => (3, 1),
        NumField::PathP3Z => (3, 2),
        _ => return None,
    })
}

fn next_unique_id<'a>(prefix: &str, existing: impl Iterator<Item = &'a LocalId>) -> LocalId {
    let used: BTreeSet<&str> = existing.map(LocalId::as_str).collect();
    let base: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect();
    let base = if base.is_empty() { "item" } else { base.as_str() };
    for n in 1..=999 {
        let candidate = format!("{base}_{n}");
        if !used.contains(candidate.as_str())
            && let Ok(id) = LocalId::new(candidate)
        {
            return id;
        }
    }
    LocalId::new("item_fallback".to_owned()).expect("valid fallback LocalId")
}

fn push_vis(parent: &mut eui::VBox, child: WidgetRef, visible: bool) -> WidgetId {
    let mut vis = eui::Visibility::new(if visible {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    });
    vis.set_child(child);
    parent.push(vis)
}

fn set_vis(scene: &mut eui::UiScene, id: WidgetId, visible: bool) {
    let target = if visible {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    };
    if scene.with_widget(id, |w| w.visibility()) != Some(target) {
        scene.with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(target);
        });
    }
}

fn set_label(scene: &mut eui::UiScene, id: WidgetId, text: &str) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Label>()
            .unwrap()
            .set_text(text);
    });
}

fn set_btn_enabled(scene: &mut eui::UiScene, id: WidgetId, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Button>()
            .unwrap()
            .set_enabled(enabled);
    });
}

fn set_select(
    scene: &mut eui::UiScene,
    id: WidgetId,
    options: Vec<eui::SelectOption>,
    value: Option<&str>,
    enabled: bool,
) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
        if s.options() != options {
            s.set_option_items(options);
        }
        s.set_value(value);
        s.set_enabled(enabled);
    });
}

fn stretch_rows(panel: &mut eui::VBox) {
    let ids: Vec<_> = panel.children().iter().map(|child| child.id()).collect();
    let children: Vec<_> = ids
        .into_iter()
        .map(|id| panel.remove_child(id).expect("existing form row"))
        .collect();
    for child in children {
        let row: WidgetRef = if child.layout_support() == eui::LayoutSupport::LegacyIntrinsic {
            let mut intrinsic_row = eui::VBox::new();
            intrinsic_row.set_padding(math::Vec2::ZERO);
            intrinsic_row.set_spacing(0.);
            intrinsic_row.add_child(child);
            Box::new(intrinsic_row)
        } else {
            child
        };
        panel
            .add_child_with_slot(
                row,
                eui::LinearSlot {
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("form row wrapper supports exact layout");
    }
}
