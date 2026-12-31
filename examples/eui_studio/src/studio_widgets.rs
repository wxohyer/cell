//! EUI Studio 专属演示控件注册：
//! - `StudioTreeGrid`：包装正式 `eui::TreeGrid`，提供场景层级 / 资源树的多列虚拟表格演示。
//! - `StudioSvgGallery`：加载 `ui_showcase` 同款 SVG 样本并通过 `cell_graphics::svg::SvgDocument` 实时矢量渲染。

use std::{any::Any, sync::Arc};

use cell_graphics::{
    svg::{SvgDocument, VectorGeometry},
    vector_cache::VectorCache,
};
use cell_icons::IconRef;
use eui::{
    ButtonGroup, ButtonGroupItem, ButtonGroupMode, ComboBox, DeclarativeError, Kbd,
    KeyBindingEditor, MenuItem, Renderer, SearchBox, SplitButton, SplitButtonKind, SplitButtonSize,
    StatusBar, StatusBarEntry, StatusBarTone, StrokeStyle, TagInput, Theme, Toolbar, ToolbarItem,
    TreeGrid, TreeGridColumn, TreeGridRow, TreeGridRowId, Widget, WidgetFactoryRegistry, WidgetId,
    WidgetInvalidation, WidgetRef,
};
use eui_components::{
    CodeLanguage, CodeView, CommandPalette, CommandPaletteItem, Timeline, TimelineKeyframe,
    TimelineTrack,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

const SVG_SAMPLES: &[(&str, &str, &[u8])] = &[
    (
        "hole",
        "孔洞 · evenodd",
        include_bytes!("../../eui/ui_showcase/assets/svg/hole.svg"),
    ),
    (
        "open-fill",
        "开放路径填充",
        include_bytes!("../../eui/ui_showcase/assets/svg/open-fill.svg"),
    ),
    (
        "arcs",
        "圆弧路径",
        include_bytes!("../../eui/ui_showcase/assets/svg/arcs.svg"),
    ),
    (
        "transforms",
        "组合变换",
        include_bytes!("../../eui/ui_showcase/assets/svg/transforms.svg"),
    ),
    (
        "stroke",
        "圆角描边",
        include_bytes!("../../eui/ui_showcase/assets/svg/stroke.svg"),
    ),
    (
        "gradient",
        "线性渐变",
        include_bytes!("../../eui/ui_showcase/assets/svg/gradient.svg"),
    ),
    (
        "radial",
        "径向渐变 · 偏心",
        include_bytes!("../../eui/ui_showcase/assets/svg/radial-gradient.svg"),
    ),
    (
        "inline-style",
        "内联样式",
        include_bytes!("../../eui/ui_showcase/assets/svg/inline-style.svg"),
    ),
];

/// 向声明式工厂注册 `StudioTreeGrid` 与 `StudioSvgGallery`。
pub fn register_studio_factories(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    registry.register("StudioTreeGrid", |_, _| Ok(Box::new(build_demo_tree_grid())))?;
    registry.register("StudioSvgGallery", |_, _| {
        Ok(Box::new(StudioSvgGallery::new()))
    })?;
    registry.register("StudioFrameEffectsStage", |_, _| {
        Ok(Box::new(crate::frame_effects_lab::StudioFrameEffectsStage::new()))
    })?;
    registry.register("StudioSurfaceStage", |_, _| {
        Ok(Box::new(crate::surface_lab::StudioSurfaceStage::new()))
    })?;
    registry.register("StudioCodeBlock", |element, _| {
        let code = element.attribute("text").unwrap_or("");
        let lang = element
            .attribute("lang")
            .map(crate::code_block::CodeLang::from_attr)
            .unwrap_or_else(|| crate::code_block::CodeLang::infer(code));
        Ok(Box::new(crate::code_block::StudioCodeBlock::new(code, lang)))
    })?;
    registry.register("StudioSplitButton", |element, _| {
        let label = element.attribute("label").unwrap_or("保存");
        let kind = match element.attribute("kind") {
            Some("primary") => SplitButtonKind::Primary,
            Some("danger") => SplitButtonKind::Danger,
            _ => SplitButtonKind::Secondary,
        };
        let size = match element.attribute("size") {
            Some("small") => SplitButtonSize::Small,
            Some("large") => SplitButtonSize::Large,
            _ => SplitButtonSize::Medium,
        };
        let icon = element.attribute("icon").and_then(studio_icon);
        let disabled = element.attribute("disabled") == Some("true");
        let preset = element.attribute("preset").unwrap_or("save");
        Ok(Box::new(build_demo_split_button(
            label, kind, size, icon, disabled, preset,
        )))
    })?;
    registry.register("StudioToolbar", |element, _| {
        let mode = element.attribute("mode").unwrap_or("full");
        Ok(Box::new(build_demo_toolbar(mode)))
    })?;
    registry.register("StudioButtonGroup", |element, _| {
        let mode = element.attribute("mode").unwrap_or("multiple");
        Ok(Box::new(build_demo_button_group(mode)))
    })?;
    registry.register("StudioKbd", |element, _| {
        let keys: Vec<&str> = element
            .attribute("keys")
            .unwrap_or("⌘,K")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let plus = element.attribute("plus") == Some("true");
        Ok(Box::new(Kbd::new(keys).with_plus(plus)))
    })?;
    registry.register("StudioStatusBar", |_, _| Ok(Box::new(build_demo_status_bar())))?;
    registry.register("StudioSearchBox", |element, _| {
        let find = element.attribute("mode") == Some("find");
        let mut s = SearchBox::new(if find {
            "查找关键词… (Enter 下一处 · Esc 清空)"
        } else {
            "搜索组件、命令或文件…"
        });
        if find {
            s = s.with_find_bar_controls();
            s.set_query("SplitButton");
            s.set_match_status(3, 12);
        }
        Ok(Box::new(s))
    })?;
    registry.register("StudioComboBox", |_, _| {
        Ok(Box::new(
            ComboBox::new(["50%", "75%", "100%", "125%", "150%", "200%", "适应窗口"])
                .with_value("100%")
                .with_placeholder("输入或选择缩放"),
        ))
    })?;
    registry.register("StudioKeyBinding", |element, _| {
        let conflict = element.attribute("conflict") == Some("true");
        let mut ed = if conflict {
            KeyBindingEditor::new(["⌘", "K"])
        } else {
            KeyBindingEditor::new(["⌘", "⇧", "P"])
        };
        if conflict {
            ed.set_conflict(Some("与全局「命令面板」快捷键冲突".into()));
        }
        Ok(Box::new(ed))
    })?;
    registry.register("StudioTagInput", |element, _| {
        let max = element
            .attribute("max")
            .and_then(|v| v.parse::<usize>().ok());
        Ok(Box::new(
            TagInput::new(["Rust", "Wasm", "GPU", "UI"])
                .with_options(["Rust", "Wasm", "GPU", "UI", "Metal", "WGPU", "EUI"])
                .with_max_visible_tags(max),
        ))
    })?;
    registry.register("StudioCommandPalette", |_, _| {
        Ok(Box::new(
            CommandPalette::new(vec![
                CommandPaletteItem::new("new_scene", "新建场景")
                    .with_category("文件")
                    .with_shortcut("⌘N"),
                CommandPaletteItem::new("save", "保存当前快照")
                    .with_category("文件")
                    .with_shortcut("⌘S"),
                CommandPaletteItem::new("toggle_theme", "切换浅色 / 深色主题")
                    .with_category("外观")
                    .with_shortcut("⌘⇧T"),
                CommandPaletteItem::new("open_toolbar", "跳转到 Toolbar & SplitButton")
                    .with_category("导航"),
                CommandPaletteItem::new("export_wasm", "编译 WebAssembly 检查")
                    .with_category("构建")
                    .with_shortcut("⌘B"),
                CommandPaletteItem::new("profiler", "性能分析器（规划中）")
                    .with_category("诊断")
                    .with_enabled(false),
            ])
            .with_inline(true),
        ))
    })?;
    registry.register("StudioTimeline", |_, _| {
        let mut tl = Timeline::new(
            vec![
                TimelineTrack::new(
                    "pos",
                    "位置 Position",
                    vec![
                        TimelineKeyframe::new(0),
                        TimelineKeyframe::new(36),
                        TimelineKeyframe::new(90),
                    ],
                ),
                TimelineTrack::new(
                    "opacity",
                    "透明度 Opacity",
                    vec![
                        TimelineKeyframe::new(12).with_color(math::Color32::from_rgb(70, 201, 148)),
                        TimelineKeyframe::new(72).with_color(math::Color32::from_rgb(70, 201, 148)),
                    ],
                ),
                TimelineTrack::new(
                    "scale",
                    "缩放 Scale",
                    vec![
                        TimelineKeyframe::new(24).with_color(math::Color32::from_rgb(124, 156, 255)),
                        TimelineKeyframe::new(60).with_color(math::Color32::from_rgb(124, 156, 255)),
                        TimelineKeyframe::new(108).with_color(math::Color32::from_rgb(124, 156, 255)),
                    ],
                ),
            ],
            120,
            30,
        );
        tl.set_current_frame(36);
        Ok(Box::new(tl))
    })?;
    registry.register("StudioCodeView", |element, _| {
        let mode = element.attribute("mode").unwrap_or("rust");
        let cv = if mode == "diff" {
            CodeView::new(
                "@@ -12,6 +12,7 @@ fn handle_event(&mut self, event: &UiEvent) {\n     let mut dirty = false;\n-    self.focus_next();\n+    if self.enabled {\n+        self.focus_next_in_scope();\n+    }\n     return dirty;",
                CodeLanguage::Diff,
            )
        } else {
            let mut v = CodeView::new(
                "// 使用 ButtonGroup + StatusBar 构建紧凑工具栏\npub fn build_bar() -> StatusBar {\n    let items = vec![\n        StatusBarEntry::left(\"ready\", \"就绪\"),\n        StatusBarEntry::right(\"enc\", \"UTF-8\"),\n    ];\n    StatusBar::new(items)\n}",
                CodeLanguage::Rust,
            );
            v.set_active_line(Some(4));
            v
        };
        Ok(Box::new(cv))
    })?;
    Ok(())
}

fn build_demo_button_group(mode: &str) -> ButtonGroup {
    match mode {
        "single" => ButtonGroup::new(
            ButtonGroupMode::Single,
            vec![
                ButtonGroupItem::new("left", "左对齐").with_active(true),
                ButtonGroupItem::new("center", "居中"),
                ButtonGroupItem::new("right", "右对齐"),
            ],
        ),
        "action" => ButtonGroup::new(
            ButtonGroupMode::Action,
            vec![
                ButtonGroupItem::new("undo", "撤销"),
                ButtonGroupItem::new("redo", "重做"),
                ButtonGroupItem::new("reset", "重置"),
            ],
        ),
        _ => ButtonGroup::new(
            ButtonGroupMode::Multiple,
            vec![
                ButtonGroupItem::new("bold", "B").with_active(true),
                ButtonGroupItem::new("italic", "I"),
                ButtonGroupItem::new("underline", "U").with_active(true),
                ButtonGroupItem::new("strike", "S").with_enabled(false),
            ],
        ),
    }
}

fn build_demo_status_bar() -> StatusBar {
    let mut bar = StatusBar::new(vec![
        StatusBarEntry::left("branch", "mathexpress")
            .with_icon(IconRef::from_static("cell/navigation/folder"))
            .with_clickable(true),
        StatusBarEntry::left("ready", "就绪 · 0 错误")
            .with_tone(StatusBarTone::Success),
        StatusBarEntry::left("warn", "2 警告")
            .with_tone(StatusBarTone::Warning)
            .with_clickable(true),
        StatusBarEntry::right("pos", "Ln 42, Col 18").with_clickable(true),
        StatusBarEntry::right("encoding", "UTF-8"),
        StatusBarEntry::right("zoom", "100%").with_tone(StatusBarTone::Accent).with_clickable(true),
    ]);
    bar.set_progress(Some(0.68));
    bar
}

fn studio_icon(key: &str) -> Option<IconRef> {
    match key {
        "cell/actions/add" => Some(IconRef::from_static("cell/actions/add")),
        "cell/actions/save" => Some(IconRef::from_static("cell/actions/save")),
        "cell/actions/copy" => Some(IconRef::from_static("cell/actions/copy")),
        "cell/actions/play" => Some(IconRef::from_static("cell/actions/play")),
        "cell/actions/trash" => Some(IconRef::from_static("cell/actions/trash")),
        "cell/actions/reset" => Some(IconRef::from_static("cell/actions/reset")),
        "cell/editor/settings" => Some(IconRef::from_static("cell/editor/settings")),
        "cell/editor/wireframe" => Some(IconRef::from_static("cell/editor/wireframe")),
        "cell/editor/design" => Some(IconRef::from_static("cell/editor/design")),
        _ => None,
    }
}

fn build_demo_split_button(
    label: &str,
    kind: SplitButtonKind,
    size: SplitButtonSize,
    icon: Option<IconRef>,
    disabled: bool,
    preset: &str,
) -> SplitButton {
    let items = match preset {
        "danger" => vec![
            MenuItem::new("移至回收站")
                .with_key("trash")
                .with_shortcut("⌫"),
            MenuItem::new("仅移除引用").with_key("unlink"),
            MenuItem::separator(),
            MenuItem::new("永久删除")
                .with_key("purge")
                .with_danger(true),
        ],
        "run" => {
            let mut profile = MenuItem::new("性能分析（不可用）").with_key("profile");
            profile.enabled = false;
            vec![
                MenuItem::new("调试运行")
                    .with_key("debug")
                    .with_shortcut("F5"),
                MenuItem::new("仅编译检查")
                    .with_key("check")
                    .with_shortcut("⌘B"),
                profile,
                MenuItem::separator(),
                MenuItem::new("清理缓存并运行").with_key("clean_run"),
            ]
        }
        _ => vec![
            MenuItem::new("另存为...")
                .with_key("save_as")
                .with_shortcut("⌘⇧S"),
            MenuItem::new("导出 SVG")
                .with_key("export_svg"),
            MenuItem::new("导出 PNG")
                .with_key("export_png"),
            MenuItem::separator(),
            MenuItem::new("恢复默认模板")
                .with_key("reset_template")
                .with_danger(true),
        ],
    };
    let mut split = SplitButton::new(label)
        .with_kind(kind)
        .with_size(size)
        .with_items(items);
    if let Some(icon_ref) = icon {
        split.set_icon_ref(Some(icon_ref));
    }
    split.set_disabled(disabled);
    split
}

fn build_demo_toolbar(mode: &str) -> Toolbar {
    let items = match mode {
        "overflow" => vec![
            ToolbarItem::button("new", "新建").with_icon(IconRef::from_static("cell/actions/add")),
            ToolbarItem::button("save", "保存").with_icon(IconRef::from_static("cell/actions/save")),
            ToolbarItem::separator(),
            ToolbarItem::toggle("grid", "网格", true)
                .with_icon(IconRef::from_static("cell/editor/wireframe")),
            ToolbarItem::toggle("snap", "吸附", false)
                .with_icon(IconRef::from_static("cell/editor/design")),
            ToolbarItem::separator(),
            ToolbarItem::button("run", "运行")
                .with_icon(IconRef::from_static("cell/actions/play"))
                .with_shortcut("⌘R"),
            ToolbarItem::button("reset", "重置")
                .with_icon(IconRef::from_static("cell/actions/reset")),
            ToolbarItem::button("settings", "设置")
                .with_icon(IconRef::from_static("cell/editor/settings")),
        ],
        _ => vec![
            ToolbarItem::button("new", "新建").with_icon(IconRef::from_static("cell/actions/add")),
            ToolbarItem::button("save", "保存").with_icon(IconRef::from_static("cell/actions/save")),
            ToolbarItem::button("copy", "复制").with_icon(IconRef::from_static("cell/actions/copy")),
            ToolbarItem::separator(),
            ToolbarItem::toggle("grid", "网格", true)
                .with_icon(IconRef::from_static("cell/editor/wireframe")),
            ToolbarItem::toggle("wire", "透视", false)
                .with_icon(IconRef::from_static("cell/editor/design")),
            ToolbarItem::button("disabled", "禁用项").with_enabled(false),
            ToolbarItem::separator(),
            ToolbarItem::button("play", "预览")
                .with_icon(IconRef::from_static("cell/actions/play"))
                .with_shortcut("⌘R"),
            ToolbarItem::button("settings", "设置")
                .with_icon(IconRef::from_static("cell/editor/settings")),
        ],
    };
    Toolbar::new(items)
}

fn rid(seed: u128) -> TreeGridRowId {
    TreeGridRowId::from_u128(0xE015_70D1_0000_0000_0000_0000_0000_0000 + seed)
}

fn build_demo_tree_grid() -> TreeGrid {
    let mut grid = TreeGrid::new(vec![
        TreeGridColumn::new("节点 / 资产名称", 260.0).with_min_width(140.0),
        TreeGridColumn::new("类型", 130.0).with_min_width(80.0),
        TreeGridColumn::new("状态 / 尺寸", 140.0).with_min_width(80.0),
        TreeGridColumn::new("最近修改", 130.0).with_min_width(80.0),
    ]);

    let scene = rid(1);
    let cam = rid(2);
    let rig = rid(3);
    let light = rid(4);
    let geo = rid(5);
    let hero = rid(6);
    let plane = rid(7);
    let ui_root = rid(8);
    let hud = rid(9);
    let chart = rid(10);
    let mats = rid(11);
    let glass = rid(12);
    let metal = rid(13);

    let rows = vec![
        TreeGridRow::new(scene, ["MainScene", "Scene", "12 节点", "刚刚"])
            .with_icon(IconRef::from_static("cell/navigation/folder"))
            .with_expanded(true)
            .with_emphasis(true),
        TreeGridRow::new(cam, ["MainCamera", "Camera", "FOV 60°", "2 分钟前"])
            .with_parent(scene)
            .with_icon(IconRef::from_static("cell/widgets/dock-panel"))
            .with_hover_action("focus", IconRef::from_static("cell/menu/sparkles")),
        TreeGridRow::new(rig, ["OrbitRig", "Controller", "已启用", "5 分钟前"])
            .with_parent(cam)
            .with_icon(IconRef::from_static("cell/editor/settings")),
        TreeGridRow::new(light, ["SunLight", "DirectionalLight", "3.2 lx", "10 分钟前"])
            .with_parent(scene)
            .with_icon(IconRef::from_static("cell/menu/sparkles")),
        TreeGridRow::new(geo, ["Geometry", "Group", "2 网格", "18 分钟前"])
            .with_parent(scene)
            .with_icon(IconRef::from_static("cell/navigation/folder"))
            .with_expanded(true),
        TreeGridRow::new(hero, ["HeroSphere", "Mesh", "24.8 KB", "18 分钟前"])
            .with_parent(geo)
            .with_icon(IconRef::from_static("cell/widgets/frame")),
        TreeGridRow::new(plane, ["GroundPlane", "Mesh", "4.2 KB", "32 分钟前"])
            .with_parent(geo)
            .with_icon(IconRef::from_static("cell/menu/grid-2x2")),
        TreeGridRow::new(ui_root, ["OverlayUI", "Canvas", "2 面板", "刚刚"])
            .with_icon(IconRef::from_static("cell/navigation/folder"))
            .with_expanded(true),
        TreeGridRow::new(hud, ["TelemetryHUD", "Frame", "Auto", "刚刚"])
            .with_parent(ui_root)
            .with_icon(IconRef::from_static("cell/widgets/frame")),
        TreeGridRow::new(chart, ["LivePlot", "Plot", "60 Hz", "刚刚"])
            .with_parent(ui_root)
            .with_icon(IconRef::from_static("cell/widgets/slider")),
        TreeGridRow::new(mats, ["Materials", "Library", "2 材质", "1 小时前"])
            .with_icon(IconRef::from_static("cell/navigation/folder"))
            .with_expanded(false),
        TreeGridRow::new(glass, ["FrostedGlass", "PBR", "1.4 KB", "1 小时前"])
            .with_parent(mats)
            .with_icon(IconRef::from_static("cell/editor/design")),
        TreeGridRow::new(metal, ["BrushedAlu", "PBR", "2.1 KB", "1 小时前"])
            .with_parent(mats)
            .with_icon(IconRef::from_static("cell/editor/design")),
    ];

    grid.set_rows(rows).expect("demo TreeGrid rows are valid");
    grid
}

struct ParsedSample {
    label: &'static str,
    geometry: Option<Arc<VectorGeometry>>,
    error: Option<String>,
}

/// 渲染 `ui_showcase` 同款 SVG 矢量样本网格的演示控件，支持缩放倍率切换。
pub struct StudioSvgGallery {
    id: WidgetId,
    bounds: Rect,
    theme: Theme,
    samples: Vec<ParsedSample>,
    zoom: f32,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioSvgGallery {
    pub fn new() -> Self {
        let mut cache = VectorCache::new(4 * 1024 * 1024);
        let mut samples = Vec::with_capacity(SVG_SAMPLES.len());
        for (_, label, bytes) in SVG_SAMPLES {
            match SvgDocument::parse(bytes, 1024 * 1024) {
                Ok(doc) => match cache.prepare(&Arc::new(doc), 2.0, false) {
                    Ok(geom) => samples.push(ParsedSample {
                        label,
                        geometry: Some(geom),
                        error: None,
                    }),
                    Err(err) => samples.push(ParsedSample {
                        label,
                        geometry: None,
                        error: Some(err.to_string()),
                    }),
                },
                Err(err) => samples.push(ParsedSample {
                    label,
                    geometry: None,
                    error: Some(err.to_string()),
                }),
            }
        }
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme: Theme::default(),
            samples,
            zoom: 1.0,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        let next = zoom.clamp(0.5, 4.0);
        if (self.zoom - next).abs() > f32::EPSILON {
            self.zoom = next;
            self.dirty = true;
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }
}

impl Default for StudioSvgGallery {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for StudioSvgGallery {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(820.0, 396.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.min(1040.0).max(320.0);
        let height = 396.0;
        let rect = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let palette = self.theme.palette;
        let cols = 4usize;
        let gap = 14.0;
        let card_w = ((self.bounds.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(120.0);
        let card_h = 188.0;

        for (idx, sample) in self.samples.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let min = Vec2::new(
                self.bounds.min.x + col as f32 * (card_w + gap),
                self.bounds.min.y + row as f32 * (card_h + gap),
            );
            let card = Rect::from_min_max(min, min + Vec2::new(card_w, card_h));
            renderer.draw_rounded_rect(
                card,
                CornerRadii::same(8.0),
                Some(palette.surface),
                Some(StrokeStyle::new(palette.border, 1.0)),
            );

            let stage = Rect::from_min_max(
                Vec2::new(card.min.x + 12.0, card.min.y + 12.0),
                Vec2::new(card.max.x - 12.0, card.max.y - 44.0),
            );
            renderer.draw_rounded_rect(
                stage,
                CornerRadii::same(6.0),
                Some(palette.field),
                Some(StrokeStyle::new(palette.border, 0.5)),
            );

            if let Some(geom) = &sample.geometry {
                let base_edge = stage.width().min(stage.height()) * 0.72;
                let edge = base_edge * self.zoom;
                let center = (stage.min + stage.max) * 0.5;
                let draw_rect =
                    Rect::from_min_max(center - Vec2::splat(edge * 0.5), center + Vec2::splat(edge * 0.5));
                renderer.push_clip(stage);
                renderer.draw_vector(geom, draw_rect, Color32::white());
                renderer.pop_clip();
            } else if let Some(err) = &sample.error {
                renderer.draw_text(
                    stage.min + Vec2::new(8.0, 12.0),
                    err,
                    palette.danger,
                    11.0,
                    Some(stage.width() - 16.0),
                );
            }

            renderer.draw_text(
                Vec2::new(card.min.x + 12.0, card.max.y - 28.0),
                sample.label,
                palette.text,
                12.0,
                Some(card.width() - 24.0),
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for StudioSvgGallery {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

/// 保持编译期检查：`StudioSvgGallery` 实现 `WidgetRef` 装箱接口。
#[allow(dead_code)]
fn _assert_boxed(_: WidgetRef) {}
