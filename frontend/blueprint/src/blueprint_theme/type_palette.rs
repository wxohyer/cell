//! 蓝图类型色只描述数据与执行流。选中、兼容、调试等反馈叠加在类型色之外。
use blueprint_editor::PinType;
use eui::{Theme, ThemeMode, ThemedMarker};
use math::Color32;

/// 同一类型的两套 sRGB 色值，共用于引脚、连线和只读类型标记。
/// 颜色只用于识别类型族，类型是否兼容始终以领域层判定为准。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlueprintTypePalette(ThemeMode);

impl BlueprintTypePalette {
    pub const fn dark() -> Self {
        Self(ThemeMode::Dark)
    }
    pub const fn light() -> Self {
        Self(ThemeMode::Light)
    }
    pub fn from_theme(theme: &Theme) -> Self {
        Self(theme.mode)
    }

    pub fn color(self, ty: PinType) -> Color32 {
        Self::marker(ty).color(self.0)
    }

    /// 供能自行响应换肤的通用控件使用，不让控件依赖蓝图类型。
    pub const fn marker(ty: PinType) -> ThemedMarker {
        let (dark, light) = match ty {
            PinType::Flow => (0xF5F5F5, 0x34465C),
            PinType::Boolean => (0xFF626C, 0xBE203C),
            PinType::Integer => (0x00ACC3, 0x00758A),
            PinType::Number => (0x54BB38, 0x337923),
            PinType::String => (0xFF52CD, 0xB4088C),
            PinType::Text => (0xF47EA6, 0xBA376A),
            PinType::Color => (0x409CFF, 0x0058B7),
            PinType::Name => (0xD78AFF, 0x9131C6),
            PinType::Vector => (0xE1AA29, 0x956300),
            PinType::Object => (0x829CFA, 0x3853A1),
            PinType::Any => (0x74C5F5, 0x196F9F),
            PinType::Handle => (0xB699FF, 0x7040B5),
            PinType::Resource => (0xF79B4B, 0xA4510F),
            PinType::Bytes => (0x70D7D8, 0x0F787F),
            PinType::NamedType(_) | PinType::LibraryType { .. } => (0x32C88B, 0x007B59),
            PinType::ImportedType { .. } | PinType::ImportedLibraryType { .. } => {
                (0x9DDCC6, 0x396F68)
            }
        };
        ThemedMarker {
            dark: Color32::from_argb(0xff00_0000 | dark),
            light: Color32::from_argb(0xff00_0000 | light),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_theme::CanvasColors;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn both_palettes_keep_distinct_type_families_and_contrast_on_canvas_and_pins() {
        let mut ids = SequenceIdGenerator::new(1);
        let type_id = ids.generate();
        let import = ids.generate();
        let library = ids.generate();
        let named = PinType::NamedType(type_id);
        let imported = PinType::ImportedType { import, type_id };
        let kinds = [
            PinType::Flow,
            PinType::Boolean,
            PinType::Integer,
            PinType::Number,
            PinType::String,
            PinType::Text,
            PinType::Color,
            PinType::Name,
            PinType::Vector,
            PinType::Object,
            PinType::Any,
            PinType::Handle,
            PinType::Resource,
            PinType::Bytes,
            named,
            imported,
        ];
        for theme in [Theme::dark(), Theme::light()] {
            let palette = BlueprintTypePalette::from_theme(&theme);
            let canvas = CanvasColors::from_theme(&theme);
            let bg = canvas.grid_style().background;
            let mut seen = Vec::new();
            for kind in kinds {
                let ink = palette.color(kind);
                assert_eq!(ink.a(), 255);
                assert_eq!(canvas.pin(kind), ink);
                assert!(!seen.contains(&ink), "{kind:?} shares a color");
                seen.push(ink);
                for background in [bg, canvas.surface(Color32::from_rgb(18, 21, 26))] {
                    assert!(
                        eui::contrast_ratio(ink, background) >= 4.5,
                        "{kind:?} on {background:?} in {:?}",
                        theme.mode
                    );
                }
            }
            assert_eq!(
                palette.color(named),
                palette.color(PinType::LibraryType {
                    import: library,
                    type_id
                })
            );
            assert_eq!(
                palette.color(imported),
                palette.color(PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id
                })
            );
        }
    }
}
