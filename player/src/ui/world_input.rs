use crate::scene::world_ui::WorldUiPresentation;
use blueprint::OwnerHandle;
use cell_3d::{
    picking::{PickRay, PickService},
    projection::ProjectedComponentId,
};
use math::Vec2;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct WorldPointerHit {
    pub owner: OwnerHandle,
    pub component: ProjectedComponentId,
    pub point: Vec2,
    pub(crate) node: Option<cell_ui::UiNodeId>,
    pub(crate) hit_revision: u64,
    u: f64,
}
#[derive(Default)]
pub struct WorldInput {
    pub(crate) frame: Option<Arc<WorldUiPresentation>>,
    picker: PickService,
    /// A retired surface may still be visible until a replacement frame is presented.
    retired: std::collections::HashSet<OwnerHandle>,
    captured: Option<WorldPointerHit>,
    focus: Option<(OwnerHandle, ProjectedComponentId)>,
}

impl WorldInput {
    pub fn publish(&mut self, frame: Option<Arc<WorldUiPresentation>>) {
        self.retired.retain(|owner| {
            frame
                .as_ref()
                .is_some_and(|f| f.panels.iter().any(|p| p.owner == *owner))
        });
        let valid = |owner, component| {
            frame.as_ref().is_some_and(|f| {
                f.panels
                    .iter()
                    .any(|p| p.owner == owner && p.placement.component == component)
            })
        };
        if self.captured.is_some_and(|h| !valid(h.owner, h.component)) {
            self.captured = None;
        }
        if self.focus.is_some_and(|(o, c)| !valid(o, c)) {
            self.focus = None;
        }
        self.frame = frame;
    }
    pub fn is_captured(&self) -> bool {
        self.captured.is_some()
    }
    pub fn retire(&mut self, owner: OwnerHandle) {
        if self
            .frame
            .as_ref()
            .is_some_and(|f| f.panels.iter().any(|p| p.owner == owner))
        {
            self.retired.insert(owner);
        }
        if self.captured.is_some_and(|h| h.owner == owner) {
            self.release();
        }
        if self.focused() == Some(owner) {
            self.focus = None;
        }
    }
    pub(crate) fn sample_ray(&mut self, ray: Option<PickRay>) -> Option<WorldPointerHit> {
        ray.and_then(|ray| self.ray_hit(ray)).or(self.captured)
    }
    pub fn ray_hit(&mut self, ray: PickRay) -> Option<WorldPointerHit> {
        let frame = self.frame.as_ref()?;
        if let Some(last) = self.captured {
            let panel = frame
                .panels
                .iter()
                .find(|p| p.owner == last.owner && p.placement.component == last.component)?;
            let Some(uv) = (match &panel.geometry {
                crate::scene::world_ui::WorldUiPanelGeometry::Surface(geometry) => {
                    geometry.captured_uv(panel.placement.world, ray, last.u)
                }
                crate::scene::world_ui::WorldUiPanelGeometry::ModelMesh { .. } => {
                    frame.hit_model_panel(&mut self.picker, panel, ray)
                }
            }) else {
                return Some(last);
            };
            let hit = WorldPointerHit {
                point: panel.logical_at(uv),
                u: uv[0],
                ..last
            };
            self.captured = Some(hit);
            return Some(hit);
        }
        let (p, uv) = frame.hit_ray(&mut self.picker, ray)?;
        if self.retired.contains(&p.owner) {
            return None;
        }
        Some(WorldPointerHit {
            owner: p.owner,
            node: p.placement.surface.node,
            hit_revision: p.hit_revision,
            component: p.placement.component,
            point: p.logical_at(uv),
            u: uv[0],
        })
    }
    pub fn hit(&mut self, p: Vec2) -> Option<WorldPointerHit> {
        let frame = self.frame.as_ref()?;
        if self.captured.is_none()
            && (p.x < frame.viewport.min.x
                || p.y < frame.viewport.min.y
                || p.x >= frame.viewport.max.x
                || p.y >= frame.viewport.max.y)
        {
            return None;
        }
        frame
            .screen_ray(p)
            .and_then(|ray| self.ray_hit(ray))
            .or(self.captured)
    }
    pub fn press(&mut self, h: Option<WorldPointerHit>) {
        self.captured = h;
        self.focus = h.map(|h| (h.owner, h.component));
    }
    pub fn release(&mut self) {
        self.captured = None
    }
    pub fn reset(&mut self) {
        self.release();
        self.focus = None
    }
    pub(crate) fn active_display(&self) -> Option<(OwnerHandle, ProjectedComponentId)> {
        self.focus
    }
    /// Keyboard or accessibility navigation can acquire an owner independently of a press.
    pub(crate) fn focus_owner(&mut self, owner: OwnerHandle) {
        if self.focused() != Some(owner) && !self.retired.contains(&owner) {
            self.focus = self
                .frame
                .as_ref()
                .and_then(|f| {
                    f.panels
                        .iter()
                        .find(|p| p.owner == owner && p.placement.surface.interactive)
                })
                .map(|p| (owner, p.placement.component));
        }
    }
    pub fn focused(&self) -> Option<OwnerHandle> {
        self.focus.map(|f| f.0)
    }
    pub fn caret(&self, owner: OwnerHandle, p: Vec2) -> Option<Vec2> {
        let frame = self.frame.as_ref()?;
        let (_, component) = self.focus.filter(|(o, _)| *o == owner)?;
        let panel = frame
            .panels
            .iter()
            .find(|p| p.owner == owner && p.placement.component == component)?;
        frame.window_point(panel, p)
    }
}
