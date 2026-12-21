//! 字体族选择器的分组目录与生效字体解析辅助。

use std::sync::OnceLock;

use eui::{
    FontFamilyCatalogEntry, FontManager, FontResolutionStatus, FontSourceKind, FontWeight,
    SelectGroup, SelectOption,
};

use crate::inspector_schema::UiInspectorFieldSpec;

/// 选择器中表示“跟随主题（清除控件字族覆盖）”的哨兵值。
pub(super) const INHERIT_THEME_VALUE: &str = "__cell_font_inherit__";

const GROUP_CUSTOM: &str = "custom";
const GROUP_ROLES: &str = "roles";
const GROUP_BUNDLED: &str = "bundled";
const GROUP_SYSTEM: &str = "system";

fn cached_catalog() -> &'static [FontFamilyCatalogEntry] {
    static CATALOG: OnceLock<Vec<FontFamilyCatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| FontManager::platform_default().available_families())
}

/// 生成字体族下拉框的分组与选项列表；若当前文档值不在已知目录中则保留在自定义分组里。
pub(super) fn font_family_picker_items(
    current_value: Option<&str>,
) -> (Vec<SelectGroup>, Vec<SelectOption>) {
    let catalog = cached_catalog();
    let mut options = Vec::with_capacity(catalog.len() + 6);

    options.push(
        SelectOption::new(INHERIT_THEME_VALUE, "跟随主题（默认）").with_group(GROUP_ROLES),
    );
    options.push(
        SelectOption::new("system-ui", "系统默认（system-ui）").with_group(GROUP_ROLES),
    );
    options.push(
        SelectOption::new("monospace", "等宽代码（monospace）").with_group(GROUP_ROLES),
    );
    if catalog
        .iter()
        .any(|entry| entry.family.eq_ignore_ascii_case("Cell Math"))
    {
        options.push(
            SelectOption::new("Cell Math", "数学公式（Cell Math）").with_group(GROUP_ROLES),
        );
    }

    for entry in catalog {
        match entry.source {
            FontSourceKind::BundledFallback => {
                options.push(
                    SelectOption::new(entry.family.clone(), entry.family.clone())
                        .with_group(GROUP_BUNDLED),
                );
            }
            FontSourceKind::System => {
                options.push(
                    SelectOption::new(entry.family.clone(), entry.family.clone())
                        .with_group(GROUP_SYSTEM),
                );
            }
            FontSourceKind::Application => {
                if !entry.family.eq_ignore_ascii_case("Cell Math") {
                    options.push(
                        SelectOption::new(entry.family.clone(), entry.family.clone())
                            .with_group(GROUP_BUNDLED),
                    );
                }
            }
        }
    }

    let custom_value = current_value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter(|value| !options.iter().any(|option| option.value() == *value));

    let mut groups = Vec::with_capacity(4);
    if let Some(custom) = custom_value {
        options.insert(
            0,
            SelectOption::new(custom, format!("{custom}（当前值）")).with_group(GROUP_CUSTOM),
        );
        groups.push(SelectGroup::new(GROUP_CUSTOM, "当前文档字族").with_initially_expanded(true));
    }
    groups.push(SelectGroup::new(GROUP_ROLES, "语义角色").with_initially_expanded(true));
    groups.push(SelectGroup::new(GROUP_BUNDLED, "内置跨平台字体").with_initially_expanded(true));
    groups.push(SelectGroup::new(GROUP_SYSTEM, "本机系统字体").with_initially_expanded(false));

    (groups, options)
}

/// 计算字体族字段的来源提示文案与选择框占位文本（显示实际命中字族或回退提示）。
pub(super) fn font_family_source_and_placeholder(
    base_source: &str,
    spec: &UiInspectorFieldSpec,
) -> (String, String) {
    if spec.mixed {
        return (base_source.to_owned(), "多个值".to_owned());
    }
    let trimmed = spec.value.trim();
    let resolution = FontManager::platform_default().resolve_family_spec(
        (!trimmed.is_empty()).then_some(trimmed),
        FontWeight::REGULAR,
    );

    if trimmed.is_empty() {
        return match resolution.family {
            Some(family) => (
                format!("{base_source} · 当前 {family}"),
                format!("继承 · {family}"),
            ),
            None => (base_source.to_owned(), "跟随主题（默认）".to_owned()),
        };
    }

    let source = match resolution.status {
        FontResolutionStatus::Exact => match resolution.family {
            Some(family) if family.eq_ignore_ascii_case(trimmed) => {
                format!("{base_source} · 已匹配")
            }
            Some(family) => format!("{base_source} · 命中 {family}"),
            None => base_source.to_owned(),
        },
        FontResolutionStatus::Fallback | FontResolutionStatus::BuiltInFallback => {
            let fallback = resolution.family.as_deref().unwrap_or("默认后备字体");
            format!("{base_source} · 本机缺失，回退 {fallback}")
        }
        FontResolutionStatus::Unresolved => format!("{base_source} · 字族格式无效"),
    };
    (source, trimmed.to_owned())
}
