//! 声明式 UI 文档装配器：
//! 将 `ui/shell.eui.xml`、由 `registry.rs` 派生的 9 分组侧边栏导航 XML、
//! 内置图标画廊片段以及 13 个独立的 `ui/pages/*.eui.xml` 页面装配为完整的 EUI 声明式文档。

use eui::UiDocument;

use crate::registry::{CATEGORIES, PageStatus, entries_in_category};

pub const STUDIO_CSS: &str = include_str!("../ui/studio.eui.css");
const SHELL_XML: &str = include_str!("../ui/shell.eui.xml");

const PAGE_INCLUDES: &[(&str, &str)] = &[
    ("pages/overview.eui.xml", include_str!("../ui/pages/overview.eui.xml")),
    ("pages/design_language.eui.xml", include_str!("../ui/pages/design_language.eui.xml")),
    ("pages/button.eui.xml", include_str!("../ui/pages/button.eui.xml")),
    ("pages/icon.eui.xml", include_str!("../ui/pages/icon.eui.xml")),
    ("pages/text_input.eui.xml", include_str!("../ui/pages/text_input.eui.xml")),
    ("pages/select.eui.xml", include_str!("../ui/pages/select.eui.xml")),
    ("pages/checkbox.eui.xml", include_str!("../ui/pages/checkbox.eui.xml")),
    ("pages/switch.eui.xml", include_str!("../ui/pages/switch.eui.xml")),
    ("pages/slider.eui.xml", include_str!("../ui/pages/slider.eui.xml")),
    ("pages/plot.eui.xml", include_str!("../ui/pages/plot.eui.xml")),
    ("pages/progress.eui.xml", include_str!("../ui/pages/progress.eui.xml")),
    ("pages/message.eui.xml", include_str!("../ui/pages/message.eui.xml")),
    ("pages/modal.eui.xml", include_str!("../ui/pages/modal.eui.xml")),
];

/// 精选内置图标（全部来自 `cell_icons::builtin` 真实清单）
pub const FEATURED_ICONS: &[(&str, &str)] = &[
    ("add", "cell/actions/add"),
    ("save", "cell/actions/save"),
    ("copy", "cell/actions/copy"),
    ("play", "cell/actions/play"),
    ("pause", "cell/actions/pause"),
    ("reset", "cell/actions/reset"),
    ("trash", "cell/actions/trash"),
    ("lock", "cell/actions/lock"),
    ("search", "cell/navigation/search"),
    ("refresh", "cell/navigation/refresh"),
    ("folder", "cell/navigation/folder"),
    ("layout-grid", "cell/navigation/layout-grid"),
    ("sparkles", "cell/menu/sparkles"),
    ("rocket", "cell/menu/rocket"),
    ("library", "cell/menu/library"),
    ("bolt", "cell/menu/bolt"),
    ("success", "cell/status/success"),
    ("warning", "cell/status/warning"),
    ("error", "cell/status/error"),
    ("info", "cell/status/info"),
    ("button", "cell/widgets/button"),
    ("slider", "cell/widgets/slider"),
    ("dock-panel", "cell/widgets/dock-panel"),
    ("settings", "cell/editor/settings"),
];

pub fn route_slug(route: &str) -> String {
    route.replace('/', "-")
}

fn build_sidebar_xml() -> String {
    let mut xml = String::with_capacity(4096);
    xml.push_str(
        r#"<Collapse id="sidebar-navigation" class="sidebar-collapse" accordion="false" bordered="false">"#,
    );
    xml.push('\n');
    for cat in CATEGORIES {
        let items: Vec<_> = entries_in_category(cat.id).collect();
        let ready_count = items
            .iter()
            .filter(|e| e.status == PageStatus::Ready)
            .count();
        let extra = format!("{ready_count}/{}", items.len());
        xml.push_str(&format!(
            r#"  <CollapseItem key="{}" label="{}" extra="{}">"#,
            cat.key, cat.label_zh, extra
        ));
        xml.push('\n');
        xml.push_str(r#"    <VBox class="nav-group">"#);
        xml.push('\n');
        for entry in items {
            match entry.status {
                PageStatus::Ready => {
                    let slug = route_slug(entry.route);
                    xml.push_str(&format!(
                        r#"      <Button id="nav-btn-{slug}" class="nav-item-btn" type="text" text="{} {}" on-click="nav:{}"/>"#,
                        entry.title_zh, entry.title_en, entry.route
                    ));
                    xml.push('\n');
                }
                PageStatus::Planned => {
                    xml.push_str(&format!(
                        r#"      <Button class="nav-item-planned" type="text" disabled="true" text="{} · 规划中"/>"#,
                        entry.title_zh
                    ));
                    xml.push('\n');
                }
            }
        }
        xml.push_str("    </VBox>\n  </CollapseItem>\n");
    }
    xml.push_str("</Collapse>\n");
    xml
}

fn build_icon_gallery_xml() -> String {
    let mut xml = String::with_capacity(3072);
    for (idx, (short, icon_ref)) in FEATURED_ICONS.iter().enumerate() {
        xml.push_str(&format!(
            r#"<SizeBox class="icon-tile-wrap">
  <Frame class="icon-tile">
    <VBox class="demo-card-header">
      <Icon id="gallery-icon-{idx}" class="icon-preview" icon-ref="{icon_ref}" size="20"/>
      <Button type="text" size="small" text="{short}" on-click="copy-icon:{icon_ref}"/>
    </VBox>
  </Frame>
</SizeBox>
"#
        ));
    }
    xml
}

/// 使用 `UiDocument::parse_with_includes` 装配声明式文档树（外壳 + 侧边栏 + 13 个页面 + 图标画廊）。
pub fn assemble_document() -> UiDocument {
    let sidebar = build_sidebar_xml();
    let icon_gallery = build_icon_gallery_xml();
    UiDocument::parse_with_includes(SHELL_XML, |src| {
        if src == "virtual/sidebar" {
            return Ok(sidebar.clone());
        }
        if let Some((_, raw_page)) = PAGE_INCLUDES.iter().find(|(name, _)| *name == src) {
            return Ok(raw_page.replace("<!--__ICON_GALLERY__-->", &icon_gallery));
        }
        Err(format!("unknown studio include '{src}'"))
    })
    .expect("EUI Studio declarative document includes must resolve cleanly")
}

/// 返回 DemoCard「复制 XML / 复制 Rust」按钮对应的完整片段。
pub fn snippet_for_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "button-types" => "<Button type=\"primary\" text=\"Primary\" on-click=\"submit\"/>\n<Button type=\"default\" text=\"Default\"/>\n<Button type=\"dashed\" text=\"Dashed\"/>\n<Button type=\"text\" text=\"Text\"/>\n<Button type=\"link\" text=\"Link\"/>",
        "button-sizes" => "<Button type=\"primary\" size=\"small\" text=\"Small\"/>\n<Button type=\"primary\" size=\"large\" text=\"Large\"/>\n<Button type=\"default\" shape=\"round\" text=\"Round\"/>\n<Button type=\"primary\" shape=\"circle\" icon-ref=\"cell/navigation/search\"/>",
        "button-states" => "<Button type=\"primary\" danger=\"true\" text=\"危险主按钮\"/>\n<Button id=\"save-btn\" type=\"primary\" loading=\"true\" text=\"保存中\"/>\n<Button type=\"default\" disabled=\"true\" text=\"已禁用\"/>",
        "button-block" => "<Button type=\"primary\" icon-ref=\"cell/actions/add\" icon-placement=\"start\" text=\"新建项目\"/>\n<Button type=\"primary\" ghost=\"true\" text=\"Ghost\"/>\n<Button type=\"primary\" block=\"true\" text=\"通栏主按钮\"/>",
        "input-variants" => "<TextInput variant=\"outlined\" bind=\"form.name\" allow-clear=\"true\" placeholder=\"请输入\"/>\n<TextInput variant=\"filled\" placeholder=\"填充风格\"/>\n<TextInput variant=\"borderless\" placeholder=\"无边框\"/>\n<TextInput variant=\"underlined\" placeholder=\"下划线\"/>",
        "input-affix" => "<TextInput prefix-icon=\"cell/navigation/search\" suffix=\".eui.xml\" show-count=\"true\" max-length=\"32\"/>\n<TextInput password=\"true\" password-reveal=\"true\" placeholder=\"密码\"/>",
        "input-status" => "<TextInput status=\"error\" placeholder=\"校验错误\"/>\n<TextInput status=\"warning\" placeholder=\"警示提示\"/>\n<TextInput read-only=\"true\"/>\n<TextInput disabled=\"true\"/>",
        "input-multiline" => "<TextInput multiline=\"true\" show-count=\"true\" max-length=\"160\" bind=\"demo.notes\"/>",
        "select-basic" => "<Select bind=\"form.backend\" allow-clear=\"true\" placeholder=\"选择渲染后端\">\n  <Option value=\"metal\" label=\"Metal\"/>\n  <Option value=\"webgpu\" label=\"WebGPU\"/>\n</Select>",
        "select-search" => "<Select bind=\"form.layout\" show-search=\"true\" allow-clear=\"true\" placeholder=\"搜索布局\">\n  <Option value=\"dock\" label=\"DockPanel\"/>\n</Select>",
        "checkbox-basic" => "<Checkbox text=\"启用实时热重载\" bind=\"opt.hotreload\"/>\n<Checkbox text=\"禁用已勾选\" checked=\"true\" disabled=\"true\"/>",
        "checkbox-all" => "<Checkbox id=\"cb-all\" text=\"全选\" indeterminate=\"true\"/>\n<Checkbox text=\"macOS\" bind=\"target.macos\"/>",
        "switch-basic" => "<Switch size=\"medium\" bind=\"opt.enabled\"/>\n<Switch size=\"small\" checked=\"true\"/>",
        "switch-states" => "<Switch checked-text=\"开\" unchecked-text=\"关\" bind=\"opt.mode\"/>\n<Switch checked=\"true\" loading=\"true\"/>",
        "slider-basic" => "<Slider min=\"0\" max=\"100\" step=\"1\" tooltip-format=\"{}%\" bind=\"demo.val\"/>",
        "slider-range" => "<Slider min=\"0\" max=\"100\" range=\"true\" draggable-track=\"true\" bind=\"demo.range\"/>",
        "plot-basic" => "<SizeBox height=\"320\">\n  <Plot id=\"demo-main-plot\" tick-placement=\"axes\"/>\n</SizeBox>",
        "progress-line" => "<ProgressBar type=\"line\" bind=\"task.percent\"/>\n<ProgressBar type=\"line\" value=\"100\" status=\"success\"/>",
        "progress-circle" => "<ProgressBar type=\"circle\" bind=\"task.percent\"/>\n<ProgressBar type=\"dashboard\" gap-degree=\"90\" bind=\"task.percent\"/>",
        "message-basic" => "<Message id=\"studio-message\" duration=\"3.2\" max-count=\"5\" top=\"76\"/>",
        "message-burst" => "messages.open(MessageConfig::new(\"操作成功\", MessageKind::Success).closable(true));",
        "modal-basic" => "<Modal id=\"my-modal\" open=\"false\" dismiss-on-background=\"true\" dismiss-on-escape=\"true\">\n  <Frame class=\"modal-card\">...</Frame>\n</Modal>",
        "modal-locked" => "<Modal id=\"locked-modal\" open=\"false\" dismiss-on-background=\"false\" dismiss-on-escape=\"false\">\n  <Frame>...</Frame>\n</Modal>",
        _ => return None,
    })
}
