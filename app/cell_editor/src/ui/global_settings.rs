use super::*;
use crate::global_preferences::{Appearance, GlobalPreferences, MotionPreference, RenderQuality};
use crate::i18n;
use crate::ui::appearance_card::AppearanceCard;
use eui::{
    Button, Checkbox, IconRef, Label, Modal, SegmentedControl, Select, SelectOption, Switch,
    TextInput, TreeNode, TreeNodeIcon, TreeView, Typography, UiScene,
};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Category {
    #[default]
    All,
    General,
    Appearance,
    Editor,
    Status,
    Accessibility,
    Interaction,
    Render,
    Mcp,
}

impl Category {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "all" => Some(Self::All),
            "general" => Some(Self::General),
            "appearance" => Some(Self::Appearance),
            "editor" => Some(Self::Editor),
            "status" => Some(Self::Status),
            "accessibility" => Some(Self::Accessibility),
            "interaction" => Some(Self::Interaction),
            "render" => Some(Self::Render),
            "mcp" => Some(Self::Mcp),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::General => "general",
            Self::Appearance => "appearance",
            Self::Editor => "editor",
            Self::Status => "status",
            Self::Accessibility => "accessibility",
            Self::Interaction => "interaction",
            Self::Render => "render",
            Self::Mcp => "mcp",
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            Self::All => "settings.category.all",
            Self::General => "settings.category.general",
            Self::Appearance => "settings.category.appearance",
            Self::Editor => "settings.category.editor",
            Self::Status => "settings.category.status",
            Self::Accessibility => "settings.category.accessibility",
            Self::Interaction => "settings.category.interaction",
            Self::Render => "settings.category.render",
            Self::Mcp => "settings.category.mcp",
        }
    }

    fn title(self) -> String {
        i18n::t(self.title_key())
    }

    fn includes(self, category: Self) -> bool {
        self == Self::All
            || self == category
            || (self == Self::Editor
                && matches!(
                    category,
                    Self::Status | Self::Accessibility | Self::Interaction
                ))
    }
}

const LANGUAGE_SEARCH_TEXT: &str =
    "常规 语言 中文 简体中文 英文 语言包 国际化 general language locale i18n chinese english pack";

fn language_matches_query(query: &str) -> bool {
    let contents = LANGUAGE_SEARCH_TEXT.to_lowercase();
    query.split_whitespace().all(|part| contents.contains(part))
}

const APPEARANCE_SEARCH_TEXT: &str =
    "外观 主题 浅色 深色 默认 配色 颜色 界面风格 appearance theme light dark default color";

fn appearance_matches_query(query: &str) -> bool {
    let contents = APPEARANCE_SEARCH_TEXT.to_lowercase();
    query.split_whitespace().all(|part| contents.contains(part))
}

const MOTION_PRESET_SEARCH_TEXT: &str = "外观 辅助功能 动效 手感 动效手感 动画 弹簧 跟随系统 利落工具 灵动弹簧 减弱动态 减弱动态效果 motion spring reduced tool expressive follow system macos accessibility";

fn motion_preset_matches_query(query: &str) -> bool {
    let contents = MOTION_PRESET_SEARCH_TEXT.to_lowercase();
    query.split_whitespace().all(|part| contents.contains(part))
}

const RENDER_QUALITY_SEARCH_TEXT: &str =
    "渲染 渲染质量 画质 质量 高 中 低 render quality high medium low performance 性能";

fn render_quality_matches_query(query: &str) -> bool {
    let contents = RENDER_QUALITY_SEARCH_TEXT.to_lowercase();
    query.split_whitespace().all(|part| contents.contains(part))
}

#[derive(Clone, Copy)]
enum Preference {
    Fps,
    Accessibility,
    BlueprintNodeGuides,
    BlueprintNodeSnapping,
    UiRealtime,
    SceneRealtime,
    UiOffscreen,
    UiSplitMesh,
    ModelRayTracing,
    McpEnabled,
    McpAllowWrite,
}

impl Preference {
    fn get(self, preferences: &GlobalPreferences) -> bool {
        match self {
            Self::Fps => preferences.show_status_fps,
            Self::Accessibility => preferences.native_accessibility,
            Self::BlueprintNodeGuides => preferences.blueprint_node_guides,
            Self::BlueprintNodeSnapping => preferences.blueprint_node_snapping,
            Self::UiRealtime => preferences.ui_realtime_rendering,
            Self::SceneRealtime => preferences.scene_realtime_rendering,
            Self::UiOffscreen => preferences.ui_offscreen_rendering,
            Self::UiSplitMesh => preferences.ui_split_mesh_output,
            Self::ModelRayTracing => preferences.model_preview_ray_tracing,
            Self::McpEnabled => preferences.mcp_enabled,
            Self::McpAllowWrite => preferences.mcp_allow_write,
        }
    }

    fn set(self, preferences: &mut GlobalPreferences, checked: bool) {
        *match self {
            Self::Fps => &mut preferences.show_status_fps,
            Self::Accessibility => &mut preferences.native_accessibility,
            Self::BlueprintNodeGuides => &mut preferences.blueprint_node_guides,
            Self::BlueprintNodeSnapping => &mut preferences.blueprint_node_snapping,
            Self::UiRealtime => &mut preferences.ui_realtime_rendering,
            Self::SceneRealtime => &mut preferences.scene_realtime_rendering,
            Self::UiOffscreen => &mut preferences.ui_offscreen_rendering,
            Self::UiSplitMesh => &mut preferences.ui_split_mesh_output,
            Self::ModelRayTracing => &mut preferences.model_preview_ray_tracing,
            Self::McpEnabled => &mut preferences.mcp_enabled,
            Self::McpAllowWrite => &mut preferences.mcp_allow_write,
        } = checked;
    }

    fn unavailable_reason(self) -> Option<String> {
        match self {
            Self::Accessibility if !cfg!(target_os = "macos") => {
                Some(i18n::t("settings.unavailable.macos_accessibility"))
            }
            Self::ModelRayTracing if !cfg!(feature = "pathtrace") => {
                Some(i18n::t("settings.unavailable.pathtrace"))
            }
            Self::McpEnabled | Self::McpAllowWrite
                if !cfg!(all(unix, not(target_arch = "wasm32"))) =>
            {
                Some(i18n::t("settings.unavailable.mcp"))
            }
            _ => None,
        }
    }

    fn i18n_slug(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::Accessibility => "accessibility",
            Self::BlueprintNodeGuides => "blueprint_node_guides",
            Self::BlueprintNodeSnapping => "blueprint_node_snapping",
            Self::UiRealtime => "ui_realtime",
            Self::SceneRealtime => "scene_realtime",
            Self::UiOffscreen => "ui_offscreen",
            Self::UiSplitMesh => "ui_split_mesh",
            Self::ModelRayTracing => "model_ray_tracing",
            Self::McpEnabled => "mcp_enabled",
            Self::McpAllowWrite => "mcp_allow_write",
        }
    }

    fn mode_keys(self) -> Option<[&'static str; 2]> {
        match self {
            Self::UiRealtime | Self::SceneRealtime => {
                Some(["settings.mode.on_demand", "settings.mode.realtime"])
            }
            Self::ModelRayTracing => Some(["settings.mode.raster", "settings.mode.pathtrace"]),
            Self::McpEnabled => Some(["settings.mode.disabled", "settings.mode.enabled"]),
            Self::McpAllowWrite => Some(["settings.mode.readonly", "settings.mode.writable"]),
            _ => None,
        }
    }

    fn requires_restart(self) -> bool {
        let _ = self;
        false
    }
}

struct Setting {
    preference: Preference,
    key: &'static str,
    category: Category,
    title: &'static str,
    description: &'static str,
    aliases: &'static str,
    mode: Option<[&'static str; 2]>,
}

impl Setting {
    fn localized_title(&self) -> String {
        let key = format!("settings.row.{}.title", self.preference.i18n_slug());
        let translated = i18n::t(&key);
        if translated == key {
            self.title.to_owned()
        } else {
            translated
        }
    }

    fn localized_description(&self) -> String {
        let key = format!("settings.row.{}.description", self.preference.i18n_slug());
        let translated = i18n::t(&key);
        if translated == key {
            self.description.to_owned()
        } else {
            translated
        }
    }

    fn matches(&self, query: &str) -> bool {
        let category = self.category.title();
        let parent = if Category::Editor.includes(self.category) {
            Category::Editor.title()
        } else {
            String::new()
        };
        let localized_title = self.localized_title();
        let localized_desc = self.localized_description();
        let contents = format!(
            "{category} {parent} {} {} {localized_title} {localized_desc} {}",
            self.title, self.description, self.aliases,
        )
        .to_lowercase();
        query.split_whitespace().all(|part| contents.contains(part))
    }
}

const SETTINGS: [Setting; 11] = [
    Setting {
        preference: Preference::Fps,
        key: "fps",
        category: Category::Status,
        title: "显示帧率（FPS）",
        description: "在底部状态栏显示当前帧率。",
        aliases: "performance frame rate status bar debug 性能 帧数",
        mode: None,
    },
    Setting {
        preference: Preference::Accessibility,
        key: "accessibility",
        category: Category::Accessibility,
        title: "启用原生无障碍",
        description: "允许屏幕阅读器读取编辑器的界面结构与控件状态。",
        aliases: "voiceover screen reader accessibility macOS",
        mode: None,
    },
    Setting {
        preference: Preference::BlueprintNodeGuides,
        key: "blueprint-node-guides",
        category: Category::Interaction,
        title: "蓝图节点参考线",
        description: "拖动蓝图节点时，显示与其他节点对齐的参考线。",
        aliases: "blueprint node drag alignment guides 辅助线 对齐线 拖拽",
        mode: None,
    },
    Setting {
        preference: Preference::BlueprintNodeSnapping,
        key: "blueprint-node-snapping",
        category: Category::Interaction,
        title: "蓝图节点吸附",
        description: "拖动蓝图节点接近对齐位置时，自动吸附到该位置。",
        aliases: "blueprint node drag alignment snap snapping 自动对齐 拖拽",
        mode: None,
    },
    Setting {
        preference: Preference::UiRealtime,
        key: "ui-realtime",
        category: Category::Render,
        title: "UI 实时渲染",
        description: "持续刷新 UI 编辑画布。关闭后，内容变化或交互时才刷新。",
        aliases: "real time realtime UI render UI实时渲染 连续 按需",
        mode: Some(["按需", "实时"]),
    },
    Setting {
        preference: Preference::SceneRealtime,
        key: "scene-realtime",
        category: Category::Render,
        title: "场景实时渲染",
        description: "持续刷新场景编辑视口。关闭后，场景变化或操作视口时才刷新。",
        aliases: "real time realtime Scene render 连续 按需",
        mode: Some(["按需", "实时"]),
    },
    Setting {
        preference: Preference::UiOffscreen,
        key: "ui-offscreen",
        category: Category::Render,
        title: "UI 离屏渲染",
        description: "将静态 UI 层和支持的面板离屏渲染到 GPU 纹理并在 3D 刷新时复用，立即生效。",
        aliases: "offscreen render GPU UI离屏渲染 离线渲染 缓存 贴图 web",
        mode: None,
    },
    Setting {
        preference: Preference::UiSplitMesh,
        key: "ui-split-mesh",
        category: Category::Render,
        title: "UI 双网格拆分输出",
        description: "将基础层与浮层拆分为独立网格输出，浮层动画时避免在 CPU 侧克隆基础网格，立即生效。",
        aliases: "split mesh overlay zero copy 双网格 拆分 浮层 零拷贝 性能",
        mode: None,
    },
    Setting {
        preference: Preference::ModelRayTracing,
        key: "model-ray-tracing",
        category: Category::Render,
        title: "模型预览光追",
        description: "使用光线追踪渲染模型预览。关闭后，模型预览使用常规渲染。",
        aliases: "model ray tracing pathtrace path tracing render 光线追踪 光线跟踪",
        mode: Some(["常规", "光追"]),
    },
    Setting {
        preference: Preference::McpEnabled,
        key: "mcp-enabled",
        category: Category::Mcp,
        title: "启用 MCP 自动化服务",
        description: "在本机启动 MCP Unix Socket 服务，供 AI 客户端和 cell_editor_cli 连接，立即生效。",
        aliases: "mcp automation bridge socket cli ai 自动化 服务",
        mode: Some(["已停用", "已启用"]),
    },
    Setting {
        preference: Preference::McpAllowWrite,
        key: "mcp-allow-write",
        category: Category::Mcp,
        title: "允许 MCP 写入与运行时调试",
        description: "允许已连接的 MCP 客户端修改项目、触发预览交互并控制运行时调试，立即生效。",
        aliases: "mcp write debug runtime edit 写入 调试 运行时 权限",
        mode: Some(["只读", "可写"]),
    },
];

#[derive(Clone, Copy)]
struct RowIds {
    row: WidgetId,
    modified_marker: WidgetId,
    category_visibility: WidgetId,
    category: WidgetId,
    title: WidgetId,
    description: WidgetId,
    restore_visibility: WidgetId,
    restore: WidgetId,
    switch: WidgetId,
    mode: Option<WidgetId>,
    restart_note: Option<WidgetId>,
}

#[derive(Clone, Copy)]
struct LanguageRowIds {
    row: WidgetId,
    modified_marker: WidgetId,
    category_visibility: WidgetId,
    category: WidgetId,
    title: WidgetId,
    description: WidgetId,
    pack_info: WidgetId,
    restore_visibility: WidgetId,
    restore: WidgetId,
    control: WidgetId,
}

#[derive(Clone, Copy)]
struct AppearanceRowIds {
    row: WidgetId,
    modified_marker: WidgetId,
    category_visibility: WidgetId,
    category: WidgetId,
    title: WidgetId,
    description: WidgetId,
    restore_visibility: WidgetId,
    restore: WidgetId,
    cards: [WidgetId; 3],
}

#[derive(Clone, Copy)]
struct MotionPresetRowIds {
    row: WidgetId,
    modified_marker: WidgetId,
    category_visibility: WidgetId,
    category: WidgetId,
    title: WidgetId,
    description: WidgetId,
    restore_visibility: WidgetId,
    restore: WidgetId,
    control: WidgetId,
}

#[derive(Clone, Copy)]
struct RenderQualityRowIds {
    row: WidgetId,
    modified_marker: WidgetId,
    category_visibility: WidgetId,
    category: WidgetId,
    title: WidgetId,
    description: WidgetId,
    restore_visibility: WidgetId,
    restore: WidgetId,
    control: WidgetId,
}

#[derive(Clone, Copy)]
struct McpInfoIds {
    visibility: WidgetId,
    status: WidgetId,
    endpoint: WidgetId,
    config: WidgetId,
    copy: WidgetId,
}

#[derive(Clone, Copy)]
pub(super) struct GlobalSettingsIds {
    pub(super) modal: WidgetId,
    title: WidgetId,
    search: WidgetId,
    filter: WidgetId,
    navigation: WidgetId,
    scroll: WidgetId,
    heading: WidgetId,
    summary: WidgetId,
    empty_visibility: WidgetId,
    empty: WidgetId,
    message: WidgetId,
    close: WidgetId,
    language: LanguageRowIds,
    appearance: AppearanceRowIds,
    motion_preset: MotionPresetRowIds,
    render_quality: RenderQualityRowIds,
    rows: [RowIds; SETTINGS.len()],
    mcp_info: McpInfoIds,
}

impl GlobalSettingsIds {
    pub(super) fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            let name = format!("global-settings-{name}");
            output.id(&name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellEditor".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        let row = |setting: &Setting| -> Result<RowIds, DeclarativeError> {
            let key = setting.key;
            let part = |suffix: &str| id(&format!("{key}-{suffix}"));
            Ok(RowIds {
                row: part("row")?,
                modified_marker: part("modified-marker")?,
                category_visibility: part("category-visible")?,
                category: part("category")?,
                title: part("title")?,
                description: part("description")?,
                restore_visibility: part("restore-visible")?,
                restore: part("restore")?,
                switch: id(key)?,
                mode: setting.mode.map(|_| part("mode")).transpose()?,
                restart_note: setting
                    .preference
                    .requires_restart()
                    .then(|| part("restart-note"))
                    .transpose()?,
            })
        };
        let [
            first,
            second,
            third,
            fourth,
            fifth,
            sixth,
            seventh,
            eighth,
            ninth,
            tenth,
            eleventh,
        ] = &SETTINGS;
        Ok(Self {
            modal: id("modal")?,
            title: id("title")?,
            search: id("search")?,
            filter: id("modified")?,
            navigation: id("navigation")?,
            scroll: id("scroll")?,
            heading: id("heading")?,
            summary: id("summary")?,
            empty_visibility: id("empty-visible")?,
            empty: id("empty")?,
            message: id("message")?,
            close: id("close")?,
            language: LanguageRowIds {
                row: id("language-row")?,
                modified_marker: id("language-modified-marker")?,
                category_visibility: id("language-category-visible")?,
                category: id("language-category")?,
                title: id("language-title")?,
                description: id("language-description")?,
                pack_info: id("language-pack-info")?,
                restore_visibility: id("language-restore-visible")?,
                restore: id("language-restore")?,
                control: id("language")?,
            },
            appearance: AppearanceRowIds {
                row: id("appearance-row")?,
                modified_marker: id("appearance-modified-marker")?,
                category_visibility: id("appearance-category-visible")?,
                category: id("appearance-category")?,
                title: id("appearance-title")?,
                description: id("appearance-description")?,
                restore_visibility: id("appearance-restore-visible")?,
                restore: id("appearance-restore")?,
                cards: [
                    id("appearance-default")?,
                    id("appearance-light")?,
                    id("appearance-dark")?,
                ],
            },
            motion_preset: MotionPresetRowIds {
                row: id("motion-preset-row")?,
                modified_marker: id("motion-preset-modified-marker")?,
                category_visibility: id("motion-preset-category-visible")?,
                category: id("motion-preset-category")?,
                title: id("motion-preset-title")?,
                description: id("motion-preset-description")?,
                restore_visibility: id("motion-preset-restore-visible")?,
                restore: id("motion-preset-restore")?,
                control: id("motion-preset")?,
            },
            render_quality: RenderQualityRowIds {
                row: id("render-quality-row")?,
                modified_marker: id("render-quality-modified-marker")?,
                category_visibility: id("render-quality-category-visible")?,
                category: id("render-quality-category")?,
                title: id("render-quality-title")?,
                description: id("render-quality-description")?,
                restore_visibility: id("render-quality-restore-visible")?,
                restore: id("render-quality-restore")?,
                control: id("render-quality")?,
            },
            rows: [
                row(first)?,
                row(second)?,
                row(third)?,
                row(fourth)?,
                row(fifth)?,
                row(sixth)?,
                row(seventh)?,
                row(eighth)?,
                row(ninth)?,
                row(tenth)?,
                row(eleventh)?,
            ],
            mcp_info: McpInfoIds {
                visibility: id("mcp-info-visible")?,
                status: id("mcp-status")?,
                endpoint: id("mcp-endpoint")?,
                config: id("mcp-config")?,
                copy: id("mcp-copy")?,
            },
        })
    }

    fn prepare_rows(&self, scene: &mut UiScene) {
        label(scene, self.title, &i18n::t("settings.title"));
        update::<TextInput>(scene, self.search, |field| {
            field.set_placeholder(i18n::t("settings.search.placeholder"));
        });
        update::<Button>(scene, self.close, |button| {
            button.set_label(i18n::t("settings.done"));
        });
        update::<TreeView>(scene, self.navigation, |tree| {
            let mut editor =
                TreeNode::new(Category::Editor.title()).with_key(Category::Editor.key());
            editor.children = vec![
                TreeNode::new(Category::Status.title()).with_key(Category::Status.key()),
                TreeNode::new(Category::Accessibility.title())
                    .with_key(Category::Accessibility.key()),
                TreeNode::new(Category::Interaction.title()).with_key(Category::Interaction.key()),
            ];
            tree.set_roots(vec![
                TreeNode::new(Category::All.title())
                    .with_key(Category::All.key())
                    .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                        "cell/navigation/list-view",
                    ))),
                TreeNode::new(Category::General.title())
                    .with_key(Category::General.key())
                    .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                        "cell/editor/settings",
                    ))),
                TreeNode::new(Category::Appearance.title())
                    .with_key(Category::Appearance.key())
                    .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                        "cell/widgets/color-picker",
                    ))),
                editor,
                TreeNode::new(Category::Render.title())
                    .with_key(Category::Render.key())
                    .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                        "cell/editor/view-trace",
                    ))),
                TreeNode::new(Category::Mcp.title())
                    .with_key(Category::Mcp.key())
                    .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                        "cell/editor/mcp",
                    ))),
            ]);
        });

        let language_title = i18n::t("settings.language.title");
        label(scene, self.language.category, &Category::General.title());
        label(scene, self.language.title, &language_title);
        update::<Typography>(scene, self.language.description, |description| {
            description.set_text(i18n::t("settings.language.description"));
        });
        update::<Button>(scene, self.language.restore, |button| {
            button.set_semantics_label(Some(i18n::t_args(
                "settings.restore_default_item",
                &[("item", &language_title)],
            )));
        });

        let appearance_title = i18n::t("settings.appearance.title");
        label(
            scene,
            self.appearance.category,
            &Category::Appearance.title(),
        );
        label(scene, self.appearance.title, &appearance_title);
        update::<Typography>(scene, self.appearance.description, |description| {
            description.set_text(i18n::t("settings.appearance.description"));
        });
        update::<Button>(scene, self.appearance.restore, |button| {
            button.set_semantics_label(Some(i18n::t_args(
                "settings.restore_default_item",
                &[("item", &appearance_title)],
            )));
        });

        let motion_title = i18n::t("settings.motion_preset.title");
        label(
            scene,
            self.motion_preset.category,
            &Category::Appearance.title(),
        );
        label(scene, self.motion_preset.title, &motion_title);
        update::<Typography>(scene, self.motion_preset.description, |description| {
            description.set_text(i18n::t("settings.motion_preset.description"));
        });
        update::<Button>(scene, self.motion_preset.restore, |button| {
            button.set_semantics_label(Some(i18n::t_args(
                "settings.restore_default_item",
                &[("item", &motion_title)],
            )));
        });
        update::<SegmentedControl>(scene, self.motion_preset.control, |control| {
            control.set_semantics_label(Some(motion_title.clone()));
        });

        let quality_title = i18n::t("settings.render_quality.title");
        label(
            scene,
            self.render_quality.category,
            &Category::Render.title(),
        );
        label(scene, self.render_quality.title, &quality_title);
        update::<Typography>(scene, self.render_quality.description, |description| {
            description.set_text(i18n::t("settings.render_quality.description"));
        });
        update::<Button>(scene, self.render_quality.restore, |button| {
            button.set_semantics_label(Some(i18n::t_args(
                "settings.restore_default_item",
                &[("item", &quality_title)],
            )));
        });
        update::<SegmentedControl>(scene, self.render_quality.control, |control| {
            control.set_semantics_label(Some(quality_title.clone()));
        });

        for (setting, row) in SETTINGS.iter().zip(self.rows) {
            let unavailable = setting.preference.unavailable_reason();
            let title = setting.localized_title();
            let desc = setting.localized_description();
            label(scene, row.category, &setting.category.title());
            label(scene, row.title, &title);
            update::<Typography>(scene, row.description, |description| {
                description.set_text(unavailable.as_deref().unwrap_or(&desc));
            });
            update::<Switch>(scene, row.switch, |control| {
                control.set_semantics_label(Some(title.clone()));
                control.set_enabled(unavailable.is_none());
            });
            if let Some(id) = row.restart_note {
                visible(scene, id, unavailable.is_none());
            }
            update::<Button>(scene, row.restore, |button| {
                button.set_semantics_label(Some(i18n::t_args(
                    "settings.restore_default_item",
                    &[("item", &title)],
                )));
            });
        }
    }
}

struct McpRuntimeInfo {
    running: bool,
    instance_id: Option<String>,
    endpoint: String,
    env_write_forced: bool,
    config_json: String,
}

fn mcp_cli_command_path() -> String {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("cell_editor_cli");
        if sibling.is_file() {
            return sibling.display().to_string();
        }
    }
    "cell_editor_cli".into()
}

fn mcp_client_config_json() -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "cell_editor": {
                "command": mcp_cli_command_path(),
                "args": ["mcp"]
            }
        }
    }))
    .unwrap_or_default()
}

#[derive(Default)]
pub(super) struct GlobalSettingsState {
    pub(super) preferences: GlobalPreferences,
    system_reduced_motion: bool,
    category: Category,
    modified_only: bool,
    query: String,
    startup_restart_preferences: Option<bool>,
    notice: String,
    pending_clipboard: Option<String>,
}

impl GlobalSettingsState {
    pub(super) fn native_accessibility(&self) -> bool {
        self.preferences.native_accessibility
    }

    pub(super) fn set_system_reduced_motion(&mut self, reduced_motion: bool) {
        self.system_reduced_motion = reduced_motion;
    }

    pub(super) fn record_startup_preferences(&mut self, preferences: &GlobalPreferences) {
        self.startup_restart_preferences = Some(Self::restart_preferences(preferences));
    }

    pub(super) fn take_clipboard_text(&mut self) -> Option<String> {
        self.pending_clipboard.take()
    }

    fn restart_preferences(_preferences: &GlobalPreferences) -> bool {
        false
    }

    fn restart_pending(&self) -> bool {
        self.startup_restart_preferences
            .is_some_and(|startup| startup != Self::restart_preferences(&self.preferences))
    }

    fn filtering(&self) -> bool {
        self.modified_only || !self.query.is_empty()
    }

    fn shows(&self, setting: &Setting, modified: bool) -> bool {
        if self.filtering() {
            (!self.modified_only || modified) && setting.matches(&self.query)
        } else {
            self.category.includes(setting.category)
        }
    }

    fn shows_language(&self, modified: bool) -> bool {
        if self.filtering() {
            (!self.modified_only || modified) && language_matches_query(&self.query)
        } else {
            self.category.includes(Category::General)
        }
    }

    fn shows_appearance(&self, modified: bool) -> bool {
        if self.filtering() {
            (!self.modified_only || modified) && appearance_matches_query(&self.query)
        } else {
            self.category.includes(Category::Appearance)
        }
    }

    fn shows_motion_preset(&self, modified: bool) -> bool {
        if self.filtering() {
            (!self.modified_only || modified) && motion_preset_matches_query(&self.query)
        } else {
            self.category.includes(Category::Appearance)
        }
    }

    fn shows_render_quality(&self, modified: bool) -> bool {
        if self.filtering() {
            (!self.modified_only || modified) && render_quality_matches_query(&self.query)
        } else {
            self.category.includes(Category::Render)
        }
    }

    fn render(&self, ids: GlobalSettingsIds, scene: &mut UiScene, mcp_info: &McpRuntimeInfo) {
        let defaults = GlobalPreferences::default();
        let mut total_modified = 0;
        let mut total_visible = 0;
        let mut mcp_rows_visible = false;

        let language_modified = self.preferences.language != defaults.language;
        total_modified += usize::from(language_modified);
        let language_shown = self.shows_language(language_modified);
        total_visible += usize::from(language_shown);
        visible(scene, ids.language.row, language_shown);
        set_visibility(
            scene,
            ids.language.modified_marker,
            if language_modified {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            },
        );
        visible(
            scene,
            ids.language.category_visibility,
            self.filtering() || self.category == Category::All,
        );
        visible(scene, ids.language.restore_visibility, language_modified);
        let available_locales = i18n::available_locales();
        let active_meta = i18n::active_pack_meta();
        let source_label = match active_meta.source {
            i18n::LanguagePackSource::Builtin => i18n::t("settings.language.source.builtin"),
            i18n::LanguagePackSource::External => i18n::t("settings.language.source.external"),
        };
        let pack_dir = i18n::external_packs_location_hint();
        let pack_info = i18n::t_args(
            "settings.language.pack_info",
            &[
                ("name", &active_meta.native_name),
                ("locale", &active_meta.locale),
                ("version", &active_meta.version),
                ("source", &source_label),
                ("dir", &pack_dir),
            ],
        );
        label(scene, ids.language.pack_info, &pack_info);
        update::<Select>(scene, ids.language.control, |select| {
            let options = available_locales
                .iter()
                .map(|meta| SelectOption::new(meta.locale.clone(), meta.dropdown_label()))
                .collect();
            select.set_option_items(options);
            select.set_value(Some(active_meta.locale.as_str()));
        });

        let appearance_modified = self.preferences.appearance != defaults.appearance;
        total_modified += usize::from(appearance_modified);
        let appearance_shown = self.shows_appearance(appearance_modified);
        total_visible += usize::from(appearance_shown);
        visible(scene, ids.appearance.row, appearance_shown);
        set_visibility(
            scene,
            ids.appearance.modified_marker,
            if appearance_modified {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            },
        );
        visible(
            scene,
            ids.appearance.category_visibility,
            self.filtering() || self.category == Category::All,
        );
        visible(
            scene,
            ids.appearance.restore_visibility,
            appearance_modified,
        );
        for (appearance, card_id) in Appearance::ALL.into_iter().zip(ids.appearance.cards) {
            update::<AppearanceCard>(scene, card_id, |card| {
                card.set_selected(self.preferences.appearance == appearance);
            });
        }

        let motion_preset_modified = self.preferences.motion_preset != defaults.motion_preset;
        total_modified += usize::from(motion_preset_modified);
        let motion_preset_shown = self.shows_motion_preset(motion_preset_modified);
        total_visible += usize::from(motion_preset_shown);
        visible(scene, ids.motion_preset.row, motion_preset_shown);
        set_visibility(
            scene,
            ids.motion_preset.modified_marker,
            if motion_preset_modified {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            },
        );
        visible(
            scene,
            ids.motion_preset.category_visibility,
            self.filtering() || self.category == Category::All,
        );
        visible(
            scene,
            ids.motion_preset.restore_visibility,
            motion_preset_modified,
        );
        let motion_description = if self.system_reduced_motion {
            if self.preferences.motion_preset == MotionPreference::FollowSystem {
                i18n::t("settings.motion_preset.description_system_reduced_follow")
            } else {
                i18n::t("settings.motion_preset.description_system_reduced_override")
            }
        } else {
            i18n::t("settings.motion_preset.description")
        };
        update::<Typography>(scene, ids.motion_preset.description, |description| {
            description.set_text(motion_description);
        });
        update::<SegmentedControl>(scene, ids.motion_preset.control, |control| {
            control.set_selected_index(self.preferences.motion_preset.index());
        });

        let render_quality_modified = self.preferences.render_quality != defaults.render_quality;
        total_modified += usize::from(render_quality_modified);
        let render_quality_shown = self.shows_render_quality(render_quality_modified);
        total_visible += usize::from(render_quality_shown);
        visible(scene, ids.render_quality.row, render_quality_shown);
        set_visibility(
            scene,
            ids.render_quality.modified_marker,
            if render_quality_modified {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            },
        );
        visible(
            scene,
            ids.render_quality.category_visibility,
            self.filtering() || self.category == Category::All,
        );
        visible(
            scene,
            ids.render_quality.restore_visibility,
            render_quality_modified,
        );
        update::<SegmentedControl>(scene, ids.render_quality.control, |control| {
            control.set_selected_index(self.preferences.render_quality.index());
        });

        for (setting, row) in SETTINGS.iter().zip(ids.rows) {
            let checked = setting.preference.get(&self.preferences);
            let modified = checked != setting.preference.get(&defaults);
            let available = setting.preference.unavailable_reason().is_none();
            total_modified += usize::from(modified);
            let shown = self.shows(setting, modified);
            total_visible += usize::from(shown);
            if shown && setting.category == Category::Mcp {
                mcp_rows_visible = true;
            }
            visible(scene, row.row, shown);
            let marker = if modified {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            };
            set_visibility(scene, row.modified_marker, marker);
            visible(
                scene,
                row.category_visibility,
                self.filtering() || matches!(self.category, Category::All | Category::Editor),
            );
            visible(scene, row.restore_visibility, modified && available);
            update::<Switch>(scene, row.switch, |control| control.set_checked(checked));
            if let Some((id, mode)) = row.mode.zip(setting.mode) {
                let mode_text = if available {
                    if let Some(keys) = setting.preference.mode_keys() {
                        i18n::t(keys[usize::from(checked)])
                    } else {
                        mode[usize::from(checked)].to_owned()
                    }
                } else {
                    i18n::t("settings.mode.unavailable")
                };
                label(scene, id, &mode_text);
            }
        }
        let show_mcp_card = cfg!(all(unix, not(target_arch = "wasm32")))
            && ((!self.filtering() && self.category == Category::Mcp)
                || (self.filtering() && mcp_rows_visible));
        visible(scene, ids.mcp_info.visibility, show_mcp_card);
        if show_mcp_card {
            let write_mode = if self.preferences.mcp_allow_write {
                if mcp_info.env_write_forced {
                    "可写（环境变量同时生效）"
                } else {
                    "可写"
                }
            } else if mcp_info.env_write_forced {
                "可写（由 CELL_EDITOR_AUTOMATION_WRITE=1 强制开启）"
            } else {
                "只读"
            };
            let status_text = if mcp_info.running {
                let instance = mcp_info.instance_id.as_deref().unwrap_or("-");
                format!("状态：运行中 · 权限：{write_mode} · 实例：{instance}")
            } else {
                format!("状态：未启动 · 权限：{write_mode}")
            };
            let endpoint_text = if mcp_info.running {
                format!("Socket：{}", mcp_info.endpoint)
            } else {
                format!("注册目录：{}", mcp_info.endpoint)
            };
            label(scene, ids.mcp_info.status, &status_text);
            label(scene, ids.mcp_info.endpoint, &endpoint_text);
            update::<Typography>(scene, ids.mcp_info.config, |config| {
                config.set_text(mcp_info.config_json.as_str());
            });
        }
        update::<Checkbox>(scene, ids.filter, |filter| {
            filter.set_checked(self.modified_only);
            let count_str = total_modified.to_string();
            filter.set_label(if total_modified == 0 {
                i18n::t("settings.filter.modified")
            } else {
                i18n::t_args("settings.filter.modified_count", &[("count", &count_str)])
            });
        });
        update::<TreeView>(scene, ids.navigation, |tree| {
            if self.filtering() {
                tree.clear_selection();
            } else {
                let key = self.category.key();
                tree.set_selected_keys(&[key.to_owned()], Some(key));
            }
        });
        let heading = if !self.query.is_empty() {
            i18n::t("settings.heading.search")
        } else if self.modified_only {
            i18n::t("settings.heading.modified")
        } else {
            self.category.title()
        };
        label(scene, ids.heading, &heading);
        let visible_count_str = total_visible.to_string();
        let summary = if self.filtering() {
            i18n::t_args("settings.summary.count", &[("count", &visible_count_str)])
        } else if self.category == Category::General {
            i18n::t("settings.summary.general")
        } else if self.category == Category::Appearance {
            i18n::t("settings.summary.appearance")
        } else if self.category == Category::Render {
            i18n::t("settings.summary.render")
        } else if self.category == Category::Mcp {
            i18n::t("settings.summary.mcp")
        } else {
            i18n::t("settings.summary.default")
        };
        label(scene, ids.summary, &summary);
        visible(scene, ids.empty_visibility, total_visible == 0);
        if total_visible == 0 {
            let empty_text = if self.query.is_empty() {
                i18n::t("settings.empty.modified")
            } else {
                i18n::t("settings.empty.search")
            };
            label(scene, ids.empty, &empty_text);
        }
        label(scene, ids.message, self.notice.as_str());
    }
}

impl CellEditor {
    fn mcp_runtime_info(&self) -> McpRuntimeInfo {
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            let (running, instance_id, endpoint) = match &self.automation {
                Some(server) => {
                    let instance = server.instance();
                    (
                        true,
                        Some(instance.instance.clone()),
                        instance.socket.clone(),
                    )
                }
                None => {
                    let dir = std::env::var("CELL_EDITOR_AUTOMATION_DIR")
                        .unwrap_or_else(|_| "/tmp/cell-editor-baseline-1-<uid>".into());
                    (false, None, dir)
                }
            };
            let env_write_forced =
                std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value == "1");
            McpRuntimeInfo {
                running,
                instance_id,
                endpoint,
                env_write_forced,
                config_json: mcp_client_config_json(),
            }
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        {
            McpRuntimeInfo {
                running: false,
                instance_id: None,
                endpoint: "仅桌面版可用".into(),
                env_write_forced: false,
                config_json: mcp_client_config_json(),
            }
        }
    }

    pub(super) fn open_global_settings(&mut self) {
        match GlobalPreferences::load() {
            Ok(preferences) => self.present_global_settings(preferences),
            Err(error) => {
                self.set_status_left(format!("无法读取全局设置：{error}"));
            }
        }
    }

    pub(super) fn sync_blueprint_interaction_preferences(&self) {
        let preferences = &self.global_settings.preferences;
        self.blueprint_views.set_node_alignment(
            preferences.blueprint_node_guides,
            preferences.blueprint_node_snapping,
        );
    }

    pub(super) fn install_global_preferences(&mut self, preferences: GlobalPreferences) {
        self.inspector_host
            .ui
            .restore_collapse_memory(&preferences.inspector_collapse_memory);
        let resolved = i18n::set_locale(&preferences.language);
        self.global_settings.preferences = preferences;
        self.global_settings.preferences.language = resolved;
        self.sync_blueprint_interaction_preferences();
    }

    fn present_global_settings(&mut self, preferences: GlobalPreferences) {
        self.install_global_preferences(preferences);
        let state = &mut self.global_settings;
        state.category = Category::All;
        state.modified_only = false;
        state.query.clear();
        state.notice = if state.restart_pending() {
            i18n::t("settings.notice.restart_pending")
        } else {
            i18n::t("settings.notice.autosave")
        };

        let ids = self.ids.global_settings;
        let mcp_info = self.mcp_runtime_info();
        let scene = self.declarative.runtime_mut().scene_mut();
        ids.prepare_rows(scene);
        update::<TextInput>(scene, ids.search, |field| field.set_text_silent(""));
        update::<Modal>(scene, ids.modal, |modal| modal.set_visible(true));
        self.global_settings.render(ids, scene, &mcp_info);
        self.reset_global_settings_scroll();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(ids.search);
    }

    pub(super) fn handle_global_settings_action(&mut self, action: &eui::UiAction) -> bool {
        let ids = self.ids.global_settings;
        match (action.source, action.kind, &action.value) {
            (id, UiActionKind::Activated, _) if id == ids.close => {
                update::<Modal>(
                    self.declarative.runtime_mut().scene_mut(),
                    ids.modal,
                    |modal| {
                        modal.set_visible(false);
                    },
                );
                return true;
            }
            (id, UiActionKind::Activated, _) if id == ids.mcp_info.copy => {
                self.global_settings.pending_clipboard = Some(mcp_client_config_json());
                self.global_settings.notice = "已复制 MCP 配置 JSON 到剪贴板".into();
                self.render_global_settings();
                return true;
            }
            (id, UiActionKind::Dismissed, _) if id == ids.modal => return true,
            (id, UiActionKind::ValueChanged, UiActionValue::Text(query)) if id == ids.search => {
                self.global_settings.query = query.trim().to_lowercase();
            }
            (id, UiActionKind::ValueChanged, UiActionValue::Bool(checked)) if id == ids.filter => {
                self.global_settings.modified_only = *checked;
            }
            (
                id,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(locale)),
                    ..
                },
            ) if id == ids.language.control => {
                self.change_global_language(locale, None);
                return true;
            }
            (id, UiActionKind::SelectionChanged, UiActionValue::Selection { index, key })
                if id == ids.motion_preset.control =>
            {
                let motion_preset = match key {
                    Some(UiSelectionKey::Text(key)) => MotionPreference::from_key(key),
                    _ => MotionPreference::from_index(*index),
                };
                let Some(motion_preset) = motion_preset else {
                    return false;
                };
                self.change_global_motion_preset(motion_preset, None);
                return true;
            }
            (id, UiActionKind::SelectionChanged, UiActionValue::Selection { index, key })
                if id == ids.render_quality.control =>
            {
                let quality = match key {
                    Some(UiSelectionKey::Text(key)) => RenderQuality::from_key(key),
                    _ => RenderQuality::from_index(*index),
                };
                let Some(quality) = quality else {
                    return false;
                };
                self.change_global_render_quality(quality, None);
                return true;
            }
            (
                id,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                },
            ) if id == ids.navigation => {
                let Some(category) = Category::from_key(key) else {
                    return false;
                };
                self.global_settings.category = category;
                self.global_settings.modified_only = false;
                self.global_settings.query.clear();
                update::<TextInput>(
                    self.declarative.runtime_mut().scene_mut(),
                    ids.search,
                    |field| {
                        field.set_text_silent("");
                    },
                );
            }
            _ => {
                if action.kind == UiActionKind::Activated {
                    for (appearance, card_id) in
                        Appearance::ALL.into_iter().zip(ids.appearance.cards)
                    {
                        if action.source == card_id {
                            self.change_global_appearance(appearance, None);
                            return true;
                        }
                    }
                    if action.source == ids.language.restore {
                        self.change_global_language(
                            &GlobalPreferences::default().language,
                            Some(ids.language.control),
                        );
                        return true;
                    }
                    if action.source == ids.appearance.restore {
                        self.change_global_appearance(
                            GlobalPreferences::default().appearance,
                            Some(ids.appearance.cards[0]),
                        );
                        return true;
                    }
                    if action.source == ids.motion_preset.restore {
                        self.change_global_motion_preset(
                            GlobalPreferences::default().motion_preset,
                            Some(ids.motion_preset.control),
                        );
                        return true;
                    }
                    if action.source == ids.render_quality.restore {
                        self.change_global_render_quality(
                            GlobalPreferences::default().render_quality,
                            Some(ids.render_quality.control),
                        );
                        return true;
                    }
                }
                for (setting, row) in SETTINGS.iter().zip(ids.rows) {
                    if setting.preference.unavailable_reason().is_some() {
                        continue;
                    }
                    if action.source == row.switch
                        && action.kind == UiActionKind::ValueChanged
                        && let UiActionValue::Bool(checked) = action.value
                    {
                        self.change_global_setting(setting.preference, checked, None);
                        return true;
                    }
                    if action.source == row.restore && action.kind == UiActionKind::Activated {
                        let initial = setting.preference.get(&GlobalPreferences::default());
                        self.change_global_setting(setting.preference, initial, Some(row.switch));
                        return true;
                    }
                }
                return false;
            }
        }
        self.render_global_settings();
        self.reset_global_settings_scroll();
        true
    }

    fn change_global_language(&mut self, locale: &str, restored_control: Option<WidgetId>) {
        let resolved = i18n::set_locale(locale);
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if preferences.language != resolved {
                preferences.language = resolved.clone();
                preferences.save()?;
            }
            Ok(preferences)
        });
        match result {
            Ok(preferences) => {
                self.install_global_preferences(preferences);
                self.global_settings.notice = if self.global_settings.restart_pending() {
                    i18n::t("settings.notice.restart_pending")
                } else if restored_control.is_some() {
                    i18n::t("settings.notice.restored")
                } else {
                    i18n::t("settings.notice.saved")
                };
                let focused_widget = if self.global_settings.modified_only
                    && GlobalPreferences::default().language == resolved
                {
                    Some(self.ids.global_settings.filter)
                } else {
                    restored_control
                };
                if let Some(focused_widget) = focused_widget {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(focused_widget);
                }
            }
            Err(error) => {
                let err = error.to_string();
                self.global_settings.notice =
                    i18n::t_args("settings.notice.save_failed", &[("error", &err)]);
            }
        }
        let ids = self.ids.global_settings;
        ids.prepare_rows(self.declarative.runtime_mut().scene_mut());
        self.render_global_settings();
    }

    fn resolved_motion_preset(&self, preferences: &GlobalPreferences) -> eui::MotionPreset {
        preferences.resolved_motion_preset(
            self.global_settings.system_reduced_motion,
            crate::runtime_options::frozen().motion_preset_override,
        )
    }

    fn apply_global_theme_preferences(&mut self, preferences: &GlobalPreferences) {
        let preset = self.resolved_motion_preset(preferences);
        let theme = preferences.appearance.theme_with_motion(preset);
        if let Err(error) = self.set_theme(theme) {
            log::warn!("切换编辑器主题与动效预设失败：{error}");
        }
    }

    #[cfg(test)]
    fn apply_global_appearance_preference(&mut self, appearance: Appearance) {
        let preset = self.resolved_motion_preset(&self.global_settings.preferences);
        if let Err(error) = self.set_theme(appearance.theme_with_motion(preset)) {
            log::warn!("切换编辑器外观主题失败：{error}");
        }
    }

    pub(super) fn sync_system_reduced_motion(&mut self, reduced_motion: bool) -> bool {
        if self.global_settings.system_reduced_motion == reduced_motion {
            return false;
        }
        self.global_settings.system_reduced_motion = reduced_motion;
        let preferences = self.global_settings.preferences.clone();
        let resolved = self.resolved_motion_preset(&preferences);
        let mut changed = false;
        if self.declarative.theme().motion.preset != resolved {
            self.apply_global_theme_preferences(&preferences);
            changed = true;
        }
        let modal_visible = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.global_settings.modal, |w| w.visibility())
            == Some(eui::WidgetVisibility::Visible);
        if modal_visible {
            self.render_global_settings();
            changed = true;
        }
        changed
    }

    fn change_global_motion_preset(
        &mut self,
        motion_preset: MotionPreference,
        restored_control: Option<WidgetId>,
    ) {
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if preferences.motion_preset != motion_preset {
                preferences.motion_preset = motion_preset;
                preferences.save()?;
            }
            Ok(preferences)
        });
        match result {
            Ok(preferences) => {
                self.apply_global_theme_preferences(&preferences);
                self.install_global_preferences(preferences);
                self.global_settings.notice = if self.global_settings.restart_pending() {
                    "已保存 · 有更改将在重启后生效"
                } else if restored_control.is_some() {
                    "已恢复默认值"
                } else {
                    "已自动保存"
                }
                .into();
                let focused_widget = if self.global_settings.modified_only
                    && GlobalPreferences::default().motion_preset == motion_preset
                {
                    Some(self.ids.global_settings.filter)
                } else {
                    restored_control
                };
                if let Some(focused_widget) = focused_widget {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(focused_widget);
                }
            }
            Err(error) => {
                self.global_settings.notice = format!("保存失败：{error}");
            }
        }
        self.render_global_settings();
    }

    fn change_global_appearance(
        &mut self,
        appearance: Appearance,
        restored_card: Option<WidgetId>,
    ) {
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if preferences.appearance != appearance {
                preferences.appearance = appearance;
                preferences.save()?;
            }
            Ok(preferences)
        });
        match result {
            Ok(preferences) => {
                self.apply_global_theme_preferences(&preferences);
                self.install_global_preferences(preferences);
                self.global_settings.notice = if self.global_settings.restart_pending() {
                    "已保存 · 有更改将在重启后生效"
                } else if restored_card.is_some() {
                    "已恢复默认值"
                } else {
                    "已自动保存"
                }
                .into();
                let focused_widget = if self.global_settings.modified_only
                    && GlobalPreferences::default().appearance == appearance
                {
                    Some(self.ids.global_settings.filter)
                } else {
                    restored_card
                };
                if let Some(focused_widget) = focused_widget {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(focused_widget);
                }
            }
            Err(error) => {
                self.global_settings.notice = format!("保存失败：{error}");
            }
        }
        self.render_global_settings();
    }

    fn change_global_render_quality(
        &mut self,
        render_quality: RenderQuality,
        restored_control: Option<WidgetId>,
    ) {
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if preferences.render_quality != render_quality {
                preferences.render_quality = render_quality;
                preferences.save()?;
            }
            Ok(preferences)
        });
        match result {
            Ok(preferences) => {
                self.apply_global_rendering_preferences(&preferences);
                self.install_global_preferences(preferences);
                self.global_settings.notice = if self.global_settings.restart_pending() {
                    "已保存 · 有更改将在重启后生效"
                } else if restored_control.is_some() {
                    "已恢复默认值"
                } else {
                    "已自动保存"
                }
                .into();
                let focused_widget = if self.global_settings.modified_only
                    && GlobalPreferences::default().render_quality == render_quality
                {
                    Some(self.ids.global_settings.filter)
                } else {
                    restored_control
                };
                if let Some(focused_widget) = focused_widget {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(focused_widget);
                }
            }
            Err(error) => {
                self.global_settings.notice = format!("保存失败：{error}");
            }
        }
        self.render_global_settings();
    }

    fn change_global_setting(
        &mut self,
        preference: Preference,
        checked: bool,
        restored_switch: Option<WidgetId>,
    ) {
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if preference.get(&preferences) != checked {
                preference.set(&mut preferences, checked);
                preferences.save()?;
            }
            Ok(preferences)
        });
        match result {
            Ok(preferences) => {
                self.set_status_fps_visible(preferences.show_status_fps);
                self.apply_global_rendering_preferences(&preferences);
                self.apply_global_mcp_preferences(&preferences);
                self.install_global_preferences(preferences);
                self.global_settings.notice = if self.global_settings.restart_pending() {
                    "已保存 · 有更改将在重启后生效"
                } else if restored_switch.is_some() {
                    "已恢复默认值"
                } else {
                    "已自动保存"
                }
                .into();
                let focused_widget = if self.global_settings.modified_only
                    && preference.get(&GlobalPreferences::default()) == checked
                {
                    Some(self.ids.global_settings.filter)
                } else {
                    restored_switch
                };
                if let Some(focused_widget) = focused_widget {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .request_focus(focused_widget);
                }
            }
            Err(error) => {
                self.global_settings.notice = format!("保存失败：{error}");
            }
        }
        self.render_global_settings();
    }

    fn render_global_settings(&mut self) {
        let mcp_info = self.mcp_runtime_info();
        self.global_settings.render(
            self.ids.global_settings,
            self.declarative.runtime_mut().scene_mut(),
            &mcp_info,
        );
    }

    fn reset_global_settings_scroll(&mut self) {
        update::<eui::widgets::ScrollView>(
            self.declarative.runtime_mut().scene_mut(),
            self.ids.global_settings.scroll,
            |scroll| scroll.set_scroll_offset(Vec2::ZERO),
        );
    }
}

fn update<T: 'static>(scene: &mut UiScene, id: WidgetId, operation: impl FnOnce(&mut T)) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        operation(widget.as_any_mut().downcast_mut::<T>().unwrap());
    });
}

fn label(scene: &mut UiScene, id: WidgetId, value: &str) {
    update::<Label>(scene, id, |label| label.set_text(value));
}

fn visible(scene: &mut UiScene, id: WidgetId, shown: bool) {
    let state = if shown {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    };
    set_visibility(scene, id, state);
}

fn set_visibility(scene: &mut UiScene, id: WidgetId, state: eui::WidgetVisibility) {
    if scene.with_widget(id, |widget| widget.visibility()) != Some(state) {
        update::<eui::Visibility>(scene, id, |widget| {
            widget.set_visibility(state);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::UiAction;

    #[test]
    fn global_settings_restore_buttons_use_compact_borderless_highlights() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences::default());
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        let scene = app.declarative.runtime().scene();
        for row in app.ids.global_settings.rows {
            scene
                .with_widget(row.restore, |widget| {
                    let style = widget.as_any().downcast_ref::<Button>().unwrap().style();
                    assert_eq!(style.min_size, Vec2::splat(24.0));
                    assert_eq!(style.normal.background.a(), 0);
                    for visual in [style.normal, style.hover, style.focus, style.pressed] {
                        assert!(visual.border_color.is_none());
                    }
                    assert_ne!(style.hover.background, style.normal.background);
                    assert_eq!(style.focus.background, style.hover.background);
                })
                .unwrap();
        }
    }

    #[test]
    fn global_settings_keeps_aligned_switches_in_a_short_window() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences {
            show_status_fps: true,
            ..GlobalPreferences::default()
        });
        app.runtime_mut().render(Vec2::new(700.0, 480.0));

        let ids = app.ids.global_settings;
        let scene = app.declarative.runtime().scene();
        let bounds = |id| scene.with_widget(id, |widget| widget.bounds()).unwrap();
        let title = app
            .declarative
            .output()
            .id("global-settings-title")
            .unwrap();
        let viewport = bounds(ids.scroll);
        let right = bounds(ids.rows[0].switch).max.x;
        assert!(viewport.height() > 160.0);
        assert_eq!(bounds(ids.search).height(), 36.0);
        assert_eq!(bounds(ids.close).height(), 30.0);
        assert_eq!(bounds(ids.close).width(), 64.0);
        assert!(bounds(title).max.y < bounds(ids.search).min.y);
        assert!(bounds(ids.search).max.y < viewport.min.y);
        assert!(bounds(ids.close).min.y >= viewport.max.y);
        assert!(right <= viewport.max.x && right > viewport.min.x + viewport.width() * 0.5);
        for row in ids.rows {
            let switch = bounds(row.switch);
            assert!((switch.max.x - right).abs() < 1.0);
            assert!(switch.width() >= 33.0);
        }
        assert!(bounds(ids.rows[5].switch).min.y > viewport.max.y);
    }

    fn visible_settings(app: &CellEditor) -> Vec<&'static str> {
        let scene = app.declarative.runtime().scene();
        SETTINGS
            .iter()
            .zip(app.ids.global_settings.rows)
            .filter_map(|(setting, row)| {
                (scene.with_widget(row.row, |widget| widget.visibility())
                    == Some(eui::WidgetVisibility::Visible))
                .then_some(setting.key)
            })
            .collect()
    }

    #[test]
    fn global_settings_search_filter_and_category_share_mounted_rows() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences {
            show_status_fps: true,
            scene_realtime_rendering: true,
            ..GlobalPreferences::default()
        });
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        assert_eq!(visible_settings(&app).len(), SETTINGS.len());

        let search = |query: &str| {
            UiAction::new(ids.search, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(query.into()))
        };
        assert!(app.handle_global_settings_action(&search("VOICEOVER")));
        assert_eq!(visible_settings(&app), ["accessibility"]);
        assert!(app.handle_global_settings_action(&search("  实时 渲染  ")));
        assert_eq!(visible_settings(&app), ["ui-realtime", "scene-realtime"]);
        assert!(
            app.handle_global_settings_action(
                &UiAction::new(ids.filter, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(true))
            )
        );
        assert_eq!(visible_settings(&app), ["scene-realtime"]);
        assert!(app.handle_global_settings_action(&search("找不到的设置")));
        assert!(visible_settings(&app).is_empty());
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("status".into())),
                }
            )
        ));
        assert_eq!(visible_settings(&app), ["fps"]);
        assert!(
            app.handle_global_settings_action(&UiAction::new(ids.close, UiActionKind::Activated))
        );
        let scene = app.declarative.runtime().scene();
        assert_eq!(
            scene.with_widget(ids.modal, |widget| widget.visibility()),
            Some(eui::WidgetVisibility::Collapsed)
        );
    }

    #[test]
    fn global_settings_interaction_switches_filter_and_restore_independently() {
        let mut app = CellEditor::new();
        let ids = app.ids.global_settings;
        let mut preferences = GlobalPreferences::default();
        let guides = "blueprint-node-guides";
        let snapping = "blueprint-node-snapping";
        let interaction = UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("interaction".into())),
            },
        );
        let modified = UiAction::new(ids.filter, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(true));
        for (show, snap) in [(true, false), (true, true), (false, true), (false, false)] {
            Preference::BlueprintNodeGuides.set(&mut preferences, show);
            Preference::BlueprintNodeSnapping.set(&mut preferences, snap);
            app.present_global_settings(preferences.clone());
            assert!(app.handle_global_settings_action(&interaction));
            assert_eq!(visible_settings(&app), [guides, snapping]);
            let scene = app.declarative.runtime().scene();
            let mut changed = Vec::new();
            for (key, checked, is_modified) in [(guides, show, !show), (snapping, snap, snap)] {
                let index = SETTINGS.iter().position(|s| s.key == key).unwrap();
                let row = ids.rows[index];
                assert_eq!(
                    scene.with_widget(row.switch, |w| w
                        .as_any()
                        .downcast_ref::<Switch>()
                        .unwrap()
                        .checked()),
                    Some(checked)
                );
                assert_eq!(
                    scene.with_widget(row.restore_visibility, |w| w.visibility()),
                    Some(if is_modified {
                        eui::WidgetVisibility::Visible
                    } else {
                        eui::WidgetVisibility::Collapsed
                    })
                );
                if is_modified {
                    changed.push(key);
                }
            }
            assert!(app.handle_global_settings_action(&modified));
            assert_eq!(visible_settings(&app), changed);
        }
        app.present_global_settings(GlobalPreferences::default());
        for (query, expected) in [("编辑器 参考线", guides), ("交互 吸附", snapping)] {
            assert!(
                app.handle_global_settings_action(
                    &UiAction::new(ids.search, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Text(query.into()))
                )
            );
            assert_eq!(visible_settings(&app), [expected]);
        }
    }

    #[test]
    fn global_settings_mcp_category_displays_info_and_copies_config() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences::default());
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("mcp".into())),
                }
            )
        ));
        assert_eq!(visible_settings(&app), ["mcp-enabled", "mcp-allow-write"]);
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            let scene = app.declarative.runtime().scene();
            assert_eq!(
                scene.with_widget(ids.mcp_info.visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
            assert!(app.handle_global_settings_action(&UiAction::new(
                ids.mcp_info.copy,
                UiActionKind::Activated
            )));
            let copied = app
                .global_settings
                .take_clipboard_text()
                .expect("MCP config JSON copied");
            let parsed: serde_json::Value = serde_json::from_str(&copied).unwrap();
            assert_eq!(parsed["mcpServers"]["cell_editor"]["args"][0], "mcp");
        }
    }

    #[test]
    fn accessibility_setting_is_live_without_restart() {
        assert!(!Preference::Accessibility.requires_restart());
        let mut state = GlobalSettingsState::default();
        let startup = GlobalPreferences {
            native_accessibility: false,
            ui_offscreen_rendering: true,
            ..GlobalPreferences::default()
        };
        state.record_startup_preferences(&startup);
        state.preferences = startup;
        assert!(!state.restart_pending());
        assert!(!state.native_accessibility());
        state.preferences.native_accessibility = true;
        assert!(!state.restart_pending());
        assert!(state.native_accessibility());
    }

    #[test]
    fn ui_offscreen_setting_is_available_and_live_on_desktop_and_web() {
        assert!(Preference::UiOffscreen.unavailable_reason().is_none());
        assert!(!Preference::UiOffscreen.requires_restart());
        assert!(Preference::UiSplitMesh.unavailable_reason().is_none());
        assert!(!Preference::UiSplitMesh.requires_restart());
    }

    #[test]
    fn global_settings_appearance_category_search_selection_and_live_theme() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences {
            appearance: Appearance::Light,
            ..GlobalPreferences::default()
        });
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        // 选中状态与修改标记同步
        {
            let scene = app.declarative.runtime().scene();
            assert_eq!(
                scene.with_widget(ids.appearance.row, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
            assert_eq!(
                scene.with_widget(ids.appearance.restore_visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
            for (expected, card_id) in [false, true, false].into_iter().zip(ids.appearance.cards) {
                let selected = scene
                    .with_widget(card_id, |w| {
                        w.as_any()
                            .downcast_ref::<AppearanceCard>()
                            .unwrap()
                            .is_selected()
                    })
                    .unwrap();
                assert_eq!(selected, expected);
            }
        }

        // 切换到外观分类只展示外观设置行
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("appearance".into())),
                }
            )
        ));
        assert!(visible_settings(&app).is_empty());
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.appearance.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );

        // 搜索关键词可命中外观行
        assert!(
            app.handle_global_settings_action(
                &UiAction::new(ids.search, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("深色".into()))
            )
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.appearance.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );

        // 三套外观实时切换主题生效
        for appearance in Appearance::ALL {
            app.apply_global_appearance_preference(appearance);
            assert_eq!(
                app.declarative.theme().palette.canvas,
                appearance.theme().palette.canvas
            );
        }
    }

    #[test]
    fn global_settings_general_category_sits_above_appearance_and_switches_language_live() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences::default());
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        // 导航树中「常规」位于「外观」正上方
        {
            let scene = app.declarative.runtime().scene();
            let root_keys: Vec<String> = scene
                .with_widget(ids.navigation, |w| {
                    w.as_any()
                        .downcast_ref::<TreeView>()
                        .unwrap()
                        .roots()
                        .iter()
                        .map(|node| node.key.clone())
                        .collect()
                })
                .unwrap();
            let general_idx = root_keys.iter().position(|k| k == "general").unwrap();
            let appearance_idx = root_keys.iter().position(|k| k == "appearance").unwrap();
            assert_eq!(general_idx + 1, appearance_idx);

            let selected_lang = scene
                .with_widget(ids.language.control, |w| {
                    w.as_any()
                        .downcast_ref::<Select>()
                        .unwrap()
                        .value()
                        .map(str::to_owned)
                })
                .unwrap();
            assert_eq!(selected_lang.as_deref(), Some("zh-CN"));
        }

        // 切换到「常规」分类仅展示语言行，不展示外观行
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("general".into())),
                }
            )
        ));
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.language.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.appearance.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Collapsed)
        );

        // 切换到英文并验证界面词条立即切换
        app.present_global_settings(GlobalPreferences {
            language: "en-US".to_owned(),
            ..GlobalPreferences::default()
        });
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("general".into())),
                }
            )
        ));
        assert_eq!(i18n::current_locale(), "en-US");
        {
            let scene = app.declarative.runtime().scene();
            let heading = scene
                .with_widget(ids.heading, |w| {
                    w.as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                })
                .unwrap();
            let row_title = scene
                .with_widget(ids.language.title, |w| {
                    w.as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                })
                .unwrap();
            assert_eq!(heading, "General");
            assert_eq!(row_title, "Language");
            assert_eq!(
                scene.with_widget(ids.language.restore_visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
        }

        // 恢复默认中文，避免影响其他单元测试
        app.present_global_settings(GlobalPreferences::default());
        assert_eq!(i18n::current_locale(), "zh-CN");
    }

    #[test]
    fn global_settings_render_quality_defaults_high_and_filters_under_render_category() {
        let mut app = CellEditor::new();
        app.present_global_settings(GlobalPreferences::default());
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        // 默认选中高（index 0），未修改不显示恢复按钮
        {
            let scene = app.declarative.runtime().scene();
            let selected = scene
                .with_widget(ids.render_quality.control, |w| {
                    w.as_any()
                        .downcast_ref::<SegmentedControl>()
                        .unwrap()
                        .selected_index()
                })
                .unwrap();
            assert_eq!(selected, Some(0));
            assert_eq!(
                scene.with_widget(ids.render_quality.restore_visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Collapsed)
            );
        }

        // 切换到渲染分类时展示渲染质量行
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("render".into())),
                }
            )
        ));
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.render_quality.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert_eq!(
            visible_settings(&app),
            [
                "ui-realtime",
                "scene-realtime",
                "ui-offscreen",
                "ui-split-mesh",
                "model-ray-tracing"
            ]
        );

        // 搜索“渲染质量”可命中渲染质量行
        assert!(
            app.handle_global_settings_action(
                &UiAction::new(ids.search, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("渲染质量".into()))
            )
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.render_quality.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert!(visible_settings(&app).is_empty());

        // 非默认档位（中 / 低）同步选中索引、修改标记与恢复默认按钮，并被“仅已修改”筛出
        for quality in [RenderQuality::Medium, RenderQuality::Low] {
            app.present_global_settings(GlobalPreferences {
                render_quality: quality,
                ..GlobalPreferences::default()
            });
            app.apply_global_rendering_preferences(&GlobalPreferences {
                render_quality: quality,
                ..GlobalPreferences::default()
            });
            assert_eq!(app.render_quality, quality);

            let scene = app.declarative.runtime().scene();
            let selected = scene
                .with_widget(ids.render_quality.control, |w| {
                    w.as_any()
                        .downcast_ref::<SegmentedControl>()
                        .unwrap()
                        .selected_index()
                })
                .unwrap();
            assert_eq!(selected, Some(quality.index()));
            assert_eq!(
                scene.with_widget(ids.render_quality.restore_visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
            assert_eq!(
                scene.with_widget(ids.render_quality.modified_marker, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );

            assert!(
                app.handle_global_settings_action(
                    &UiAction::new(ids.filter, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Bool(true))
                )
            );
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(ids.render_quality.row, |w| w.visibility()),
                Some(eui::WidgetVisibility::Visible)
            );
        }
    }

    #[test]
    fn global_settings_motion_preset_filters_hot_switches_and_syncs_system_reduced_motion() {
        let mut app = CellEditor::new();
        app.global_settings.set_system_reduced_motion(false);
        app.present_global_settings(GlobalPreferences::default());
        let ids = app.ids.global_settings;
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));

        // 默认跟随系统（index 0），未修改不显示恢复按钮
        {
            let scene = app.declarative.runtime().scene();
            let selected = scene
                .with_widget(ids.motion_preset.control, |w| {
                    w.as_any()
                        .downcast_ref::<SegmentedControl>()
                        .unwrap()
                        .selected_index()
                })
                .unwrap();
            assert_eq!(selected, Some(0));
            assert_eq!(
                scene.with_widget(ids.motion_preset.restore_visibility, |w| w.visibility()),
                Some(eui::WidgetVisibility::Collapsed)
            );
        }

        // 外观分类与关键词搜索均可命中「动效手感」行
        assert!(app.handle_global_settings_action(
            &UiAction::new(ids.navigation, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("appearance".into())),
                }
            )
        ));
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.motion_preset.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert!(
            app.handle_global_settings_action(
                &UiAction::new(ids.search, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("弹簧".into()))
            )
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(ids.motion_preset.row, |w| w.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );

        // 跟随系统模式下，系统切换减弱动态效果时即时热切换主题预设并更新说明
        assert_eq!(
            app.declarative.theme().motion.preset,
            eui::MotionPreset::Tool
        );
        assert!(app.sync_system_reduced_motion(true));
        assert_eq!(
            app.declarative.theme().motion.preset,
            eui::MotionPreset::Reduced
        );
        assert!(app.sync_system_reduced_motion(false));
        assert_eq!(
            app.declarative.theme().motion.preset,
            eui::MotionPreset::Tool
        );

        // 显式选择「灵动弹簧」后立即热切换，且不受系统减弱动态开关覆盖
        let expressive_prefs = GlobalPreferences {
            appearance: Appearance::Dark,
            motion_preset: MotionPreference::Expressive,
            ..GlobalPreferences::default()
        };
        app.present_global_settings(expressive_prefs.clone());
        app.apply_global_theme_preferences(&expressive_prefs);
        assert_eq!(
            app.declarative.theme().motion.preset,
            eui::MotionPreset::Expressive
        );
        assert_eq!(
            app.declarative.theme().palette.canvas,
            Appearance::Dark.theme().palette.canvas
        );
        let _ = app.sync_system_reduced_motion(true);
        assert_eq!(
            app.declarative.theme().motion.preset,
            eui::MotionPreset::Expressive
        );
    }
}
