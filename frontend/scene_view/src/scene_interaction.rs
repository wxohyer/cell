//! Unpublished, per-viewport transform gesture. ProjectSession remains the only author.
use crate::scene_gizmo::{Geometry, Handle, Tool, TransformDrag};
use cell_3d::{
    document::{SceneEntityId, SceneTransform},
    projection::DrawIdentity,
};
use eui_components::ImageViewportGestureAction;
use math::{Rect, Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, StaticCamera};
use scene_editor::SceneResourceSnapshot;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq)]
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
struct Presented {
    lease: Lease,
    snapshot: Arc<SceneResourceSnapshot>,
    geometry: Geometry,
    bounds: Rect,
    scale: f32,
    camera: StaticCamera,
}
struct Drag {
    solver: TransformDrag,
    handle: Handle,
    value: Option<SceneTransform>,
}
#[derive(Default)]
pub struct SceneInteraction {
    pub owner: Option<Lease>,
    tool: Tool,
    unavailable: Option<String>,
    presented: Option<Presented>,
    drag: Option<Drag>,
    /// Released input awaiting its authoritative snapshot, never an author document.
    submitted: Option<(Lease, SceneTransform)>,
    busy: bool,
    hover: Option<Handle>,
    /// Retained through release so legacy Activate/Drag for this press cannot reach camera.
    suppressed: bool,
    suppress_activation: bool,
    pressed: bool,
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
            self.cancel();
            self.presented = None;
            self.owner = owner;
            self.unavailable = None;
        }
    }
    pub fn configure_frame(&mut self, owner: Option<Lease>, busy: bool) {
        self.configure(owner);
        self.busy = busy;
        // Scene busy includes the follow-up snapshot query. Rejected/no-op work
        // can finish without changing its revision and must not leave a ghost.
        if !busy && self.submitted.is_some() {
            self.cancel();
        }
    }
    /// Inspector and Gizmo share the same disposable, unconfirmed visual overlay.
    pub fn submit_inspector_transform(&mut self, lease: Lease, value: SceneTransform) {
        self.configure(Some(lease));
        self.cancel_active();
        self.submitted = Some((lease, value));
        self.busy = true;
    }

    pub fn has_submission(&self) -> bool {
        self.submitted.is_some()
    }
    pub fn has_active_gesture(&self) -> bool {
        self.drag.is_some()
    }
    pub fn reject_submission(&mut self) {
        if self.submitted.is_some() {
            self.cancel();
        }
    }
    pub fn visual_edit(&self) -> Option<(SceneEntityId, SceneTransform)> {
        self.draft()
            .zip(self.owner)
            .map(|(value, lease)| (lease.entity, value))
            .or_else(|| self.submitted.map(|(lease, value)| (lease.entity, value)))
    }
    pub fn visual_transform(&self) -> Option<SceneTransform> {
        self.draft()
            .or_else(|| self.submitted.map(|(_, value)| value))
    }
    /// Retire an unconfirmed viewport gesture when its author surface is hidden.
    /// Released input still awaiting Project completion remains consumable.
    pub fn cancel_unconfirmed_draft(&mut self) {
        self.cancel_active();
        self.presented = None;
    }
    pub fn cancel(&mut self) {
        self.submitted = None;
        self.cancel_active();
    }
    fn cancel_active(&mut self) {
        // Only an already claimed Gizmo press stays suppressed. Camera changes during an
        // ordinary blank-canvas drag must not claim that press on the next rendered frame.
        self.drag = None;
        self.hover = None;
        if self.submitted.is_none() {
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
        if self.drag.is_none() {
            // A selected entity behind the camera simply has no visible handles.
            self.presented = match Geometry::new(snapshot, lease.entity, camera, bounds.size()) {
                Ok(geometry) => {
                    self.unavailable = None;
                    Some(Presented {
                        lease,
                        snapshot: Arc::clone(snapshot),
                        geometry: geometry.with_tool(self.tool),
                        bounds,
                        scale,
                        camera,
                    })
                }
                Err(error) => {
                    self.unavailable = Some(error);
                    None
                }
            };
        }
        self.mesh = if let Some(p) = &self.presented {
            let active = self.drag.as_ref().map(|d| d.handle);
            if let Some(value) = self.visual_transform() {
                p.geometry.with_transform(value)?.mesh(self.hover, active)
            } else {
                p.geometry.mesh(self.hover, active)
            }
        } else {
            GizmoMesh::default()
        };
        Ok(())
    }
    pub fn blocks_camera(&self, action: eui_components::ImageViewportAction) -> bool {
        use eui_components::ImageViewportAction::*;
        match action {
            PrimaryDrag(_) | SecondaryDrag(_) => self.suppressed,
            Activate(_) | ActivateToggle(_) | ActivateAdd(_) => {
                self.suppress_activation || (self.pressed && self.suppressed)
            }
            Wheel(_) => {
                self.drag.is_some() || self.submitted.is_some() || (self.pressed && self.suppressed)
            }
            _ => false,
        }
    }
    pub fn hovers_gizmo(&self, point: Vec2) -> bool {
        self.presented
            .as_ref()
            .is_some_and(|p| p.geometry.hit(point).is_some())
    }
    pub fn hint(&self) -> Option<String> {
        if self.owner.is_none() {
            return None;
        }
        if self.submitted.is_some() {
            return Some("正在提交变换…".into());
        }
        if let Some(error) = &self.unavailable {
            return Some(error.clone());
        }
        if let Some(drag) = &self.drag {
            return Some(format!("{}\n松开提交，Esc 取消", drag.solver.feedback()));
        }
        let handle = self.hover?;
        Some(format!(
            "{} · 局部 {} · {}",
            match self.tool {
                Tool::Move => "平移",
                Tool::Rotate => "旋转",
                Tool::Scale => "缩放",
                Tool::Universal => "通用变换",
            },
            handle.label(),
            if self.drag.is_some() {
                "松开提交，Esc 取消"
            } else {
                "拖动编辑"
            }
        ))
    }
    pub fn draft(&self) -> Option<SceneTransform> {
        self.drag.as_ref().and_then(|d| d.value)
    }
    pub fn gesture(
        &mut self,
        action: ImageViewportGestureAction,
    ) -> Result<Option<(Lease, SceneTransform)>, String> {
        use ImageViewportGestureAction::*;
        if self.busy || self.submitted.is_some() {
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
        match action {
            Hover(point) => {
                self.hover = self.presented.as_ref().and_then(|p| p.geometry.hit(point));
            }
            Begin { button, position } => {
                self.cancel();
                self.suppressed = false;
                self.pressed = true;
                if button == eui::PointerButton::Primary {
                    if let Some(p) = &self.presented {
                        if let Some(handle) = p.geometry.hit(position) {
                            self.suppressed = true;
                            self.drag = Some(Drag {
                                solver: p.geometry.begin(handle, position)?,
                                handle,
                                value: None,
                            });
                        }
                    }
                }
            }
            Update { position, .. } => {
                self.update(position)?;
            }
            End { position, .. } => {
                self.suppress_activation = self.suppressed;
                if let Err(error) = self.update(position) {
                    self.cancel();
                    self.pressed = false;
                    return Err(error);
                }
                let result = self
                    .presented
                    .as_ref()
                    .zip(self.drag.as_ref())
                    .and_then(|(p, d)| d.value.map(|v| (p.lease, v)));
                // End the input lease, but keep its last rendered matrices until
                // the host installs the new snapshot in the same presentation pass.
                self.submitted = result;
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
        if let Some((p, d)) = self.presented.as_ref().zip(self.drag.as_mut()) {
            let result = d.solver.update(point).and_then(|value| {
                self.transforms = p.geometry.overrides(&p.snapshot, value)?;
                d.value = Some(value);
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
}
