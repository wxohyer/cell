//! Disposable scalar Drafts for Material authoring. The Host owns the session,
//! authorized author snapshots, command tasks, receipts and all author history.
use std::collections::{BTreeMap, VecDeque};

use crate::material_overlay::{MaterialPreviewCandidate, MaterialPreviewSourceKind};
use cell_3d::asset::{AssetData, AssetDocument, MaterialModel, PbrBaseParameters};
use cell_project::{
    ProjectAuthorDocument, ProjectPreparedCommand, ProjectRevision, ProjectSessionPort,
    ProjectSessionPortError,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticRef, SemanticRequestId, SemanticValue,
};
use db::{AssetId, ProjectId};
use editor_ui_shared::{
    ParsedTemplate,
    field_rows::{FieldRowKey, KeyedFieldRows},
};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, WidgetId,
};
use scene_editor::ThreeDResourceAdapter;
#[path = "material_definition_inspector.rs"]
mod definition;
pub use definition::{
    DEFINITION_INSPECTOR_TEMPLATE, MaterialDefinitionApplyRequest, MaterialDefinitionBaseline,
    MaterialDefinitionInspector, MaterialDefinitionInspectorDecision,
    MaterialDefinitionInspectorFrame, MaterialTextureOption,
};

pub const INSPECTOR_TEMPLATE: &str = r#"<Tab key="material" title="材质属性"><ScrollView horizontal-scroll="false" padding="0"><VBox padding="12" spacing="8"><Label text="基础 PBR 参数"/><Label id="ma-author-status" class="ma-author-caption" text="正在读取作者状态…"/><VBox id="ma-author-rows" padding="0" spacing="0" slot-cross-align="stretch"/></VBox></ScrollView></Tab>"#;
pub const INSPECTOR_STYLES: &str = r#"
.ma-author-caption { font-size: 11; color: token(color.muted); }
.ma-author-field { font-size: 12; }
.ma-author-number { min-width: 0; height: 28; font-size: 12; spinner-width: 0; }
"#;
const FORM: &str = r##"<VBox padding="0" spacing="7">
<Label text="基础颜色" class="ma-author-field"/><HBox padding="0" spacing="4"><InputNumber id="ma-author-base-r" class="ma-author-number" format="#.###" prefix="R" value="1" min="0" max="1" step="0.01" slot-grow="1"/><InputNumber id="ma-author-base-g" class="ma-author-number" format="#.###" prefix="G" value="1" min="0" max="1" step="0.01" slot-grow="1"/><InputNumber id="ma-author-base-b" class="ma-author-number" format="#.###" prefix="B" value="1" min="0" max="1" step="0.01" slot-grow="1"/><InputNumber id="ma-author-base-a" class="ma-author-number" format="#.###" prefix="A" value="1" min="0" max="1" step="0.01" slot-grow="1"/></HBox>
<Label text="金属度" class="ma-author-field"/><InputNumber id="ma-author-metallic" class="ma-author-number" slot-cross-align="stretch" format="#.###" value="0" min="0" max="1" step="0.01"/>
<Label text="粗糙度" class="ma-author-field"/><InputNumber id="ma-author-roughness" class="ma-author-number" slot-cross-align="stretch" format="#.###" value="0.5" min="0" max="1" step="0.01"/>
<Label text="自发光" class="ma-author-field"/><HBox padding="0" spacing="4"><InputNumber id="ma-author-emissive-r" class="ma-author-number" format="#.###" prefix="R" value="0" min="0" step="0.1" slot-grow="1"/><InputNumber id="ma-author-emissive-g" class="ma-author-number" format="#.###" prefix="G" value="0" min="0" step="0.1" slot-grow="1"/><InputNumber id="ma-author-emissive-b" class="ma-author-number" format="#.###" prefix="B" value="0" min="0" step="0.1" slot-grow="1"/></HBox>
<Label text="法线强度" class="ma-author-field"/><InputNumber id="ma-author-normal-scale" class="ma-author-number" slot-cross-align="stretch" format="#.###" value="1" min="0" step="0.1"/>
<Label text="遮蔽强度" class="ma-author-field"/><InputNumber id="ma-author-occlusion" class="ma-author-number" slot-cross-align="stretch" format="#.###" value="1" min="0" max="1" step="0.01"/>
<Label text="颜色为线性数值，自发光可大于 1。" class="ma-author-caption"/><Label text="调整先保留为草稿，点击应用确认；保存写入项目。" class="ma-author-caption"/>
<HBox padding="0" spacing="6"><Button id="ma-author-apply" text="应用参数" on-click="material-apply" slot-grow="1"/><Button id="ma-author-cancel" text="取消草稿" on-click="material-cancel" slot-grow="1"/></HBox>
</VBox>"##;
thread_local! { static PARSED_FORM: ParsedTemplate = ParsedTemplate::parse("asset-preview", "material-author-form", 1, FORM, INSPECTOR_STYLES).expect("valid Material form"); }
const NUMBER_IDS: [&str; 11] = [
    "ma-author-base-r",
    "ma-author-base-g",
    "ma-author-base-b",
    "ma-author-base-a",
    "ma-author-metallic",
    "ma-author-roughness",
    "ma-author-emissive-r",
    "ma-author-emissive-g",
    "ma-author-emissive-b",
    "ma-author-normal-scale",
    "ma-author-occlusion",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaterialAuthorVersion {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
}
/// The Host supplies currently authorized author data, never preview-model data.
pub struct MaterialInspectorFrame<'a> {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author: Option<&'a ProjectAuthorDocument>,
    pub writable: bool,
    pub pending: bool,
    pub error: Option<&'a str>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialApplyRequest {
    pub version: MaterialAuthorVersion,
    pub target: SemanticRef,
    pub parameters: PbrBaseParameters,
}
impl MaterialApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        let PbrBaseParameters {
            base_color,
            metallic,
            roughness,
            emissive,
            normal_scale,
            occlusion_strength,
        } = &self.parameters;
        let fields = BTreeMap::from([
            (
                name("material.base_color"),
                SemanticValue::List(base_color.map(SemanticValue::Number).to_vec()),
            ),
            (name("material.metallic"), SemanticValue::Number(*metallic)),
            (
                name("material.roughness"),
                SemanticValue::Number(*roughness),
            ),
            (
                name("material.emissive"),
                SemanticValue::List(emissive.map(SemanticValue::Number).to_vec()),
            ),
            (
                name("material.normal_scale"),
                SemanticValue::Number(*normal_scale),
            ),
            (
                name("material.occlusion_strength"),
                SemanticValue::Number(*occlusion_strength),
            ),
        ]);
        Ok(SemanticActionRequest {
            request_id,
            target: self.target.clone(),
            operation: name("material.pbr_parameters_set"),
            arguments: BTreeMap::from([(
                name("material.parameters"),
                SemanticValue::Object(fields),
            )]),
            expected_revision: Some(self.version.author_revision),
            dry_run: false,
        })
    }
    /// No new session or Principal: preparation retains the original read baseline.
    pub async fn prepare(
        &self,
        port: &dyn ProjectSessionPort,
        request_id: SemanticRequestId,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        ThreeDResourceAdapter::prepare_material_action(
            port,
            self.version.project,
            self.version.asset,
            self.version.project_revision,
            self.semantic_request(request_id)?,
            label,
            context,
        )
        .await
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialInspectorDecision {
    Updated,
    Cancelled,
    Rejected,
    Apply(Box<MaterialApplyRequest>),
}
pub enum MaterialSubmissionResult {
    Applied,
    NoChange,
    Rejected(String),
    /// Host could not establish the outcome. Keep the exact submitted request
    /// locked until the original Session resolves it; never turn it into Draft.
    Unknown(String),
}

type RowKey = FieldRowKey<MaterialAuthorVersion>;
pub struct MaterialInspector {
    status: WidgetId,
    container: WidgetId,
    rows: KeyedFieldRows<MaterialAuthorVersion>,
    key: Option<RowKey>,
    ids: Option<([WidgetId; 11], WidgetId, WidgetId)>,
    retired_controls: VecDeque<WidgetId>,
    accepted: Option<(MaterialAuthorVersion, [f64; 11])>,
    saved_revision: Option<db::AssetRevisionId>,
    preview_generation: u64,
    awaiting_author: bool,
    source: Option<cell_project::WeakProjectDocumentBytes>,
    draft: Option<[f64; 11]>,
    segment: Option<(usize, f64)>,
    submitted: Option<MaterialApplyRequest>,
    submission_unknown: bool,
    feedback: Option<(MaterialAuthorVersion, String)>,
    writable: bool,
    blocked: bool,
    generation: u64,
    message: String,
}
impl MaterialInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let required = |id: &str| {
            output.id(id).ok_or_else(|| DeclarativeError::Build {
                tag: "MaterialInspector".into(),
                message: format!("missing {id}"),
            })
        };
        let container = required("ma-author-rows")?;
        Ok(Self {
            status: required("ma-author-status")?,
            container,
            rows: KeyedFieldRows::new_stretched(container),
            key: None,
            ids: None,
            retired_controls: VecDeque::new(),
            accepted: None,
            saved_revision: None,
            preview_generation: 0,
            awaiting_author: false,
            source: None,
            draft: None,
            segment: None,
            submitted: None,
            submission_unknown: false,
            feedback: None,
            writable: false,
            blocked: true,
            generation: 0,
            message: String::new(),
        })
    }
    pub fn status_text(&self) -> &str {
        &self.message
    }
    pub fn control_id(&self, id: &str) -> Option<WidgetId> {
        let (numbers, apply, cancel) = self.ids?;
        if id == "ma-author-apply" {
            Some(apply)
        } else if id == "ma-author-cancel" {
            Some(cancel)
        } else {
            NUMBER_IDS.iter().position(|v| *v == id).map(|i| numbers[i])
        }
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }
    /// Only legal scalar candidates; no author body, dependency reads or writes.
    pub fn preview_candidate(&self) -> Option<MaterialPreviewCandidate> {
        if self.awaiting_author {
            return None;
        }
        let (version, accepted) = self.accepted?;
        let (kind, parameters) = if let Some(submitted) = &self.submitted {
            (MaterialPreviewSourceKind::Submitted, submitted.parameters)
        } else if let Some(draft) = self.draft {
            (MaterialPreviewSourceKind::Draft, model(draft))
        } else {
            (MaterialPreviewSourceKind::Author, model(accepted))
        };
        Some(MaterialPreviewCandidate {
            version,
            saved_revision: self.saved_revision,
            kind,
            generation: self.preview_generation,
            parameters,
        })
    }
    /// Device-independent cancellation of only the unsubmitted form Draft.
    /// A previously emitted Apply remains owned and drained by the Host.
    pub fn cancel_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted.is_some() {
            return false;
        }
        let changed = self.draft.take().is_some() || self.segment.is_some();
        self.segment = None;
        if !changed {
            return false;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.feedback = None;
        if let Some((numbers, _, _)) = self.ids {
            for id in numbers {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::InputNumber>()
                            .unwrap()
                            .cancel_edit();
                    });
            }
        }
        self.message = "已取消参数草稿".into();
        self.sync_widgets(ui);
        true
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: Option<MaterialInspectorFrame<'_>>,
    ) -> Result<(), DeclarativeError> {
        let mut accepted = None;
        let mut saved_revision = None;
        let mut source = None;
        let mut message = "请选择材质资源".to_owned();
        let (mut writable, mut blocked) = (false, true);
        if let Some(frame) = frame {
            if let Some(error) = frame.error {
                message = format!("作者状态不可用：{error}");
            } else if let Some(author) = frame.author {
                let version = MaterialAuthorVersion {
                    project: frame.project,
                    asset: frame.asset,
                    project_revision: frame.project_revision,
                    author_revision: author.document.revision,
                };
                if author.project != frame.project
                    || author.asset != frame.asset
                    || author.project_revision != frame.project_revision
                    || author.document.domain != "cell.resource3d"
                {
                    message = "作者目标或版本已改变，请重新读取材质".into();
                } else {
                    let weak = author.document.bytes.downgrade();
                    let cached = self.accepted.filter(|(v, _)| *v == version).filter(|_| {
                        self.source
                            .as_ref()
                            .and_then(|old| old.upgrade())
                            .is_some_and(|old| old.ptr_eq(&author.document.bytes))
                    });
                    let parsed = cached.map(|(_, values)| Ok(values)).unwrap_or_else(|| {
                        let document = AssetDocument::decode(&author.document.bytes)
                            .map_err(|e| e.to_string())?;
                        let AssetData::Material(material) = document.data else {
                            return Err("此资源不是材质".into());
                        };
                        values(&material.model)
                            .ok_or_else(|| "当前为非 PBR 材质，基础 PBR 参数只读".into())
                    });
                    match parsed {
                        Ok(values) => {
                            accepted = Some((version, values));
                            source = Some(weak);
                            saved_revision = author.saved_revision;
                            writable = frame.writable;
                            blocked = frame.pending;
                            message = if frame.pending {
                                "正在等待作者操作回执"
                            } else if !frame.writable {
                                "只读材质，参数修改不可用"
                            } else if author.document.dirty {
                                "材质有已确认修改，保存后写入项目"
                            } else {
                                "参数来自当前作者状态"
                            }
                            .into();
                        }
                        Err(error) => message = error,
                    }
                }
            } else {
                message = "正在读取材质作者状态…".into();
            }
        }
        let changed = self.accepted.map(|(v, _)| v) != accepted.map(|(v, _)| v)
            || self.writable != writable
            || (accepted.is_some() && self.accepted.is_some() && self.accepted != accepted);
        if changed {
            self.awaiting_author = false;
            self.preview_generation = self.preview_generation.wrapping_add(1);
            self.draft = None;
            self.segment = None;
            let same_scope = self
                .accepted
                .zip(accepted)
                .is_some_and(|((a, _), (b, _))| a.project == b.project && a.asset == b.asset);
            if !same_scope || !self.submission_unknown {
                self.submitted = None;
                self.submission_unknown = false;
                self.feedback = None;
            }
            self.generation = self.generation.wrapping_add(1);
        } else if self.blocked != (blocked || self.awaiting_author) {
            self.preview_generation = self.preview_generation.wrapping_add(1);
            // Entering a busy scope cancels unsubmitted edits. Leaving it after
            // a known rejection keeps the same-baseline candidate restored by
            // complete(), so the user can correct it or explicitly Apply again.
            if blocked {
                self.draft = None;
            }
            self.segment = None;
            self.generation = self.generation.wrapping_add(1);
        }
        self.accepted = accepted;
        self.saved_revision = saved_revision;
        self.source = source;
        self.writable = writable;
        self.blocked = blocked || self.awaiting_author;
        let key = accepted.map(|(version, _)| {
            FieldRowKey::new(
                self.container,
                [version],
                "material.pbr",
                format!("pbr-form-v1-{}", self.generation),
            )
        });
        let theme = ui.theme();
        let reconciled = self.rows.reconcile(
            ui.runtime_mut().scene_mut(),
            &key.iter().cloned().collect::<Vec<_>>(),
            |_| PARSED_FORM.with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)),
        );
        if let Err(error) = reconciled {
            self.blocked = true;
            self.message = "材质表单安装失败，作者输入已禁用".into();
            self.sync_widgets(ui);
            return Err(error);
        }
        self.key = key;
        let old_ids = self.ids;
        self.ids = self
            .key
            .as_ref()
            .and_then(|k| self.rows.row(k))
            .and_then(|row| {
                let mut numbers = [row.id(NUMBER_IDS[0])?; 11];
                for (i, id) in NUMBER_IDS.iter().enumerate() {
                    numbers[i] = row.id(id)?;
                }
                Some((
                    numbers,
                    row.id("ma-author-apply")?,
                    row.id("ma-author-cancel")?,
                ))
            });
        if old_ids != self.ids
            && let Some((numbers, apply, cancel)) = old_ids
        {
            for id in numbers.into_iter().chain([apply, cancel]) {
                self.retired_controls.push_back(id);
                if self.retired_controls.len() > 64 {
                    self.retired_controls.pop_front();
                }
            }
        }
        if self.submitted.is_some() && self.submission_unknown {
            message = self
                .feedback
                .as_ref()
                .map(|(_, message)| message.clone())
                .unwrap_or_else(|| "材质确认结果未知，等待原会话核实；请勿重试".into());
        } else if self.submitted.is_some() {
            message = "正在等待材质参数确认".into();
        } else if let Some((version, feedback)) = &self.feedback
            && self.accepted.map(|v| v.0) == Some(*version)
        {
            message = feedback.clone();
        } else if self.draft.is_some() {
            message = "参数草稿尚未确认；应用或取消".into();
        }
        self.message = message;
        self.sync_widgets(ui);
        Ok(())
    }
    fn sync_widgets(&mut self, ui: &mut DeclarativeUi) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(self.message.clone())
            });
        if let Some((numbers, apply, cancel)) = self.ids {
            let enabled = self.writable && !self.blocked && self.submitted.is_none();
            if let Some((_, base)) = self.accepted {
                let current = self.draft.unwrap_or(base);
                for (index, id) in numbers.iter().enumerate() {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(*id, |w| {
                            let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                            input.set_enabled(enabled);
                            if self.segment.map(|v| v.0) != Some(index) {
                                input.set_value(current[index]);
                            }
                        });
                }
            }
            for (id, enabled) in [(apply, enabled), (cancel, enabled && self.draft.is_some())] {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(enabled)
                    });
            }
        }
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<MaterialInspectorDecision> {
        let (numbers, apply, cancel) = self.ids?;
        let belongs =
            numbers.contains(&action.source) || action.source == apply || action.source == cancel;
        if !belongs {
            if self.retired_controls.contains(&action.source) {
                self.message = "材质目标或版本已改变，旧输入已拒绝".into();
                self.sync_widgets(ui);
                return Some(MaterialInspectorDecision::Rejected);
            }
            return None;
        }
        if !self.writable || self.blocked || self.submitted.is_some() {
            self.message = "材质只读、忙碌或正在确认，旧输入已拒绝".into();
            self.sync_widgets(ui);
            return Some(MaterialInspectorDecision::Rejected);
        }
        let (version, base) = self.accepted?;
        self.feedback = None;
        let decision = if action.source == cancel && action.kind == UiActionKind::Activated {
            self.cancel_draft(ui);
            MaterialInspectorDecision::Cancelled
        } else if action.source == apply && action.kind == UiActionKind::Activated {
            if self.segment.is_some()
                || numbers.iter().any(|id| {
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
                self.message = "请先确认或修正当前数值输入".into();
                MaterialInspectorDecision::Rejected
            } else {
                let request = MaterialApplyRequest {
                    version,
                    target: ThreeDResourceAdapter::material_root_ref(version.asset),
                    parameters: model(self.draft.unwrap_or(base)),
                };
                self.submitted = Some(request.clone());
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.draft = None;
                self.message = "正在确认材质参数".into();
                MaterialInspectorDecision::Apply(Box::new(request))
            }
        } else {
            let index = numbers.iter().position(|id| *id == action.source)?;
            match action.kind {
                UiActionKind::EditStarted => {
                    if self.segment.is_some() {
                        self.message = "前一个数值编辑尚未结束".into();
                        MaterialInspectorDecision::Rejected
                    } else {
                        let draft = self.draft.get_or_insert(base);
                        self.segment = Some((index, draft[index]));
                        MaterialInspectorDecision::Updated
                    }
                }
                UiActionKind::ValueChanged | UiActionKind::EditConfirmed => {
                    if self.segment.map(|v| v.0) != Some(index) {
                        self.message = "数值输入没有有效编辑租约".into();
                        MaterialInspectorDecision::Rejected
                    } else if let UiActionValue::Number(value) = action.value {
                        let mut candidate = self.draft.unwrap_or(base);
                        candidate[index] = value;
                        if model(candidate).validate().is_err() {
                            self.message = "数值无效，保留上次合法参数".into();
                            MaterialInspectorDecision::Rejected
                        } else {
                            if self.draft != Some(candidate) {
                                self.preview_generation = self.preview_generation.wrapping_add(1);
                            }
                            self.draft = Some(candidate);
                            if action.kind == UiActionKind::EditConfirmed {
                                self.segment = None;
                            }
                            self.message = "参数草稿尚未确认；应用或取消".into();
                            MaterialInspectorDecision::Updated
                        }
                    } else {
                        MaterialInspectorDecision::Rejected
                    }
                }
                UiActionKind::EditCancelled => {
                    self.preview_generation = self.preview_generation.wrapping_add(1);
                    if let Some((axis, value)) = self.segment.take() {
                        if axis == index {
                            if let Some(draft) = self.draft.as_mut() {
                                draft[index] = value;
                            }
                        } else {
                            self.segment = Some((axis, value));
                        }
                    }
                    MaterialInspectorDecision::Updated
                }
                _ => return None,
            }
        };
        if decision == MaterialInspectorDecision::Rejected {
            self.feedback = Some((version, self.message.clone()));
        }
        self.sync_widgets(ui);
        Some(decision)
    }
    /// Presentation receipt only. The Host must drain Applied even when this
    /// returns false because another document now owns the visible Inspector.
    pub fn complete(
        &mut self,
        version: MaterialAuthorVersion,
        result: MaterialSubmissionResult,
    ) -> bool {
        if self.submitted.as_ref().map(|r| r.version) != Some(version) {
            return false;
        }
        if let MaterialSubmissionResult::Unknown(error) = &result {
            self.submission_unknown = true;
            self.message = format!("材质确认结果未知，等待原会话核实；请勿重试：{error}");
            self.feedback = Some((version, self.message.clone()));
            return true;
        }
        self.submission_unknown = false;
        let submitted = self.submitted.take().unwrap();
        self.preview_generation = self.preview_generation.wrapping_add(1);
        if self.accepted.map(|(current, _)| current) != Some(version) {
            self.feedback = None;
            self.message = "原材质操作已有确定结果；当前作者基线已改变".into();
            return false;
        }
        self.message = match result {
            MaterialSubmissionResult::Applied => {
                self.awaiting_author = true;
                "已确认材质参数，等待当前作者快照".into()
            }
            MaterialSubmissionResult::NoChange => "参数未改变".into(),
            MaterialSubmissionResult::Rejected(error) => {
                self.draft = Some(base_values(&submitted.parameters));
                format!("材质修改未被接受：{error}")
            }
            MaterialSubmissionResult::Unknown(_) => {
                unreachable!("handled without retiring submission")
            }
        };
        self.feedback = Some((version, self.message.clone()));
        true
    }
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("built-in material name")
}
fn values(model: &MaterialModel) -> Option<[f64; 11]> {
    model.base_parameters().map(|p| base_values(&p))
}
fn base_values(model: &PbrBaseParameters) -> [f64; 11] {
    let PbrBaseParameters {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        occlusion_strength,
    } = model;
    [
        base_color[0],
        base_color[1],
        base_color[2],
        base_color[3],
        *metallic,
        *roughness,
        emissive[0],
        emissive[1],
        emissive[2],
        *normal_scale,
        *occlusion_strength,
    ]
}
fn model(v: [f64; 11]) -> PbrBaseParameters {
    PbrBaseParameters {
        base_color: [v[0], v[1], v[2], v[3]],
        metallic: v[4],
        roughness: v[5],
        emissive: [v[6], v[7], v[8]],
        normal_scale: v[9],
        occlusion_strength: v[10],
    }
}

#[cfg(test)]
#[path = "material_inspector_tests.rs"]
mod tests;
