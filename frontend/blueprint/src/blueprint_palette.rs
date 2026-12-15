//! 蓝图模板节点库；搜索和展开使用标准 EUI 控件。
use eui::{Button, WidgetExt, WidgetSurface};
#[cfg(test)]
#[path = "blueprint_palette_refresh_tests.rs"]
mod blueprint_palette_refresh_tests;
#[cfg(test)]
#[path = "sync_number_palette_tests.rs"]
mod sync_number_palette_tests;

use crate::input_intent::{self as editor_input, KeyIntent, PointerPhase};
use crate::{blueprint_actions::BlueprintEditContext, blueprint_surface::CanvasGeometry};
use blueprint_editor::function_library_contract::{
    CallableKind, CallableSpec, ImplementationRef, LibraryTarget,
};
use blueprint_editor::{
    BlueprintNodeRegistry, LibraryCatalogEntry, NodeTemplate, PinDirection, PinType,
};
use eui::widgets::ScrollView;
use eui::{
    Collapse, CollapseItem, CollapseStyle, DeclarativeError, EventContext, IconRef, Renderer,
    TextInput, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventPhase, Widget,
    WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

/// 从节点库拖出的冻结条目与目标画布租约，供 Host 生成创建命令。
#[derive(Clone, Debug)]
pub struct PaletteDrop {
    pub context: BlueprintEditContext,
    pub template: NodeTemplate,
    pub point: Option<Vec2>,
    pub geometry: CanvasGeometry,
    /// 用户选中的精确不可变条目；Host 经 CreateLibraryCall 和普通 Project Command 接入路径处理。
    pub library: Option<LibraryCatalogEntry>,
}
/// 节点库共享的只读目录、可写能力、拖放预览与请求队列，不拥有作者文档。
#[derive(Default)]
struct State {
    context: Option<BlueprintEditContext>,
    geometry: Option<CanvasGeometry>,
    writable: bool,
    availability: Option<crate::blueprint_availability::BlueprintAvailability>,
    availability_epoch: u64,
    appearance: Option<PaletteAppearance>,
    generation: u64,
    preview: Option<(WidgetId, NodeTemplate, Vec2)>,
    preview_label: Option<String>,
    library_catalog: Vec<LibraryCatalogEntry>,
    catalog_revision: u64,
    paint_epoch: u64,
    pointer: Option<(WidgetId, Vec2)>,
    drops: Vec<PaletteDrop>,
    roots: Vec<(WidgetId, WidgetId)>,
}
/// 只缓存目录的稳定展示；拖放和点击始终读取 State 中最新的完整来源与能力。
#[derive(Clone, Debug, PartialEq, Eq)]
struct PaletteAppearance {
    reason: Option<String>,
    node_enabled: bool,
    library_enabled: bool,
}
impl PaletteAppearance {
    fn from_availability(value: &crate::blueprint_availability::BlueprintAvailability) -> Self {
        Self {
            reason: value.reason(value.context, "blueprint.node_create"),
            node_enabled: value
                .reason(value.context, "blueprint.node_create")
                .is_none(),
            library_enabled: value
                .reason(value.context, "blueprint.library_call_create")
                .is_none(),
        }
    }
}
/// 节点库共享状态句柄，供 Host 同步目录、上下文和消费拖放请求。
#[derive(Clone, Default)]
pub struct BlueprintPalette {
    state: Rc<RefCell<State>>,
}
impl BlueprintPalette {
    pub fn set_operation_availability(
        &self,
        value: crate::blueprint_availability::BlueprintAvailability,
    ) {
        let mut state = self.state.borrow_mut();
        if state.availability.as_ref() != Some(&value) {
            let appearance = (!value.pending).then(|| PaletteAppearance::from_availability(&value));
            let changed = appearance
                .as_ref()
                .is_some_and(|next| state.appearance.as_ref() != Some(next));
            if let Some(next) = appearance {
                if state
                    .appearance
                    .as_ref()
                    .is_some_and(|old| old.reason.is_some())
                    != next.reason.is_some()
                {
                    state.availability_epoch = state.availability_epoch.wrapping_add(1);
                }
                state.appearance = Some(next);
            }
            state.availability = Some(value);
            state.generation = state.generation.wrapping_add(1);
            state.drops.clear();
            let cleared_preview = state.preview.take().is_some();
            state.preview_label = None;
            if changed || cleared_preview {
                state.paint_epoch = state.paint_epoch.wrapping_add(1);
            }
        }
    }

    pub fn new() -> Self {
        Self::default()
    }
    /// 构造绑定当前共享状态的节点库独立 Widget 实例。
    pub fn widget(&self) -> eui::WidgetRef {
        Box::new(Palette::new(self.state.clone()))
    }
    /// 组合根提供只读目录；替换目录退役旧拖放租约，不改变蓝图文档或作者修订。
    pub fn set_library_catalog(&self, catalog: Vec<LibraryCatalogEntry>) {
        let mut state = self.state.borrow_mut();
        if state.library_catalog.len() == catalog.len()
            && state
                .library_catalog
                .iter()
                .zip(&catalog)
                .all(|(old, new)| {
                    Arc::ptr_eq(&old.library, &new.library) && old.reference == new.reference
                })
        {
            return;
        }
        state.library_catalog = catalog;
        state.catalog_revision = state.catalog_revision.wrapping_add(1);
        state.generation = state.generation.wrapping_add(1);
        state.paint_epoch = state.paint_epoch.wrapping_add(1);
        state.preview = None;
        state.preview_label = None;
        state.drops.clear();
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        let state = self.state.clone();
        registry.register_composite_descriptor(
            WidgetDescriptor::custom("BlueprintNodeLibrary"),
            move |_, _, _| Ok(Box::new(Palette::new(state.clone()))),
        )?;
        registry.register_layout_descriptor(
            "BlueprintNodeLibrary",
            eui::WidgetLayoutDescriptor {
                capability: eui::WidgetLayoutCapability::Slot,
                ..Default::default()
            },
        )?;
        Ok(())
    }
    pub fn set_context(
        &self,
        context: Option<BlueprintEditContext>,
        geometry: Option<CanvasGeometry>,
        writable: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let appearance_changed = s.availability.is_none()
            && (s.context.is_some() != context.is_some()
                || s.writable != writable
                || s.geometry.is_some() != geometry.is_some());
        if s.context != context || s.writable != writable || s.geometry != geometry {
            // 几何是拖放租约，不是节点库外观；平移使旧拖放失效，不应重绘每个固定尺寸行。
            s.generation = s.generation.wrapping_add(1);
            s.drops.clear();
            let cleared_preview = s.preview.take().is_some();
            s.preview_label = None;
            if appearance_changed || cleared_preview {
                s.paint_epoch = s.paint_epoch.wrapping_add(1);
            }
        }
        s.context = context;
        s.geometry = geometry;
        s.writable = writable;
    }
    pub fn cancel(&self) {
        let mut s = self.state.borrow_mut();
        s.generation = s.generation.wrapping_add(1);
        s.drops.clear();
        s.preview = None;
        s.preview_label = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids: Vec<_> = self
            .state
            .borrow()
            .roots
            .iter()
            .map(|(root, _)| *root)
            .collect();
        for id in ids {
            let catalog_changed = scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Palette>()
                        .is_some_and(Palette::catalog_changed)
                })
                .unwrap_or(false);
            if catalog_changed {
                scene.with_widget_mut(id, |widget| {
                    if let Some(palette) = widget.as_any_mut().downcast_mut::<Palette>() {
                        palette.refresh_catalog();
                    }
                });
                continue;
            }
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |_| {});
            }
        }
    }
    pub fn take_drops(&self) -> Vec<PaletteDrop> {
        std::mem::take(&mut self.state.borrow_mut().drops)
    }
    pub fn handle_action(&self, action: &UiAction, scene: &mut eui::UiScene) -> bool {
        if action.kind == UiActionKind::Activated {
            let state = self.state.borrow();
            let query = state.roots.iter().find_map(|(id, _)| {
                scene
                    .with_widget(*id, |widget| {
                        let palette = widget.as_any().downcast_ref::<Palette>()?;
                        let button = palette.search_canvas.as_ref()?;
                        (button.id() == action.source
                            && button.is_enabled()
                            && palette.query == palette.search.text().trim().to_lowercase())
                        .then(|| palette.search.text().to_owned())
                    })
                    .flatten()
            });
            let Some(query) = query else { return false };
            let geometry = state
                .geometry
                .filter(|g| state.writable && Some(g.context) == state.context);
            drop(state);
            if let Some(geometry) = geometry {
                geometry.search_from_palette(scene, &query);
            }
            return true;
        }
        if action.kind != UiActionKind::ValueChanged {
            return false;
        }
        let UiActionValue::Text(query) = &action.value else {
            return false;
        };
        let root = self
            .state
            .borrow()
            .roots
            .iter()
            .find(|(_, search)| *search == action.source)
            .map(|(root, _)| *root);
        let Some(root) = root else {
            return false;
        };
        self.cancel();
        scene.with_widget_mut(root, |widget| {
            if let Some(p) = widget.as_any_mut().downcast_mut::<Palette>() {
                p.filter(query);
            }
        });
        true
    }
}
fn groups() -> Vec<(&'static str, Vec<NodeTemplate>)> {
    use NodeTemplate::*;
    let mut groups = vec![
        (
            "常用",
            vec![BeginPlay, Branch, Delay, PrintString, Boolean, FormatText],
        ),
        (
            "数据",
            vec![
                Boolean, Integer, Float, String, Text, Name, Color, Vector, Object,
            ],
        ),
        ("数学", vec![Add, Multiply, MathExpression]),
        ("工具", vec![PrintString, Delay, FormatText, Append]),
    ];
    // 保留已有分组及顺序；新模板遵循共享注册表分类，不维护第二份手工白名单。
    for template in NodeTemplate::ALL {
        if matches!(
            template,
            NodeTemplate::FunctionEntry
                | NodeTemplate::Return
                | NodeTemplate::LibraryCall
                | NodeTemplate::InputEvent
        ) {
            continue;
        }
        if groups
            .iter()
            .any(|(_, templates)| templates.contains(&template))
        {
            continue;
        }
        let category = template.category().label();
        if let Some((_, templates)) = groups.iter_mut().find(|(label, _)| *label == category) {
            templates.push(template);
        } else {
            groups.push((category, vec![template]));
        }
    }
    groups
}
/// The built-in catalog is immutable. A keystroke must not reconstruct it once per row.
pub(crate) fn search_registry() -> &'static BlueprintNodeRegistry {
    static REGISTRY: std::sync::LazyLock<BlueprintNodeRegistry> =
        std::sync::LazyLock::new(BlueprintNodeRegistry::new);
    &REGISTRY
}

pub(crate) fn matches(template: NodeTemplate, query: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let aliases = match template {
        NodeTemplate::Add => "+ ＋ 加法 相加 求和 sum",
        NodeTemplate::Subtract => "- − － 减法 相减 求差",
        NodeTemplate::Multiply => "* × ＊ 乘法 相乘 乘积",
        NodeTemplate::Divide => "/ ÷ ／ 除法 相除 商",
        NodeTemplate::Not => "! ！ 逻辑非 取反",
        NodeTemplate::Compare => "= == 等于 比较",
        _ => "",
    };
    let d = search_registry().definition(template);
    let text = format!(
        "{} {} {} {:?} {}",
        template.title(),
        d.label,
        d.description,
        template,
        d.aliases.join(" ")
    )
    .to_lowercase();
    query.split_whitespace().all(|word| {
        if matches!(
            word,
            "+" | "＋"
                | "-"
                | "−"
                | "－"
                | "*"
                | "×"
                | "＊"
                | "/"
                | "÷"
                | "／"
                | "!"
                | "！"
                | "="
                | "=="
        ) {
            aliases.split_whitespace().any(|alias| alias == word)
        } else {
            aliases.contains(word) || text.contains(word)
        }
    })
}
fn library_function(entry: &LibraryCatalogEntry) -> Option<&CallableSpec> {
    (entry.library.identity() == entry.reference.identity.library).then_some(())?;
    entry.library.functions.iter().find(|function| {
        function.id == entry.reference.identity.function_id
            && function.version == entry.reference.identity.contract_version
    })
}
fn library_problem(entry: &LibraryCatalogEntry) -> Option<&'static str> {
    if library_function(entry).is_none() {
        return Some("缺失的函数声明");
    }
    if let ImplementationRef::Builtin { targets, .. } = &entry.reference.implementation {
        let target = if cfg!(target_arch = "wasm32") {
            LibraryTarget::Web
        } else {
            LibraryTarget::Native
        };
        if !targets.contains(&target) {
            return Some("当前平台不可用");
        }
    }
    None
}
fn object_node_kind(entry: &LibraryCatalogEntry) -> Option<&'static str> {
    match &entry.reference.implementation {
        ImplementationRef::Wasm {
            abi_version: 2,
            profile,
            entry_key,
            ..
        } if profile == blueprint_editor::function_library_contract::NODE_V2_WASM_PROFILE => {
            Some(if *entry_key == 0 {
                "构造对象"
            } else {
                "对象方法"
            })
        }
        _ => None,
    }
}
fn library_matches(entry: &LibraryCatalogEntry, query: &str) -> bool {
    let function = library_function(entry);
    let mut text = format!(
        "{} {} {} {} {} {} {}",
        entry.library.id,
        entry.library.name,
        entry.library.version,
        entry.reference.identity.function_id,
        function.map_or("", |function| function.name.as_str()),
        function.map_or("", |function| function.category.as_str()),
        function.map_or("", |function| function.description.as_str()),
    );
    if let Some(function) = function {
        if let Some(kind) = object_node_kind(entry) {
            text.push_str(&format!(" {kind} object"));
            for output in &function.outputs {
                text.push_str(&format!(" {} {}", output.key, output.name));
            }
        }
        for input in &function.inputs {
            text.push_str(&format!(
                " {} {} {:?}",
                input.key, input.name, input.value_type
            ));
        }
        text.push_str(match function.call_kind {
            CallableKind::Function => " 函数 function",
            CallableKind::Task => " 任务 task",
        });
    }
    text.push_str(match &entry.reference.implementation {
        ImplementationRef::Builtin { .. } => " 内置 builtin",
        ImplementationRef::Wasm { .. } => " 外部 wasm",
    });
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}
/// A pure template with one declared output has an unambiguous result type.
/// Dynamic variables, library calls and flow nodes stay untyped until bound.
pub(crate) fn template_result_type(template: NodeTemplate) -> Option<PinType> {
    let mut result = None;
    for pin in template.pins() {
        if pin.data_type == PinType::Flow {
            return None;
        }
        if pin.direction == PinDirection::Output && result.replace(pin.data_type).is_some() {
            return None;
        }
    }
    result
}

fn icon(template: NodeTemplate) -> (IconRef, Color32) {
    use cell_icons::builtin::editor as i;
    match template {
        NodeTemplate::BeginPlay => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::InputEvent => (i::INPUT_KEYBOARD, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::PrintString => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        NodeTemplate::Boolean => (i::BOOLEAN, muted()),
        NodeTemplate::Branch => (i::BRANCH, muted()),
        NodeTemplate::HostTask | NodeTemplate::CallTask => (i::FUNCTION_ASYNC, muted()),
        NodeTemplate::Delay | NodeTemplate::WaitEvent => (i::DELAY, muted()),
        NodeTemplate::GetVariable | NodeTemplate::SetVariable => (i::INSTANCE_VARIABLE, muted()),
        NodeTemplate::GetLocal | NodeTemplate::SetLocal => (i::VARIABLE, muted()),
        NodeTemplate::EventParameter
        | NodeTemplate::EmitEvent
        | NodeTemplate::SubscribePublicSignal => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::Compare | NodeTemplate::Not => (i::BRANCH, muted()),
        NodeTemplate::GetPublicProperty
        | NodeTemplate::SetPublicProperty
        | NodeTemplate::GetBinding => (i::FUNCTION, muted()),
        NodeTemplate::PublicCall => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        NodeTemplate::MathExpression => (i::MATH_EXPRESSION, muted()),
        _ => (
            crate::blueprint_paint::flow_control_icon(template).unwrap_or(i::FUNCTION),
            muted(),
        ),
    }
}
fn muted() -> Color32 {
    Color32::from_rgb(143, 153, 171)
}
fn empty_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
/// 组合搜索框、滚动区和节点行的节点库 Widget，管理本地过滤与绘制状态。
struct Palette {
    theme: eui::Theme,
    id: WidgetId,
    bounds: Rect,
    search: TextInput,
    search_canvas: Option<Button>,
    scroll: ScrollView,
    state: Rc<RefCell<State>>,
    query: String,
    saved: Vec<String>,
    dirty: bool,
    painted: u64,
    catalog_revision: u64,
    availability_epoch: u64,
}
impl Palette {
    fn new(state: Rc<RefCell<State>>) -> Self {
        let mut search = TextInput::new();
        search.set_placeholder("搜索节点类型…");
        search.set_allow_clear(true);
        search.style_mut().font_size = 12.;
        search.style_mut().min_size = Vec2::new(120., 28.);
        search.style_mut().padding = Vec2::new(26., 5.);
        let id = WidgetId::new_v4();
        state.borrow_mut().roots.push((id, search.id()));
        let mut scroll = ScrollView::new();
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        scroll.style_mut().background = Some(Color32::from_rgba_unmultiplied(0, 0, 0, 0));
        scroll.style_mut().border_width = 0.;
        scroll.style_mut().border_color = None;
        scroll.style_mut().shadow = None;
        let mut p = Self {
            theme: Default::default(),
            id,
            bounds: empty_rect(),
            search,
            search_canvas: None,
            scroll,
            state,
            query: String::new(),
            saved: vec!["常用".into()],
            dirty: true,
            painted: 0,
            catalog_revision: 0,
            availability_epoch: 0,
        };
        p.rebuild();
        p
    }
    fn blocked_reason(&self) -> Option<String> {
        let s = self.state.borrow();
        s.appearance.as_ref().and_then(|a| a.reason.clone())
    }
    fn collapse(&self) -> &Collapse {
        self.scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap()
    }
    fn single_result(&self) -> Option<&Row> {
        let [item] = self.collapse().items() else {
            return None;
        };
        let [row] = item
            .content()
            .as_any()
            .downcast_ref::<Rows>()?
            .rows
            .as_slice()
        else {
            return None;
        };
        item.is_expanded().then_some(row)
    }
    fn search_hint(&self) -> &'static str {
        if self.search_canvas.is_some() {
            "没有匹配的节点类型"
        } else if self.query.is_empty() {
            "节点类型 · 拖入画布或点击添加"
        } else if self.single_result().is_some() {
            "节点类型 · Enter 添加"
        } else {
            "节点类型 · Tab 选行，Enter 添加"
        }
    }
    fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        if self.query == query {
            return;
        }
        if self.query.is_empty() {
            self.saved = self
                .collapse()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.query = query;
        self.rebuild();
        self.scroll.set_scroll_offset(Vec2::ZERO);
        self.dirty = true;
    }
    fn catalog_changed(&self) -> bool {
        self.catalog_revision != self.state.borrow().catalog_revision
    }
    fn refresh_catalog(&mut self) {
        if !self.catalog_changed() {
            return;
        }
        if self.query.is_empty() {
            self.saved = self
                .collapse()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.rebuild();
        self.dirty = true;
    }
    fn colors(&self) -> crate::blueprint_theme::CanvasColors {
        crate::blueprint_theme::CanvasColors::from_theme(&self.theme)
    }
    fn group_style(&self) -> CollapseStyle {
        CollapseStyle {
            min_width: 120.,
            header_height: 32.,
            header_padding: Vec2::new(8., 4.),
            body_padding: Vec2::new(0., 8.),
            font_size: 11.,
            extra_font_size: 11.,
            border_width: 0.,
            background: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            body_background: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            header_background: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            text_color: self.colors().palette.muted,
            arrow_color: self.colors().palette.muted,
            header_hover_background: self.colors().palette.elevated,
            ..CollapseStyle::from_theme(&self.theme)
        }
    }
    fn rebuild(&mut self) {
        let style = self.group_style();
        let mut collapse = Collapse::with_style(style);
        // 浏览时保留常用快捷项，检索时每个模板只出现一次。库条目仍按完整身份分列。
        let mut seen = Vec::new();
        for (key, templates) in groups() {
            let templates: Vec<_> = templates
                .into_iter()
                .filter(|t| self.query.is_empty() || !seen.contains(t))
                .filter(|t| matches(*t, &self.query))
                .collect();
            if !self.query.is_empty() {
                seen.extend_from_slice(&templates);
            }
            if templates.is_empty() {
                continue;
            }
            let count = templates.len();
            let body = Rows {
                id: WidgetId::new_v4(),
                bounds: empty_rect(),
                rows: templates
                    .into_iter()
                    .map(|template| {
                        let mut row = Row::new(template, self.state.clone());
                        row.owner = self.id;
                        row.colors = self.colors();
                        row
                    })
                    .collect(),
                dirty: true,
            };
            let mut item = CollapseItem::new(key, key, body)
                .with_expanded(!self.query.is_empty() || self.saved.iter().any(|v| v == key));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique template group");
        }
        let mut library_groups: BTreeMap<String, Vec<LibraryCatalogEntry>> = BTreeMap::new();
        for entry in &self.state.borrow().library_catalog {
            if library_matches(entry, &self.query) {
                let category = library_function(entry)
                    .map_or("待修复", |function| function.category.as_str());
                library_groups
                    .entry(category.to_owned())
                    .or_default()
                    .push(entry.clone());
            }
        }
        for (category, mut entries) in library_groups {
            entries.sort_by(|a, b| {
                (
                    &a.library.id,
                    &a.reference.identity.function_id,
                    &a.reference.identity.contract_version,
                )
                    .cmp(&(
                        &b.library.id,
                        &b.reference.identity.function_id,
                        &b.reference.identity.contract_version,
                    ))
            });
            let key = format!("library:{category}");
            let label = format!("函数库 · {category}");
            let count = entries.len();
            let body = Rows {
                id: WidgetId::new_v4(),
                bounds: empty_rect(),
                dirty: true,
                rows: entries
                    .into_iter()
                    .map(|entry| {
                        let mut row = Row::library(entry, self.state.clone());
                        row.owner = self.id;
                        row.colors = self.colors();
                        row
                    })
                    .collect(),
            };
            let mut item = CollapseItem::new(&key, label, body)
                .with_expanded(!self.query.is_empty() || self.saved.contains(&key));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique library category");
        }
        self.search_canvas = collapse.items().is_empty().then(|| {
            let mut button = Button::new("转到画布搜索");
            button.set_theme_style(|_, style| style.font_size = 12.);
            button.apply_theme(&self.theme);
            button
        });
        self.catalog_revision = self.state.borrow().catalog_revision;
        self.scroll.set_content(Box::new(collapse));
    }
}
impl Drop for Palette {
    fn drop(&mut self) {
        self.state
            .borrow_mut()
            .roots
            .retain(|(id, _)| *id != self.id);
    }
}
impl Widget for Palette {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        crate::blueprint_theme::theme_input(&mut self.search, theme);
        let mut style = self.group_style();
        style.min_width = self.collapse().style().min_width;
        if *self.collapse().style() != style {
            let collapse = self
                .scroll
                .content_mut()
                .unwrap()
                .as_any_mut()
                .downcast_mut::<Collapse>()
                .unwrap();
            *collapse.style_mut() = style;
            self.dirty = true;
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240., 480.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.search);
        if let Some(button) = &self.search_canvas {
            v(button);
        }
        v(&self.scroll);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.search);
        if let Some(button) = &mut self.search_canvas {
            v(button);
        }
        v(&mut self.scroll);
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
        self.availability_epoch = self.state.borrow().availability_epoch;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty
            || self.catalog_changed()
            || self.availability_epoch != self.state.borrow().availability_epoch
        {
            eui::WidgetInvalidation::Layout
        } else if self.dirty
            || self.catalog_changed()
            || self.painted != self.state.borrow().paint_epoch
        {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        // 仅允许一个明确且已展开的结果直接确认。多项由 Tab 聚焦行后确认。
        if ctx.phase() == UiEventPhase::Capture
            && ctx.target() == self.search.id()
            && editor_input::key(event) == Some(KeyIntent::Confirm)
            && !self.search.has_pending_composition()
        {
            let text = self.search.text().to_owned();
            if self.query != text.trim().to_lowercase() {
                self.filter(&text);
                ctx.request_layout();
            }
            if !self.query.is_empty()
                && let Some(drop) = self.single_result().and_then(Row::intent)
            {
                self.state.borrow_mut().drops.push(drop);
            }
            ctx.stop_propagation();
            return;
        }
        // ScrollView 转换子事件前，此祖先先收到未滚动坐标。
        if let Some(pointer) = editor_input::pointer(event) {
            self.state.borrow_mut().pointer = Some((self.id, pointer.position));
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        self.search.render(r);
        r.draw_icon(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
            self.colors().palette.muted,
        );
        self.scroll.render(r);
        r.draw_text(
            self.bounds.min + Vec2::new(8., 42.),
            self.search_hint(),
            self.colors().palette.muted,
            11.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        if let Some(button) = &self.search_canvas {
            r.render_widget(button);
        }
        if let Some(reason) = self.blocked_reason() {
            r.draw_text(
                self.bounds.min + Vec2::new(8., 63.),
                &reason,
                self.colors().palette.muted,
                11.,
                Some((self.bounds.width() - 16.).max(0.)),
            );
        }
        r.pop_clip();
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for Palette {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        let (owner, _, point) = self.state.borrow().preview?;
        if owner != self.id {
            return None;
        }
        Some(eui::OverlayDescriptor {
            kind: eui::OverlayKind::DragPreview,
            bounds: Rect::from_min_max(point + Vec2::new(14., 14.), point + Vec2::new(206., 48.)),
            pointer_policy: eui::OverlayPointerPolicy::PassThrough,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }
    fn render_overlay(&self, r: &mut Renderer) {
        let Some((owner, template, p)) = self.state.borrow().preview else {
            return;
        };
        if owner != self.id {
            return;
        }
        let bounds = Rect::from_min_max(p + Vec2::new(14., 14.), p + Vec2::new(206., 48.));
        r.draw_rounded_rect(
            bounds,
            5.,
            Some(self.colors().palette.surface),
            Some(eui::StrokeStyle::new(self.colors().palette.accent, 1.)),
        );
        let (icon, tint) = icon(template);
        r.draw_icon(
            &icon,
            Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
            self.colors().tint(tint),
        );
        r.draw_text(
            p + Vec2::new(48., 23.),
            self.state
                .borrow()
                .preview_label
                .as_deref()
                .unwrap_or(template.title()),
            self.colors().palette.text,
            12.,
            None,
        );
    }
}

impl eui::WidgetSurface for Palette {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.refresh_catalog();
        self.bounds = r;
        self.search.arrange_in_slot(Rect::from_min_max(
            r.min + Vec2::new(8., 8.),
            Vec2::new((r.max.x - 8.).max(r.min.x + 8.), r.min.y + 36.),
        ));
        if let Some(content) = self.scroll.content_mut()
            && let Some(collapse) = content.as_any_mut().downcast_mut::<Collapse>()
        {
            collapse.style_mut().min_width = r.width().max(0.);
        }
        let blocked = self.blocked_reason().is_some();
        let mut top = if blocked { 88. } else { 64. };
        if let Some(button) = &mut self.search_canvas {
            button.set_enabled(!blocked);
            let min = r.min + Vec2::new(8., top);
            button.arrange_in_slot(Rect::from_min_max(
                min,
                min + Vec2::new((r.width() - 16.).max(0.), 28.),
            ));
            top += 36.;
        }
        self.scroll.layout(
            r.min + Vec2::new(0., top),
            Vec2::new(r.width(), (r.height() - top).max(0.)),
        );
        self.dirty = true;
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
        );
        if let Some((owner, t, p)) = self.state.borrow().preview
            && owner == self.id
        {
            c.request(
                &icon(t).0,
                Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
            );
        }
    }
}
/// 节点库可见条目容器，负责子行布局及失效传播。
struct Rows {
    id: WidgetId,
    bounds: Rect,
    rows: Vec<Row>,
    dirty: bool,
}
impl Widget for Rows {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(160., self.rows.iter().map(Row::height).sum())
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        let mut y = 0.;
        for row in &mut self.rows {
            let height = row.height();
            row.layout(p + Vec2::new(0., y), Vec2::new(size.x, height));
            y += height;
        }
        self.dirty = true;
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        for row in &self.rows {
            v(row);
        }
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        for row in &mut self.rows {
            v(row);
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        for row in &self.rows {
            row.render(r);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
}
/// 单条节点库条目的本地拖动状态，绑定原目录和画布代际。
#[derive(Clone)]
struct Drag {
    drop: PaletteDrop,
    start: Vec2,
    moved: bool,
    generation: u64,
}
/// 节点模板或库调用的保留卡片，负责命中、绘制及拖动候选。
struct Row {
    colors: crate::blueprint_theme::CanvasColors,
    id: WidgetId,
    owner: WidgetId,
    bounds: Rect,
    template: NodeTemplate,
    library: Option<LibraryCatalogEntry>,
    subtitle: Option<String>,
    catalog_revision: u64,
    state: Rc<RefCell<State>>,
    drag: Option<Drag>,
    focused: bool,
    dirty: bool,
    painted: u64,
}
impl Row {
    fn new(template: NodeTemplate, state: Rc<RefCell<State>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: empty_rect(),
            template,
            colors: Default::default(),
            library: None,
            subtitle: None,
            catalog_revision: 0,
            state,
            owner: WidgetId::new_v4(),
            drag: None,
            focused: false,
            dirty: true,
            painted: 0,
        }
    }
    fn library(entry: LibraryCatalogEntry, state: Rc<RefCell<State>>) -> Self {
        let mut row = Self::new(NodeTemplate::LibraryCall, state);
        let function = library_function(&entry);
        let call = function.map_or("未解析", |function| match function.call_kind {
            CallableKind::Function => "函数",
            CallableKind::Task => object_node_kind(&entry).unwrap_or("任务"),
        });
        let source = match &entry.reference.implementation {
            ImplementationRef::Builtin { .. } => "内置",
            ImplementationRef::Wasm { .. } => "WASM",
        };
        row.subtitle = Some(format!(
            "{} · {} {} · {}",
            entry.library.name, source, entry.library.version, call
        ));
        row.catalog_revision = row.state.borrow().catalog_revision;
        row.library = Some(entry);
        row
    }
    fn title(&self) -> &str {
        self.library
            .as_ref()
            .map_or(self.template.title(), |entry| {
                library_function(entry)
                    .map_or("缺失的函数声明", |function| function.name.as_str())
            })
    }
    fn visually_enabled(&self) -> bool {
        let state = self.state.borrow();
        if state.availability.is_none() {
            drop(state);
            return self.intent().is_some();
        }
        let enabled = state.appearance.as_ref().is_some_and(|appearance| {
            if self.library.is_some() {
                appearance.library_enabled
            } else {
                appearance.node_enabled
            }
        });
        enabled
            && self
                .library
                .as_ref()
                .is_none_or(|entry| library_problem(entry).is_none())
    }
    fn height(&self) -> f32 {
        if self.library.is_some() { 50. } else { 34. }
    }
    fn visual_template(&self) -> NodeTemplate {
        if self
            .library
            .as_ref()
            .and_then(library_function)
            .is_some_and(|function| function.call_kind == CallableKind::Task)
        {
            NodeTemplate::CallTask
        } else {
            self.template
        }
    }
    fn intent(&self) -> Option<PaletteDrop> {
        let s = self.state.borrow();
        if !s.writable
            || s.availability.as_ref().is_some_and(|a| {
                a.reason(
                    s.context,
                    if self.library.is_some() {
                        "blueprint.library_call_create"
                    } else {
                        "blueprint.node_create"
                    },
                )
                .is_some()
            })
        {
            return None;
        }
        if self.template == NodeTemplate::LibraryCall && self.library.is_none() {
            return None;
        }
        if let Some(entry) = &self.library {
            if s.catalog_revision != self.catalog_revision
                || library_function(entry).is_none()
                || library_problem(entry).is_some()
            {
                return None;
            }
        }
        let context = s.context?;
        let geometry = s.geometry.filter(|g| g.context == context)?;
        Some(PaletteDrop {
            context,
            template: self.template,
            point: None,
            geometry,
            library: self.library.clone(),
        })
    }
    fn begin(&mut self, point: Vec2) {
        self.drag = self.intent().map(|drop| Drag {
            drop,
            start: point,
            moved: false,
            generation: self.state.borrow().generation,
        });
    }
    fn finish(&mut self, point: Vec2) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let mut s = self.state.borrow_mut();
        s.preview = None;
        s.preview_label = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
        if s.generation != drag.generation
            || !s.writable
            || s.context != Some(drag.drop.context)
            || s.geometry != Some(drag.drop.geometry)
        {
            return;
        }
        drag.drop.point = drag.moved.then_some(point);
        s.drops.push(drag.drop);
    }
    fn icon_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(14., 8.),
            self.bounds.min + Vec2::new(32., 26.),
        )
    }
    fn add_rect(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(self.bounds.max.x - 24., self.bounds.min.y + 10.),
            Vec2::new(self.bounds.max.x - 10., self.bounds.min.y + 24.),
        )
    }
}
impl Widget for Row {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        let colors = crate::blueprint_theme::CanvasColors::from_theme(theme);
        self.dirty |= self.colors != colors;
        self.colors = colors;
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(180., self.height())
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        self.dirty = true;
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // 行几何固定；权限与拖放反馈只影响绘制。
        if self.dirty || self.painted != self.state.borrow().paint_epoch {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        if self.focused {
            r.draw_rounded_rect(
                self.bounds,
                math::CornerRadii::same(4.),
                None,
                Some(eui::StrokeStyle::new(self.colors.palette.accent, 1.)),
            );
        }
        let (icon, tint) = icon(self.visual_template());
        let color = template_result_type(self.template)
            .map_or_else(|| self.colors.tint(tint), |ty| self.colors.pin(ty));
        r.draw_icon(&icon, self.icon_rect(), color);
        r.push_clip(Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                (self.bounds.max.x - 30.).max(self.bounds.min.x),
                self.bounds.max.y,
            ),
        ));
        r.draw_text(
            self.bounds.min + Vec2::new(42., 9.),
            self.title(),
            if self.visually_enabled() {
                self.colors.palette.text
            } else {
                self.colors.palette.muted
            },
            12.,
            None,
        );
        if let Some(subtitle) = &self.subtitle {
            let diagnostic = self.library.as_ref().and_then(library_problem);
            r.draw_text(
                self.bounds.min + Vec2::new(42., 29.),
                diagnostic.unwrap_or(subtitle),
                self.colors.palette.muted,
                10.,
                None,
            );
        }
        r.pop_clip();
        r.draw_icon(
            &cell_icons::builtin::actions::ADD,
            self.add_rect(),
            self.colors.palette.muted,
        );
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let eui::UiEventKind::Focus(focus) = &event.kind {
            self.focused = focus.kind == eui::UiFocusEventKind::In;
            self.dirty = true;
            ctx.request_paint();
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.generation != self.state.borrow().generation)
        {
            self.drag = None;
            ctx.release_pointer();
        }
        if let Some(pointer) = editor_input::pointer(event) {
            let point = self
                .state
                .borrow()
                .pointer
                .filter(|(owner, _)| *owner == self.owner)
                .map_or(pointer.position, |(_, point)| point);
            match pointer.phase {
                PointerPhase::Begin => {
                    self.begin(point);
                    if self.drag.is_some() {
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::Update => {
                    let preview_label = self.title().to_owned();
                    let preview_template = self.visual_template();
                    if let Some(d) = &mut self.drag {
                        let v = point - d.start;
                        d.moved |= v.x * v.x + v.y * v.y > 16.;
                        let mut s = self.state.borrow_mut();
                        if s.generation == d.generation && d.moved {
                            s.preview = Some((self.owner, preview_template, point));
                            s.preview_label = Some(preview_label);
                            s.paint_epoch = s.paint_epoch.wrapping_add(1);
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::End => {
                    self.finish(point);
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                PointerPhase::Cancel => {
                    self.drag = None;
                    let mut s = self.state.borrow_mut();
                    s.preview = None;
                    s.preview_label = None;
                    s.paint_epoch = s.paint_epoch.wrapping_add(1);
                    ctx.release_pointer();
                }
                _ => {}
            }
        } else if editor_input::is_focus_out(event) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.preview_label = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        } else if editor_input::key(event) == Some(KeyIntent::Confirm) {
            if let Some(drop) = self.intent() {
                self.state.borrow_mut().drops.push(drop);
                ctx.stop_propagation();
            }
        } else if editor_input::key(event) == Some(KeyIntent::Cancel) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.preview_label = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if true {
                eui::FocusPolicy::Strong
            } else {
                eui::FocusPolicy::None
            },
            enabled: self.intent().is_some(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for Row {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some(format!(
                "添加 {}{}",
                self.title(),
                self.subtitle
                    .as_ref()
                    .map(|value| format!("，{value}"))
                    .unwrap_or_default()
            )),
            read_only: self.intent().is_none(),
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for Row {
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(&icon(self.visual_template()).0, self.icon_rect());
        c.request(&cell_icons::builtin::actions::ADD, self.add_rect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt};
    use eui::PointerEventKind;
    use eui::{BoundedSemanticsWidget, OverlayWidget, WidgetExt};
    pub(super) fn context() -> (BlueprintEditContext, CanvasGeometry) {
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&blueprint_editor::BlueprintEditor::new()),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        (
            context,
            CanvasGeometry {
                widget: WidgetId::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)),
                origin: Vec2::ZERO,
                scale: 1.,
                context,
                lease: 3,
            },
        )
    }
    #[test]
    fn every_palette_template_uses_current_declared_graph_and_write_gate() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        {
            let mut state = palette.state.borrow_mut();
            state.context = Some(context);
            state.geometry = Some(geometry);
            state.writable = true;
        }
        for template in NodeTemplate::ALL {
            let row = Row::new(template, palette.state.clone());
            if template == NodeTemplate::LibraryCall {
                assert!(row.intent().is_none());
                assert!(row.semantics().read_only);
                continue;
            }
            assert_eq!(row.intent().unwrap().context, context);
            assert!(!row.semantics().read_only);
        }
        palette.state.borrow_mut().writable = false;
        let row = Row::new(NodeTemplate::GetVariable, palette.state.clone());
        assert!(row.intent().is_none());
        assert!(row.semantics().read_only);
    }

    #[test]
    fn real_collapse_contains_registered_templates_and_restores_user_expansion() {
        let palette = BlueprintPalette::new();
        let mut widget = Palette::new(palette.state.clone());
        assert_eq!(widget.collapse().items().len(), groups().len());
        assert_eq!(
            groups()
                .iter()
                .take(4)
                .map(|(label, _)| *label)
                .collect::<Vec<_>>(),
            vec!["常用", "数据", "数学", "工具"]
        );
        assert_eq!(widget.collapse().active_keys(), vec!["常用"]);
        let all: Vec<_> = groups().into_iter().flat_map(|(_, g)| g).collect();
        for t in NodeTemplate::ALL {
            assert_eq!(
                all.contains(&t),
                !matches!(
                    t,
                    NodeTemplate::FunctionEntry
                        | NodeTemplate::Return
                        | NodeTemplate::LibraryCall
                        | NodeTemplate::InputEvent
                )
            );
        }
        widget
            .scroll
            .content_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<Collapse>()
            .unwrap()
            .set_expanded("数学", true);
        widget.filter("PrintString");
        assert_eq!(widget.collapse().items().len(), 1);
        assert_eq!(widget.collapse().active_keys(), vec!["常用"]);
        widget.filter("");
        assert_eq!(widget.collapse().active_keys(), vec!["常用", "数学"]);
        assert!(matches(NodeTemplate::Delay, "等待"));
        assert!(matches(NodeTemplate::PrintString, "print string"));
        assert!(!matches(NodeTemplate::Float, "print"));
    }
    #[test]
    fn palette_search_enter_adds_one_expanded_print_result_and_never_guesses() {
        for query in ["打印", "打印字符串", "输出文本", "Print", "for", "Count"] {
            let palette = BlueprintPalette::new();
            let (context, geometry) = context();
            palette.set_context(Some(context), Some(geometry), true);
            let widget = Palette::new(palette.state.clone());
            let input = widget.search.id();
            let mut scene = eui::UiScene::new(widget);
            let size = Vec2::new(220., 260.);
            scene.request_focus(input);
            scene.update(size, Default::default());
            let frame = scene.update_with_event(
                size,
                Default::default(),
                eui::UiEventKind::Text(eui::UiTextEvent { text: query.into() }),
            );
            for action in &frame.actions {
                palette.handle_action(action, &mut scene);
            }
            scene.update(size, Default::default());
            let widget = scene.root().as_any().downcast_ref::<Palette>().unwrap();
            assert_eq!(widget.query, query.to_lowercase());
            assert!(widget.search.allow_clear());
            assert!(palette.take_drops().is_empty());
            match query {
                "Count" => {
                    assert!(widget.search_hint().contains("没有匹配"));
                    let button = widget.search_canvas.as_ref().unwrap();
                    assert!(button.bounds().min.y > widget.search.bounds().max.y);
                    assert!(button.bounds().max.y <= widget.scroll.bounds().min.y);
                }
                "for" => assert!(widget.search_hint().contains("Tab")),
                _ => {
                    assert_eq!(widget.single_result().unwrap().title(), "Print String");
                    assert!(widget.search_hint().contains("Enter"));
                }
            }
            scene.update_with_event(
                size,
                Default::default(),
                eui::UiEventKind::Key(eui::UiKeyEvent {
                    key: eui::UiKey::Enter,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
            let drops = palette.take_drops();
            if matches!(query, "Count" | "for") {
                assert!(drops.is_empty());
            } else {
                assert_eq!(drops.len(), 1);
                assert_eq!(drops[0].template, NodeTemplate::PrintString);
                assert_eq!(drops[0].geometry, geometry);
            }
        }
    }

    #[test]
    fn only_unambiguous_value_templates_advertise_a_result_type() {
        for (template, ty) in [
            (NodeTemplate::Boolean, PinType::Boolean),
            (NodeTemplate::Integer, PinType::Integer),
            (NodeTemplate::Float, PinType::Number),
            (NodeTemplate::FormatText, PinType::String),
            (NodeTemplate::Compare, PinType::Boolean),
        ] {
            assert_eq!(template_result_type(template), Some(ty));
        }
        for template in [
            NodeTemplate::GetVariable,
            NodeTemplate::SetLocal,
            NodeTemplate::LibraryCall,
            NodeTemplate::PrintString,
            NodeTemplate::InputEvent,
        ] {
            assert_eq!(template_result_type(template), None);
        }
    }

    #[test]
    fn palette_theme_preserves_search_and_groups_and_styles_filtered_rows() {
        let mut widget = Palette::new(Default::default());
        widget.search.set_text("print");
        let search = widget.search.id();
        let group = widget.collapse().id();
        let theme = eui::Theme::light();
        theme.apply_to_subtree(&mut widget);
        assert_eq!(widget.search.id(), search);
        assert_eq!(widget.search.text(), "print");
        assert_eq!(widget.search.style().background, theme.palette.field);
        assert_eq!(widget.collapse().id(), group);
        assert_eq!(widget.collapse().style().text_color, theme.palette.muted);
        widget.filter("print");
        assert_eq!(widget.collapse().style().text_color, theme.palette.muted);
        let mut found = false;
        (widget.collapse() as &dyn Widget).visit_all_children(&mut |body| {
            let rows = body.as_any().downcast_ref::<Rows>().unwrap();
            for row in &rows.rows {
                assert_eq!(row.colors.palette, theme.palette);
                found = true;
            }
        });
        assert!(found);
        eui::Theme::default().apply_to_subtree(&mut widget);
        assert_eq!(
            widget.collapse().style().text_color,
            eui::Theme::dark().palette.muted
        );
        assert_eq!(widget.search.text(), "print");
    }

    #[test]
    fn drag_freezes_geometry_and_context_and_cancels_on_change_or_readonly() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let mut row = Row::new(NodeTemplate::BeginPlay, palette.state.clone());
        row.begin(Vec2::new(5., 5.));
        row.drag.as_mut().unwrap().moved = true;
        row.finish(Vec2::new(200., 150.));
        let drops = palette.take_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].geometry, g);
        assert_eq!(drops[0].point, Some(Vec2::new(200., 150.)));
        row.begin(Vec2::ZERO);
        let mut moved = g;
        moved.lease += 1;
        palette.set_context(Some(c), Some(moved), true);
        row.finish(Vec2::new(10., 10.));
        assert!(palette.take_drops().is_empty());
        row.begin(Vec2::ZERO);
        palette.set_context(Some(c), Some(moved), false);
        row.finish(Vec2::new(10., 10.));
        assert!(palette.take_drops().is_empty());
        assert!(row.intent().is_none());
    }
    fn assert_active_subtree_clean(widget: &dyn Widget) {
        assert_eq!(
            widget.invalidation(),
            eui::WidgetInvalidation::Clean,
            "{} retained invalidation after rendering",
            widget.type_name()
        );
        widget.visit_children(&mut assert_active_subtree_clean);
    }

    #[test]
    fn geometry_navigation_reuses_palette_layout_and_mesh_but_revokes_drag_lease() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let widget = Palette::new(palette.state.clone());
        let mut scene = eui::UiScene::new(widget);
        let size = Vec2::new(260., 600.);
        scene.update(size, Default::default());
        let before = scene.update(size, Default::default());
        assert_active_subtree_clean(scene.root());
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.mark_clean();
        row.begin(Vec2::ZERO);
        let pressed_generation = row.drag.as_ref().unwrap().generation;
        for step in 1..=12 {
            let mut panned = geometry;
            panned.origin += Vec2::new(step as f32 * 10., step as f32 * 5.);
            palette.set_context(Some(context), Some(panned), true);
            palette.invalidate_changed_views(&mut scene);
            // 仅几何变化应保留节点库 Mesh；指针分派有独立的场景绘制失效，下面另行测试。
            let frame = scene.update(size, Default::default());
            assert_active_subtree_clean(scene.root());
            assert_eq!(
                frame.timings.layout_passes, 0,
                "pan must not relayout the palette"
            );
            assert!(
                !frame.timings.mesh_rebuilt,
                "pan must not repaint palette rows"
            );
            assert!(std::sync::Arc::ptr_eq(&before.mesh, &frame.mesh));
            assert!(!row.is_dirty());
        }
        // 非空闲指针输入绕过 UiScene 空闲快路；场景可重建帧 Mesh，但节点库控件不得请求布局。
        for step in 1..=12 {
            let frame = scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: size + Vec2::new(step as f32, 20.),
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(frame.timings.layout_passes, 0);
            assert_active_subtree_clean(scene.root());
            assert!(!row.is_dirty());
        }
        assert_ne!(palette.state.borrow().generation, pressed_generation);
        row.finish(Vec2::new(200., 180.));
        assert!(
            palette.take_drops().is_empty(),
            "the unchanged palette mesh must not preserve an obsolete drop lease"
        );
    }

    #[test]
    fn graph_switch_rejects_old_drop_and_mismatched_canvas_geometry() {
        let palette = BlueprintPalette::new();
        let (a, geometry) = context();
        palette.set_context(Some(a), Some(geometry), true);
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.begin(Vec2::ZERO);
        assert!(row.drag.is_some());
        let b = BlueprintEditContext {
            graph: blueprint_editor::GraphTarget::Definition {
                definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
                graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
            },
            ..a
        };
        palette.set_context(Some(b), Some(geometry), true);
        row.finish(Vec2::ZERO);
        assert!(palette.take_drops().is_empty());
        assert!(row.intent().is_none());
        palette.set_context(
            Some(b),
            Some(CanvasGeometry {
                context: b,
                ..geometry
            }),
            true,
        );
        assert_eq!(row.intent().unwrap().context, b);
    }
    #[test]
    fn context_permission_and_availability_refresh_rows_without_layout() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let mut widget = Palette::new(palette.state.clone());
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        widget.mark_clean();
        row.mark_clean();
        palette.set_context(Some(context), Some(geometry), false);
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Paint);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Paint);
        assert!(row.semantics().read_only);
        assert!(row.intent().is_none());
        palette.set_context(Some(context), Some(geometry), true);
        widget.mark_clean();
        row.mark_clean();
        let mut newer_context = context;
        newer_context.document_revision += 1;
        let mut newer_geometry = geometry;
        newer_geometry.context = newer_context;
        palette.set_context(Some(newer_context), Some(newer_geometry), true);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Clean);
        assert_eq!(row.intent().unwrap().context, newer_context);
        assert!(!row.semantics().read_only);
        row.mark_clean();
        palette.set_context(Some(newer_context), None, true);
        assert_eq!(row.invalidation(), eui::WidgetInvalidation::Paint);
        assert!(row.intent().is_none());
    }

    #[test]
    fn geometry_change_clears_and_repaints_visible_drag_preview() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let mut widget = Palette::new(palette.state.clone());
        palette.state.borrow_mut().preview =
            Some((widget.id, NodeTemplate::Float, Vec2::new(30., 40.)));
        widget.mark_clean();
        assert!(widget.overlay_descriptor().is_some());
        let mut panned = geometry;
        panned.origin += Vec2::new(10., 20.);
        palette.set_context(Some(context), Some(panned), true);
        assert!(widget.overlay_descriptor().is_none());
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Paint);
        widget.mark_clean();
        palette.set_context(Some(context), Some(panned), true);
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Clean);
    }

    #[test]
    fn search_cancel_invalidates_drag_without_changing_document_context() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let mut row = Row::new(NodeTemplate::Float, palette.state.clone());
        row.begin(Vec2::ZERO);
        palette.cancel();
        row.finish(Vec2::new(100., 100.));
        assert!(palette.take_drops().is_empty());
        assert_eq!(palette.state.borrow().context, Some(c));
    }
    #[test]
    fn search_value_changed_routes_only_its_real_text_input() {
        let palette = BlueprintPalette::new();
        let widget = Palette::new(palette.state.clone());
        let root = widget.id;
        let search = widget.search.id();
        let mut scene = eui::UiScene::new(widget);
        let action = UiAction::new(search, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("delay".into()));
        assert!(palette.handle_action(&action, &mut scene));
        scene.with_widget_mut(root, |w| {
            let p = w.as_any_mut().downcast_mut::<Palette>().unwrap();
            assert_eq!(p.query, "delay");
            assert_eq!(p.collapse().items().len(), 1);
        });
        let foreign = UiAction::new(WidgetId::new_v4(), UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("float".into()));
        assert!(!palette.handle_action(&foreign, &mut scene));
    }
    #[test]
    fn drag_overlay_is_pass_through_and_leaves_library_inline() {
        let palette = BlueprintPalette::new();
        let widget = Palette::new(palette.state.clone());
        palette.state.borrow_mut().preview =
            Some((widget.id, NodeTemplate::Float, Vec2::new(30., 40.)));
        let descriptor = widget.overlay_descriptor().unwrap();
        assert_eq!(descriptor.kind, eui::OverlayKind::DragPreview);
        assert_eq!(
            descriptor.pointer_policy,
            eui::OverlayPointerPolicy::PassThrough
        );
        assert!(!descriptor.portal);
        assert!(!descriptor.focus_scope);
        palette.cancel();
        assert!(widget.overlay_descriptor().is_none());
    }
    #[test]
    fn scrolled_library_drag_releases_in_screen_coordinates() {
        let palette = BlueprintPalette::new();
        let (c, g) = context();
        palette.set_context(Some(c), Some(g), true);
        let widget = Palette::new(palette.state.clone());
        let root = widget.id;
        let mut scene = eui::UiScene::new(widget);
        let size = Vec2::new(240., 180.);
        scene.update(size, Default::default());
        scene.with_widget_mut(root, |w| {
            w.as_any_mut()
                .downcast_mut::<Palette>()
                .unwrap()
                .scroll
                .set_scroll_offset(Vec2::new(0., 50.));
        });
        scene.update(size, Default::default());
        let p = scene.root().as_any().downcast_ref::<Palette>().unwrap();
        let rows = p
            .collapse()
            .item("常用")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap();
        let start = rows.rows[1].bounds.min + Vec2::new(60., 17.) - p.scroll.scroll_offset();
        let target = Vec2::new(500., 140.);
        for (position, kind) in [
            (start, PointerEventKind::Down),
            (target, PointerEventKind::Move),
            (target, PointerEventKind::Up),
        ] {
            scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: kind != PointerEventKind::Up,
                        released: kind == PointerEventKind::Up,
                    }),
                    pointer_pressed: kind == PointerEventKind::Down,
                    ..Default::default()
                },
            );
        }
        let drops = palette.take_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].point, Some(target));
        assert_eq!(drops[0].template, NodeTemplate::Branch);
    }

    pub(super) fn library_entry(id: &str, name: &str) -> LibraryCatalogEntry {
        use blueprint_editor::function_library_contract::*;
        let library = Arc::new(LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: id.into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: name.into(),
            description: "自定义算法库".into(),
            types: Vec::new(),
            functions: vec![CallableSpec {
                host_context: None,
                id: "custom_sum".into(),
                version: "1.0.0".into(),
                name: "相加".into(),
                category: "自定义/数学".into(),
                description: "Custom scalar addition".into(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Function,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                inputs: vec![],
                parameters: vec![],
                outputs: vec![],
                capabilities: vec![],
                errors: vec![],
            }],
        });
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "custom_sum".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test-v1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        LibraryCatalogEntry {
            library,
            reference,
            package_source: None,
        }
    }

    #[test]
    fn catalog_lists_same_named_functions_as_distinct_exact_entries() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let first = library_entry("org.first.math", "第一函数库");
        let second = library_entry("org.second.math", "第二函数库");
        palette.set_library_catalog(vec![first.clone(), second.clone()]);
        let mut widget = Palette::new(palette.state.clone());
        widget.filter("custom");
        assert_eq!(widget.collapse().items().len(), 1);
        let rows = widget
            .collapse()
            .item("library:自定义/数学")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap();
        assert_eq!(rows.rows.len(), 2);
        assert_eq!(rows.rows[0].title(), "相加");
        assert_eq!(rows.rows[1].title(), "相加");
        assert_ne!(rows.rows[0].subtitle, rows.rows[1].subtitle);
        for (row, expected) in rows.rows.iter().zip([&first, &second]) {
            let drop = row.intent().unwrap();
            assert_eq!(drop.template, NodeTemplate::LibraryCall);
            assert_eq!(drop.library.as_ref(), Some(expected));
            assert_eq!(drop.context, context);
        }
        widget.filter("org.second.math");
        let rows = widget
            .collapse()
            .item("library:自定义/数学")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap();
        assert_eq!(rows.rows.len(), 1);
        assert_eq!(rows.rows[0].library.as_ref(), Some(&second));
        assert!(
            !groups()
                .into_iter()
                .flat_map(|(_, group)| group)
                .any(|template| template == NodeTemplate::LibraryCall)
        );
    }

    #[test]
    fn catalog_refresh_preserves_stable_snapshot_and_retires_old_drag() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let first = library_entry("org.first.math", "第一函数库");
        palette.set_library_catalog(vec![first.clone()]);
        let mut widget = Palette::new(palette.state.clone());
        widget.mark_clean();
        let revision = palette.state.borrow().catalog_revision;
        palette.set_library_catalog(vec![first.clone()]);
        assert_eq!(palette.state.borrow().catalog_revision, revision);
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Clean);
        let mut old = Row::library(first, palette.state.clone());
        old.begin(Vec2::ZERO);
        let replacement = library_entry("org.second.math", "第二函数库");
        palette.set_library_catalog(vec![replacement.clone()]);
        old.finish(Vec2::new(300., 100.));
        assert!(old.intent().is_none());
        assert!(palette.take_drops().is_empty());
        assert_eq!(widget.invalidation(), eui::WidgetInvalidation::Layout);
        widget.refresh_catalog();
        widget.filter("org.second.math");
        let row = widget
            .collapse()
            .item("library:自定义/数学")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap()
            .rows
            .first()
            .unwrap();
        assert_eq!(row.intent().unwrap().library.as_ref(), Some(&replacement));
    }

    #[test]
    fn missing_or_unsupported_entries_are_visible_readonly_diagnostics() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let mut missing = library_entry("org.missing.math", "缺失目录");
        missing.reference.identity.function_id = "absent".into();
        palette.set_library_catalog(vec![missing.clone()]);
        let row = Row::library(missing, palette.state.clone());
        assert_eq!(row.title(), "缺失的函数声明");
        assert!(row.intent().is_none());
        assert!(row.semantics().read_only);
        let mut unsupported = library_entry("org.foreign.math", "其它平台");
        if let ImplementationRef::Builtin { targets, .. } =
            &mut unsupported.reference.implementation
        {
            *targets = vec![if cfg!(target_arch = "wasm32") {
                LibraryTarget::Native
            } else {
                LibraryTarget::Web
            }];
        }
        palette.set_library_catalog(vec![unsupported.clone()]);
        let row = Row::library(unsupported, palette.state.clone());
        assert_eq!(
            row.library.as_ref().and_then(library_problem),
            Some("当前平台不可用")
        );
        assert!(row.intent().is_none());
    }

    #[test]
    fn real_library_drag_keeps_entry_and_screen_geometry_without_document_write() {
        let palette = BlueprintPalette::new();
        let (context, geometry) = context();
        palette.set_context(Some(context), Some(geometry), true);
        let entry = library_entry("org.custom.math", "自定义函数库");
        palette.set_library_catalog(vec![entry.clone()]);
        let mut widget = Palette::new(palette.state.clone());
        widget.filter("custom");
        let mut scene = eui::UiScene::new(widget);
        let size = Vec2::new(280., 260.);
        scene.update(size, Default::default());
        let palette_widget = scene.root().as_any().downcast_ref::<Palette>().unwrap();
        let rows = palette_widget
            .collapse()
            .item("library:自定义/数学")
            .unwrap()
            .content()
            .as_any()
            .downcast_ref::<Rows>()
            .unwrap();
        let start = rows.rows[0].bounds.min + Vec2::new(60., 16.);
        let target = Vec2::new(500., 140.);
        for (position, kind) in [
            (start, PointerEventKind::Down),
            (target, PointerEventKind::Move),
            (target, PointerEventKind::Up),
        ] {
            scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: kind != PointerEventKind::Up,
                        released: kind == PointerEventKind::Up,
                    }),
                    pointer_pressed: kind == PointerEventKind::Down,
                    ..Default::default()
                },
            );
        }
        let drops = palette.take_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].library.as_ref(), Some(&entry));
        assert_eq!(drops[0].point, Some(target));
        assert_eq!(drops[0].geometry, geometry);
        assert_eq!(palette.state.borrow().context, Some(context));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
#[ignore = "CELL_OBJECT_GUESTS contains the sealed engine .cellfn fixtures"]
fn object_package_palette_routes_field_and_event_search_to_exact_nodes() {
    use cell_id::{IdGenerator, SystemIdGenerator};
    for language in ["rust", "c"] {
        let root = std::path::PathBuf::from(std::env::var_os("CELL_OBJECT_GUESTS").unwrap());
        let archive = std::fs::read(root.join(format!("{language}.cellfn"))).unwrap();
        let descriptor = blueprint_editor::FunctionPackageDocument::from_archive(&archive).unwrap();
        let source = blueprint_editor::LibraryPackageSource {
            project: SystemIdGenerator.next_raw(),
            asset: SystemIdGenerator.next_raw(),
            revision: SystemIdGenerator.next_raw(),
        };
        let entries = descriptor.catalog_entries(source).unwrap();
        let palette = BlueprintPalette::new();
        palette.set_library_catalog(entries);
        let mut widget = Palette::new(palette.state.clone());
        for (query, title, kind) in [
            ("构造对象", "engine.create", "构造对象"),
            ("对象方法 cycle_completed", "engine.advance", "对象方法"),
            ("read_angle state_cycles", "engine.read_angle", "对象方法"),
        ] {
            widget.filter(query);
            let rows = widget
                .collapse()
                .item("library:engine")
                .unwrap()
                .content()
                .as_any()
                .downcast_ref::<Rows>()
                .unwrap();
            assert_eq!(rows.rows.len(), 1);
            let row = &rows.rows[0];
            assert_eq!(row.title(), title);
            assert!(row.subtitle.as_ref().unwrap().contains(kind));
            assert_eq!(row.visual_template(), NodeTemplate::CallTask);
            assert_eq!(row.library.as_ref().unwrap().package_source, Some(source));
        }
    }
}
