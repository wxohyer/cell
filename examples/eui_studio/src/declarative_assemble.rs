//! 声明式 UI 文档装配器：
//! 将 `ui/shell.eui.xml`、由 `registry.rs` 派生的 9 分组侧边栏导航 XML、
//! 内置图标画廊片段以及 30 个独立的 `ui/pages/*.eui.xml` 页面装配为完整的 EUI 声明式文档。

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
    ("pages/typography.eui.xml", include_str!("../ui/pages/typography.eui.xml")),
    ("pages/divider.eui.xml", include_str!("../ui/pages/divider.eui.xml")),
    ("pages/dock_panel.eui.xml", include_str!("../ui/pages/dock_panel.eui.xml")),
    ("pages/flex_grid.eui.xml", include_str!("../ui/pages/flex_grid.eui.xml")),
    ("pages/splitter.eui.xml", include_str!("../ui/pages/splitter.eui.xml")),
    ("pages/breadcrumb.eui.xml", include_str!("../ui/pages/breadcrumb.eui.xml")),
    ("pages/tabs_segmented.eui.xml", include_str!("../ui/pages/tabs_segmented.eui.xml")),
    ("pages/dropdown_menu.eui.xml", include_str!("../ui/pages/dropdown_menu.eui.xml")),
    ("pages/pickers.eui.xml", include_str!("../ui/pages/pickers.eui.xml")),
    ("pages/descriptions.eui.xml", include_str!("../ui/pages/descriptions.eui.xml")),
    ("pages/collapse_badge.eui.xml", include_str!("../ui/pages/collapse_badge.eui.xml")),
    ("pages/drawer_popover.eui.xml", include_str!("../ui/pages/drawer_popover.eui.xml")),
    ("pages/workbench_shell.eui.xml", include_str!("../ui/pages/workbench_shell.eui.xml")),
    ("pages/inspector_palette.eui.xml", include_str!("../ui/pages/inspector_palette.eui.xml")),
    ("pages/viewport_tools.eui.xml", include_str!("../ui/pages/viewport_tools.eui.xml")),
    ("pages/console_project.eui.xml", include_str!("../ui/pages/console_project.eui.xml")),
    ("pages/labs_vectors_formulas.eui.xml", include_str!("../ui/pages/labs_vectors_formulas.eui.xml")),
    ("pages/grid_tree.eui.xml", include_str!("../ui/pages/grid_tree.eui.xml")),
    ("pages/math_formula.eui.xml", include_str!("../ui/pages/math_formula.eui.xml")),
    ("pages/border_beam.eui.xml", include_str!("../ui/pages/border_beam.eui.xml")),
    ("pages/svg_vector.eui.xml", include_str!("../ui/pages/svg_vector.eui.xml")),
    ("pages/frame_effects.eui.xml", include_str!("../ui/pages/frame_effects.eui.xml")),
    ("pages/ux_primitives.eui.xml", include_str!("../ui/pages/ux_primitives.eui.xml")),
    ("pages/form_richtext.eui.xml", include_str!("../ui/pages/form_richtext.eui.xml")),
    ("pages/list_tree.eui.xml", include_str!("../ui/pages/list_tree.eui.xml")),
    ("pages/overlays_more.eui.xml", include_str!("../ui/pages/overlays_more.eui.xml")),
    ("pages/surface.eui.xml", include_str!("../ui/pages/surface.eui.xml")),
    (
        "pages/toolbar_split_button.eui.xml",
        include_str!("../ui/pages/toolbar_split_button.eui.xml"),
    ),
    (
        "pages/input_action_controls.eui.xml",
        include_str!("../ui/pages/input_action_controls.eui.xml"),
    ),
    (
        "pages/palette_timeline_code.eui.xml",
        include_str!("../ui/pages/palette_timeline_code.eui.xml"),
    ),
];

/// 返回内置图标包中的图标总数（供运行时批量切换预览尺寸等使用）。
pub fn builtin_icon_count() -> usize {
    crate::load_builtin_icon_pack()
        .expect("builtin icon pack")
        .icons
        .len()
}

pub fn route_slug(route: &str) -> String {
    route.replace('/', "-")
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn icon_category_label(category: &str) -> String {
    match category {
        "actions" => "操作 Actions".into(),
        "editor" => "编辑器 Editor".into(),
        "menu" => "菜单 Menu".into(),
        "navigation" => "导航 Navigation".into(),
        "resources" => "资源 Resources".into(),
        "status" => "状态 Status".into(),
        "widgets" => "控件 Widgets".into(),
        other => other.to_owned(),
    }
}

fn build_sidebar_xml() -> String {
    let mut xml = String::with_capacity(4096);
    xml.push_str(
        r#"<Collapse id="sidebar-navigation" class="sidebar-collapse" accordion="false" bordered="false" slot-width="100%">"#,
    );
    xml.push('\n');
    for cat in CATEGORIES {
        let items: Vec<_> = entries_in_category(cat.id).collect();
        let ready_count = items
            .iter()
            .filter(|e| e.status == PageStatus::Ready)
            .count();
        let extra = format!("{ready_count}");
        xml.push_str(&format!(
            r#"  <CollapseItem key="{}" label="{}" extra="{}">"#,
            cat.key,
            xml_escape(cat.label_zh),
            extra
        ));
        xml.push('\n');
        xml.push_str(r#"    <VBox class="nav-group">"#);
        xml.push('\n');
        for entry in items {
            match entry.status {
                PageStatus::Ready => {
                    let slug = route_slug(entry.route);
                    let escaped_title = xml_escape(entry.title_zh);
                    xml.push_str(&format!(
                        r#"      <Visibility id="nav-vis-{slug}" state="visible" slot-width="100%">
        <Button id="nav-btn-{slug}" class="nav-item-btn" type="text" text="{escaped_title}" on-click="nav:{}"/>
      </Visibility>"#,
                        entry.route
                    ));
                    xml.push('\n');
                }
                PageStatus::Planned => {
                    let slug = route_slug(entry.route);
                    let full_title = format!("{} · 规划中", entry.title_zh);
                    let escaped_title = xml_escape(&full_title);
                    xml.push_str(&format!(
                        r#"      <Visibility id="nav-vis-{slug}" state="visible" slot-width="100%">
        <Button class="nav-item-planned" type="text" disabled="true" text="{escaped_title}"/>
      </Visibility>"#,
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
    let pack = crate::load_builtin_icon_pack().expect("builtin icon pack");
    let mut grouped: std::collections::BTreeMap<&str, Vec<&str>> =
        std::collections::BTreeMap::new();
    for desc in &pack.icons {
        grouped
            .entry(desc.category.as_str())
            .or_default()
            .push(desc.key.as_str());
    }
    for keys in grouped.values_mut() {
        keys.sort_unstable();
    }

    let mut xml = String::with_capacity(pack.icons.len() * 240);
    let mut global_idx = 0_usize;
    for (category, keys) in grouped {
        let cat_label = xml_escape(&icon_category_label(category));
        let cat_slug = xml_escape(category);
        let count = keys.len();
        xml.push_str(&format!(
            r#"<Frame class="demo-card">
  <VBox class="demo-card-inner">
    <HBox class="icon-cat-header">
      <Label class="demo-card-title" text="{cat_label}"/>
      <Label class="muted-text" text="· {count} 个图标"/>
    </HBox>
    <Divider orientation="horizontal"/>
    <WrapBox id="icon-wrap-{cat_slug}" class="icon-wrap-grid">
"#
        ));
        for key in keys {
            let short = key.rsplit('/').next().unwrap_or(key);
            let short_escaped = xml_escape(short);
            let key_escaped = xml_escape(key);
            xml.push_str(&format!(
                r#"      <SizeBox class="icon-tile-wrap">
        <Frame class="icon-tile">
          <VBox class="icon-tile-body">
            <SizeBox class="icon-center-wrap">
              <HBox class="icon-center-row" distribution="center">
                <Icon id="gallery-icon-{global_idx}" class="icon-preview" icon-ref="{key_escaped}" size="20"/>
              </HBox>
            </SizeBox>
            <Button id="copy-icon-btn-{global_idx}" class="icon-copy-btn" type="text" size="small" text="{short_escaped}" on-click="copy-icon:{key_escaped}"/>
          </VBox>
        </Frame>
      </SizeBox>
"#
            ));
            global_idx += 1;
        }
        xml.push_str("    </WrapBox>\n  </VBox>\n</Frame>\n");
    }
    xml
}

/// 使用 `UiDocument::parse_with_includes` 装配声明式文档树（外壳 + 侧边栏 + 30 个页面 + 全量分类图标画廊）。
pub fn assemble_document() -> UiDocument {
    let sidebar = build_sidebar_xml();
    let icon_gallery = build_icon_gallery_xml();
    UiDocument::parse_with_includes(SHELL_XML, |src| {
        if src == "virtual/sidebar" {
            return Ok(sidebar.clone());
        }
        if let Some((_, raw_page)) = PAGE_INCLUDES.iter().find(|(name, _)| *name == src) {
            return if src == "pages/icon.eui.xml" {
                Ok(raw_page.replace("<!--__ICON_GALLERY__-->", &icon_gallery))
            } else {
                Ok((*raw_page).to_owned())
            };
        }
        Err(format!("unknown studio include '{src}'"))
    })
    .expect("EUI Studio declarative document includes must resolve cleanly")
}

/// 从磁盘目录加载并装配 XML/CSS（供桌面端可选热重载使用，解析失败返回可读错误而不 panic）。
#[cfg(not(target_arch = "wasm32"))]
pub fn try_assemble_document_from_disk(
    ui_dir: &std::path::Path,
) -> Result<(UiDocument, String), String> {
    let shell_path = ui_dir.join("shell.eui.xml");
    let css_path = ui_dir.join("studio.eui.css");
    let shell_xml = std::fs::read_to_string(&shell_path)
        .map_err(|err| format!("读取 {} 失败：{err}", shell_path.display()))?;
    let css = std::fs::read_to_string(&css_path)
        .map_err(|err| format!("读取 {} 失败：{err}", css_path.display()))?;
    let sidebar = build_sidebar_xml();
    let icon_gallery = build_icon_gallery_xml();
    let doc = UiDocument::parse_with_includes(&shell_xml, |src| {
        if src == "virtual/sidebar" {
            return Ok(sidebar.clone());
        }
        let page_path = ui_dir.join(src);
        let raw_page = std::fs::read_to_string(&page_path)
            .map_err(|err| format!("读取 {} 失败：{err}", page_path.display()))?;
        if src == "pages/icon.eui.xml" {
            Ok(raw_page.replace("<!--__ICON_GALLERY__-->", &icon_gallery))
        } else {
            Ok(raw_page)
        }
    })
    .map_err(|err| format!("解析 XML 失败：{err}"))?;
    Ok((doc, css))
}

/// 计算 `ui/` 目录内 XML/CSS 文件的轻量修改指纹（mtime + 文件长度）。
#[cfg(not(target_arch = "wasm32"))]
pub fn ui_dir_stamp(ui_dir: &std::path::Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut paths = vec![ui_dir.join("shell.eui.xml"), ui_dir.join("studio.eui.css")];
    if let Ok(entries) = std::fs::read_dir(ui_dir.join("pages")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "xml") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut seen = 0usize;
    for path in paths {
        if let Ok(meta) = std::fs::metadata(&path) {
            seen += 1;
            path.hash(&mut hasher);
            meta.len().hash(&mut hasher);
            if let Ok(modified) = meta.modified()
                && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                dur.as_secs().hash(&mut hasher);
                dur.subsec_nanos().hash(&mut hasher);
            }
        }
    }
    (seen > 0).then(|| hasher.finish())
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
        "typography-titles" => "<Typography variant=\"title\" level=\"1\" text=\"H1 · EUI Declarative\"/>\n<Typography variant=\"title\" level=\"3\" text=\"H3 · 主题 Token 驱动\"/>",
        "typography-decor" => "<Typography type=\"success\" text=\"成功状态\"/>\n<Typography code=\"true\" text=\"eui::Theme\"/>\n<Typography keyboard=\"true\" text=\"⌘K\"/>",
        "typography-interactive" => "<Typography copyable=\"true\" text=\"cargo run -p eui_studio\"/>\n<Typography editable=\"true\" bind=\"demo.typography.editable\"/>",
        "typography-ellipsis" => "<Typography variant=\"paragraph\" ellipsis=\"true\" ellipsis-rows=\"2\" expandable=\"true\" collapsible=\"true\" text=\"...\"/>",
        "divider-horizontal" => "<VBox>\n  <Label text=\"段落 A\"/>\n  <Divider orientation=\"horizontal\"/>\n  <Label text=\"段落 B\"/>\n</VBox>",
        "divider-vertical" => "<HBox>\n  <Button type=\"link\" text=\"编辑\"/>\n  <Divider orientation=\"vertical\"/>\n  <Button type=\"link\" text=\"复制\"/>\n</HBox>",
        "dock-panel" => "<DockPanel>\n  <Top size=\"40\">...</Top>\n  <Left size=\"180\" min-size=\"120\" max-size=\"280\" resizable=\"true\">...</Left>\n  <Center>...</Center>\n</DockPanel>",
        "uniform-grid" => "<UniformGridPanel id=\"grid\" columns=\"2\" spacing=\"8 8\">\n  <Frame><Label text=\"Cell 01\"/></Frame>\n</UniformGridPanel>",
        "flex-wrap" => "<HBox distribution=\"space-between\" spacing=\"8\">...</HBox>\n<WrapBox spacing=\"8 8\">...</WrapBox>",
        "splitter-basic" => "<Splitter orientation=\"horizontal\" collapse-icons=\"always\">\n  <SplitterPanel default-size=\"30%\" min=\"80\" collapsible=\"true\">...</SplitterPanel>\n  <SplitterPanel default-size=\"70%\">...</SplitterPanel>\n</Splitter>",
        "splitter-lazy" => "<Splitter orientation=\"vertical\" lazy=\"true\">\n  <SplitterPanel default-size=\"55%\">...</SplitterPanel>\n  <SplitterPanel default-size=\"45%\">...</SplitterPanel>\n</Splitter>",
        "breadcrumb-basic" => "<Breadcrumb>\n  <BreadcrumbItem key=\"home\" label=\"首页\"/>\n  <BreadcrumbItem key=\"cur\" label=\"当前页\" enabled=\"false\"/>\n</Breadcrumb>",
        "tabs-basic" => "<TabView selected-key=\"overview\">\n  <Tab key=\"overview\" title=\"概览\">...</Tab>\n</TabView>",
        "segmented-basic" => "<SegmentedControl shape=\"round\" bind=\"demo.segmented.view\">\n  <Item key=\"list\" text=\"列表\"/>\n  <Item key=\"kanban\" text=\"看板\"/>\n</SegmentedControl>",
        "dropdown-basic" => "<Dropdown label=\"点击展开菜单\" trigger=\"click\" arrow=\"true\">\n  <MenuItem key=\"new\" label=\"新建场景\" icon-ref=\"cell/actions/add\"/>\n</Dropdown>",
        "menu-inline" => "<Menu mode=\"inline\" selectable=\"true\" selected-key=\"scene-graph\">\n  <MenuItem key=\"scene-graph\" label=\"场景层级\"/>\n</Menu>",
        "picker-date" => "<DatePicker bind=\"form.date\" format=\"YYYY-MM-DD\" show-today=\"true\" allow-clear=\"true\"/>",
        "picker-time" => "<TimePicker bind=\"form.time\" format=\"HH:mm:ss\" minute-step=\"5\" show-now=\"true\"/>",
        "picker-color" => "<ColorPicker bind=\"theme.accent\" show-text=\"true\" presets=\"#4C91FF,#46C994,#F2B04A\"/>",
        "descriptions-bind" => "<Descriptions title=\"运行时快照\" column=\"3\" bordered=\"true\">\n  <DescriptionItem key=\"spacing\" label=\"基础间距\" bind=\"tokens.metric.spacing\"/>\n</Descriptions>",
        "descriptions-vertical" => "<Descriptions column=\"3\" layout=\"vertical\" bordered=\"false\">...</Descriptions>",
        "collapse-accordion" => "<Collapse accordion=\"true\" active-keys=\"p1\">\n  <CollapseItem key=\"p1\" label=\"面板一\">...</CollapseItem>\n</Collapse>",
        "badge-basic" => "<Badge bind=\"demo.badge.count\"><Button text=\"通知\"/></Badge>\n<Badge status=\"success\" text=\"运行中\"/>",
        "drawer-basic" => "<Drawer id=\"detail-drawer\" title=\"节点属性抽屉\" placement=\"right\" size=\"380\" open=\"false\">\n  <VBox>...</VBox>\n</Drawer>",
        "popconfirm-basic" => "<Popconfirm id=\"confirm\" text=\"确定重置当前演练状态？\" confirm-text=\"确定重置\" cancel-text=\"取消\"/>",
        "workbench-basic" => "<Workbench id=\"demo-workbench\">\n  <TitleBar title=\"Cell Studio\" command-center=\"Search...\"/>\n  <ActivityBarSlot><ActivityBar>...</ActivityBar></ActivityBarSlot>\n  <PrimarySideBar><SideBarHost>...</SideBarHost></PrimarySideBar>\n  <EditorArea><WorkbenchViewGrid>...</WorkbenchViewGrid></EditorArea>\n  <PanelRegion>...</PanelRegion>\n  <BottomBar left=\"main\" right=\"UTF-8\"/>\n</Workbench>",
        "inspector-basic" => "<Inspector id=\"demo-inspector\" title=\"Transform\" subtitle=\"Camera_Main\">\n  <InspectorCategory key=\"transform\" title=\"变换 Transform\">\n    <InspectorProperty key=\"pos_x\" label=\"位置 X\" kind=\"float\" value=\"1.25\"/>\n  </InspectorCategory>\n</Inspector>",
        "inspector-helpers" => "<AxisTripleField labels=\"inside\">\n  <X><InputNumber value=\"0.0\"/></X>\n  <Y><InputNumber value=\"1.5\"/></Y>\n  <Z><InputNumber value=\"-3.2\"/></Z>\n</AxisTripleField>\n<AlignmentStrip axis=\"horizontal\"/>\n<AnchorPresetPicker value=\"左上\"/>",
        "viewport-tools" => "<ViewportTools>\n  <Content><ImageViewport/></Content>\n  <ToolLayer>\n    <AnchorPanel>\n      <FloatingToolPanel><EditToolbar width=\"360\">...</EditToolbar></FloatingToolPanel>\n    </AnchorPanel>\n  </ToolLayer>\n</ViewportTools>",
        "console-log" => "<CommandInput bind=\"console.cmd\" placeholder=\"输入命令...\">\n  <Suggestion command=\"scene.reload\" detail=\"重载当前场景\"/>\n</CommandInput>\n<LogView id=\"demo-log-view\"/>\n<StatOverlay fps=\"true\" drawcalls=\"true\"/>",
        "project-browser" => "<ProjectBrowser id=\"demo-project-browser\"/>\n<ProjectExplorer id=\"demo-project-explorer\"/>",
        "math-formula" => "<MathFormula math-style=\"display\" bind=\"demo.lab.formula\"/>\n<MathFormula math-style=\"text\" text=\"E = mc^2\"/>",
        "border-beam" => "<Frame effect=\"border-beam(#4C91FF, #46C994, 0.25)\">\n  ...\n</Frame>",
        "ux-alert" => "<Alert kind=\"warning\" title=\"存在未保存修改\" description=\"切换前请确认\" closable=\"true\"/>",
        "ux-tag" => "<Tag tone=\"accent\" text=\"GPU\" clickable=\"true\" closable=\"true\"/>",
        "ux-empty" => "<Empty title=\"暂无数据\" description=\"点击创建\">\n  <Button type=\"primary\" text=\"新建\"/>\n</Empty>",
        "ux-spinner" => "<Spinner size=\"medium\" label=\"加载中…\"/>",
        "ux-form" => "<Form layout=\"horizontal\" label-width=\"88\">\n  <FormItem key=\"username\" label=\"用户名\" required=\"true\" help=\"3-20 个字符\">\n    <TextInput placeholder=\"请输入\"/>\n  </FormItem>\n</Form>",
        "ux-richtext" => "<RichText text=\"# 标题\\n\\n支持 **粗体**、`code`、$a = F/m$ 与 $$E = mc^2$$\"/>",
        "demo-listview" => "<ListView selected=\"pass-ui\">\n  <ListItem key=\"pass-geo\" label=\"GeometryPass\" secondary=\"1.4 ms\"/>\n  <ListItem key=\"pass-ui\" label=\"EuiOverlayPass\" secondary=\"0.4 ms\"/>\n</ListView>",
        "demo-treeview" => "<TreeView compact=\"true\">\n  <TreeNode key=\"scene\" label=\"MainScene\" expanded=\"true\">\n    <TreeNode key=\"cam\" label=\"MainCamera\" badge=\"Active\"/>\n  </TreeNode>\n</TreeView>",
        "demo-radio" => "<RadioGroup value=\"medium\">\n  <Item key=\"low\" text=\"低质量\"/>\n  <Item key=\"medium\" text=\"中质量\"/>\n</RadioGroup>",
        "demo-image" => "<Image source=\"studio/sample-artwork\" fit=\"cover\" width=\"160\" height=\"96\"/>",
        "split-button-rust" => "let split = SplitButton::new(\"保存\")\n    .with_kind(SplitButtonKind::Primary)\n    .with_size(SplitButtonSize::Medium)\n    .with_icon_ref(IconRef::from_static(\"cell/actions/save\"))\n    .with_items(vec![\n        MenuItem::new(\"另存为...\").with_key(\"save_as\").with_shortcut(\"⌘⇧S\"),\n        MenuItem::separator(),\n        MenuItem::new(\"恢复默认\").with_key(\"reset\").with_danger(true),\n    ]);",
        "toolbar-rust" => "let toolbar = Toolbar::new(vec![\n    ToolbarItem::button(\"new\", \"新建\").with_icon(add_icon),\n    ToolbarItem::button(\"save\", \"保存\").with_icon(save_icon),\n    ToolbarItem::separator(),\n    ToolbarItem::toggle(\"grid\", \"网格\", true).with_icon(grid_icon),\n    ToolbarItem::button(\"disabled\", \"禁用项\").with_enabled(false),\n]);",
        "toolbar-overflow-rust" => "for action in &frame.actions {\n    if action.source == toolbar_id && action.kind == UiActionKind::Activated {\n        if let UiActionValue::Item { index, id, key } = &action.value {\n            // 行内按钮与溢出菜单项发出完全一致的动作负载\n        }\n    }\n}",
        _ => return None,
    })
}
