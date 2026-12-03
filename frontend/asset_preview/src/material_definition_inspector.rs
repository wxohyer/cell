//! 可丢弃的完整材质表单；已接受正文与历史归 Project。
use super::{MaterialAuthorVersion, MaterialInspectorFrame, MaterialSubmissionResult};
use crate::material_overlay::{
    MaterialPreviewCandidate, MaterialPreviewLease, MaterialPreviewSourceKind,
};
use cell_3d::asset::*;
use cell_project::{
    ProjectEditCursor, ProjectPreparedCommand, ProjectSessionErrorCode, ProjectSessionPort,
    ProjectSessionPortError,
};
use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticRequestId};
use db::{AssetId, ProjectId};
use editor_ui_shared::inspector::InspectorChange;
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, WidgetId,
    widgets::action::UiColorSource,
};
use scene_editor::{
    AuthorMaterialResourceSnapshot, AuthorMaterialSourceKey, MaterialDefinitionEdit,
    ThreeDResourceAdapter,
};
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};
#[path = "material_definition_form.rs"]
mod form;
#[path = "material_definition_rows.rs"]
mod rows;
#[cfg(test)]
#[path = "material_definition_inspector_tests.rs"]
mod tests;

pub const DEFINITION_INSPECTOR_TEMPLATE: &str = eui_components::inspector_panel_xml!(
    "material",
    "材质属性",
    "ma-author",
    "ma-author",
    "PBR 材质与纹理",
    include_str!("../ui/material_inspector_groups.eui.xml"),
);

/// Host 在同一次作者读取完成时冻结的元数据。
/// 指纹在那里只计算一次，表单同步不能逐帧重算。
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
/// Host 授权的纹理引用及显示标签，供完整材质表单选择。
pub struct MaterialTextureOption {
    /// 精确授权引用；pin 为 None 表示浮动作者/当前来源。
    pub reference: AssetRef,
    pub label: String,
}
/// 完整材质表单的授权正文、冻结基线、可选预览 proof 和纹理选项帧。
pub struct MaterialDefinitionInspectorFrame<'a> {
    pub base: MaterialInspectorFrame<'a>,
    pub baseline: Option<&'a MaterialDefinitionBaseline>,
    /// 可选渲染 proof；像素不可用不阻止作者编辑。
    pub source: Option<&'a Arc<AuthorMaterialResourceSnapshot>>,
    pub textures: &'a [MaterialTextureOption],
    pub options_generation: u64,
}
#[derive(Clone, Debug, PartialEq)]
/// 包含原基线、完整材质定义、来源键及选项代际的一次作者确认。
pub struct MaterialDefinitionApplyRequest {
    pub baseline: MaterialDefinitionBaseline,
    pub target: SemanticRef,
    pub definition: MaterialDefinitionEdit,
    /// 在 Draft Begin 冻结，不能替换成后来到达的依赖 proof。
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaterialDefinitionInspectorWork {
    pub reads: usize,
    pub writes: usize,
    pub action_writes: usize,
    pub mounted: usize,
    pub unmounted: usize,
    pub reconciled_groups: usize,
}

// 普通作者修订更新行值。租约失效或纹理选项目录改变时重新核对挂载结构。
#[derive(Clone, Copy, PartialEq, Eq)]
struct MountScope {
    subject: Option<rows::Subject>,
    generation: u64,
    options: u64,
}

fn subject(baseline: &MaterialDefinitionBaseline) -> rows::Subject {
    (
        baseline.version.project,
        baseline.version.asset,
        baseline.lease.session_generation,
        baseline.lease.view_generation,
    )
}

struct EditSegment {
    field: String,
    prior: MaterialDefinitionEdit,
    color_source: Option<UiColorSource>,
}

/// 完整材质属性面板，保留稳定控件和本地 Draft，交由 Host 执行正式命令。
pub struct MaterialDefinitionInspector {
    status: WidgetId,
    rows: rows::Rows,
    visible: bool,
    active_material: Option<rows::Subject>,
    mounted_scope: Option<MountScope>,
    baseline: Option<MaterialDefinitionBaseline>,
    accepted: Option<MaterialDefinitionEdit>,
    body: Option<cell_project::WeakProjectDocumentBytes>,
    source: Option<Weak<AuthorMaterialResourceSnapshot>>,
    source_key: Option<AuthorMaterialSourceKey>,
    draft_source_key: Option<AuthorMaterialSourceKey>,
    draft: Option<MaterialDefinitionEdit>,
    draft_fields: BTreeSet<String>,
    segment: Option<EditSegment>,
    submitted: Option<MaterialDefinitionApplyRequest>,
    unknown: bool,
    awaiting_author: bool,
    acknowledged: Option<MaterialDefinitionEdit>,
    textures: Vec<MaterialTextureOption>,
    options_generation: u64,
    texture_menu_generation: u64,
    writable: bool,
    blocked: bool,
    generation: u64,
    row_generation: u64,
    last_enabled: Option<bool>,
    invalid_inputs: BTreeSet<WidgetId>,
    reset_inputs: BTreeSet<WidgetId>,
    refresh_all: bool,
    affected: BTreeSet<String>,
    message: String,
    rendered_message: String,
    feedback: Option<String>,
    trace: bool,
    work: MaterialDefinitionInspectorWork,
}
impl MaterialDefinitionInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let required = |id| {
            output.id(id).ok_or_else(|| DeclarativeError::Build {
                tag: "MaterialDefinitionInspector".into(),
                message: format!("missing {id}"),
            })
        };
        Ok(Self {
            status: required("ma-author-status")?,
            rows: rows::Rows::new(output)?,
            visible: true,
            active_material: None,
            mounted_scope: None,
            baseline: None,
            accepted: None,
            body: None,
            source: None,
            source_key: None,
            draft_source_key: None,
            draft: None,
            draft_fields: BTreeSet::new(),
            segment: None,
            submitted: None,
            unknown: false,
            awaiting_author: false,
            acknowledged: None,
            textures: vec![],
            options_generation: 0,
            texture_menu_generation: 0,
            writable: false,
            blocked: true,
            generation: 0,
            row_generation: 0,
            last_enabled: None,
            invalid_inputs: BTreeSet::new(),
            reset_inputs: BTreeSet::new(),
            refresh_all: false,
            affected: BTreeSet::new(),
            message: String::new(),
            rendered_message: String::new(),
            feedback: None,
            trace: cfg!(not(target_arch = "wasm32"))
                && std::env::var_os("CELL_INSPECTOR_TRACE").as_deref()
                    == Some(std::ffi::OsStr::new("1")),
            work: MaterialDefinitionInspectorWork::default(),
        })
    }
    pub fn status_text(&self) -> &str {
        &self.message
    }
    /// 可能在取得任何权威帧前读取失败；退役旧控件并显示错误，
    /// 不能伪造作者基线。
    pub fn show_read_error(
        &mut self,
        ui: &mut DeclarativeUi,
        error: &str,
    ) -> Result<(), DeclarativeError> {
        let message = format!("材质作者状态不可用：{error}");
        if self.baseline.is_none() && self.accepted.is_none() && self.message == message {
            return Ok(());
        }
        self.awaiting_author = false;
        self.sync(ui, None)?;
        self.message = message;
        self.sync_widgets(ui, "read-error", None)?;
        Ok(())
    }
    pub fn control_id(&self, id: &str) -> Option<WidgetId> {
        self.rows.control_id(id)
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }
    pub fn work(&self) -> MaterialDefinitionInspectorWork {
        self.work
    }
    /// Hidden tabs keep the authorized preview, but do not mount or project field rows.
    /// The Host calls sync after updating ownership.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
    /// Retains disabled rows during a short wait for the same accepted material's author frame.
    /// Switching the active target or lease still retires the previous input sources.
    pub fn bind_active_material(
        &mut self,
        active: Option<(ProjectId, AssetId, MaterialPreviewLease)>,
    ) {
        self.active_material = active.map(|(project, asset, lease)| {
            (
                project,
                asset,
                lease.session_generation,
                lease.view_generation,
            )
        });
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
        // 完整元数据/新纹理 Draft 闭包属于独立能力。
        // 混合候选即使只有标量部分，也不能套用到已接受旧像素上。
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
    /// 供独立 Draft 资格管道使用的完整类型化候选。
    /// Host 须保留 Begin 键/owner 并校验依赖；此 getter 不补齐缺失 SourceKey，也不声称像素就绪。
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
        self.clear_draft_source();
        if changed {
            self.generation = self.generation.wrapping_add(1);
            self.feedback = None;
            self.message = "已取消材质草稿".into();
            self.sync_widgets(ui, "cancel", None)
                .expect("material rows remain mounted");
        }
        changed
    }

    fn clear_draft_source(&mut self) {
        self.affected.append(&mut self.draft_fields);
        self.reset_inputs.append(&mut self.invalid_inputs);
        if let Some(EditSegment { field: key, .. }) = self.segment.take() {
            if let Some(control) = self.rows.fields.get(&key) {
                self.reset_inputs.insert(control.id);
            }
            self.affected.insert(key);
        }
        self.draft_source_key = None;
    }

    fn restore_segment(&mut self) {
        if let Some(EditSegment { field, prior, .. }) = self.segment.take() {
            let color = self
                .rows
                .fields
                .get(&field)
                .is_some_and(|control| matches!(control.kind, rows::Kind::Color(_)));
            self.draft = Some(prior);
            self.affected.insert(field);
            self.generation = self.generation.wrapping_add(1);
            self.feedback = None;
            self.message = self.draft_message();
            if color {
                self.discard_unchanged_color_draft();
            }
        }
    }

    fn discard_unchanged_color_draft(&mut self) {
        if self.draft.as_ref() == self.accepted.as_ref() {
            self.draft = None;
            self.draft_fields.clear();
            self.draft_source_key = None;
            self.message = "材质颜色未改变".into();
        }
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        frame: Option<MaterialDefinitionInspectorFrame<'_>>,
    ) -> Result<(), DeclarativeError> {
        if !self.visible {
            self.restore_segment();
        }
        if self.awaiting_author
            && self.visible
            && self.active_material.is_some()
            && self.baseline.as_ref().map(subject) == self.active_material
            && frame.as_ref().is_none_or(|frame| {
                frame.base.error.is_none()
                    && frame.base.author.is_none()
                    && Some((frame.base.project, frame.base.asset))
                        == self
                            .baseline
                            .as_ref()
                            .map(|b| (b.version.project, b.version.asset))
            })
        {
            return self.sync_widgets(ui, "awaiting-author", None);
        }
        let (mut baseline, mut accepted, mut body, mut source, mut source_key) =
            (None, None, None, None, None);
        let mut reuse_accepted = false;
        let (mut writable, mut blocked) = (false, true);
        let mut textures = &[][..];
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
                    reuse_accepted = self.accepted.is_some()
                        && self
                            .baseline
                            .as_ref()
                            .is_some_and(|old| subject(old) == subject(b))
                        && self
                            .body
                            .as_ref()
                            .and_then(|old| old.upgrade())
                            .is_some_and(|old| old.ptr_eq(&a.document.bytes));
                    let parsed = if reuse_accepted {
                        Ok(None)
                    } else {
                        (|| {
                            let doc = AssetDocument::decode(&a.document.bytes)
                                .map_err(|e| e.to_string())?;
                            let AssetData::Material(material) = doc.data else {
                                return Err("目标不是材质".into());
                            };
                            MaterialDefinitionEdit::from_material(&material)
                                .map(Some)
                                .map_err(|e| e.to_string())
                        })()
                    };
                    match parsed {
                        Ok(edit) => {
                            baseline = Some(b.clone());
                            accepted = edit;
                            body = Some(weak);
                            writable = frame.base.writable;
                            blocked = frame.base.pending;
                            textures = frame.textures;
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
        let same_scope = self.baseline.as_ref().map(subject) == baseline.as_ref().map(subject);
        let texture_menu_changed = self.textures != textures;
        let options_changed = self.options_generation != options_generation || texture_menu_changed;
        let baseline_changed =
            self.baseline != baseline || (!reuse_accepted && self.accepted != accepted);
        let source_changed = self.source_key != source_key
            || match (&self.source, &source) {
                (Some(a), Some(b)) => !a.ptr_eq(b),
                (None, None) => false,
                _ => true,
            };
        let authority_changed = baseline_changed || self.writable != writable || options_changed;
        if authority_changed {
            let had_draft = self.draft.take().is_some() || self.segment.is_some();
            self.clear_draft_source();
            if !same_scope {
                self.submitted = None;
                self.unknown = false;
            }
            if baseline_changed || !same_scope {
                let previous = self.acknowledged.take();
                self.awaiting_author = false;
                if !reuse_accepted
                    && previous.as_ref().or(self.accepted.as_ref()) != accepted.as_ref()
                {
                    self.refresh_all = true;
                }
            }
            if self.submitted.is_none() && !self.awaiting_author {
                self.feedback = None;
            }
            if had_draft {
                // Queued actions from the previous draft must not start one against the new baseline.
                self.row_generation = self.row_generation.wrapping_add(1);
            }
            self.generation = self.generation.wrapping_add(1);
        } else if (source_changed
            && !(self.draft.is_some()
                && self.source.is_none()
                && source.is_some()
                && self.draft_source_key.is_none()))
            || (!self.blocked && blocked)
        {
            // A delayed proof cannot add pixel privileges to an existing draft.
            self.draft = None;
            self.clear_draft_source();
            self.generation = self.generation.wrapping_add(1);
        }
        self.baseline = baseline;
        if !reuse_accepted {
            self.accepted = accepted;
        }
        self.body = body;
        self.source = source;
        self.source_key = source_key;
        self.writable = writable;
        self.blocked = blocked || self.awaiting_author;
        if texture_menu_changed {
            self.textures = textures.to_vec();
            self.texture_menu_generation = self.texture_menu_generation.wrapping_add(1);
        }
        self.options_generation = options_generation;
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
        self.sync_widgets(ui, "frame", None)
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
    fn sync_widgets(
        &mut self,
        ui: &mut DeclarativeUi,
        reason: &str,
        restore: Option<(&str, bool)>,
    ) -> Result<(), DeclarativeError> {
        if self.rendered_message != self.message {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.status, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(self.message.clone());
                });
            self.rendered_message.clone_from(&self.message);
        }
        let scope = MountScope {
            subject: self.baseline.as_ref().filter(|_| self.visible).map(subject),
            generation: self.row_generation,
            options: self.texture_menu_generation,
        };
        let changes = if self.mounted_scope != Some(scope) {
            let changes =
                self.rows
                    .reconcile(ui, scope.subject, scope.generation, scope.options)?;
            self.mounted_scope = Some(scope);
            changes
        } else {
            rows::MountChanges::default()
        };
        let mounted = changes.mounted.len();
        if changes.unmounted != 0 {
            self.invalid_inputs
                .retain(|id| self.rows.field_for_widget(*id).is_some());
        }
        let mut written = self.trace.then(BTreeSet::new);
        self.affected.extend(changes.mounted);
        let mut work = MaterialDefinitionInspectorWork {
            mounted,
            unmounted: changes.unmounted,
            reconciled_groups: changes.groups,
            ..Default::default()
        };
        if let Some(base) = self.accepted.as_ref().filter(|_| scope.subject.is_some()) {
            let enabled = self.writable;
            let refresh_all = self.refresh_all || self.last_enabled != Some(enabled);
            let values = || rows::Values {
                // 接受回执到达后，原候选继续回显，直到同一会话的作者帧接手。
                edit: self
                    .submitted
                    .as_ref()
                    .map(|request| &request.definition)
                    .or(self.acknowledged.as_ref())
                    .or(self.draft.as_ref())
                    .unwrap_or(base),
                textures: &self.textures,
                enabled,
                segment: self.segment.as_ref().map(|segment| segment.field.as_str()),
            };
            let fields = std::mem::take(&mut self.affected)
                .into_iter()
                .collect::<Vec<_>>();
            let scene = ui.runtime_mut().scene_mut();
            for id in std::mem::take(&mut self.reset_inputs) {
                if let Some(field) = self.rows.field_for_widget(id)
                    && scene
                        .with_widget_mut_preserving_structure(id, |widget| {
                            if let Some(number) =
                                widget.as_any_mut().downcast_mut::<eui::InputNumber>()
                            {
                                number.cancel_edit();
                            } else {
                                let picker = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::ColorPicker>()
                                    .unwrap();
                                picker.cancel_edit();
                                picker.retire_edit_candidate();
                                picker.set_open(false);
                            }
                        })
                        .is_some()
                {
                    work.writes += 1;
                    if let Some(written) = &mut written {
                        written.insert(field.to_owned());
                    }
                }
            }
            if refresh_all || !fields.is_empty() {
                let change = if refresh_all {
                    InspectorChange::AllVisible
                } else {
                    InspectorChange::Fields(&fields)
                };
                let (reads, writes) = self.rows.project(scene, values(), change, &mut written);
                work.reads += reads;
                work.writes += writes;
            }
            if let Some((field, reset_input)) = restore {
                let (reads, writes) = self.rows.restore(scene, values(), field, reset_input);
                work.reads += reads;
                work.writes += writes;
                if writes != 0
                    && let Some(written) = &mut written
                {
                    written.insert(field.into());
                }
            }
            work.action_writes = self.rows.set_actions(
                scene,
                enabled && !self.blocked && !self.awaiting_author && self.submitted.is_none(),
                self.draft.is_some(),
            );
            self.last_enabled = Some(enabled);
        } else {
            self.affected.clear();
            self.reset_inputs.clear();
            self.last_enabled = None;
        }
        self.refresh_all = false;
        self.work.reads += work.reads;
        self.work.writes += work.writes;
        self.work.action_writes += work.action_writes;
        self.work.mounted += work.mounted;
        self.work.unmounted += work.unmounted;
        self.work.reconciled_groups += work.reconciled_groups;
        if self.trace && (work != MaterialDefinitionInspectorWork::default() || reason != "frame") {
            let written: Vec<_> = written.unwrap_or_default().into_iter().collect();
            eprintln!(
                "material_inspector projection cause={reason} visible_rows={} reads={} writes={} action_writes={} mounted={} unmounted={} reconciled_groups={} written={written:?}",
                self.rows.fields.len(),
                work.reads,
                work.writes,
                work.action_writes,
                work.mounted,
                work.unmounted,
                work.reconciled_groups,
            );
        }
        Ok(())
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<MaterialDefinitionInspectorDecision> {
        use MaterialDefinitionInspectorDecision as Decision;
        if let Some(toggled) = self.rows.toggle(
            ui.runtime_mut().scene_mut(),
            action,
            self.visible && self.baseline.is_some(),
        ) {
            if !toggled {
                return Some(Decision::Rejected);
            }
            if self
                .segment
                .as_ref()
                .is_some_and(|segment| !self.rows.segment_visible(&segment.field))
            {
                self.restore_segment();
            }
            self.mounted_scope = None;
            self.sync_widgets(ui, "group", None)
                .expect("material groups must reconcile");
            return Some(Decision::Updated);
        }
        let Some(key) = self.rows.field_for_widget(action.source).map(str::to_owned) else {
            return self
                .rows
                .retired
                .contains(&action.source)
                .then_some(Decision::Rejected);
        };
        let kind = self.rows.fields.get(&key).map(|control| control.kind);
        let numeric = kind == Some(rows::Kind::Number);
        let select = kind == Some(rows::Kind::Select);
        let color = match kind {
            Some(rows::Kind::Color(color)) => Some(color),
            _ => None,
        };
        let continuous = numeric || color.is_some();
        if color.is_some()
            && !matches!(
                action.kind,
                UiActionKind::Opened
                    | UiActionKind::Closed
                    | UiActionKind::EditStarted
                    | UiActionKind::ValueChanged
                    | UiActionKind::EditConfirmed
                    | UiActionKind::EditCancelled
            )
        {
            return None;
        }
        let selection = action.kind == UiActionKind::SelectionChanged
            && matches!(
                &action.value,
                UiActionValue::Selection {
                    key: Some(eui::UiSelectionKey::Text(_)),
                    ..
                }
            );
        if !self.visible
            || !self.writable
            || self.blocked
            || self.awaiting_author
            || self.submitted.is_some()
        {
            if select && !selection && action.kind != UiActionKind::Opened {
                return None;
            }
            // Temporary submission state gates the action, while enabled styling remains
            // tied to actual field permissions. Restore only the input that attempted a change.
            let restore = kind
                .filter(|_| self.visible && self.writable)
                .map(|_| (key.as_str(), continuous || select));
            self.invalid_inputs.remove(&action.source);
            self.sync_widgets(ui, "blocked", restore)
                .expect("material rows remain mounted");
            return Some(Decision::Rejected);
        }
        if select && !selection {
            return None;
        }
        if color.is_some() {
            match action.kind {
                UiActionKind::Opened => return None,
                UiActionKind::Closed => {
                    if self
                        .segment
                        .as_ref()
                        .is_some_and(|segment| segment.field == key)
                    {
                        self.restore_segment();
                        self.sync_widgets(ui, &key, None)
                            .expect("material rows remain mounted");
                        return Some(Decision::Updated);
                    }
                    return None;
                }
                _ => {}
            }
        }
        if numeric {
            let invalid = ui
                .runtime()
                .scene()
                .with_widget(action.source, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .unwrap()
                        .error()
                        .is_some()
                })
                .unwrap_or(true);
            if invalid {
                self.invalid_inputs.insert(action.source);
            } else {
                self.invalid_inputs.remove(&action.source);
            }
        }
        let baseline = self.baseline.as_ref()?.clone();
        let base = self.accepted.as_ref()?.clone();
        self.feedback = None;
        let decision = if key == rows::CANCEL && action.kind == UiActionKind::Activated {
            self.cancel_draft(ui);
            Decision::Cancelled
        } else if key == rows::APPLY && action.kind == UiActionKind::Activated {
            if self.segment.is_some() || !self.invalid_inputs.is_empty() {
                self.message = "请先完成或修正当前输入".into();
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
            if action.kind == UiActionKind::EditStarted && continuous {
                if self.segment.is_some() || (numeric && !form::number_enabled(&prior, &key)) {
                    Decision::Rejected
                } else {
                    if self.draft.is_none() {
                        self.draft_source_key = self.source_key.clone();
                    }
                    self.draft = Some(prior.clone());
                    self.segment = Some(EditSegment {
                        field: key.clone(),
                        prior,
                        color_source: None,
                    });
                    Decision::Updated
                }
            } else if action.kind == UiActionKind::EditCancelled && continuous {
                if self
                    .segment
                    .as_ref()
                    .is_some_and(|segment| segment.field == key)
                {
                    self.restore_segment();
                    Decision::Updated
                } else {
                    Decision::Rejected
                }
            } else {
                if (!continuous && self.segment.is_some())
                    || (continuous
                        && !self
                            .segment
                            .as_ref()
                            .is_some_and(|segment| segment.field == key))
                {
                    Decision::Rejected
                } else {
                    let mut candidate = prior;
                    let texture_role = key
                        .strip_suffix("-source")
                        .filter(|_| form::field(&key).is_some_and(|(_, field)| field == "source"));
                    let binding = |edit: &MaterialDefinitionEdit| {
                        form::field(&key).is_some_and(|(role, _)| {
                            edit.textures.iter().any(|binding| binding.usage == role)
                        })
                    };
                    let was_bound = texture_role.is_some() && binding(&candidate);
                    let edited = if let Some(color) = color {
                        let segment = self.segment.as_mut().expect("active color field lease");
                        match action.value {
                            UiActionValue::Color { rgba, source }
                                if matches!(
                                    action.kind,
                                    UiActionKind::ValueChanged | UiActionKind::EditConfirmed
                                ) =>
                            {
                                segment.color_source = source.or(segment.color_source);
                                color.edit_sample(
                                    &mut candidate,
                                    &segment.prior,
                                    rgba,
                                    segment.color_source,
                                );
                                Ok(())
                            }
                            _ => Err(()),
                        }
                    } else {
                        form::edit(&mut candidate, &key, action, &self.textures)
                    };
                    match edited.and_then(|_| form::validate(&candidate)) {
                        Ok(()) => {
                            if self.draft.is_none() {
                                self.draft_source_key = self.source_key.clone();
                            }
                            if let Some(role) = texture_role
                                && was_bound != binding(&candidate)
                            {
                                let dependency = format!("{role}-binding");
                                self.affected.insert(dependency.clone());
                                self.draft_fields.insert(dependency);
                            }
                            self.affected.insert(key.clone());
                            self.draft_fields.insert(key.clone());
                            self.draft = Some(candidate);
                            if action.kind == UiActionKind::EditConfirmed {
                                self.segment = None;
                                if color.is_some() {
                                    self.discard_unchanged_color_draft();
                                }
                            }
                            self.generation = self.generation.wrapping_add(1);
                            if self.draft.is_some() {
                                self.message = self.draft_message();
                            }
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
        let restore = (decision == Decision::Rejected && kind.is_some() && !numeric)
            .then_some((key.as_str(), color.is_some()));
        self.sync_widgets(ui, &key, restore)
            .expect("material rows remain mounted");
        Some(decision)
    }
    /// 即使当前表单已切换并返回 false，Host 仍须在原 Project 消费迟到 Applied。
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
            self.affected.append(&mut self.draft_fields);
            self.feedback = None;
            self.message = "原材质操作已有确定结果；当前作者基线已改变".into();
            return false;
        }
        self.message = match result {
            MaterialSubmissionResult::Applied => {
                self.awaiting_author = true;
                self.acknowledged = Some(request.definition);
                self.draft_fields.clear();
                "已确认完整材质，等待作者快照更新".into()
            }
            MaterialSubmissionResult::NoChange => {
                self.affected.append(&mut self.draft_fields);
                "材质未改变".into()
            }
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
