//! 有界临时特效表单；读取及已接受写入均由 Host 会话负责。
use eui::BoundedSemanticsWidget;
use cell_3d::{
    asset::{AssetData, AssetDocument},
    effects::{EffectAsset, ProceduralGasVolume},
};
use cell_project::{
    ProjectAuthorDocument, ProjectRevision, ProjectSessionErrorCode, ProjectSessionPortError,
};
use cell_semantics::{SemanticActionRequest, SemanticRequestId, SemanticValue};
use db::{AssetId, ProjectId};
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 特效表单所属控件与代际租约，用于拒绝旧视图动作。
pub struct EffectViewLease {
    pub owner: WidgetId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 特效作者来源的项目、资产、项目修订与作者修订身份。
pub struct EffectAuthorVersion {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
}
/// Host 提供的授权特效正文、权限、租约及提交反馈，只供表单投影。
pub struct EffectAuthorFrame<'a> {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub lease: EffectViewLease,
    pub author: Option<&'a ProjectAuthorDocument>,
    pub writable: bool,
    pub pending: bool,
    pub unknown: bool,
    pub error: Option<&'a str>,
}
#[derive(Clone, Debug)]
/// 冻结原作者版本、视图租约、正文 hash 和完整特效定义的一次确认。
pub struct EffectApplyRequest {
    pub version: EffectAuthorVersion,
    pub lease: EffectViewLease,
    pub original_hash: db::BlobId,
    pub definition: EffectAsset,
}
impl EffectApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        self.definition.validate_committed().map_err(failure)?;
        let bytes = AssetDocument::new(AssetData::Effect(self.definition.clone()))
            .encode()
            .map_err(failure)?;
        Ok(SemanticActionRequest {
            request_id,
            target: scene_editor::effect_root_ref(self.version.asset),
            operation: "effect.replace_document"
                .parse()
                .expect("registered Effect operation"),
            arguments: BTreeMap::from([(
                "effect.document".parse().unwrap(),
                SemanticValue::Text(String::from_utf8(bytes).map_err(failure)?),
            )]),
            expected_revision: Some(self.version.author_revision),
            dry_run: false,
        })
    }
}
pub enum EffectSubmissionResult {
    Applied,
    NoChange,
    Rejected(String),
    Unknown(String),
}
pub enum EffectAuthorDecision {
    Updated,
    Retry,
    Verify,
    Apply(Box<EffectApplyRequest>),
}
fn failure(error: impl std::fmt::Display) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "Effect author",
        error.to_string(),
    )
}
#[derive(Clone, Copy)]
enum Field {
    Extinction,
    Density,
    NoiseScale,
    FlowFrequency,
    Red,
    Green,
    Blue,
    Seed,
    SmokeDensity,
    Soot,
    Billow,
    AdvectionX,
    AdvectionY,
    AdvectionZ,
    Rotation,
    Distortion,
    Flow0Density,
    Flow0Speed,
    Flow1Density,
    Flow1Speed,
    WarmRed,
    WarmGreen,
    WarmBlue,
    HotRed,
    HotGreen,
    HotBlue,
}
const FIELDS: [(Field, &str, f64, Option<f64>, f64); 26] = [
    (Field::Extinction, "消光系数", 0., Some(10000.), 1.),
    (Field::Density, "体积密度", 0., Some(100.), 0.05),
    (Field::NoiseScale, "噪声尺度", 0.001, Some(100000.), 1.),
    (Field::FlowFrequency, "流动频率", 0., Some(10000.), 0.1),
    (Field::Red, "气体颜色 · R", 0., Some(16.), 0.01),
    (Field::Green, "气体颜色 · G", 0., Some(16.), 0.01),
    (Field::Blue, "气体颜色 · B", 0., Some(16.), 0.01),
    (Field::Seed, "随机种子", 0., Some(u32::MAX as f64), 1.),
    (Field::SmokeDensity, "烟气密度", 0., Some(100.), 0.05),
    (Field::Soot, "烟灰浓度", 0., Some(100.), 0.05),
    (Field::Billow, "翻卷强度", 0., Some(100.), 0.01),
    (
        Field::AdvectionX,
        "平流速度 · X",
        -10000.,
        Some(10000.),
        0.01,
    ),
    (
        Field::AdvectionY,
        "平流速度 · Y",
        -10000.,
        Some(10000.),
        0.01,
    ),
    (
        Field::AdvectionZ,
        "平流速度 · Z",
        -10000.,
        Some(10000.),
        0.01,
    ),
    (Field::Rotation, "噪声旋转速度", -10000., Some(10000.), 0.1),
    (Field::Distortion, "噪声扭曲强度", 0., Some(100.), 0.01),
    (Field::Flow0Density, "管道 1 · 密度", 0., Some(100.), 0.05),
    (
        Field::Flow0Speed,
        "管道 1 · 基础流速",
        0.,
        Some(10000.),
        0.01,
    ),
    (Field::Flow1Density, "管道 2 · 密度", 0., Some(100.), 0.05),
    (
        Field::Flow1Speed,
        "管道 2 · 基础流速",
        0.,
        Some(10000.),
        0.01,
    ),
    (Field::WarmRed, "温热颜色 · R", 0., Some(16.), 0.01),
    (Field::WarmGreen, "温热颜色 · G", 0., Some(16.), 0.01),
    (Field::WarmBlue, "温热颜色 · B", 0., Some(16.), 0.01),
    (Field::HotRed, "高温颜色 · R", 0., Some(16.), 0.01),
    (Field::HotGreen, "高温颜色 · G", 0., Some(16.), 0.01),
    (Field::HotBlue, "高温颜色 · B", 0., Some(16.), 0.01),
];
const FIRE_FIELDS: [(&str, f64, f64, f64); 2] =
    [("浮力", 0., 20., 0.05), ("火焰亮度", 0., 20., 0.05)];
/// 特效草稿开始时冻结的作者版本、租约、hash 与完整定义。
struct Baseline {
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    hash: db::BlobId,
    definition: EffectAsset,
}
/// 特效参数表单，管理本地 Draft 和一次 Apply，作者写入与回执由 Host 负责。
pub struct EffectAuthorInspector {
    status: WidgetId,
    fire_section: WidgetId,
    volume_section: WidgetId,
    fire_numbers: [WidgetId; 2],
    layer: WidgetId,
    phase: WidgetId,
    quality: WidgetId,
    numbers: [WidgetId; 26],
    apply: WidgetId,
    cancel: WidgetId,
    retry: WidgetId,
    verify: WidgetId,
    baseline: Option<Baseline>,
    draft: Option<EffectAsset>,
    layer_index: usize,
    color_index: usize,
    writable: bool,
    pending: bool,
    submitted: bool,
    unknown: bool,
    dirty: bool,
    message: Option<String>,
    source_error: Option<String>,
    preview_generation: u64,
    preview_authorized: bool,
    editing: Option<(WidgetId, EffectAuthorVersion, EffectViewLease)>,
    option_generation: u64,
}
impl EffectAuthorInspector {
    pub fn new() -> (WidgetRef, Self) {
        let mut root = eui::VBox::new();
        root.set_padding(math::Vec2::splat(12.));
        root.set_spacing(7.);
        let status = root.push(eui::Label::new("正在读取作者状态…"));
        let mut fire = eui::VBox::new();
        fire.set_spacing(7.);
        fire.push(eui::Label::new("实时烟火参数"));
        let fire_numbers = FIRE_FIELDS.map(|(label, min, max, step)| {
            let mut label = eui::Label::new(label);
            let mut input = eui::InputNumber::new();
            input.set_bounds(Some(min), Some(max));
            input.set_step(step);
            input.set_format("#.##");
            input.set_drag_to_adjust(true);
            input.set_field_label(label.field_label());
            let id = input.id();
            let mut row = eui::HBox::new();
            row.set_spacing(8.);
            let mut caption = eui::SizeBox::new();
            caption.set_width(Some(94.));
            caption.set_child(Box::new(label));
            row.push(caption);
            row.push(input);
            fire.push(row);
            id
        });
        stretch_rows(&mut fire);
        let mut fire_section = eui::Visibility::new(eui::WidgetVisibility::Collapsed);
        fire_section.set_child(Box::new(fire));
        let fire_section = root.push(fire_section);
        let mut fields = eui::VBox::new();
        fields.set_spacing(7.);
        fields.push(eui::Label::new("体积 Effect 参数"));
        fields.push(eui::Label::new("体积层"));
        let layer = fields.push(eui::Select::new(vec![]));
        fields.push(eui::Label::new("采样质量"));
        let quality = fields.push(eui::Select::from_options(
            [32, 48, 72, 96, 128]
                .map(|v| eui::SelectOption::new(v.to_string(), format!("{v} 步")))
                .to_vec(),
        ));
        fields.push(eui::Label::new("气体颜色关键帧（周期位置）"));
        let phase = fields.push(eui::Select::new(vec![]));
        let mut advanced = eui::VBox::new();
        advanced.set_spacing(6.);
        let mut numbers = Vec::new();
        for (index, (_, label, min, max, step)) in FIELDS.iter().enumerate() {
            let parent = if index < 7 {
                &mut fields
            } else {
                &mut advanced
            };
            parent.push(eui::Label::new(*label));
            let mut number = eui::InputNumber::new();
            number.set_bounds(Some(*min), *max);
            number.set_step(*step);
            number.set_format(if index == 7 { "#" } else { "#.###" });
            numbers.push(parent.push(number));
        }
        stretch_rows(&mut advanced);
        let mut collapse = eui::Collapse::new();
        collapse.set_bordered(false);
        collapse
            .add_item(eui::CollapseItem::new("advanced", "高级参数", advanced))
            .expect("unique section");
        fields.push(collapse);
        fields.push(eui::Label::new("调整为草稿，应用后保存项目。"));
        let apply = fields.push(eui::Button::new("应用参数"));
        let cancel = fields.push(eui::Button::new("取消草稿"));
        stretch_rows(&mut fields);
        let mut volume_section = eui::Visibility::new(eui::WidgetVisibility::Visible);
        volume_section.set_child(Box::new(fields));
        let volume_section = root.push(volume_section);
        let retry = root.push(eui::Button::new("重读作者参数"));
        let verify = root.push(eui::Button::new("核实写入结果"));
        stretch_rows(&mut root);
        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(root));
        scroll.set_allow_horizontal_scroll(false);
        (
            Box::new(scroll),
            Self {
                status,
                fire_section,
                volume_section,
                fire_numbers,
                layer,
                phase,
                quality,
                numbers: numbers.try_into().unwrap(),
                apply,
                cancel,
                retry,
                verify,
                baseline: None,
                draft: None,
                layer_index: 0,
                color_index: 0,
                writable: false,
                pending: false,
                submitted: false,
                unknown: false,
                dirty: false,
                message: None,
                source_error: None,
                preview_generation: 0,
                preview_authorized: false,
                editing: None,
                option_generation: 0,
            },
        )
    }
    pub fn retire(&mut self, ui: &mut DeclarativeUi) {
        self.preview_authorized = false;
        self.baseline = None;
        self.draft = None;
        self.dirty = false;
        self.submitted = false;
        self.writable = false;
        self.message = None;
        self.retire_inputs(ui);
        self.refresh(ui);
    }
    pub fn report_error(&mut self, ui: &mut DeclarativeUi, message: String) {
        self.message = Some(message);
        self.refresh(ui);
    }
    /// 仅退役未提交表单；Unknown 或已接受写入保留其原来源、
    /// 候选值及最终完成结果的所有权。
    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted || self.pending || self.unknown || !self.has_unconfirmed_draft() {
            return false;
        }
        self.cancel_draft(ui);
        self.refresh(ui);
        true
    }
    fn cancel_draft(&mut self, ui: &mut DeclarativeUi) {
        self.retire_inputs(ui);
        self.draft = self.baseline.as_ref().map(|b| b.definition.clone());
        self.dirty = false;
        self.message = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }
    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        self.editing = None;
        for id in self.numbers.into_iter().chain(self.fire_numbers) {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit()
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
    }
    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: Option<EffectAuthorFrame<'_>>) {
        let Some(frame) = frame else {
            self.preview_authorized = false;
            self.writable = false;
            self.refresh(ui);
            return;
        };
        if !frame.writable && !frame.pending && !frame.unknown && self.dirty {
            self.cancel_draft(ui);
        }
        self.unknown = frame.unknown;
        self.writable = frame.writable;
        self.pending = frame.pending;
        self.source_error = frame.error.map(str::to_owned);
        self.preview_authorized = frame.author.is_some() && frame.error.is_none();
        if let Some(author) = frame.author {
            let version = EffectAuthorVersion {
                project: frame.project,
                asset: frame.asset,
                project_revision: frame.project_revision,
                author_revision: author.document.revision,
            };
            if self
                .baseline
                .as_ref()
                .is_none_or(|b| b.version != version || b.lease != frame.lease)
            {
                self.retire_inputs(ui);
                match AssetDocument::decode(&author.document.bytes).map(|d| d.data) {
                    Ok(AssetData::Effect(definition)) => {
                        self.draft = Some(definition.clone());
                        self.baseline = Some(Baseline {
                            version,
                            lease: frame.lease,
                            hash: db::BlobId::for_bytes(&author.document.bytes),
                            definition,
                        });
                        self.preview_generation = self.preview_generation.wrapping_add(1);
                        self.option_generation = self.option_generation.wrapping_add(1);
                        self.layer_index = 0;
                        self.color_index = 0;
                        self.dirty = false;
                        self.submitted = false;
                        self.unknown = frame.unknown;
                        self.message = None;
                    }
                    Ok(_) => {
                        self.baseline = None;
                        self.draft = None;
                        self.source_error = Some("当前作者资源不是 Effect".into());
                    }
                    Err(error) => {
                        self.baseline = None;
                        self.draft = None;
                        self.source_error = Some(error.to_string());
                    }
                }
            }
        } else {
            self.writable = false;
        }
        self.refresh(ui);
    }
    pub fn complete(
        &mut self,
        ui: &mut DeclarativeUi,
        version: EffectAuthorVersion,
        lease: EffectViewLease,
        result: EffectSubmissionResult,
    ) {
        if self
            .baseline
            .as_ref()
            .is_none_or(|b| b.version != version || b.lease != lease)
        {
            return;
        }
        match result {
            EffectSubmissionResult::Applied => {
                self.submitted = true;
                self.message = Some("已确认；等待新作者状态，保存将发布项目".into());
            }
            EffectSubmissionResult::NoChange => {
                self.submitted = false;
                self.dirty = false;
                self.message = Some("参数没有变化".into());
            }
            EffectSubmissionResult::Rejected(error) => {
                self.submitted = false;
                if self.draft.as_ref().is_some_and(|draft| draft.has_fire()) {
                    self.cancel_draft(ui);
                }
                self.message = Some(error);
            }
            EffectSubmissionResult::Unknown(error) => {
                self.submitted = true;
                self.unknown = true;
                self.message = Some(format!("结果尚未确定，保留原命令，未重试：{error}"));
            }
        }
        self.refresh(ui);
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<EffectAuthorDecision> {
        let fire_field = self.fire_numbers.iter().position(|id| *id == action.source);
        if fire_field.is_none()
            && !self.numbers.contains(&action.source)
            && ![
                self.layer,
                self.phase,
                self.quality,
                self.apply,
                self.cancel,
                self.retry,
                self.verify,
            ]
            .contains(&action.source)
        {
            return None;
        }
        if action.kind == UiActionKind::Activated && !self.pending {
            if action.source == self.retry && !self.unknown {
                return Some(EffectAuthorDecision::Retry);
            }
            if action.source == self.verify && self.unknown {
                return Some(EffectAuthorDecision::Verify);
            }
        }
        if action.kind == UiActionKind::EditCancelled && !self.submitted {
            self.cancel_draft(ui);
            self.refresh(ui);
            return Some(EffectAuthorDecision::Updated);
        }
        if !self.writable || self.pending || self.submitted || self.unknown {
            return Some(EffectAuthorDecision::Updated);
        }
        if let Some(index) = fire_field {
            return self.fire_action(ui, action, index);
        }
        if self.numbers.contains(&action.source) && action.kind == UiActionKind::EditStarted {
            let baseline = self.baseline.as_ref()?;
            self.editing = Some((action.source, baseline.version, baseline.lease));
            return Some(EffectAuthorDecision::Updated);
        }
        if action.kind == UiActionKind::Activated && action.source == self.cancel {
            self.retire_inputs(ui);
            self.draft = self.baseline.as_ref().map(|b| b.definition.clone());
            self.dirty = false;
            self.message = None;
            self.preview_generation = self.preview_generation.wrapping_add(1);
        } else if action.kind == UiActionKind::Activated && action.source == self.apply {
            if self.editing.is_some()
                || self.numbers.iter().any(|id| {
                    ui.runtime()
                        .scene()
                        .with_widget(*id, |w| {
                            w.as_any()
                                .downcast_ref::<eui::InputNumber>()
                                .unwrap()
                                .error()
                                .is_some()
                        })
                        .unwrap_or(true)
                })
            {
                self.message = Some("请先确认或修正当前数值输入".into());
                self.refresh(ui);
                return Some(EffectAuthorDecision::Updated);
            }
            let definition = self.draft.as_ref()?;
            match definition.validate_committed() {
                Err(error) => self.message = Some(error.to_string()),
                Ok(()) => {
                    let baseline = self.baseline.as_ref()?;
                    if definition == &baseline.definition {
                        self.dirty = false;
                        self.message = Some("参数没有变化".into());
                    } else {
                        let request = EffectApplyRequest {
                            version: baseline.version,
                            lease: baseline.lease,
                            original_hash: baseline.hash,
                            definition: definition.clone(),
                        };
                        self.submitted = true;
                        self.message = Some("正在确认 Effect 参数…".into());
                        self.refresh(ui);
                        return Some(EffectAuthorDecision::Apply(Box::new(request)));
                    }
                }
            }
        } else if action.kind == UiActionKind::SelectionChanged {
            if let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            {
                let Some((generation, value)) = key.split_once(':') else {
                    return Some(EffectAuthorDecision::Updated);
                };
                if generation.parse::<u64>().ok() != Some(self.option_generation) {
                    return Some(EffectAuthorDecision::Updated);
                }
                if let Ok(index) = value.parse::<usize>() {
                    if action.source == self.layer
                        && self.draft.as_ref().is_some_and(|d| index < d.volumes.len())
                    {
                        self.layer_index = index;
                        self.color_index = 0;
                        self.retire_inputs(ui);
                    } else if action.source == self.phase
                        && self
                            .volume()
                            .is_some_and(|v| index < v.color_over_phase.len())
                    {
                        self.color_index = index;
                        self.retire_inputs(ui);
                    } else if action.source == self.quality
                        && [32, 48, 72, 96, 128].contains(&index)
                        && let Some(volume) = self
                            .draft
                            .as_mut()
                            .and_then(|d| d.volumes.get_mut(self.layer_index))
                    {
                        volume.ray_steps = index as u32;
                        self.dirty = true;
                        self.preview_generation = self.preview_generation.wrapping_add(1);
                    }
                }
            }
        } else if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) && let UiActionValue::Number(value) = action.value
            && let Some(index) = self.numbers.iter().position(|id| *id == action.source)
        {
            let baseline = self.baseline.as_ref()?;
            if self.editing != Some((action.source, baseline.version, baseline.lease)) {
                return Some(EffectAuthorDecision::Updated);
            }
            if action.kind == UiActionKind::EditConfirmed {
                self.editing = None;
            }
            let (field, _, min, max, _) = FIELDS[index];
            if !value.is_finite()
                || value < min
                || max.is_some_and(|max| value > max)
                || (matches!(field, Field::Seed) && value.fract() != 0.)
            {
                self.message = Some("请输入范围内的有限数值；种子必须为整数".into());
            } else if let Some(draft) = &mut self.draft
                && write_field(draft, self.layer_index, self.color_index, field, value)
            {
                self.dirty = true;
                self.message = None;
                self.preview_generation = self.preview_generation.wrapping_add(1);
            }
        }
        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }

    fn fire_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
        index: usize,
    ) -> Option<EffectAuthorDecision> {
        let baseline = self.baseline.as_ref()?;
        let key = (action.source, baseline.version, baseline.lease);
        if action.kind == UiActionKind::EditStarted {
            self.editing = Some(key);
        } else if self.editing == Some(key)
            && matches!(
                action.kind,
                UiActionKind::ValueChanged
                    | UiActionKind::Incremented
                    | UiActionKind::Decremented
                    | UiActionKind::EditConfirmed
            )
            && let UiActionValue::Number(value) = action.value
        {
            let (_, min, max, _) = FIRE_FIELDS[index];
            if !(min..=max).contains(&value) {
                return Some(EffectAuthorDecision::Updated);
            }
            let definition = self.draft.as_mut()?;
            let fire = definition.systems.iter_mut().find_map(|s| s.fire_mut())?;
            let field = if index == 0 {
                &mut fire.motion.buoyancy
            } else {
                &mut fire.flame.brightness
            };
            let value = value as f32;
            if *field != value {
                *field = value;
                self.dirty = definition != &baseline.definition;
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.message = None;
            }
            if action.kind == UiActionKind::EditConfirmed {
                self.editing = None;
                if self.dirty {
                    // 松手冻结原租约和最终草稿，只有这一条命令进入项目历史。
                    let request = EffectApplyRequest {
                        version: baseline.version,
                        lease: baseline.lease,
                        original_hash: baseline.hash,
                        definition: definition.clone(),
                    };
                    self.submitted = true;
                    self.message = Some("正在确认烟火参数…".into());
                    self.refresh(ui);
                    return Some(EffectAuthorDecision::Apply(Box::new(request)));
                }
            }
        }
        self.refresh(ui);
        Some(EffectAuthorDecision::Updated)
    }
    /// 临时表单在 Apply/Cancel/退休前持有冻结作者基线。
    /// 发布调度可以观察此提示，但它不成为作者状态。
    pub fn has_unconfirmed_draft(&self) -> bool {
        !self.submitted && (self.dirty || self.editing.is_some())
    }
    /// 已取得资格的临时候选，不能冒充已保存资源快照。
    pub fn preview_candidate(&self) -> Option<(EffectAuthorVersion, u64, &EffectAsset)> {
        if !self.preview_authorized || self.unknown {
            return None;
        }
        Some((
            self.baseline.as_ref()?.version,
            self.preview_generation,
            self.draft.as_ref()?,
        ))
    }
    fn volume(&self) -> Option<&ProceduralGasVolume> {
        self.draft.as_ref()?.volumes.get(self.layer_index)
    }
    fn refresh(&self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let enabled = self.writable && !self.pending && !self.submitted && !self.unknown;
        let fire = self
            .draft
            .as_ref()
            .and_then(|d| d.systems.iter().find_map(|s| s.fire()));
        for (id, visible) in [
            (self.fire_section, fire.is_some()),
            (self.volume_section, fire.is_none()),
        ] {
            let visibility = if visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if scene.with_widget(id, |w| w.visibility()) != Some(visibility) {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(visibility);
                });
            }
        }
        if let Some(fire) = fire {
            for (id, value) in self.fire_numbers.into_iter().zip([
                f64::from(fire.motion.buoyancy),
                f64::from(fire.flame.brightness),
            ]) {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    if !input.has_unconfirmed_edit() {
                        input.set_value(value);
                    }
                    input.set_enabled(enabled);
                });
            }
        }
        let volume = self.volume();
        if fire.is_none() {
            self.refresh_volume_fields(scene, volume, enabled);
        }
        scene.with_widget_mut_preserving_structure(self.retry, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!self.pending && !self.unknown)
        });
        scene.with_widget_mut_preserving_structure(self.verify, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!self.pending && self.unknown)
        });
        let message = self
            .message
            .as_deref()
            .or(self.source_error.as_deref())
            .unwrap_or(if self.baseline.is_none() {
                "正在读取作者状态…"
            } else if self.dirty {
                "草稿尚未应用"
            } else if fire.is_some() {
                "横向拖动实时预览，松手确认"
            } else if volume.is_none() {
                "此 Effect 没有体积层；可编辑随机种子"
            } else {
                "当前作者参数；颜色为线性 RGB"
            });
        scene.with_widget_mut_preserving_structure(self.status, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(message)
        });
    }

    fn refresh_volume_fields(
        &self,
        scene: &mut eui::UiScene,
        volume: Option<&ProceduralGasVolume>,
        enabled: bool,
    ) {
        let layer_options = self
            .draft
            .as_ref()
            .map(|d| {
                d.volumes
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        eui::SelectOption::new(
                            format!("{}:{i}", self.option_generation),
                            v.id.as_str(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let phases = volume
            .map(|v| {
                v.color_over_phase
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        eui::SelectOption::new(
                            format!("{}:{i}", self.option_generation),
                            format!("{:.1}%", k.u * 100.),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (id, options, index) in [
            (self.layer, layer_options, self.layer_index),
            (self.phase, phases, self.color_index),
        ] {
            scene.with_widget_mut_preserving_structure(id, |w| {
                let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                if s.options() != options {
                    s.set_option_items(options);
                }
                s.set_value(Some(&format!("{}:{index}", self.option_generation)));
                s.set_enabled(enabled && volume.is_some());
            });
        }
        scene.with_widget_mut_preserving_structure(self.quality, |w| {
            let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            let options = [32, 48, 72, 96, 128]
                .map(|v| {
                    eui::SelectOption::new(
                        format!("{}:{v}", self.option_generation),
                        format!("{v} 步"),
                    )
                })
                .to_vec();
            if s.options() != options {
                s.set_option_items(options);
            }
            s.set_value(
                volume
                    .map(|v| format!("{}:{}", self.option_generation, v.ray_steps))
                    .as_deref(),
            );
            s.set_enabled(enabled && volume.is_some());
        });
        for (index, id) in self.numbers.iter().enumerate() {
            let value = self
                .draft
                .as_ref()
                .and_then(|d| read_field(d, self.layer_index, self.color_index, FIELDS[index].0));
            scene.with_widget_mut_preserving_structure(*id, |w| {
                let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                if !input.has_unconfirmed_edit() {
                    input.set_value(value.unwrap_or(0.));
                }
                input.set_enabled(enabled && value.is_some());
            });
        }
        scene.with_widget_mut_preserving_structure(self.apply, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(enabled && self.dirty)
        });
        scene.with_widget_mut_preserving_structure(self.cancel, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(enabled && self.dirty)
        });
    }
}
fn read_field(asset: &EffectAsset, index: usize, color: usize, field: Field) -> Option<f64> {
    if matches!(field, Field::Seed) {
        return Some(f64::from(asset.seed));
    }
    let v = asset.volumes.get(index)?;
    Some(match field {
        Field::Extinction => v.optics.extinction,
        Field::Density => v.optics.density,
        Field::NoiseScale => v.noise.scale,
        Field::FlowFrequency => v.noise.flow_frequency,
        Field::Red => v.color_over_phase.get(color)?.value[0],
        Field::Green => v.color_over_phase.get(color)?.value[1],
        Field::Blue => v.color_over_phase.get(color)?.value[2],
        Field::SmokeDensity => v.optics.smoke_density,
        Field::Soot => v.optics.soot,
        Field::Billow => v.optics.billow,
        Field::AdvectionX => v.noise.advection[0],
        Field::AdvectionY => v.noise.advection[1],
        Field::AdvectionZ => v.noise.advection[2],
        Field::Rotation => v.noise.rotation_speed,
        Field::Distortion => v.noise.distortion_strength,
        Field::Flow0Density => v.flows.first()?.density,
        Field::Flow0Speed => v.flows.first()?.base_speed,
        Field::Flow1Density => v.flows.get(1)?.density,
        Field::Flow1Speed => v.flows.get(1)?.base_speed,
        Field::WarmRed => v.ignition.as_ref()?.warm_color[0],
        Field::WarmGreen => v.ignition.as_ref()?.warm_color[1],
        Field::WarmBlue => v.ignition.as_ref()?.warm_color[2],
        Field::HotRed => v.ignition.as_ref()?.hot_color[0],
        Field::HotGreen => v.ignition.as_ref()?.hot_color[1],
        Field::HotBlue => v.ignition.as_ref()?.hot_color[2],
        Field::Seed => unreachable!(),
    })
}
fn write_field(
    asset: &mut EffectAsset,
    index: usize,
    color: usize,
    field: Field,
    value: f64,
) -> bool {
    if matches!(field, Field::Seed) {
        asset.seed = value as u32;
        return true;
    }
    let Some(v) = asset.volumes.get_mut(index) else {
        return false;
    };
    let target = match field {
        Field::Extinction => Some(&mut v.optics.extinction),
        Field::Density => Some(&mut v.optics.density),
        Field::NoiseScale => Some(&mut v.noise.scale),
        Field::FlowFrequency => Some(&mut v.noise.flow_frequency),
        Field::Red => v.color_over_phase.get_mut(color).map(|k| &mut k.value[0]),
        Field::Green => v.color_over_phase.get_mut(color).map(|k| &mut k.value[1]),
        Field::Blue => v.color_over_phase.get_mut(color).map(|k| &mut k.value[2]),
        Field::SmokeDensity => Some(&mut v.optics.smoke_density),
        Field::Soot => Some(&mut v.optics.soot),
        Field::Billow => Some(&mut v.optics.billow),
        Field::AdvectionX => Some(&mut v.noise.advection[0]),
        Field::AdvectionY => Some(&mut v.noise.advection[1]),
        Field::AdvectionZ => Some(&mut v.noise.advection[2]),
        Field::Rotation => Some(&mut v.noise.rotation_speed),
        Field::Distortion => Some(&mut v.noise.distortion_strength),
        Field::Flow0Density => v.flows.first_mut().map(|f| &mut f.density),
        Field::Flow0Speed => v.flows.first_mut().map(|f| &mut f.base_speed),
        Field::Flow1Density => v.flows.get_mut(1).map(|f| &mut f.density),
        Field::Flow1Speed => v.flows.get_mut(1).map(|f| &mut f.base_speed),
        Field::WarmRed => v.ignition.as_mut().map(|i| &mut i.warm_color[0]),
        Field::WarmGreen => v.ignition.as_mut().map(|i| &mut i.warm_color[1]),
        Field::WarmBlue => v.ignition.as_mut().map(|i| &mut i.warm_color[2]),
        Field::HotRed => v.ignition.as_mut().map(|i| &mut i.hot_color[0]),
        Field::HotGreen => v.ignition.as_mut().map(|i| &mut i.hot_color[1]),
        Field::HotBlue => v.ignition.as_mut().map(|i| &mut i.hot_color[2]),
        Field::Seed => unreachable!(),
    };
    if let Some(target) = target {
        *target = value;
        true
    } else {
        false
    }
}

fn stretch_rows(panel: &mut eui::VBox) {
    let ids: Vec<_> = panel.children().iter().map(|child| child.id()).collect();
    let children: Vec<_> = ids
        .into_iter()
        .map(|id| panel.remove_child(id).expect("existing form row"))
        .collect();
    for child in children {
        // Select 使用内在尺寸；外层行可填满表单，叶节点仍遵守 Auto 测量/排列合同。
        // 不能要求 LegacyIntrinsic 叶节点接受精确 Stretch 矩形。
        let row: WidgetRef = if child.layout_support() == eui::LayoutSupport::LegacyIntrinsic {
            let mut intrinsic_row = eui::VBox::new();
            intrinsic_row.set_padding(math::Vec2::ZERO);
            intrinsic_row.set_spacing(0.);
            intrinsic_row.add_child(child);
            Box::new(intrinsic_row)
        } else {
            child
        };
        panel
            .add_child_with_slot(
                row,
                eui::LinearSlot {
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("form row wrapper supports exact layout");
    }
}

#[cfg(test)]
#[path = "effect_author_inspector_tests.rs"]
mod tests;
