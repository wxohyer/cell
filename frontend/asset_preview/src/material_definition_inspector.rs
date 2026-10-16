//! Disposable complete Material form; accepted bodies and history belong to Project.
use super::*;
use crate::material_overlay::MaterialPreviewLease;
use cell_3d::asset::*;
use cell_project::{ProjectEditCursor, ProjectSessionErrorCode};
use scene_editor::{
    AuthorMaterialResourceSnapshot, AuthorMaterialSourceKey, MaterialDefinitionEdit,
};
use std::sync::{Arc, Weak};
#[path = "material_definition_form.rs"]
mod form;
#[cfg(test)]
#[path = "material_definition_inspector_tests.rs"]
mod tests;

pub const DEFINITION_INSPECTOR_TEMPLATE: &str = r#"<Tab key="material" title="材质属性"><ScrollView horizontal-scroll="false" padding="0"><VBox padding="12" spacing="8"><Label text="PBR 材质与纹理"/><Label id="ma-author-status" class="ma-author-caption" text="正在读取作者状态…"/><VBox id="ma-author-rows" padding="0" spacing="0" slot-cross-align="stretch"/></VBox></ScrollView></Tab>"#;

/// Read metadata frozen by the Host in the same author-read completion. The
/// fingerprint is computed once there, never by per-frame form synchronization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialDefinitionBaseline {
    pub version: MaterialAuthorVersion,
    pub author_cursor: Option<ProjectEditCursor>,
    pub saved_revision: Option<db::AssetRevisionId>,
    pub dirty: bool,
    pub author_fingerprint: db::BlobId,
    pub lease: MaterialPreviewLease,
}
impl MaterialDefinitionBaseline {
    fn matches_source(&self, key: &AuthorMaterialSourceKey) -> bool {
        key.project == self.version.project
            && key.asset == self.version.asset
            && key.project_revision == self.version.project_revision
            && key.author_revision == self.version.author_revision
            && key.author_cursor == self.author_cursor
            && key.saved_revision == self.saved_revision
            && key.dirty == self.dirty
            && key.author_fingerprint == self.author_fingerprint
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialTextureOption {
    /// Exact authorized reference; None pin means floating author/current source.
    pub reference: AssetRef,
    pub label: String,
}
pub struct MaterialDefinitionInspectorFrame<'a> {
    pub base: MaterialInspectorFrame<'a>,
    pub baseline: Option<&'a MaterialDefinitionBaseline>,
    /// Optional rendering proof; unavailable pixels never prevent author editing.
    pub source: Option<&'a Arc<AuthorMaterialResourceSnapshot>>,
    pub textures: &'a [MaterialTextureOption],
    pub options_generation: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDefinitionApplyRequest {
    pub baseline: MaterialDefinitionBaseline,
    pub target: SemanticRef,
    pub definition: MaterialDefinitionEdit,
    /// Frozen at Draft Begin, never replaced by a later dependency proof.
    pub source_key: Option<AuthorMaterialSourceKey>,
    pub options_generation: u64,
}
fn failure(message: impl ToString) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "material definition form",
        message.to_string(),
    )
}
impl MaterialDefinitionApplyRequest {
    pub fn semantic_request(
        &self,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectSessionPortError> {
        if self.target != ThreeDResourceAdapter::material_root_ref(self.baseline.version.asset)
            || self
                .source_key
                .as_ref()
                .is_some_and(|key| !self.baseline.matches_source(key))
        {
            return Err(failure("material definition baseline/source mismatch"));
        }
        self.definition
            .semantic_request(
                self.baseline.version.asset,
                self.baseline.version.author_revision,
                request_id,
            )
            .map_err(failure)
    }
    pub async fn prepare(
        &self,
        port: &dyn ProjectSessionPort,
        request_id: SemanticRequestId,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        let check = || {
            if port.author_cursor()? != self.baseline.author_cursor {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "material definition form",
                    "material author cursor changed",
                ));
            }
            Ok(())
        };
        check()?;
        let version = self.baseline.version;
        let plan = ThreeDResourceAdapter::prepare_material_action(
            port,
            version.project,
            version.asset,
            version.project_revision,
            self.semantic_request(request_id)?,
            label,
            context.clone(),
        )
        .await?;
        check()?;
        let author = port
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: version.project,
                    asset: version.asset,
                    expected_project_revision: version.project_revision,
                    max_bytes: context
                        .byte_budget
                        .unwrap_or(MAX_DESCRIPTOR_BYTES as u64)
                        .min(MAX_DESCRIPTOR_BYTES as u64),
                },
                context,
            )
            .await?;
        if author.project != version.project
            || author.asset != version.asset
            || author.project_revision != version.project_revision
            || author.document.revision != version.author_revision
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "material definition form",
                "material author root changed during preparation",
            ));
        }
        check()?;
        Ok(plan)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialDefinitionInspectorDecision {
    Updated,
    Cancelled,
    Rejected,
    Apply(Box<MaterialDefinitionApplyRequest>),
}

pub struct MaterialDefinitionInspector {
    status: WidgetId,
    container: WidgetId,
    rows: KeyedFieldRows<MaterialAuthorVersion>,
    key: Option<FieldRowKey<MaterialAuthorVersion>>,
    ids: BTreeMap<String, WidgetId>,
    retired: VecDeque<WidgetId>,
    baseline: Option<MaterialDefinitionBaseline>,
    accepted: Option<MaterialDefinitionEdit>,
    body: Option<cell_project::WeakProjectDocumentBytes>,
    source: Option<Weak<AuthorMaterialResourceSnapshot>>,
    source_key: Option<AuthorMaterialSourceKey>,
    draft_source_key: Option<AuthorMaterialSourceKey>,
    draft: Option<MaterialDefinitionEdit>,
    segment: Option<(String, MaterialDefinitionEdit)>,
    submitted: Option<MaterialDefinitionApplyRequest>,
    unknown: bool,
    awaiting_author: bool,
    textures: Vec<MaterialTextureOption>,
    options_generation: u64,
    widget_values: Option<(
        MaterialDefinitionEdit,
        Vec<MaterialTextureOption>,
        bool,
        bool,
        Option<String>,
    )>,
    writable: bool,
    blocked: bool,
    generation: u64,
    row_generation: u64,
    message: String,
    feedback: Option<String>,
}
impl MaterialDefinitionInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let required = |id| {
            output.id(id).ok_or_else(|| DeclarativeError::Build {
                tag: "MaterialDefinitionInspector".into(),
                message: format!("missing {id}"),
            })
        };
        let container = required("ma-author-rows")?;
        Ok(Self {
            status: required("ma-author-status")?,
            container,
            rows: KeyedFieldRows::new_stretched(container),
            key: None,
            ids: BTreeMap::new(),
            retired: VecDeque::new(),
            baseline: None,
            accepted: None,
            body: None,
            source: None,
            source_key: None,
            draft_source_key: None,
            draft: None,
            segment: None,
            submitted: None,
            unknown: false,
            awaiting_author: false,
            textures: vec![],
            options_generation: 0,
            widget_values: None,
            writable: false,
            blocked: true,
            generation: 0,
            row_generation: 0,
            message: String::new(),
            feedback: None,
        })
    }
    pub fn status_text(&self) -> &str {
        &self.message
    }
    /// A read can fail before any authoritative frame exists. Retire prior
    /// controls and display that error without fabricating an author baseline.
    pub fn show_read_error(
        &mut self,
        ui: &mut DeclarativeUi,
        error: &str,
    ) -> Result<(), DeclarativeError> {
        let message = format!("材质作者状态不可用：{error}");
        if self.baseline.is_none() && self.accepted.is_none() && self.message == message {
            return Ok(());
        }
        self.sync(ui, None)?;
        self.message = message;
        self.sync_widgets(ui);
        Ok(())
    }
    pub fn control_id(&self, id: &str) -> Option<WidgetId> {
        self.ids.get(id).copied()
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }
    pub fn preview_source_key(&self) -> Option<&AuthorMaterialSourceKey> {
        if self.submitted.is_some() {
            self.submitted.as_ref().and_then(|v| v.source_key.as_ref())
        } else if self.draft.is_some() {
            self.draft_source_key.as_ref()
        } else {
            self.source_key.as_ref()
        }
    }
    pub fn preview_candidate(&self) -> Option<MaterialPreviewCandidate> {
        if self.awaiting_author {
            return None;
        }
        let baseline = self.baseline.as_ref()?;
        let base = self.accepted.as_ref()?;
        let current = self
            .submitted
            .as_ref()
            .map(|r| &r.definition)
            .or(self.draft.as_ref())
            .unwrap_or(base);
        let nonbase = !form::same_nonbase(base, current);
        // Full metadata/new Texture Draft closure is a separate capability. Do
        // not apply even scalar portions of a mixed candidate to accepted texels.
        let (kind, parameters) = if nonbase {
            (MaterialPreviewSourceKind::Author, base.base)
        } else if self.submitted.is_some() {
            (MaterialPreviewSourceKind::Submitted, current.base)
        } else if self.draft.is_some() {
            (MaterialPreviewSourceKind::Draft, current.base)
        } else {
            (MaterialPreviewSourceKind::Author, base.base)
        };
        Some(MaterialPreviewCandidate {
            version: baseline.version,
            saved_revision: baseline.saved_revision,
            kind,
            generation: self.generation,
            parameters,
        })
    }
    /// Complete typed candidate for the dedicated Draft qualification pipeline.
    /// The Host must retain the Begin keys/owners and qualify dependencies; this
    /// getter neither upgrades a missing SourceKey nor claims pixel readiness.
    pub fn definition_preview_candidate(
        &self,
    ) -> Option<crate::material_overlay::MaterialDefinitionPreviewCandidate> {
        if self.awaiting_author {
            return None;
        }
        let baseline = self.baseline.as_ref()?;
        let base = self.accepted.as_ref()?;
        let (baseline, definition, kind, source_key, options_generation) =
            if let Some(request) = &self.submitted {
                (
                    &request.baseline,
                    &request.definition,
                    MaterialPreviewSourceKind::Submitted,
                    request.source_key.clone(),
                    request.options_generation,
                )
            } else if let Some(draft) = &self.draft {
                (
                    baseline,
                    draft,
                    MaterialPreviewSourceKind::Draft,
                    self.draft_source_key.clone(),
                    self.options_generation,
                )
            } else {
                (
                    baseline,
                    base,
                    MaterialPreviewSourceKind::Author,
                    self.source_key.clone(),
                    self.options_generation,
                )
            };
        Some(
            crate::material_overlay::MaterialDefinitionPreviewCandidate {
                baseline: baseline.clone(),
                definition: definition.clone(),
                source_key,
                options_generation,
                generation: self.generation,
                kind,
            },
        )
    }
    pub fn cancel_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted.is_some() {
            return false;
        }
        let changed = self.draft.take().is_some() || self.segment.is_some();
        self.segment = None;
        self.draft_source_key = None;
        if changed {
            self.generation = self.generation.wrapping_add(1);
            self.feedback = None;
            for (key, id) in &self.ids {
                if form::is_number(key) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(*id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::InputNumber>()
                                .unwrap()
                                .cancel_edit();
                        });
                }
            }
            self.message = "已取消材质草稿".into();
            self.sync_widgets(ui);
        }
        changed
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: Option<MaterialDefinitionInspectorFrame<'_>>,
    ) -> Result<(), DeclarativeError> {
        let (mut baseline, mut accepted, mut body, mut source, mut source_key) =
            (None, None, None, None, None);
        let (mut writable, mut blocked) = (false, true);
        let mut textures = vec![];
        let mut options_generation = 0;
        let mut message = "请选择材质资源".to_owned();
        if let Some(frame) = frame {
            options_generation = frame.options_generation;
            if frame.textures.len() > 512
                || frame
                    .textures
                    .iter()
                    .any(|v| v.label.len() > 512 || v.label.chars().any(char::is_control))
            {
                message = "纹理选项超过预算，请缩小选择范围".into();
            } else if let Some(error) = frame.base.error {
                message = format!("材质作者状态不可用：{error}");
            } else if let (Some(a), Some(b)) = (frame.base.author, frame.baseline) {
                let v = b.version;
                if a.project != v.project
                    || a.asset != v.asset
                    || a.project_revision != v.project_revision
                    || a.document.revision != v.author_revision
                    || a.saved_revision != b.saved_revision
                    || a.document.dirty != b.dirty
                    || a.document.domain != "cell.resource3d"
                    || frame.base.project != v.project
                    || frame.base.asset != v.asset
                    || frame.base.project_revision != v.project_revision
                {
                    message = "材质作者基线不匹配，请重新读取".into();
                } else {
                    let weak = a.document.bytes.downgrade();
                    let cached = self
                        .accepted
                        .as_ref()
                        .filter(|_| {
                            self.baseline.as_ref() == Some(b)
                                && self
                                    .body
                                    .as_ref()
                                    .and_then(|old| old.upgrade())
                                    .is_some_and(|old| old.ptr_eq(&a.document.bytes))
                        })
                        .cloned();
                    let parsed = cached.map(Ok).unwrap_or_else(|| {
                        let doc =
                            AssetDocument::decode(&a.document.bytes).map_err(|e| e.to_string())?;
                        let AssetData::Material(material) = doc.data else {
                            return Err("目标不是材质".into());
                        };
                        MaterialDefinitionEdit::from_material(&material).map_err(|e| e.to_string())
                    });
                    match parsed {
                        Ok(edit) => {
                            baseline = Some(b.clone());
                            accepted = Some(edit);
                            body = Some(weak);
                            writable = frame.base.writable;
                            blocked = frame.base.pending;
                            textures = frame.textures.to_vec();
                            if let Some(proof) =
                                frame.source.filter(|proof| b.matches_source(proof.key()))
                            {
                                source = Some(Arc::downgrade(proof));
                                source_key = Some(proof.key().clone());
                            }
                            message = if blocked {
                                "正在等待材质操作回执"
                            } else if !writable {
                                "只读材质"
                            } else if source_key.is_none() {
                                "材质可编辑；纹理预览暂不可用"
                            } else {
                                "当前作者材质；修改后应用一次确认"
                            }
                            .into();
                        }
                        Err(error) => message = error,
                    }
                }
            } else {
                message = "正在读取材质作者基线…".into();
            }
        }
        let changed = self.baseline != baseline
            || self.accepted != accepted
            || self.writable != writable
            || self.options_generation != options_generation
            || self.textures != textures;
        let source_changed = self.source_key != source_key
            || match (&self.source, &source) {
                (Some(a), Some(b)) => !a.ptr_eq(b),
                (None, None) => false,
                _ => true,
            };
        if changed {
            self.widget_values = None;
            self.draft = None;
            self.segment = None;
            self.draft_source_key = None;
            let same_scope = self
                .baseline
                .as_ref()
                .zip(baseline.as_ref())
                .is_some_and(|(a, b)| {
                    a.version.project == b.version.project
                        && a.version.asset == b.version.asset
                        && a.lease == b.lease
                });
            if !same_scope {
                self.submitted = None;
                self.unknown = false;
            }
            self.awaiting_author = false;
            if self.submitted.is_none() {
                self.feedback = None;
            }
            self.row_generation = self.row_generation.wrapping_add(1);
            self.generation = self.generation.wrapping_add(1);
        } else if (source_changed
            && !(self.draft.is_some()
                && self.source.is_none()
                && source.is_some()
                && self.draft_source_key.is_none()))
            || (!self.blocked && blocked)
        {
            // Initial pixels becoming available do not invalidate an author Draft
            // begun without them. Its frozen preview key stays None; this cannot
            // grant that Draft a later dependency qualification.
            // A changing dependency proof retires only unsubmitted Drafts. Host
            // continues consuming an already submitted command's actual outcome.
            self.draft = None;
            self.segment = None;
            self.draft_source_key = None;
            self.generation = self.generation.wrapping_add(1);
        }
        self.baseline = baseline;
        self.accepted = accepted;
        self.body = body;
        self.source = source;
        self.source_key = source_key;
        self.writable = writable;
        self.blocked = blocked || self.awaiting_author;
        self.textures = textures;
        self.options_generation = options_generation;
        let key = self.baseline.as_ref().map(|b| {
            FieldRowKey::new(
                self.container,
                [b.version],
                "material.definition",
                format!("full-{}", self.row_generation),
            )
        });
        let theme = ui.theme();
        if let Err(error) = self.rows.reconcile(
            ui.runtime_mut().scene_mut(),
            &key.iter().cloned().collect::<Vec<_>>(),
            |_| form::PARSED.with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)),
        ) {
            self.blocked = true;
            self.message = "材质表单安装失败，作者输入已禁用".into();
            for (_, id) in std::mem::take(&mut self.ids) {
                self.retired.push_back(id);
                if self.retired.len() > 256 {
                    self.retired.pop_front();
                }
            }
            self.sync_widgets(ui);
            return Err(error);
        }
        self.key = key;
        let old = std::mem::take(&mut self.ids);
        if let Some(key) = &self.key
            && let Some(row) = self.rows.row(key)
        {
            for key in form::control_names() {
                if let Some(id) = row.id(&key) {
                    self.ids.insert(key, id);
                }
            }
        }
        for id in old
            .values()
            .filter(|id| !self.ids.values().any(|current| current == *id))
        {
            self.retired.push_back(*id);
            if self.retired.len() > 256 {
                self.retired.pop_front();
            }
        }
        self.message = if self.submitted.is_some() {
            self.feedback
                .clone()
                .unwrap_or_else(|| "正在确认完整材质".into())
        } else if let Some(feedback) = &self.feedback {
            feedback.clone()
        } else if self.draft.is_some() {
            self.draft_message()
        } else {
            message
        };
        self.sync_widgets(ui);
        Ok(())
    }
    fn draft_message(&self) -> String {
        if self
            .accepted
            .as_ref()
            .zip(self.draft.as_ref())
            .is_some_and(|(a, b)| !form::same_nonbase(a, b))
        {
            "完整材质草稿尚未确认；预览来源与可用效果见视口说明".into()
        } else {
            "基础参数草稿即时预览；应用或取消".into()
        }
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
        let Some(base) = &self.accepted else {
            return;
        };
        let current = self
            .submitted
            .as_ref()
            .map(|r| &r.definition)
            .or(self.draft.as_ref())
            .unwrap_or(base);
        let enabled = self.writable && !self.blocked && self.submitted.is_none();
        let values = (
            current.clone(),
            self.textures.clone(),
            enabled,
            self.draft.is_some(),
            self.segment.as_ref().map(|s| s.0.clone()),
        );
        if self.widget_values.as_ref() == Some(&values) {
            return;
        }
        self.widget_values = Some(values);
        form::sync_widgets(
            ui,
            self.container,
            &self.ids,
            current,
            &self.textures,
            enabled,
            self.draft.is_some(),
            self.segment.as_ref().map(|s| s.0.as_str()),
        );
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<MaterialDefinitionInspectorDecision> {
        use MaterialDefinitionInspectorDecision as Decision;
        let key = self
            .ids
            .iter()
            .find(|(_, id)| **id == action.source)
            .map(|(key, _)| key.clone());
        let Some(key) = key else {
            return self
                .retired
                .contains(&action.source)
                .then_some(Decision::Rejected);
        };
        if form::is_select(&key)
            && (action.kind != UiActionKind::SelectionChanged
                || !matches!(
                    &action.value,
                    UiActionValue::Selection {
                        key: Some(eui::UiSelectionKey::Text(_)),
                        ..
                    }
                ))
        {
            return None;
        }
        // User input may have changed a Widget buffer even when validation leaves
        // the Draft value unchanged. Only idle frame sync may use the value cache.
        self.widget_values = None;
        if !self.writable || self.blocked || self.submitted.is_some() {
            self.message = "材质只读或等待确认，输入已拒绝".into();
            self.sync_widgets(ui);
            return Some(Decision::Rejected);
        }
        let baseline = self.baseline.as_ref()?.clone();
        let base = self.accepted.as_ref()?.clone();
        self.feedback = None;
        let decision = if key == "ma-author-cancel" && action.kind == UiActionKind::Activated {
            self.cancel_draft(ui);
            Decision::Cancelled
        } else if key == "ma-author-apply" && action.kind == UiActionKind::Activated {
            let invalid_input =
                self.ids
                    .iter()
                    .filter(|(key, _)| form::is_number(key))
                    .any(|(_, id)| {
                        ui.runtime()
                            .scene()
                            .with_widget(*id, |w| {
                                w.as_any()
                                    .downcast_ref::<eui::InputNumber>()
                                    .is_some_and(|n| n.error().is_some())
                            })
                            .unwrap_or(true)
                    });
            if self.segment.is_some() || invalid_input {
                self.message = "请先完成或修正当前数值输入".into();
                Decision::Rejected
            } else {
                let request = MaterialDefinitionApplyRequest {
                    baseline,
                    target: ThreeDResourceAdapter::material_root_ref(
                        self.baseline.as_ref()?.version.asset,
                    ),
                    definition: self.draft.clone().unwrap_or(base),
                    source_key: if self.draft.is_some() {
                        self.draft_source_key.clone()
                    } else {
                        self.source_key.clone()
                    },
                    options_generation: self.options_generation,
                };
                if form::validate(&request.definition).is_err() {
                    self.message = "完整材质参数无效".into();
                    Decision::Rejected
                } else {
                    self.submitted = Some(request.clone());
                    self.draft = None;
                    self.generation = self.generation.wrapping_add(1);
                    self.message = "正在确认完整材质".into();
                    Decision::Apply(Box::new(request))
                }
            }
        } else {
            let prior = self.draft.clone().unwrap_or(base);
            if action.kind == UiActionKind::EditStarted && form::is_number(&key) {
                if self.segment.is_some() || !form::number_enabled(&prior, &key) {
                    Decision::Rejected
                } else {
                    if self.draft.is_none() {
                        self.draft_source_key = self.source_key.clone();
                    }
                    self.draft = Some(prior.clone());
                    self.segment = Some((key, prior));
                    Decision::Updated
                }
            } else if action.kind == UiActionKind::EditCancelled && form::is_number(&key) {
                if self
                    .segment
                    .as_ref()
                    .is_some_and(|(field, _)| field == &key)
                {
                    let (_, prior) = self.segment.take().unwrap();
                    self.draft = Some(prior);
                    self.generation = self.generation.wrapping_add(1);
                    Decision::Updated
                } else {
                    Decision::Rejected
                }
            } else {
                let numeric = form::is_number(&key);
                if (!numeric && self.segment.is_some())
                    || (numeric
                        && !self
                            .segment
                            .as_ref()
                            .is_some_and(|(field, _)| field == &key))
                {
                    Decision::Rejected
                } else {
                    let mut candidate = prior;
                    match form::edit(&mut candidate, &key, action, &self.textures)
                        .and_then(|_| form::validate(&candidate))
                    {
                        Ok(()) => {
                            if self.draft.is_none() {
                                self.draft_source_key = self.source_key.clone();
                            }
                            self.draft = Some(candidate);
                            if action.kind == UiActionKind::EditConfirmed {
                                self.segment = None;
                            }
                            self.generation = self.generation.wrapping_add(1);
                            self.message = self.draft_message();
                            Decision::Updated
                        }
                        Err(()) => {
                            self.message = "材质输入无效，保留上次合法草稿".into();
                            Decision::Rejected
                        }
                    }
                }
            }
        };
        if decision == Decision::Rejected {
            self.feedback = Some(self.message.clone());
        }
        self.sync_widgets(ui);
        Some(decision)
    }
    /// Host must still consume a late Applied in its original Project even when
    /// this visible form has moved and returns false.
    pub fn complete(
        &mut self,
        baseline: &MaterialDefinitionBaseline,
        result: MaterialSubmissionResult,
    ) -> bool {
        if self.submitted.as_ref().map(|request| &request.baseline) != Some(baseline) {
            return false;
        }
        if let MaterialSubmissionResult::Unknown(error) = &result {
            self.unknown = true;
            self.message = format!("材质确认结果未知，等待原会话核实；请勿重试：{error}");
            self.feedback = Some(self.message.clone());
            return true;
        }
        let request = self.submitted.take().unwrap();
        self.unknown = false;
        self.generation = self.generation.wrapping_add(1);
        if self.baseline.as_ref() != Some(baseline) {
            self.feedback = None;
            self.message = "原材质操作已有确定结果；当前作者基线已改变".into();
            return false;
        }
        self.message = match result {
            MaterialSubmissionResult::Applied => {
                self.awaiting_author = true;
                "已确认完整材质，等待作者快照更新".into()
            }
            MaterialSubmissionResult::NoChange => "材质未改变".into(),
            MaterialSubmissionResult::Rejected(error) => {
                self.draft = Some(request.definition);
                self.draft_source_key = request.source_key;
                format!("材质未被接受：{error}")
            }
            MaterialSubmissionResult::Unknown(_) => unreachable!(),
        };
        self.feedback = Some(self.message.clone());
        true
    }
}
