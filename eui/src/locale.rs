//! 通用国际化文案注册表与区域格式化元数据（支持 Desktop 与 `wasm32`）。

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// 文本书写方向。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiTextDirection {
    #[default]
    Ltr,
    Rtl,
}

/// EUI 内置控件共享的稳定文案键。
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum UiTextKey {
    EditUndo,
    EditRedo,
    EditCut,
    EditCopy,
    EditPaste,
    EditDelete,
    EditSelectAll,
    CommonOk,
    CommonCancel,
    SelectPlaceholder,
    EmptyData,
    Loading,
    SliderRangeLower,
    SliderRangeUpper,
    ProgressStatusActive,
    ProgressStatusSuccess,
    ProgressStatusException,
    ProgressStatusDefault,
    DatePlaceholder,
    DateToday,
    DateYearSuffix,
    TimePlaceholder,
    TimeNow,
}

impl UiTextKey {
    /// 当当前区域未显式覆盖该键时使用的简体中文内置文案。
    pub const fn fallback_zh_cn(self) -> &'static str {
        match self {
            Self::EditUndo => "撤销",
            Self::EditRedo => "重做",
            Self::EditCut => "剪切",
            Self::EditCopy => "复制",
            Self::EditPaste => "粘贴",
            Self::EditDelete => "删除",
            Self::EditSelectAll => "全选",
            Self::CommonOk => "确定",
            Self::CommonCancel => "取消",
            Self::SelectPlaceholder => "请选择",
            Self::EmptyData => "暂无数据",
            Self::Loading => "加载中",
            Self::SliderRangeLower => "范围下限",
            Self::SliderRangeUpper => "范围上限",
            Self::ProgressStatusActive => "进行中",
            Self::ProgressStatusSuccess => "完成",
            Self::ProgressStatusException => "异常",
            Self::ProgressStatusDefault => "进度",
            Self::DatePlaceholder => "请选择日期",
            Self::DateToday => "今天",
            Self::DateYearSuffix => "年",
            Self::TimePlaceholder => "请选择时间",
            Self::TimeNow => "此刻",
        }
    }
}

/// 单个区域的文案表、文字方向及基础数字/日期格式约定。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiLocale {
    tag: Cow<'static, str>,
    direction: UiTextDirection,
    decimal_separator: char,
    thousands_separator: Option<char>,
    months: [Cow<'static, str>; 12],
    weekdays_short: [Cow<'static, str>; 7],
    texts: BTreeMap<UiTextKey, Cow<'static, str>>,
}

impl Default for UiLocale {
    fn default() -> Self {
        Self::zh_cn()
    }
}

impl UiLocale {
    /// 创建简体中文（`zh-CN`）默认区域包。
    pub fn zh_cn() -> Self {
        let mut texts = BTreeMap::new();
        for key in [
            UiTextKey::EditUndo,
            UiTextKey::EditRedo,
            UiTextKey::EditCut,
            UiTextKey::EditCopy,
            UiTextKey::EditPaste,
            UiTextKey::EditDelete,
            UiTextKey::EditSelectAll,
            UiTextKey::CommonOk,
            UiTextKey::CommonCancel,
            UiTextKey::SelectPlaceholder,
            UiTextKey::EmptyData,
            UiTextKey::Loading,
            UiTextKey::SliderRangeLower,
            UiTextKey::SliderRangeUpper,
            UiTextKey::ProgressStatusActive,
            UiTextKey::ProgressStatusSuccess,
            UiTextKey::ProgressStatusException,
            UiTextKey::ProgressStatusDefault,
            UiTextKey::DatePlaceholder,
            UiTextKey::DateToday,
            UiTextKey::DateYearSuffix,
            UiTextKey::TimePlaceholder,
            UiTextKey::TimeNow,
        ] {
            texts.insert(key, Cow::Borrowed(key.fallback_zh_cn()));
        }
        Self {
            tag: Cow::Borrowed("zh-CN"),
            direction: UiTextDirection::Ltr,
            decimal_separator: '.',
            thousands_separator: Some(','),
            months: [
                Cow::Borrowed("1月"),
                Cow::Borrowed("2月"),
                Cow::Borrowed("3月"),
                Cow::Borrowed("4月"),
                Cow::Borrowed("5月"),
                Cow::Borrowed("6月"),
                Cow::Borrowed("7月"),
                Cow::Borrowed("8月"),
                Cow::Borrowed("9月"),
                Cow::Borrowed("10月"),
                Cow::Borrowed("11月"),
                Cow::Borrowed("12月"),
            ],
            weekdays_short: [
                Cow::Borrowed("日"),
                Cow::Borrowed("一"),
                Cow::Borrowed("二"),
                Cow::Borrowed("三"),
                Cow::Borrowed("四"),
                Cow::Borrowed("五"),
                Cow::Borrowed("六"),
            ],
            texts,
        }
    }

    /// 创建美式英语（`en-US`）内置区域包。
    pub fn en_us() -> Self {
        let mut texts = BTreeMap::new();
        texts.insert(UiTextKey::EditUndo, Cow::Borrowed("Undo"));
        texts.insert(UiTextKey::EditRedo, Cow::Borrowed("Redo"));
        texts.insert(UiTextKey::EditCut, Cow::Borrowed("Cut"));
        texts.insert(UiTextKey::EditCopy, Cow::Borrowed("Copy"));
        texts.insert(UiTextKey::EditPaste, Cow::Borrowed("Paste"));
        texts.insert(UiTextKey::EditDelete, Cow::Borrowed("Delete"));
        texts.insert(UiTextKey::EditSelectAll, Cow::Borrowed("Select All"));
        texts.insert(UiTextKey::CommonOk, Cow::Borrowed("OK"));
        texts.insert(UiTextKey::CommonCancel, Cow::Borrowed("Cancel"));
        texts.insert(UiTextKey::SelectPlaceholder, Cow::Borrowed("Select..."));
        texts.insert(UiTextKey::EmptyData, Cow::Borrowed("No data"));
        texts.insert(UiTextKey::Loading, Cow::Borrowed("Loading..."));
        texts.insert(UiTextKey::SliderRangeLower, Cow::Borrowed("Lower bound"));
        texts.insert(UiTextKey::SliderRangeUpper, Cow::Borrowed("Upper bound"));
        texts.insert(UiTextKey::ProgressStatusActive, Cow::Borrowed("Active"));
        texts.insert(
            UiTextKey::ProgressStatusSuccess,
            Cow::Borrowed("Completed"),
        );
        texts.insert(UiTextKey::ProgressStatusException, Cow::Borrowed("Error"));
        texts.insert(UiTextKey::ProgressStatusDefault, Cow::Borrowed("Progress"));
        texts.insert(
            UiTextKey::DatePlaceholder,
            Cow::Borrowed("Select date"),
        );
        texts.insert(UiTextKey::DateToday, Cow::Borrowed("Today"));
        texts.insert(UiTextKey::DateYearSuffix, Cow::Borrowed(""));
        texts.insert(
            UiTextKey::TimePlaceholder,
            Cow::Borrowed("Select time"),
        );
        texts.insert(UiTextKey::TimeNow, Cow::Borrowed("Now"));
        Self {
            tag: Cow::Borrowed("en-US"),
            direction: UiTextDirection::Ltr,
            decimal_separator: '.',
            thousands_separator: Some(','),
            months: [
                Cow::Borrowed("Jan"),
                Cow::Borrowed("Feb"),
                Cow::Borrowed("Mar"),
                Cow::Borrowed("Apr"),
                Cow::Borrowed("May"),
                Cow::Borrowed("Jun"),
                Cow::Borrowed("Jul"),
                Cow::Borrowed("Aug"),
                Cow::Borrowed("Sep"),
                Cow::Borrowed("Oct"),
                Cow::Borrowed("Nov"),
                Cow::Borrowed("Dec"),
            ],
            weekdays_short: [
                Cow::Borrowed("Sun"),
                Cow::Borrowed("Mon"),
                Cow::Borrowed("Tue"),
                Cow::Borrowed("Wed"),
                Cow::Borrowed("Thu"),
                Cow::Borrowed("Fri"),
                Cow::Borrowed("Sat"),
            ],
            texts,
        }
    }

    /// 创建指定 BCP-47 标签的新区域包（未覆盖键回退至简体中文默认值）。
    pub fn new(tag: impl Into<Cow<'static, str>>) -> Self {
        Self {
            tag: tag.into(),
            ..Self::zh_cn()
        }
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn direction(&self) -> UiTextDirection {
        self.direction
    }

    pub fn with_direction(mut self, direction: UiTextDirection) -> Self {
        self.direction = direction;
        self
    }

    pub fn decimal_separator(&self) -> char {
        self.decimal_separator
    }

    pub fn with_decimal_separator(mut self, separator: char) -> Self {
        self.decimal_separator = separator;
        self
    }

    pub fn thousands_separator(&self) -> Option<char> {
        self.thousands_separator
    }

    pub fn with_thousands_separator(mut self, separator: Option<char>) -> Self {
        self.thousands_separator = separator;
        self
    }

    pub fn months(&self) -> &[Cow<'static, str>; 12] {
        &self.months
    }

    pub fn weekdays_short(&self) -> &[Cow<'static, str>; 7] {
        &self.weekdays_short
    }

    /// 覆盖单个文案键。
    pub fn with_text(mut self, key: UiTextKey, text: impl Into<Cow<'static, str>>) -> Self {
        self.texts.insert(key, text.into());
        self
    }

    /// 读取文案键；未配置时回退至简体中文内置文案。
    pub fn text(&self, key: UiTextKey) -> &str {
        self.texts
            .get(&key)
            .map(Cow::as_ref)
            .unwrap_or_else(|| key.fallback_zh_cn())
    }

    /// 按当前平台约定格式化快捷键提示。
    pub fn format_shortcut(ctrl: bool, shift: bool, alt: bool, key: &str) -> String {
        #[cfg(target_os = "macos")]
        {
            let mut out = String::new();
            if alt {
                out.push('⌥');
            }
            if shift {
                out.push('⇧');
            }
            if ctrl {
                out.push('⌘');
            }
            out.push_str(key);
            out
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut parts = Vec::with_capacity(4);
            if ctrl {
                parts.push("Ctrl");
            }
            if shift {
                parts.push("Shift");
            }
            if alt {
                parts.push("Alt");
            }
            parts.push(key);
            parts.join("+")
        }
    }
}

/// 区域文案注册表，支持按 BCP-47 标签登记、回退解析与切换活动区域。
#[derive(Clone, Debug)]
pub struct UiLocaleRegistry {
    locales: BTreeMap<String, UiLocale>,
    default_tag: String,
    active_tag: String,
}

impl Default for UiLocaleRegistry {
    fn default() -> Self {
        let mut registry = Self {
            locales: BTreeMap::new(),
            default_tag: "zh-CN".to_string(),
            active_tag: "zh-CN".to_string(),
        };
        registry.register(UiLocale::zh_cn());
        registry.register(UiLocale::en_us());
        registry
    }
}

impl UiLocaleRegistry {
    /// 登记或覆盖一个区域包（标签按小写归一化存储，支持大小写无关查找）。
    pub fn register(&mut self, locale: UiLocale) {
        let key = locale.tag().to_ascii_lowercase();
        self.locales.insert(key, locale);
    }

    /// 按完整标签 → 语言主标签（如 `en-GB` → `en` / `en-US`）→ 默认区域解析。
    pub fn resolve(&self, tag: &str) -> &UiLocale {
        let normalized = tag.trim().to_ascii_lowercase();
        if let Some(exact) = self.locales.get(&normalized) {
            return exact;
        }
        if let Some((lang, _)) = normalized.split_once('-') {
            if let Some(base) = self.locales.get(lang) {
                return base;
            }
            let prefix = format!("{lang}-");
            if let Some((_, regional)) = self
                .locales
                .iter()
                .find(|(key, _)| key.starts_with(&prefix))
            {
                return regional;
            }
        }
        let default_key = self.default_tag.to_ascii_lowercase();
        self.locales
            .get(&default_key)
            .or_else(|| self.locales.values().next())
            .expect("UiLocaleRegistry must contain at least one locale")
    }

    /// 切换当前活动区域标签，并返回实际解析到的区域。
    pub fn set_active(&mut self, tag: &str) -> &UiLocale {
        let resolved_tag = self.resolve(tag).tag().to_string();
        self.active_tag = resolved_tag;
        self.active()
    }

    pub fn active(&self) -> &UiLocale {
        self.resolve(&self.active_tag)
    }

    pub fn text(&self, key: UiTextKey) -> &str {
        self.active().text(key)
    }
}

thread_local! {
    static CURRENT_LOCALE: RefCell<UiLocale> = RefCell::new(UiLocale::zh_cn());
}

/// 返回当前线程活动的区域包快照。
pub fn current_locale() -> UiLocale {
    CURRENT_LOCALE.with(|slot| slot.borrow().clone())
}

/// 读取当前线程活动区域包中指定键的文案。
pub(crate) fn current_text(key: UiTextKey) -> String {
    CURRENT_LOCALE.with(|slot| slot.borrow().text(key).to_owned())
}

/// 在给定作用域内临时切换当前线程的区域包（panic 安全且不干扰并行线程）。
pub fn with_locale<R>(locale: UiLocale, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<UiLocale>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                CURRENT_LOCALE.with(|slot| {
                    *slot.borrow_mut() = previous;
                });
            }
        }
    }
    let previous = CURRENT_LOCALE.with(|slot| slot.replace(locale));
    let _restore = Restore(Some(previous));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_resolves_exact_language_prefix_and_default_fallback() {
        let mut registry = UiLocaleRegistry::default();
        assert_eq!(registry.active().tag(), "zh-CN");
        assert_eq!(registry.text(UiTextKey::EditUndo), "撤销");

        assert_eq!(registry.resolve("EN-us").tag(), "en-US");
        assert_eq!(registry.resolve("en-GB").tag(), "en-US");
        assert_eq!(registry.resolve("fr-FR").tag(), "zh-CN");

        registry.set_active("en-GB");
        assert_eq!(registry.active().tag(), "en-US");
        assert_eq!(registry.text(UiTextKey::EditPaste), "Paste");
        assert_eq!(registry.text(UiTextKey::CommonCancel), "Cancel");

        let custom = UiLocale::new("ja-JP").with_text(UiTextKey::CommonOk, "OK");
        registry.register(custom);
        registry.set_active("ja-JP");
        assert_eq!(registry.text(UiTextKey::CommonOk), "OK");
        // 未覆盖键回退至默认简体中文文案。
        assert_eq!(registry.text(UiTextKey::CommonCancel), "取消");
    }

    #[test]
    fn with_locale_scopes_thread_state_and_restores_after_return() {
        assert_eq!(current_locale().tag(), "zh-CN");
        let inside = with_locale(UiLocale::en_us(), || {
            assert_eq!(current_text(UiTextKey::SelectPlaceholder), "Select...");
            current_locale().tag().to_owned()
        });
        assert_eq!(inside, "en-US");
        assert_eq!(current_locale().tag(), "zh-CN");
    }

    #[test]
    fn en_us_locale_drives_widget_defaults_and_edit_context_menu() {
        use crate::widgets::context_menu::MenuItemKind;
        use crate::widgets::edit_context_menu::{EditContextMenu, EditMenuCapabilities};
        use crate::widgets::widget::BoundedSemanticsWidget;
        use crate::{ProgressBar, SelectStyle, Slider, Theme};
        with_locale(UiLocale::en_us(), || {
            let select = SelectStyle::from_theme(&Theme::default());
            assert_eq!(select.placeholder, "Select...");
            assert_eq!(select.empty_text, "No data");

            let mut slider = Slider::new(0.0, 100.0);
            slider.set_range(true);
            let handles = slider.semantics_children();
            assert_eq!(handles[0].semantics.label.as_deref(), Some("Lower bound"));
            assert_eq!(handles[1].semantics.label.as_deref(), Some("Upper bound"));

            let progress = ProgressBar::new(0.0, 100.0);
            assert_eq!(progress.semantics().description.as_deref(), Some("Progress"));

            let locale = current_locale();
            assert_eq!(locale.text(UiTextKey::DatePlaceholder), "Select date");
            assert_eq!(locale.text(UiTextKey::DateToday), "Today");
            assert_eq!(locale.text(UiTextKey::DateYearSuffix), "");
            assert_eq!(locale.text(UiTextKey::TimePlaceholder), "Select time");
            assert_eq!(locale.text(UiTextKey::TimeNow), "Now");
            assert_eq!(locale.months()[0], "Jan");
            assert_eq!(locale.weekdays_short()[1], "Mon");

            let mut menu = EditContextMenu::default();
            menu.open(
                uuid::Uuid::new_v4(),
                "locale-test-menu",
                &Theme::default(),
                math::Vec2::ZERO,
                EditMenuCapabilities::full(true, true, true, true).with_history(true, false, true),
            );
            let labels = menu
                .as_context_menu()
                .unwrap()
                .items()
                .iter()
                .filter(|item| item.kind != MenuItemKind::Separator)
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>();
            assert_eq!(
                labels,
                ["Undo", "Redo", "Cut", "Copy", "Paste", "Delete", "Select All"]
            );
        });
    }
}
