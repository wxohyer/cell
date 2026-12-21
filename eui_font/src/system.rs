//! 系统字体发现的窄平台适配器。

#[cfg(not(target_arch = "wasm32"))]
use super::FontId;
use super::{FontManager, FontRegistrationReport};
#[cfg(not(target_arch = "wasm32"))]
use super::{FontStyle, FontWeight};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn register_system_fonts(manager: &mut FontManager) -> FontRegistrationReport {
    use std::collections::HashMap;

    use fontdb::{Database, Family, Query};

    let mut report = FontRegistrationReport::default();
    static SYSTEM: std::sync::OnceLock<std::sync::Arc<Database>> = std::sync::OnceLock::new();
    let database = SYSTEM
        .get_or_init(|| {
            let mut database = Database::new();
            database.load_system_fonts();
            std::sync::Arc::new(database)
        })
        .clone();
    if database.is_empty() {
        report
            .warnings
            .push("no system fonts were discovered; using Cell fallback".into());
        return report;
    }

    let mut registered = HashMap::<fontdb::ID, FontId>::new();
    for family in platform_ui_families() {
        register_named(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::SystemUi,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::SystemUi,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::SystemUi,
            FontWeight::REGULAR,
            FontStyle::Italic,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::SystemUi,
            FontWeight::SEMIBOLD,
            FontStyle::Italic,
            &mut report,
        );
    }
    register_query(
        manager,
        &database,
        &mut registered,
        Query {
            families: &[Family::SansSerif],
            ..Query::default()
        },
        FontRequest {
            alias: "system-ui",
            class: FontClass::SystemUi,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        },
        &mut report,
    );
    for (weight, style) in [
        (FontWeight::SEMIBOLD, FontStyle::Normal),
        (FontWeight::REGULAR, FontStyle::Italic),
        (FontWeight::SEMIBOLD, FontStyle::Italic),
    ] {
        register_query(
            manager,
            &database,
            &mut registered,
            Query {
                families: &[Family::SansSerif],
                weight: fontdb::Weight(weight.0),
                style: match style {
                    FontStyle::Normal => fontdb::Style::Normal,
                    FontStyle::Italic => fontdb::Style::Italic,
                },
                ..Query::default()
            },
            FontRequest {
                alias: "system-ui",
                class: FontClass::SystemUi,
                weight,
                style,
            },
            &mut report,
        );
    }
    for family in platform_fallback_families() {
        register_named(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Fallback,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Fallback,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
            &mut report,
        );
    }
    for family in platform_monospace_families() {
        register_named(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Monospace,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Monospace,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Monospace,
            FontWeight::REGULAR,
            FontStyle::Italic,
            &mut report,
        );
        register_named_variant(
            manager,
            &database,
            &mut registered,
            family,
            FontClass::Monospace,
            FontWeight::SEMIBOLD,
            FontStyle::Italic,
            &mut report,
        );
    }
    register_query(
        manager,
        &database,
        &mut registered,
        Query {
            families: &[Family::Monospace],
            ..Query::default()
        },
        FontRequest {
            alias: "monospace",
            class: FontClass::Monospace,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        },
        &mut report,
    );
    for (weight, style) in [
        (FontWeight::SEMIBOLD, FontStyle::Normal),
        (FontWeight::REGULAR, FontStyle::Italic),
        (FontWeight::SEMIBOLD, FontStyle::Italic),
    ] {
        register_query(
            manager,
            &database,
            &mut registered,
            Query {
                families: &[Family::Monospace],
                weight: fontdb::Weight(weight.0),
                style: match style {
                    FontStyle::Normal => fontdb::Style::Normal,
                    FontStyle::Italic => fontdb::Style::Italic,
                },
                ..Query::default()
            },
            FontRequest {
                alias: "monospace",
                class: FontClass::Monospace,
                weight,
                style,
            },
            &mut report,
        );
    }
    report
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn register_system_fonts(_manager: &mut FontManager) -> FontRegistrationReport {
    FontRegistrationReport {
        warnings: vec![
            "browser system font bytes are unavailable to the WGPU glyph atlas; using app and Cell fallback fonts"
                .into(),
        ],
        ..FontRegistrationReport::default()
    }
}

/// 平台发现字体进入系统 UI、后备或等宽链的归属分类。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy)]
enum FontClass {
    SystemUi,
    Fallback,
    Monospace,
}

#[cfg(not(target_arch = "wasm32"))]
fn register_named(
    manager: &mut FontManager,
    database: &std::sync::Arc<fontdb::Database>,
    registered: &mut std::collections::HashMap<fontdb::ID, FontId>,
    family: &str,
    class: FontClass,
    report: &mut FontRegistrationReport,
) {
    use fontdb::{Family, Query};
    register_query(
        manager,
        database,
        registered,
        Query {
            families: &[Family::Name(family)],
            ..Query::default()
        },
        FontRequest {
            alias: family,
            class,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        },
        report,
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn register_named_variant(
    manager: &mut FontManager,
    database: &std::sync::Arc<fontdb::Database>,
    registered: &mut std::collections::HashMap<fontdb::ID, FontId>,
    family: &str,
    class: FontClass,
    weight: FontWeight,
    style: FontStyle,
    report: &mut FontRegistrationReport,
) {
    use fontdb::{Family, Query};
    register_query(
        manager,
        database,
        registered,
        Query {
            families: &[Family::Name(family)],
            weight: fontdb::Weight(weight.0),
            style: match style {
                FontStyle::Normal => fontdb::Style::Normal,
                FontStyle::Italic => fontdb::Style::Italic,
            },
            ..Query::default()
        },
        FontRequest {
            alias: family,
            class,
            weight,
            style,
        },
        report,
    );
}

/// 平台查询结果的本次登记参数，借用别名并携带链归属、字重和样式。
#[cfg(not(target_arch = "wasm32"))]
struct FontRequest<'a> {
    alias: &'a str,
    class: FontClass,
    weight: FontWeight,
    style: FontStyle,
}

#[cfg(not(target_arch = "wasm32"))]
fn register_query(
    manager: &mut FontManager,
    database: &std::sync::Arc<fontdb::Database>,
    registered: &mut std::collections::HashMap<fontdb::ID, FontId>,
    query: fontdb::Query<'_>,
    request: FontRequest<'_>,
    report: &mut FontRegistrationReport,
) {
    let FontRequest {
        alias,
        class,
        weight,
        style,
    } = request;
    let Some(database_id) = database.query(&query) else {
        report.skipped += 1;
        return;
    };
    if let Some(id) = registered.get(&database_id).copied() {
        manager.add_family_alias(id, alias);
        classify(manager, id, class);
        return;
    }
    match manager.register_system_face(alias, database.clone(), database_id, weight, style) {
        Ok(id) => {
            registered.insert(database_id, id);
            classify(manager, id, class);
            report.registered += 1;
        }
        Err(error) => {
            report.skipped += 1;
            report
                .warnings
                .push(format!("failed to register system font '{alias}': {error}"));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn classify(manager: &mut FontManager, id: FontId, class: FontClass) {
    match class {
        FontClass::SystemUi => manager.push_system_ui(id),
        FontClass::Fallback => manager.push_system_fallback(id),
        FontClass::Monospace => manager.push_monospace(id),
    }
}

#[cfg(target_os = "macos")]
fn platform_ui_families() -> &'static [&'static str] {
    &["SF Pro Text", "Helvetica Neue"]
}

#[cfg(target_os = "macos")]
fn platform_fallback_families() -> &'static [&'static str] {
    &["PingFang SC", "Hiragino Sans GB", "Arial Unicode MS"]
}

#[cfg(target_os = "windows")]
fn platform_ui_families() -> &'static [&'static str] {
    &["Segoe UI"]
}

#[cfg(target_os = "windows")]
fn platform_fallback_families() -> &'static [&'static str] {
    &["Microsoft YaHei UI", "Microsoft YaHei", "SimSun"]
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "macos"),
    not(target_os = "windows")
))]
fn platform_ui_families() -> &'static [&'static str] {
    &["Noto Sans", "DejaVu Sans", "Liberation Sans"]
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "macos"),
    not(target_os = "windows")
))]
fn platform_fallback_families() -> &'static [&'static str] {
    &[
        "Noto Sans CJK SC",
        "WenQuanYi Micro Hei",
        "Droid Sans Fallback",
    ]
}

#[cfg(target_os = "macos")]
fn platform_monospace_families() -> &'static [&'static str] {
    &["SF Mono", "Menlo", "Monaco"]
}

#[cfg(target_os = "windows")]
fn platform_monospace_families() -> &'static [&'static str] {
    &["Cascadia Mono", "Consolas"]
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "macos"),
    not(target_os = "windows")
))]
fn platform_monospace_families() -> &'static [&'static str] {
    &["JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono"]
}
