//! The last displayed scene geometry drives both spatial input and caret placement.
use blueprint::OwnerHandle;
use cell_3d::{
    picking::*,
    projection::{ProjectedComponentId, ProjectedEntityId, ProjectedUiSurface, SceneProjection},
    ui_surface::UiSurfaceGeometry,
};
use cell_resources::{scene::SceneRuntimeSnapshot, scene_picking::SnapshotPickGeometry};
use math::{Rect, Vec2};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type WorldUiOutputs = BTreeMap<ProjectedComponentId, (OwnerHandle, eui::UiSurfaceOutput)>;

pub enum WorldUiPanelGeometry {
    Surface(UiSurfaceGeometry),
    ModelMesh {
        entity: ProjectedEntityId,
        primitive_index: Option<u32>,
    },
}

pub struct WorldUiPanel {
    pub owner: OwnerHandle,
    pub placement: ProjectedUiSurface,
    pub geometry: WorldUiPanelGeometry,
    pub logical: Rect,
    pub generation: u64,
    pub hit_revision: u64,
}
pub struct WorldUiPresentation {
    pub camera: PickCamera,
    pub viewport: Rect,
    pub panels: Vec<WorldUiPanel>,
    pub projection: SceneProjection,
    pub sources: Vec<Arc<SceneRuntimeSnapshot>>,
}
struct Sources<'a>(&'a [Arc<SceneRuntimeSnapshot>]);
impl PickGeometrySource for Sources<'_> {
    fn primitive(
        &self,
        key: &cell_3d::projection::GeometrySourceKey,
    ) -> Result<Arc<PickPrimitive>, PickError> {
        self.primitive_with_budget(key, 128 * 1024 * 1024)
    }
    fn primitive_with_budget(
        &self,
        key: &cell_3d::projection::GeometrySourceKey,
        bytes: u64,
    ) -> Result<Arc<PickPrimitive>, PickError> {
        let mut last = PickError::Budget;
        for s in self.0 {
            match SnapshotPickGeometry::new(s).primitive_with_budget(key, bytes) {
                Ok(p) => return Ok(p),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}
impl WorldUiPresentation {
    pub fn screen_ray(&self, p: Vec2) -> Option<PickRay> {
        let local = p - self.viewport.min;
        PickService::ray_for_screen(&PickRequest {
            camera: self.camera,
            viewport: [self.viewport.width(), self.viewport.height()],
            screen_point: [local.x, local.y],
            backface: PickBackfaceMode::CullBackFaces,
            max_hits: 1,
        })
        .ok()
    }
    /// A device-independent ray uses the same visible triangles as window pointers,
    /// supporting both standalone spatial panels (Plane/Arc) and arbitrary UV-mapped 3D models.
    pub fn hit_ray(
        &self,
        picker: &mut PickService,
        ray: PickRay,
    ) -> Option<(&WorldUiPanel, [f64; 2])> {
        let standalone = self
            .panels
            .iter()
            .filter_map(|p| match &p.geometry {
                WorldUiPanelGeometry::Surface(geometry) => {
                    p.placement.hit(geometry, ray).map(|hit| (p, hit))
                }
                WorldUiPanelGeometry::ModelMesh { .. } => None,
            })
            .min_by(|a, b| a.1.distance.total_cmp(&b.1.distance));
        let has_model_panels = self
            .panels
            .iter()
            .any(|p| matches!(p.geometry, WorldUiPanelGeometry::ModelMesh { .. }));
        if standalone.is_none() && !has_model_panels {
            return None;
        }
        let mesh_hits = picker
            .pick_ray_with(&self.projection, ray, 1, &Sources(&self.sources), |draw| {
                let material = draw.material.and_then(|reference| {
                    self.sources.iter().find_map(|source| {
                        source.materials.get(&source.resolve_version(reference)?)
                    })
                });
                if material.is_some_and(|material| {
                    matches!(material.alpha, cell_3d::asset::AlphaMode::Blend)
                }) {
                    return None;
                }
                Some(if material.is_some_and(|material| material.double_sided) {
                    PickBackfaceMode::IncludeBackFaces
                } else {
                    PickBackfaceMode::CullBackFaces
                })
            })
            .ok()?;

        if let Some(nearest_mesh) = mesh_hits.nearest() {
            let mesh_is_closer = standalone
                .as_ref()
                .is_none_or(|(_, hit)| nearest_mesh.distance + 1e-7 < hit.distance);
            if mesh_is_closer {
                let panel = self.find_model_panel_for_hit(nearest_mesh)?;
                if !panel.placement.surface.interactive {
                    return None;
                }
                let uv = nearest_mesh.uv?;
                return Some((panel, [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)]));
            }
        }

        let (panel, hit) = standalone?;
        if !panel.placement.surface.interactive {
            return None;
        }
        Some((panel, hit.uv))
    }

    /// Re-sample UV on a captured model-bound UI panel while dragging.
    pub fn hit_model_panel(
        &self,
        picker: &mut PickService,
        panel: &WorldUiPanel,
        ray: PickRay,
    ) -> Option<[f64; 2]> {
        let WorldUiPanelGeometry::ModelMesh {
            entity,
            primitive_index,
        } = panel.geometry
        else {
            return None;
        };
        let target_draw = self.entity_primitive_draw_id(entity, primitive_index);
        let hits = picker
            .pick_ray_with(&self.projection, ray, 1, &Sources(&self.sources), |draw| {
                if draw.entity != entity {
                    return None;
                }
                if let Some(ref target) = target_draw
                    && &draw.id != target
                {
                    return None;
                }
                Some(PickBackfaceMode::CullBackFaces)
            })
            .ok()?;
        let uv = hits.nearest()?.uv?;
        Some([uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)])
    }

    fn find_model_panel_for_hit(&self, hit: &PickHit) -> Option<&WorldUiPanel> {
        self.panels.iter().find(|p| {
            let WorldUiPanelGeometry::ModelMesh {
                entity,
                primitive_index,
            } = p.geometry
            else {
                return false;
            };
            if entity != hit.entity {
                return false;
            }
            match primitive_index {
                None => true,
                Some(index) => {
                    self.entity_primitive_draw_id(entity, Some(index)).as_ref() == Some(&hit.draw)
                }
            }
        })
    }

    fn entity_primitive_draw_id(
        &self,
        entity: ProjectedEntityId,
        primitive_index: Option<u32>,
    ) -> Option<cell_3d::projection::DrawIdentity> {
        let target = primitive_index?;
        self.projection
            .draws
            .iter()
            .filter(|d| d.entity == entity)
            .nth(target as usize)
            .map(|d| d.id.clone())
    }

    /// Include cylinder strip boundaries so a curved control's screen bounds
    /// contain the same faceted silhouette that was actually displayed.
    pub fn window_bounds(&self, panel: &WorldUiPanel, rect: Rect) -> Option<Rect> {
        let WorldUiPanelGeometry::Surface(geometry) = &panel.geometry else {
            return None;
        };
        let left = rect.min.x.max(panel.logical.min.x);
        let right = rect.max.x.min(panel.logical.max.x);
        let top = rect.min.y.max(panel.logical.min.y);
        let bottom = rect.max.y.min(panel.logical.max.y);
        if right <= left || bottom <= top {
            return None;
        }
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for x in [left, right].into_iter().chain(
            geometry
                .uvs
                .chunks_exact(2)
                .map(|column| panel.logical.min.x + column[0][0] * panel.logical.width())
                .filter(|x| *x > left && *x < right),
        ) {
            for y in [top, bottom] {
                if let Some(point) = self.window_point(panel, Vec2::new(x, y)) {
                    min = Vec2::new(min.x.min(point.x), min.y.min(point.y));
                    max = Vec2::new(max.x.max(point.x), max.y.max(point.y));
                }
            }
        }
        min = Vec2::new(
            min.x.max(self.viewport.min.x),
            min.y.max(self.viewport.min.y),
        );
        max = Vec2::new(
            max.x.min(self.viewport.max.x),
            max.y.min(self.viewport.max.y),
        );
        (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
    }
    pub fn window_point(&self, panel: &WorldUiPanel, logical: Vec2) -> Option<Vec2> {
        let WorldUiPanelGeometry::Surface(geometry) = &panel.geometry else {
            return None;
        };
        let uv = [
            f64::from((logical.x - panel.logical.min.x) / panel.logical.width()),
            f64::from((logical.y - panel.logical.min.y) / panel.logical.height()),
        ];
        let world = geometry.world_at_uv(panel.placement.world, uv)?;
        if panel.placement.section_plane.is_some_and(|s| {
            world.iter().zip(s.plane).map(|(a, b)| a * b).sum::<f64>() + s.plane[3] < 0.
        }) {
            return None;
        }
        let [x, y] = self
            .camera
            .project_point(world, [self.viewport.width(), self.viewport.height()])?;
        Some(self.viewport.min + Vec2::new(x, y))
    }
}
impl WorldUiPanel {
    pub fn logical_at(&self, uv: [f64; 2]) -> Vec2 {
        self.logical.min
            + Vec2::new(
                uv[0] as f32 * self.logical.width(),
                uv[1] as f32 * self.logical.height(),
            )
    }
}
