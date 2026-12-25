//! 声明式构建产物（`BuildOutput`）、数据绑定值模型（`UiValue` / `UiBinding`）与命令表（`CommandMap`）。

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
};

use crate::{
    Theme, UiSurfacePolicy,
    widgets::{UiFrame, UiScene, Widget, WidgetId, WidgetRef},
};

use super::super::{
    DeclarativeError, ResolvedStyle, SourceElementKey,
    StyleSource, WidgetStyleAdapter,
};
use super::slot_style_bindings::{PreparedThemeStyles, SlotStyleBinding};
use super::{PreparedOutputTheme, WidgetBindingAdapter, styles};

/// 绑定目标字段的类型，约束模型值如何投影到控件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingProperty {
    Text,
    Value,
    Checked,
    Selected,
    IconRef,
    Open,
}

/// 声明式 ViewModel 与控件之间传递的通用值，不携带项目写入权限。
#[derive(Clone, Debug, PartialEq)]
pub enum UiValue {
    Text(String),
    Number(f64),
    Range { start: f64, end: f64 },
    Bool(bool),
}

impl UiValue {
    /// 将模型值转为展示文字；Range 的结果仅作展示，不是范围绑定的序列化协议。
    pub fn display_text(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Number(value) if value.fract().abs() <= f64::EPSILON => format!("{value:.0}"),
            Self::Number(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Range { start, end } => format!("[{start}, {end}]"),
        }
    }

    /// 接受 Number 或可解析的 Text；布尔与范围值返回 None，不做隐式数值投影。
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Bool(_) | Self::Range { .. } => None,
        }
    }

    /// 读取 Bool、布尔文本或非零 Number；无法转换的值返回 None。
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Number(value) => Some(*value != 0.0),
            Self::Range { .. } => None,
        }
    }
}

/// 单个 Widget 字段与 ViewModel 路径的对应关系。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiBinding {
    pub widget: WidgetId,
    pub path: String,
    pub property: BindingProperty,
}

/// 把控件身份映射为应用命令名称；只查映射，不执行命令。
#[derive(Clone, Debug, Default)]
pub struct CommandMap {
    pub(super) commands: HashMap<WidgetId, String>,
}

impl CommandMap {
    /// 按运行 WidgetId 查应用命令名称；此映射不执行命令或授权作品写入。
    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.commands.get(&widget).map(String::as_str)
    }

    /// 返回已登记命令映射的数量。
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// 判断是否未登记任何控件命令。
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// 保留单控件的作者样式来源、适配器与成功应用后的状态。
pub(super) struct ThemeStyleBinding {
    pub(super) sources: BTreeMap<String, StyleSource>,
    pub(super) adapter: Option<WidgetStyleAdapter>,
    pub(super) tag: String,
    pub(super) base_attributes: BTreeMap<String, String>,
    pub(super) state: Option<Box<dyn std::any::Any>>,
}

/// 缓存最近模型值及其校验错误，避免同值重复校验。
pub(super) struct BindingValidation {
    pub(super) value: UiValue,
    pub(super) error: Option<String>,
}

/// 一个 XML 文档转换成 EUI Widget 树后的结果，附带 id、绑定和命令索引。
pub struct BuildOutput {
    pub(super) root: Option<WidgetRef>,
    pub(super) ids: HashMap<String, WidgetId>,
    pub(super) source_widgets: HashMap<SourceElementKey, WidgetId>,
    pub(super) attachment_widgets: HashMap<WidgetId, WidgetId>,
    pub(super) bindings: Vec<UiBinding>,
    pub(super) binding_adapters: HashMap<WidgetId, WidgetBindingAdapter>,
    pub(super) style_bindings: HashMap<WidgetId, ThemeStyleBinding>,
    pub(super) slot_style_bindings: HashMap<WidgetId, SlotStyleBinding>,
    pub(super) style_diagnostics: Vec<String>,
    pub(super) binding_validation: RefCell<BTreeMap<WidgetId, BindingValidation>>,
    pub(super) slot_style_diagnostics: RefCell<BTreeMap<WidgetId, String>>,
    pub(super) commands: CommandMap,
    pub(super) surface_policies: Vec<(WidgetId, UiSurfacePolicy)>,
}

impl BuildOutput {
    /// Runtime container paint policies keyed by original widget identity.
    pub fn surface_policies(&self) -> &[(WidgetId, UiSurfacePolicy)] {
        &self.surface_policies
    }

    /// Register this document's opted-in containers in its mounted scene.
    pub fn apply_surface_policies(&self, scene: &mut UiScene) {
        for &(owner, policy) in &self.surface_policies {
            scene.set_surface_policy(self.attachment_widget(owner), policy);
        }
    }

    /// 对已构建候选应用相同的工厂、样式与绑定诊断规则，不重复创建 Widget 树。
    pub fn validate_diagnostics(&self, root_tag: &str) -> Result<(), DeclarativeError> {
        let style = self.style_diagnostics();
        let bindings = self.binding_diagnostics();
        if !style.is_empty() || !bindings.is_empty() {
            return Err(DeclarativeError::Build {
                tag: root_tag.to_owned(),
                message: format!(
                    "UI validation diagnostics: styles={style:?}; bindings={bindings:?}"
                ),
            });
        }
        Ok(())
    }

    /// 只读准备控件与父 Slot 的主题补丁；失败不应用任何补丁，但可能记录 Slot 诊断。
    /// 准备结果须在同一 Scene、相同控件身份与拓扑下同步应用。
    pub fn prepare_theme_update(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<PreparedOutputTheme, DeclarativeError> {
        self.prepare_theme_styles(scene, theme)
            .map(PreparedOutputTheme)
    }

    /// 消费已准备的补丁，原地更新样式及适配状态；不替换控件或重建内容。
    /// 调用方负责在准备和应用之间保持 Scene 身份与拓扑一致，并统一切换场景主题。
    pub fn apply_theme_update(&mut self, scene: &mut UiScene, prepared: PreparedOutputTheme) {
        self.apply_theme_styles(scene, prepared.0);
    }

    /// 通过已注册适配器更新单个样式来源，保留控件身份、声明式所有权、输入状态和主题重绑定。
    /// 作者身份与版本由调用方校验；不支持的字段在修改前拒绝。
    pub fn update_style_field(
        &mut self,
        scene: &mut UiScene,
        widget: WidgetId,
        field: &str,
        source: StyleSource,
    ) -> Result<(), DeclarativeError> {
        let binding = self
            .style_bindings
            .get(&widget)
            .ok_or_else(|| DeclarativeError::Build {
                tag: "style".into(),
                message: "missing style target".into(),
            })?;
        if !styles::supported_fields(&binding.tag).contains(&field) {
            return Err(DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: format!("unsupported style field {field}"),
            });
        }
        let adapter = binding
            .adapter
            .as_ref()
            .ok_or_else(|| DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: "missing style adapter".into(),
            })?;
        let mut sources = binding.sources.clone();
        if source == StyleSource::Inherited {
            sources.remove(field);
        } else {
            sources.insert(field.into(), source);
        }
        let theme = scene.theme();
        let style = ResolvedStyle::from_sources(sources.clone(), &theme)?;
        let patch = scene
            .with_widget(widget, |w| {
                adapter.prepare(w, &style, &theme, binding.state.as_deref())
            })
            .ok_or_else(|| DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: "style widget removed".into(),
            })??;
        let state = scene
            .with_widget_mut_preserving_structure(widget, |w| patch.apply(w))
            .expect("validated live widget without intervening mutation");
        let binding = self
            .style_bindings
            .get_mut(&widget)
            .expect("validated binding");
        binding.sources = sources;
        binding.state = state;
        Ok(())
    }
    /// 已写入但内置控件尚未实现的 CSS 字段诊断；不把它们登记为动态绑定或主题常量。
    pub fn style_diagnostics(&self) -> &[String] {
        &self.style_diagnostics
    }

    /// 无效模型值的诊断，每个绑定控件最多一条；同值不重复校验，有效值清除错误。
    /// 模型路径缺失时，控件与诊断均保持原状态。
    pub fn binding_diagnostics(&self) -> BTreeMap<WidgetId, String> {
        self.binding_validation
            .borrow()
            .iter()
            .filter_map(|(widget, state)| {
                state.error.as_ref().map(|error| (*widget, error.clone()))
            })
            .collect()
    }

    /// 实际挂入父 Slot 的子节点身份；构建变换增加包装器时，作者来源与样式仍指向内部原控件。
    pub fn attachment_widget(&self, source_widget: WidgetId) -> WidgetId {
        self.attachment_widgets
            .get(&source_widget)
            .copied()
            .unwrap_or(source_widget)
    }

    /// 查询控件字段或其实际挂载边上的 Slot 来源；未声明时返回 Inherited。
    pub fn style_source(&self, widget: WidgetId, field: &str) -> StyleSource {
        self.style_bindings
            .get(&widget)
            .and_then(|binding| binding.sources.get(field))
            .or_else(|| {
                self.slot_style_bindings
                    .get(&self.attachment_widget(widget))
                    .and_then(|binding| binding.sources.get(field))
            })
            .cloned()
            .unwrap_or_default()
    }

    /// 解析新主题下的字段来源并只读准备控件、Slot 补丁；已移除目标跳过。
    /// 任何准备错误阻止返回整组补丁，Slot 错误仍保留在诊断表中。
    pub(crate) fn prepare_theme_styles(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<PreparedThemeStyles, DeclarativeError> {
        let mut prepared = Vec::new();
        for (id, binding) in &self.style_bindings {
            if binding.sources.is_empty() && binding.state.is_none() {
                continue;
            }
            let Some(adapter) = binding.adapter.as_ref() else {
                if binding
                    .sources
                    .values()
                    .any(|source| matches!(source, StyleSource::ThemeToken(_)))
                {
                    return Err(DeclarativeError::Build {
                        tag: binding.tag.clone(),
                        message: "dynamic theme tokens require a style adapter".into(),
                    });
                }
                continue;
            };
            let style = ResolvedStyle::from_sources(binding.sources.clone(), theme)?;
            if let Some(patch) = scene.with_widget(*id, |widget| {
                adapter.prepare(widget, &style, theme, binding.state.as_deref())
            }) {
                prepared.push((*id, patch?));
            }
        }
        let slots = self.prepare_slot_styles(scene, theme)?;
        Ok(PreparedThemeStyles {
            widgets: prepared,
            slots,
        })
    }

    /// 向仍存在的控件依次应用补丁并保存适配状态，再应用父 Slot 补丁；不重新运行工厂。
    pub(crate) fn apply_theme_styles(
        &mut self,
        scene: &mut UiScene,
        prepared: PreparedThemeStyles,
    ) {
        for (id, patch) in prepared.widgets {
            if let Some(state) =
                scene.with_widget_mut_preserving_structure(id, |widget| patch.apply(widget))
                && let Some(binding) = self.style_bindings.get_mut(&id)
            {
                binding.state = state;
            }
        }
        self.apply_slot_styles(scene, prepared.slots);
    }

    /// 返回控件当前的声明式 `class` 属性值（若存在）。
    pub fn widget_classes(&self, widget_id: WidgetId) -> Option<&str> {
        self.style_bindings
            .get(&widget_id)
            .and_then(|binding| binding.base_attributes.get("class"))
            .map(String::as_str)
    }

    /// 在不重建控件树、不丢失焦点与指针捕获的前提下，按新 `class` 列表重新解析
    /// `StyleSheet` 并原地刷新目标控件视觉样式。
    pub fn restyle_widget_classes(
        &mut self,
        scene: &mut UiScene,
        widget_id: WidgetId,
        stylesheet: &crate::declarative::StyleSheet,
        theme: &Theme,
        classes: &str,
    ) -> Result<bool, DeclarativeError> {
        let Some(binding) = self.style_bindings.get(&widget_id) else {
            return Ok(false);
        };
        let mut attrs = binding.base_attributes.clone();
        let trimmed = classes.trim();
        if trimmed.is_empty() {
            attrs.remove("class");
        } else {
            attrs.insert("class".into(), trimmed.to_owned());
        }
        let Some(adapter) = binding.adapter.clone() else {
            if let Some(binding) = self.style_bindings.get_mut(&widget_id) {
                binding.base_attributes = attrs;
            }
            return Ok(false);
        };
        let element = crate::declarative::UiElement {
            source_key: None,
            tag: binding.tag.clone(),
            attributes: attrs.clone(),
            children: Vec::new(),
            text: String::new(),
        };
        let style = stylesheet.resolve_with_theme(&element, theme)?;
        let Some(patch_res) = scene.with_widget(widget_id, |widget| {
            adapter.prepare(widget, &style, theme, binding.state.as_deref())
        }) else {
            return Ok(false);
        };
        let patch = patch_res?;
        if let Some(next_state) =
            scene.with_widget_mut_preserving_structure(widget_id, |widget| patch.apply(widget))
            && let Some(binding) = self.style_bindings.get_mut(&widget_id)
        {
            binding.base_attributes = attrs;
            binding.sources = style.sources().clone();
            binding.state = next_state;
        }
        Ok(true)
    }

    /// 移交根 Widget 的唯一所有权，保留身份与绑定索引供挂载后使用。
    ///
    /// # Panics
    /// 同一构建结果重复取根时 panic。
    pub fn take_root(&mut self) -> WidgetRef {
        self.root.take().expect("declarative root already taken")
    }

    /// 仅在根节点挂载前配置新模板；根已交给 UiScene 后，通过 Scene 更新。
    pub fn with_unmounted_root_mut<T>(
        &mut self,
        update: impl FnOnce(&mut dyn Widget) -> T,
    ) -> Option<T> {
        self.root.as_deref_mut().map(update)
    }

    /// 按 XML id 查询运行 WidgetId；缺少该名称返回 None，不按源 key 或层级猜测。
    pub fn id(&self, name: &str) -> Option<WidgetId> {
        self.ids.get(name).copied()
    }

    /// 将声明式 XML `id` 同步登记到 `UiScene` 的稳定选择器表，便于无头测试与 Agent 定位。
    pub fn sync_test_ids(&self, scene: &mut UiScene) {
        for (name, widget) in &self.ids {
            scene.register_test_id(*widget, name.clone());
        }
    }

    /// 按源元素身份查询已构建控件，不依赖作者名称或 XML id。
    /// 仅被工厂消费而未实例化的结构元素没有条目；`take_root` 后仍可查询索引。
    pub fn source_widget(&self, key: SourceElementKey) -> Option<WidgetId> {
        self.source_widgets.get(&key).copied()
    }

    /// 包含缺少显式 key 的元素在构建时生成的后备身份。
    pub fn source_widgets(&self) -> &HashMap<SourceElementKey, WidgetId> {
        &self.source_widgets
    }

    /// 返回构建时登记的字段与模型路径映射，不执行模型同步。
    pub fn bindings(&self) -> &[UiBinding] {
        &self.bindings
    }

    /// 读取控件到应用命令名称的映射，不执行应用命令。
    pub fn commands(&self) -> &CommandMap {
        &self.commands
    }

    /// 将 ViewModel 当前值写回支持绑定的控件。
    ///
    /// 逐绑定独立校验和投影；缺失路径、已移除目标或无效值跳过，不回滚其他成功字段。
    /// setter 保持程序赋值语义，不生成用户提交或作品命令。
    /// 返回值表示是否有控件内容或外观因此发生变化。
    pub fn apply_bindings(&self, scene: &mut UiScene, values: &BTreeMap<String, UiValue>) -> bool {
        let mut changed = false;
        let mut deferred_structural = Vec::new();
        for (index, binding) in self.bindings.iter().enumerate() {
            let Some(value) = values.get(&binding.path) else {
                continue;
            };
            let Some(adapter) = self.binding_adapters.get(&binding.widget).copied() else {
                continue;
            };
            if let Some(validate) = adapter.validator() {
                let valid = {
                    let mut validation = self.binding_validation.borrow_mut();
                    if let Some(previous) = validation.get(&binding.widget)
                        && previous.value == *value
                    {
                        previous.error.is_none()
                    } else {
                        let error = validate(binding.property, value)
                            .err()
                            .map(|error| format!("binding '{}': {error}", binding.path));
                        let valid = error.is_none();
                        validation.insert(
                            binding.widget,
                            BindingValidation {
                                value: value.clone(),
                                error,
                            },
                        );
                        valid
                    }
                };
                if !valid {
                    continue;
                }
            }
            if let Some(check) = adapter.in_place_change_check() {
                if !scene
                    .with_widget(binding.widget, |widget| {
                        check(widget, binding.property, value)
                    })
                    .unwrap_or(false)
                {
                    continue;
                }
                changed |= scene
                    .with_widget_mut_preserving_structure(binding.widget, |widget| {
                        adapter.apply(widget, binding.property, value)
                    })
                    .unwrap_or(false);
            } else {
                deferred_structural.push(index);
            }
        }
        for index in deferred_structural {
            let binding = &self.bindings[index];
            let Some(value) = values.get(&binding.path) else {
                continue;
            };
            let Some(adapter) = self.binding_adapters.get(&binding.widget).copied() else {
                continue;
            };
            changed |= scene
                .with_widget_mut(binding.widget, |widget| {
                    adapter.apply(widget, binding.property, value)
                })
                .unwrap_or(false);
        }
        changed
    }

    /// 从本帧交互事件中提取控件值，写回绑定模型。
    pub fn capture_bindings(
        &self,
        scene: &UiScene,
        frame: &UiFrame,
        values: &mut BTreeMap<String, UiValue>,
    ) -> bool {
        let mut changed = false;
        let index_by_widget = (frame.actions.len() > 1 && self.bindings.len() > 8).then(|| {
            let mut map = HashMap::with_capacity(self.bindings.len());
            for (index, binding) in self.bindings.iter().enumerate() {
                map.entry(binding.widget).or_insert(index);
            }
            map
        });
        for action in &frame.actions {
            let Some(binding) = index_by_widget.as_ref().map_or_else(
                || {
                    self.bindings
                        .iter()
                        .find(|binding| binding.widget == action.source)
                },
                |map| map.get(&action.source).map(|&idx| &self.bindings[idx]),
            ) else {
                continue;
            };
            let Some(adapter) = self.binding_adapters.get(&binding.widget) else {
                continue;
            };
            let Some(value) = scene
                .with_widget(binding.widget, |widget| {
                    adapter.capture(widget, binding.property, action)
                })
                .flatten()
            else {
                continue;
            };
            if values.get(&binding.path) != Some(&value) {
                values.insert(binding.path.clone(), value);
                changed = true;
            }
        }
        changed
    }
}

