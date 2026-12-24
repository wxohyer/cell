//! CPU 低维状态机：弹簧 / 拖拽 / 进度时序。形变本身在 GPU 解析场里完成，
//! 这里只维护中心、速度、振幅、进度等少量有物理含义的状态。

use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    Jelly = 0,
    SoftDrag = 1,
    Rubberband = 2,
    CornerSuck = 3,
    PaperCrumple = 4,
    SwipeDissolve = 5,
    Dust = 6,
    Ash = 7,
    PaperCrumpleDemo = 8,
    CrumpleDissolve = 9,
}

/// 面板最多同时展示的参数行数（右侧面板可滚动）。
pub const MAX_PARAMS: usize = 16;

/// 一个可调参数的完整定义：面板显示中文标签与注释，
/// 复制 JSON 时用英文 key（贴回代码定版）。
#[derive(Clone, Copy, Debug)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub unit: &'static str,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub decimals: usize,
}

const fn param(
    key: &'static str,
    label: &'static str,
    note: &'static str,
    unit: &'static str,
    default: f32,
    min: f32,
    max: f32,
    decimals: usize,
) -> ParamDef {
    ParamDef {
        key,
        label,
        note,
        unit,
        default,
        min,
        max,
        decimals,
    }
}

impl Effect {
    pub const ALL: [Effect; 10] = [
        Effect::Jelly,
        Effect::SoftDrag,
        Effect::Rubberband,
        Effect::CornerSuck,
        Effect::PaperCrumple,
        Effect::SwipeDissolve,
        Effect::Dust,
        Effect::Ash,
        Effect::PaperCrumpleDemo,
        Effect::CrumpleDissolve,
    ];
    pub fn from_index(i: usize) -> Effect {
        Effect::ALL[i.min(9)]
    }
    pub fn name(self) -> &'static str {
        match self {
            Effect::Jelly => "果冻边缘 jelly",
            Effect::SoftDrag => "软体惯性 soft-drag",
            Effect::Rubberband => "节点画布回弹 rubberband",
            Effect::CornerSuck => "拽角吸入 corner-suck",
            Effect::PaperCrumple => "揉纸删除 paper-crumple",
            Effect::SwipeDissolve => "滑动消散 swipe-dissolve",
            Effect::Dust => "消解 dust",
            Effect::Ash => "灰飞烟灭 ash",
            Effect::PaperCrumpleDemo => "揉纸 demo 版 paper-crumple-demo",
            Effect::CrumpleDissolve => "揉团消解 crumple-dissolve",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Effect::Jelly => "拖动卡片 / 点击戳一下，边缘震颤",
            Effect::SoftDrag => "拖动甩出，松手滑行撞边回弹",
            Effect::Rubberband => "拖动画布越界，松手弹回",
            Effect::CornerSuck => "拖向垃圾桶松手，或空格触发吸入",
            Effect::PaperCrumple => "空格揉成纸团抛入垃圾桶",
            Effect::SwipeDissolve => "快速甩出卡片，或空格触发消散",
            Effect::Dust => "点击卡片或空格，化沙随风散去",
            Effect::Ash => "空格播放/暂停，, . 拖进度慢放倒放",
            Effect::PaperCrumpleDemo => "空格揉成纸团抛入垃圾桶（demo 布料原算法）",
            Effect::CrumpleDissolve => "空格原地揉成团，停顿一拍后消解消失",
        }
    }
    /// 全部可调参数：中文标签 + 注释上（面板），英文 key 进 JSON。
    pub fn params(self) -> &'static [ParamDef] {
        match self {
            Effect::Jelly => {
                const {
                    &[
                        param(
                            "elasticity",
                            "弹性刚度",
                            "边缘弹簧硬度，越大回弹越快、震颤越硬",
                            "",
                            170.0,
                            40.0,
                            420.0,
                            0,
                        ),
                        param(
                            "damping",
                            "阻尼比",
                            "越大振荡衰减越快；太小会抖很久",
                            "",
                            0.10,
                            0.02,
                            0.60,
                            2,
                        ),
                        param(
                            "edge_width",
                            "边缘波及宽度",
                            "震颤从边缘向卡片内部扩散的范围",
                            "px",
                            95.0,
                            30.0,
                            220.0,
                            0,
                        ),
                        param(
                            "poke",
                            "戳击强度",
                            "点击戳击与甩动松手时注入的冲量倍率",
                            "×",
                            1.0,
                            0.2,
                            2.5,
                            2,
                        ),
                        param(
                            "corner_radius",
                            "圆角半径比例",
                            "相对卡片短边的圆角大小，越大角越圆",
                            "",
                            0.12,
                            0.02,
                            0.30,
                            2,
                        ),
                        param(
                            "tangent_ripple",
                            "切向涟漪",
                            "沿边缘切向的微波，避免纯径向的机械感",
                            "×",
                            0.22,
                            0.0,
                            0.8,
                            2,
                        ),
                        param(
                            "shade_strength",
                            "明暗强度",
                            "波峰与波谷之间的亮度变化幅度",
                            "",
                            0.006,
                            0.0,
                            0.02,
                            3,
                        ),
                    ]
                }
            }
            Effect::SoftDrag => {
                const {
                    &[
                        param(
                            "elasticity",
                            "抓握弹簧刚度",
                            "拖动时卡片追赶指针的弹簧硬度",
                            "",
                            85.0,
                            25.0,
                            260.0,
                            0,
                        ),
                        param(
                            "damping",
                            "抓握阻尼比",
                            "越大追赶越稳，越小越容易 overshoot 晃动",
                            "",
                            0.52,
                            0.10,
                            1.20,
                            2,
                        ),
                        param(
                            "trail",
                            "抓握滞后",
                            "抓点附近跟随指针的延迟强度，软体感来源",
                            "×",
                            0.65,
                            0.0,
                            1.5,
                            2,
                        ),
                        param(
                            "bounce",
                            "撞边回弹系数",
                            "滑行撞到舞台边缘时保留的速度比例",
                            "",
                            0.72,
                            0.1,
                            0.95,
                            2,
                        ),
                        param(
                            "grab_radius",
                            "抓握影响半径",
                            "滞后形变以抓点为中心的影响范围",
                            "px",
                            190.0,
                            60.0,
                            420.0,
                            0,
                        ),
                        param(
                            "squash",
                            "速度挤压",
                            "高速移动时沿运动方向压扁、横向鼓出的程度",
                            "×",
                            1.0,
                            0.0,
                            2.5,
                            2,
                        ),
                        param(
                            "home_pull",
                            "回位拉力",
                            "松手滑行时被吸回舞台中心的强度",
                            "",
                            14.0,
                            0.0,
                            60.0,
                            0,
                        ),
                        param(
                            "glide_friction",
                            "滑行摩擦",
                            "松手后速度衰减快慢，越大停得越快",
                            "",
                            1.15,
                            0.0,
                            3.0,
                            2,
                        ),
                    ]
                }
            }
            Effect::Rubberband => {
                const {
                    &[
                        param(
                            "resistance",
                            "越界阻力上限",
                            "拖出边界后画布最大可视偏移，越界越拖越沉",
                            "px",
                            190.0,
                            60.0,
                            480.0,
                            0,
                        ),
                        param(
                            "elasticity",
                            "回弹弹簧刚度",
                            "松手后画布弹回原位的弹簧硬度",
                            "",
                            130.0,
                            40.0,
                            360.0,
                            0,
                        ),
                        param(
                            "border_bow",
                            "边框外鼓",
                            "越界时边框中点向外鼓出的强度",
                            "×",
                            1.0,
                            0.0,
                            2.0,
                            2,
                        ),
                        param(
                            "damping",
                            "回弹阻尼比",
                            "越大回弹越稳，越小来回晃动越多",
                            "",
                            0.62,
                            0.15,
                            1.20,
                            2,
                        ),
                        param(
                            "frame_width",
                            "边框线宽",
                            "画布外框描边粗细",
                            "px",
                            1.8,
                            0.5,
                            6.0,
                            1,
                        ),
                        param(
                            "link_width",
                            "连线线宽",
                            "节点之间贝塞尔连线的粗细",
                            "px",
                            1.6,
                            0.5,
                            6.0,
                            1,
                        ),
                        param(
                            "node_shadow",
                            "节点阴影",
                            "节点卡下方软阴影的浓淡",
                            "",
                            0.16,
                            0.0,
                            0.5,
                            2,
                        ),
                    ]
                }
            }
            Effect::CornerSuck => {
                const {
                    &[
                        param(
                            "duration",
                            "总时长",
                            "从开始吸入到完全进桶的整段时长",
                            "s",
                            0.95,
                            0.35,
                            2.2,
                            2,
                        ),
                        param(
                            "wrinkle",
                            "褶皱强度",
                            "吸入过程中卡片起皱的幅度",
                            "×",
                            1.0,
                            0.0,
                            2.2,
                            2,
                        ),
                        param(
                            "lift",
                            "抬升高度",
                            "吸入前半段卡片被抬起的高度",
                            "px",
                            85.0,
                            0.0,
                            220.0,
                            0,
                        ),
                        param(
                            "narrow",
                            "收窄程度",
                            "接近桶口时横向保留的宽度比例，越小越细",
                            "",
                            0.16,
                            0.02,
                            0.6,
                            2,
                        ),
                        param(
                            "wrinkle_freq",
                            "褶皱频率",
                            "褶皱噪声的细密程度，越大皱纹越碎",
                            "",
                            7.0,
                            2.0,
                            18.0,
                            1,
                        ),
                        param(
                            "mouth_offset",
                            "桶口高度偏移",
                            "吸入目标点高出垃圾桶中心的距离",
                            "px",
                            52.0,
                            0.0,
                            140.0,
                            0,
                        ),
                    ]
                }
            }
            Effect::PaperCrumple => {
                const {
                    &[
                        param(
                            "duration",
                            "总时长",
                            "揉皱加抛入垃圾桶的整段时长",
                            "s",
                            1.25,
                            0.5,
                            2.6,
                            2,
                        ),
                        param(
                            "wrinkle",
                            "褶皱强度",
                            "解析折痕位移的幅度",
                            "×",
                            1.0,
                            0.0,
                            2.2,
                            2,
                        ),
                        param(
                            "ball_size",
                            "纸团大小",
                            "揉成团后的相对尺寸",
                            "×",
                            0.24,
                            0.10,
                            0.45,
                            2,
                        ),
                        param(
                            "crumple_frac",
                            "揉皱阶段占比",
                            "前段揉皱、后段抛入的时间分配",
                            "",
                            0.55,
                            0.2,
                            0.85,
                            2,
                        ),
                        param(
                            "arc_height",
                            "抛物线高度",
                            "纸团飞向垃圾桶时弧线隆起的高度",
                            "px",
                            190.0,
                            0.0,
                            420.0,
                            0,
                        ),
                        param(
                            "spin",
                            "飞行翻滚",
                            "抛入过程中纸团旋转的总角度",
                            "rad",
                            5.2,
                            0.0,
                            14.0,
                            1,
                        ),
                        param(
                            "wrinkle_freq",
                            "折痕频率",
                            "折痕噪声的细密程度，越大折面越碎",
                            "",
                            6.5,
                            2.0,
                            16.0,
                            1,
                        ),
                    ]
                }
            }
            Effect::SwipeDissolve => {
                const {
                    &[
                        param(
                            "threshold",
                            "甩出速度阈值",
                            "松手速度超过此值才触发消散",
                            "px/s",
                            850.0,
                            300.0,
                            2200.0,
                            0,
                        ),
                        param(
                            "dissolve_speed",
                            "消散速度倍率",
                            "越大消散完成得越快",
                            "×",
                            1.0,
                            0.3,
                            2.5,
                            2,
                        ),
                        param(
                            "ember",
                            "余烬强度",
                            "消散前沿烧亮边缘的亮度",
                            "×",
                            1.0,
                            0.0,
                            2.5,
                            2,
                        ),
                        param(
                            "fly_decay",
                            "飞行衰减",
                            "甩出后飞行速度衰减快慢",
                            "",
                            1.6,
                            0.0,
                            4.0,
                            2,
                        ),
                        param(
                            "particle_size",
                            "颗粒大小",
                            "消散颗粒的半径",
                            "px",
                            2.6,
                            1.0,
                            7.0,
                            1,
                        ),
                        param(
                            "ember_sharpness",
                            "余烬锐度",
                            "越大余烬亮带越窄、越锐利",
                            "",
                            40.0,
                            8.0,
                            90.0,
                            0,
                        ),
                    ]
                }
            }
            Effect::Dust => {
                const {
                    &[
                        param(
                            "wind",
                            "风力",
                            "颗粒被风吹向右侧的速度",
                            "px/s",
                            170.0,
                            0.0,
                            460.0,
                            0,
                        ),
                        param(
                            "grain_size",
                            "颗粒大小",
                            "化沙颗粒的半径",
                            "px",
                            3.2,
                            1.2,
                            7.0,
                            1,
                        ),
                        param(
                            "duration",
                            "总时长",
                            "从开始化沙到完全散去的时长",
                            "s",
                            1.7,
                            0.6,
                            3.6,
                            2,
                        ),
                        param(
                            "rise",
                            "上升强度",
                            "颗粒出生后向上飘升的程度",
                            "×",
                            1.0,
                            0.0,
                            2.5,
                            2,
                        ),
                        param(
                            "ember",
                            "余烬强度",
                            "颗粒刚出生时带余烬色的程度",
                            "×",
                            1.0,
                            0.0,
                            2.0,
                            2,
                        ),
                        param(
                            "density",
                            "颗粒密度",
                            "参与消散的颗粒比例，越小越稀疏",
                            "",
                            1.0,
                            0.1,
                            1.0,
                            2,
                        ),
                    ]
                }
            }
            Effect::Ash => {
                const {
                    &[
                        param(
                            "wind",
                            "风力",
                            "灰烬被风吹向右侧的速度",
                            "px/s",
                            150.0,
                            0.0,
                            460.0,
                            0,
                        ),
                        param(
                            "density",
                            "颗粒密度",
                            "参与消散的颗粒比例，越小越稀疏",
                            "",
                            1.0,
                            0.25,
                            1.0,
                            2,
                        ),
                        param(
                            "duration",
                            "总时长",
                            "灰飞烟灭整段播放时长，可拖进度回放",
                            "s",
                            2.4,
                            0.8,
                            5.0,
                            2,
                        ),
                        param(
                            "grain_size",
                            "颗粒大小",
                            "灰烬颗粒的半径",
                            "px",
                            2.6,
                            1.0,
                            7.0,
                            1,
                        ),
                        param(
                            "rise",
                            "上升强度",
                            "灰烬向上飘升的程度",
                            "×",
                            1.0,
                            0.0,
                            2.5,
                            2,
                        ),
                        param(
                            "ember",
                            "余烬强度",
                            "颗粒刚出生时带余烬色的程度",
                            "×",
                            1.0,
                            0.0,
                            2.0,
                            2,
                        ),
                    ]
                }
            }
            // demo 布料：前四项为 demo DEF 原参数，其余把原常量/时序/网格/法线全放出
            Effect::PaperCrumpleDemo => {
                const {
                    &[
                        param(
                            "radius",
                            "纸团半径",
                            "揉团收拢的目标球半径，越小团得越紧",
                            "",
                            0.36,
                            0.15,
                            0.7,
                            2,
                        ),
                        param(
                            "amp",
                            "褶皱力度",
                            "噪声褶皱力的幅度，越大折痕越野",
                            "",
                            11.0,
                            0.0,
                            30.0,
                            1,
                        ),
                        param(
                            "pull",
                            "收拢拉力",
                            "把布料往球半径内拉的强度",
                            "",
                            0.16,
                            0.02,
                            0.6,
                            2,
                        ),
                        param(
                            "twist",
                            "扭转",
                            "揉团时的旋转扭力，可正可负",
                            "",
                            2.0,
                            -8.0,
                            8.0,
                            1,
                        ),
                        param(
                            "mesh_cols",
                            "网格密度",
                            "布料模拟列数（行数按卡面比例推导）；改动会重建网格并重放，越大折面越细、越吃性能",
                            "列",
                            64.0,
                            24.0,
                            128.0,
                            0,
                        ),
                        param(
                            "crumple_secs",
                            "揉皱时长",
                            "第一段：平整卡片揉成团的时长",
                            "s",
                            0.85,
                            0.3,
                            2.5,
                            2,
                        ),
                        param(
                            "pause_secs",
                            "停顿时长",
                            "第二段：成团后停顿一拍再飞的时长",
                            "s",
                            0.25,
                            0.0,
                            1.2,
                            2,
                        ),
                        param(
                            "fly_secs",
                            "飞行时长",
                            "第三段：纸团抛向垃圾桶的时长",
                            "s",
                            0.55,
                            0.2,
                            1.8,
                            2,
                        ),
                        param(
                            "settle_secs",
                            "沉降时长",
                            "第四段：入桶后下沉落定的时长",
                            "s",
                            0.7,
                            0.0,
                            1.8,
                            2,
                        ),
                        param(
                            "normal_smooth",
                            "法线柔和",
                            "0 为逐面硬法线（网格痕迹锐利），1 为插值平滑法线（折面过渡柔和）",
                            "",
                            0.78,
                            0.0,
                            1.0,
                            2,
                        ),
                        param(
                            "normal_radius",
                            "法线采样半径",
                            "计算顶点法线时取邻居的格数，越大明暗过渡越宽、越柔",
                            "格",
                            3.0,
                            1.0,
                            8.0,
                            0,
                        ),
                        param(
                            "light_wrap",
                            "光照包裹",
                            "让光绕到背光面，越大阴影越软、硬边越不明显",
                            "",
                            0.38,
                            0.0,
                            1.0,
                            2,
                        ),
                        param(
                            "bend",
                            "弯曲刚度",
                            "布料抗弯折的约束强度，越大折痕越圆润",
                            "",
                            0.12,
                            0.0,
                            0.6,
                            2,
                        ),
                        param(
                            "freq",
                            "褶皱频率",
                            "褶皱噪声的细密程度，越大折面越碎",
                            "",
                            3.5,
                            1.0,
                            9.0,
                            1,
                        ),
                        param(
                            "damping",
                            "布料阻尼",
                            "速度保留比例，越小运动衰减越快、越绵软",
                            "",
                            0.96,
                            0.80,
                            0.995,
                            3,
                        ),
                        param(
                            "arc_height",
                            "飞行弧高",
                            "纸团飞向垃圾桶时弧线隆起的高度",
                            "px",
                            150.0,
                            0.0,
                            360.0,
                            0,
                        ),
                    ]
                }
            }
            Effect::CrumpleDissolve => {
                const {
                    &[
                        param(
                            "radius",
                            "纸团半径",
                            "揉团收拢的目标球半径，越小团得越紧",
                            "",
                            0.36,
                            0.15,
                            0.7,
                            2,
                        ),
                        param(
                            "amp",
                            "褶皱力度",
                            "噪声褶皱力的幅度，越大折痕越野",
                            "",
                            11.0,
                            0.0,
                            30.0,
                            1,
                        ),
                        param(
                            "pull",
                            "收拢拉力",
                            "把布料往球半径内拉的强度",
                            "",
                            0.16,
                            0.02,
                            0.6,
                            2,
                        ),
                        param(
                            "twist",
                            "扭转",
                            "揉团时的旋转扭力，可正可负",
                            "",
                            2.0,
                            -8.0,
                            8.0,
                            1,
                        ),
                        param(
                            "mesh_cols",
                            "网格密度",
                            "布料模拟列数（行数按卡面比例推导）；改动会重建网格并重放，越大折面越细、越吃性能",
                            "列",
                            64.0,
                            24.0,
                            128.0,
                            0,
                        ),
                        param(
                            "crumple_secs",
                            "揉皱时长",
                            "第一段：原地把卡片揉成团的时长",
                            "s",
                            0.85,
                            0.3,
                            2.5,
                            2,
                        ),
                        param(
                            "pause_secs",
                            "停顿时长",
                            "第二段：成团后停顿一拍的时长",
                            "s",
                            0.35,
                            0.0,
                            1.2,
                            2,
                        ),
                        param(
                            "dissolve_secs",
                            "消解时长",
                            "第三段：纸团被余烬前沿啃食至完全消失的时长",
                            "s",
                            1.15,
                            0.3,
                            3.0,
                            2,
                        ),
                        param(
                            "rise_px",
                            "消解上浮高度",
                            "消解过程中纸团缓缓上浮的距离",
                            "px",
                            26.0,
                            0.0,
                            90.0,
                            0,
                        ),
                        param(
                            "normal_smooth",
                            "法线柔和",
                            "0 为逐面硬法线（网格痕迹锐利），1 为插值平滑法线（折面过渡柔和）",
                            "",
                            0.78,
                            0.0,
                            1.0,
                            2,
                        ),
                        param(
                            "normal_radius",
                            "法线采样半径",
                            "计算顶点法线时取邻居的格数，越大明暗过渡越宽、越柔",
                            "格",
                            3.0,
                            1.0,
                            8.0,
                            0,
                        ),
                        param(
                            "light_wrap",
                            "光照包裹",
                            "让光绕到背光面，越大阴影越软、硬边越不明显",
                            "",
                            0.38,
                            0.0,
                            1.0,
                            2,
                        ),
                        param(
                            "bend",
                            "弯曲刚度",
                            "布料抗弯折的约束强度，越大折痕越圆润",
                            "",
                            0.12,
                            0.0,
                            0.6,
                            2,
                        ),
                        param(
                            "freq",
                            "褶皱频率",
                            "褶皱噪声的细密程度，越大折面越碎",
                            "",
                            3.5,
                            1.0,
                            9.0,
                            1,
                        ),
                        param(
                            "damping",
                            "布料阻尼",
                            "速度保留比例，越小运动衰减越快、越绵软",
                            "",
                            0.96,
                            0.80,
                            0.995,
                            3,
                        ),
                        param(
                            "ember",
                            "余烬强度",
                            "消解前沿烧亮边缘的亮度",
                            "×",
                            1.0,
                            0.0,
                            2.5,
                            2,
                        ),
                    ]
                }
            }
        }
    }
    pub fn is_progress(self) -> bool {
        matches!(
            self,
            Effect::CornerSuck
                | Effect::PaperCrumple
                | Effect::SwipeDissolve
                | Effect::Dust
                | Effect::Ash
                | Effect::PaperCrumpleDemo
                | Effect::CrumpleDissolve
        )
    }
}

/// 揉纸总时长（demo 时序）：揉皱 0.85 + 停顿 0.25 + 飞行/沉降至
/// u = 1 + 0.7/0.55，即 t = 0.85 + 0.25 + 0.55 + 0.7 = 2.35s。
pub const CRUMPLE_TOTAL: f32 = 2.35;

/// 揉团消解时序：原地揉皱 0.85 + 成团停顿一拍 0.35 + 消解 1.15 = 2.35s
///（与 demo 版同总长，进度条/拖进度语义一致）。
pub const CRUMPLE_DISSOLVE_TOTAL: f32 = 2.35;
pub const CRUMPLE_DISSOLVE_START: f32 = 1.20; // 0.85 揉皱 + 0.35 停顿
pub const CRUMPLE_DISSOLVE_SECS: f32 = 1.15;

/// 消解阶段进度 0..1（揉皱/停顿期为 0，默认时序）。
pub fn crumple_dissolve_phase(progress: f32) -> f32 {
    crumple_dissolve_phase_with(
        progress,
        CRUMPLE_DISSOLVE_TOTAL,
        CRUMPLE_DISSOLVE_START,
        CRUMPLE_DISSOLVE_SECS,
    )
}

/// 消解阶段进度 0..1（分段时长可调版）。
pub fn crumple_dissolve_phase_with(progress: f32, total: f32, start: f32, secs: f32) -> f32 {
    ((progress * total - start) / secs.max(0.01)).clamp(0.0, 1.0)
}

/// iOS 式 rubberband：单调、有界（渐近 limit），小位移近似线性。
pub fn rubberband(x: f32, limit: f32) -> f32 {
    let l = limit.max(1.0);
    x / (1.0 + x.abs() / l)
}

/// 二阶弹簧一步积分（半隐式欧拉，子步由调用方保证 dt 小）。
pub fn spring_step(x: f32, v: f32, target: f32, k: f32, zeta: f32, dt: f32) -> (f32, f32) {
    let a = -k * (x - target) - 2.0 * zeta * k.sqrt() * v;
    let v = v + a * dt;
    (x + v * dt, v)
}

pub struct State {
    pub effect: Effect,
    pub time: f32,
    pub center: [f32; 2],
    pub home: [f32; 2],
    pub size: [f32; 2],
    pub vel: [f32; 2],
    pub amp: f32,
    pub amp_vel: f32,
    pub phase: f32,
    pub progress: f32,
    pub playing: bool,
    pub dark: bool,
    /// 0 = 程序化日落，1 = UI 卡片贴图，2 = 拖放图片
    pub art: f32,
    pub image_aspect: f32,
    pub grab_uv: [f32; 2],
    pub canvas_offset: [f32; 2],
    pub canvas_vel: [f32; 2],
    pub trash: [f32; 2],
    pub params: [f32; MAX_PARAMS],
    pub selected_param: usize,
    /// 揉纸布料噪声 seed（demo 每次 Delete 随机；一次触发内不变以便拖进度重放）
    pub crumple_seed: f32,
    pub crumple_generation: u32,
    dragging: bool,
    drag_start: [f32; 2],
    center_start: [f32; 2],
    down_pos: [f32; 2],
    down_time: f32,
    samples: VecDeque<(f32, [f32; 2])>,
    fly_vel: [f32; 2],
    drag_target: [f32; 2],
    finished_at: Option<f32>,
}

impl State {
    pub fn new(width: f32, height: f32) -> Self {
        let mut s = Self {
            effect: Effect::Jelly,
            time: 0.0,
            center: [0.0; 2],
            home: [0.0; 2],
            size: [520.0, 356.0],
            vel: [0.0; 2],
            amp: 0.0,
            amp_vel: 0.0,
            phase: 0.0,
            progress: 0.0,
            playing: false,
            dark: false,
            art: 0.0,
            image_aspect: 1.0,
            grab_uv: [0.5, 0.5],
            canvas_offset: [0.0; 2],
            canvas_vel: [0.0; 2],
            trash: [0.0; 2],
            params: [0.0; MAX_PARAMS],
            selected_param: 0,
            crumple_seed: 37.0,
            crumple_generation: 0,
            dragging: false,
            drag_start: [0.0; 2],
            center_start: [0.0; 2],
            down_pos: [0.0; 2],
            down_time: 0.0,
            samples: VecDeque::new(),
            fly_vel: [0.0; 2],
            drag_target: [0.0; 2],
            finished_at: None,
        };
        s.layout(width, height);
        s.switch(Effect::Jelly);
        s
    }

    pub fn layout(&mut self, width: f32, height: f32) {
        // 舞台局部坐标（EUI ImageViewport 区域）；按舞台缩放卡片但保持比例。
        let scale = (width / 900.0).min(height / 720.0).clamp(0.5, 1.6);
        self.size = [520.0 * scale, 356.0 * scale];
        self.home = [width * 0.5, height * 0.48];
        self.trash = [width - 105.0 * scale, height - 150.0 * scale];
        if !self.dragging && self.progress == 0.0 {
            self.center = self.home;
        }
    }

    pub fn switch(&mut self, effect: Effect) {
        self.effect = effect;
        self.center = self.home;
        self.vel = [0.0; 2];
        self.progress = 0.0;
        self.playing = false;
        self.canvas_offset = [0.0; 2];
        self.canvas_vel = [0.0; 2];
        self.dragging = false;
        self.finished_at = None;
        self.selected_param = 0;
        for (i, p) in self.params.iter_mut().enumerate() {
            *p = effect.params().get(i).map(|d| d.default).unwrap_or(0.0);
        }
        // 入场冲量：一进来就是活的。
        self.amp = 0.0;
        self.amp_vel = match effect {
            Effect::Jelly => 260.0,
            Effect::SoftDrag => 120.0,
            _ => 60.0,
        };
    }

    pub fn reset(&mut self) {
        let e = self.effect;
        self.switch(e);
    }

    pub fn adjust_param(&mut self, dir: f32) {
        let defs = self.effect.params();
        if self.selected_param >= defs.len() {
            return;
        }
        let (lo, hi) = (defs[self.selected_param].min, defs[self.selected_param].max);
        let step = (hi - lo) * 0.04 * dir;
        let v = &mut self.params[self.selected_param];
        *v = (*v + step).clamp(lo, hi);
    }

    pub fn param_norms(&self) -> [f32; MAX_PARAMS] {
        let mut out = [0.0; MAX_PARAMS];
        for (i, d) in self.effect.params().iter().enumerate() {
            out[i] = ((self.params[i] - d.min) / (d.max - d.min)).clamp(0.0, 1.0);
        }
        out
    }

    /// 揉纸 demo 版总时长 = 揉皱 + 停顿 + 飞行 + 沉降（各段可调）。
    pub fn crumple_total(&self) -> f32 {
        self.params[5] + self.params[6] + self.params[7] + self.params[8]
    }

    /// 揉团消解总时长 = 揉皱 + 停顿 + 消解（各段可调）。
    pub fn crumple_dissolve_total(&self) -> f32 {
        self.params[5] + self.params[6] + self.params[7]
    }

    /// 当前参数下的消解阶段进度 0..1。
    pub fn dissolve_phase(&self) -> f32 {
        crumple_dissolve_phase_with(
            self.progress,
            self.crumple_dissolve_total(),
            self.params[5] + self.params[6],
            self.params[7],
        )
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        if let Some(def) = self.effect.params().get(index) {
            // 网格密度取整列，避免滑杆小数导致频繁重建
            let value = if def.key == "mesh_cols" {
                value.round()
            } else {
                value
            };
            self.params[index] = value.clamp(def.min, def.max);
            self.selected_param = index;
            // 布料模拟类参数改动后从平整网格确定性重放到当前进度，
            // 否则已模拟步数不回退，调参看不到效果（法线/光照类纯绘制不重放）
            if matches!(
                self.effect,
                Effect::PaperCrumpleDemo | Effect::CrumpleDissolve
            ) && !matches!(index, 9 | 10 | 11 | 15)
            {
                self.crumple_generation = self.crumple_generation.wrapping_add(1);
            }
        }
    }

    pub fn scrub_to(&mut self, progress: f32) {
        if self.effect.is_progress() {
            self.playing = false;
            self.progress = progress.clamp(0.0, 1.0);
            self.finished_at = None;
        }
    }

    /// 参数 JSON（复制到剪贴板，定版后贴回代码）。
    pub fn params_json(&self) -> String {
        let mut out = format!("{{\"effect\":\"{}\"", self.effect.name());
        for (i, def) in self.effect.params().iter().enumerate() {
            out += &format!(",\"{}\":{:.4}", def.key, self.params[i]);
        }
        out + "}"
    }

    pub fn trigger(&mut self) {
        match self.effect {
            Effect::Jelly => self.amp_vel += 320.0 * self.params[3],
            Effect::SoftDrag => {
                self.vel = [520.0, -260.0];
            }
            Effect::Rubberband => {
                self.canvas_vel = [420.0, 240.0];
            }
            Effect::Ash => {
                if self.progress >= 1.0 {
                    self.progress = 0.0;
                }
                self.playing = !self.playing;
            }
            Effect::PaperCrumpleDemo | Effect::CrumpleDissolve => {
                if !self.playing {
                    // demo Delete：reset 平整网格 + 新随机 seed
                    self.progress = 0.0;
                    self.playing = true;
                    self.finished_at = None;
                    self.crumple_seed = 1.0 + (self.time * 12.9898).fract().abs() * 99.0;
                    self.crumple_generation = self.crumple_generation.wrapping_add(1);
                }
            }
            e if e.is_progress() => {
                if self.progress >= 1.0 || !self.playing {
                    if self.progress >= 1.0 {
                        self.center = self.home;
                    }
                    self.progress = 0.0;
                    self.playing = true;
                    self.finished_at = None;
                    if e == Effect::SwipeDissolve && self.fly_vel == [0.0; 2] {
                        self.fly_vel = [760.0, -180.0];
                    }
                }
            }
            _ => {}
        }
    }

    pub fn scrub(&mut self, delta: f32) {
        if self.effect.is_progress() {
            self.playing = false;
            self.progress = (self.progress + delta).clamp(0.0, 1.0);
            self.finished_at = None;
        }
    }

    fn inside_card(&self, p: [f32; 2]) -> bool {
        (p[0] - self.center[0]).abs() <= self.size[0] * 0.5
            && (p[1] - self.center[1]).abs() <= self.size[1] * 0.5
    }

    pub fn pointer_down(&mut self, p: [f32; 2]) {
        self.down_pos = p;
        self.down_time = self.time;
        self.samples.clear();
        self.samples.push_back((self.time, p));
        match self.effect {
            Effect::Rubberband => {
                self.dragging = true;
                self.drag_start = p;
                self.center_start = self.canvas_offset;
            }
            Effect::PaperCrumpleDemo | Effect::CrumpleDissolve => {}
            Effect::Dust if self.inside_card(p) && self.progress == 0.0 => {
                self.trigger();
            }
            _ if self.inside_card(p) && self.progress == 0.0 => {
                self.dragging = true;
                self.drag_start = p;
                self.center_start = self.center;
                self.grab_uv = [
                    ((p[0] - self.center[0]) / self.size[0] + 0.5).clamp(0.0, 1.0),
                    ((p[1] - self.center[1]) / self.size[1] + 0.5).clamp(0.0, 1.0),
                ];
                self.vel = [0.0; 2];
            }
            _ => {}
        }
    }

    pub fn pointer_move(&mut self, p: [f32; 2]) {
        self.samples.push_back((self.time, p));
        while let Some(&(t, _)) = self.samples.front() {
            if self.time - t > 0.09 {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        if !self.dragging {
            return;
        }
        let d = [p[0] - self.drag_start[0], p[1] - self.drag_start[1]];
        match self.effect {
            Effect::Rubberband => {
                let limit = self.params[0];
                self.canvas_offset = [
                    rubberband(self.center_start[0] + d[0], limit),
                    rubberband(self.center_start[1] + d[1], limit * 0.72),
                ];
            }
            Effect::SoftDrag => {
                // 期望中心 = 按下时中心 + 位移，实际中心由弹簧追赶（update 里）。
                self.drag_target = [self.center_start[0] + d[0], self.center_start[1] + d[1]];
            }
            _ => {
                self.center = [self.center_start[0] + d[0], self.center_start[1] + d[1]];
            }
        }
    }

    fn release_velocity(&self) -> [f32; 2] {
        if self.samples.len() < 2 {
            return [0.0; 2];
        }
        let (t0, p0) = *self.samples.front().unwrap();
        let (t1, p1) = *self.samples.back().unwrap();
        let dt = (t1 - t0).max(1.0 / 240.0);
        [(p1[0] - p0[0]) / dt, (p1[1] - p0[1]) / dt]
    }

    pub fn pointer_up(&mut self, p: [f32; 2]) {
        let was_dragging = self.dragging;
        self.dragging = false;
        let moved = ((p[0] - self.down_pos[0]).powi(2) + (p[1] - self.down_pos[1]).powi(2)).sqrt();
        let quick = self.time - self.down_time < 0.35;
        let v = self.release_velocity();
        match self.effect {
            Effect::Jelly => {
                if moved < 6.0 && quick && self.inside_card(p) {
                    // 戳击：冲量与戳点离中心距离相关，角部戳震得更明显。
                    let r =
                        ((self.grab_uv[0] - 0.5).powi(2) + (self.grab_uv[1] - 0.5).powi(2)).sqrt();
                    self.amp_vel += (240.0 + 420.0 * r) * self.params[3];
                } else if was_dragging {
                    self.amp_vel += (v[0].abs() + v[1].abs()) * 0.22 * self.params[3];
                    self.vel = [v[0] * 0.35, v[1] * 0.35];
                }
            }
            Effect::SoftDrag => {
                if was_dragging {
                    self.vel = v;
                }
            }
            Effect::Rubberband => {
                self.canvas_vel = [v[0] * 0.55, v[1] * 0.55];
            }
            Effect::CornerSuck => {
                let near_trash = ((self.center[0] - self.trash[0]).powi(2)
                    + (self.center[1] - self.trash[1]).powi(2))
                .sqrt()
                    < 300.0;
                if was_dragging && near_trash {
                    self.progress = 0.0;
                    self.playing = true;
                } else if was_dragging {
                    self.vel = [v[0] * 0.2, v[1] * 0.2];
                }
            }
            Effect::SwipeDissolve => {
                let speed = (v[0] * v[0] + v[1] * v[1]).sqrt();
                if was_dragging && speed > self.params[0] {
                    self.fly_vel = v;
                    self.progress = 0.0;
                    self.playing = true;
                } else if was_dragging {
                    self.vel = [v[0] * 0.25, v[1] * 0.25];
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 1.0 / 30.0);
        if dt == 0.0 {
            return;
        }
        self.time += dt;
        // 子步保证硬弹簧稳定
        let steps = 4;
        let h = dt / steps as f32;
        for _ in 0..steps {
            self.step(h);
        }
    }

    fn step(&mut self, dt: f32) {
        // 果冻振幅弹簧（所有特效共用入场震颤，参数按特效取）
        let (k, zeta) = match self.effect {
            Effect::Jelly => (self.params[0], self.params[1]),
            Effect::SoftDrag => (150.0, 0.18),
            _ => (170.0, 0.22),
        };
        let (amp, amp_vel) = spring_step(self.amp, self.amp_vel, 0.0, k, zeta, dt);
        self.amp = amp;
        self.amp_vel = amp_vel;
        self.phase += dt * (9.0 + k.sqrt() * 0.55);

        match self.effect {
            Effect::Jelly | Effect::CornerSuck | Effect::SwipeDissolve
                if !self.dragging && self.progress == 0.0 =>
            {
                // 松手后滑回 home（软）
                for i in 0..2 {
                    let (x, v) =
                        spring_step(self.center[i], self.vel[i], self.home[i], 42.0, 0.72, dt);
                    self.center[i] = x;
                    self.vel[i] = v;
                }
            }
            Effect::SoftDrag => {
                let target = if self.dragging {
                    self.drag_target
                } else {
                    self.home
                };
                if self.dragging {
                    for i in 0..2 {
                        let (x, v) = spring_step(
                            self.center[i],
                            self.vel[i],
                            target[i],
                            self.params[0],
                            self.params[1],
                            dt,
                        );
                        self.center[i] = x;
                        self.vel[i] = v;
                    }
                } else {
                    // 滑行 + 撞边回弹 + 弱回 home
                    for i in 0..2 {
                        self.vel[i] += (self.home[i] - self.center[i]) * self.params[6] * dt;
                        self.vel[i] *= (-self.params[7] * dt).exp();
                        self.center[i] += self.vel[i] * dt;
                    }
                    let min_x = 24.0 + self.size[0] * 0.5;
                    let max_x = self.home[0] * 2.0 - 24.0 - self.size[0] * 0.5;
                    let min_y = 30.0 + self.size[1] * 0.5;
                    let max_y = self.home[1] * 2.0 - 30.0 - self.size[1] * 0.5;
                    if self.center[0] < min_x {
                        self.center[0] = min_x;
                        self.vel[0] = self.vel[0].abs() * self.params[3];
                        self.amp_vel += 150.0;
                    }
                    if self.center[0] > max_x {
                        self.center[0] = max_x;
                        self.vel[0] = -self.vel[0].abs() * self.params[3];
                        self.amp_vel += 150.0;
                    }
                    if self.center[1] < min_y {
                        self.center[1] = min_y;
                        self.vel[1] = self.vel[1].abs() * self.params[3];
                        self.amp_vel += 150.0;
                    }
                    if self.center[1] > max_y.max(min_y + 1.0) {
                        self.center[1] = max_y.max(min_y + 1.0);
                        self.vel[1] = -self.vel[1].abs() * self.params[3];
                        self.amp_vel += 150.0;
                    }
                }
            }
            Effect::Rubberband if !self.dragging => {
                for i in 0..2 {
                    let (x, v) = spring_step(
                        self.canvas_offset[i],
                        self.canvas_vel[i],
                        0.0,
                        self.params[1],
                        self.params[3],
                        dt,
                    );
                    self.canvas_offset[i] = x;
                    self.canvas_vel[i] = v;
                }
            }
            _ => {}
        }

        if self.playing && self.effect.is_progress() {
            let duration = match self.effect {
                Effect::CornerSuck | Effect::PaperCrumple => self.params[0],
                Effect::PaperCrumpleDemo => self.crumple_total(),
                Effect::CrumpleDissolve => self.crumple_dissolve_total(),
                Effect::SwipeDissolve => 0.85 / self.params[1],
                Effect::Dust => self.params[2],
                Effect::Ash => self.params[2],
                _ => 1.0,
            };
            self.progress += dt / duration.max(0.05);
            if self.effect == Effect::SwipeDissolve {
                self.center[0] += self.fly_vel[0] * dt;
                self.center[1] += self.fly_vel[1] * dt;
                self.fly_vel[0] *= (-self.params[4] * dt).exp();
                self.fly_vel[1] *= (-self.params[4] * dt).exp();
                self.vel = self.fly_vel;
            }
            if self.progress >= 1.0 {
                self.progress = 1.0;
                self.playing = false;
                self.finished_at = Some(self.time);
                // demo 完成一轮后卡面日落/文档交替（拖放图片不交替）
                if matches!(
                    self.effect,
                    Effect::PaperCrumpleDemo | Effect::CrumpleDissolve
                ) && self.art < 1.5
                {
                    self.art = if self.art > 0.5 { 0.0 } else { 1.0 };
                }
            }
        }
        // 完成 1.4s 后自动复位，方便反复看（ash 保留终态供拖进度）
        if let Some(t) = self.finished_at {
            if self.effect != Effect::Ash && self.time - t > 1.4 {
                self.reset();
            }
        }
    }

    /// 离屏截图代表帧：每个特效停在最能说明问题的一瞬。
    pub fn preset(effect: Effect, width: f32, height: f32) -> Self {
        let mut s = Self::new(width, height);
        s.switch(effect);
        s.time = 1.25;
        match effect {
            Effect::Jelly => {
                s.amp = 27.0;
                s.phase = 2.1;
            }
            Effect::SoftDrag => {
                s.center = [s.home[0] + 90.0, s.home[1] - 36.0];
                s.vel = [640.0, -210.0];
                s.grab_uv = [0.72, 0.38];
                s.amp = 6.0;
            }
            Effect::Rubberband => {
                s.canvas_offset = [84.0, 40.0];
            }
            Effect::CornerSuck => s.progress = 0.46,
            Effect::PaperCrumple => s.progress = 0.38,
            // demo t=0.62s：揉皱中段，折痕已成形未收成团
            Effect::PaperCrumpleDemo => s.progress = 0.62 / CRUMPLE_TOTAL,
            // t=0.62s 揉皱中段（与 demo 版同代表帧时刻，便于对比）
            Effect::CrumpleDissolve => s.progress = 0.62 / CRUMPLE_DISSOLVE_TOTAL,
            Effect::SwipeDissolve => {
                s.progress = 0.38;
                s.center = [s.home[0] + 130.0, s.home[1] - 44.0];
                s.vel = [720.0, -160.0];
            }
            Effect::Dust => s.progress = 0.45,
            Effect::Ash => s.progress = 0.52,
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges() {
        let (mut x, mut v) = (100.0f32, 0.0f32);
        for _ in 0..1400 {
            let r = spring_step(x, v, 0.0, 170.0, 0.10, 1.0 / 240.0);
            x = r.0;
            v = r.1;
        }
        assert!(x.abs() < 1.0, "x={x}");
    }

    #[test]
    fn rubberband_monotonic_bounded() {
        let mut prev = f32::NEG_INFINITY;
        for i in -50..=50 {
            let y = rubberband(i as f32 * 40.0, 190.0);
            assert!(y > prev && y.abs() < 190.0);
            prev = y;
        }
        assert!((rubberband(10.0, 190.0) - 9.5).abs() < 0.1);
    }

    #[test]
    fn progress_completes_and_resets() {
        let mut s = State::new(1280.0, 800.0);
        s.switch(Effect::Dust);
        s.trigger();
        for _ in 0..400 {
            s.update(1.0 / 60.0);
        }
        // 完成并自动复位
        assert_eq!(s.progress, 0.0);
        assert!(!s.playing);
    }

    #[test]
    fn params_json_and_set_param_clamp() {
        let mut s = State::new(900.0, 720.0);
        s.set_param(0, 99999.0);
        assert_eq!(s.params[0], 420.0);
        let json = s.params_json();
        assert!(json.contains("\"elasticity\":420.0000"), "{json}");
    }

    #[test]
    fn crumple_demo_params_and_trigger() {
        let mut s = State::new(1280.0, 800.0);
        s.switch(Effect::PaperCrumpleDemo);
        // demo DEF 默认值
        assert_eq!(&s.params[..4], &[0.36, 11.0, 0.16, 2.0]);
        assert!((s.crumple_total() - CRUMPLE_TOTAL).abs() < 1e-6);
        let generation = s.crumple_generation;
        s.trigger();
        assert!(s.playing && s.progress == 0.0);
        assert_eq!(s.crumple_generation, generation.wrapping_add(1));
        // 总时长 2.35s 后完成并交替卡面
        for _ in 0..150 {
            s.update(1.0 / 60.0);
        }
        assert_eq!(s.progress, 1.0);
        assert_eq!(s.art, 1.0);
    }

    #[test]
    fn crumple_dissolve_timeline_and_trigger() {
        // 时序：揉皱+停顿期消解为 0，终点为 1，中点单调
        assert_eq!(crumple_dissolve_phase(0.85 / CRUMPLE_DISSOLVE_TOTAL), 0.0);
        assert_eq!(crumple_dissolve_phase(1.20 / CRUMPLE_DISSOLVE_TOTAL), 0.0);
        let mid = crumple_dissolve_phase(1.775 / CRUMPLE_DISSOLVE_TOTAL);
        assert!((mid - 0.5).abs() < 1e-6, "mid={mid}");
        assert!((crumple_dissolve_phase(1.0) - 1.0).abs() < 1e-6);
        let mut s = State::new(1280.0, 800.0);
        s.switch(Effect::CrumpleDissolve);
        // 参数复用 demo DEF
        assert_eq!(&s.params[..4], &[0.36, 11.0, 0.16, 2.0]);
        assert!((s.crumple_dissolve_total() - CRUMPLE_DISSOLVE_TOTAL).abs() < 1e-6);
        let generation = s.crumple_generation;
        s.trigger();
        assert!(s.playing && s.progress == 0.0);
        assert_eq!(s.crumple_generation, generation.wrapping_add(1));
        for _ in 0..170 {
            s.update(1.0 / 60.0);
        }
        assert_eq!(s.progress, 1.0);
        assert!(!s.playing);
    }

    #[test]
    fn all_params_have_chinese_label_and_note() {
        for effect in Effect::ALL {
            let defs = effect.params();
            assert!(!defs.is_empty() && defs.len() <= MAX_PARAMS, "{effect:?}");
            for d in defs {
                assert!(
                    d.label
                        .chars()
                        .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                    "{}",
                    d.key
                );
                assert!(d.note.chars().count() >= 6, "{}", d.key);
                assert!(
                    d.min < d.max && d.default >= d.min && d.default <= d.max,
                    "{}",
                    d.key
                );
            }
        }
        // 揉纸两版放出网格密度/分段时长/法线柔和
        for effect in [Effect::PaperCrumpleDemo, Effect::CrumpleDissolve] {
            let keys: Vec<_> = effect.params().iter().map(|d| d.key).collect();
            for key in [
                "mesh_cols",
                "crumple_secs",
                "pause_secs",
                "normal_smooth",
                "normal_radius",
                "light_wrap",
            ] {
                assert!(keys.contains(&key), "{effect:?} missing {key}");
            }
        }
    }

    #[test]
    fn crumple_segment_durations_are_adjustable() {
        let mut s = State::new(1280.0, 800.0);
        s.switch(Effect::CrumpleDissolve);
        s.set_param(5, 1.7); // 揉皱
        s.set_param(6, 0.0); // 停顿
        s.set_param(7, 2.3); // 消解
        assert!((s.crumple_dissolve_total() - 4.0).abs() < 1e-6);
        s.progress = 1.7 / 4.0;
        assert_eq!(s.dissolve_phase(), 0.0);
        s.progress = (1.7 + 1.15) / 4.0;
        assert!((s.dissolve_phase() - 0.5).abs() < 1e-6);
        // 网格密度取整列
        s.set_param(4, 71.6);
        assert_eq!(s.params[4], 72.0);
    }

    #[test]
    fn ash_scrub_is_deterministic_state() {
        let mut s = State::new(1280.0, 800.0);
        s.switch(Effect::Ash);
        s.scrub(0.5);
        assert!((s.progress - 0.5).abs() < 1e-6);
        s.scrub(-0.25);
        assert!((s.progress - 0.25).abs() < 1e-6);
    }
}
