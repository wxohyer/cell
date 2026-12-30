//! 声明式 Workbench UI 装配器、自定义 `<GraphCanvasViewport>` 控件工厂、
//! 主题/动效解析（对齐 `examples/eui_studio`）与场景导航注册表。

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use cell_graphics::paint_image::ExternalImageId;
use eui::{
    DeclarativeError, DeclarativeUi, DeclarativeUiResources, FontAtlas, MotionPreset, SrgbColor,
    ThemeDefinition, ThemeDensity, ThemeMetrics, ThemeMode, ThemePaletteDefinition, UiDocument,
    UiTextureAtlas, UiValue, Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
    WidgetLayoutCapability, WidgetLayoutDescriptor,
};

use crate::canvas_widget::StudioCanvasWidget;
use crate::mock_graphs::MockDomain;

pub const SHELL_XML: &str = include_str!("../ui/shell.eui.xml");
pub const STUDIO_CSS: &str = include_str!("../ui/studio.eui.css");

/// 顶部 `WorkbenchTitleBar` 中的主题模式选择（对齐 `EUI_studio`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
    System,
}

impl ThemeChoice {
    pub fn resolved_mode(self, system_mode: ThemeMode) -> ThemeMode {
        match self {
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
            Self::System => system_mode,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Light => 0,
            Self::Dark => 1,
            Self::System => 2,
        }
    }

    pub fn label(self, system_mode: ThemeMode) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => match system_mode {
                ThemeMode::Light => "系统(浅)",
                ThemeMode::Dark => "系统(深)",
            },
        }
    }
}

/// 顶部 `WorkbenchTitleBar` 中的动效手感选择（对齐 `EUI_studio`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionChoice {
    #[default]
    FollowSystem,
    Tool,
    Expressive,
    Reduced,
}

impl MotionChoice {
    pub fn resolved_preset(self, system_reduced_motion: bool) -> MotionPreset {
        match self {
            Self::FollowSystem => {
                if system_reduced_motion {
                    MotionPreset::Reduced
                } else {
                    MotionPreset::Tool
                }
            }
            Self::Tool => MotionPreset::Tool,
            Self::Expressive => MotionPreset::Expressive,
            Self::Reduced => MotionPreset::Reduced,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "follow_system" => Some(Self::FollowSystem),
            "tool" => Some(Self::Tool),
            "expressive" => Some(Self::Expressive),
            "reduced" => Some(Self::Reduced),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::FollowSystem => 0,
            Self::Tool => 1,
            Self::Expressive => 2,
            Self::Reduced => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FollowSystem => "系统",
            Self::Tool => "利落",
            Self::Expressive => "弹簧",
            Self::Reduced => "减弱",
        }
    }
}

/// 场景元信息：把左侧导航 `Collapse`、中央 `WorkbenchViewGrid` 页签与右侧属性页签联动起来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneDescriptor {
    pub key: &'static str,
    pub nav_button_id: &'static str,
    pub collapse_group_key: &'static str,
    pub tab_title: &'static str,
    pub badge_text: &'static str,
    /// 打开该场景时右侧 `SecondarySideBar` 自动联动的推荐属性页。
    pub recommended_inspector_tab: &'static str,
    pub page: crate::StudioPage,
}

pub const SCENES: &[SceneDescriptor] = &[
    SceneDescriptor {
        key: "wire-lab",
        nav_button_id: "nav-wire-lab",
        collapse_group_key: "labs",
        tab_title: "Wire Lab",
        badge_text: "Wire Lab · 连线实验室",
        recommended_inspector_tab: "appearance",
        page: crate::StudioPage::WireLab,
    },
    SceneDescriptor {
        key: "theme-contrast",
        nav_button_id: "nav-theme-contrast",
        collapse_group_key: "labs",
        tab_title: "Theme Contrast",
        badge_text: "Theme Contrast · 深浅对比",
        recommended_inspector_tab: "appearance",
        page: crate::StudioPage::ThemeContrast,
    },
    SceneDescriptor {
        key: "text-zoom",
        nav_button_id: "nav-text-zoom",
        collapse_group_key: "labs",
        tab_title: "Text Zoom Lab",
        badge_text: "Text Zoom Lab · 文字缩放",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::TextZoomCompare,
    },
    SceneDescriptor {
        key: "domain-blueprint",
        nav_button_id: "nav-domain-blueprint",
        collapse_group_key: "domains",
        tab_title: "Blueprint Flow",
        badge_text: "Blueprint Flow · 蓝图流",
        recommended_inspector_tab: "appearance",
        page: crate::StudioPage::MultiDomain(MockDomain::BlueprintFlow),
    },
    SceneDescriptor {
        key: "domain-shader",
        nav_button_id: "nav-domain-shader",
        collapse_group_key: "domains",
        tab_title: "Shader Material",
        badge_text: "Shader Material · 材质图",
        recommended_inspector_tab: "appearance",
        page: crate::StudioPage::MultiDomain(MockDomain::ShaderMaterial),
    },
    SceneDescriptor {
        key: "domain-geometry",
        nav_button_id: "nav-domain-geometry",
        collapse_group_key: "domains",
        tab_title: "Geometry Nodes",
        badge_text: "Geometry Nodes · 几何节点",
        recommended_inspector_tab: "interaction",
        page: crate::StudioPage::MultiDomain(MockDomain::GeometryNodes),
    },
    SceneDescriptor {
        key: "stress-200",
        nav_button_id: "nav-stress-200",
        collapse_group_key: "stress",
        tab_title: "Stress 200n",
        badge_text: "压测 · 200 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(200),
    },
    SceneDescriptor {
        key: "stress-500",
        nav_button_id: "nav-stress-500",
        collapse_group_key: "stress",
        tab_title: "Stress 500n",
        badge_text: "压测 · 500 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(500),
    },
    SceneDescriptor {
        key: "stress-1000",
        nav_button_id: "nav-stress-1000",
        collapse_group_key: "stress",
        tab_title: "Stress 1k n",
        badge_text: "压测 · 1,000 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(1_000),
    },
    SceneDescriptor {
        key: "stress-2000",
        nav_button_id: "nav-stress-2000",
        collapse_group_key: "stress",
        tab_title: "Stress 2k n",
        badge_text: "压测 · 2,000 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(2_000),
    },
    SceneDescriptor {
        key: "stress-5000",
        nav_button_id: "nav-stress-5000",
        collapse_group_key: "stress",
        tab_title: "Stress 5k n",
        badge_text: "压测 · 5,000 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(5_000),
    },
    SceneDescriptor {
        key: "stress-10000",
        nav_button_id: "nav-stress-10000",
        collapse_group_key: "stress",
        tab_title: "Stress 10k n",
        badge_text: "压测 · 10,000 节点",
        recommended_inspector_tab: "perf",
        page: crate::StudioPage::StressNodes(10_000),
    },
];

pub fn scene_by_key(key: &str) -> Option<&'static SceneDescriptor> {
    SCENES.iter().find(|s| s.key == key)
}

pub fn scene_by_page(page: crate::StudioPage) -> &'static SceneDescriptor {
    SCENES.iter().find(|s| s.page == page).unwrap_or(&SCENES[0])
}

/// 解析深浅 Mica/Fluent 主题与 `MotionPreset`（对齐 `EUI_studio`）。
pub fn resolve_theme(mode: ThemeMode, motion_preset: MotionPreset) -> eui::Theme {
    let mut def = match mode {
        ThemeMode::Dark => {
            let mut d = ThemeDefinition::dark();
            d.palette = ThemePaletteDefinition {
                shell: SrgbColor::rgb(0x18, 0x1f, 0x2c),
                canvas: SrgbColor::rgb(0x0d, 0x10, 0x17),
                surface: SrgbColor::rgb(0x15, 0x1b, 0x26),
                elevated: SrgbColor::rgb(0x20, 0x29, 0x3a),
                field: SrgbColor::rgb(0x10, 0x15, 0x20),
                border: SrgbColor::rgb(0x2c, 0x3a, 0x52),
                text: SrgbColor::rgb(0xe8, 0xed, 0xf6),
                muted: SrgbColor::rgb(0x94, 0xa3, 0xb8),
                accent: SrgbColor::rgb(0x25, 0x63, 0xeb),
                on_accent: SrgbColor::rgb(0xff, 0xff, 0xff),
                success: SrgbColor::rgb(0x4a, 0xde, 0x80),
                warning: SrgbColor::rgb(0xfb, 0xbf, 0x24),
                danger: SrgbColor::rgb(0xdc, 0x26, 0x26),
            };
            d
        }
        ThemeMode::Light => {
            let mut d = ThemeDefinition::light();
            d.palette = ThemePaletteDefinition {
                shell: SrgbColor::rgb(0xdc, 0xe4, 0xf0),
                canvas: SrgbColor::rgb(0xe9, 0xef, 0xf6),
                surface: SrgbColor::rgb(0xff, 0xff, 0xff),
                elevated: SrgbColor::rgb(0xe5, 0xed, 0xf7),
                field: SrgbColor::rgb(0xf3, 0xf6, 0xfb),
                border: SrgbColor::rgb(0xc3, 0xd0, 0xe2),
                text: SrgbColor::rgb(0x17, 0x23, 0x3a),
                muted: SrgbColor::rgb(0x51, 0x63, 0x7c),
                accent: SrgbColor::rgb(0x25, 0x63, 0xeb),
                on_accent: SrgbColor::rgb(0xff, 0xff, 0xff),
                success: SrgbColor::rgb(0x16, 0xa3, 0x4a),
                warning: SrgbColor::rgb(0xd9, 0x77, 0x06),
                danger: SrgbColor::rgb(0xdc, 0x26, 0x26),
            };
            d
        }
    };
    def.density = ThemeDensity::Compact;
    def.metrics = ThemeMetrics::for_density(ThemeDensity::Compact);
    def.resolve()
        .unwrap_or_else(|_| match mode {
            ThemeMode::Dark => eui::Theme::dark(),
            ThemeMode::Light => eui::Theme::light(),
        })
        .with_motion_preset(motion_preset)
}

/// 解析声明式 XML/CSS 构建完整的 `Workbench` UI，并返回 `(DeclarativeUi, 场景键 -> 画布 WidgetId 映射)`。
pub fn build_declarative_workbench(
    canvas_image_id: ExternalImageId,
    theme: eui::Theme,
) -> Result<(DeclarativeUi, BTreeMap<String, WidgetId>), DeclarativeError> {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories)?;

    // 注册自定义 `<GraphCanvasViewport>` 控件工厂，供 `<WorkbenchViewGrid>` 声明式嵌入 GPU 画布。
    let created_canvases: Rc<RefCell<BTreeMap<String, WidgetId>>> =
        Rc::new(RefCell::new(BTreeMap::new()));
    let created_ref = Rc::clone(&created_canvases);

    let mut canvas_desc = WidgetDescriptor::custom("GraphCanvasViewport");
    canvas_desc.properties = ["scene".to_owned()].into_iter().collect();
    factories.register_descriptor(canvas_desc, move |element, _style| {
        let scene_key = element.attribute("scene").unwrap_or("wire-lab").to_owned();
        let widget = StudioCanvasWidget::new(canvas_image_id);
        created_ref.borrow_mut().insert(scene_key, widget.id());
        Ok(Box::new(widget))
    })?;
    factories.register_layout_descriptor(
        "GraphCanvasViewport",
        WidgetLayoutDescriptor {
            capability: WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;

    let document = UiDocument::parse(SHELL_XML)?;
    let mut vm = BTreeMap::new();
    vm.insert(
        "studio.scene_badge".into(),
        UiValue::Text("Wire Lab · 连线实验室".into()),
    );
    vm.insert(
        "readout.wire".into(),
        UiValue::Text("W:1.00x(1.7px) σ:1.15 T:0.45 Tol:0.75px D:6".into()),
    );
    vm.insert(
        "readout.orb".into(),
        UiValue::Text("Orb:ON R:7.5px Tail:0.18 Spd:1.00x Glow:1.00x".into()),
    );
    vm.insert(
        "readout.grid".into(),
        UiValue::Text("Dots(弱化) · 次:0.11 主:0.21 轴:0.20 暗角:0.14".into()),
    );
    vm.insert(
        "readout.interaction".into(),
        UiValue::Text("留白:220 ω:16.0 · 磁吸:ON 排斥:ON".into()),
    );
    vm.insert(
        "readout.scene_stats".into(),
        UiValue::Text("当前场景：4 节点 · 7 连线".into()),
    );
    vm.insert(
        "readout.perf".into(),
        UiValue::Text("剔除:1 EZ:1 分层:1 自适应:1 增量:1 淡出:1 LOD:0.45x".into()),
    );
    vm.insert(
        "preset.status".into(),
        UiValue::Text("预设：默认暗色（弱化网格）".into()),
    );
    vm.insert(
        "preset.json".into(),
        UiValue::Text("点击右侧「导出 JSON」后可在此查看完整 StudioPreset JSON。".into()),
    );
    vm.insert(
        "telemetry.detail".into(),
        UiValue::Text("Telemetry 就绪 · 等待首帧采样...".into()),
    );
    vm.insert(
        "status.left".into(),
        UiValue::Text("Wire Lab · 深色 · 动效:系统 · 网格:Dots(弱化)".into()),
    );
    vm.insert(
        "status.right".into(),
        UiValue::Text("DC:0 · Segs:0 · VRAM:0.0MB".into()),
    );
    vm.insert(
        "test.drag_status".into(),
        UiValue::Text("左键:平移 · 弹簧 ω:16.0 刚度:96 · 拖拽画布或点回弹".into()),
    );
    vm.insert(
        "test.pin_field_status".into(),
        UiValue::Text("磁吸:ON 排斥:ON · 左键可拖动连线上 Reroute 点".into()),
    );
    vm.insert(
        "test.selection_stats".into(),
        UiValue::Text("已选: 1 节点 · 1 连线 · 点选/Shift加选/⌘反选".into()),
    );

    let font_atlas = Rc::new(RefCell::new(FontAtlas::default()));
    let image_atlas = Rc::new(RefCell::new(UiTextureAtlas::default()));
    let resources = DeclarativeUiResources::new(font_atlas, image_atlas);

    let mut declarative = DeclarativeUi::with_document_and_resources_and_theme(
        document, STUDIO_CSS, &factories, vm, theme, resources,
    )?;
    declarative.apply_bindings();

    let canvases = created_canvases.borrow().clone();
    Ok((declarative, canvases))
}
