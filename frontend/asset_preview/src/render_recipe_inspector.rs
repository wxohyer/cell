//! One disposable full-definition Draft. The Host owns authorization, tasks and history.
use cell_3d::{asset::AssetRef, render_recipe::*};
use cell_project::{
    ProjectAuthorDocument, ProjectPreparedCommand, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionPort, ProjectSessionPortError,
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
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use scene_editor::RenderRecipeProjectAdapter;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

pub const INSPECTOR_TEMPLATE: &str = r#"<Tab key="render-recipe" title="渲染配方"><ScrollView horizontal-scroll="false" padding="0"><VBox padding="12" spacing="8"><Label id="rr-status" class="rr-caption" text="请选择渲染配方"/><VBox id="rr-rows" padding="0" spacing="0" slot-cross-align="stretch"/></VBox></ScrollView></Tab>"#;
pub const INSPECTOR_STYLES: &str = r#".rr-caption {font-size:11;color:token(color.muted);} .rr-number {height:28;min-width:0;font-size:12;spinner-width:0;} .rr-select {height:28;width:200;min-width:0;font-size:12;}"#;
const NUMBERS: [(&str, &str); 28] = [
    ("origin-x", "相机原点 X"),
    ("origin-y", "相机原点 Y"),
    ("origin-z", "相机原点 Z"),
    ("eye-x", "位置 X"),
    ("eye-y", "位置 Y"),
    ("eye-z", "位置 Z"),
    ("target-x", "目标 X"),
    ("target-y", "目标 Y"),
    ("target-z", "目标 Z"),
    ("up-x", "向上 X"),
    ("up-y", "向上 Y"),
    ("up-z", "向上 Z"),
    ("fov", "视角（度）"),
    ("near", "近裁面"),
    ("far", "远裁面"),
    ("aspect", "宽高比"),
    ("half-height", "正交半高"),
    ("intensity", "环境强度"),
    ("rotation", "环境旋转（弧度）"),
    ("width", "输出宽度"),
    ("height", "输出高度"),
    ("spp", "采样数"),
    ("exposure", "曝光（EV）"),
    ("max-bounces", "最大反弹数（1–32）"),
    ("diffuse-bounces", "漫反射反弹数（0–32）"),
    ("glossy-bounces", "光泽反弹数（0–32）"),
    ("roulette-start", "轮盘起始深度（0–32）"),
    ("batch-pixels", "每批像素数（1–1048576）"),
];
const SELECTS: [(&str, &str); 5] = [
    ("source", "模型来源"),
    ("environment", "环境来源"),
    ("projection", "相机投影"),
    ("stage", "展示台"),
    ("lighting", "灯组"),
];
fn form() -> String {
    let mut out = String::from(r#"<VBox padding="0" spacing="5">"#);
    for (key, label) in SELECTS {
        out += &format!(r#"<Label text="{label}"/><Select id="rr-{key}" class="rr-select"/>"#);
    }
    out += r#"<Label text="固定相机"/><Checkbox id="rr-far-enabled" text="使用远裁面"/><Checkbox id="rr-aspect-enabled" text="固定宽高比"/>"#;
    for (index, (key, label)) in NUMBERS.iter().enumerate() {
        if index == 23 {
            out += r#"<Label text="光追质量"/><Label text="这些参数用于光追；光栅预览保留设置。" class="rr-caption"/>"#;
        }
        let (format, step) = if index >= 23 {
            ("#", "1")
        } else {
            ("#.###############", "0.01")
        };
        out += &format!(
            r##"<Label text="{label}"/><InputNumber id="rr-{key}" class="rr-number" slot-cross-align="stretch" value="0" format="{format}" step="{step}"/>"##
        );
    }
    out += r#"<Label text="其他追踪参数与自定义展示内容会完整保留。" class="rr-caption"/><Label text="修改先保留为草稿；应用后可保存到项目。" class="rr-caption"/><HBox padding="0" spacing="6"><Button id="rr-apply" text="应用配方" on-click="render-recipe-apply" slot-grow="1"/><Button id="rr-cancel" text="取消草稿" on-click="render-recipe-cancel" slot-grow="1"/></HBox></VBox>"#;
    out
}
thread_local! {static FORM:ParsedTemplate=ParsedTemplate::parse("asset-preview","render-recipe-form",1,&form(),INSPECTOR_STYLES).expect("valid recipe form");}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecipeAuthorVersion {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecipeViewLease {
    pub session_generation: u64,
    pub view_generation: u64,
}
/// Entries are supplied only after Host authorization; labels are presentation, not identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeAssetOption {
    pub reference: AssetRef,
    pub label: String,
}
pub struct RecipeInspectorFrame<'a> {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub lease: RecipeViewLease,
    pub author: Option<&'a ProjectAuthorDocument>,
    pub writable: bool,
    pub pending: bool,
    pub error: Option<&'a str>,
    pub models: &'a [RecipeAssetOption],
    pub environments: &'a [RecipeAssetOption],
    pub options_generation: u64,
    /// Human-readable consumer capability, e.g. a renderer is unavailable. Never write authority.
    pub capability: &'a str,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeApplyRequest {
    pub options_generation: u64,
    pub version: RecipeAuthorVersion,
    pub lease: RecipeViewLease,
    pub target: SemanticRef,
    pub definition: AuthorRecipeDefinition,
}
impl RecipeApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        self.definition.validate().map_err(failure)?;
        if self.target != scene_editor::render_recipe_root_ref(self.version.asset) {
            return Err(failure("配方目标已失效"));
        }
        Ok(SemanticActionRequest {
            request_id,
            target: self.target.clone(),
            operation: n("render_recipe.definition_set"),
            expected_revision: Some(self.version.author_revision),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("render_recipe.definition"),
                semantic(serde_json::to_value(&self.definition).map_err(failure)?)?,
            )]),
        })
    }
    pub async fn prepare(
        &self,
        port: &dyn ProjectSessionPort,
        request_id: SemanticRequestId,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        RenderRecipeProjectAdapter::prepare_render_recipe_action(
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
fn failure(e: impl std::fmt::Display) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "recipe form",
        e.to_string(),
    )
}
fn n(s: &str) -> SemanticName {
    s.parse().expect("recipe semantic field")
}
fn semantic(v: serde_json::Value) -> Result<SemanticValue, ProjectSessionPortError> {
    use serde_json::Value as J;
    Ok(match v {
        J::Null => SemanticValue::Null,
        J::Bool(v) => SemanticValue::Bool(v),
        J::String(v) => SemanticValue::Text(v),
        J::Number(v) => v
            .as_i64()
            .map(SemanticValue::Integer)
            .unwrap_or(SemanticValue::Number(
                v.as_f64().ok_or_else(|| failure("无效数字"))?,
            )),
        J::Array(v) => SemanticValue::List(v.into_iter().map(semantic).collect::<Result<_, _>>()?),
        J::Object(v) => SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| Ok((n(&format!("render_recipe.{k}")), semantic(v)?)))
                .collect::<Result<_, ProjectSessionPortError>>()?,
        ),
    })
}
#[derive(Clone, Debug, PartialEq)]
pub enum RecipeInspectorDecision {
    Updated,
    Cancelled,
    Rejected,
    Apply(Box<RecipeApplyRequest>),
}
pub enum RecipeSubmissionResult {
    Applied,
    NoChange,
    Rejected(String),
    /// Keep the submitted request until the Host establishes a known result.
    Unknown(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeCandidateKind {
    Author,
    Draft,
    Submitted,
}
#[derive(Clone, Copy, Debug)]
pub struct RecipePreviewCandidate<'a> {
    pub version: RecipeAuthorVersion,
    pub lease: RecipeViewLease,
    pub generation: u64,
    pub kind: RecipeCandidateKind,
    pub definition: &'a AuthorRecipeDefinition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Identity {
    version: RecipeAuthorVersion,
    lease: RecipeViewLease,
}
pub struct RenderRecipeInspector {
    status: WidgetId,
    container: WidgetId,
    rows: KeyedFieldRows<Identity>,
    key: Option<FieldRowKey<Identity>>,
    ids: BTreeMap<String, WidgetId>,
    retired: VecDeque<WidgetId>,
    accepted: Option<(Identity, Arc<AuthorRecipeDefinition>)>,
    source: Option<cell_project::WeakProjectDocumentBytes>,
    draft: Option<AuthorRecipeDefinition>,
    segment: Option<(usize, AuthorRecipeDefinition)>,
    submitted: Option<RecipeApplyRequest>,
    awaiting_author: bool,
    models: Vec<RecipeAssetOption>,
    environments: Vec<RecipeAssetOption>,
    options_generation: u64,
    writable: bool,
    blocked: bool,
    generation: u64,
    row_generation: u64,
    message: String,
    feedback: Option<String>,
    capability: String,
}
impl RenderRecipeInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let required = |id| {
            output.id(id).ok_or_else(|| DeclarativeError::Build {
                tag: "RenderRecipeInspector".into(),
                message: format!("missing {id}"),
            })
        };
        let container = required("rr-rows")?;
        Ok(Self {
            status: required("rr-status")?,
            container,
            rows: KeyedFieldRows::new_stretched(container),
            key: None,
            ids: BTreeMap::new(),
            retired: VecDeque::new(),
            accepted: None,
            source: None,
            draft: None,
            segment: None,
            submitted: None,
            awaiting_author: false,
            models: vec![],
            environments: vec![],
            options_generation: 0,
            writable: false,
            blocked: true,
            generation: 0,
            row_generation: 0,
            message: String::new(),
            feedback: None,
            capability: String::new(),
        })
    }
    pub fn status_text(&self) -> &str {
        &self.message
    }
    pub fn capability_text(&self) -> &str {
        &self.capability
    }
    pub fn control_id(&self, id: &str) -> Option<WidgetId> {
        self.ids.get(id).copied()
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }
    /// A disposable field interaction keeps its author baseline until completion or cancellation.
    /// This hint only gates ordinary publication; recovery and explicit commands stay authoritative.
    pub fn has_unconfirmed_draft(&self) -> bool {
        self.draft.is_some() || self.segment.is_some() || self.submitted.is_some()
    }
    pub fn preview_candidate(&self) -> Option<RecipePreviewCandidate<'_>> {
        if self.awaiting_author {
            return None;
        }
        let (identity, author) = self.accepted.as_ref()?;
        let (kind, definition) = if let Some(r) = &self.submitted {
            (RecipeCandidateKind::Submitted, &r.definition)
        } else if let Some(d) = &self.draft {
            (RecipeCandidateKind::Draft, d)
        } else {
            (RecipeCandidateKind::Author, author.as_ref())
        };
        Some(RecipePreviewCandidate {
            version: identity.version,
            lease: identity.lease,
            generation: self.generation,
            kind,
            definition,
        })
    }
    pub fn cancel_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        let changed = self.draft.take().is_some() || self.segment.is_some();
        self.segment = None;
        if changed {
            for (key, _) in NUMBERS {
                if let Some(id) = self.control_id(&format!("rr-{key}")) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::InputNumber>()
                                .unwrap()
                                .cancel_edit()
                        });
                }
            }
            self.feedback = None;
            self.generation = self.generation.wrapping_add(1);
            self.message = "已取消配方草稿".into();
            self.sync_widgets(ui);
        }
        changed
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: Option<RecipeInspectorFrame<'_>>,
    ) -> Result<(), DeclarativeError> {
        let mut accepted = None;
        let mut source = None;
        let (mut writable, mut blocked) = (false, true);
        let (mut models, mut environments) = (vec![], vec![]);
        let mut options_generation = 0;
        let mut capability = String::new();
        let mut message = "请选择渲染配方".to_owned();
        if let Some(f) = frame {
            capability = f.capability.into();
            options_generation = f.options_generation;
            let valid_options = f.models.len() <= 256
                && f.environments.len() <= 256
                && f.models
                    .iter()
                    .chain(f.environments)
                    .all(|o| o.label.len() <= 512);
            if !valid_options {
                message = "来源列表过大，请缩小选择范围".into();
            } else if let Some(error) = f.error {
                message = format!("配方暂不可用：{error}");
            } else if let Some(a) = f.author {
                if a.project != f.project
                    || a.asset != f.asset
                    || a.project_revision != f.project_revision
                    || a.document.domain != RENDER_RECIPE_SCHEMA
                {
                    message = "配方目标或版本已改变，请重新读取".into();
                } else {
                    let identity = Identity {
                        version: RecipeAuthorVersion {
                            project: f.project,
                            asset: f.asset,
                            project_revision: f.project_revision,
                            author_revision: a.document.revision,
                        },
                        lease: f.lease,
                    };
                    let weak = a.document.bytes.downgrade();
                    let cached = self
                        .accepted
                        .as_ref()
                        .filter(|(i, _)| *i == identity)
                        .filter(|_| {
                            self.source
                                .as_ref()
                                .and_then(|old| old.upgrade())
                                .is_some_and(|old| old.ptr_eq(&a.document.bytes))
                        })
                        .map(|(_, d)| Arc::clone(d));
                    match cached.map(Ok).unwrap_or_else(|| {
                        RenderRecipeAsset::decode(&a.document.bytes)
                            .map(|a| Arc::new(a.definition()))
                    }) {
                        Ok(d) => {
                            accepted = Some((identity, d));
                            source = Some(weak);
                            writable = f.writable;
                            blocked = f.pending;
                            models = f.models.to_vec();
                            environments = f.environments.to_vec();
                            message = if f.pending {
                                "正在等待配方操作回执"
                            } else if !f.writable {
                                "只读配方，修改不可用"
                            } else if a.document.dirty {
                                "配方已确认修改，保存后写入项目"
                            } else {
                                "参数来自当前配方"
                            }
                            .into();
                        }
                        Err(e) => message = format!("配方内容不可用：{e}"),
                    }
                }
            } else {
                message = "正在读取配方…".into();
            }
        }
        let identity_changed = self.accepted.as_ref().map(|(i, _)| *i)
            != accepted.as_ref().map(|(i, _)| *i)
            || self.writable != writable
            || self.options_generation != options_generation
            || self.models != models
            || self.environments != environments;
        let body_changed = self
            .source
            .as_ref()
            .zip(source.as_ref())
            .is_some_and(|(a, b)| {
                a.upgrade()
                    .zip(b.upgrade())
                    .is_none_or(|(a, b)| !a.ptr_eq(&b))
            });
        if identity_changed || body_changed {
            self.draft = None;
            self.segment = None;
            self.submitted = None;
            self.awaiting_author = false;
            self.feedback = None;
            self.generation = self.generation.wrapping_add(1);
            self.row_generation = self.row_generation.wrapping_add(1);
        } else if self.blocked != (blocked || self.awaiting_author) {
            if blocked {
                self.draft = None;
            }
            self.segment = None;
            self.generation = self.generation.wrapping_add(1);
            self.row_generation = self.row_generation.wrapping_add(1);
        }
        self.accepted = accepted;
        self.source = source;
        self.writable = writable;
        self.blocked = blocked || self.awaiting_author;
        self.models = models;
        self.environments = environments;
        self.options_generation = options_generation;
        self.capability = capability;
        let key = self.accepted.as_ref().map(|(i, _)| {
            FieldRowKey::new(
                self.container,
                [*i],
                "render_recipe.definition",
                format!("recipe-form-{}", self.row_generation),
            )
        });
        let theme = ui.theme();
        if let Err(error) = self.rows.reconcile(
            ui.runtime_mut().scene_mut(),
            &key.iter().cloned().collect::<Vec<_>>(),
            |_| FORM.with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)),
        ) {
            self.blocked = true;
            self.message = "配方表单安装失败，编辑已暂停".into();
            for (_, id) in std::mem::take(&mut self.ids) {
                self.retired.push_back(id);
                if self.retired.len() > 128 {
                    self.retired.pop_front();
                }
            }
            self.sync_widgets(ui);
            return Err(error);
        }
        self.key = key;
        let old = std::mem::take(&mut self.ids);
        if let Some(k) = &self.key
            && let Some(row) = self.rows.row(k)
        {
            for key in NUMBERS
                .iter()
                .map(|(k, _)| *k)
                .chain(SELECTS.iter().map(|(k, _)| *k))
                .chain(["far-enabled", "aspect-enabled", "apply", "cancel"])
            {
                let name = format!("rr-{key}");
                if let Some(id) = row.id(&name) {
                    self.ids.insert(name, id);
                }
            }
        }
        for id in old
            .values()
            .filter(|id| !self.ids.values().any(|v| v == *id))
        {
            self.retired.push_back(*id);
            if self.retired.len() > 128 {
                self.retired.pop_front();
            }
        }
        self.message = if self.submitted.is_some() {
            self.feedback
                .clone()
                .unwrap_or_else(|| "正在确认配方".into())
        } else if let Some(feedback) = &self.feedback {
            feedback.clone()
        } else if self.draft.is_some() {
            "配方草稿尚未确认；应用或取消".into()
        } else {
            message
        };
        self.sync_widgets(ui);
        Ok(())
    }
    fn sync_widgets(&mut self, ui: &mut DeclarativeUi) {
        let text = if self.capability.is_empty() {
            self.message.clone()
        } else {
            format!("{}\n{}", self.message, self.capability)
        };
        if ui.runtime().scene().with_widget(self.status, |w| {
            w.as_any().downcast_ref::<eui::Label>().unwrap().text() != text
        }) == Some(true)
        {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.status, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(text)
                });
        }
        let Some((_, base)) = &self.accepted else {
            return;
        };
        let d = self.draft.as_ref().unwrap_or(base);
        let enabled = self.writable && !self.blocked && self.submitted.is_none();
        for (index, (key, _)) in NUMBERS.iter().enumerate() {
            if let Some(id) = self.control_id(&format!("rr-{key}")) {
                let field_enabled = enabled && numeric_enabled(d, index);
                let value = (self.segment.as_ref().map(|(i, _)| *i) != Some(index))
                    .then(|| number(d, index));
                if ui.runtime().scene().with_widget(id, |w| {
                    let input = w.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                    input.is_enabled() != field_enabled || value.is_some_and(|v| input.value() != v)
                }) == Some(true)
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |w| {
                            let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                            input.set_enabled(field_enabled);
                            if let Some(value) = value {
                                input.set_value(value);
                            }
                        });
                }
            }
        }
        for (key, value) in [
            ("far-enabled", d.settings.camera.far.is_some()),
            ("aspect-enabled", d.settings.camera.aspect_ratio.is_some()),
        ] {
            if let Some(id) = self.control_id(&format!("rr-{key}")) {
                if ui.runtime().scene().with_widget(id, |w| {
                    let checkbox = w.as_any().downcast_ref::<eui::Checkbox>().unwrap();
                    checkbox.is_enabled() != enabled || checkbox.is_checked() != value
                }) == Some(true)
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |w| {
                            let checkbox = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                            checkbox.set_enabled(enabled);
                            checkbox.set_checked(value);
                        });
                }
            }
        }
        for (key, _) in SELECTS {
            if let Some(id) = self.control_id(&format!("rr-{key}")) {
                let (options, value) = select_options(key, d, &self.models, &self.environments);
                if ui.runtime().scene().with_widget(id, |w| {
                    let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                    select.options() != options
                        || select.value() != Some(value.as_str())
                        || select.is_enabled() != enabled
                }) == Some(true)
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |w| {
                            let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                            if select.options() != options {
                                select.set_option_items(options);
                            }
                            select.set_value(Some(&value));
                            select.set_enabled(enabled);
                        });
                }
            }
        }
        for (key, allow) in [
            ("apply", enabled),
            ("cancel", enabled && self.draft.is_some()),
        ] {
            if let Some(id) = self.control_id(&format!("rr-{key}")) {
                if ui.runtime().scene().with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Button>()
                        .unwrap()
                        .is_enabled()
                        != allow
                }) == Some(true)
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Button>()
                                .unwrap()
                                .set_enabled(allow)
                        });
                }
            }
        }
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<RecipeInspectorDecision> {
        let key = self
            .ids
            .iter()
            .find(|(_, id)| **id == action.source)
            .map(|(k, _)| k.clone());
        let Some(key) = key else {
            if self.retired.contains(&action.source) {
                self.message = "来源或版本已改变，旧输入已拒绝".into();
                self.sync_widgets(ui);
                return Some(RecipeInspectorDecision::Rejected);
            }
            return None;
        };
        // Opening/searching/closing a Select popup is presentation input, not a selection.
        if SELECTS
            .iter()
            .any(|(field, _)| key == format!("rr-{field}"))
            && (action.kind != UiActionKind::SelectionChanged
                || !matches!(
                    &action.value,
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(_)),
                        ..
                    }
                ))
        {
            return None;
        }
        if !self.writable || self.blocked || self.submitted.is_some() {
            self.message = "配方只读或正在确认，输入已拒绝".into();
            self.sync_widgets(ui);
            return Some(RecipeInspectorDecision::Rejected);
        }
        let (identity, base) = self.accepted.as_ref()?;
        let identity = *identity;
        let base = base.as_ref().clone();
        self.feedback = None;
        let decision = if key == "rr-cancel" && action.kind == UiActionKind::Activated {
            self.cancel_draft(ui);
            RecipeInspectorDecision::Cancelled
        } else if key == "rr-apply" && action.kind == UiActionKind::Activated {
            if self.segment.is_some() {
                self.message = "请先结束当前数值编辑".into();
                RecipeInspectorDecision::Rejected
            } else {
                let r = RecipeApplyRequest {
                    options_generation: self.options_generation,
                    version: identity.version,
                    lease: identity.lease,
                    target: scene_editor::render_recipe_root_ref(identity.version.asset),
                    definition: self.draft.take().unwrap_or(base),
                };
                self.submitted = Some(r.clone());
                self.generation = self.generation.wrapping_add(1);
                self.message = "正在确认配方".into();
                RecipeInspectorDecision::Apply(Box::new(r))
            }
        } else if let Some(index) = NUMBERS.iter().position(|(k, _)| key == format!("rr-{k}")) {
            match action.kind {
                UiActionKind::EditStarted
                    if self.segment.is_none()
                        && numeric_enabled(self.draft.as_ref().unwrap_or(&base), index) =>
                {
                    let d = self.draft.get_or_insert(base);
                    self.segment = Some((index, d.clone()));
                    self.generation = self.generation.wrapping_add(1);
                    RecipeInspectorDecision::Updated
                }
                UiActionKind::ValueChanged | UiActionKind::EditConfirmed => {
                    if self.segment.as_ref().map(|(i, _)| *i) != Some(index) {
                        self.message = "数值输入已失去编辑租约".into();
                        RecipeInspectorDecision::Rejected
                    } else if let UiActionValue::Number(v) = action.value {
                        let mut d = self.draft.clone().unwrap_or(base);
                        if set_number(&mut d, index, v).is_err() || d.validate().is_err() {
                            // The widget has ended its edit on Confirm. Retire
                            // only this quality segment; retain every prior
                            // legal Draft field and restore its visible value.
                            if index >= 23 && action.kind == UiActionKind::EditConfirmed {
                                self.segment = None;
                                self.generation = self.generation.wrapping_add(1);
                            }
                            self.message = "数值无效，保留上次合法配方".into();
                            RecipeInspectorDecision::Rejected
                        } else {
                            self.draft = Some(d);
                            self.generation = self.generation.wrapping_add(1);
                            if action.kind == UiActionKind::EditConfirmed {
                                self.segment = None;
                            }
                            RecipeInspectorDecision::Updated
                        }
                    } else {
                        RecipeInspectorDecision::Rejected
                    }
                }
                UiActionKind::EditCancelled => {
                    if let Some((i, d)) = self.segment.take() {
                        if i == index {
                            self.draft = Some(d);
                            self.generation = self.generation.wrapping_add(1);
                        } else {
                            self.segment = Some((i, d));
                        }
                    }
                    RecipeInspectorDecision::Updated
                }
                _ => RecipeInspectorDecision::Rejected,
            }
        } else {
            if self.segment.is_some() {
                self.message = "请先结束当前数值编辑".into();
                RecipeInspectorDecision::Rejected
            } else {
                let mut d = self.draft.clone().unwrap_or(base);
                let ok = selection(&mut d, &key, action, &self.models, &self.environments);
                if ok && d.validate().is_ok() {
                    self.draft = Some(d);
                    self.generation = self.generation.wrapping_add(1);
                    RecipeInspectorDecision::Updated
                } else {
                    self.message = "选择无效或与当前参数冲突，配方保持不变".into();
                    RecipeInspectorDecision::Rejected
                }
            }
        };
        if matches!(decision, RecipeInspectorDecision::Updated) {
            self.message = "配方草稿尚未确认；应用或取消".into();
        } else if matches!(decision, RecipeInspectorDecision::Rejected) {
            self.feedback = Some(self.message.clone());
        }
        self.sync_widgets(ui);
        Some(decision)
    }
    /// Host drains every Applied receipt even when this visible lease has retired.
    pub fn complete(
        &mut self,
        version: RecipeAuthorVersion,
        lease: RecipeViewLease,
        result: RecipeSubmissionResult,
    ) -> bool {
        if self
            .submitted
            .as_ref()
            .is_none_or(|r| r.version != version || r.lease != lease)
        {
            return false;
        }
        if let RecipeSubmissionResult::Unknown(reason) = result {
            self.message = format!("写入结果尚未确认：{reason}；请等待核对");
            self.feedback = Some(self.message.clone());
            self.blocked = true;
            return true;
        }
        let r = self.submitted.take().unwrap();
        self.generation = self.generation.wrapping_add(1);
        self.message = match result {
            RecipeSubmissionResult::Applied => {
                self.awaiting_author = true;
                "已确认配方，等待当前作者状态".into()
            }
            RecipeSubmissionResult::NoChange => "配方未改变".into(),
            RecipeSubmissionResult::Unknown(_) => unreachable!(),
            RecipeSubmissionResult::Rejected(e) => {
                self.draft = Some(r.definition);
                format!("配方修改未被接受：{e}")
            }
        };
        self.feedback = Some(self.message.clone());
        true
    }
}
fn numeric_enabled(d: &AuthorRecipeDefinition, index: usize) -> bool {
    match index {
        14 => d.settings.camera.far.is_some(),
        15 => d.settings.camera.aspect_ratio.is_some(),
        16 => matches!(
            d.settings.camera.projection,
            RecipeProjection::Orthographic { .. }
        ),
        _ => true,
    }
}
fn number(d: &AuthorRecipeDefinition, i: usize) -> f64 {
    let c = &d.settings.camera;
    match i {
        0..=2 => c.origin[i],
        3..=5 => c.position[i - 3] as f64,
        6..=8 => c.target[i - 6] as f64,
        9..=11 => c.up[i - 9] as f64,
        12 => c.fov_y_degrees as f64,
        13 => c.near as f64,
        14 => c.far.unwrap_or(100.) as f64,
        15 => c.aspect_ratio.unwrap_or(1.) as f64,
        16 => match c.projection {
            RecipeProjection::Orthographic { half_height } => half_height as f64,
            _ => 1.,
        },
        17 => d.settings.trace.environment_intensity as f64,
        18 => d.settings.trace.environment_rotation_radians as f64,
        19 => d.settings.output.size[0] as f64,
        20 => d.settings.output.size[1] as f64,
        21 => d.settings.output.samples_per_pixel as f64,
        22 => d.settings.output.exposure_ev as f64,
        23 => d.settings.trace.max_bounces as f64,
        24 => d.settings.trace.diffuse_bounces as f64,
        25 => d.settings.trace.glossy_bounces as f64,
        26 => d.settings.trace.roulette_start as f64,
        27 => d.settings.output.batch_pixels as f64,
        _ => unreachable!(),
    }
}
fn quality_range(index: usize) -> Option<(u32, u32)> {
    match index {
        23 => Some((1, 32)),
        24..=26 => Some((0, 32)),
        27 => Some((1, 1_048_576)),
        _ => None,
    }
}
fn set_number(d: &mut AuthorRecipeDefinition, i: usize, v: f64) -> Result<(), ()> {
    if !v.is_finite() || !numeric_enabled(d, i) {
        return Err(());
    }
    if let Some((minimum, maximum)) = quality_range(i) {
        if v.fract() != 0. || v < minimum as f64 || v > maximum as f64 {
            return Err(());
        }
        let value = v as u32;
        match i {
            23 => d.settings.trace.max_bounces = value,
            24 => d.settings.trace.diffuse_bounces = value,
            25 => d.settings.trace.glossy_bounces = value,
            26 => d.settings.trace.roulette_start = value,
            27 => d.settings.output.batch_pixels = value,
            _ => return Err(()),
        }
        return Ok(());
    }
    let c = &mut d.settings.camera;
    if i < 3 {
        c.origin[i] = v;
        return Ok(());
    }
    if (19..=21).contains(&i) {
        if v.fract() != 0. || v < 1. || v > u32::MAX as f64 {
            return Err(());
        }
        let v = v as u32;
        if i == 21 {
            d.settings.output.samples_per_pixel = v;
        } else {
            d.settings.output.size[i - 19] = v;
        }
        return Ok(());
    }
    if v.abs() > f32::MAX as f64 {
        return Err(());
    }
    let v = v as f32;
    match i {
        3..=5 => c.position[i - 3] = v,
        6..=8 => c.target[i - 6] = v,
        9..=11 => c.up[i - 9] = v,
        12 => c.fov_y_degrees = v,
        13 => c.near = v,
        14 => c.far = Some(v),
        15 => c.aspect_ratio = Some(v),
        16 => c.projection = RecipeProjection::Orthographic { half_height: v },
        17 => d.settings.trace.environment_intensity = v,
        18 => d.settings.trace.environment_rotation_radians = v,
        22 => d.settings.output.exposure_ev = v,
        _ => return Err(()),
    }
    Ok(())
}
fn select_options(
    key: &str,
    d: &AuthorRecipeDefinition,
    models: &[RecipeAssetOption],
    env: &[RecipeAssetOption],
) -> (Vec<eui::SelectOption>, String) {
    let mut options = vec![];
    let value = match key {
        "source" | "environment" => {
            options.push(eui::SelectOption::new("none", "无"));
            if key == "environment" {
                options.push(eui::SelectOption::new("builtin", "中性环境"));
            }
            let list = if key == "source" { models } else { env };
            options.extend(
                list.iter()
                    .enumerate()
                    .map(|(i, o)| eui::SelectOption::new(format!("asset-{i}"), &o.label)),
            );
            let current = if key == "source" {
                match d.source {
                    RecipeSource::None => None,
                    RecipeSource::Model { model } => Some(model),
                }
            } else {
                match d.environment {
                    RecipeEnvironment::Texture { texture, .. } => Some(texture),
                    _ => None,
                }
            };
            if let Some(r) = current {
                list.iter()
                    .position(|o| o.reference == r)
                    .map(|i| format!("asset-{i}"))
                    .unwrap_or_else(|| {
                        options.push(eui::SelectOption::new("missing", "当前来源不可用"));
                        "missing".into()
                    })
            } else if key == "environment"
                && matches!(d.environment, RecipeEnvironment::Builtin { .. })
            {
                "builtin".into()
            } else {
                "none".into()
            }
        }
        "projection" => {
            options = vec![
                eui::SelectOption::new("perspective", "透视"),
                eui::SelectOption::new("orthographic", "正交"),
            ];
            if matches!(d.settings.camera.projection, RecipeProjection::Perspective) {
                "perspective"
            } else {
                "orthographic"
            }
            .into()
        }
        "stage" => {
            for (k, l) in [
                ("none", "无"),
                ("floor", "地面"),
                ("pedestal", "展台"),
                ("custom", "当前自定义"),
            ] {
                options.push(eui::SelectOption::new(k, l));
            }
            options.extend(
                StagePreset::ALL
                    .iter()
                    .map(|p| eui::SelectOption::new(format!("preset:{}", p.key()), p.label())),
            );
            match &d.settings.stage {
                RecipeStage::None => "none".into(),
                RecipeStage::Floor => "floor".into(),
                RecipeStage::Pedestal => "pedestal".into(),
                RecipeStage::Parts { recipe } => recipe
                    .preset
                    .map(|p| format!("preset:{}", p.key()))
                    .unwrap_or("custom".into()),
            }
        }
        "lighting" => {
            for (k, l) in [
                ("source", "来源灯光"),
                ("none", "无"),
                ("studio", "工作室"),
                ("lightbox", "灯箱"),
                ("custom", "当前自定义"),
            ] {
                options.push(eui::SelectOption::new(k, l));
            }
            options.extend(
                StudioPreset::ALL
                    .iter()
                    .map(|p| eui::SelectOption::new(format!("preset:{}", p.key()), p.label())),
            );
            match &d.settings.lighting {
                RecipeLighting::Source => "source".into(),
                RecipeLighting::None => "none".into(),
                RecipeLighting::Studio => "studio".into(),
                RecipeLighting::LightBox => "lightbox".into(),
                RecipeLighting::Lights { recipe } => recipe
                    .preset
                    .map(|p| format!("preset:{}", p.key()))
                    .unwrap_or("custom".into()),
            }
        }
        _ => unreachable!(),
    };
    (options, value)
}
fn selection(
    d: &mut AuthorRecipeDefinition,
    key: &str,
    a: &UiAction,
    models: &[RecipeAssetOption],
    env: &[RecipeAssetOption],
) -> bool {
    if key == "rr-far-enabled" || key == "rr-aspect-enabled" {
        if a.kind != UiActionKind::ValueChanged {
            return false;
        }
        let UiActionValue::Bool(v) = a.value else {
            return false;
        };
        if key == "rr-far-enabled" {
            d.settings.camera.far = if v {
                Some(
                    d.settings
                        .camera
                        .far
                        .unwrap_or(d.settings.camera.near.max(1.) * 100.),
                )
            } else {
                None
            };
        } else {
            d.settings.camera.aspect_ratio = if v {
                Some(d.settings.camera.aspect_ratio.unwrap_or(1.))
            } else {
                None
            };
        }
        return true;
    }
    if a.kind != UiActionKind::SelectionChanged {
        return false;
    }
    let UiActionValue::Selection {
        key: Some(UiSelectionKey::Text(v)),
        ..
    } = &a.value
    else {
        return false;
    };
    match key {
        "rr-source" => {
            d.source = if v == "none" {
                RecipeSource::None
            } else {
                let Some(r) = v
                    .strip_prefix("asset-")
                    .and_then(|i| i.parse::<usize>().ok())
                    .and_then(|i| models.get(i))
                else {
                    return false;
                };
                RecipeSource::Model { model: r.reference }
            };
        }
        "rr-environment" => {
            d.environment = match v.as_str() {
                "none" => RecipeEnvironment::None,
                "builtin" => RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                _ => {
                    let Some(r) = v
                        .strip_prefix("asset-")
                        .and_then(|i| i.parse::<usize>().ok())
                        .and_then(|i| env.get(i))
                    else {
                        return false;
                    };
                    RecipeEnvironment::Texture {
                        texture: r.reference,
                        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
                    }
                }
            };
        }
        "rr-projection" => {
            d.settings.camera.projection = match v.as_str() {
                "perspective" => RecipeProjection::Perspective,
                "orthographic" => match d.settings.camera.projection {
                    RecipeProjection::Orthographic { half_height } => {
                        RecipeProjection::Orthographic { half_height }
                    }
                    _ => RecipeProjection::Orthographic { half_height: 1. },
                },
                _ => return false,
            }
        }
        "rr-stage" => {
            d.settings.stage = match v.as_str() {
                "none" => RecipeStage::None,
                "floor" => RecipeStage::Floor,
                "pedestal" => RecipeStage::Pedestal,
                "custom" => return matches!(d.settings.stage, RecipeStage::Parts { .. }),
                _ => {
                    let Some(p) = v.strip_prefix("preset:").and_then(StagePreset::from_key) else {
                        return false;
                    };
                    RecipeStage::Parts {
                        recipe: StageRecipe::from_preset(p),
                    }
                }
            }
        }
        "rr-lighting" => {
            d.settings.lighting = match v.as_str() {
                "source" => RecipeLighting::Source,
                "none" => RecipeLighting::None,
                "studio" => RecipeLighting::Studio,
                "lightbox" => RecipeLighting::LightBox,
                "custom" => return matches!(d.settings.lighting, RecipeLighting::Lights { .. }),
                _ => {
                    let Some(p) = v.strip_prefix("preset:").and_then(StudioPreset::from_key) else {
                        return false;
                    };
                    RecipeLighting::Lights {
                        recipe: StudioRecipe::from_preset(p),
                    }
                }
            }
        }
        _ => return false,
    }
    true
}
#[cfg(test)]
#[path = "render_recipe_inspector_tests.rs"]
mod tests;
