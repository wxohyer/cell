//! 该设备上的编辑器偏好，共用用户存储，独立于作品和项目会话。

#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use eui::{
    MotionPreset, SrgbColor, Theme, ThemeDefinition, ThemeDensity, ThemeMode,
    ThemePaletteDefinition,
};
use serde::{Deserialize, Serialize};

/// 编辑器界面外观主题选项。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Appearance {
    /// 冷灰蓝工作台，天蓝色标记选中与焦点。
    #[default]
    Default,
    /// 明亮中性浅色工作台外观。
    Light,
    /// 中性石墨灰工作台，浅蓝色标记选中与焦点。
    Dark,
}

impl Appearance {
    pub(crate) const ALL: [Self; 3] = [Self::Default, Self::Light, Self::Dark];

    #[cfg(test)]
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key {
            "default" => Some(Self::Default),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::Light => "浅色",
            Self::Dark => "深色",
        }
    }

    pub(crate) fn theme_definition(self) -> ThemeDefinition {
        match self {
            Self::Default => {
                // 工作台有自己的层次，保留 EUI 的状态色、排版和控件尺寸。
                let mut theme = ThemeDefinition::dark();
                theme.palette = ThemePaletteDefinition {
                    canvas: SrgbColor::rgb(0x11, 0x18, 0x20),
                    field: SrgbColor::rgb(0x19, 0x23, 0x2e),
                    surface: SrgbColor::rgb(0x22, 0x2c, 0x38),
                    elevated: SrgbColor::rgb(0x2b, 0x35, 0x40),
                    border: SrgbColor::rgb(0x3b, 0x4b, 0x5c),
                    text: SrgbColor::rgb(0xe6, 0xee, 0xf7),
                    muted: SrgbColor::rgb(0xa6, 0xb8, 0xcc),
                    accent: SrgbColor::rgb(0x79, 0xce, 0xff),
                    on_accent: SrgbColor::rgb(0x0b, 0x24, 0x36),
                    ..theme.palette
                };
                theme
            }
            Self::Light => ThemeDefinition::light(),
            Self::Dark => ThemeDefinition {
                mode: ThemeMode::Dark,
                density: ThemeDensity::Compact,
                palette: ThemePaletteDefinition {
                    shell: SrgbColor::rgb(0x2e, 0x2f, 0x36),
                    canvas: SrgbColor::rgb(0x17, 0x18, 0x1c),
                    surface: SrgbColor::rgb(0x24, 0x25, 0x2b),
                    elevated: SrgbColor::rgb(0x30, 0x31, 0x37),
                    field: SrgbColor::rgb(0x1b, 0x1c, 0x21),
                    border: SrgbColor::rgb(0x3b, 0x3d, 0x46),
                    text: SrgbColor::rgb(0xed, 0xf0, 0xf5),
                    muted: SrgbColor::rgb(0xa8, 0xac, 0xb8),
                    accent: SrgbColor::rgb(0x82, 0xaa, 0xff),
                    on_accent: SrgbColor::rgb(0x10, 0x19, 0x2d),
                    success: SrgbColor::rgb(0x68, 0xd3, 0xab),
                    warning: SrgbColor::rgb(0xf3, 0xbd, 0x72),
                    danger: SrgbColor::rgb(0xff, 0x83, 0x8f),
                },
                ..ThemeDefinition::dark()
            },
        }
    }

    pub(crate) fn theme(self) -> Theme {
        self.theme_definition()
            .resolve()
            .expect("built-in Cell Editor appearance theme must remain valid")
    }

    pub(crate) fn theme_with_motion(self, preset: MotionPreset) -> Theme {
        self.theme().with_motion_preset(preset)
    }
}

/// 编辑器界面动效手感偏好。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MotionPreference {
    /// 跟随系统无障碍「减弱动态效果」偏好（默认）：系统开启时生效 Reduced，否则生效 Tool。
    #[default]
    FollowSystem,
    /// 利落工具风（CubicOut，无过冲）。
    Tool,
    /// 灵动弹簧风（空间位移通道启用微弹性阻尼弹簧）。
    Expressive,
    /// 减弱动态（瞬切，跳过过渡动画）。
    Reduced,
}

impl MotionPreference {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 4] = [
        Self::FollowSystem,
        Self::Tool,
        Self::Expressive,
        Self::Reduced,
    ];

    pub(crate) fn index(self) -> usize {
        match self {
            Self::FollowSystem => 0,
            Self::Tool => 1,
            Self::Expressive => 2,
            Self::Reduced => 3,
        }
    }

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::FollowSystem),
            1 => Some(Self::Tool),
            2 => Some(Self::Expressive),
            3 => Some(Self::Reduced),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::FollowSystem => "follow_system",
            Self::Tool => "tool",
            Self::Expressive => "expressive",
            Self::Reduced => "reduced",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key {
            "follow_system" | "follow-system" => Some(Self::FollowSystem),
            "tool" => Some(Self::Tool),
            "expressive" => Some(Self::Expressive),
            "reduced" => Some(Self::Reduced),
            _ => None,
        }
    }

    /// 结合系统「减弱动态效果」开关解析最终生效的 EUI 动效预设。
    pub(crate) fn resolve(self, system_reduced_motion: bool) -> MotionPreset {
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
}

/// 编辑器渲染质量档位。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RenderQuality {
    /// 最高画质与完整渲染细节（默认）。
    #[default]
    High,
    /// 均衡画质与性能。
    Medium,
    /// 优先保证流畅度与低负载。
    Low,
}

impl RenderQuality {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::High, Self::Medium, Self::Low];

    pub(crate) fn profile(self) -> cell_3d::display::QualityProfile {
        use cell_3d::display::QualityProfile;
        match self {
            Self::High => QualityProfile::High,
            Self::Medium => QualityProfile::Balanced,
            Self::Low => QualityProfile::Low,
        }
    }

    pub(crate) fn index(self) -> usize {
        match self {
            Self::High => 0,
            Self::Medium => 1,
            Self::Low => 2,
        }
    }

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::High),
            1 => Some(Self::Medium),
            2 => Some(Self::Low),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key {
            "high" => Some(Self::High),
            "medium" => Some(Self::Medium),
            "low" => Some(Self::Low),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct GlobalPreferences {
    pub language: String,
    pub appearance: Appearance,
    pub motion_preset: MotionPreference,
    pub native_accessibility: bool,
    pub show_status_fps: bool,
    pub blueprint_node_guides: bool,
    pub blueprint_node_snapping: bool,
    pub render_quality: RenderQuality,
    pub ui_realtime_rendering: bool,
    pub scene_realtime_rendering: bool,
    pub ui_offscreen_rendering: bool,
    pub ui_split_mesh_output: bool,
    pub model_preview_ray_tracing: bool,
    pub mcp_enabled: bool,
    pub mcp_allow_write: bool,
    /// UI 属性面板分组折叠记忆（CollapseMemory 文本编码，按控件类型）。
    pub inspector_collapse_memory: String,
}

impl Default for GlobalPreferences {
    fn default() -> Self {
        Self {
            language: crate::i18n::DEFAULT_LOCALE.to_owned(),
            appearance: Appearance::Default,
            motion_preset: MotionPreference::FollowSystem,
            native_accessibility: true,
            show_status_fps: false,
            blueprint_node_guides: true,
            blueprint_node_snapping: false,
            render_quality: RenderQuality::High,
            ui_realtime_rendering: false,
            scene_realtime_rendering: false,
            ui_offscreen_rendering: true,
            ui_split_mesh_output: true,
            model_preview_ray_tracing: true,
            mcp_enabled: true,
            mcp_allow_write: false,
            inspector_collapse_memory: String::new(),
        }
    }
}

impl GlobalPreferences {
    // 只持久化覆盖项，未设置的字段继续跟随程序默认值。
    fn encode_overrides(&self) -> serde_json::Result<String> {
        let defaults = serde_json::to_value(Self::default())?;
        let mut values = serde_json::to_value(self)?;
        if let Some(fields) = values.as_object_mut() {
            fields.retain(|key, value| defaults.get(key) != Some(value));
        }
        serde_json::to_string(&values)
    }

    /// 性能诊断可在单次启动覆盖偏好，保留成对对照直绘与离屏的入口（桌面与 Web 共用）。
    pub(crate) fn ui_surface_cache_enabled(&self, startup_override: Option<&str>) -> bool {
        match startup_override {
            Some("1") => true,
            Some("0") => false,
            _ => self.ui_offscreen_rendering,
        }
    }

    /// 性能诊断可在单次启动通过 `CELL_UI_SPLIT_MESH=0/1` 覆盖 UI 双网格拆分输出偏好。
    pub(crate) fn ui_split_mesh_enabled(&self, startup_override: Option<&str>) -> bool {
        match startup_override {
            Some("1") => true,
            Some("0") => false,
            _ => self.ui_split_mesh_output,
        }
    }

    /// 解析最终生效的动效预设；启动环境变量 `CELL_MOTION_PRESET` 优先覆盖持久化偏好。
    pub(crate) fn resolved_motion_preset(
        &self,
        system_reduced_motion: bool,
        startup_override: Option<MotionPreset>,
    ) -> MotionPreset {
        startup_override.unwrap_or_else(|| self.motion_preset.resolve(system_reduced_motion))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl GlobalPreferences {
    fn store() -> anyhow::Result<DesktopFsStorage> {
        let root = cell_project::DesktopProjectStoreProvider::default_user_state_root()
            .ok_or_else(|| anyhow::anyhow!("找不到编辑器用户数据目录"))?;
        Ok(DesktopFsStorage::builder()
            .mount(StorageScheme::User, root)
            .build()?)
    }

    fn path() -> VirtualPath {
        "user://editor/preferences.json"
            .parse()
            .expect("static preferences path")
    }

    pub(crate) fn load() -> anyhow::Result<Self> {
        Self::read(&Self::store()?)
    }

    fn read(store: &dyn Storage) -> anyhow::Result<Self> {
        match store.read(&Self::path(), &OperationContext::default()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(StorageError::NotFound(_)) => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn save(&self) -> anyhow::Result<()> {
        self.write(&Self::store()?)
    }

    fn write(&self, store: &dyn Storage) -> anyhow::Result<()> {
        let bytes = self.encode_overrides()?.into_bytes();
        Ok(store.write_atomic(&Self::path(), &bytes, &OperationContext::default())?)
    }
}

#[cfg(target_arch = "wasm32")]
impl GlobalPreferences {
    const STORAGE_KEY: &str = "cell.editor.preferences";

    fn storage() -> anyhow::Result<web_sys::Storage> {
        web_sys::window()
            .ok_or_else(|| anyhow::anyhow!("找不到编辑器窗口"))?
            .local_storage()
            .map_err(|error| anyhow::anyhow!("无法访问浏览器偏好存储：{error:?}"))?
            .ok_or_else(|| anyhow::anyhow!("浏览器偏好存储不可用"))
    }

    pub(crate) fn load() -> anyhow::Result<Self> {
        let value = Self::storage()?
            .get_item(Self::STORAGE_KEY)
            .map_err(|error| anyhow::anyhow!("无法读取浏览器偏好：{error:?}"))?;
        match value {
            Some(value) => Ok(serde_json::from_str(&value)?),
            None => Ok(Self::default()),
        }
    }

    pub(crate) fn save(&self) -> anyhow::Result<()> {
        let value = self.encode_overrides()?;
        Self::storage()?
            .set_item(Self::STORAGE_KEY, &value)
            .map_err(|error| anyhow::anyhow!("无法写入浏览器偏好：{error:?}"))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn partial_preferences_override_defaults_and_reset_independently() {
        let store = cell_storage::MemoryStorage::default();
        let path = GlobalPreferences::path();
        let ctx = OperationContext::default();
        let original =
            br#"{"appearance":"dark","native_accessibility":false,"show_status_fps":true}"#;
        store.write_atomic(&path, original, &ctx).unwrap();
        let mut prefs = GlobalPreferences::read(&store).unwrap();
        assert_eq!(
            prefs,
            GlobalPreferences {
                appearance: Appearance::Dark,
                native_accessibility: false,
                show_status_fps: true,
                ..Default::default()
            }
        );
        assert_eq!(store.read(&path, &ctx).unwrap().as_slice(), original);
        prefs.appearance = Appearance::Default;
        prefs.render_quality = RenderQuality::Low;
        prefs.write(&store).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&store.read(&path, &ctx).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "native_accessibility": false, "show_status_fps": true, "render_quality": "low"
            })
        );
        assert_eq!(GlobalPreferences::read(&store).unwrap(), prefs);
        assert_eq!(
            GlobalPreferences::default().encode_overrides().unwrap(),
            "{}"
        );
        assert!(
            serde_json::from_str::<GlobalPreferences>(r#"{"render_quality":"invalid"}"#).is_err()
        );
    }

    #[test]
    fn inspector_collapse_memory_round_trips_and_defaults_empty() {
        let store = cell_storage::MemoryStorage::default();
        assert!(
            GlobalPreferences::read(&store)
                .unwrap()
                .inspector_collapse_memory
                .is_empty()
        );
        let preferences = GlobalPreferences {
            inspector_collapse_memory: "Button\tattributes\t0\nLabel\tslot\t1\n".into(),
            ..GlobalPreferences::default()
        };
        preferences.write(&store).unwrap();
        assert_eq!(GlobalPreferences::read(&store).unwrap(), preferences);
    }

    #[test]
    fn fresh_preferences_hide_fps() {
        let store = cell_storage::MemoryStorage::default();
        let fresh = GlobalPreferences::read(&store).unwrap();
        assert!(fresh.native_accessibility);
        assert!(!fresh.show_status_fps);

        fresh.write(&store).unwrap();
        assert_eq!(GlobalPreferences::read(&store).unwrap(), fresh);
    }

    #[test]
    fn fps_and_accessibility_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for native_accessibility in [false, true] {
            for show_status_fps in [false, true] {
                GlobalPreferences {
                    native_accessibility,
                    show_status_fps,
                    ..GlobalPreferences::default()
                }
                .write(&store)
                .unwrap();
                let saved = GlobalPreferences::read(&store).unwrap();
                assert_eq!(saved.native_accessibility, native_accessibility);
                assert_eq!(saved.show_status_fps, show_status_fps);
            }
        }
    }

    #[test]
    fn blueprint_node_alignment_overrides_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        let path = GlobalPreferences::path();
        let ctx = OperationContext::default();
        store
            .write_atomic(&path, br#"{"show_status_fps":true}"#, &ctx)
            .unwrap();
        let mut preferences = GlobalPreferences::read(&store).unwrap();
        assert!(preferences.blueprint_node_guides);
        assert!(!preferences.blueprint_node_snapping);

        for (guides, snapping) in [(false, false), (false, true), (true, true), (true, false)] {
            preferences.blueprint_node_guides = guides;
            preferences.blueprint_node_snapping = snapping;
            preferences.write(&store).unwrap();
            assert_eq!(GlobalPreferences::read(&store).unwrap(), preferences);
            let saved: serde_json::Value =
                serde_json::from_slice(&store.read(&path, &ctx).unwrap()).unwrap();
            assert_eq!(saved.get("blueprint_node_guides").is_some(), !guides);
            assert_eq!(saved.get("blueprint_node_snapping").is_some(), snapping);
            assert_eq!(saved["show_status_fps"], true);
        }
    }

    #[test]
    fn rendering_preferences_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for bits in 0u8..16 {
            let preferences = GlobalPreferences {
                ui_realtime_rendering: bits & 1 != 0,
                scene_realtime_rendering: bits & 2 != 0,
                ui_offscreen_rendering: bits & 4 != 0,
                model_preview_ray_tracing: bits & 8 != 0,
                ..Default::default()
            };
            preferences.write(&store).unwrap();
            assert_eq!(GlobalPreferences::read(&store).unwrap(), preferences);
        }
    }

    #[test]
    fn explicit_offscreen_diagnostic_override_has_priority() {
        let preferences = GlobalPreferences {
            ui_offscreen_rendering: true,
            ..Default::default()
        };
        assert!(preferences.ui_surface_cache_enabled(None));
        assert!(preferences.ui_surface_cache_enabled(Some("unknown")));
        assert!(!preferences.ui_surface_cache_enabled(Some("0")));
        assert!(GlobalPreferences::default().ui_surface_cache_enabled(Some("1")));
        assert!(GlobalPreferences::default().ui_split_mesh_enabled(None));
        assert!(GlobalPreferences::default().ui_split_mesh_enabled(Some("unknown")));
        assert!(!GlobalPreferences::default().ui_split_mesh_enabled(Some("0")));
        let disabled = GlobalPreferences {
            ui_split_mesh_output: false,
            ..Default::default()
        };
        assert!(!disabled.ui_split_mesh_enabled(None));
        assert!(disabled.ui_split_mesh_enabled(Some("1")));
    }

    #[test]
    fn mcp_preferences_round_trip_independently() {
        let store = cell_storage::MemoryStorage::default();
        for mcp_enabled in [false, true] {
            for mcp_allow_write in [false, true] {
                let preferences = GlobalPreferences {
                    mcp_enabled,
                    mcp_allow_write,
                    ..Default::default()
                };
                preferences.write(&store).unwrap();
                let saved = GlobalPreferences::read(&store).unwrap();
                assert_eq!(saved.mcp_enabled, mcp_enabled);
                assert_eq!(saved.mcp_allow_write, mcp_allow_write);
            }
        }
    }

    #[test]
    fn default_workbench_distinguishes_fields_hover_and_selection() {
        let p = Appearance::Default.theme().palette;
        for (base, raised) in [
            (p.canvas, p.field),
            (p.field, p.surface),
            (p.surface, p.elevated),
            (p.elevated, p.selection_surface()),
        ] {
            assert!(eui::style::contrast_ratio(base, raised) >= 1.10);
        }
    }

    #[test]
    fn dark_editor_text_and_accent_labels_have_sufficient_contrast() {
        for appearance in [Appearance::Default, Appearance::Dark] {
            assert_editor_contrast(appearance.theme().palette);
        }
    }

    fn assert_editor_contrast(p: eui::ThemePalette) {
        use eui::style::contrast_ratio;

        for bg in [
            p.canvas,
            p.field,
            p.surface,
            p.elevated,
            p.selection_surface(),
        ] {
            for fg in [p.text, p.muted, p.accent] {
                assert!(contrast_ratio(fg, bg) >= 4.5, "{fg:?} on {bg:?}");
            }
        }
        assert!(contrast_ratio(p.on_accent, p.accent) >= 4.5);
    }

    #[test]
    fn appearance_preferences_round_trip_and_resolve_distinct_valid_themes() {
        let store = cell_storage::MemoryStorage::default();
        for appearance in Appearance::ALL {
            let preferences = GlobalPreferences {
                appearance,
                ..Default::default()
            };
            preferences.write(&store).unwrap();
            let saved = GlobalPreferences::read(&store).unwrap();
            assert_eq!(saved.appearance, appearance);
            assert_eq!(Appearance::from_key(appearance.key()), Some(appearance));
        }

        let default_theme = Appearance::Default.theme();
        let light_theme = Appearance::Light.theme();
        let dark_theme = Appearance::Dark.theme();
        default_theme.validate().unwrap();
        light_theme.validate().unwrap();
        dark_theme.validate().unwrap();
        assert_eq!(default_theme.mode, ThemeMode::Dark);
        assert_eq!(light_theme.mode, ThemeMode::Light);
        assert_eq!(dark_theme.mode, ThemeMode::Dark);
        assert_ne!(default_theme.palette.canvas, light_theme.palette.canvas);
        assert_ne!(default_theme.palette.canvas, dark_theme.palette.canvas);
        assert_ne!(light_theme.palette.canvas, dark_theme.palette.canvas);
    }

    #[test]
    fn language_defaults_to_zh_cn_and_round_trips() {
        let store = cell_storage::MemoryStorage::default();
        let fresh = GlobalPreferences::read(&store).unwrap();
        assert_eq!(fresh.language, crate::i18n::DEFAULT_LOCALE);
        assert_eq!(fresh.encode_overrides().unwrap(), "{}");

        let english = GlobalPreferences {
            language: crate::i18n::ENGLISH_LOCALE.to_owned(),
            ..Default::default()
        };
        english.write(&store).unwrap();
        let saved = GlobalPreferences::read(&store).unwrap();
        assert_eq!(saved.language, "en-US");
    }

    #[test]
    fn model_preview_ray_tracing_defaults_to_enabled() {
        let store = cell_storage::MemoryStorage::default();
        let fresh = GlobalPreferences::read(&store).unwrap();
        assert!(fresh.model_preview_ray_tracing);
        assert_eq!(fresh.encode_overrides().unwrap(), "{}");

        let disabled = GlobalPreferences {
            model_preview_ray_tracing: false,
            ..Default::default()
        };
        disabled.write(&store).unwrap();
        let saved = GlobalPreferences::read(&store).unwrap();
        assert!(!saved.model_preview_ray_tracing);
    }

    #[test]
    fn render_quality_defaults_to_high_and_round_trips() {
        use cell_3d::display::QualityProfile;
        assert_eq!(RenderQuality::High.profile(), QualityProfile::High);
        assert_eq!(RenderQuality::Medium.profile(), QualityProfile::Balanced);
        assert_eq!(RenderQuality::Low.profile(), QualityProfile::Low);
        let store = cell_storage::MemoryStorage::default();
        let fresh = GlobalPreferences::read(&store).unwrap();
        assert_eq!(fresh.render_quality, RenderQuality::High);

        for quality in RenderQuality::ALL {
            let preferences = GlobalPreferences {
                render_quality: quality,
                ..Default::default()
            };
            preferences.write(&store).unwrap();
            let saved = GlobalPreferences::read(&store).unwrap();
            assert_eq!(saved.render_quality, quality);
            assert_eq!(RenderQuality::from_key(quality.key()), Some(quality));
            assert_eq!(RenderQuality::from_index(quality.index()), Some(quality));
        }
    }

    #[test]
    fn motion_preference_resolution_respects_follow_system_and_explicit_overrides() {
        assert_eq!(
            MotionPreference::FollowSystem.resolve(true),
            MotionPreset::Reduced
        );
        assert_eq!(
            MotionPreference::FollowSystem.resolve(false),
            MotionPreset::Tool
        );

        for system_reduced in [false, true] {
            assert_eq!(
                MotionPreference::Tool.resolve(system_reduced),
                MotionPreset::Tool
            );
            assert_eq!(
                MotionPreference::Expressive.resolve(system_reduced),
                MotionPreset::Expressive
            );
            assert_eq!(
                MotionPreference::Reduced.resolve(system_reduced),
                MotionPreset::Reduced
            );
        }

        let prefs = GlobalPreferences {
            motion_preset: MotionPreference::FollowSystem,
            ..Default::default()
        };
        assert_eq!(
            prefs.resolved_motion_preset(true, None),
            MotionPreset::Reduced
        );
        assert_eq!(
            prefs.resolved_motion_preset(false, None),
            MotionPreset::Tool
        );
        assert_eq!(
            prefs.resolved_motion_preset(true, Some(MotionPreset::Expressive)),
            MotionPreset::Expressive
        );
    }

    #[test]
    fn legacy_preferences_without_motion_preset_default_to_follow_system_and_round_trip() {
        let store = cell_storage::MemoryStorage::default();
        let path = GlobalPreferences::path();
        let ctx = OperationContext::default();
        // Legacy JSON missing `motion_preset`
        store
            .write_atomic(
                &path,
                br#"{"appearance":"light","show_status_fps":true}"#,
                &ctx,
            )
            .unwrap();
        let loaded = GlobalPreferences::read(&store).unwrap();
        assert_eq!(loaded.motion_preset, MotionPreference::FollowSystem);
        assert_eq!(loaded.appearance, Appearance::Light);
        assert!(loaded.show_status_fps);

        assert_eq!(
            GlobalPreferences::default().encode_overrides().unwrap(),
            "{}"
        );

        for motion in MotionPreference::ALL {
            let prefs = GlobalPreferences {
                motion_preset: motion,
                ..Default::default()
            };
            prefs.write(&store).unwrap();
            let saved = GlobalPreferences::read(&store).unwrap();
            assert_eq!(saved.motion_preset, motion);
            assert_eq!(MotionPreference::from_key(motion.key()), Some(motion));
            assert_eq!(MotionPreference::from_index(motion.index()), Some(motion));
        }

        assert!(
            serde_json::from_str::<GlobalPreferences>(r#"{"motion_preset":"invalid"}"#).is_err()
        );
    }
}
