//! A disposable binding draft. Widgets never become Scene author state; confirmation dispatches
//! exactly one revision-checked Project Command through the same controller as headless callers.
use crate::effect_binding_view::{
    EffectBindingForm, EffectBindingShell, effect_choice_row, effect_number_row, effect_text_row,
};
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::{
        EffectAnchorBinding, EffectClipPhaseMap, EffectClockBinding, EffectComponent, EffectTarget,
        SceneComponentId, SceneComponentKind, SceneEntityId, SceneTransform,
    },
    effects::EffectAsset,
    projection::{ProjectedComponentId, ProjectedEntityId, ResourceVersion},
};
use db::AssetId;
use editor_ui_shared::field_rows::{FieldRowKey, KeyedFieldRows};
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use math::Vec2;
use scene_editor::{AssetResourceSnapshot, SceneEditTarget, SceneResourceSnapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Narrow authorized inputs and the one author-command submitter supplied by
/// the application Host. The dialog owns only a disposable interaction Draft.
pub trait EffectBindingHost {
    fn scene_snapshot(&self) -> Option<&SceneResourceSnapshot>;
    fn current_project_id(&self) -> Option<db::ProjectId>;
    fn active_scene_asset(&self) -> Option<AssetId>;
    fn scene_selected_entity(&self) -> Option<SceneEntityId>;
    fn has_project_write_access(&self) -> bool;
    fn can_modify_project(&self) -> bool;
    fn scene_effect_options(&self) -> Result<Vec<(ResourceVersion, String)>, String>;
    fn effect_preview(&self, asset: AssetId) -> Option<Arc<AssetResourceSnapshot>>;
    fn effect_preview_error(&self, asset: AssetId) -> Option<&str>;
    fn request_effect_preview(&mut self, asset: AssetId);
    fn set_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        component: SceneComponentId,
        effect: EffectComponent,
    ) -> Result<(), String>;
    fn add_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        entity: SceneEntityId,
        effect: EffectComponent,
    ) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NumberField {
    Seed,
    Phase,
    Intensity,
    Tint(usize),
    Offset(LocalId, usize),
    Start(AssetId),
    End(AssetId),
}
#[derive(Clone)]
enum Control {
    Component,
    Resource,
    Clock,
    Anchor(LocalId),
    Number(NumberField),
    Enabled,
    Confirm,
    Cancel,
}
enum DynamicRowKind {
    Text,
    Choice {
        options: Vec<(String, String)>,
        index: usize,
        control: Control,
    },
    Number {
        value: String,
        control: Control,
    },
}
struct DynamicRow {
    key: FieldRowKey<DynamicTarget>,
    label: String,
    kind: DynamicRowKind,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DynamicTarget {
    Entity(SceneEntityId),
    Clip {
        owner: SceneEntityId,
        animator: EffectTarget,
        clip: AssetRef,
    },
}
#[derive(Clone)]
struct TargetChoice {
    label: String,
    target: EffectTarget,
}
#[derive(Clone)]
struct ClockChoice {
    label: String,
    target: EffectTarget,
    clips: Vec<(AssetRef, String)>,
}
struct Draft {
    component: Option<SceneComponentId>,
    binding: EffectComponent,
    version: ResourceVersion,
    definition: Option<Arc<EffectAsset>>,
    numbers: BTreeMap<NumberField, String>,
    read_only: Option<String>,
    rebind_anchors: bool,
}
struct Baseline {
    target: SceneEditTarget,
    author_revision: u64,
    entity: SceneEntityId,
    writable: bool,
    snapshot: Arc<SceneResourceSnapshot>,
}
pub struct EffectBindingDialog {
    pub modal: WidgetId,
    status: Option<WidgetId>,
    confirm: Option<WidgetId>,
    open: bool,
    stale: bool,
    message: String,
    baseline: Option<Baseline>,
    draft: Option<Draft>,
    resources: Vec<(ResourceVersion, String)>,
    components: Vec<(SceneComponentId, EffectComponent)>,
    targets: Vec<TargetChoice>,
    clocks: Vec<ClockChoice>,
    controls: Vec<(WidgetId, Control)>,
    shell_template: Option<editor_ui_shared::TemplateInstance>,
    form_template: Option<editor_ui_shared::TemplateInstance>,
    dynamic_rows: Option<KeyedFieldRows<DynamicTarget>>,
}
impl EffectBindingDialog {
    pub fn new() -> (WidgetRef, Self) {
        let mut modal = eui::Modal::new(Box::new(eui::Label::new("特效绑定")));
        modal.set_visible(false);
        modal.set_dismiss_on_background(false);
        let id = modal.id();
        (
            Box::new(modal),
            Self {
                modal: id,
                status: None,
                confirm: None,
                open: false,
                stale: false,
                message: String::new(),
                baseline: None,
                draft: None,
                resources: vec![],
                components: vec![],
                targets: vec![],
                clocks: vec![],
                controls: vec![],
                shell_template: None,
                form_template: None,
                dynamic_rows: None,
            },
        )
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn template_outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut outputs = Vec::new();
        if let Some(template) = self.shell_template.as_mut() {
            outputs.push(template.output_mut());
        }
        if let Some(template) = self.form_template.as_mut() {
            outputs.push(template.output_mut());
        }
        if let Some(rows) = self.dynamic_rows.as_mut() {
            outputs.extend(rows.outputs_mut());
        }
        outputs
    }
    /// Keep the existing authorized preview reader alive while this dialog owns its request.
    pub fn wants_preview_read(&self) -> bool {
        self.open && self.draft.as_ref().is_some_and(|d| d.definition.is_none()) && !self.stale
    }
    pub fn open(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut dyn EffectBindingHost,
    ) -> Result<(), String> {
        if self.open {
            return Err("已有未确认的绑定草稿，请先确认或取消".into());
        }
        let snapshot = controller
            .scene_snapshot()
            .ok_or("当前场景尚未加载")?
            .clone();
        let entity = controller
            .scene_selected_entity()
            .ok_or("请先选择一个场景实体；Prefab 内部组件请在定义中编辑")?;
        if !snapshot.scene.entities.contains_key(&entity) {
            return Err("请选择当前 Scene 自有实体".into());
        }
        let resources = controller.scene_effect_options()?;
        let (targets, clocks) = choices(&snapshot)?;
        let components = snapshot
            .scene
            .components
            .values()
            .filter_map(|c| {
                if c.entity != entity {
                    return None;
                }
                match &c.kind {
                    SceneComponentKind::Effect(fx) => Some((c.id, fx.clone())),
                    _ => None,
                }
            })
            .collect();
        let baseline = Baseline {
            target: SceneEditTarget {
                project: snapshot.project,
                scene: snapshot.scene_asset,
                expected_project_revision: snapshot.project_revision,
            },
            author_revision: snapshot.author_revision,
            entity,
            writable: controller.has_project_write_access(),
            snapshot: Arc::new(snapshot),
        };
        self.resources = resources;
        self.targets = targets;
        self.clocks = clocks;
        self.components = components;
        self.baseline = Some(baseline);
        self.open = true;
        self.stale = false;
        self.message = String::new();
        if let Err(error) = self.select_component(
            if self.components.is_empty() {
                None
            } else {
                Some(0)
            },
            controller,
        ) {
            self.open = false;
            self.baseline = None;
            self.draft = None;
            return Err(error);
        }
        self.rebuild(ui);
        self.show(ui, true);
        self.sync(ui, controller);
        Ok(())
    }
    pub fn sync(&mut self, ui: &mut DeclarativeUi, controller: &mut dyn EffectBindingHost) {
        if !self.open {
            return;
        }
        if let Err(error) = self.check_baseline(controller) {
            self.stale = true;
            self.message = error;
        }
        if !self.stale && self.draft.as_ref().is_some_and(|d| d.definition.is_none()) {
            let version = self.draft.as_ref().unwrap().version;
            if let Some(snapshot) = controller.effect_preview(version.asset) {
                let baseline = self.baseline.as_ref().unwrap();
                if snapshot.project != baseline.target.project
                    || snapshot.project_revision != baseline.target.expected_project_revision
                    || snapshot.root != version
                {
                    self.message = "特效读取版本与草稿基线不一致；请取消后重新打开".into();
                    self.stale = true;
                } else if let Some(definition) = snapshot.effects.get(&version) {
                    self.message.clear();
                    self.install_definition(definition.clone());
                    self.rebuild(ui);
                }
            } else if let Some(error) = controller.effect_preview_error(version.asset) {
                self.message = error.to_owned();
            }
        }
        self.refresh_status(ui, controller);
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut dyn EffectBindingHost,
        action: &UiAction,
    ) -> bool {
        if !self.open {
            return false;
        }
        if action.source == self.modal && action.kind == UiActionKind::Dismissed {
            self.close(ui);
            return true;
        }
        let Some(control) = self
            .controls
            .iter()
            .find(|(id, _)| *id == action.source)
            .map(|(_, c)| c.clone())
        else {
            return false;
        };
        if matches!(control, Control::Cancel) && action.kind == UiActionKind::Activated {
            self.close(ui);
            return true;
        }
        if matches!(control, Control::Confirm) && action.kind == UiActionKind::Activated {
            match self.confirm(controller) {
                Ok(()) => self.close(ui),
                Err(error) => {
                    self.message = error;
                    self.refresh_status(ui, controller);
                }
            }
            return true;
        }
        if self.stale
            || (self.draft.as_ref().is_some_and(|d| d.read_only.is_some())
                && !matches!(control, Control::Component))
        {
            return true;
        }
        if let Control::Number(field) = control {
            if action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Text(text) = &action.value
                && let Some(draft) = &mut self.draft
            {
                draft.numbers.insert(field, text.clone());
                self.message.clear();
            }
            return true;
        }
        if matches!(control, Control::Enabled) {
            if action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Bool(value) = action.value
                && let Some(draft) = &mut self.draft
            {
                draft.binding.enabled = value;
            }
            return true;
        }
        if action.kind != UiActionKind::SelectionChanged {
            return true;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return true;
        };
        let Ok(index) = key.parse::<usize>() else {
            return true;
        };
        self.message.clear();
        let clock_change = matches!(control, Control::Clock);
        let result = match control {
            Control::Component => self.select_component(index.checked_sub(1), controller),
            Control::Resource => self.select_resource(index, controller),
            Control::Clock => self.select_clock(index),
            Control::Anchor(anchor) => {
                if let (Some(choice), Some(draft)) = (self.targets.get(index), &mut self.draft)
                    && let Some(binding) = draft.binding.anchors.get_mut(&anchor)
                {
                    binding.target = choice.target.clone();
                }
                return true;
            }
            _ => return true,
        };
        if let Err(error) = result {
            self.message = error;
        }
        if clock_change {
            self.reconcile_dynamic(ui);
        } else {
            self.rebuild(ui);
        }
        self.refresh_status(ui, controller);
        true
    }
    fn check_baseline(&self, controller: &dyn EffectBindingHost) -> Result<(), String> {
        let baseline = self.baseline.as_ref().ok_or("没有特效编辑基线")?;
        let current = controller
            .scene_snapshot()
            .ok_or("场景已关闭；草稿仍保留，请取消后重新打开")?;
        if controller.current_project_id() != Some(baseline.target.project)
            || controller.active_scene_asset() != Some(baseline.target.scene)
            || controller.scene_selected_entity() != Some(baseline.entity)
            || current.project != baseline.target.project
            || current.scene_asset != baseline.target.scene
            || current.project_revision != baseline.target.expected_project_revision
            || current.author_revision != baseline.author_revision
            || controller.has_project_write_access() != baseline.writable
        {
            return Err("项目、场景、选择、版本或权限已改变。草稿未提交；请取消后重新打开，不能覆盖新版本。".into());
        }
        Ok(())
    }
    fn select_component(
        &mut self,
        index: Option<usize>,
        controller: &mut dyn EffectBindingHost,
    ) -> Result<(), String> {
        let baseline = self.baseline.as_ref().ok_or("未打开场景")?;
        let existing = match index {
            Some(index) => Some(self.components.get(index).cloned().ok_or("无效特效组件")?),
            None => None,
        };
        let (component, binding, version) = if let Some((component, binding)) = existing {
            let version =
                resolve(&baseline.snapshot, binding.effect).ok_or("现有特效版本不在授权快照中")?;
            if !self.resources.iter().any(|(v, _)| *v == version) {
                self.resources
                    .push((version, "现有绑定 · 固定资源版本".into()));
            }
            (Some(component), binding, version)
        } else {
            let Some((version, _)) = self.resources.first().cloned() else {
                self.draft = None;
                self.message = "项目中还没有特效文件，请先导入 .celleffect 后重新打开".into();
                return Ok(());
            };
            (
                None,
                EffectComponent {
                    effect: AssetRef {
                        asset: version.asset,
                        revision: Some(version.revision),
                    },
                    enabled: true,
                    seed_override: None,
                    tint: [1.; 4],
                    intensity: 1.,
                    anchors: BTreeMap::new(),
                    clock: EffectClockBinding::Scene {
                        group: LocalId::new("scene").expect("built-in ID"),
                    },
                    clip_phase_maps: vec![],
                    phase_offset_ticks: 0,
                },
                version,
            )
        };
        let read_only = binding
            .targets()
            .any(|t| matches!(t, EffectTarget::PrefabLocal { .. }))
            .then(|| {
                "此绑定含 PrefabLocal 目标，本弹窗仅显示；请在 Prefab 定义中编辑。".to_owned()
            });
        let mut draft = Draft {
            component,
            binding,
            version,
            definition: None,
            numbers: BTreeMap::new(),
            read_only,
            rebind_anchors: component.is_none(),
        };
        fill_numbers(&mut draft);
        self.draft = Some(draft);
        self.load_definition(controller);
        Ok(())
    }
    fn select_resource(
        &mut self,
        index: usize,
        controller: &mut dyn EffectBindingHost,
    ) -> Result<(), String> {
        let version = self.resources.get(index).ok_or("无效特效资源")?.0;
        let draft = self.draft.as_mut().ok_or("请先选择特效组件")?;
        if version == draft.version {
            return Ok(());
        }
        draft.version = version;
        draft.binding.effect = AssetRef {
            asset: version.asset,
            revision: Some(version.revision),
        };
        draft.definition = None;
        draft.rebind_anchors = true;
        self.load_definition(controller);
        Ok(())
    }
    fn load_definition(&mut self, controller: &mut dyn EffectBindingHost) {
        let Some(draft) = &self.draft else {
            return;
        };
        let version = draft.version;
        if let Some(definition) = self
            .baseline
            .as_ref()
            .and_then(|b| b.snapshot.effects.get(&version))
            .cloned()
        {
            self.install_definition(definition);
        } else {
            controller.request_effect_preview(version.asset);
        }
    }
    fn install_definition(&mut self, definition: Arc<EffectAsset>) {
        let Some(baseline) = &self.baseline else {
            return;
        };
        let default_target = baseline
            .snapshot
            .effect_transform_target(ProjectedEntityId::Author(baseline.entity));
        let Some(draft) = &mut self.draft else {
            return;
        };
        if !draft.rebind_anchors {
            draft.definition = Some(definition);
            fill_numbers(draft);
            return;
        }
        match default_target {
            Ok(target) => {
                let old = std::mem::take(&mut draft.binding.anchors);
                for anchor in &definition.anchors {
                    let binding =
                        old.get(&anchor.id)
                            .cloned()
                            .unwrap_or_else(|| EffectAnchorBinding {
                                target: target.clone(),
                                offset: SceneTransform {
                                    translation: anchor.preview_transform.translation,
                                    rotation: anchor.preview_transform.rotation,
                                    scale: anchor.preview_transform.scale,
                                },
                            });
                    draft.binding.anchors.insert(anchor.id.clone(), binding);
                }
                draft.definition = Some(definition);
                draft.rebind_anchors = false;
                fill_numbers(draft);
            }
            Err(error) => self.message = error.to_string(),
        }
    }
    fn select_clock(&mut self, index: usize) -> Result<(), String> {
        let draft = self.draft.as_mut().ok_or("未读取特效")?;
        if index == 0 {
            if !matches!(draft.binding.clock, EffectClockBinding::Scene { .. }) {
                draft.binding.clock = EffectClockBinding::Scene {
                    group: LocalId::new("scene").expect("built-in ID"),
                };
                draft.binding.clip_phase_maps.clear();
            }
        } else {
            let choice = self.clocks.get(index - 1).ok_or("无效 Animator")?;
            if !matches!(&draft.binding.clock,EffectClockBinding::Animator{target} if target==&choice.target)
            {
                draft.binding.clock = EffectClockBinding::Animator {
                    target: choice.target.clone(),
                };
                draft.binding.clip_phase_maps.clear();
                draft
                    .numbers
                    .retain(|k, _| !matches!(k, NumberField::Start(_) | NumberField::End(_)));
            }
        }
        Ok(())
    }
    fn confirm(&mut self, controller: &mut dyn EffectBindingHost) -> Result<(), String> {
        self.check_baseline(controller)?;
        if self.stale {
            return Err("草稿基线已失效，请取消后重新打开".into());
        }
        if !controller.can_modify_project() {
            return Err("项目只读或命令正在执行，暂不能确认".into());
        }
        let baseline = self.baseline.as_ref().ok_or("未打开场景")?;
        let draft = self.draft.as_ref().ok_or("请先导入并选择特效文件")?;
        if let Some(reason) = &draft.read_only {
            return Err(reason.clone());
        }
        let definition = draft
            .definition
            .as_ref()
            .ok_or("特效定义正在读取，暂不能确认")?;
        let mut effect = draft.binding.clone();
        let value = |field: &NumberField| {
            draft
                .numbers
                .get(field)
                .map(String::as_str)
                .unwrap_or("")
                .trim()
        };
        effect.seed_override = if value(&NumberField::Seed).is_empty() {
            None
        } else {
            Some(
                value(&NumberField::Seed)
                    .parse::<u32>()
                    .map_err(|_| "种子必须是 u32 整数，留空表示使用文件种子")?,
            )
        };
        effect.phase_offset_ticks = value(&NumberField::Phase)
            .parse::<i64>()
            .map_err(|_| "相位偏移必须是整数 ticks")?;
        effect.intensity = number(value(&NumberField::Intensity), "强度")? as f32;
        for axis in 0..4 {
            effect.tint[axis] = number(value(&NumberField::Tint(axis)), "颜色 RGBA")? as f32;
        }
        for (id, binding) in &mut effect.anchors {
            for axis in 0..3 {
                binding.offset.translation[axis] =
                    number(value(&NumberField::Offset(id.clone(), axis)), "锚点位置")?;
            }
        }
        if let EffectClockBinding::Animator { target } = &effect.clock {
            let mut maps = Vec::new();
            for (clip, _) in clip_rows(draft, &self.clocks) {
                let start = value(&NumberField::Start(clip.asset));
                let end = value(&NumberField::End(clip.asset));
                if start.is_empty() && end.is_empty() {
                    continue;
                }
                let start = start
                    .parse::<u32>()
                    .map_err(|_| "Clip 起点必须是整数 ticks；留空一整行表示不映射")?;
                let end = end
                    .parse::<u32>()
                    .map_err(|_| "Clip 终点必须是整数 ticks")?;
                if start >= end || end > definition.duration_ticks {
                    return Err(format!(
                        "Clip 相位必须满足 0 ≤ 起点 < 终点 ≤ {}",
                        definition.duration_ticks
                    ));
                }
                maps.push(EffectClipPhaseMap {
                    clip,
                    target: target.clone(),
                    phase_start_tick: start,
                    phase_end_tick: end,
                });
            }
            effect.clip_phase_maps = maps;
        }
        effect
            .validate()
            .map_err(|e| format!("绑定参数无效：{e}"))?;
        if let Some(component) = draft.component {
            controller.set_effect_at_revision(
                baseline.target,
                baseline.author_revision,
                component,
                effect,
            )
        } else {
            controller.add_effect_at_revision(
                baseline.target,
                baseline.author_revision,
                baseline.entity,
                effect,
            )
        }
    }
    /// Confirmation already transfers a complete request to Project and closes
    /// this dialog. An open dialog owns only an unconfirmed local binding Draft.
    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) {
        if self.open {
            self.close(ui);
        }
    }
    fn close(&mut self, ui: &mut DeclarativeUi) {
        self.open = false;
        self.show(ui, false);
        self.draft = None;
        self.baseline = None;
        self.controls.clear();
    }
    fn show(&self, ui: &mut DeclarativeUi, visible: bool) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.modal, |w| {
                if let Some(modal) = w.as_any_mut().downcast_mut::<eui::Modal>() {
                    modal.set_visible(visible);
                }
            });
    }
    fn refresh_status(&mut self, ui: &mut DeclarativeUi, controller: &dyn EffectBindingHost) {
        let text = if !self.message.is_empty() {
            self.message.clone()
        } else if let Some(reason) = self.draft.as_ref().and_then(|d| d.read_only.clone()) {
            reason
        } else if !self.baseline.as_ref().is_some_and(|b| b.writable) {
            "只读项目：可查看绑定，不能确认修改".into()
        } else if self.draft.as_ref().is_some_and(|d| d.definition.is_none()) {
            "正在读取所选特效定义…".into()
        } else {
            "所有修改暂存于草稿。确认提交一次；取消不修改场景。".into()
        };
        if let Some(id) = self.status {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(label) = w.as_any_mut().downcast_mut::<eui::Label>() {
                        label.set_text(wrap(&text));
                    }
                });
        }
        let enabled = !self.stale
            && controller.can_modify_project()
            && self
                .draft
                .as_ref()
                .is_some_and(|d| d.definition.is_some() && d.read_only.is_none());
        if let Some(id) = self.confirm {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(button) = w.as_any_mut().downcast_mut::<eui::Button>() {
                        button.set_enabled(enabled);
                    }
                });
        }
    }
    fn rebuild(&mut self, ui: &mut DeclarativeUi) {
        let mut controls = Vec::new();
        self.dynamic_rows = None;
        let component_options = std::iter::once(("0".to_owned(), "新增特效组件".to_owned()))
            .chain(self.components.iter().enumerate().map(|(i, (_, binding))| {
                let name = self
                    .resources
                    .iter()
                    .find(|(v, _)| v.asset == binding.effect.asset)
                    .map(|(_, label)| label.split(" · ").next().unwrap_or(label))
                    .unwrap_or("特效");
                ((i + 1).to_string(), format!("{name} · 绑定 {}", i + 1))
            }))
            .collect();
        let component_index = self
            .draft
            .as_ref()
            .and_then(|d| d.component)
            .and_then(|id| self.components.iter().position(|(c, _)| *c == id))
            .map_or(0, |i| i + 1);
        let resource_index = self
            .draft
            .as_ref()
            .and_then(|d| self.resources.iter().position(|(v, _)| *v == d.version));
        let name = self
            .baseline
            .as_ref()
            .and_then(|b| b.snapshot.scene.entities.get(&b.entity))
            .map(|e| e.name.as_str())
            .unwrap_or("")
            .to_owned();
        let shell = EffectBindingShell::build(&ui.theme())
            .expect("validated Scene effect binding template");
        let form = EffectBindingForm::build(&ui.theme(), self.draft.is_some())
            .expect("validated Scene effect binding form template");
        self.status = Some(shell.status);
        self.confirm = Some(shell.confirm);
        controls.push((form.component, Control::Component));
        controls.push((form.resource, Control::Resource));
        controls.push((shell.confirm, Control::Confirm));
        controls.push((shell.cancel, Control::Cancel));
        self.shell_template = Some(shell.template);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.modal, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .expect("effect binding modal")
                    .set_content(shell.root);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(shell.fields, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::VBox>()
                    .expect("effect binding form slot")
                    .add_child(form.root);
            });
        configure_select(ui, form.component, component_options, Some(component_index));
        configure_select(
            ui,
            form.resource,
            self.resources
                .iter()
                .enumerate()
                .map(|(i, (_, name))| (i.to_string(), name.clone()))
                .collect(),
            resource_index,
        );
        if let Some(draft) = &self.draft {
            let enabled = form.enabled.expect("edit form has enabled checkbox");
            let numbers = form.numbers.expect("edit form has numeric fields");
            let dynamic = form.dynamic.expect("edit form has dynamic mount");
            controls.push((enabled, Control::Enabled));
            let fields = [
                NumberField::Seed,
                NumberField::Phase,
                NumberField::Intensity,
                NumberField::Tint(0),
                NumberField::Tint(1),
                NumberField::Tint(2),
                NumberField::Tint(3),
            ];
            for (id, field) in numbers.into_iter().zip(fields) {
                controls.push((id, Control::Number(field.clone())));
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::TextInput>()
                        .expect("declared effect number field");
                    input.set_text(draft.numbers.get(&field).cloned().unwrap_or_default());
                    input.style_mut().min_size = Vec2::new(210., 28.);
                });
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(enabled, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Checkbox>()
                        .expect("declared effect enabled field")
                        .set_checked(draft.binding.enabled);
                });
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(dynamic, |widget| {
                    let mut body = eui::VBox::new();
                    body.set_spacing(8.);
                    body.set_padding(Vec2::ZERO);
                    let body_id = body.id();
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::VBox>()
                        .expect("effect binding dynamic field slot")
                        .push(body);
                    self.dynamic_rows = Some(KeyedFieldRows::new(body_id));
                });
        }
        self.form_template = Some(form.template);
        self.controls = controls;
        self.reconcile_dynamic(ui);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(shell.title, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .expect("effect binding title")
                    .set_text(format!("特效绑定 · {name}"));
            });
    }

    fn dynamic_spec(&self) -> Vec<DynamicRow> {
        let (Some(baseline), Some(draft)) = (&self.baseline, &self.draft) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        let key = |field: String, variant: &str| {
            FieldRowKey::new(
                self.modal,
                [DynamicTarget::Entity(baseline.entity)],
                field,
                variant,
            )
        };
        if let Some(definition) = &draft.definition {
            push_dynamic_text(
                &mut rows,
                key("definition".into(), "text"),
                format!(
                    "{} · {} ticks · 锚点 {}",
                    definition.name,
                    definition.duration_ticks,
                    definition.anchors.len()
                ),
            );
        }
        push_dynamic_text(
            &mut rows,
            key("anchor-help".into(), "text"),
            "锚点：偏移相对目标局部坐标，单位米；原有旋转和缩放保持。".into(),
        );
        for (anchor, binding) in &draft.binding.anchors {
            let mut options: Vec<_> = self
                .targets
                .iter()
                .enumerate()
                .map(|(i, c)| (i.to_string(), c.label.clone()))
                .collect();
            let index = self
                .targets
                .iter()
                .position(|c| c.target == binding.target)
                .unwrap_or_else(|| {
                    let index = options.len();
                    options.push((index.to_string(), "当前绑定（保留原完整身份）".into()));
                    index
                });
            rows.push(DynamicRow {
                key: key(format!("anchor:{}", anchor.as_str()), "choice"),
                label: format!("锚点 {}", anchor.as_str()),
                kind: DynamicRowKind::Choice {
                    options,
                    index,
                    control: Control::Anchor(anchor.clone()),
                },
            });
            for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                let field = NumberField::Offset(anchor.clone(), axis);
                rows.push(DynamicRow {
                    key: key(format!("offset:{}:{axis}", anchor.as_str()), "number"),
                    label: format!("  偏移 {name}"),
                    kind: DynamicRowKind::Number {
                        value: draft.numbers.get(&field).cloned().unwrap_or_default(),
                        control: Control::Number(field),
                    },
                });
            }
        }
        let mut options: Vec<_> = std::iter::once(("0".to_owned(), "场景自由时间".to_owned()))
            .chain(
                self.clocks
                    .iter()
                    .enumerate()
                    .map(|(i, c)| ((i + 1).to_string(), c.label.clone())),
            )
            .collect();
        let clock_index = match &draft.binding.clock {
            EffectClockBinding::Scene { .. } => 0,
            EffectClockBinding::Animator { target } => self
                .clocks
                .iter()
                .position(|c| &c.target == target)
                .map(|i| i + 1)
                .unwrap_or_else(|| {
                    let index = options.len();
                    options.push((index.to_string(), "当前 Animator 绑定（保留）".into()));
                    index
                }),
        };
        rows.push(DynamicRow {
            key: key("clock".into(), "choice"),
            label: "时间源".into(),
            kind: DynamicRowKind::Choice {
                options,
                index: clock_index,
                control: Control::Clock,
            },
        });
        if let EffectClockBinding::Animator { target } = &draft.binding.clock {
            push_dynamic_text(
                &mut rows,
                key("clip-help-1".into(), "text"),
                "每个 Clip 手动填写效果相位区间；整行留空表示不映射。".into(),
            );
            push_dynamic_text(
                &mut rows,
                key("clip-help-2".into(), "text"),
                "不根据动画名称推断阶段。至少填写一个区间，终点 ≤ 特效时长。".into(),
            );
            for (clip, name) in clip_rows(draft, &self.clocks) {
                let clip_key = |field: &str, variant: &str| {
                    FieldRowKey::new(
                        self.modal,
                        [DynamicTarget::Clip {
                            owner: baseline.entity,
                            animator: target.clone(),
                            clip,
                        }],
                        field,
                        variant,
                    )
                };
                push_dynamic_text(&mut rows, clip_key("clip", "text"), name);
                for (field_key, label, field) in [
                    ("start", "  起点 ticks", NumberField::Start(clip.asset)),
                    ("end", "  终点 ticks", NumberField::End(clip.asset)),
                ] {
                    rows.push(DynamicRow {
                        key: clip_key(field_key, "number"),
                        label: label.into(),
                        kind: DynamicRowKind::Number {
                            value: draft.numbers.get(&field).cloned().unwrap_or_default(),
                            control: Control::Number(field),
                        },
                    });
                }
            }
        }
        rows
    }

    fn reconcile_dynamic(&mut self, ui: &mut DeclarativeUi) {
        let specs = self.dynamic_spec();
        let Some(rows) = self.dynamic_rows.as_mut() else {
            return;
        };
        let desired = specs.iter().map(|row| row.key.clone()).collect::<Vec<_>>();
        let theme = ui.theme();
        rows.reconcile(ui.runtime_mut().scene_mut(), &desired, |key| {
            let row = specs
                .iter()
                .find(|row| row.key == *key)
                .expect("desired row has spec");
            match &row.kind {
                DynamicRowKind::Text => effect_text_row(&theme, &row.label),
                DynamicRowKind::Choice { options, index, .. } => {
                    effect_choice_row(&theme, &row.label, options.clone(), Some(*index))
                }
                DynamicRowKind::Number { value, .. } => {
                    effect_number_row(&theme, &row.label, value)
                }
            }
        })
        .expect("validated Scene effect row set");
        self.controls
            .retain(|(_, control)| !is_dynamic_control(control));
        for row in &specs {
            let (id, control) = match &row.kind {
                DynamicRowKind::Text => continue,
                DynamicRowKind::Choice { control, .. } => ("effect-choice-select", control.clone()),
                DynamicRowKind::Number { control, .. } => ("effect-number-input", control.clone()),
            };
            let widget = rows
                .row(&row.key)
                .and_then(|template| template.id(id))
                .expect("mounted dynamic control");
            self.controls.push((widget, control));
        }
    }
}

fn push_dynamic_text(rows: &mut Vec<DynamicRow>, key: FieldRowKey<DynamicTarget>, label: String) {
    rows.push(DynamicRow {
        key,
        label,
        kind: DynamicRowKind::Text,
    });
}

fn is_dynamic_control(control: &Control) -> bool {
    matches!(
        control,
        Control::Anchor(_)
            | Control::Clock
            | Control::Number(
                NumberField::Offset(_, _) | NumberField::Start(_) | NumberField::End(_)
            )
    )
}
fn configure_select(
    ui: &mut DeclarativeUi,
    id: WidgetId,
    options: Vec<(String, String)>,
    index: Option<usize>,
) {
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        let select = widget
            .as_any_mut()
            .downcast_mut::<eui::Select>()
            .expect("declared effect choice field");
        select.set_option_items(
            options
                .into_iter()
                .map(|(key, text)| eui::SelectOption::new(key, text))
                .collect(),
        );
        select.set_value(index.map(|i| i.to_string()).as_deref());
        select.set_show_search(true);
        select.style_mut().size = Vec2::new(555., 30.);
        select.style_mut().popup_width = 570.;
    });
}
fn wrap(text: &str) -> String {
    let mut result = String::new();
    let mut column = 0;
    for c in text.chars().take(600) {
        if c == '\n' {
            column = 0;
        } else if column >= 42 {
            result.push('\n');
            column = 0;
        }
        result.push(c);
        column += 1;
    }
    result
}
fn fill_numbers(draft: &mut Draft) {
    let effect = &draft.binding;
    let fields = &mut draft.numbers;
    fields.entry(NumberField::Seed).or_insert_with(|| {
        effect
            .seed_override
            .map(|v| v.to_string())
            .unwrap_or_default()
    });
    fields
        .entry(NumberField::Phase)
        .or_insert_with(|| effect.phase_offset_ticks.to_string());
    fields
        .entry(NumberField::Intensity)
        .or_insert_with(|| effect.intensity.to_string());
    for axis in 0..4 {
        fields
            .entry(NumberField::Tint(axis))
            .or_insert_with(|| effect.tint[axis].to_string());
    }
    for (id, anchor) in &effect.anchors {
        for axis in 0..3 {
            fields
                .entry(NumberField::Offset(id.clone(), axis))
                .or_insert_with(|| anchor.offset.translation[axis].to_string());
        }
    }
    for map in &effect.clip_phase_maps {
        fields
            .entry(NumberField::Start(map.clip.asset))
            .or_insert_with(|| map.phase_start_tick.to_string());
        fields
            .entry(NumberField::End(map.clip.asset))
            .or_insert_with(|| map.phase_end_tick.to_string());
    }
}
fn number(text: &str, label: &str) -> Result<f64, String> {
    let value = text
        .parse::<f64>()
        .map_err(|_| format!("{label}需要有效数字"))?;
    if !value.is_finite() {
        return Err(format!("{label}必须是有限数字"));
    }
    Ok(value)
}
fn resolve(snapshot: &SceneResourceSnapshot, reference: AssetRef) -> Option<ResourceVersion> {
    Some(ResourceVersion {
        asset: reference.asset,
        revision: reference.revision.or_else(|| {
            snapshot
                .current_versions
                .get(&reference.asset)
                .map(|v| v.revision)
        })?,
    })
}
fn clip_rows(draft: &Draft, clocks: &[ClockChoice]) -> Vec<(AssetRef, String)> {
    let EffectClockBinding::Animator { target } = &draft.binding.clock else {
        return vec![];
    };
    let choice = clocks.iter().find(|c| &c.target == target);
    let mut rows: Vec<_> = draft
        .binding
        .clip_phase_maps
        .iter()
        .map(|map| {
            let name = choice
                .and_then(|c| {
                    c.clips
                        .iter()
                        .find(|(clip, _)| clip.asset == map.clip.asset)
                })
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("已绑定 Clip · {}", map.clip.asset));
            (map.clip, name)
        })
        .collect();
    if let Some(choice) = choice {
        for (clip, name) in &choice.clips {
            if !rows.iter().any(|(current, _)| current.asset == clip.asset) {
                rows.push((*clip, name.clone()));
            }
        }
    }
    rows
}
fn choices(
    snapshot: &SceneResourceSnapshot,
) -> Result<(Vec<TargetChoice>, Vec<ClockChoice>), String> {
    let mut targets = Vec::new();
    let mut clocks = Vec::new();
    let names: BTreeMap<_, _> = snapshot
        .projection
        .entities
        .iter()
        .map(|e| (e.id, projected_name(snapshot, e.id, &e.name)))
        .collect();
    for entity in &snapshot.projection.entities {
        if targets.len() >= 4096 {
            return Err("场景锚点候选超过 4096，请缩小场景后配置".into());
        }
        if let Ok(target) = snapshot.effect_transform_target(entity.id) {
            targets.push(TargetChoice {
                label: format!(
                    "{} · 实体 Transform",
                    names
                        .get(&entity.id)
                        .map(String::as_str)
                        .unwrap_or(&entity.name)
                ),
                target,
            });
        }
    }
    let mut renderers = BTreeSet::new();
    for draw in &snapshot.projection.draws {
        let Some(key) = draw.geometry.model() else {
            continue;
        };
        if !renderers.insert((draw.id.component, key.model)) {
            continue;
        }
        let Some(model) = snapshot.resources.models.get(&key.model.asset) else {
            continue;
        };
        for node in &model.document.nodes {
            if targets.len() >= 4096 {
                return Err("场景锚点候选超过 4096，请缩小场景后配置".into());
            }
            if let Ok(target) =
                snapshot.effect_target_for_component(draw.id.component, Some(node.id.clone()))
            {
                targets.push(TargetChoice {
                    label: format!(
                        "{} / {} · {}",
                        names
                            .get(&draw.entity)
                            .map(String::as_str)
                            .unwrap_or("模型"),
                        node.name,
                        node.id.as_str()
                    ),
                    target,
                });
            }
        }
    }
    for component in snapshot.scene.components.values() {
        add_clock(
            snapshot,
            ProjectedComponentId::Author(component.id),
            &component.kind,
            snapshot
                .scene
                .entities
                .get(&component.entity)
                .map(|e| e.name.as_str())
                .unwrap_or("实体"),
            &mut clocks,
        )?;
        if let SceneComponentKind::PrefabInstance {
            prefab, instance, ..
        } = component.kind
            && let Some(definition) = snapshot.resources.prefabs.get(&prefab)
        {
            for nested in definition.document.scene.components.values() {
                let name = definition
                    .document
                    .scene
                    .entities
                    .get(&nested.entity)
                    .map(|e| e.name.as_str())
                    .unwrap_or("Prefab");
                add_clock(
                    snapshot,
                    ProjectedComponentId::Prefab {
                        instance,
                        component: nested.id,
                    },
                    &nested.kind,
                    name,
                    &mut clocks,
                )?;
            }
        }
    }
    Ok((targets, clocks))
}
fn add_clock(
    snapshot: &SceneResourceSnapshot,
    id: ProjectedComponentId,
    kind: &SceneComponentKind,
    name: &str,
    choices: &mut Vec<ClockChoice>,
) -> Result<(), String> {
    let SceneComponentKind::Animator { clips, .. } = kind else {
        return Ok(());
    };
    if choices.len() >= 128 || clips.len() > 64 {
        return Err("Animator 或 Clip 数量超过绑定弹窗预算".into());
    }
    let target = snapshot
        .effect_target_for_component(id, None)
        .map_err(|e| e.to_string())?;
    let clips = clips
        .iter()
        .filter_map(|asset| {
            let version = snapshot.current_versions.get(asset)?;
            let animation = snapshot.animations.get(version)?;
            (animation.clip.duration > 0.).then(|| {
                (
                    AssetRef {
                        asset: *asset,
                        revision: Some(version.revision),
                    },
                    format!("{} · {:.3}s", animation.clip.name, animation.clip.duration),
                )
            })
        })
        .collect();
    choices.push(ClockChoice {
        label: format!(
            "{} · Animator {}",
            projected_name(
                snapshot,
                match id {
                    ProjectedComponentId::Author(_) => ProjectedEntityId::Author(target.entity()),
                    ProjectedComponentId::Prefab { instance, .. } => ProjectedEntityId::Prefab {
                        instance,
                        entity: target.entity()
                    },
                },
                name
            ),
            target.component()
        ),
        target,
        clips,
    });
    Ok(())
}

fn projected_name(
    snapshot: &SceneResourceSnapshot,
    entity: ProjectedEntityId,
    name: &str,
) -> String {
    let ProjectedEntityId::Prefab { instance, .. } = entity else {
        return name.to_owned();
    };
    let owner = snapshot
        .scene
        .components
        .values()
        .find_map(|component| match component.kind {
            SceneComponentKind::PrefabInstance {
                instance: candidate,
                ..
            } if candidate == instance => snapshot
                .scene
                .entities
                .get(&component.entity)
                .map(|entity| entity.name.as_str()),
            _ => None,
        })
        .unwrap_or("Prefab");
    format!("{owner} / {name} · {instance}")
}
