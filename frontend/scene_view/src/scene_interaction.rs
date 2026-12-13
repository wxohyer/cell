//! 每视口尚未发布的变换手势；作者权威仍归 ProjectSession。
use crate::parametric_gizmo::{
    CurveModalOp, CurveModalSolver, ParameterDraft, ParameterDrag, ParameterGeometry,
    ParameterHandle, ParameterIntent,
};
use crate::scene_gizmo::{
    Geometry, Handle, ModalTransform, MultiTransformContext, PivotMode, SnapConfig, Space, Tool,
    TransformDrag,
};
use crate::scene_helpers::GuideColors;
use cell_3d::{
    document::{SceneComponentId, SceneComponentKind, SceneEntityId, SceneTransform},
    parametric::{Curve, CurvePointId, HandleType, SplineType},
    projection::DrawIdentity,
};
use eui_components::{ImageViewportGestureAction, ViewportTransformAction};
use math::{Rect, Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, StaticCamera};
use scene_editor::SceneResourceSnapshot;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Blender 曲线编辑模式下的一次性编辑操作。
pub enum CurveEditOp {
    Subdivide,
    SetHandleType(HandleType),
    SetSplineType(SplineType),
    ToggleCyclic,
    SwitchDirection,
    Extrude,
    Duplicate,
    MakeSegment,
    DeleteVertices,
    DissolveVertices,
    ClearTilt,
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 一次 Scene 交互的完整项目、资产、项目修订、作者修订与实体身份。
pub struct Lease {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub revision: cell_project::ProjectRevision,
    pub author: u64,
    pub entity: SceneEntityId,
}
impl Lease {
    pub fn new(snapshot: &SceneResourceSnapshot, entity: SceneEntityId) -> Self {
        Self {
            project: snapshot.project,
            asset: snapshot.scene_asset,
            revision: snapshot.project_revision,
            author: snapshot.author_revision,
            entity,
        }
    }
}
/// 当前已呈现的交互基线，冻结来源、手柄几何、相机、视口及可选参数手柄。
struct Presented {
    lease: Lease,
    snapshot: Arc<SceneResourceSnapshot>,
    geometry: Geometry,
    multi: Option<MultiTransformContext>,
    bounds: Rect,
    scale: f32,
    camera: StaticCamera,
    parameter: Option<(SceneComponentId, ParameterGeometry)>,
}
/// 只读控制点观察的独立租约与几何，不赋予可写 Gizmo Owner 资格。
struct ReadonlyCurveView {
    lease: Lease,
    snapshot: Arc<SceneResourceSnapshot>,
    component: SceneComponentId,
    geometry: Option<ParameterGeometry>,
}
/// 一次变换拖动的纯求解器、手柄与临时候选，不持久化作者变换。
struct Drag {
    solver: TransformDrag,
    handle: Handle,
    value: Option<SceneTransform>,
    multi_values: Option<Vec<(SceneEntityId, SceneTransform)>>,
}
/// 对象模式下的模态变换状态（G/R/S），支持单对象与多对象同步预览和原子提交。
struct ObjectModalState {
    solver: ModalTransform,
    primary_value: Option<SceneTransform>,
    multi_values: Option<Vec<(SceneEntityId, SceneTransform)>>,
}
/// Blender 曲线编辑模式下的模态变换状态（G/R/S/Ctrl+T/Alt+S）。
struct CurveModalState {
    solver: CurveModalSolver,
    candidate: Option<SceneComponentKind>,
}
#[derive(Default)]
/// 单视口 Gizmo/参数交互状态机，保留草稿、提交展示和输入抑制，正式写入归 Host。
pub struct SceneInteraction {
    pub owner: Option<Lease>,
    tool: Tool,
    space: Space,
    pivot: PivotMode,
    snap: SnapConfig,
    selected_entities: Vec<SceneEntityId>,
    unavailable: Option<String>,
    presented: Option<Presented>,
    /// 仅为观察租约，不能设置 owner 或创建作者草稿。
    readonly_curve_view: Option<ReadonlyCurveView>,
    drag: Option<Drag>,
    object_modal: Option<ObjectModalState>,
    parameter_drag: Option<ParameterDrag>,
    parameter_draft: ParameterDraft,
    curve_modal: Option<CurveModalState>,
    parameter_hover: Option<ParameterHandle>,
    selected_control_point: Option<CurvePointId>,
    selected_control_points: BTreeSet<CurvePointId>,
    curve_control_mode: Option<SceneComponentId>,
    parameter_submitted: Option<(Lease, SceneComponentId, SceneComponentKind)>,
    parameter_commit_pending: bool,
    /// 已释放输入正在等待权威快照，不是作者文档。
    submitted: Option<(Lease, SceneTransform)>,
    /// 属性面板数值拖拽期间的临时视口预览；不置 busy，不阻塞属性面板。
    inspector_preview: Option<(Lease, SceneTransform)>,
    /// 多对象变换已释放并等待 Host 批量提交。
    multi_submitted: Option<(Lease, Vec<(SceneEntityId, SceneTransform)>)>,
    multi_commit_pending: bool,
    busy: bool,
    hover: Option<Handle>,
    /// 保留至释放，阻止本次按下的旧 Activate/Drag 再传给相机。
    suppressed: bool,
    suppress_activation: bool,
    pressed: bool,
    shift_down: bool,
    ctrl_down: bool,
    last_pointer: Option<Vec2>,
    pub transforms: BTreeMap<DrawIdentity, Affine3d>,
    pub mesh: GizmoMesh,
}
impl SceneInteraction {
    pub fn tool(&self) -> Tool {
        self.tool
    }
    pub fn set_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.cancel();
            self.presented = None;
            self.tool = tool;
        }
    }
    pub fn space(&self) -> Space {
        self.space
    }
    pub fn set_space(&mut self, space: Space) {
        if self.space != space {
            self.cancel();
            self.presented = None;
            self.space = space;
        }
    }
    pub fn toggle_space(&mut self) -> Space {
        let next = self.space.toggled();
        self.set_space(next);
        next
    }
    pub fn snap(&self) -> SnapConfig {
        self.snap
    }
    pub fn set_snap(&mut self, snap: SnapConfig) {
        self.snap = snap;
    }
    pub fn toggle_snap(&mut self) -> bool {
        self.snap.enabled = !self.snap.enabled;
        self.snap.enabled
    }
    pub fn pivot(&self) -> PivotMode {
        self.pivot
    }
    pub fn set_pivot(&mut self, pivot: PivotMode) {
        if self.pivot != pivot {
            self.cancel();
            self.presented = None;
            self.pivot = pivot;
        }
    }
    pub fn cycle_pivot(&mut self) -> PivotMode {
        let next = self.pivot.next();
        self.set_pivot(next);
        next
    }
    /// 同步当前多选实体集合（不含主选择变动以外的作者写入）。
    pub fn configure_selection(&mut self, entities: &[SceneEntityId]) {
        if self.selected_entities != entities {
            self.selected_entities = entities.to_vec();
            if !self.has_active_gesture() {
                self.presented = None;
            }
        }
    }
    pub fn selected_entities(&self) -> &[SceneEntityId] {
        &self.selected_entities
    }
    pub fn set_shift_down(&mut self, shift: bool) {
        self.shift_down = shift;
    }
    pub fn set_ctrl_down(&mut self, ctrl: bool) {
        self.ctrl_down = ctrl;
    }
    /// 拖拽期间按住 Ctrl/Cmd 临时反转吸附开关状态。
    pub fn effective_snap(&self) -> SnapConfig {
        SnapConfig {
            enabled: self.snap.enabled ^ self.ctrl_down,
            ..self.snap
        }
    }
    pub fn last_pointer(&self) -> Option<Vec2> {
        self.last_pointer
    }
    pub fn begin_frame(&mut self) {
        self.suppress_activation = false;
    }
    pub fn validate_scale(&mut self, scale: f32) {
        if self.presented.as_ref().is_some_and(|p| p.scale != scale) {
            self.cancel_active();
            self.presented = None;
        }
    }
    pub fn configure(&mut self, owner: Option<Lease>) {
        if self.owner != owner {
            let same_entity = self.owner.zip(owner).is_some_and(|(a, b)| {
                a.project == b.project && a.asset == b.asset && a.entity == b.entity
            });
            self.cancel();
            self.presented = None;
            self.owner = owner;
            self.unavailable = None;
            if !same_entity {
                self.selected_control_point = None;
                self.selected_control_points.clear();
                self.curve_control_mode = None;
            }
            self.readonly_curve_view = None;
        }
    }
    pub fn configure_frame(&mut self, owner: Option<Lease>, busy: bool) {
        self.configure(owner);
        self.busy = busy;
        // Scene busy 包括后续快照查询；拒绝或无改动可在修订不变时结束，
        // 不能留下幽灵覆盖。
        if !busy && self.has_submission() {
            self.cancel();
        }
    }
    /// 只读授权的观察目标，独立于可写 Gizmo Owner；
    /// 在 configure_frame 后调用，传 None 会退役控制点选择与视图模式。
    pub fn configure_readonly_curve_view(
        &mut self,
        snapshot: Option<&SceneResourceSnapshot>,
        selected: Option<SceneEntityId>,
    ) {
        let candidate = if self.owner.is_none() {
            snapshot.zip(selected).and_then(|(snapshot, entity)| {
                let node = snapshot.scene.entities.get(&entity)?;
                let component = node
                    .components
                    .iter()
                    .filter_map(|id| snapshot.scene.components.get(id))
                    .find(|component| {
                        component.entity == entity
                            && matches!(&component.kind, SceneComponentKind::Curve(_))
                    })?;
                Some((Lease::new(snapshot, entity), component.id, snapshot))
            })
        } else {
            None
        };
        let current = self
            .readonly_curve_view
            .as_ref()
            .map(|view| (view.lease, view.component));
        if current
            == candidate
                .as_ref()
                .map(|(lease, component, _)| (*lease, *component))
        {
            return;
        }
        // 只读来源变化只使可丢弃的视图租约失效。
        self.cancel_active();
        self.curve_control_mode = None;
        self.selected_control_point = None;
        self.selected_control_points.clear();
        self.readonly_curve_view =
            candidate.map(|(lease, component, snapshot)| ReadonlyCurveView {
                lease,
                component,
                snapshot: Arc::new(snapshot.clone()),
                geometry: None,
            });
    }
    /// 属性面板与 Gizmo 共用未确认、可丢弃的视觉覆盖。
    pub fn submit_inspector_transform(&mut self, lease: Lease, value: SceneTransform) {
        self.configure(Some(lease));
        self.cancel_active();
        self.inspector_preview = None;
        self.submitted = Some((lease, value));
        self.busy = true;
    }
    /// 属性面板数值拖拽期间的实时视口预览；不置 busy，不影响 viewport_transform。
    pub fn set_inspector_transform_preview(&mut self, preview: Option<(Lease, SceneTransform)>) {
        self.inspector_preview = preview.filter(|(lease, _)| {
            !self.busy
                && !self.has_submission()
                && !self.has_active_gesture()
                && self.owner == Some(*lease)
        });
    }

    pub fn has_submission(&self) -> bool {
        self.submitted.is_some()
            || self.multi_submitted.is_some()
            || self.parameter_submitted.is_some()
    }
    pub fn has_active_gesture(&self) -> bool {
        self.drag.is_some()
            || self.parameter_drag.is_some()
            || self.curve_modal.is_some()
            || self.object_modal.is_some()
    }
    pub fn curve_modal_active(&self) -> bool {
        self.curve_modal.is_some()
    }

    pub fn object_modal_active(&self) -> bool {
        self.object_modal.is_some()
    }

    /// 键盘和指针确认共用这条路径，返回的候选仅能由宿主提交一次。
    pub fn object_transform(
        &mut self,
        action: ViewportTransformAction,
    ) -> Result<Option<(Lease, SceneTransform)>, String> {
        use ViewportTransformAction as Action;
        if let Action::Begin(kind) = action {
            if self.busy
                || self.has_submission()
                || self.has_active_gesture()
                || self.curve_control_mode.is_some()
            {
                return Ok(None);
            }
            let Some(presented) = self
                .presented
                .as_ref()
                .filter(|p| Some(p.lease) == self.owner)
            else {
                return Ok(None);
            };
            let size = presented.bounds.size();
            let start = self.last_pointer.unwrap_or(size * 0.5);
            let pivot_world = presented
                .multi
                .as_ref()
                .filter(|_| self.pivot == PivotMode::Median)
                .map(MultiTransformContext::pivot_world);
            let solver = presented.geometry.begin_modal(
                kind,
                presented.camera,
                size,
                start,
                pivot_world,
            )?;
            self.object_modal = Some(ObjectModalState {
                solver,
                primary_value: None,
                multi_values: None,
            });
            self.hover = None;
            self.parameter_hover = None;
            return Ok(None);
        }
        if self.object_modal.is_none() {
            return Ok(None);
        }
        match action {
            Action::Begin(_) => unreachable!(),
            Action::Constrain(axis, plane) => {
                if let Some(modal) = &mut self.object_modal {
                    modal.solver.constrain(axis, plane);
                }
                self.refresh_object_modal_preview();
            }
            Action::Numeric(ch) => {
                if let Some(modal) = &mut self.object_modal {
                    modal.solver.numeric(ch);
                }
                self.refresh_object_modal_preview();
            }
            Action::Backspace => {
                if let Some(modal) = &mut self.object_modal {
                    modal.solver.backspace();
                }
                self.refresh_object_modal_preview();
            }
            Action::Cancel => self.cancel_active(),
            Action::Confirm => {
                let Some(modal) = &self.object_modal else {
                    return Ok(None);
                };
                if modal.solver.value().is_err() {
                    return Ok(None);
                }
                let presented = self
                    .presented
                    .as_ref()
                    .filter(|p| Some(p.lease) == self.owner);
                if let Some(p) = presented
                    && let Some(multi) = &p.multi
                {
                    let values = multi.solve_modal(&modal.solver)?;
                    let changed = values.iter().any(|(id, transform)| {
                        p.snapshot
                            .scene
                            .transform(*id)
                            .is_none_or(|original| original != transform)
                    });
                    if values.len() >= 2 && changed {
                        let lease = p.lease;
                        let primary_value = values
                            .iter()
                            .find(|(id, _)| *id == lease.entity)
                            .map(|(_, t)| *t)
                            .or_else(|| modal.solver.candidate())
                            .unwrap_or_else(|| modal.solver.value().unwrap());
                        self.transforms = multi.overrides(&p.snapshot, &values)?;
                        self.multi_submitted = Some((lease, values));
                        self.multi_commit_pending = true;
                        self.submitted = Some((lease, primary_value));
                        self.suppress_activation = true;
                        self.cancel_active();
                        return Ok(Some((lease, primary_value)));
                    }
                    self.suppress_activation = true;
                    self.cancel_active();
                    return Ok(None);
                }
                let result = presented
                    .and_then(|p| modal.solver.candidate().map(|value| (p.lease, value)));
                if let (Some(p), Some((_, value))) = (presented, result)
                    && let Ok(overrides) = p.geometry.overrides(&p.snapshot, value)
                {
                    self.transforms = overrides;
                }
                self.submitted = result;
                self.suppress_activation = true;
                self.cancel_active();
                return Ok(result);
            }
        }
        Ok(None)
    }
    fn refresh_object_modal_preview(&mut self) {
        let Some(p) = self
            .presented
            .as_ref()
            .filter(|p| Some(p.lease) == self.owner)
        else {
            return;
        };
        let Some(modal) = &mut self.object_modal else {
            return;
        };
        if modal.solver.value().is_err() {
            modal.primary_value = None;
            modal.multi_values = None;
            self.transforms.clear();
            return;
        }
        if let Some(multi) = &p.multi {
            match multi.solve_modal(&modal.solver) {
                Ok(values) => {
                    let changed = values.iter().any(|(id, transform)| {
                        p.snapshot
                            .scene
                            .transform(*id)
                            .is_none_or(|original| original != transform)
                    });
                    if changed {
                        if let Ok(overrides) = multi.overrides(&p.snapshot, &values) {
                            self.transforms = overrides;
                        }
                        modal.primary_value = values
                            .iter()
                            .find(|(id, _)| *id == p.lease.entity)
                            .map(|(_, t)| *t)
                            .or_else(|| modal.solver.candidate());
                        modal.multi_values = Some(values);
                    } else {
                        modal.primary_value = None;
                        modal.multi_values = None;
                        self.transforms.clear();
                    }
                }
                Err(_) => {
                    modal.primary_value = None;
                    modal.multi_values = None;
                    self.transforms.clear();
                }
            }
        } else if let Some(value) = modal.solver.candidate() {
            if let Ok(overrides) = p.geometry.overrides(&p.snapshot, value) {
                self.transforms = overrides;
            }
            modal.primary_value = Some(value);
            modal.multi_values = None;
        } else {
            modal.primary_value = None;
            modal.multi_values = None;
            self.transforms.clear();
        }
    }
    pub fn reject_submission(&mut self) {
        if self.has_submission() {
            self.cancel();
        }
    }
    pub fn visual_edit(&self) -> Option<(SceneEntityId, SceneTransform)> {
        self.draft()
            .zip(self.owner)
            .map(|(value, lease)| (lease.entity, value))
            .or_else(|| self.submitted.map(|(lease, value)| (lease.entity, value)))
            .or_else(|| {
                self.inspector_preview
                    .map(|(lease, value)| (lease.entity, value))
            })
    }
    pub fn visual_transform(&self) -> Option<SceneTransform> {
        self.draft()
            .or_else(|| self.submitted.map(|(_, value)| value))
    }

    /// 完整候选组件，与属性面板使用同一临时投影。
    pub fn visual_component_edit(&self) -> Option<(SceneComponentId, SceneComponentKind)> {
        self.owner?;
        if let Some((component, _)) = self.presented.as_ref().and_then(|p| p.parameter.as_ref()) {
            if let Some(modal) = &self.curve_modal {
                let candidate = modal
                    .candidate
                    .clone()
                    .unwrap_or_else(|| modal.solver.base_curve().clone().into_component());
                return Some((*component, candidate));
            }
            if let Some(candidate) = self.parameter_draft.candidate() {
                return Some((*component, candidate.clone()));
            }
        }
        self.parameter_submitted
            .as_ref()
            .map(|(_, component, candidate)| (*component, candidate.clone()))
    }

    /// 多对象拖拽释放后仅交付一次；调用方提交一次原子批量变换命令。
    pub fn take_multi_transform_commit(
        &mut self,
    ) -> Option<(Lease, Vec<(SceneEntityId, SceneTransform)>)> {
        self.owner?;
        if self.multi_commit_pending {
            self.multi_commit_pending = false;
            self.multi_submitted.clone()
        } else {
            None
        }
    }

    /// 语义 Confirm 后仅交付一次；调用方提交一次带版本的 Project Command。
    pub fn take_parameter_commit(
        &mut self,
    ) -> Option<(Lease, SceneComponentId, SceneComponentKind)> {
        self.owner?;
        if self.parameter_commit_pending {
            self.parameter_commit_pending = false;
            self.parameter_submitted.clone()
        } else {
            None
        }
    }

    pub fn selected_control_point(&self) -> Option<CurvePointId> {
        self.selected_control_point
    }

    pub fn selected_control_points(&self) -> &BTreeSet<CurvePointId> {
        &self.selected_control_points
    }

    pub fn selected_curve_control_point(&self) -> Option<(SceneComponentId, CurvePointId)> {
        let component = self
            .parameter_geometry()
            .map(|(component, _)| component)
            .or_else(|| self.readonly_curve_view.as_ref().map(|view| view.component))?;
        self.selected_control_point.map(|point| (component, point))
    }

    pub fn curve_control_mode(&self) -> Option<SceneComponentId> {
        self.curve_control_mode
    }

    /// Tab 快捷切换当前选中曲线的 Object Mode <-> Edit Mode。
    pub fn toggle_curve_edit_mode(&mut self) -> bool {
        if let Some(component) = self.curve_control_mode {
            self.set_curve_control_mode(component, false);
            return true;
        }
        let target = self
            .presented
            .as_ref()
            .and_then(|p| p.parameter.as_ref())
            .filter(|(_, geometry)| geometry.supports_curve_controls())
            .map(|(id, _)| *id)
            .or_else(|| self.readonly_curve_view.as_ref().map(|v| v.component));
        if let Some(component) = target {
            self.set_curve_control_mode(component, true);
            return self.curve_control_mode == Some(component);
        }
        false
    }

    /// 仅切视图模式，不改组件、作者修订、dirty 或事务。
    pub fn set_curve_control_mode(&mut self, component: SceneComponentId, enabled: bool) {
        let target = self
            .presented
            .as_ref()
            .and_then(|p| p.parameter.as_ref())
            .filter(|(id, geometry)| *id == component && geometry.supports_curve_controls());
        let readonly_target = self.readonly_curve_view.as_ref().is_some_and(|view| {
            view.component == component
                && crate::parametric_gizmo::local_handles(
                    &view.snapshot.scene.components[&component].kind,
                )
                .iter()
                .any(|handle| handle.handle.point_id().is_some())
        });
        if enabled && target.is_none() && !readonly_target {
            return;
        }
        if !enabled && self.curve_control_mode != Some(component) {
            return;
        }
        let mode = enabled.then_some(component);
        if self.curve_control_mode == mode {
            return;
        }
        self.cancel_active();
        self.curve_control_mode = mode;
        self.selected_control_point = None;
        self.selected_control_points.clear();
        if let Some((_, geometry)) = self.presented.as_mut().and_then(|p| p.parameter.as_mut()) {
            *geometry = geometry.clone().with_curve_controls(enabled);
        }
        if let Some(geometry) = self
            .readonly_curve_view
            .as_mut()
            .and_then(|view| view.geometry.as_mut())
        {
            *geometry = geometry.clone().with_curve_controls(enabled);
        }
    }

    /// 明确的 Escape 意图；指针 Cancel 也可表示悬停离开，不能据此退出模式。
    /// 返回本视图是否消费了 Escape。
    pub fn escape_curve_controls(&mut self) -> bool {
        if self.curve_modal.is_some() {
            self.cancel_curve_modal();
            return true;
        }
        if self.has_active_gesture() {
            self.cancel_active();
            self.pressed = false;
            return true;
        }
        if let Some(component) = self.curve_control_mode {
            self.set_curve_control_mode(component, false);
            return true;
        }
        false
    }

    /// 仅为视图选择；属性面板选择不创建作者事务。
    pub fn select_curve_control_point(&mut self, component: SceneComponentId, point: CurvePointId) {
        if self.point_belongs_to_component(component, point) {
            self.selected_control_points.clear();
            self.selected_control_points.insert(point);
            self.selected_control_point = Some(point);
        }
    }

    /// Shift+Click 切换多选控制点。
    pub fn toggle_select_curve_control_point(
        &mut self,
        component: SceneComponentId,
        point: CurvePointId,
    ) {
        if !self.point_belongs_to_component(component, point) {
            return;
        }
        if !self.selected_control_points.remove(&point) {
            self.selected_control_points.insert(point);
            self.selected_control_point = Some(point);
        } else if self.selected_control_point == Some(point) {
            self.selected_control_point = self.selected_control_points.iter().next().copied();
        }
    }

    /// A：全选当前曲线所有控制点。
    pub fn select_all_curve_points(&mut self) -> bool {
        let Some(curve) = self.active_curve() else {
            return false;
        };
        let ids = curve.point_ids();
        if ids.is_empty() {
            return false;
        }
        self.selected_control_points = ids.iter().copied().collect();
        if self.selected_control_point.is_none() {
            self.selected_control_point = ids.first().copied();
        }
        true
    }

    /// Alt+A：取消全选。
    pub fn deselect_all_curve_points(&mut self) -> bool {
        if self.curve_control_mode.is_none() {
            return false;
        }
        self.selected_control_points.clear();
        self.selected_control_point = None;
        true
    }

    /// Ctrl+I：反选当前曲线控制点。
    pub fn invert_curve_point_selection(&mut self) -> bool {
        let Some(curve) = self.active_curve() else {
            return false;
        };
        let all: BTreeSet<_> = curve.point_ids().into_iter().collect();
        let next: BTreeSet<_> = all
            .difference(&self.selected_control_points)
            .copied()
            .collect();
        self.selected_control_points = next;
        self.selected_control_point = self.selected_control_points.iter().next().copied();
        true
    }

    /// L：选中与当前活动点或悬停点相连的整条 Spline。
    pub fn select_linked_curve_spline(&mut self) -> bool {
        let Some(curve) = self.active_curve() else {
            return false;
        };
        let seed = self
            .parameter_hover
            .and_then(ParameterHandle::point_id)
            .or(self.selected_control_point);
        let Some(seed) = seed else {
            return false;
        };
        let linked = curve.linked_spline_points(seed);
        if linked.is_empty() {
            return false;
        }
        for id in &linked {
            self.selected_control_points.insert(*id);
        }
        self.selected_control_point = Some(seed);
        true
    }

    /// 启动 Blender 模态变换（G/R/S/Ctrl+T/Alt+S）。
    pub fn begin_curve_modal(
        &mut self,
        op: CurveModalOp,
        pointer_pos: Option<Vec2>,
    ) -> Result<(), String> {
        if self.owner.is_none() || self.busy || self.has_submission() {
            return Err("当前无法执行曲线模态编辑".into());
        }
        let Some(component) = self.curve_control_mode else {
            return Err("请先按 Tab 进入曲线编辑模式".into());
        };
        let Some(p) = &self.presented else {
            return Err("曲线视口尚未就绪".into());
        };
        let Some((param_id, geometry)) = &p.parameter else {
            return Err("当前实体没有可编辑曲线".into());
        };
        if *param_id != component {
            return Err("曲线编辑目标已失效".into());
        }
        let SceneComponentKind::Curve(curve) = &p.snapshot.scene.components[&component].kind else {
            return Err("曲线类型不匹配".into());
        };
        if self.selected_control_points.is_empty() {
            return Err("请先选择至少一个控制点".into());
        }
        let start = pointer_pos
            .or(self.last_pointer)
            .unwrap_or_else(|| p.bounds.size() * 0.5);
        let solver = geometry.begin_curve_modal(
            curve.clone(),
            op,
            self.selected_control_points.clone(),
            start,
        )?;
        self.cancel_active();
        self.curve_modal = Some(CurveModalState {
            solver,
            candidate: None,
        });
        Ok(())
    }

    /// 模态变换期间按 X/Y/Z 切换轴向锁定。
    pub fn curve_modal_toggle_axis(&mut self, axis: usize) -> bool {
        let Some(modal) = &mut self.curve_modal else {
            return false;
        };
        modal.solver.toggle_axis(axis);
        if let Some(value) = modal.solver.numeric_value() {
            modal.candidate = Some(modal.solver.solve_numeric(value));
        } else if let Some(pos) = self.last_pointer
            && let Ok(candidate) = modal.solver.solve(pos)
        {
            modal.candidate = Some(candidate);
        }
        true
    }

    /// 模态变换期间按 Shift+X/Y/Z 切换平面锁定。
    pub fn curve_modal_toggle_plane(&mut self, excluded_axis: usize) -> bool {
        let Some(modal) = &mut self.curve_modal else {
            return false;
        };
        modal.solver.toggle_plane(excluded_axis);
        if let Some(value) = modal.solver.numeric_value() {
            modal.candidate = Some(modal.solver.solve_numeric(value));
        } else if let Some(pos) = self.last_pointer
            && let Ok(candidate) = modal.solver.solve(pos)
        {
            modal.candidate = Some(candidate);
        }
        true
    }

    /// 模态变换期间输入数字、小数点或负号（Blender 精确数值直输）。
    pub fn curve_modal_push_numeric(&mut self, ch: char) -> bool {
        let Some(modal) = &mut self.curve_modal else {
            return false;
        };
        if !modal.solver.push_numeric_char(ch) {
            return false;
        }
        if let Some(value) = modal.solver.numeric_value() {
            modal.candidate = Some(modal.solver.solve_numeric(value));
        } else if let Some(pos) = self.last_pointer
            && let Ok(candidate) = modal.solver.solve(pos)
        {
            modal.candidate = Some(candidate);
        } else {
            modal.candidate = None;
        }
        true
    }

    /// 模态变换期间按 Backspace 删除最后一位数值字符。
    pub fn curve_modal_pop_numeric(&mut self) -> bool {
        let Some(modal) = &mut self.curve_modal else {
            return false;
        };
        if !modal.solver.pop_numeric_char() {
            return false;
        }
        if let Some(value) = modal.solver.numeric_value() {
            modal.candidate = Some(modal.solver.solve_numeric(value));
        } else if let Some(pos) = self.last_pointer
            && let Ok(candidate) = modal.solver.solve(pos)
        {
            modal.candidate = Some(candidate);
        } else {
            modal.candidate = None;
        }
        true
    }

    /// 确认当前曲线模态变换（LMB / Enter），生成一次可提交的组件更新。
    pub fn confirm_curve_modal(&mut self) -> bool {
        let Some(modal) = self.curve_modal.take() else {
            return false;
        };
        let Some(p) = &self.presented else {
            return false;
        };
        let Some((component, _)) = &p.parameter else {
            return false;
        };
        let original = &p.snapshot.scene.components[component].kind;
        let final_candidate = modal
            .candidate
            .unwrap_or_else(|| modal.solver.base_curve().clone().into_component());
        if final_candidate != *original {
            self.parameter_submitted = Some((p.lease, *component, final_candidate));
            self.parameter_commit_pending = true;
        }
        self.cancel_active();
        true
    }

    /// 取消当前曲线模态变换（RMB / Esc），恢复原始曲线。
    pub fn cancel_curve_modal(&mut self) -> bool {
        if self.curve_modal.is_none() {
            return false;
        }
        self.curve_modal = None;
        self.pressed = false;
        true
    }

    /// 执行 Blender 曲线编辑模式一次性操作（E/Shift+D/V/F/Alt+C/X/Ctrl+X/Alt+T/Subdivide 等）。
    pub fn apply_curve_edit_op(
        &mut self,
        op: CurveEditOp,
        pointer_pos: Option<Vec2>,
    ) -> Result<bool, String> {
        if self.owner.is_none() || self.busy || self.has_submission() {
            return Err("当前无法执行曲线编辑操作".into());
        }
        let Some(component) = self.curve_control_mode else {
            return Err("请先按 Tab 进入曲线编辑模式".into());
        };
        let Some(p) = &self.presented else {
            return Err("曲线视口尚未就绪".into());
        };
        let Some((param_id, geometry)) = &p.parameter else {
            return Err("当前实体没有可编辑曲线".into());
        };
        if *param_id != component {
            return Err("曲线编辑目标已失效".into());
        }
        let SceneComponentKind::Curve(original_curve) =
            &p.snapshot.scene.components[&component].kind
        else {
            return Err("曲线类型不匹配".into());
        };
        let lease = p.lease;
        let geometry = geometry.clone();
        let mut next = original_curve.clone();
        let mut ids = cell_id::SystemIdGenerator;

        match op {
            CurveEditOp::Subdivide => {
                let added = next
                    .subdivide(&self.selected_control_points, &mut ids)
                    .map_err(|e| e.to_string())?;
                if added.is_empty() {
                    return Ok(false);
                }
                for id in added {
                    self.selected_control_points.insert(id);
                }
            }
            CurveEditOp::SetHandleType(handle_type) => {
                next.set_handle_type(&self.selected_control_points, handle_type);
            }
            CurveEditOp::SetSplineType(spline_type) => {
                next.set_spline_type(&self.selected_control_points, spline_type);
            }
            CurveEditOp::ToggleCyclic => {
                next.toggle_cyclic(&self.selected_control_points);
            }
            CurveEditOp::SwitchDirection => {
                next.switch_direction(&self.selected_control_points);
            }
            CurveEditOp::Extrude => {
                let added = next
                    .extrude(&self.selected_control_points, &mut ids)
                    .map_err(|e| e.to_string())?;
                if added.is_empty() {
                    return Ok(false);
                }
                self.selected_control_points = added.iter().copied().collect();
                self.selected_control_point = added.first().copied();
                if let Some(pos) = pointer_pos.or(self.last_pointer) {
                    let solver = geometry.begin_curve_modal(
                        next.clone(),
                        CurveModalOp::Grab,
                        self.selected_control_points.clone(),
                        pos,
                    )?;
                    self.cancel_active();
                    self.curve_modal = Some(CurveModalState {
                        solver,
                        candidate: Some(next.into_component()),
                    });
                    return Ok(true);
                }
            }
            CurveEditOp::Duplicate => {
                let added = next
                    .duplicate(&self.selected_control_points, &mut ids)
                    .map_err(|e| e.to_string())?;
                if added.is_empty() {
                    return Ok(false);
                }
                self.selected_control_points = added.iter().copied().collect();
                self.selected_control_point = added.first().copied();
                if let Some(pos) = pointer_pos.or(self.last_pointer) {
                    let solver = geometry.begin_curve_modal(
                        next.clone(),
                        CurveModalOp::Grab,
                        self.selected_control_points.clone(),
                        pos,
                    )?;
                    self.cancel_active();
                    self.curve_modal = Some(CurveModalState {
                        solver,
                        candidate: Some(next.into_component()),
                    });
                    return Ok(true);
                }
            }
            CurveEditOp::MakeSegment => {
                if !next
                    .make_segment(&self.selected_control_points)
                    .map_err(|e| e.to_string())?
                {
                    return Ok(false);
                }
            }
            CurveEditOp::DeleteVertices => {
                next.delete_vertices(&self.selected_control_points)
                    .map_err(|e| e.to_string())?;
                self.selected_control_points.clear();
                self.selected_control_point = None;
            }
            CurveEditOp::DissolveVertices => {
                next.dissolve_vertices(&self.selected_control_points)
                    .map_err(|e| e.to_string())?;
                self.selected_control_points.clear();
                self.selected_control_point = None;
            }
            CurveEditOp::ClearTilt => {
                next.clear_tilt(&self.selected_control_points);
            }
        }

        if next == *original_curve {
            return Ok(false);
        }
        self.cancel_active();
        self.parameter_submitted = Some((lease, component, next.into_component()));
        self.parameter_commit_pending = true;
        Ok(true)
    }

    fn active_curve(&self) -> Option<&Curve> {
        let component = self.curve_control_mode?;
        if let Some(p) = &self.presented
            && let Some(SceneComponentKind::Curve(curve)) =
                p.snapshot.scene.components.get(&component).map(|c| &c.kind)
        {
            return Some(curve);
        }
        if let Some(view) = &self.readonly_curve_view
            && view.component == component
            && let Some(SceneComponentKind::Curve(curve)) = view
                .snapshot
                .scene
                .components
                .get(&component)
                .map(|c| &c.kind)
        {
            return Some(curve);
        }
        None
    }

    fn point_belongs_to_component(&self, component: SceneComponentId, point: CurvePointId) -> bool {
        let visible_target = self.parameter_geometry().is_some_and(|(id, geometry)| {
            id == component
                && geometry
                    .handles()
                    .iter()
                    .any(|h| h.handle.point_id() == Some(point))
        });
        let readonly_target = self.readonly_curve_view.as_ref().is_some_and(|view| {
            view.component == component
                && crate::parametric_gizmo::local_handles(
                    &view.snapshot.scene.components[&component].kind,
                )
                .iter()
                .any(|handle| handle.handle.point_id() == Some(point))
        });
        visible_target || readonly_target
    }

    pub fn test_parameter_handle_point(&self, handle: ParameterHandle) -> Option<Vec2> {
        self.parameter_geometry()?.1.handle_pixel(handle)
    }
    fn parameter_geometry(&self) -> Option<(SceneComponentId, &ParameterGeometry)> {
        self.presented
            .as_ref()
            .and_then(|p| p.parameter.as_ref())
            .map(|(id, geometry)| (*id, geometry))
            .or_else(|| {
                self.readonly_curve_view.as_ref().and_then(|view| {
                    view.geometry
                        .as_ref()
                        .map(|geometry| (view.component, geometry))
                })
            })
    }
    /// 作者表面隐藏时退役未确认视口手势；
    /// 已经释放、仍等待 Project 完成的输入继续可消费。
    pub fn cancel_unconfirmed_draft(&mut self) {
        self.cancel_active();
        self.presented = None;
        self.curve_control_mode = None;
        self.selected_control_point = None;
        self.selected_control_points.clear();
        self.readonly_curve_view = None;
    }
    pub fn cancel(&mut self) {
        self.submitted = None;
        self.inspector_preview = None;
        self.multi_submitted = None;
        self.multi_commit_pending = false;
        self.parameter_submitted = None;
        self.parameter_commit_pending = false;
        self.cancel_active();
    }
    fn cancel_active(&mut self) {
        // 只有已被 Gizmo 接管的按下保持抑制；普通画布空白拖动期间相机变化，
        // 不能在下一呈现帧抢占该次按下。
        self.drag = None;
        self.object_modal = None;
        self.inspector_preview = None;
        self.parameter_drag = None;
        self.parameter_draft = ParameterDraft::default();
        self.curve_modal = None;
        self.parameter_hover = None;
        self.hover = None;
        if self.submitted.is_none() && self.multi_submitted.is_none() {
            self.transforms.clear();
        }
        self.mesh = GizmoMesh::default();
    }
    pub fn validate_layout(&mut self, bounds: Rect) {
        if self.presented.as_ref().is_some_and(|p| p.bounds != bounds) {
            self.cancel_active();
            self.presented = None;
        }
    }
    pub fn prepare(
        &mut self,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
        camera: StaticCamera,
        bounds: Rect,
        scale: f32,
    ) -> Result<(), String> {
        self.prepare_with_colors(snapshot, camera, bounds, scale, &GuideColors::default())
    }

    pub(crate) fn prepare_with_colors(
        &mut self,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
        camera: StaticCamera,
        bounds: Rect,
        scale: f32,
        colors: &GuideColors,
    ) -> Result<(), String> {
        if self.owner.is_none() {
            self.presented = None;
            return self.prepare_readonly_curve(snapshot, camera, bounds, colors);
        }
        self.validate_layout(bounds);
        if self
            .presented
            .as_ref()
            .is_some_and(|p| p.scale != scale || p.camera != camera)
        {
            self.cancel_active();
            self.presented = None;
        }
        let Some((lease, snapshot)) = self.owner.zip(snapshot) else {
            self.cancel();
            self.presented = None;
            return Ok(());
        };
        if Lease::new(snapshot, lease.entity) != lease {
            self.configure(None);
            return Ok(());
        }
        if !self.has_active_gesture() {
            // 选中实体位于相机后方时不显示手柄。
            self.presented = match Geometry::new(snapshot, lease.entity, camera, bounds.size()) {
                Ok(geometry) => {
                    let parameter = snapshot
                        .scene
                        .entities
                        .get(&lease.entity)
                        .into_iter()
                        .flat_map(|entity| entity.components.iter())
                        .filter_map(|id| snapshot.scene.components.get(id))
                        .find(|component| {
                            !crate::parametric_gizmo::local_handles(&component.kind).is_empty()
                        })
                        .and_then(|component| {
                            ParameterGeometry::new(
                                &component.kind,
                                geometry.author_world(),
                                camera,
                                bounds.size(),
                            )
                            .ok()
                            .map(|g| {
                                (
                                    component.id,
                                    g.with_curve_controls(
                                        self.curve_control_mode == Some(component.id),
                                    ),
                                )
                            })
                        });
                    // 清理已不存在的控制点选择。
                    if let Some((comp_id, _)) = &parameter
                        && self.curve_control_mode == Some(*comp_id)
                        && let Some(SceneComponentKind::Curve(curve)) =
                            snapshot.scene.components.get(comp_id).map(|c| &c.kind)
                    {
                        let valid: BTreeSet<_> = curve.point_ids().into_iter().collect();
                        self.selected_control_points.retain(|id| valid.contains(id));
                        if self
                            .selected_control_point
                            .is_some_and(|id| !valid.contains(&id))
                        {
                            self.selected_control_point =
                                self.selected_control_points.iter().next().copied();
                        }
                    }
                    let multi = MultiTransformContext::new(
                        snapshot,
                        &self.selected_entities,
                        lease.entity,
                        self.pivot,
                        camera,
                        bounds.size(),
                    )
                    .ok()
                    .flatten();
                    let mut geometry = geometry.with_tool(self.tool).with_space(self.space);
                    if let Some(ref multi_ctx) = multi
                        && self.pivot == PivotMode::Median
                    {
                        geometry = geometry.with_pivot_world(multi_ctx.pivot_world(), camera);
                    }
                    self.unavailable = None;
                    Some(Presented {
                        lease,
                        snapshot: Arc::clone(snapshot),
                        geometry,
                        multi,
                        bounds,
                        scale,
                        camera,
                        parameter,
                    })
                }
                Err(error) => {
                    self.unavailable = Some(error);
                    None
                }
            };
        }
        // 在曲线编辑模式下隐藏对象 TRS Gizmo，与 Blender 保持一致。
        self.mesh = if self.curve_control_mode.is_none()
            && let Some(p) = &self.presented
        {
            let active = self.drag.as_ref().map(|d| d.handle);
            if let Some(value) = self
                .visual_transform()
                .or_else(|| self.inspector_preview.map(|(_, value)| value))
            {
                p.geometry
                    .with_transform(value)?
                    .mesh(self.hover, active, colors)
            } else {
                p.geometry.mesh(self.hover, active, colors)
            }
        } else {
            GizmoMesh::default()
        };
        if let Some((_, geometry)) = self.presented.as_ref().and_then(|p| p.parameter.as_ref()) {
            let candidate = self.visual_component_edit();
            let selected_handle = self.selected_control_point.and_then(|point| {
                geometry
                    .handles()
                    .iter()
                    .find(|handle| {
                        matches!(
                            handle.handle,
                            ParameterHandle::BezierAnchor(id) | ParameterHandle::NurbsPoint(id)
                                if id == point
                        )
                    })
                    .map(|handle| handle.handle)
            });
            let parameter_mesh = geometry.mesh_with_colors(
                colors,
                candidate.as_ref().map(|(_, v)| v),
                self.parameter_hover,
                self.parameter_draft.active_handle().or(selected_handle),
                &self.selected_control_points,
            );
            self.mesh.vertices.extend(parameter_mesh.vertices);
        }
        if let Some(modal) = &self.curve_modal {
            self.mesh.vertices.extend(
                modal
                    .solver
                    .overlay_mesh_with_colors(self.last_pointer, colors)
                    .vertices,
            );
        }
        if let Some(modal) = &self.object_modal {
            modal
                .solver
                .draw_constraint(&mut self.mesh, bounds.size(), colors);
        }
        Ok(())
    }
    fn prepare_readonly_curve(
        &mut self,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
        camera: StaticCamera,
        bounds: Rect,
        colors: &GuideColors,
    ) -> Result<(), String> {
        self.mesh = GizmoMesh::default();
        self.transforms.clear();
        let Some(view) = &mut self.readonly_curve_view else {
            return Ok(());
        };
        if !snapshot.is_some_and(|current| Lease::new(current, view.lease.entity) == view.lease) {
            self.configure_readonly_curve_view(None, None);
            return Ok(());
        }
        if self.curve_control_mode != Some(view.component) {
            view.geometry = None;
            return Ok(());
        }
        let kind = &view.snapshot.scene.components[&view.component].kind;
        let geometry = Geometry::new(&view.snapshot, view.lease.entity, camera, bounds.size())
            .and_then(|transform| {
                ParameterGeometry::new(kind, transform.author_world(), camera, bounds.size())
            });
        match geometry {
            Ok(geometry) => {
                let geometry = geometry.with_curve_controls(true);
                let selected = self.selected_control_point.and_then(|point| {
                    geometry
                        .handles()
                        .iter()
                        .find(|handle| {
                            matches!(
                                handle.handle,
                                ParameterHandle::BezierAnchor(id)
                                    | ParameterHandle::NurbsPoint(id)
                                    if id == point
                            )
                        })
                        .map(|handle| handle.handle)
                });
                self.mesh = geometry.mesh_with_colors(
                    colors,
                    None,
                    self.parameter_hover,
                    selected,
                    &self.selected_control_points,
                );
                view.geometry = Some(geometry);
                self.unavailable = None;
            }
            Err(error) => {
                view.geometry = None;
                self.unavailable = Some(error);
            }
        }
        Ok(())
    }
    pub fn blocks_camera(&self, action: eui_components::ImageViewportAction) -> bool {
        use eui_components::ImageViewportAction::*;
        if self.curve_modal.is_some() || self.object_modal.is_some() {
            return !matches!(action, Cancel);
        }
        match action {
            PrimaryDrag(_) | SecondaryDrag(_) => self.suppressed,
            Orbit(_) | Pan(_) => self.has_active_gesture() || self.has_submission(),
            Activate(_) | ActivateToggle(_) | ActivateAdd(_) => {
                self.suppress_activation || (self.pressed && self.suppressed)
            }
            Wheel(_) => {
                self.has_active_gesture()
                    || self.has_submission()
                    || (self.pressed && self.suppressed)
            }
            _ => false,
        }
    }

    pub fn blocks_context_menu(&self) -> bool {
        self.object_modal.is_some() || self.suppress_activation || (self.pressed && self.suppressed)
    }
    pub fn hovers_gizmo(&self, point: Vec2) -> bool {
        let trs_hit = self.curve_control_mode.is_none()
            && self
                .presented
                .as_ref()
                .is_some_and(|p| p.geometry.hit(point).is_some());
        trs_hit
            || self.presented.as_ref().is_some_and(|p| {
                p.parameter
                    .as_ref()
                    .is_some_and(|(_, g)| g.hit(point).is_some())
            })
            || self
                .readonly_curve_view
                .as_ref()
                .and_then(|view| view.geometry.as_ref())
                .is_some_and(|geometry| geometry.hit(point).is_some())
    }
    pub fn hint(&self) -> Option<String> {
        if self.owner.is_none() {
            return self.parameter_hover.zip(self.parameter_geometry()).map(
                |(handle, (_, geometry))| {
                    format!("{}\n只读 · 选择查看参数", geometry.feedback(handle))
                },
            );
        }
        if let Some(modal) = &self.curve_modal {
            return Some(modal.solver.feedback());
        }
        if let Some(modal) = &self.object_modal {
            return Some(modal.solver.feedback());
        }
        if self.has_submission() {
            return Some("正在提交变换…".into());
        }
        if let Some(error) = &self.unavailable {
            return Some(error.clone());
        }
        if let Some(handle) = self
            .parameter_draft
            .active_handle()
            .or(self.parameter_hover)
            && let Some((_, geometry)) = self.presented.as_ref().and_then(|p| p.parameter.as_ref())
        {
            return Some(format!(
                "{}\n{}",
                geometry.feedback(handle),
                if self.parameter_drag.is_some() {
                    "松开提交，Esc 取消"
                } else {
                    "拖动编辑 · Shift+点击多选 · G/R/S/E/V/F/Alt+C/X"
                }
            ));
        }
        if let Some(drag) = &self.drag {
            let snap_tag = if self.effective_snap().enabled {
                " [吸附]"
            } else {
                ""
            };
            return Some(format!(
                "{}{snap_tag}\n松开提交，Esc 取消 · Ctrl 临时切换吸附",
                drag.solver.feedback()
            ));
        }
        let handle = self.hover?;
        let space_label = if matches!(handle, Handle::ScaleAxis(_) | Handle::ScaleUniform) {
            Space::Local.label()
        } else {
            self.space.label()
        };
        Some(format!(
            "{} · {} {} · {}",
            match self.tool {
                Tool::Move => "平移",
                Tool::Rotate => "旋转",
                Tool::Scale => "缩放",
                Tool::Universal => "通用变换",
            },
            space_label,
            handle.label(),
            if self.drag.is_some() {
                "松开提交，Esc 取消"
            } else {
                "拖动编辑"
            }
        ))
    }
    pub fn draft(&self) -> Option<SceneTransform> {
        self.drag.as_ref().and_then(|d| d.value).or_else(|| {
            self.object_modal
                .as_ref()
                .and_then(|m| m.primary_value.or_else(|| m.solver.candidate()))
        })
    }
    pub fn gesture(
        &mut self,
        action: ImageViewportGestureAction,
    ) -> Result<Option<(Lease, SceneTransform)>, String> {
        if self.owner.is_none() {
            self.readonly_curve_gesture(action);
            return Ok(None);
        }
        use ImageViewportGestureAction::*;
        if self.busy || self.has_submission() {
            match action {
                Begin { .. } => {
                    self.pressed = true;
                    self.suppressed = true;
                }
                End { .. } | Cancel => {
                    self.suppress_activation = self.suppressed;
                    self.pressed = false;
                }
                _ => {}
            }
            return Ok(None);
        }
        if self.object_modal.is_some() {
            let mut updated = false;
            if let Some(modal) = &mut self.object_modal {
                match action {
                    Hover(point)
                    | Update {
                        position: point, ..
                    } => {
                        self.last_pointer = Some(point);
                        modal.solver.update(point);
                        updated = true;
                    }
                    Begin { position, .. } => {
                        self.last_pointer = Some(position);
                        modal.solver.update(position);
                        self.pressed = true;
                        self.suppressed = true;
                        updated = true;
                    }
                    End { position, .. } => {
                        self.last_pointer = Some(position);
                        modal.solver.update(position);
                        self.suppress_activation = self.suppressed;
                        self.pressed = false;
                        updated = true;
                    }
                    // 离开像素边界只停止跟踪。失焦和取消来自独立语义动作。
                    Cancel => {}
                }
            }
            if updated {
                self.refresh_object_modal_preview();
            }
            return Ok(None);
        }
        // Blender 模态变换期间：鼠标移动实时预览，左键确认，右键取消。
        if self.curve_modal.is_some() {
            match action {
                Hover(point)
                | Update {
                    position: point, ..
                } => {
                    self.last_pointer = Some(point);
                    if let Some(modal) = &mut self.curve_modal
                        && let Ok(candidate) = modal.solver.solve(point)
                    {
                        modal.candidate = Some(candidate);
                    }
                }
                Begin { button, position } => {
                    self.last_pointer = Some(position);
                    self.suppressed = true;
                    self.pressed = true;
                    match button {
                        eui::PointerButton::Primary => {
                            self.confirm_curve_modal();
                        }
                        eui::PointerButton::Secondary => {
                            self.cancel_curve_modal();
                        }
                        _ => {}
                    }
                }
                End { .. } => {
                    self.suppress_activation = self.suppressed;
                    self.pressed = false;
                }
                Cancel => {}
            }
            return Ok(None);
        }
        match action {
            Hover(point) => {
                self.last_pointer = Some(point);
                self.parameter_hover = self
                    .presented
                    .as_ref()
                    .and_then(|p| p.parameter.as_ref())
                    .and_then(|(_, g)| g.hit(point));
                self.hover = if self.curve_control_mode.is_none() {
                    self.presented.as_ref().and_then(|p| p.geometry.hit(point))
                } else {
                    None
                };
            }
            Begin { button, position } => {
                self.last_pointer = Some(position);
                self.cancel();
                self.suppressed = false;
                self.pressed = true;
                if button == eui::PointerButton::Primary
                    && let Some(p) = &self.presented
                {
                    if let Some((component, geometry)) = &p.parameter
                        && let Some(handle) = geometry.hit(position)
                    {
                        // 窄 Input 适配器解释物理映射与命中几何；
                        // 编辑器草稿只接收稳定手柄和局部米制位置。
                        self.suppressed = true;
                        let point_id = handle.point_id();
                        if self.shift_down
                            && let Some(pid) = point_id
                        {
                            let comp = *component;
                            self.toggle_select_curve_control_point(comp, pid);
                            return Ok(None);
                        }
                        let solver = geometry.begin(handle, position)?;
                        let original = &p.snapshot.scene.components[component].kind;
                        self.parameter_draft
                            .apply(original, ParameterIntent::Begin(handle))?;
                        self.parameter_drag = Some(solver);
                        if let Some(pid) = point_id {
                            self.selected_control_points.clear();
                            self.selected_control_points.insert(pid);
                            self.selected_control_point = Some(pid);
                        } else {
                            self.selected_control_point = None;
                        }
                        return Ok(None);
                    }
                    if self.curve_control_mode.is_none()
                        && let Some(handle) = p.geometry.hit(position)
                    {
                        self.suppressed = true;
                        self.drag = Some(Drag {
                            solver: p.geometry.begin(handle, position)?,
                            handle,
                            value: None,
                            multi_values: None,
                        });
                    }
                }
            }
            Update { position, .. } => {
                self.last_pointer = Some(position);
                self.update(position)?;
            }
            End { position, .. } => {
                self.last_pointer = Some(position);
                self.suppress_activation = self.suppressed;
                if let Err(error) = self.update(position) {
                    self.cancel();
                    self.pressed = false;
                    return Err(error);
                }
                if self.parameter_drag.is_some() {
                    let result = self
                        .presented
                        .as_ref()
                        .and_then(|p| {
                            p.parameter
                                .as_ref()
                                .map(|(component, _)| (p.lease, *component))
                        })
                        .map(|(lease, component)| {
                            let original =
                                &self.presented.as_ref().unwrap().snapshot.scene.components
                                    [&component]
                                    .kind;
                            self.parameter_draft
                                .apply(original, ParameterIntent::Confirm)
                                .map(|candidate| candidate.map(|value| (lease, component, value)))
                        })
                        .transpose()?
                        .flatten();
                    self.parameter_submitted = result;
                    self.parameter_commit_pending = self.parameter_submitted.is_some();
                    self.cancel_active();
                    self.pressed = false;
                    return Ok(None);
                }
                let multi_result = self
                    .presented
                    .as_ref()
                    .zip(self.drag.as_ref())
                    .and_then(|(p, d)| {
                        d.multi_values
                            .as_ref()
                            .filter(|values| values.len() >= 2)
                            .map(|values| (p.lease, values.clone()))
                    });
                let result = self
                    .presented
                    .as_ref()
                    .zip(self.drag.as_ref())
                    .and_then(|(p, d)| d.value.map(|v| (p.lease, v)));
                // 结束输入租约，但保留最后呈现矩阵，
                // 直到 Host 在同一展示流程中安装新快照。
                if let Some((lease, values)) = multi_result {
                    self.multi_submitted = Some((lease, values));
                    self.multi_commit_pending = true;
                    self.submitted = result;
                } else {
                    self.submitted = result;
                }
                self.cancel_active();
                self.pressed = false;
                return Ok(result);
            }
            Cancel => {
                self.cancel();
                self.pressed = false;
            }
        }
        Ok(None)
    }
    fn readonly_curve_gesture(&mut self, action: ImageViewportGestureAction) {
        use ImageViewportGestureAction::*;
        match action {
            Hover(position) => {
                self.last_pointer = Some(position);
                self.parameter_hover = self
                    .parameter_geometry()
                    .and_then(|(_, geometry)| geometry.hit(position));
            }
            Begin { button, position } => {
                self.last_pointer = Some(position);
                self.pressed = true;
                self.suppressed = false;
                if button == eui::PointerButton::Primary
                    && let Some(point) = self
                        .parameter_geometry()
                        .and_then(|(_, geometry)| geometry.hit(position))
                        .and_then(|handle| handle.point_id())
                {
                    if self.shift_down {
                        if let Some((comp, _)) = self.parameter_geometry() {
                            self.toggle_select_curve_control_point(comp, point);
                        }
                    } else {
                        self.selected_control_points.clear();
                        self.selected_control_points.insert(point);
                        self.selected_control_point = Some(point);
                    }
                    self.suppressed = true;
                }
            }
            Update { .. } => {} // 只读观察没有拖动、候选值或修改意图。
            End { .. } => {
                self.suppress_activation = self.suppressed;
                self.pressed = false;
            }
            Cancel => {
                self.parameter_hover = None;
                self.pressed = false;
            }
        }
    }
    pub fn test_axis_point(&self) -> Option<Vec2> {
        self.test_handle_point(match self.tool {
            Tool::Move | Tool::Universal => Handle::Axis(0),
            Tool::Rotate => Handle::RotateAxis(0),
            Tool::Scale => Handle::ScaleAxis(0),
        })
    }
    pub fn test_handle_point(&self, handle: Handle) -> Option<Vec2> {
        let p = self.presented.as_ref()?;
        for y in (0..p.bounds.height() as i32).step_by(3) {
            for x in (0..p.bounds.width() as i32).step_by(3) {
                let point = Vec2::new(x as f32, y as f32);
                if p.geometry.hit(point) == Some(handle) {
                    return Some(point);
                }
            }
        }
        None
    }
    fn update(&mut self, point: Vec2) -> Result<(), String> {
        if let Some(solver) = &self.parameter_drag {
            let result = solver.local_position(point).and_then(|position| {
                let (component, _) = self
                    .presented
                    .as_ref()
                    .and_then(|p| p.parameter.as_ref())
                    .ok_or("参数编辑目标已失效")?;
                let original =
                    &self.presented.as_ref().unwrap().snapshot.scene.components[component].kind;
                self.parameter_draft
                    .apply(original, ParameterIntent::UpdateLocalPosition(position))
                    .map(|_| ())
            });
            if result.is_err() {
                self.cancel();
            }
            result?;
            return Ok(());
        }
        let snap = self.effective_snap();
        if let Some((p, d)) = self.presented.as_ref().zip(self.drag.as_mut()) {
            let result = d.solver.update_with_snap(point, snap).and_then(|value| {
                if let Some(multi) = &p.multi {
                    let values = multi.solve(&d.solver)?;
                    self.transforms = multi.overrides(&p.snapshot, &values)?;
                    let primary_value = values
                        .iter()
                        .find(|(id, _)| *id == p.lease.entity)
                        .map(|(_, t)| *t)
                        .unwrap_or(value);
                    d.multi_values = Some(values);
                    d.value = Some(primary_value);
                } else {
                    self.transforms = p.geometry.overrides(&p.snapshot, value)?;
                    d.multi_values = None;
                    d.value = Some(value);
                }
                Ok(())
            });
            if result.is_err() {
                self.cancel();
            }
            result?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn component_fixture(
        kind: SceneComponentKind,
    ) -> (
        Arc<SceneResourceSnapshot>,
        SceneEntityId,
        SceneComponentId,
        StaticCamera,
        Rect,
    ) {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        use render::three_d::{OrbitCamera, StandardView};
        let mut ids = SystemIdGenerator;
        let mut scene = cell_3d::document::SceneDocument::new("parameter gesture");
        let entity = scene.create_entity(&mut ids, None, "Cube").unwrap();
        let component = scene.add_component(&mut ids, entity, kind).unwrap();
        let snapshot = Arc::new(SceneResourceSnapshot {
            provenance: None,
            project_revision: cell_project::ProjectRevision::INITIAL,
            author_revision: 0,
            author_dirty: false,
            stats: Default::default(),
            runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
                residency_generation: 0,
                readiness: Default::default(),
                effects: Default::default(),
                effect_models: Default::default(),
                project: ids.generate(),
                scene_asset: ids.generate(),
                scene,
                resources: Default::default(),
                materials: Default::default(),
                textures: Default::default(),
                animations: Default::default(),
                gaussians: Default::default(),
                audios: Default::default(),
                blocks: Default::default(),
                current_versions: Default::default(),
                projection: Default::default(),
                demand: cell_3d::display::ResourceDemand::FULL,
                prepared: Default::default(),
                root_kind: editor_resources::scene::SceneRootKind::Scene,
                source_identity: None,
                effect_version_aliases: Default::default(),
            }),
        });
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        let mut camera = OrbitCamera::default();
        camera.set_standard_view(StandardView::Front);
        (
            snapshot,
            entity,
            component,
            camera.camera(bounds.size()).unwrap(),
            bounds,
        )
    }
    fn parameter_fixture() -> (
        Arc<SceneResourceSnapshot>,
        SceneEntityId,
        SceneComponentId,
        StaticCamera,
        Rect,
    ) {
        component_fixture(SceneComponentKind::CubeMesh(Default::default()))
    }
    #[test]
    fn offscreen_object_accepts_numeric_transform_without_a_visible_gizmo() {
        use eui_components::{
            ViewportTransformAction as A, ViewportTransformAxis, ViewportTransformKind,
        };
        let (snapshot, entity, _, mut camera, bounds) = parameter_fixture();
        // 把相机移到实体前方，使实体位于相机背后而不改变作者数据。
        for axis in 0..3 {
            camera.origin[axis] += camera.forward[axis] * 1000.;
        }
        let lease = Lease::new(&snapshot, entity);
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        assert!(interaction.test_axis_point().is_none());
        interaction
            .object_transform(A::Begin(ViewportTransformKind::Scale))
            .unwrap();
        interaction
            .object_transform(A::Constrain(ViewportTransformAxis::X, false))
            .unwrap();
        interaction.object_transform(A::Numeric('2')).unwrap();
        assert_eq!(interaction.draft().unwrap().scale, [2., 1., 1.]);
        interaction.object_transform(A::Cancel).unwrap();
        assert!(interaction.draft().is_none());
        assert_eq!(interaction.object_transform(A::Confirm).unwrap(), None);
        interaction
            .object_transform(A::Begin(ViewportTransformKind::Scale))
            .unwrap();
        interaction.object_transform(A::Numeric('2')).unwrap();
        let (confirmed_lease, transform) =
            interaction.object_transform(A::Confirm).unwrap().unwrap();
        assert_eq!(confirmed_lease, lease);
        assert_eq!(transform.scale, [2.; 3]);
        assert_eq!(interaction.object_transform(A::Confirm).unwrap(), None);
    }

    #[test]
    fn parameter_viewport_updates_frozen_candidate_and_delivers_one_versioned_commit() {
        use eui_components::ImageViewportGestureAction as A;
        let (snapshot, entity, component, camera, bounds) = parameter_fixture();
        let lease = Lease::new(&snapshot, entity);
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        let handle = ParameterHandle::Dimension(crate::parametric_gizmo::Dimension::Length);
        let point = interaction.test_parameter_handle_point(handle).unwrap();
        assert!(
            interaction
                .gesture(A::Begin {
                    button: eui::PointerButton::Primary,
                    position: point
                })
                .unwrap()
                .is_none()
        );
        for i in 1..=100 {
            assert!(
                interaction
                    .gesture(A::Update {
                        button: eui::PointerButton::Primary,
                        position: point + Vec2::new(i as f32 * 0.1, 0.)
                    })
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(snapshot.author_revision, 0);
        assert!(!snapshot.author_dirty);
        assert_eq!(
            snapshot.scene.components[&component].kind,
            SceneComponentKind::CubeMesh(Default::default())
        );
        assert!(interaction.visual_component_edit().is_some());
        assert!(interaction.take_parameter_commit().is_none());
        interaction
            .gesture(A::End {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(10., 0.),
            })
            .unwrap();
        let (submitted_lease, submitted_component, candidate) =
            interaction.take_parameter_commit().unwrap();
        assert_eq!(submitted_lease, lease);
        assert_eq!(submitted_component, component);
        assert_ne!(candidate, snapshot.scene.components[&component].kind);
        assert!(interaction.take_parameter_commit().is_none());
        assert!(interaction.has_submission());
        interaction.cancel_unconfirmed_draft();
        assert!(interaction.has_submission());
        interaction.configure_frame(Some(lease), false);
        assert!(interaction.visual_component_edit().is_none());
    }
    #[test]
    fn parameter_cancel_and_revision_change_retire_draft_without_commit() {
        use eui_components::ImageViewportGestureAction as A;
        for stale in [false, true] {
            let (snapshot, entity, _, camera, bounds) = parameter_fixture();
            let lease = Lease::new(&snapshot, entity);
            let mut interaction = SceneInteraction::default();
            interaction.configure_frame(Some(lease), false);
            interaction
                .prepare(Some(&snapshot), camera, bounds, 1.)
                .unwrap();
            let point = interaction
                .test_parameter_handle_point(ParameterHandle::Dimension(
                    crate::parametric_gizmo::Dimension::Length,
                ))
                .unwrap();
            interaction
                .gesture(A::Begin {
                    button: eui::PointerButton::Primary,
                    position: point,
                })
                .unwrap();
            interaction
                .gesture(A::Update {
                    button: eui::PointerButton::Primary,
                    position: point + Vec2::new(10., 0.),
                })
                .unwrap();
            if stale {
                interaction.configure(Some(Lease {
                    author: lease.author + 1,
                    ..lease
                }));
            } else {
                interaction.gesture(A::Cancel).unwrap();
            }
            assert!(interaction.visual_component_edit().is_none());
            interaction
                .gesture(A::End {
                    button: eui::PointerButton::Primary,
                    position: point + Vec2::new(20., 0.),
                })
                .unwrap();
            assert!(interaction.take_parameter_commit().is_none());
            assert!(!interaction.has_submission());
        }
    }

    #[test]
    fn curve_control_mode_is_disposable_and_escape_cancels_before_leaving_mode() {
        use eui_components::ImageViewportGestureAction as A;
        let kind = cell_3d::parametric::CurvePreset::BezierCurve
            .default_curve(&mut cell_id::SystemIdGenerator)
            .into_component();
        let (snapshot, entity, component, camera, bounds) = component_fixture(kind);
        let lease = Lease::new(&snapshot, entity);
        let original = snapshot.scene.clone();
        let handle =
            crate::parametric_gizmo::local_handles(&snapshot.scene.components[&component].kind)[0]
                .handle;
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        assert!(interaction.curve_control_mode().is_none());
        assert!(interaction.test_parameter_handle_point(handle).is_none());
        interaction.set_curve_control_mode(component, true);
        assert_eq!(interaction.curve_control_mode(), Some(component));
        let point = interaction.test_parameter_handle_point(handle).unwrap();
        interaction
            .gesture(A::Begin {
                button: eui::PointerButton::Primary,
                position: point,
            })
            .unwrap();
        interaction
            .gesture(A::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(0., 10.),
            })
            .unwrap();
        assert!(interaction.visual_component_edit().is_some());
        assert!(interaction.escape_curve_controls());
        assert_eq!(interaction.curve_control_mode(), Some(component));
        assert!(interaction.visual_component_edit().is_none());
        assert!(interaction.take_parameter_commit().is_none());
        // 指针悬停离开不等于 Escape，必须允许移向属性面板。
        interaction.gesture(A::Cancel).unwrap();
        assert_eq!(interaction.curve_control_mode(), Some(component));
        assert!(interaction.escape_curve_controls());
        assert!(interaction.curve_control_mode().is_none());
        assert!(interaction.test_parameter_handle_point(handle).is_none());
        assert!(!interaction.escape_curve_controls());
        assert_eq!(snapshot.scene, original);
        assert_eq!(snapshot.author_revision, 0);
        assert!(!snapshot.author_dirty);
    }

    #[test]
    fn curve_control_mode_close_and_owner_change_retire_without_commit() {
        for change in 0..2 {
            let kind = cell_3d::parametric::CurvePreset::NurbsCurve
                .default_curve(&mut cell_id::SystemIdGenerator)
                .into_component();
            let (snapshot, entity, component, camera, bounds) = component_fixture(kind);
            let lease = Lease::new(&snapshot, entity);
            let mut interaction = SceneInteraction::default();
            interaction.configure_frame(Some(lease), false);
            interaction
                .prepare(Some(&snapshot), camera, bounds, 1.)
                .unwrap();
            interaction.set_curve_control_mode(component, true);
            assert_eq!(interaction.curve_control_mode(), Some(component));
            match change {
                0 => interaction.set_curve_control_mode(component, false),
                _ => interaction.configure(None),
            }
            assert!(interaction.curve_control_mode().is_none());
            assert!(interaction.take_parameter_commit().is_none());
            assert!(!interaction.has_submission());
        }
    }

    #[test]
    fn blender_curve_edit_ops_and_modal_grab_commit_cleanly() {
        use eui_components::ImageViewportGestureAction as A;
        let kind = cell_3d::parametric::CurvePreset::Path
            .default_curve(&mut cell_id::SystemIdGenerator)
            .into_component();
        let (snapshot, entity, component, camera, bounds) = component_fixture(kind);
        let lease = Lease::new(&snapshot, entity);
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        assert!(interaction.toggle_curve_edit_mode());
        assert_eq!(interaction.curve_control_mode(), Some(component));
        assert!(interaction.select_all_curve_points());
        assert_eq!(interaction.selected_control_points().len(), 5);

        // Modal Grab (G) -> move -> LMB confirm
        let start = Vec2::new(400., 300.);
        interaction
            .begin_curve_modal(CurveModalOp::Grab, Some(start))
            .unwrap();
        assert!(interaction.curve_modal_active());
        interaction
            .gesture(A::Hover(start + Vec2::new(30., -20.)))
            .unwrap();
        assert!(interaction.visual_component_edit().is_some());
        interaction
            .gesture(A::Begin {
                button: eui::PointerButton::Primary,
                position: start + Vec2::new(30., -20.),
            })
            .unwrap();
        assert!(!interaction.curve_modal_active());
        let (_, _, committed) = interaction.take_parameter_commit().unwrap();
        assert_ne!(committed, snapshot.scene.components[&component].kind);
    }

    #[test]
    fn readonly_curve_controls_show_and_select_but_never_begin_a_candidate_or_commit() {
        use eui_components::ImageViewportGestureAction as A;
        let kind = cell_3d::parametric::CurvePreset::NurbsCurve
            .default_curve(&mut cell_id::SystemIdGenerator)
            .into_component();
        let (snapshot, entity, component, camera, bounds) = component_fixture(kind);
        let original = snapshot.scene.clone();
        let handle =
            crate::parametric_gizmo::local_handles(&snapshot.scene.components[&component].kind)[0]
                .handle;
        let point_id = handle.point_id().unwrap();
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(None, false);
        interaction.configure_readonly_curve_view(Some(&snapshot), Some(entity));
        // 启用操作使用冻结的只读组件身份，发生于任何可写展示之前。
        interaction.set_curve_control_mode(component, true);
        assert_eq!(interaction.curve_control_mode(), Some(component));
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        assert!(!interaction.mesh.vertices.is_empty());
        assert!(interaction.transforms.is_empty());
        assert!(interaction.owner.is_none());
        assert!(interaction.presented.is_none());
        let pixel = interaction.test_parameter_handle_point(handle).unwrap();
        interaction.gesture(A::Hover(pixel)).unwrap();
        assert!(interaction.hint().unwrap().contains("只读"));
        interaction
            .gesture(A::Begin {
                button: eui::PointerButton::Primary,
                position: pixel,
            })
            .unwrap();
        assert_eq!(
            interaction.selected_curve_control_point(),
            Some((component, point_id))
        );
        for i in 1..=100 {
            interaction
                .gesture(A::Update {
                    button: eui::PointerButton::Primary,
                    position: pixel + Vec2::new(i as f32, 0.),
                })
                .unwrap();
            assert!(interaction.visual_component_edit().is_none());
            assert!(!interaction.has_active_gesture());
            assert!(interaction.parameter_draft.candidate().is_none());
            assert!(interaction.take_parameter_commit().is_none());
        }
        interaction
            .gesture(A::End {
                button: eui::PointerButton::Primary,
                position: pixel + Vec2::new(100., 0.),
            })
            .unwrap();
        assert!(interaction.take_parameter_commit().is_none());
        assert!(!interaction.has_submission());
        interaction.gesture(A::Cancel).unwrap();
        assert_eq!(interaction.curve_control_mode(), Some(component));
        assert!(interaction.escape_curve_controls());
        assert!(interaction.curve_control_mode().is_none());
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        assert!(interaction.mesh.vertices.is_empty());
        assert_eq!(snapshot.scene, original);
        assert_eq!(snapshot.author_revision, 0);
        assert!(!snapshot.author_dirty);
    }

    #[test]
    fn readonly_curve_view_missing_selection_or_author_version_retires_mode_without_history() {
        for variant in 0..3 {
            let kind = cell_3d::parametric::CurvePreset::BezierCurve
                .default_curve(&mut cell_id::SystemIdGenerator)
                .into_component();
            let (snapshot, entity, component, camera, bounds) = component_fixture(kind);
            let mut interaction = SceneInteraction::default();
            interaction.configure_frame(None, false);
            interaction.configure_readonly_curve_view(Some(&snapshot), Some(entity));
            interaction.set_curve_control_mode(component, true);
            interaction
                .prepare(Some(&snapshot), camera, bounds, 1.)
                .unwrap();
            let point =
                crate::parametric_gizmo::local_handles(&snapshot.scene.components[&component].kind)
                    [0]
                .handle
                .point_id()
                .unwrap();
            interaction.select_curve_control_point(component, point);
            assert_eq!(
                interaction.selected_curve_control_point(),
                Some((component, point))
            );
            match variant {
                0 => interaction.configure_readonly_curve_view(None, None),
                1 => interaction.configure_readonly_curve_view(Some(&snapshot), None),
                _ => {
                    let mut next = (*snapshot).clone();
                    next.author_revision += 1;
                    interaction.configure_readonly_curve_view(Some(&next), Some(entity));
                }
            }
            assert!(interaction.curve_control_mode().is_none());
            assert!(interaction.selected_curve_control_point().is_none());
            assert!(interaction.owner.is_none());
            assert!(interaction.take_parameter_commit().is_none());
            assert!(interaction.visual_component_edit().is_none());
            assert!(!interaction.has_active_gesture());
        }
    }
    #[test]
    fn cancelled_pointer_deltas_stay_blocked_but_later_keyboard_activation_is_allowed() {
        use eui_components::ImageViewportAction as A;
        let mut interaction = SceneInteraction {
            suppressed: true,
            pressed: false,
            suppress_activation: true,
            ..Default::default()
        };
        assert!(interaction.blocks_camera(A::Activate(Vec2::ZERO)));
        interaction.begin_frame();
        assert!(!interaction.blocks_camera(A::Activate(Vec2::ZERO)));
        assert!(interaction.blocks_camera(A::PrimaryDrag(Vec2::new(1., 0.))));
    }
    #[test]
    fn cancel_unconfirmed_draft_preserves_submitted_completion_and_visual_value() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let lease = Lease {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            revision: cell_project::ProjectRevision::new(3),
            author: 4,
            entity: SystemIdGenerator.generate(),
        };
        let value = SceneTransform {
            translation: [1., 2., 3.],
            ..Default::default()
        };
        let mut interaction = SceneInteraction::default();
        interaction.submit_inspector_transform(lease, value);
        interaction.cancel_unconfirmed_draft();
        assert!(interaction.has_submission());
        assert_eq!(interaction.visual_edit(), Some((lease.entity, value)));
        assert_eq!(interaction.owner, Some(lease));
        assert!(interaction.busy);
        interaction.configure_frame(Some(lease), false);
        assert!(!interaction.has_submission());
        assert_eq!(interaction.visual_edit(), None);
    }

    #[test]
    fn inspector_transform_preview_updates_visual_edit_without_blocking_inspector() {
        let (snapshot, entity, _, camera, bounds) = parameter_fixture();
        let lease = Lease::new(&snapshot, entity);
        let preview = SceneTransform {
            translation: [3., 4., 5.],
            ..Default::default()
        };
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();

        interaction.set_inspector_transform_preview(Some((lease, preview)));
        assert_eq!(interaction.visual_edit(), Some((entity, preview)));
        // visual_transform must stay None so SceneUi does not cancel its own InputNumber drag.
        assert_eq!(interaction.visual_transform(), None);
        assert!(!interaction.has_submission());
        assert!(!interaction.busy);

        // Clearing preview restores None cleanly.
        interaction.set_inspector_transform_preview(None);
        assert_eq!(interaction.visual_edit(), None);

        // Owner change clears active inspector preview.
        interaction.set_inspector_transform_preview(Some((lease, preview)));
        assert_eq!(interaction.visual_edit(), Some((entity, preview)));
        interaction.configure_frame(None, false);
        assert_eq!(interaction.visual_edit(), None);
    }

    #[test]
    fn ctrl_hold_temporarily_inverts_gizmo_snap() {
        let mut interaction = SceneInteraction::default();
        assert!(!interaction.snap().enabled);
        assert!(!interaction.effective_snap().enabled);

        interaction.set_ctrl_down(true);
        assert!(interaction.effective_snap().enabled);
        assert!(!interaction.snap().enabled);

        interaction.set_ctrl_down(false);
        assert!(!interaction.effective_snap().enabled);

        interaction.toggle_snap();
        assert!(interaction.snap().enabled);
        assert!(interaction.effective_snap().enabled);

        interaction.set_ctrl_down(true);
        assert!(!interaction.effective_snap().enabled);
    }

    fn multi_selection_fixture() -> (
        Arc<SceneResourceSnapshot>,
        SceneEntityId,
        SceneEntityId,
        StaticCamera,
        Rect,
    ) {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        use render::three_d::{OrbitCamera, StandardView};
        let mut ids = SystemIdGenerator;
        let mut scene = cell_3d::document::SceneDocument::new("multi modal");
        let a = scene.create_entity(&mut ids, None, "CubeA").unwrap();
        let b = scene.create_entity(&mut ids, None, "CubeB").unwrap();
        scene
            .set_transform(
                a,
                SceneTransform {
                    translation: [-2., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        scene
            .set_transform(
                b,
                SceneTransform {
                    translation: [2., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        scene
            .add_component(&mut ids, a, SceneComponentKind::CubeMesh(Default::default()))
            .unwrap();
        scene
            .add_component(&mut ids, b, SceneComponentKind::CubeMesh(Default::default()))
            .unwrap();
        let snapshot = Arc::new(SceneResourceSnapshot {
            provenance: None,
            project_revision: cell_project::ProjectRevision::INITIAL,
            author_revision: 0,
            author_dirty: false,
            stats: Default::default(),
            runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
                residency_generation: 0,
                readiness: Default::default(),
                effects: Default::default(),
                effect_models: Default::default(),
                project: ids.generate(),
                scene_asset: ids.generate(),
                scene,
                resources: Default::default(),
                materials: Default::default(),
                textures: Default::default(),
                animations: Default::default(),
                gaussians: Default::default(),
                audios: Default::default(),
                blocks: Default::default(),
                current_versions: Default::default(),
                projection: Default::default(),
                demand: cell_3d::display::ResourceDemand::FULL,
                prepared: Default::default(),
                root_kind: editor_resources::scene::SceneRootKind::Scene,
                source_identity: None,
                effect_version_aliases: Default::default(),
            }),
        });
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        let mut camera = OrbitCamera::default();
        camera.set_standard_view(StandardView::Front);
        (
            snapshot,
            a,
            b,
            camera.camera(bounds.size()).unwrap(),
            bounds,
        )
    }

    #[test]
    fn multi_selection_modal_move_updates_all_roots_and_commits_atomically() {
        use eui_components::{
            ViewportTransformAction as A, ViewportTransformAxis, ViewportTransformKind,
        };
        let (snapshot, a, b, camera, bounds) = multi_selection_fixture();
        let lease = Lease::new(&snapshot, a);
        let mut interaction = SceneInteraction::default();
        interaction.configure_frame(Some(lease), false);
        interaction.configure_selection(&[a, b]);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();

        interaction
            .object_transform(A::Begin(ViewportTransformKind::Move))
            .unwrap();
        interaction
            .object_transform(A::Constrain(ViewportTransformAxis::X, false))
            .unwrap();
        interaction.object_transform(A::Numeric('3')).unwrap();
        assert_eq!(interaction.draft().unwrap().translation, [1., 0., 0.]);
        assert!(interaction.take_multi_transform_commit().is_none());

        let (confirmed_lease, primary) =
            interaction.object_transform(A::Confirm).unwrap().unwrap();
        assert_eq!(confirmed_lease, lease);
        assert_eq!(primary.translation, [1., 0., 0.]);

        let (multi_lease, batch) = interaction.take_multi_transform_commit().unwrap();
        assert_eq!(multi_lease, lease);
        assert_eq!(batch.len(), 2);
        let t_a = batch.iter().find(|(id, _)| *id == a).unwrap().1;
        let t_b = batch.iter().find(|(id, _)| *id == b).unwrap().1;
        assert_eq!(t_a.translation, [1., 0., 0.]);
        assert_eq!(t_b.translation, [5., 0., 0.]);
        assert!(interaction.take_multi_transform_commit().is_none());
    }

    #[test]
    fn multi_selection_modal_rotate_respects_median_vs_individual_origins() {
        use eui_components::{
            ViewportTransformAction as A, ViewportTransformAxis, ViewportTransformKind,
        };
        let (snapshot, a, b, camera, bounds) = multi_selection_fixture();
        let lease = Lease::new(&snapshot, a);

        // PivotMode::Median: 绕中位点 [0, 0, 0] 绕 Z 轴旋转 90°
        let mut median = SceneInteraction::default();
        median.set_pivot(PivotMode::Median);
        median.configure_frame(Some(lease), false);
        median.configure_selection(&[a, b]);
        median
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        median
            .object_transform(A::Begin(ViewportTransformKind::Rotate))
            .unwrap();
        median
            .object_transform(A::Constrain(ViewportTransformAxis::Z, false))
            .unwrap();
        median.object_transform(A::Numeric('9')).unwrap();
        median.object_transform(A::Numeric('0')).unwrap();
        median.object_transform(A::Confirm).unwrap().unwrap();
        let (_, batch) = median.take_multi_transform_commit().unwrap();
        let t_a = batch.iter().find(|(id, _)| *id == a).unwrap().1;
        let t_b = batch.iter().find(|(id, _)| *id == b).unwrap().1;
        assert!(t_a.translation[0].abs() < 1e-6);
        assert!((t_a.translation[1] + 2.).abs() < 1e-6);
        assert!(t_b.translation[0].abs() < 1e-6);
        assert!((t_b.translation[1] - 2.).abs() < 1e-6);
        assert!((t_a.rotation[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((t_b.rotation[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);

        // PivotMode::IndividualOrigins: 原地旋转，不改变平移
        let mut individual = SceneInteraction::default();
        individual.set_pivot(PivotMode::IndividualOrigins);
        individual.configure_frame(Some(lease), false);
        individual.configure_selection(&[a, b]);
        individual
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();
        individual
            .object_transform(A::Begin(ViewportTransformKind::Rotate))
            .unwrap();
        individual
            .object_transform(A::Constrain(ViewportTransformAxis::Z, false))
            .unwrap();
        individual.object_transform(A::Numeric('9')).unwrap();
        individual.object_transform(A::Numeric('0')).unwrap();
        individual.object_transform(A::Confirm).unwrap().unwrap();
        let (_, batch) = individual.take_multi_transform_commit().unwrap();
        let t_a = batch.iter().find(|(id, _)| *id == a).unwrap().1;
        let t_b = batch.iter().find(|(id, _)| *id == b).unwrap().1;
        assert_eq!(t_a.translation, [-2., 0., 0.]);
        assert_eq!(t_b.translation, [2., 0., 0.]);
        assert!((t_a.rotation[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((t_b.rotation[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn multi_selection_modal_scale_displaces_from_median_and_rejects_zero() {
        use eui_components::{ViewportTransformAction as A, ViewportTransformKind};
        let (snapshot, a, b, camera, bounds) = multi_selection_fixture();
        let lease = Lease::new(&snapshot, a);
        let mut interaction = SceneInteraction::default();
        interaction.set_pivot(PivotMode::Median);
        interaction.configure_frame(Some(lease), false);
        interaction.configure_selection(&[a, b]);
        interaction
            .prepare(Some(&snapshot), camera, bounds, 1.)
            .unwrap();

        interaction
            .object_transform(A::Begin(ViewportTransformKind::Scale))
            .unwrap();
        interaction.object_transform(A::Numeric('0')).unwrap();
        assert_eq!(interaction.object_transform(A::Confirm).unwrap(), None);
        assert!(interaction.object_modal_active());

        interaction.object_transform(A::Backspace).unwrap();
        interaction.object_transform(A::Numeric('2')).unwrap();
        interaction.object_transform(A::Confirm).unwrap().unwrap();
        let (_, batch) = interaction.take_multi_transform_commit().unwrap();
        let t_a = batch.iter().find(|(id, _)| *id == a).unwrap().1;
        let t_b = batch.iter().find(|(id, _)| *id == b).unwrap().1;
        assert_eq!(t_a.scale, [2.; 3]);
        assert_eq!(t_b.scale, [2.; 3]);
        assert_eq!(t_a.translation, [-4., 0., 0.]);
        assert_eq!(t_b.translation, [4., 0., 0.]);
    }
}
