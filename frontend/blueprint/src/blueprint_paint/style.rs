//! 节点库、画布、层级和属性面板共用的颜色与图标。
use blueprint_editor::{NodeTemplate, PinType};
use math::Color32;

pub(super) fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0., 1.);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 通配和指向同一库定义的别名不涉及值转换。
pub(crate) fn is_implicit_conversion(from: PinType, to: PinType) -> bool {
    from != to && from != PinType::Any && to != PinType::Any && to.accepts(from)
}

/// 不持有 Theme 的旧绘制入口默认使用深色。当前画布使用 CanvasColors::pin。
pub fn pin_color(data_type: PinType) -> Color32 {
    crate::blueprint_theme::BlueprintTypePalette::dark().color(data_type)
}

/// 同一节点在节点库、画布、层级和属性面板使用同一流程符号。
pub(crate) fn flow_control_icon(template: NodeTemplate) -> Option<eui::IconRef> {
    use cell_icons::builtin::editor as icons;
    Some(match template {
        NodeTemplate::SwitchOnInt => icons::SWITCH_ON_INT,
        NodeTemplate::SwitchOnString => icons::SWITCH_ON_STRING,
        NodeTemplate::DoN => icons::DO_N,
        NodeTemplate::DoOnce => icons::DO_ONCE,
        NodeTemplate::FlipFlop => icons::FLIP_FLOP,
        NodeTemplate::ForLoop => icons::FOR_LOOP,
        NodeTemplate::ForLoopWithBreak => icons::FOR_LOOP_WITH_BREAK,
        NodeTemplate::Gate => icons::GATE,
        NodeTemplate::MultiGate => icons::MULTI_GATE,
        NodeTemplate::Sequence => icons::SEQUENCE,
        NodeTemplate::WhileLoop => icons::WHILE_LOOP,
        _ => return None,
    })
}

pub(crate) fn default_header_icon(template: NodeTemplate) -> Option<eui::IconRef> {
    use cell_icons::builtin::editor as icons;
    match template {
        NodeTemplate::BeginPlay => Some(icons::NODE),
        NodeTemplate::InputEvent => Some(icons::INPUT_KEYBOARD),
        NodeTemplate::Timeline => Some(icons::DELAY),
        NodeTemplate::MathExpression => Some(icons::MATH_EXPRESSION),
        _ => flow_control_icon(template),
    }
}

pub fn template_color(template: NodeTemplate, enabled: bool) -> Color32 {
    let color = template_tint(template, eui::ThemeMode::Dark);
    if enabled {
        color
    } else {
        Color32::from_rgb(
            (color.r() as f32 * 0.48) as u8,
            (color.g() as f32 * 0.48) as u8,
            (color.b() as f32 * 0.48) as u8,
        )
    }
}

/// 标题表示节点用途。浅色标题直接指定明亮底色，避免将深色标题与白色混合后偏灰。
pub(crate) fn template_tint(template: NodeTemplate, mode: eui::ThemeMode) -> Color32 {
    let (dark, light) = match template {
        NodeTemplate::ArrayMake
        | NodeTemplate::ArrayGet
        | NodeTemplate::ArraySet
        | NodeTemplate::StructMake
        | NodeTemplate::StructGet
        | NodeTemplate::StructSet
        | NodeTemplate::EnumConst
        | NodeTemplate::EnumIs => (0x38737F, 0xDDF1F6),
        NodeTemplate::BeginPlay | NodeTemplate::InputEvent => (0x79313C, 0xFFE0E4),
        NodeTemplate::Branch
        | NodeTemplate::ForEach
        | NodeTemplate::SwitchOnInt
        | NodeTemplate::SwitchOnString
        | NodeTemplate::DoN
        | NodeTemplate::DoOnce
        | NodeTemplate::FlipFlop
        | NodeTemplate::ForLoop
        | NodeTemplate::ForLoopWithBreak
        | NodeTemplate::Gate
        | NodeTemplate::MultiGate
        | NodeTemplate::Sequence
        | NodeTemplate::WhileLoop => (0x34475E, 0xDFEAFB),
        NodeTemplate::Boolean => (0x5E3639, 0xFBE6E9),
        NodeTemplate::Integer => (0x22666F, 0xD6F3F7),
        NodeTemplate::Float => (0x256F65, 0xD9F3EB),
        NodeTemplate::String | NodeTemplate::Text | NodeTemplate::Name => (0x58376B, 0xF3E4F9),
        NodeTemplate::Color => (0x234D83, 0xDDEBFF),
        NodeTemplate::Vector => (0x755520, 0xFFF0CA),
        NodeTemplate::Object => (0x2F4C81, 0xE3E8FF),
        NodeTemplate::Add | NodeTemplate::Multiply | NodeTemplate::MathExpression => {
            (0x25585F, 0xD9F0F2)
        }
        NodeTemplate::PrintString => (0x583D6A, 0xEDE3FA),
        NodeTemplate::Delay => (0x765225, 0xFFEDD3),
        NodeTemplate::Timeline => (0x854C1E, 0xFFE8CD),
        NodeTemplate::FormatText | NodeTemplate::Append => (0x35678A, 0xDCEFFE),
        NodeTemplate::GetLocal
        | NodeTemplate::SetLocal
        | NodeTemplate::GetVariable
        | NodeTemplate::SetVariable => (0x256F65, 0xD9F3EB),
        NodeTemplate::SelfValue | NodeTemplate::OwnerValue | NodeTemplate::GetBinding => {
            (0x2F4C81, 0xE3E8FF)
        }
        NodeTemplate::EventParameter | NodeTemplate::EmitEvent => (0x79313C, 0xFFE0E4),
        NodeTemplate::WaitEvent => (0x765225, 0xFFEDD3),
        NodeTemplate::FunctionEntry | NodeTemplate::Return => (0x543974, 0xEDE3FE),
        NodeTemplate::Yield => (0x34475E, 0xDFEAFB),
        NodeTemplate::Convert
        | NodeTemplate::Compare
        | NodeTemplate::Subtract
        | NodeTemplate::Divide
        | NodeTemplate::Not => (0x25585F, 0xD9F0F2),
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => {
            (0x35678A, 0xDCEFFE)
        }
        NodeTemplate::LibraryCall
        | NodeTemplate::CallFunction
        | NodeTemplate::CallTask
        | NodeTemplate::PublicCall => (0x583D6A, 0xEDE3FA),
        NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => (0x4A6441, 0xE2F3DA),
        NodeTemplate::SubscribePublicSignal => (0x7C3D4D, 0xFCE3EA),
    };
    Color32::from_argb(
        0xff00_0000
            | match mode {
                eui::ThemeMode::Dark => dark,
                eui::ThemeMode::Light => light,
            },
    )
}
