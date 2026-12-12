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

/// 判定两个兼容引脚之间是否发生了具体类型的隐式转换（排除通配 `Any`）。
pub(crate) fn is_implicit_conversion(from: PinType, to: PinType) -> bool {
    from != to && !matches!(from, PinType::Any) && !matches!(to, PinType::Any)
}

pub fn pin_color(data_type: PinType) -> Color32 {
    match data_type {
        PinType::Flow => Color32::from_rgb(245, 245, 245),
        PinType::Boolean => Color32::from_rgb(176, 0, 16),
        PinType::Integer => Color32::from_rgb(0, 152, 170),
        PinType::Number => Color32::from_rgb(74, 174, 42),
        PinType::String => Color32::from_rgb(232, 0, 174),
        PinType::Text => Color32::from_rgb(214, 67, 160),
        PinType::Color => Color32::from_rgb(0, 111, 216),
        PinType::Name => Color32::from_rgb(198, 113, 255),
        PinType::Vector => Color32::from_rgb(225, 170, 41),
        PinType::Object => Color32::from_rgb(71, 126, 219),
        PinType::Any => Color32::from_rgb(82, 176, 230),
        PinType::Handle => Color32::from_rgb(166, 120, 226),
        PinType::Resource => Color32::from_rgb(220, 172, 87),
        PinType::Bytes => Color32::from_rgb(103, 197, 196),
        PinType::NamedType(_) | PinType::LibraryType { .. } => Color32::from_rgb(56, 184, 166),
        PinType::ImportedType { .. } | PinType::ImportedLibraryType { .. } => {
            Color32::from_rgb(111, 197, 185)
        }
    }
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
    let color = match template {
        NodeTemplate::ArrayMake
        | NodeTemplate::ArrayGet
        | NodeTemplate::ArraySet
        | NodeTemplate::StructMake
        | NodeTemplate::StructGet
        | NodeTemplate::StructSet
        | NodeTemplate::EnumConst
        | NodeTemplate::EnumIs => Color32::from_rgb(56, 115, 127),
        NodeTemplate::BeginPlay | NodeTemplate::InputEvent => Color32::from_rgb(121, 49, 60),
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
        | NodeTemplate::WhileLoop => Color32::from_rgb(52, 71, 94),
        NodeTemplate::Boolean => Color32::from_rgb(94, 54, 57),
        NodeTemplate::Integer => Color32::from_rgb(34, 102, 111),
        NodeTemplate::Float => Color32::from_rgb(37, 111, 101),
        NodeTemplate::String | NodeTemplate::Text | NodeTemplate::Name => {
            Color32::from_rgb(88, 55, 107)
        }
        NodeTemplate::Color => Color32::from_rgb(35, 77, 131),
        NodeTemplate::Vector => Color32::from_rgb(117, 85, 32),
        NodeTemplate::Object => Color32::from_rgb(47, 76, 129),
        NodeTemplate::Add | NodeTemplate::Multiply | NodeTemplate::MathExpression => {
            Color32::from_rgb(37, 88, 95)
        }
        NodeTemplate::PrintString => Color32::from_rgb(88, 61, 106),
        NodeTemplate::Delay => Color32::from_rgb(118, 82, 37),
        NodeTemplate::Timeline => Color32::from_rgb(133, 76, 30),
        NodeTemplate::FormatText | NodeTemplate::Append => Color32::from_rgb(53, 103, 138),
        NodeTemplate::GetLocal
        | NodeTemplate::SetLocal
        | NodeTemplate::GetVariable
        | NodeTemplate::SetVariable => Color32::from_rgb(37, 111, 101),
        NodeTemplate::SelfValue | NodeTemplate::OwnerValue | NodeTemplate::GetBinding => {
            Color32::from_rgb(47, 76, 129)
        }
        NodeTemplate::EventParameter | NodeTemplate::EmitEvent => Color32::from_rgb(121, 49, 60),
        NodeTemplate::WaitEvent => Color32::from_rgb(118, 82, 37),
        NodeTemplate::FunctionEntry | NodeTemplate::Return => Color32::from_rgb(84, 57, 116),
        NodeTemplate::Yield => Color32::from_rgb(52, 71, 94),
        NodeTemplate::Convert
        | NodeTemplate::Compare
        | NodeTemplate::Subtract
        | NodeTemplate::Divide
        | NodeTemplate::Not => Color32::from_rgb(37, 88, 95),
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => {
            Color32::from_rgb(53, 103, 138)
        }
        NodeTemplate::LibraryCall
        | NodeTemplate::CallFunction
        | NodeTemplate::CallTask
        | NodeTemplate::PublicCall => Color32::from_rgb(88, 61, 106),
        NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
            Color32::from_rgb(74, 100, 65)
        }
        NodeTemplate::SubscribePublicSignal => Color32::from_rgb(124, 61, 77),
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ue_pin_palette_keeps_data_types_visually_distinct() {
        let colors = [
            pin_color(PinType::Flow),
            pin_color(PinType::Boolean),
            pin_color(PinType::Integer),
            pin_color(PinType::Number),
            pin_color(PinType::String),
            pin_color(PinType::Text),
            pin_color(PinType::Color),
            pin_color(PinType::Name),
            pin_color(PinType::Vector),
            pin_color(PinType::Object),
        ];
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[..index].contains(color));
        }
        assert_eq!(pin_color(PinType::Flow), Color32::from_rgb(245, 245, 245));
        assert_eq!(pin_color(PinType::Boolean), Color32::from_rgb(176, 0, 16));
        assert_eq!(pin_color(PinType::Integer), Color32::from_rgb(0, 152, 170));
        assert_eq!(pin_color(PinType::Number), Color32::from_rgb(74, 174, 42));
        assert_eq!(pin_color(PinType::String), Color32::from_rgb(232, 0, 174));
        assert_eq!(pin_color(PinType::Text), Color32::from_rgb(214, 67, 160));
        assert_eq!(pin_color(PinType::Color), Color32::from_rgb(0, 111, 216));
        assert_eq!(pin_color(PinType::Name), Color32::from_rgb(198, 113, 255));
        assert_eq!(pin_color(PinType::Vector), Color32::from_rgb(225, 170, 41));
        assert_eq!(pin_color(PinType::Object), Color32::from_rgb(71, 126, 219));
    }
}
