//! 特效属性表单。系统、烟火对象与粒子共用临时草稿和一次应用的命令边界。
mod deletion;
mod fire_fields;
mod fire_motion;
mod fluid_fields;
mod force_bindings;
mod model_animation;
mod rename;
mod system_panel;
#[cfg(test)]
mod tests;
mod transform_fields;

use super::ParticleTransformTarget;
use super::curve_panel::ParticleCurveAction;
use super::hierarchy::ParticleSelection;
use crate::effect_author_inspector::{
    EffectApplyRequest, EffectAuthorDecision, EffectAuthorFrame, EffectAuthorVersion,
    EffectSubmissionResult, EffectViewLease,
};
use cell_3d::{
    asset::{AssetData, AssetDocument},
    effects::{
        BlendMode, DEFAULT_SOUND_ID, EffectAsset, EffectSound, Flipbook, FlipbookOrder,
        FlipbookSampling, Motion, ParticleDraftHistory, PlayMode, ResourceKind, SurfaceGeometry,
        UvTransform, ops,
    },
};
use eui::{
    Align, DeclarativeUi, LayoutSupport, LinearSlot, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, Widget, WidgetId, WidgetRef,
};
use fire_fields::{FireField, RampField};
use fire_motion::FirePathField;
use fluid_fields::FluidField;
use math::{Color32, CornerRadii, Vec2};
use system_panel::SystemPanel;
use transform_fields::TransformField;

// Resolve by local identity, never by list order or clip (two slots may share a clip).
fn sound_parameters_mut<'a>(
    draft: &'a mut EffectAsset,
    selected: &ParticleSelection,
) -> Option<(&'a mut f32, &'a mut bool)> {
    let ParticleSelection::AudioTrack(id) = selected else {
        return None;
    };
    if id.as_str() == DEFAULT_SOUND_ID {
        draft.preview_audio?;
        Some((&mut draft.audio_volume, &mut draft.audio_looping))
    } else {
        let sound = draft.sounds.iter_mut().find(|sound| &sound.id == id)?;
        Some((&mut sound.volume, &mut sound.looping))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumField {
    Fire(FireField, usize),
    FirePath(FirePathField),
    FireRamp(RampField),
    Fluid(FluidField),
    Transform(TransformField, usize),
    // Global
    AudioVolume,
    DurationTicks,
    Seed,
    Wind(usize),
    // Emitter
    EmitWinStart,
    EmitWinEnd,
    EmitRate,
    Restitution,
    Friction,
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
    min: f64,
    max: f64,
    step: f64,
    integer: bool,
}

const fn fspec(field: NumField, min: f64, max: f64, step: f64, integer: bool) -> FieldSpec {
    FieldSpec {
        field,
        min,
        max,
        step,
        integer,
    }
}

// Only the open document owns this state while the shared panel is detached.
// Widget edit sessions and submission authority never travel with a draft.
pub struct ParticleTabState {
    baseline: Baseline,
    draft: EffectAsset,
    history: ParticleDraftHistory,
    selected: ParticleSelection,
    indices: [usize; 5],
}

struct Baseline {
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    hash: db::BlobId,
    definition: EffectAsset,
}

/// 特效编辑器的右侧上下文属性表单，按 `ParticleSelection` 切换面板。
pub struct ParticleInspector {
    status: WidgetId,
    section_title: WidgetId,
    // Context visibility wrappers
    systems: SystemPanel,
    global_section: WidgetId,
    audio_section: WidgetId,
    audio_details: WidgetId,
    audio_looping: WidgetId,
    audio_play: WidgetId,
    audio_stop: WidgetId,
    collider_folder: WidgetId,
    collider_create: [WidgetId; 3],
    force_folder: WidgetId,
    force_create: [WidgetId; 4],
    emitter_section: WidgetId,
    ballistic_section: WidgetId,
    path_motion_section: WidgetId,
    flipbook_section: WidgetId,
    path_section: WidgetId,
    path_mode: WidgetId,
    path_hint: WidgetId,
    legacy_path_controls: WidgetId,
    path_edit: bool,
    anchor_section: WidgetId,
    surface_section: WidgetId,
    volume_section: WidgetId,
    transform_section: WidgetId,
    model_animation: model_animation::ModelAnimationPanel,
    info_section: WidgetId,
    info_label: WidgetId,
    texture_view: WidgetId,
    texture_row: WidgetId,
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
    emit_texture: WidgetId,
    emit_blend: WidgetId,
    emit_flipbook: WidgetId,
    path_segment: WidgetId,
    path_seg_add: WidgetId,
    path_seg_remove: WidgetId,
    path_delete: WidgetId,
    path_render: WidgetId,
    anchor_delete: WidgetId,
    surf_blend: WidgetId,
    vol_quality: WidgetId,
    vol_phase: WidgetId,
    // Numeric inputs
    numbers: Vec<(FieldSpec, WidgetId)>,
    // Recovery actions (only visible on source error / unknown write state)
    recovery_section: WidgetId,
    retry: WidgetId,
    verify: WidgetId,
    // State
    selected: ParticleSelection,
    burst_index: usize,
    size_key_index: usize,
    color_key_index: usize,
    path_seg_index: usize,
    path_point_index: usize,
    vol_color_index: usize,
    baseline: Option<Baseline>,
    draft: Option<EffectAsset>,
    pre_edit_draft: Option<EffectAsset>,
    history: Option<ParticleDraftHistory>,
    writable: bool,
    pending: bool,
    submitted: bool,
    submitted_pose: Option<Box<EffectAsset>>,
    unknown: bool,
    dirty: bool,
    message: Option<String>,
    blueprint_override_note: Option<String>,
    blueprint_jump_row: WidgetId,
    blueprint_jump: WidgetId,
    source_error: Option<String>,
    preview_generation: u64,
    preview_authorized: bool,
    editing: Option<(WidgetId, EffectAuthorVersion, EffectViewLease)>,
    option_generation: u64,
}

impl ParticleInspector {
    pub fn new() -> (WidgetRef, Self) {
        let mut root = inspector_vbox();

        // Header bar (matches UI Inspector `.inspector-title` + `.inspector-note`)
        let mut header_row = eui::HBox::new();
        header_row.set_padding(Vec2::new(12., 10.));
        header_row.set_spacing(6.);
        let section_title = header_row.push(inspector_title_label("特效属性"));
        push_stretch(&mut root, Box::new(header_row));

        let mut status_row = eui::HBox::new();
        status_row.set_padding(Vec2::new(12., 2.));
        status_row.set_spacing(0.);
        let status = status_row.push(inspector_note_label("正在读取特效作者状态…"));
        push_stretch(&mut root, Box::new(status_row));

        let mut jump_row = eui::HBox::new();
        jump_row.set_padding(Vec2::new(12., 2.));
        jump_row.set_spacing(4.);
        let mut jump_btn = eui::Button::new("⚡ 蓝图控制中 · 定位节点");
        jump_btn.set_kind(eui::ButtonKind::Secondary);
        let blueprint_jump = jump_row.push(jump_btn);
        let blueprint_jump_row = push_vis(&mut root, Box::new(jump_row), false);

        let mut numbers = Vec::new();

        let mut audio = inspector_vbox();
        let details = inspector_note_label("正在读取声音…");
        let audio_details = details.id();
        push_inspector_row(&mut audio, "声音", Box::new(details));
        add_num_row(
            &mut audio,
            &mut numbers,
            "音量",
            fspec(NumField::AudioVolume, 0., 100., 1., false),
            Some("%"),
        );
        let audio_looping = add_select_row(&mut audio, "循环播放");
        let [audio_play, audio_stop] = add_action_row(&mut audio, ["试听", "停止试听"]);
        add_note_row(&mut audio, "特效播放时由蓝图触发声音。");
        let audio_section = push_vis(&mut root, Box::new(audio), false);

        // 1. Global section
        let mut global_body = inspector_vbox();
        let play_mode = add_select_row(&mut global_body, "播放模式");
        add_num_row(
            &mut global_body,
            &mut numbers,
            "总时长",
            fspec(NumField::DurationTicks, 1., 7200., 12., true),
            Some("tick"),
        );
        add_num_row(
            &mut global_body,
            &mut numbers,
            "随机种子",
            fspec(NumField::Seed, 0., u32::MAX as f64, 1., true),
            None,
        );
        for (axis, label) in ["全局风 X", "全局风 Y", "全局风 Z"].into_iter().enumerate() {
            add_num_row(
                &mut global_body,
                &mut numbers,
                label,
                fspec(NumField::Wind(axis), -25., 25., 0.05, false),
                Some("m/s²"),
            );
        }
        let mut global_collapse = inspector_collapse();
        global_collapse
            .add_item(eui::CollapseItem::new(
                "global_basic",
                "全局参数",
                global_body,
            ))
            .expect("unique section");
        let _ = global_collapse.set_expanded("global_basic", true);
        let global_section = push_vis(&mut root, Box::new(global_collapse), false);

        let mut folder = inspector_vbox();
        add_note_row(&mut folder, "新建力场后，在发射器的「作用力场」中勾选。");
        let [wind, turbulence] = add_action_row(&mut folder, ["新建风力场", "新建湍流力场"]);
        let [vortex, radial] = add_action_row(&mut folder, ["新建涡旋力场", "新建径向力场"]);
        let force_create = [wind, turbulence, vortex, radial];
        let force_folder = push_vis(&mut root, Box::new(folder), false);
        let mut folder = inspector_vbox();
        add_note_row(&mut folder, "新建的碰撞体独立于烟火模拟。");
        let collider_create = add_action_row(&mut folder, ["新建盒体", "新建球体", "新建椭球体"]);
        let collider_folder = push_vis(&mut root, Box::new(folder), false);
        let transform_section = transform_fields::section(&mut root, &mut numbers);
        let model_animation = model_animation::ModelAnimationPanel::new(&mut root);
        let systems = SystemPanel::new(&mut root, &mut numbers);

        // 2. Emitter section
        let mut emit_box = inspector_vbox();
        let [emit_duplicate, emit_delete] =
            add_action_row(&mut emit_box, ["复制发射器", "删除发射器"]);

        let mut emit_basic = inspector_vbox();
        let emit_anchor = add_select_row(&mut emit_basic, "绑定锚点");
        add_pair_row(
            &mut emit_basic,
            &mut numbers,
            "发射窗口",
            ("起", fspec(NumField::EmitWinStart, 0., 7199., 1., true)),
            ("止", fspec(NumField::EmitWinEnd, 1., 7200., 1., true)),
        );
        add_num_row(
            &mut emit_basic,
            &mut numbers,
            "发射速率",
            fspec(NumField::EmitRate, 0., 4096., 5., true),
            Some("/s"),
        );
        add_pair_row(
            &mut emit_basic,
            &mut numbers,
            "生命期",
            ("小", fspec(NumField::EmitLifeMin, 1., 3600., 1., true)),
            ("大", fspec(NumField::EmitLifeMax, 1., 3600., 1., true)),
        );
        add_xyz_row(
            &mut emit_basic,
            &mut numbers,
            "局部偏移",
            fspec(NumField::EmitTx, -10000., 10000., 0.05, false),
            fspec(NumField::EmitTy, -10000., 10000., 0.05, false),
            fspec(NumField::EmitTz, -10000., 10000., 0.05, false),
        );

        // Motion sub-group
        let mut motion_box = inspector_vbox();
        let emit_motion = add_select_row(&mut motion_box, "运动类型");

        let mut ballistic_box = inspector_vbox();
        add_pair_row(
            &mut ballistic_box,
            &mut numbers,
            "初速度",
            ("小", fspec(NumField::SpeedMin, 0., 100., 0.1, false)),
            ("大", fspec(NumField::SpeedMax, 0., 100., 0.1, false)),
        );
        add_num_row(
            &mut ballistic_box,
            &mut numbers,
            "发射锥角",
            fspec(NumField::ConeDegrees, 0., 180., 1., false),
            Some("°"),
        );
        add_xyz_row(
            &mut ballistic_box,
            &mut numbers,
            "加速度",
            fspec(NumField::AccelX, -100., 100., 0.1, false),
            fspec(NumField::AccelY, -100., 100., 0.1, false),
            fspec(NumField::AccelZ, -100., 100., 0.1, false),
        );
        let ballistic_section = push_vis(&mut motion_box, Box::new(ballistic_box), true);

        let mut path_motion_box = inspector_vbox();
        let emit_path = add_select_row(&mut path_motion_box, "绑定路径");
        add_num_row(
            &mut path_motion_box,
            &mut numbers,
            "散布半径",
            fspec(NumField::PathRadius, 0., 1., 0.01, false),
            None,
        );
        let path_motion_section = push_vis(&mut motion_box, Box::new(path_motion_box), false);

        // Bursts sub-group
        let mut burst_box = inspector_vbox();
        let emit_burst = add_select_row(&mut burst_box, "当前爆发");
        add_pair_row(
            &mut burst_box,
            &mut numbers,
            "触发与数量",
            ("刻", fspec(NumField::BurstTick, 0., 7199., 1., true)),
            ("数", fspec(NumField::BurstCount, 1., 4096., 5., true)),
        );
        let [burst_add, burst_remove] = add_action_row(&mut burst_box, ["+ 添加爆发", "删除爆发"]);

        // Output sub-group (curves live in bottom 「粒子曲线」 tab)
        let mut output_box = inspector_vbox();
        let emit_texture = add_select_row(&mut output_box, "贴图资源");
        let emit_blend = add_select_row(&mut output_box, "混合模式");
        add_num_row(
            &mut output_box,
            &mut numbers,
            "发光强度",
            fspec(NumField::OutputIntensity, 0., 16., 0.1, false),
            None,
        );
        add_pair_row(
            &mut output_box,
            &mut numbers,
            "UV 卷动",
            ("U", fspec(NumField::UvScrollU, -64., 64., 0.05, false)),
            ("V", fspec(NumField::UvScrollV, -64., 64., 0.05, false)),
        );
        let emit_flipbook = add_checkbox_row(&mut output_box, "序列帧");
        let mut fb_box = inspector_vbox();
        add_pair_row(
            &mut fb_box,
            &mut numbers,
            "图集网格",
            ("列", fspec(NumField::FbCols, 1., 32., 1., true)),
            ("行", fspec(NumField::FbRows, 1., 32., 1., true)),
        );
        add_num_row(
            &mut fb_box,
            &mut numbers,
            "有效帧数",
            fspec(NumField::FbCount, 1., 1024., 1., true),
            None,
        );
        let flipbook_section = push_vis(&mut output_box, Box::new(fb_box), false);

        let mut emit_collapse = inspector_collapse();
        emit_collapse
            .add_item(eui::CollapseItem::new(
                "emit_basic",
                "基础与发射",
                emit_basic,
            ))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new(
                "emit_motion",
                "运动模式",
                motion_box,
            ))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new("emit_bursts", "爆发", burst_box))
            .expect("unique section");
        emit_collapse
            .add_item(eui::CollapseItem::new(
                "emit_output",
                "渲染与贴图",
                output_box,
            ))
            .expect("unique section");
        let _ = emit_collapse.set_expanded("emit_basic", true);
        let _ = emit_collapse.set_expanded("emit_motion", true);
        push_stretch(&mut emit_box, Box::new(emit_collapse));
        let emitter_section = push_vis(&mut root, Box::new(emit_box), true);

        // 3. Path Bezier section
        let mut path_box = inspector_vbox();
        let [path_mode, path_delete] =
            add_action_row(&mut path_box, ["进入编辑模式 · Tab", "删除曲线"]);
        let path_hint = path_box.push(inspector_note_label(""));
        let [path_render] = add_action_row(&mut path_box, ["添加 Render 组件"]);
        let mut legacy = inspector_vbox();
        let [path_seg_add, path_seg_remove] = add_action_row(&mut legacy, ["+ 追加段", "删除段"]);
        let mut path_body = inspector_vbox();
        let path_segment = add_select_row(&mut path_body, "当前段");
        add_note_row(&mut path_body, "编辑 P0 / P3 自动保持 C⁰ 连续");
        add_xyz_row(
            &mut path_body,
            &mut numbers,
            "起点 P0",
            fspec(NumField::PathP0X, -10000., 10000., 0.05, false),
            fspec(NumField::PathP0Y, -10000., 10000., 0.05, false),
            fspec(NumField::PathP0Z, -10000., 10000., 0.05, false),
        );
        add_xyz_row(
            &mut path_body,
            &mut numbers,
            "控制点 P1",
            fspec(NumField::PathP1X, -10000., 10000., 0.05, false),
            fspec(NumField::PathP1Y, -10000., 10000., 0.05, false),
            fspec(NumField::PathP1Z, -10000., 10000., 0.05, false),
        );
        add_xyz_row(
            &mut path_body,
            &mut numbers,
            "控制点 P2",
            fspec(NumField::PathP2X, -10000., 10000., 0.05, false),
            fspec(NumField::PathP2Y, -10000., 10000., 0.05, false),
            fspec(NumField::PathP2Z, -10000., 10000., 0.05, false),
        );
        add_xyz_row(
            &mut path_body,
            &mut numbers,
            "终点 P3",
            fspec(NumField::PathP3X, -10000., 10000., 0.05, false),
            fspec(NumField::PathP3Y, -10000., 10000., 0.05, false),
            fspec(NumField::PathP3Z, -10000., 10000., 0.05, false),
        );
        let mut path_collapse = inspector_collapse();
        path_collapse
            .add_item(eui::CollapseItem::new(
                "path_bezier",
                "贝塞尔路径",
                path_body,
            ))
            .expect("unique section");
        let _ = path_collapse.set_expanded("path_bezier", true);
        push_stretch(&mut legacy, Box::new(path_collapse));
        let legacy_path_controls = push_vis(&mut path_box, Box::new(legacy), false);
        let path_section = push_vis(&mut root, Box::new(path_box), false);

        // 4. Anchor section
        let mut anchor_box = inspector_vbox();
        let [anchor_delete] = add_action_row(&mut anchor_box, ["删除锚点"]);
        let anchor_section = push_vis(&mut root, Box::new(anchor_box), false);

        // 5. Surface section
        let mut surf_body = inspector_vbox();
        add_pair_row(
            &mut surf_body,
            &mut numbers,
            "显示窗口",
            ("起", fspec(NumField::SurfWinStart, 0., 7199., 1., true)),
            ("止", fspec(NumField::SurfWinEnd, 1., 7200., 1., true)),
        );
        let surf_blend = add_select_row(&mut surf_body, "混合模式");
        add_num_row(
            &mut surf_body,
            &mut numbers,
            "发光强度",
            fspec(NumField::SurfIntensity, 0., 16., 0.1, false),
            None,
        );
        add_pair_row(
            &mut surf_body,
            &mut numbers,
            "Quad 尺寸",
            ("宽", fspec(NumField::SurfQuadW, 0.001, 10., 0.05, false)),
            ("高", fspec(NumField::SurfQuadH, 0.001, 10., 0.05, false)),
        );
        let mut surf_collapse = inspector_collapse();
        surf_collapse
            .add_item(eui::CollapseItem::new(
                "surface_params",
                "表面层参数",
                surf_body,
            ))
            .expect("unique section");
        let _ = surf_collapse.set_expanded("surface_params", true);
        let surface_section = push_vis(&mut root, Box::new(surf_collapse), false);

        // 6. Volume section
        let mut vol_optics = inspector_vbox();
        let vol_quality = add_select_row(&mut vol_optics, "采样质量");
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "消光系数",
            fspec(NumField::VolExtinction, 0., 10000., 1., false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "体积密度",
            fspec(NumField::VolDensity, 0., 100., 0.05, false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "噪声尺度",
            fspec(NumField::VolNoiseScale, 0.001, 100000., 1., false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "流动频率",
            fspec(NumField::VolFlowFreq, 0., 10000., 0.1, false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "烟气密度",
            fspec(NumField::VolSmoke, 0., 100., 0.05, false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "烟灰浓度",
            fspec(NumField::VolSoot, 0., 100., 0.05, false),
            None,
        );
        add_num_row(
            &mut vol_optics,
            &mut numbers,
            "翻卷强度",
            fspec(NumField::VolBillow, 0., 100., 0.01, false),
            None,
        );

        let mut vol_color = inspector_vbox();
        let vol_phase = add_select_row(&mut vol_color, "颜色关键帧");
        add_rgb_row(
            &mut vol_color,
            &mut numbers,
            "气体颜色",
            fspec(NumField::VolRed, 0., 16., 0.01, false),
            fspec(NumField::VolGreen, 0., 16., 0.01, false),
            fspec(NumField::VolBlue, 0., 16., 0.01, false),
        );

        let mut vol_collapse = inspector_collapse();
        vol_collapse
            .add_item(eui::CollapseItem::new("vol_optics", "体积光学", vol_optics))
            .expect("unique section");
        vol_collapse
            .add_item(eui::CollapseItem::new("vol_color", "气体颜色", vol_color))
            .expect("unique section");
        let _ = vol_collapse.set_expanded("vol_optics", true);
        let _ = vol_collapse.set_expanded("vol_color", true);
        let volume_section = push_vis(&mut root, Box::new(vol_collapse), false);

        // 7. Resource summary
        let mut info_body = eui::VBox::new();
        info_body.set_padding(Vec2::new(12., 6.));
        info_body.set_spacing(4.);
        let info_label = info_body.push(inspector_row_label("选中资源详情"));
        let mut image = eui::ExternalImage::new(eui::ExternalImageId::new());
        image.set_alt("特效贴图预览");
        let texture_view = image.id();
        let mut square = eui::SizeBox::new().with_child(image);
        square.set_width(Some(168.));
        square.set_height(Some(168.));
        square.set_padding(Vec2::ZERO);
        let mut row = eui::HBox::new();
        row.push(square);
        let texture_row = push_vis(&mut info_body, Box::new(row), false);
        let mut info_collapse = inspector_collapse();
        info_collapse
            .add_item(eui::CollapseItem::new("res_info", "资源槽信息", info_body))
            .expect("unique section");
        let _ = info_collapse.set_expanded("res_info", true);
        let info_section = push_vis(&mut root, Box::new(info_collapse), false);

        // 8. Recovery actions (apply/cancel live in top titlebar)
        let mut recovery_box = inspector_vbox();
        let [retry, verify] = add_action_row(&mut recovery_box, ["重读作者参数", "核实写入结果"]);
        let recovery_section = push_vis(&mut root, Box::new(recovery_box), false);

        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(root));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        scroll.set_theme_style(|_, style| {
            style.background = None;
            style.border_color = None;
            style.border_width = 0.;
            style.shadow = None;
        });

        (
            Box::new(scroll),
            Self {
                status,
                section_title,
                systems,
                global_section,
                audio_section,
                audio_details,
                audio_looping,
                audio_play,
                audio_stop,
                collider_folder,
                collider_create,
                force_folder,
                force_create,
                emitter_section,
                ballistic_section,
                path_motion_section,
                flipbook_section,
                path_section,
                path_mode,
                path_hint,
                legacy_path_controls,
                path_edit: false,
                anchor_section,
                surface_section,
                volume_section,
                transform_section,
                model_animation,
                info_section,
                info_label,
                texture_view,
                texture_row,
                play_mode,
                emit_duplicate,
                emit_delete,
                emit_anchor,
                emit_motion,
                emit_path,
                emit_burst,
                burst_add,
                burst_remove,
                emit_texture,
                emit_blend,
                emit_flipbook,
                path_segment,
                path_seg_add,
                path_seg_remove,
                path_delete,
                path_render,
                anchor_delete,
                surf_blend,
                vol_quality,
                vol_phase,
                numbers,
                recovery_section,
                retry,
                verify,
                selected: ParticleSelection::Global,
                burst_index: 0,
                size_key_index: 0,
                color_key_index: 0,
                path_seg_index: 0,
                path_point_index: 0,
                vol_color_index: 0,
                baseline: None,
                draft: None,
                pre_edit_draft: None,
                history: None,
                writable: false,
                pending: false,
                submitted: false,
                submitted_pose: None,
                unknown: false,
                dirty: false,
                message: None,
                blueprint_override_note: None,
                blueprint_jump_row,
                blueprint_jump,
                source_error: None,
                preview_generation: 0,
                preview_authorized: false,
                editing: None,
                option_generation: 0,
            },
        )
    }

    pub(super) fn hierarchy_source(&self) -> Option<(EffectAuthorVersion, EffectViewLease, u64)> {
        let baseline = self.baseline.as_ref()?;
        self.is_writable()
            .then_some((baseline.version, baseline.lease, self.preview_generation))
    }

    pub fn is_writable(&self) -> bool {
        self.writable && !self.pending && !self.submitted && !self.unknown
    }

    pub fn can_apply(&self) -> bool {
        self.is_writable()
            && self.dirty
            && self.draft.as_ref().is_some_and(|d| d.validate().is_ok())
    }

    pub fn can_cancel(&self) -> bool {
        self.is_writable() && self.has_unconfirmed_draft()
    }

    pub fn apply(&mut self, ui: &mut DeclarativeUi) -> Option<EffectAuthorDecision> {
        if !self.is_writable() {
            return None;
        }
        self.handle_apply(ui)
    }

    pub fn cancel(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.can_cancel() {
            return false;
        }
        self.cancel_draft(ui);
        self.refresh(ui);
        true
    }

    pub fn size_key_index(&self) -> usize {
        self.size_key_index
    }

    pub fn color_key_index(&self) -> usize {
        self.color_key_index
    }

    pub fn apply_curve_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: ParticleCurveAction,
    ) -> bool {
        if !self.is_writable() {
            return false;
        }
        match action {
            ParticleCurveAction::BeginNumericEdit => {
                self.pre_edit_draft = self.draft.clone();
                return false;
            }
            ParticleCurveAction::CommitNumericEdit => {
                self.commit_edit_history();
                self.refresh(ui);
                return false;
            }
            ParticleCurveAction::CancelNumericEdit => {
                let reverted = self.cancel_active_numeric_edit();
                self.refresh(ui);
                return reverted;
            }
            _ => {}
        }
        let ParticleSelection::Emitter(ei) = self.selected else {
            return false;
        };
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        let Some(e) = draft.emitter_mut(ei) else {
            return false;
        };
        let mut mutated = false;
        let mut numeric_commit: Option<bool> = None;
        match action {
            ParticleCurveAction::BeginNumericEdit
            | ParticleCurveAction::CommitNumericEdit
            | ParticleCurveAction::CancelNumericEdit => unreachable!(),
            ParticleCurveAction::SelectSizeKey(idx) => {
                if idx < e.size_over_life.len() {
                    self.size_key_index = idx;
                    self.retire_inputs(ui);
                }
            }
            ParticleCurveAction::AddSizeKey => {
                match ops::insert_size_keyframe(e, self.size_key_index) {
                    Ok(idx) => {
                        self.size_key_index = idx;
                        mutated = true;
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
            ParticleCurveAction::RemoveSizeKey => {
                match ops::remove_size_keyframe(e, self.size_key_index) {
                    Ok(idx) => {
                        self.size_key_index = idx;
                        mutated = true;
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
            ParticleCurveAction::SetSizeKeyU(u, commit) => {
                numeric_commit = Some(commit);
                if self.size_key_index > 0 && self.size_key_index + 1 < e.size_over_life.len() {
                    match ops::move_size_keyframe_u(e, self.size_key_index, u) {
                        Ok(()) => mutated = true,
                        Err(msg) => self.message = Some(msg),
                    }
                }
            }
            ParticleCurveAction::SetSizeKeyVal(val, commit) => {
                numeric_commit = Some(commit);
                if (0.0..=10.0).contains(&val)
                    && let Some(k) = e.size_over_life.get_mut(self.size_key_index)
                {
                    k.value = val;
                    mutated = true;
                }
            }
            ParticleCurveAction::SelectColorKey(idx) => {
                if idx < e.color_over_life.len() {
                    self.color_key_index = idx;
                    self.retire_inputs(ui);
                }
            }
            ParticleCurveAction::AddColorKey => {
                match ops::insert_color_keyframe(e, self.color_key_index) {
                    Ok(idx) => {
                        self.color_key_index = idx;
                        mutated = true;
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
            ParticleCurveAction::RemoveColorKey => {
                match ops::remove_color_keyframe(e, self.color_key_index) {
                    Ok(idx) => {
                        self.color_key_index = idx;
                        mutated = true;
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
            ParticleCurveAction::SetColorKeyU(u, commit) => {
                numeric_commit = Some(commit);
                if self.color_key_index > 0 && self.color_key_index + 1 < e.color_over_life.len() {
                    match ops::move_color_keyframe_u(e, self.color_key_index, u) {
                        Ok(()) => mutated = true,
                        Err(msg) => self.message = Some(msg),
                    }
                }
            }
            ParticleCurveAction::SetColorChannel(ch, val, commit) => {
                numeric_commit = Some(commit);
                if ch < 4
                    && (0.0..=1.0).contains(&val)
                    && let Some(k) = e.color_over_life.get_mut(self.color_key_index)
                {
                    k.value[ch] = val;
                    mutated = true;
                }
            }
        }
        if let Some(commit) = numeric_commit {
            if mutated {
                self.mark_dirty_preview_only();
            }
            if commit {
                self.commit_edit_history();
            }
        } else if mutated {
            self.mark_dirty();
        }
        self.refresh(ui);
        mutated
    }

    pub fn selected(&self) -> &ParticleSelection {
        &self.selected
    }

    pub fn selected_sound(&self) -> Option<EffectSound> {
        let ParticleSelection::AudioTrack(id) = &self.selected else {
            return None;
        };
        self.draft()?.sound(id)
    }

    pub fn sync_audio_track(
        &self,
        ui: &mut DeclarativeUi,
        details: &str,
        ready: bool,
        playing: bool,
    ) {
        if self.selected_sound().is_none() {
            return;
        }
        let scene = ui.runtime_mut().scene_mut();
        set_label(scene, self.audio_details, details);
        set_btn_enabled(scene, self.audio_play, ready && !playing);
        set_btn_enabled(scene, self.audio_stop, playing);
    }

    pub fn audio_audition_action(&self, action: &UiAction) -> Option<bool> {
        if action.kind != UiActionKind::Activated || self.selected_sound().is_none() {
            return None;
        }
        if action.source == self.audio_play {
            Some(true)
        } else if action.source == self.audio_stop {
            Some(false)
        } else {
            None
        }
    }

    pub fn is_blueprint_jump_action(&self, action: &UiAction) -> bool {
        action.source == self.blueprint_jump && action.kind == UiActionKind::Activated
    }

    pub fn set_blueprint_override_note(&mut self, scene: &mut eui::UiScene, note: Option<String>) {
        if self.blueprint_override_note == note {
            return;
        }
        let has_override = note.is_some();
        self.blueprint_override_note = note;
        if !self.is_mounted(scene) {
            return;
        }
        set_vis(scene, self.blueprint_jump_row, has_override);
        let validation_err = self
            .draft
            .as_ref()
            .and_then(|d| d.validate().err())
            .map(|e| e.to_string());
        let message = self
            .message
            .as_deref()
            .or(validation_err.as_deref())
            .or(self.source_error.as_deref())
            .or(self.blueprint_override_note.as_deref())
            .unwrap_or(if self.baseline.is_none() {
                "正在读取特效作者状态…"
            } else if self.dirty {
                "本地草稿预览中（尚未应用）"
            } else {
                "当前特效作者参数 · 已同步"
            });
        set_label(scene, self.status, message);
    }

    pub fn set_selected(&mut self, ui: &mut DeclarativeUi, selection: ParticleSelection) {
        let clamped = self
            .draft
            .as_ref()
            .map_or(selection.clone(), |d| selection.clamp(d));
        if self.selected != clamped {
            self.cancel_active_numeric_edit();
            self.path_edit = false;
            self.selected = clamped;
            self.burst_index = 0;
            self.size_key_index = 0;
            self.color_key_index = 0;
            self.path_seg_index = 0;
            self.path_point_index = 0;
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
        let parent = self.selected.system_index(draft);
        let result = match parent {
            Some(i) => ops::add_system_emitter(draft, i),
            None => ops::add_default_emitter(draft),
        };
        match result {
            Ok(idx) => {
                self.path_edit = false;
                self.selected = ParticleSelection::Emitter(idx);
                self.burst_index = 0;
                self.size_key_index = 0;
                self.color_key_index = 0;
                self.retire_inputs(ui);
                self.mark_dirty();
                self.refresh(ui);
                true
            }
            Err(msg) => {
                self.message = Some(msg);
                self.refresh(ui);
                false
            }
        }
    }

    pub fn add_path(&mut self, ui: &mut DeclarativeUi) -> bool {
        self.add_path_with(ui, ops::add_default_path)
    }

    pub fn add_scene_path(&mut self, ui: &mut DeclarativeUi, is_nurbs: bool) -> bool {
        self.add_path_with(ui, |asset| ops::add_scene_path(asset, is_nurbs))
    }

    fn add_path_with(
        &mut self,
        ui: &mut DeclarativeUi,
        add: impl FnOnce(&mut EffectAsset) -> Result<usize, String>,
    ) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        match add(draft) {
            Ok(idx) => {
                self.path_edit = false;
                self.selected = ParticleSelection::Path(idx);
                self.path_seg_index = 0;
                self.path_point_index = 0;
                self.retire_inputs(ui);
                self.mark_dirty();
                self.refresh(ui);
                true
            }
            Err(msg) => {
                self.message = Some(msg);
                self.refresh(ui);
                false
            }
        }
    }

    pub fn add_anchor(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        match ops::add_default_anchor(draft) {
            Ok(idx) => {
                self.path_edit = false;
                self.selected = ParticleSelection::Anchor(idx);
                self.retire_inputs(ui);
                self.mark_dirty();
                self.refresh(ui);
                true
            }
            Err(msg) => {
                self.message = Some(msg);
                self.refresh(ui);
                false
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        self.is_writable()
            && self
                .history
                .as_ref()
                .is_some_and(ParticleDraftHistory::can_undo)
    }

    pub fn can_redo(&self) -> bool {
        self.is_writable()
            && self
                .history
                .as_ref()
                .is_some_and(ParticleDraftHistory::can_redo)
    }

    pub fn undo(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(history) = self.history.as_mut() else {
            return false;
        };
        if history.undo().is_none() {
            return false;
        }
        self.sync_from_history(ui);
        true
    }

    pub fn redo(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() {
            return false;
        }
        let Some(history) = self.history.as_mut() else {
            return false;
        };
        if history.redo().is_none() {
            return false;
        }
        self.sync_from_history(ui);
        true
    }

    pub fn diff_summary(&self) -> Option<String> {
        self.history
            .as_ref()
            .map(|h| h.diff_from_baseline().summary_line())
    }

    // 撤销、取消和新作者投影都可能重排索引。按对象身份恢复选择，
    // 避免把旧对象的属性面板切到占据同一位置的新对象。
    fn selection_in(&self, next: &EffectAsset) -> ParticleSelection {
        let Some(previous) = &self.draft else {
            return ParticleSelection::Global;
        };
        ParticleSelection::from_key(&self.selected.key(previous), next)
            .or_else(|| {
                let parent = ParticleSelection::System(self.selected.system_index(previous)?);
                ParticleSelection::from_key(&parent.key(previous), next)
            })
            .unwrap_or_default()
    }

    // 路径与控制点均可能被重排。先从上一帧（包括已提交的挤出结果）取稳定身份，
    // 再定位新索引；仅旧版分段路径没有点 ID，沿用仍然有效的段号。
    fn restore_selection(&mut self, next: &EffectAsset) {
        let selection = self.selection_in(next);
        let location = self
            .path_edit_mode()
            .then(|| {
                let ParticleSelection::Path(index) = selection else {
                    return None;
                };
                let path = next.paths.get(index)?;
                let old = self.submitted_pose.as_deref().or(self.draft.as_ref())?;
                let target = self.transform_target(old)?;
                if let Some(curve) = &path.curve {
                    let spline = curve.splines.first()?;
                    let id = target.active_handle(old)?.point_id()?;
                    if let Some(i) = spline.bezier_points.iter().position(|p| p.id == id) {
                        return Some((i, self.path_point_index.min(2)));
                    }
                    if let Some(i) = spline.points.iter().position(|p| p.id == id) {
                        return Some((i, 0));
                    }
                    // 撤销挤出时选中的新点已不存在，退回相邻控制点。
                    Some((
                        self.path_seg_index
                            .min(spline.point_count().checked_sub(1)?),
                        0,
                    ))
                } else {
                    Some((
                        self.path_seg_index.min(path.segments.len().checked_sub(1)?),
                        self.path_point_index.min(3),
                    ))
                }
            })
            .flatten();
        self.selected = selection;
        self.path_edit = location.is_some();
        (self.path_seg_index, self.path_point_index) = location.unwrap_or_default();
    }

    fn sync_from_history(&mut self, ui: &mut DeclarativeUi) {
        self.retire_inputs(ui);
        if let Some(history) = &self.history {
            let current = history.current().clone();
            self.dirty = history.is_dirty();
            self.restore_selection(&current);
            self.draft = Some(current);
        }
        self.burst_index = 0;
        self.size_key_index = 0;
        self.color_key_index = 0;
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.option_generation = self.option_generation.wrapping_add(1);
        self.refresh(ui);
    }

    pub fn draft(&self) -> Option<&EffectAsset> {
        self.draft.as_ref()
    }

    pub fn path_edit_mode(&self) -> bool {
        self.path_edit && matches!(self.selected, ParticleSelection::Path(_))
    }

    pub fn toggle_path_edit_mode(&mut self, ui: &mut DeclarativeUi) -> bool {
        if !self.is_writable() || !matches!(self.selected, ParticleSelection::Path(_)) {
            return false;
        }
        self.cancel_active_numeric_edit();
        self.retire_inputs(ui);
        self.path_edit = !self.path_edit;
        self.path_point_index = 0;
        self.path_seg_index = 0;
        self.refresh(ui);
        true
    }

    pub fn transform_target(&self, asset: &EffectAsset) -> Option<super::ParticleTransformTarget> {
        if self.path_edit
            && let ParticleSelection::Path(index) = self.selected
        {
            return Some(super::ParticleTransformTarget::PathPoint {
                path: asset.paths.get(index)?.id.clone(),
                segment: self.path_seg_index,
                point: self.path_point_index,
            });
        }
        super::ParticleTransformTarget::selected(asset, self.selected())
    }

    pub fn select_path_point(&mut self, ui: &mut DeclarativeUi, segment: usize, point: usize) {
        let ParticleSelection::Path(index) = self.selected else {
            return;
        };
        let Some(path) = self
            .submitted_pose
            .as_deref()
            .or(self.draft.as_ref())
            .and_then(|d| d.paths.get(index))
        else {
            return;
        };
        if !self.path_edit {
            return;
        }
        let valid = if let Some(curve) = &path.curve {
            curve.splines.first().is_some_and(|spline| {
                segment < spline.point_count()
                    && (point == 0 || point <= 2 && segment < spline.bezier_points.len())
            })
        } else {
            segment < path.segments.len() && point < 4
        };
        if !valid {
            return;
        }
        self.cancel_active_numeric_edit();
        self.retire_inputs(ui);
        self.path_seg_index = segment;
        self.path_point_index = point;
        self.refresh(ui);
    }

    // 属性草稿已存在时，物体变换和曲线控制点编辑继续使用同一份草稿。
    pub fn transform_source(
        &self,
    ) -> Option<(EffectAuthorVersion, EffectViewLease, &EffectAsset, u64)> {
        if self.dirty && (self.path_edit_mode() || self.object_transform().is_some()) {
            if !self.preview_authorized || !self.is_writable() || self.editing.is_some() {
                return None;
            }
            let b = self.baseline.as_ref()?;
            return Some((
                b.version,
                b.lease,
                self.draft.as_ref()?,
                self.preview_generation,
            ));
        }
        let (v, l, asset) = self.spatial_edit_source()?;
        Some((v, l, asset, self.preview_generation))
    }

    pub fn spatial_edit_source(
        &self,
    ) -> Option<(EffectAuthorVersion, EffectViewLease, &EffectAsset)> {
        if !self.preview_authorized || !self.is_writable() || self.has_unconfirmed_draft() {
            return None;
        }
        let baseline = self.baseline.as_ref()?;
        Some((baseline.version, baseline.lease, &baseline.definition))
    }

    pub fn submit_spatial_edit(
        &mut self,
        ui: &mut DeclarativeUi,
        version: EffectAuthorVersion,
        lease: EffectViewLease,
        definition: &EffectAsset,
    ) -> Result<Option<EffectAuthorDecision>, String> {
        let (current_version, current_lease, baseline, _) =
            self.transform_source().ok_or("粒子变换的作者会话已失效")?;
        if current_version != version || current_lease != lease {
            return Err("粒子变换的作者版本已变化".into());
        }
        if definition == baseline {
            return Ok(None);
        }
        definition
            .validate_committed()
            .map_err(|error| error.to_string())?;
        if self.dirty {
            self.draft = Some(definition.clone());
            self.mark_dirty();
            self.refresh(ui);
            return Ok(Some(EffectAuthorDecision::Updated));
        }
        let original_hash = self.baseline.as_ref().unwrap().hash;
        // 视口确认直接进入正式命令，属性草稿及其局部撤销栈不参与。
        self.submitted = true;
        // 在正式结果到达前只保留视口回显，不修改面板 Draft 或历史。
        self.submitted_pose = Some(Box::new(definition.clone()));
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.message = Some("正在确认粒子变换…".into());
        self.refresh(ui);
        Ok(Some(EffectAuthorDecision::Apply(Box::new(
            EffectApplyRequest {
                version,
                lease,
                original_hash,
                definition: definition.clone(),
            },
        ))))
    }

    pub fn owner(&self) -> Option<WidgetId> {
        Some(self.baseline.as_ref()?.lease.owner)
    }

    pub fn suspend_tab(&mut self, ui: &mut DeclarativeUi) -> Option<Box<ParticleTabState>> {
        self.cancel_active_numeric_edit();
        let state = if self.submitted || self.unknown {
            None
        } else {
            self.baseline
                .take()
                .zip(self.draft.take())
                .zip(self.history.take())
                .map(|((baseline, draft), history)| {
                    Box::new(ParticleTabState {
                        baseline,
                        draft,
                        history,
                        selected: self.selected.clone(),
                        indices: [
                            self.burst_index,
                            self.size_key_index,
                            self.color_key_index,
                            self.path_seg_index,
                            self.vol_color_index,
                        ],
                    })
                })
        };
        self.retire(ui);
        state
    }

    pub fn retire(&mut self, ui: &mut DeclarativeUi) {
        self.model_animation.source = Default::default();
        self.path_edit = false;
        self.preview_authorized = false;
        self.baseline = None;
        self.draft = None;
        self.pre_edit_draft = None;
        self.history = None;
        self.dirty = false;
        self.submitted_pose = None;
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

    /// Retire the current field/curve edit without reverting the tab's staged changes.
    pub fn interrupt_input(&mut self, ui: &mut DeclarativeUi) {
        if self.editing.is_none() && self.pre_edit_draft.is_none() {
            return;
        }
        self.cancel_active_numeric_edit();
        self.retire_inputs(ui);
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
        if let Some(history) = self.history.as_mut() {
            history.revert_to_baseline();
        }
        let restored = self.baseline.as_ref().map(|b| b.definition.clone());
        if let Some(asset) = &restored {
            self.restore_selection(asset);
        }
        self.draft = restored;
        self.burst_index = 0;
        self.size_key_index = 0;
        self.color_key_index = 0;
        self.dirty = false;
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        let editing_id = self.editing.take().map(|(id, _, _)| id);
        self.pre_edit_draft = None;
        self.option_generation = self.option_generation.wrapping_add(1);
        if !self.is_mounted(ui.runtime().scene()) {
            return;
        }
        let scene = ui.runtime_mut().scene_mut();
        for id in [
            self.systems.name,
            self.systems.emitter_progress,
            self.systems.collider_progress,
        ] {
            scene.retire_widget_edit_session(id, true);
        }
        let focused = scene.focused_widget();
        for (_, id) in &self.numbers {
            let needs_cancel = editing_id == Some(*id)
                || focused == Some(*id)
                || scene
                    .with_widget(*id, |w| {
                        w.as_any()
                            .downcast_ref::<eui::InputNumber>()
                            .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                    })
                    .unwrap_or(false);
            if needs_cancel {
                scene.with_widget_mut_preserving_structure(*id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit()
                });
                scene.retire_widget_edit_session(*id, true);
            }
        }
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: Option<EffectAuthorFrame<'_>>) {
        self.sync_tab(ui, frame, true, &mut None);
    }

    pub fn sync_tab(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: Option<EffectAuthorFrame<'_>>,
        visual: bool,
        parked: &mut Option<Box<ParticleTabState>>,
    ) {
        let Some(frame) = frame else {
            // 提交、撤销或重做换代期间可能短暂无作者帧。冻结写入与预览，
            // 保留同文档的视图状态；真正离开文档由 suspend_tab/retire 处理。
            let changed = self.preview_authorized || self.writable || (!visual && self.path_edit);
            self.path_edit &= visual;
            self.preview_authorized = false;
            self.writable = false;
            if changed {
                self.refresh(ui);
            }
            return;
        };
        let prev_unknown = self.unknown;
        let prev_writable = self.writable;
        let prev_pending = self.pending;
        let prev_source_error = self.source_error.clone();
        let prev_preview_authorized = self.preview_authorized;
        let prev_dirty = self.dirty;
        let mut content_changed = false;
        if !frame.writable && !frame.pending && !frame.unknown && self.dirty {
            self.cancel_draft(ui);
            content_changed = true;
        }
        self.unknown = frame.unknown;
        if !visual
            || self.baseline.as_ref().is_some_and(|base| {
                base.version.project != frame.project
                    || base.version.asset != frame.asset
                    || base.lease.owner != frame.lease.owner
            })
        {
            content_changed |= self.path_edit;
            self.path_edit = false;
        }
        self.writable = visual && frame.writable;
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
            if frame.error.is_none()
                && let Some(state) = parked.take()
            {
                let mut base = state.baseline;
                if base.lease.owner == frame.lease.owner
                    && base.version.project == version.project
                    && base.version.asset == version.asset
                    && base.version.author_revision == version.author_revision
                    && base.hash == db::BlobId::for_bytes(&author.document.bytes)
                {
                    base.version = version;
                    base.lease = frame.lease;
                    self.baseline = Some(base);
                    self.history = Some(state.history);
                    self.draft = Some(state.draft);
                    self.path_edit = false;
                    self.selected = state.selected;
                    [
                        self.burst_index,
                        self.size_key_index,
                        self.color_key_index,
                        self.path_seg_index,
                        self.vol_color_index,
                    ] = state.indices;
                    self.mark_dirty_preview_only();
                    content_changed = true;
                    if !frame.writable && !frame.pending && !frame.unknown && self.dirty {
                        self.cancel_draft(ui);
                    }
                }
            }
            if self
                .baseline
                .as_ref()
                .is_none_or(|b| b.version != version || b.lease != frame.lease)
            {
                content_changed = true;
                self.retire_inputs(ui);
                match AssetDocument::decode(&author.document.bytes).map(|d| d.data) {
                    Ok(AssetData::Effect(definition)) => {
                        let initial_sel = if definition.emitter_count() > 0 {
                            ParticleSelection::Emitter(0)
                        } else if !definition.systems.is_empty() {
                            ParticleSelection::System(0)
                        } else if !definition.volumes.is_empty() {
                            ParticleSelection::Volume(0)
                        } else {
                            ParticleSelection::Global
                        };
                        if self.baseline.as_ref().is_some_and(|b| {
                            b.version.project == version.project
                                && b.version.asset == version.asset
                                && b.lease.owner == frame.lease.owner
                        }) {
                            self.restore_selection(&definition);
                        } else {
                            self.selected = initial_sel;
                            self.path_edit = false;
                            self.path_seg_index = 0;
                            self.path_point_index = 0;
                        }
                        self.draft = Some(definition.clone());
                        self.history = Some(ParticleDraftHistory::new(definition.clone()));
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
                        self.vol_color_index = 0;
                        self.dirty = false;
                        self.submitted_pose = None;
                        self.submitted = false;
                        self.unknown = frame.unknown;
                        self.message = None;
                    }
                    Ok(_) => {
                        self.path_edit = false;
                        self.baseline = None;
                        self.draft = None;
                        self.history = None;
                    }
                    Err(error) => {
                        self.path_edit = false;
                        self.baseline = None;
                        self.draft = None;
                        self.history = None;
                        self.source_error = Some(error.to_string());
                    }
                }
            }
        } else {
            self.writable = false;
        }
        let state_changed = content_changed
            || self.unknown != prev_unknown
            || self.writable != prev_writable
            || self.pending != prev_pending
            || self.source_error != prev_source_error
            || self.preview_authorized != prev_preview_authorized
            || self.dirty != prev_dirty;
        if state_changed {
            self.refresh(ui);
        }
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
        if self.submitted_pose.is_some()
            && matches!(
                &result,
                EffectSubmissionResult::Rejected(_) | EffectSubmissionResult::NoChange
            )
        {
            self.preview_generation = self.preview_generation.wrapping_add(1);
            // A rejected extrusion may have selected a point beyond the old end.
            if self.path_edit_mode()
                && let ParticleSelection::Path(i) = self.selected
                && let Some(spline) = self
                    .draft
                    .as_ref()
                    .and_then(|a| a.paths.get(i))
                    .and_then(|p| p.curve.as_ref())
                    .and_then(|c| c.splines.first())
            {
                self.path_seg_index = self
                    .path_seg_index
                    .min(spline.point_count().saturating_sub(1));
            }
        }
        match result {
            EffectSubmissionResult::Applied => {
                self.submitted = true;
                self.message = Some("已确认；等待新作者状态，保存将发布项目".into());
            }
            EffectSubmissionResult::NoChange => {
                self.submitted_pose = None;
                self.submitted = false;
                self.dirty = false;
                self.message = Some("参数没有变化".into());
            }
            EffectSubmissionResult::Rejected(error) => {
                self.submitted_pose = None;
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
        if let Some(index) = self
            .collider_create
            .iter()
            .position(|&id| id == action.source)
        {
            if action.kind == UiActionKind::Activated
                && self.selected == ParticleSelection::ColliderFolder
            {
                self.create_collider(ui, ops::ColliderPrimitive::ALL[index]);
            }
            return Some(EffectAuthorDecision::Updated);
        }
        if let Some(index) = self.force_create.iter().position(|&id| id == action.source) {
            if action.kind == UiActionKind::Activated
                && self.selected == ParticleSelection::ForceField
            {
                self.create_force(ui, index);
            }
            return Some(EffectAuthorDecision::Updated);
        }
        if action.source == self.path_mode {
            if action.kind == UiActionKind::Activated {
                self.toggle_path_edit_mode(ui);
            }
            return Some(EffectAuthorDecision::Updated);
        }
        if self.systems.owns(action.source) {
            if self.is_writable() {
                self.system_action(ui, action);
            }
            return Some(EffectAuthorDecision::Updated);
        }
        let num_pos = self.numbers.iter().position(|(_, id)| *id == action.source);
        let is_known = num_pos.is_some()
            || [
                self.audio_looping,
                self.play_mode,
                self.model_animation.select,
                self.emit_duplicate,
                self.emit_delete,
                self.emit_anchor,
                self.emit_motion,
                self.emit_path,
                self.emit_burst,
                self.burst_add,
                self.burst_remove,
                self.emit_texture,
                self.emit_blend,
                self.emit_flipbook,
                self.path_segment,
                self.path_seg_add,
                self.path_seg_remove,
                self.path_delete,
                self.path_render,
                self.anchor_delete,
                self.surf_blend,
                self.vol_quality,
                self.vol_phase,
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
            if num_pos.is_some() && self.editing.is_some_and(|(id, _, _)| id == action.source) {
                self.editing = None;
                self.cancel_active_numeric_edit();
            }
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
            self.handle_button_action(ui, action.source);
        } else if action.kind == UiActionKind::ValueChanged && action.source == self.emit_flipbook {
            if let (UiActionValue::Bool(enabled), ParticleSelection::Emitter(ei), Some(draft)) =
                (&action.value, &self.selected, &mut self.draft)
                && let Some(e) = draft.emitter_mut(*ei)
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
            self.handle_select_action(ui, action);
        }

        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }

    fn handle_button_action(&mut self, ui: &mut DeclarativeUi, source: WidgetId) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if source == self.emit_duplicate {
            if let ParticleSelection::Emitter(ei) = self.selected {
                match ops::duplicate_emitter(draft, ei) {
                    Ok(new_idx) => {
                        self.selected = ParticleSelection::Emitter(new_idx);
                        self.burst_index = 0;
                        self.size_key_index = 0;
                        self.color_key_index = 0;
                        self.retire_inputs(ui);
                        self.mark_dirty();
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
        } else if source == self.emit_delete
            && matches!(self.selected, ParticleSelection::Emitter(_))
        {
            self.delete_selection(ui);
        } else if source == self.burst_add {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitter_mut(ei)
            {
                match ops::add_burst(e, 24) {
                    Ok(idx) => {
                        self.burst_index = idx;
                        self.mark_dirty();
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
        } else if source == self.burst_remove {
            if let ParticleSelection::Emitter(ei) = self.selected
                && let Some(e) = draft.emitter_mut(ei)
                && let Ok(next_idx) = ops::remove_burst(e, self.burst_index)
            {
                self.burst_index = next_idx;
                self.mark_dirty();
            }
        } else if source == self.path_seg_add {
            if let ParticleSelection::Path(pi) = self.selected
                && self.path_edit
                && draft.paths.get(pi).is_some_and(|p| p.curve.is_none())
            {
                match ops::append_path_segment(draft, pi) {
                    Ok(seg_idx) => {
                        self.path_seg_index = seg_idx;
                        self.retire_inputs(ui);
                        self.mark_dirty();
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
        } else if source == self.path_seg_remove {
            if let ParticleSelection::Path(pi) = self.selected
                && self.path_edit
                && draft.paths.get(pi).is_some_and(|p| p.curve.is_none())
            {
                match ops::remove_path_segment(draft, pi, self.path_seg_index) {
                    Ok(seg_idx) => {
                        self.path_seg_index = seg_idx;
                        self.retire_inputs(ui);
                        self.mark_dirty();
                    }
                    Err(msg) => self.message = Some(msg),
                }
            }
        } else if source == self.path_render {
            if let ParticleSelection::Path(pi) = self.selected {
                match ops::toggle_path_render(draft, pi) {
                    Ok(()) => self.mark_dirty(),
                    Err(msg) => self.message = Some(msg),
                }
            }
        } else if (source == self.path_delete
            && matches!(self.selected, ParticleSelection::Path(_)))
            || (source == self.anchor_delete
                && matches!(self.selected, ParticleSelection::Anchor(_)))
        {
            self.delete_selection(ui);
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
            if !self.number_applicable(self.numbers[pos].0.field)
                || self.read_number(self.numbers[pos].0.field).is_none()
            {
                return Some(EffectAuthorDecision::Updated);
            }
            self.editing = Some(key);
            self.pre_edit_draft = self.draft.clone();
            return Some(EffectAuthorDecision::Updated);
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) {
            if self.editing != Some(key) {
                return Some(EffectAuthorDecision::Updated);
            }
            let commit = action.kind == UiActionKind::EditConfirmed;
            if commit {
                self.editing = None;
            }
            if let UiActionValue::Number(value) = action.value {
                let spec = &self.numbers[pos].0;
                let (min, max) = match spec.field {
                    NumField::Transform(field, _) => field.bounds(self.selected_collider()),
                    _ => (spec.min, spec.max),
                };
                if !value.is_finite()
                    || value < min
                    || value > max
                    || (spec.integer && value.fract() != 0.)
                {
                    self.message = Some("请输入范围内的有限数值".into());
                } else {
                    let field = spec.field;
                    match self.write_number(field, value) {
                        Ok(true) => self.mark_dirty_preview_only(),
                        Ok(false) => {}
                        Err(msg) => self.message = Some(msg),
                    }
                }
            }
            if commit {
                self.commit_edit_history();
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

        if action.source == self.model_animation.select {
            self.select_model_animation(value);
        } else if action.source == self.audio_looping
            && matches!(value, "loop" | "once")
            && let Some((_, looping)) = sound_parameters_mut(draft, &self.selected)
        {
            *looping = value == "loop";
            self.mark_dirty();
        } else if action.source == self.play_mode {
            draft.play_mode = if value == "once" {
                PlayMode::Once
            } else {
                PlayMode::Periodic
            };
            self.mark_dirty();
        } else if action.source == self.emit_anchor {
            if let (ParticleSelection::Emitter(ei), Ok(ai)) =
                (&self.selected, value.parse::<usize>())
                && let (Some(anchor_id), Some(e)) = (
                    draft.anchors.get(ai).map(|a| a.id.clone()),
                    draft.emitter_mut(*ei),
                )
            {
                e.anchor = anchor_id;
                self.mark_dirty();
            }
        } else if action.source == self.emit_motion {
            if let ParticleSelection::Emitter(ei) = &self.selected {
                let first_path = draft.paths.first().map(|p| p.id.clone());
                if let Some(e) = draft.emitter_mut(*ei) {
                    if value == "path" {
                        if let Some(pid) = first_path {
                            e.motion = Motion::Path {
                                path: pid,
                                radius: 0.15,
                            };
                            self.mark_dirty();
                        } else {
                            self.message =
                                Some("当前粒子资产没有路径，请先点击左侧「+路径」".into());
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
            if let (ParticleSelection::Emitter(ei), Ok(pi)) =
                (&self.selected, value.parse::<usize>())
                && let Some(pid) = draft.paths.get(pi).map(|p| p.id.clone())
                && let Some(e) = draft.emitter_mut(*ei)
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
        } else if action.source == self.path_segment {
            if let Ok(idx) = value.parse::<usize>()
                && self.path_edit
                && let ParticleSelection::Path(i) = self.selected
                && draft
                    .paths
                    .get(i)
                    .is_some_and(|p| p.curve.is_none() && idx < p.segments.len())
            {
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
                && let Some(e) = draft.emitter_mut(*ei)
            {
                e.output.texture = tid;
                self.mark_dirty();
            }
        } else if action.source == self.emit_blend {
            if let ParticleSelection::Emitter(ei) = &self.selected
                && let Some(e) = draft.emitter_mut(*ei)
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
            if let (ParticleSelection::Volume(vi), Ok(steps)) =
                (&self.selected, value.parse::<u32>())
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
            self.message = Some("请先确认或修正当前输入".into());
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
                    self.message = Some("正在确认特效参数…".into());
                    self.refresh(ui);
                    Some(EffectAuthorDecision::Apply(Box::new(request)))
                }
            }
        }
    }

    fn mark_dirty(&mut self) {
        if let (Some(history), Some(draft)) = (self.history.as_mut(), self.draft.as_ref()) {
            history.record_snapshot("编辑特效参数", draft.clone());
        }
        self.mark_dirty_preview_only();
    }

    fn mark_dirty_preview_only(&mut self) {
        self.dirty = self
            .baseline
            .as_ref()
            .zip(self.draft.as_ref())
            .is_some_and(|(b, d)| &b.definition != d);
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.option_generation = self.option_generation.wrapping_add(1);
    }

    fn commit_edit_history(&mut self) {
        let prev = self.pre_edit_draft.take();
        if let (Some(history), Some(draft)) = (self.history.as_mut(), self.draft.as_ref())
            && prev.as_ref().is_none_or(|p| p != draft)
        {
            history.record_snapshot("编辑特效参数", draft.clone());
        }
    }

    fn cancel_active_numeric_edit(&mut self) -> bool {
        let Some(prev) = self.pre_edit_draft.take() else {
            return false;
        };
        let changed = self.draft.as_ref().is_some_and(|d| d != &prev);
        self.draft = Some(prev);
        if changed {
            self.mark_dirty_preview_only();
        }
        changed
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
            self.submitted_pose.as_deref().or(self.draft.as_ref())?,
        ))
    }

    fn read_number(&self, field: NumField) -> Option<f64> {
        let d = self.draft.as_ref()?;
        match field {
            NumField::Transform(field, axis) => field.read(&self.object_transform()?, d, axis),
            NumField::Fluid(key) => key.read(d, &self.selected),
            NumField::FireRamp(key) => key.read(d, &self.selected),
            NumField::FirePath(key) => key.read(d, &self.selected),
            NumField::Fire(key, axis) => key.read(d, &self.selected, axis),
            NumField::DurationTicks => Some(f64::from(d.duration_ticks)),
            NumField::AudioVolume => Some(f64::from(self.selected_sound()?.volume) * 100.),
            NumField::Seed => Some(f64::from(d.seed)),
            NumField::Wind(axis) => Some(f64::from(d.wind.0[axis])),
            NumField::EmitWinStart
            | NumField::EmitWinEnd
            | NumField::EmitRate
            | NumField::Restitution
            | NumField::Friction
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
            | NumField::OutputIntensity
            | NumField::UvScrollU
            | NumField::UvScrollV
            | NumField::FbCols
            | NumField::FbRows
            | NumField::FbCount => {
                let ParticleSelection::Emitter(ei) = self.selected else {
                    return None;
                };
                let e = d.emitter(ei)?;
                match field {
                    NumField::EmitWinStart => Some(f64::from(e.window[0])),
                    NumField::EmitWinEnd => Some(f64::from(e.window[1])),
                    NumField::EmitRate => Some(f64::from(e.rate_per_second)),
                    NumField::Restitution => Some(e.collision.restitution),
                    NumField::Friction => Some(e.collision.friction),
                    NumField::EmitLifeMin => Some(f64::from(e.lifetime_ticks[0])),
                    NumField::EmitLifeMax => Some(f64::from(e.lifetime_ticks[1])),
                    NumField::EmitTx => Some(e.transform.translation[0]),
                    NumField::EmitTy => Some(e.transform.translation[1]),
                    NumField::EmitTz => Some(e.transform.translation[2]),
                    NumField::BurstTick => {
                        e.bursts.get(self.burst_index).map(|b| f64::from(b.tick))
                    }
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
                    NumField::OutputIntensity => Some(e.output.intensity),
                    NumField::UvScrollU => {
                        Some(e.output.uv.unwrap_or_default().scroll_per_second[0])
                    }
                    NumField::UvScrollV => {
                        Some(e.output.uv.unwrap_or_default().scroll_per_second[1])
                    }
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
                if !self.path_edit || p.curve.is_some() {
                    return None;
                }
                let seg = p.segments.get(self.path_seg_index)?;
                let (pt, axis) = path_field_coords(field)?;
                Some(seg[pt][axis])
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
        if !self.number_applicable(field) {
            return Ok(false);
        }
        let target = matches!(field, NumField::Transform(..))
            .then(|| self.object_transform())
            .flatten();
        let Some(d) = self.draft.as_mut() else {
            return Ok(false);
        };
        match field {
            NumField::Transform(field, axis) => {
                let Some(target) = target else {
                    return Ok(false);
                };
                field.write(&target, d, self.pre_edit_draft.as_ref(), axis, value)
            }
            NumField::Fluid(key) => key.write(d, &self.selected, value),
            NumField::FireRamp(key) => key.write(d, &self.selected, value),
            NumField::FirePath(key) => key.write(d, &self.selected, value),
            NumField::Fire(key, axis) => key.write(d, &self.selected, axis, value),
            NumField::DurationTicks => {
                d.duration_ticks = value as u32;
                Ok(true)
            }
            NumField::Wind(axis) => {
                d.wind.0[axis] = value as f32;
                Ok(true)
            }
            NumField::AudioVolume => {
                let Some((volume, _)) = sound_parameters_mut(d, &self.selected) else {
                    return Ok(false);
                };
                *volume = (value / 100.) as f32;
                Ok(true)
            }
            NumField::Seed => {
                d.seed = value as u32;
                Ok(true)
            }
            NumField::EmitWinStart
            | NumField::EmitWinEnd
            | NumField::EmitRate
            | NumField::Restitution
            | NumField::Friction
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
            | NumField::OutputIntensity
            | NumField::UvScrollU
            | NumField::UvScrollV
            | NumField::FbCols
            | NumField::FbRows
            | NumField::FbCount => {
                let ParticleSelection::Emitter(ei) = self.selected else {
                    return Ok(false);
                };
                let Some(e) = d.emitter_mut(ei) else {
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
                    NumField::Restitution | NumField::Friction => {
                        if !(0. ..=1.).contains(&value) {
                            return Err("碰撞系数应在 0 到 1 之间".into());
                        }
                        let slot = if field == NumField::Restitution {
                            &mut e.collision.restitution
                        } else {
                            &mut e.collision.friction
                        };
                        let changed = *slot != value;
                        *slot = value;
                        Ok(changed)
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
                let Some((pt, axis)) = path_field_coords(field) else {
                    return Ok(false);
                };
                if !self.path_edit || d.paths.get(pi).is_none_or(|p| p.curve.is_some()) {
                    return Ok(false);
                }
                ops::set_path_control_point(d, pi, self.path_seg_index, pt, axis, value)?;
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

    fn is_mounted(&self, scene: &eui::UiScene) -> bool {
        scene.with_widget(self.section_title, |_| ()).is_some()
    }

    pub fn sync_texture_preview(
        &self,
        ui: &mut DeclarativeUi,
        source: Option<eui::ExternalImageId>,
    ) {
        let scene = ui.runtime_mut().scene_mut();
        set_vis(scene, self.texture_row, source.is_some());
        if let Some(id) = source {
            scene.with_widget_mut_preserving_structure(self.texture_view, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::ExternalImage>()
                    .unwrap()
                    .set_image_id(id);
            });
        }
    }

    /// Reproject the current selection and access state when the host remounts this panel.
    pub fn refresh(&self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        if !self.is_mounted(scene) {
            return;
        }
        let enabled = self.is_writable();
        let opt_gen = self.option_generation;

        let is_global = matches!(self.selected, ParticleSelection::Global);
        let is_colliders = self.selected == ParticleSelection::ColliderFolder;
        set_vis(scene, self.collider_folder, is_colliders);
        if is_colliders {
            let can_add = enabled
                && self.draft.as_ref().is_some_and(|asset| {
                    asset.colliders.len() < cell_3d::effects::MAX_EFFECT_COLLIDERS
                });
            for id in self.collider_create {
                set_btn_enabled(scene, id, can_add);
            }
        }
        let is_folder = self.selected == ParticleSelection::ForceField;
        set_vis(scene, self.force_folder, is_folder);
        if is_folder {
            let can_add = enabled
                && self.draft.as_ref().is_some_and(|asset| {
                    asset.force_fields.len() < cell_3d::effects::MAX_EFFECT_FORCES
                });
            for id in self.force_create {
                set_btn_enabled(scene, id, can_add);
            }
        }
        let is_emitter = matches!(self.selected, ParticleSelection::Emitter(_));
        let is_path = matches!(self.selected, ParticleSelection::Path(_));
        let is_anchor = matches!(self.selected, ParticleSelection::Anchor(_));
        let is_surface = matches!(self.selected, ParticleSelection::Surface(_));
        let is_volume = matches!(self.selected, ParticleSelection::Volume(_));
        let is_info = matches!(self.selected, ParticleSelection::Resource(_));
        let sound = self.selected_sound();
        let transform = self.object_transform();
        let collider = transform
            .as_ref()
            .zip(self.draft.as_ref())
            .is_some_and(|(target, asset)| target.is_collider(asset));

        for (id, visible) in [
            (
                self.blueprint_jump_row,
                self.blueprint_override_note.is_some(),
            ),
            (self.global_section, is_global),
            (self.audio_section, sound.is_some()),
            (self.emitter_section, is_emitter),
            (self.path_section, is_path),
            (self.anchor_section, is_anchor),
            (self.surface_section, is_surface),
            (self.volume_section, is_volume),
            (self.transform_section, transform.is_some()),
            (self.info_section, is_info),
        ] {
            set_vis(scene, id, visible);
        }

        self.refresh_model_animation(scene);
        let system_title = self.systems.refresh(scene, self);
        let title = match (&self.selected, &self.draft) {
            (
                ParticleSelection::System(_)
                | ParticleSelection::FireObject(_, _)
                | ParticleSelection::Force(_)
                | ParticleSelection::Collider(_),
                _,
            ) => system_title,
            (ParticleSelection::FluidBaffle(_), _) => "矩形挡板".into(),
            (ParticleSelection::ColliderFolder, Some(asset)) => format!(
                "碰撞体 · {} / {}",
                asset.colliders.len(),
                cell_3d::effects::MAX_EFFECT_COLLIDERS
            ),
            (ParticleSelection::ForceField, Some(asset)) => format!(
                "力场 · {} / {}",
                asset.force_fields.len(),
                cell_3d::effects::MAX_EFFECT_FORCES
            ),
            (ParticleSelection::AudioTrack(_), _) => sound
                .as_ref()
                .filter(|s| !s.name.is_empty())
                .map_or_else(|| "音轨".into(), |s| format!("音轨 · {}", s.name)),
            (ParticleSelection::CurveFolder, _) => "曲线".into(),
            (ParticleSelection::Global, Some(d)) => format!("全局设置 · {}", d.name),
            (ParticleSelection::Emitter(i), Some(d)) => {
                d.emitter(*i).map_or("粒子发射器".into(), |e| {
                    super::hierarchy::emitter_name(d, &e.id)
                })
            }
            (ParticleSelection::Path(i), Some(d)) => d.paths.get(*i).map_or("路径".into(), |p| {
                format!(
                    "路径 · {}",
                    p.display_name.as_deref().unwrap_or(p.id.as_str())
                )
            }),
            (ParticleSelection::Anchor(i), Some(d)) => {
                d.anchors.get(*i).map_or("锚点".into(), |a| {
                    format!(
                        "锚点 · {}",
                        a.display_name.as_deref().unwrap_or(a.id.as_str())
                    )
                })
            }
            (ParticleSelection::Surface(i), Some(d)) => {
                d.surfaces.get(*i).map_or("表面层".into(), |s| {
                    format!(
                        "表面 · {}",
                        s.display_name.as_deref().unwrap_or(s.id.as_str())
                    )
                })
            }
            (ParticleSelection::Volume(i), Some(d)) => {
                d.volumes.get(*i).map_or("体积层".into(), |v| {
                    format!(
                        "体积 · {}",
                        v.display_name.as_deref().unwrap_or(v.id.as_str())
                    )
                })
            }
            (ParticleSelection::Resource(i), Some(d)) => {
                d.resources.get(*i).map_or("资源槽".into(), |r| {
                    if transform.is_some() {
                        format!(
                            "参考模型 · {}",
                            r.display_name.as_deref().unwrap_or(r.id.as_str())
                        )
                    } else {
                        format!(
                            "资源 · {}",
                            r.display_name.as_deref().unwrap_or(r.id.as_str())
                        )
                    }
                })
            }
            _ => "特效属性".into(),
        };
        set_label(scene, self.section_title, &title);

        if let Some(d) = &self.draft {
            if let Some(sound) = sound {
                set_select(
                    scene,
                    self.audio_looping,
                    vec![
                        eui::SelectOption::new(format!("{opt_gen}:once"), "关闭"),
                        eui::SelectOption::new(format!("{opt_gen}:loop"), "开启"),
                    ],
                    Some(&format!(
                        "{opt_gen}:{}",
                        if sound.looping { "loop" } else { "once" }
                    )),
                    enabled,
                );
            }
            // Global select
            set_select(
                scene,
                self.play_mode,
                vec![
                    eui::SelectOption::new(
                        format!("{opt_gen}:periodic"),
                        "Periodic（周期无缝循环）",
                    ),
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
                && let Some(e) = d.emitter(ei)
            {
                set_btn_enabled(
                    scene,
                    self.emit_duplicate,
                    enabled && d.emitter_count() < cell_3d::effects::MAX_EFFECT_EMITTERS,
                );
                set_btn_enabled(scene, self.emit_delete, enabled);

                let anchor_opts: Vec<_> = d
                    .anchors
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            a.display_name.as_deref().unwrap_or(a.id.as_str()),
                        )
                    })
                    .collect();
                let anchor_val = d
                    .anchors
                    .iter()
                    .position(|a| a.id == e.anchor)
                    .map(|i| format!("{opt_gen}:{i}"));
                set_select(
                    scene,
                    self.emit_anchor,
                    anchor_opts,
                    anchor_val.as_deref(),
                    enabled,
                );

                let is_ballistic = matches!(e.motion, Motion::Ballistic { .. });
                set_vis(scene, self.ballistic_section, is_ballistic);
                set_vis(scene, self.path_motion_section, !is_ballistic);
                set_select(
                    scene,
                    self.emit_motion,
                    vec![
                        eui::SelectOption::new(
                            format!("{opt_gen}:ballistic"),
                            "Ballistic（弹道/锥形）",
                        ),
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
                    .map(|(i, p)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            p.display_name.as_deref().unwrap_or(p.id.as_str()),
                        )
                    })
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
                let burst_val =
                    (!e.bursts.is_empty()).then(|| format!("{opt_gen}:{}", self.burst_index));
                set_select(
                    scene,
                    self.emit_burst,
                    burst_opts,
                    burst_val.as_deref(),
                    enabled && !e.bursts.is_empty(),
                );
                set_btn_enabled(scene, self.burst_add, enabled && e.bursts.len() < 16);
                set_btn_enabled(scene, self.burst_remove, enabled && !e.bursts.is_empty());

                let tex_list: Vec<_> = d
                    .resources
                    .iter()
                    .filter(|r| r.kind == ResourceKind::Texture)
                    .collect();
                let tex_opts: Vec<_> = tex_list
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            r.display_name.as_deref().unwrap_or(r.id.as_str()),
                        )
                    })
                    .collect();
                let tex_val = tex_list
                    .iter()
                    .position(|r| r.id == e.output.texture)
                    .map(|i| format!("{opt_gen}:{i}"));
                set_select(
                    scene,
                    self.emit_texture,
                    tex_opts,
                    tex_val.as_deref(),
                    enabled,
                );

                set_select(
                    scene,
                    self.emit_blend,
                    vec![
                        eui::SelectOption::new(format!("{opt_gen}:alpha"), "Alpha（透明混合）"),
                        eui::SelectOption::new(
                            format!("{opt_gen}:additive"),
                            "Additive（叠加发光）",
                        ),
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
                scene.with_widget_mut_preserving_structure(self.path_mode, |w| {
                    let btn = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    btn.set_label(if self.path_edit {
                        "回到物体模式 · Tab"
                    } else {
                        "进入编辑模式 · Tab"
                    });
                    btn.set_enabled(enabled);
                });
                let hint = if !self.path_edit {
                    "物体模式 · 移动、旋转或缩放整条曲线".to_owned()
                } else if let Some(spline) = p.curve.as_ref().and_then(|c| c.splines.first()) {
                    let part = match self.path_point_index {
                        1 => "左柄",
                        2 => "右柄",
                        _ => "控制点",
                    };
                    let count = spline.point_count();
                    let action = if !spline.use_cyclic_u
                        && (self.path_seg_index == 0 || self.path_seg_index + 1 == count)
                    {
                        " · E 挤出"
                    } else {
                        ""
                    };
                    format!(
                        "{part} {} / {count} · G 移动{action}",
                        self.path_seg_index + 1
                    )
                } else {
                    "编辑模式 · 在视口选择控制点或手柄".to_owned()
                };
                set_label(scene, self.path_hint, &hint);
                set_vis(
                    scene,
                    self.legacy_path_controls,
                    self.path_edit && p.curve.is_none(),
                );
                let total_points: usize = d.paths.iter().map(|path| path.segments.len() * 4).sum();
                let seg_opts: Vec<_> = (0..p.segments.len())
                    .map(|i| {
                        eui::SelectOption::new(format!("{opt_gen}:{i}"), format!("第 {} 段", i + 1))
                    })
                    .collect();
                let seg_val = Some(format!(
                    "{opt_gen}:{}",
                    self.path_seg_index.min(p.segments.len().saturating_sub(1))
                ));
                set_select(
                    scene,
                    self.path_segment,
                    seg_opts,
                    seg_val.as_deref(),
                    enabled,
                );
                set_btn_enabled(
                    scene,
                    self.path_seg_add,
                    enabled && p.segments.len() < 16 && total_points + 4 <= 256,
                );
                set_btn_enabled(scene, self.path_seg_remove, enabled && p.segments.len() > 1);
                scene.with_widget_mut_preserving_structure(self.path_render, |w| {
                    if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                        btn.set_enabled(enabled);
                        btn.set_label(if p.render.is_some() {
                            "移除 Render 组件"
                        } else {
                            "添加 Render 组件"
                        });
                    }
                });
                scene.with_widget_mut_preserving_structure(self.path_delete, |w| {
                    let btn = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    btn.set_label(if self.path_edit {
                        "删除控制点"
                    } else {
                        "删除曲线"
                    });
                    btn.set_enabled(
                        enabled
                            && (!self.path_edit
                                || p.curve
                                    .as_ref()
                                    .and_then(|c| c.splines.first())
                                    .is_some_and(|s| s.point_count() > 2)),
                    );
                });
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
                        eui::SelectOption::new(
                            format!("{opt_gen}:{i}"),
                            format!("{:.1}%", k.u * 100.),
                        )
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
                    &format!(
                        "资源槽：{}\n类型：{:?}{}",
                        r.display_name.as_deref().unwrap_or(r.id.as_str()),
                        r.kind,
                        if transform.is_some() {
                            "\n变换仅影响参考模型在特效视口中的摆放。"
                        } else {
                            ""
                        }
                    ),
                );
            }
        }

        // 只投影当前系统的字段，避免每次实时预览都触碰另一套隐藏控件。
        let fluid = fluid_fields::selection(&self.selected)
            .and_then(|i| self.draft.as_ref()?.systems.get(i)?.fluid())
            .is_some();
        let fire = matches!(
            self.selected,
            ParticleSelection::Force(_) | ParticleSelection::Collider(_)
        ) || self
            .selected
            .fire_indices()
            .and_then(|(i, _)| self.draft.as_ref()?.systems.get(i)?.fire())
            .is_some();
        let palette = scene.theme().palette;
        for (spec, id) in &self.numbers {
            let visible = match spec.field {
                NumField::Transform(..) => transform.is_some(),
                NumField::Fire(..) | NumField::FirePath(_) | NumField::FireRamp(_) => fire,
                NumField::Fluid(_) => fluid,
                NumField::DurationTicks | NumField::Seed | NumField::Wind(_) => is_global,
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
                | NumField::PathP3Z => is_path,
                NumField::SurfWinStart
                | NumField::SurfWinEnd
                | NumField::SurfIntensity
                | NumField::SurfQuadW
                | NumField::SurfQuadH => is_surface,
                NumField::VolExtinction
                | NumField::VolDensity
                | NumField::VolNoiseScale
                | NumField::VolFlowFreq
                | NumField::VolRed
                | NumField::VolGreen
                | NumField::VolBlue
                | NumField::VolSmoke
                | NumField::VolSoot
                | NumField::VolBillow => is_volume,
                _ => is_emitter,
            };
            if !visible {
                continue;
            }
            let val = self.read_number(spec.field);
            scene.with_widget_mut_preserving_structure(*id, |w| {
                let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                let prefix = match input.prefix() {
                    "X" | "R" => Some(palette.danger),
                    "Y" | "G" => Some(palette.success),
                    "Z" | "B" => Some(palette.accent),
                    "" => None,
                    _ => Some(palette.muted),
                };
                if let Some(color) = prefix {
                    input.set_prefix_color(color);
                }
                if !input.has_unconfirmed_edit() {
                    if let NumField::Transform(field, _) = spec.field {
                        let (min, max) = field.bounds(collider);
                        input.set_bounds(Some(min), Some(max));
                    }
                    input.set_value(val.unwrap_or(0.));
                }
                input.set_enabled(enabled && val.is_some() && self.number_applicable(spec.field));
            });
        }

        let validation_err = self
            .draft
            .as_ref()
            .and_then(|d| d.validate().err())
            .map(|e| e.to_string());
        set_vis(
            scene,
            self.recovery_section,
            self.source_error.is_some() || self.unknown,
        );
        set_btn_enabled(scene, self.retry, !self.pending && !self.unknown);
        set_btn_enabled(scene, self.verify, !self.pending && self.unknown);

        let message = self
            .message
            .as_deref()
            .or(validation_err.as_deref())
            .or(self.source_error.as_deref())
            .or(self.blueprint_override_note.as_deref())
            .unwrap_or(if self.baseline.is_none() {
                "正在读取特效作者状态…"
            } else if self.dirty {
                "本地草稿预览中（尚未应用）"
            } else {
                "当前特效作者参数 · 已同步"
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

// ── UI Inspector 风格构建辅助（与 eui_components::inspector / frontend/ui/ui/inspector* 保持一致）──

const INSPECTOR_LABEL_WIDTH: f32 = 74.;
const INSPECTOR_ROW_HEIGHT: f32 = 32.;

fn inspector_vbox() -> eui::VBox {
    let mut v = eui::VBox::new();
    v.set_padding(Vec2::ZERO);
    v.set_spacing(0.);
    v
}

fn push_stretch(parent: &mut eui::VBox, child: WidgetRef) {
    parent
        .add_child_with_slot(
            child,
            LinearSlot {
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("inspector row supports exact layout");
}

fn inspector_title_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|theme, s| {
        s.font_size = 12.;
        s.text_color = theme.palette.muted;
        s.padding = Vec2::ZERO;
    });
    label
}

fn inspector_note_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|theme, s| {
        s.font_size = 10.;
        s.text_color = theme.palette.muted;
        s.padding = Vec2::ZERO;
    });
    label
}

fn inspector_row_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|_, s| {
        s.font_size = 12.;
        s.padding = Vec2::ZERO;
    });
    label
}

fn inspector_collapse() -> eui::Collapse {
    let mut collapse = eui::Collapse::new();
    collapse.set_bordered(false);
    collapse.set_theme_style(|theme, s| {
        s.min_width = 0.;
        s.header_height = 30.;
        s.header_padding = Vec2::new(10., 6.);
        s.body_padding = Vec2::ZERO;
        s.font_size = 12.;
        s.arrow_size = 10.;
        s.arrow_stroke_width = 1.;
        s.arrow_gap = 8.;
        s.corner_radii = CornerRadii::same(0.);
        s.border_width = 0.;
        s.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        s.header_background = theme.palette.field;
        s.header_hover_background = theme.palette.elevated;
        s.body_background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        s.text_color = theme.palette.text;
    });
    collapse
}

fn number_style<const COMPACT: bool>(_: &eui::Theme, style: &mut eui::InputNumberStyle) {
    style.size = Vec2::new(0., 24.);
    style.font_size = 12.;
    style.padding = if COMPACT {
        Vec2::splat(3.)
    } else {
        Vec2::new(5., 3.)
    };
    style.spinner_width = if COMPACT { 12. } else { 22. };
    style.corner_radii = CornerRadii::same(2.);
}

fn inspector_number_widget(
    spec: &FieldSpec,
    prefix: Option<&str>,
    suffix: Option<&str>,
) -> eui::InputNumber {
    let mut input = eui::InputNumber::new();
    input.set_bounds(Some(spec.min), Some(spec.max));
    input.set_step(spec.step);
    input.set_format(if spec.integer { "#" } else { "#.###" });
    input.set_drag_to_adjust(true);
    if let Some(prefix) = prefix {
        input.set_prefix(prefix);
    }
    if let Some(suf) = suffix {
        input.set_suffix(suf);
    }
    if matches!(
        spec.field,
        NumField::Fluid(FluidField::Color(_) | FluidField::Absorption(_))
    ) {
        // 三列 RGB 在默认属性栏中要能显示 0.018。保留拖动和键入，不为悬浮箭头占位。
        input.set_theme_style(|theme, style| {
            number_style::<true>(theme, style);
            style.spinner_width = 0.;
        });
    } else if prefix.is_some() {
        input.set_theme_style(number_style::<true>);
    } else {
        input.set_theme_style(number_style::<false>);
    }
    input
}

fn inspector_select_widget() -> eui::Select {
    let mut select = eui::Select::new(vec![]);
    select.set_theme_style(|_, s| {
        s.size = Vec2::new(360., 24.);
        s.font_size = 12.;
        s.padding = Vec2::new(6., 0.);
        s.action_width = 22.;
        s.border_width = 1.;
        s.corner_radii = CornerRadii::same(2.);
        s.option_height = 26.;
    });
    select
}

fn inspector_button_widget(label: &str) -> eui::Button {
    let mut btn = eui::Button::new(label);
    btn.set_theme_style(|_, s| {
        s.min_size = Vec2::new(0., 24.);
        s.padding = Vec2::new(8., 2.);
        s.font_size = 12.;
        s.border_width = 1.;
        s.corner_radii = CornerRadii::same(3.);
    });
    btn
}

fn push_inspector_row(parent: &mut eui::VBox, caption_text: &str, mut editor: WidgetRef) {
    let mut caption = eui::SizeBox::new();
    caption.set_width(Some(INSPECTOR_LABEL_WIDTH));
    caption.set_padding(Vec2::ZERO);
    caption.set_child(Box::new(inspector_row_label(caption_text)));

    let mut line = eui::HBox::new();
    line.set_padding(Vec2::new(12., 3.));
    line.set_spacing(6.);
    line.add_child_with_slot(
        Box::new(caption),
        LinearSlot {
            cross_align: Align::Center,
            ..Default::default()
        },
    )
    .expect("caption slot");

    if editor.layout_support() == LayoutSupport::LegacyIntrinsic {
        let mut holder = eui::SizeBox::new();
        holder.set_padding(Vec2::ZERO);
        holder.set_child(editor);
        editor = Box::new(holder);
    }
    line.add_child_with_slot(
        editor,
        LinearSlot {
            grow: 1.,
            cross_align: Align::Stretch,
            ..Default::default()
        },
    )
    .expect("editor slot");

    let mut row = eui::SizeBox::new().with_child(line);
    row.set_height(Some(INSPECTOR_ROW_HEIGHT));
    row.set_padding(Vec2::ZERO);
    push_stretch(parent, Box::new(row));
}

fn add_select_row(parent: &mut eui::VBox, label: &str) -> WidgetId {
    let select = inspector_select_widget();
    let id = select.id();
    push_inspector_row(parent, label, Box::new(select));
    id
}

fn add_checkbox_row(parent: &mut eui::VBox, label: &str) -> WidgetId {
    let mut cb = eui::Checkbox::new("");
    cb.set_theme_style(|_, s| {
        s.padding = Vec2::ZERO;
        s.box_size = Vec2::splat(16.);
        s.min_size = Vec2::splat(18.);
    });
    let id = cb.id();
    let mut holder = eui::HBox::new();
    holder.set_padding(Vec2::ZERO);
    holder.set_spacing(0.);
    holder
        .add_child_with_slot(
            Box::new(cb),
            LinearSlot {
                cross_align: Align::Center,
                ..Default::default()
            },
        )
        .expect("checkbox slot");
    push_inspector_row(parent, label, Box::new(holder));
    id
}

fn add_num_row(
    parent: &mut eui::VBox,
    numbers: &mut Vec<(FieldSpec, WidgetId)>,
    label: &str,
    spec: FieldSpec,
    suffix: Option<&str>,
) -> WidgetId {
    let input = inspector_number_widget(&spec, None, suffix);
    let id = input.id();
    numbers.push((spec, id));
    push_inspector_row(parent, label, Box::new(input));
    id
}

fn add_pair_row(
    parent: &mut eui::VBox,
    numbers: &mut Vec<(FieldSpec, WidgetId)>,
    label: &str,
    (prefix_a, spec_a): (&str, FieldSpec),
    (prefix_b, spec_b): (&str, FieldSpec),
) {
    let mut hbox = eui::HBox::new();
    hbox.set_padding(Vec2::ZERO);
    hbox.set_spacing(6.);
    for (prefix, spec) in [(prefix_a, spec_a), (prefix_b, spec_b)] {
        let input = inspector_number_widget(&spec, Some(prefix), None);
        let id = input.id();
        numbers.push((spec, id));
        hbox.add_child_with_slot(
            Box::new(input),
            LinearSlot {
                grow: 1.,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("pair input slot");
    }
    push_inspector_row(parent, label, Box::new(hbox));
}

fn add_triple_row(
    parent: &mut eui::VBox,
    numbers: &mut Vec<(FieldSpec, WidgetId)>,
    label: &str,
    fields: [(&str, FieldSpec); 3],
) {
    let mut hbox = eui::HBox::new();
    hbox.set_padding(Vec2::ZERO);
    hbox.set_spacing(4.);
    for (prefix, spec) in fields {
        let input = inspector_number_widget(&spec, Some(prefix), None);
        let id = input.id();
        numbers.push((spec, id));
        hbox.add_child_with_slot(
            Box::new(input),
            LinearSlot {
                grow: 1.,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("triple input slot");
    }
    push_inspector_row(parent, label, Box::new(hbox));
}

fn add_xyz_row(
    parent: &mut eui::VBox,
    numbers: &mut Vec<(FieldSpec, WidgetId)>,
    label: &str,
    x: FieldSpec,
    y: FieldSpec,
    z: FieldSpec,
) {
    add_triple_row(parent, numbers, label, [("X", x), ("Y", y), ("Z", z)]);
}

fn add_rgb_row(
    parent: &mut eui::VBox,
    numbers: &mut Vec<(FieldSpec, WidgetId)>,
    label: &str,
    r: FieldSpec,
    g: FieldSpec,
    b: FieldSpec,
) {
    add_triple_row(parent, numbers, label, [("R", r), ("G", g), ("B", b)]);
}

fn add_action_row<const N: usize>(parent: &mut eui::VBox, labels: [&str; N]) -> [WidgetId; N] {
    let mut hbox = eui::HBox::new();
    hbox.set_padding(Vec2::new(12., 4.));
    hbox.set_spacing(6.);
    let ids = labels.map(|label| {
        let btn = inspector_button_widget(label);
        let id = btn.id();
        hbox.add_child_with_slot(
            Box::new(btn),
            LinearSlot {
                grow: 1.,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("action button slot");
        id
    });
    push_stretch(parent, Box::new(hbox));
    ids
}

fn add_note_row(parent: &mut eui::VBox, text: &str) {
    let mut hbox = eui::HBox::new();
    hbox.set_padding(Vec2::new(12., 3.));
    hbox.set_spacing(0.);
    hbox.push(inspector_note_label(text));
    push_stretch(parent, Box::new(hbox));
}

fn push_vis(parent: &mut eui::VBox, child: WidgetRef, visible: bool) -> WidgetId {
    let mut vis = eui::Visibility::new(if visible {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    });
    vis.set_child(child);
    let id = vis.id();
    push_stretch(parent, Box::new(vis));
    id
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
