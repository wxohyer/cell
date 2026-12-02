//! Mount authored spatial displays into the same run and owner graph as ordinary UI.
use super::*;
use cell_3d::projection::ProjectedComponentId;
use cell_3d::ui_surface::UiSurfaceInstance;

#[derive(Clone)]
pub(crate) struct WorldMount {
    pub scene: OwnerHandle,
    pub component: ProjectedComponentId,
    pub owner: OwnerHandle,
    pub node: Option<cell_ui::UiNodeId>,
    pub share: Option<cell_3d::asset::LocalId>,
    pub layout: (cell_resources::RuntimeAssetKey, [u32; 2], u8),
}

impl ApplicationRuntimeHost {
    pub(super) fn prepare_world_ui(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        let scene_key = self
            .scene_host
            .owner_asset(owner)
            .map_err(|e| e.to_string())?;
        let input = self.input.clone();
        let prepared = input.scenes.get(&scene_key).ok_or("missing frozen scene")?;
        let panels = self
            .scene_host
            .local_ui_surfaces(owner)
            .map_err(|e| e.to_string())?
            .iter()
            .filter(|p| {
                p.surface.source.is_some()
                    && !self
                        .world_mounts
                        .iter()
                        .any(|m| m.scene == owner && m.component == p.component)
            })
            .cloned()
            .collect::<Vec<_>>();
        for panel in panels {
            let display = &panel.surface;
            let Some(reference) = display.source else {
                continue;
            };
            let key = prepared
                .source
                .resolve_version(reference)
                .and_then(|v| prepared.versions.get(&v))
                .copied()
                .filter(|key| input.ui_documents.contains_key(key))
                .ok_or("world UI asset outside frozen run")?;
            let share = match &display.instance {
                UiSurfaceInstance::Independent => None,
                UiSurfaceInstance::Shared { key } => Some(key.clone()),
            };
            let ui = if let Some(existing) = self
                .world_mounts
                .iter()
                .find(|m| m.scene == owner && share.is_some() && m.share == share)
            {
                if existing.layout != (key, display.logical_size, display.pixels_per_logical_unit) {
                    return Err(
                        "shared UI displays require the same asset, layout size and pixel density"
                            .into(),
                    );
                }
                existing.owner
            } else {
                let child = session
                    .create_owner(OwnerKind::Ui, Some(owner))
                    .map_err(|e| e.to_string())?;
                let result = (|| {
                    let instance =
                        prepare_runtime_instance(input.as_ref(), key, session, self, child)?;
                    self.ui
                        .begin_world_mount(child, display.logical_size)
                        .map_err(|e| e.to_string())?;
                    let mounted = session.mount_owner(child, self);
                    self.ui.end_mount_plan();
                    mounted.map_err(|e| e.to_string())?;
                    self.prepare_runtime_children(session, child)?;
                    if let Some(instance) = instance {
                        session.start_startup(instance).map_err(|e| e.to_string())?;
                    }
                    Ok::<(), String>(())
                })();
                if let Err(error) = result {
                    let _ = session.destroy_owner(child, self);
                    return Err(error);
                }
                child
            };
            let driver = self.ui.driver_mut(ui).map_err(|e| e.to_string())?;
            driver
                .set_surface_pixel_scale(display.node, f32::from(display.pixels_per_logical_unit))
                .map_err(|e| e.to_string())?;
            driver
                .set_surface_export(display.node, true)
                .map_err(|e| e.to_string())?;
            self.world_mounts.push(WorldMount {
                scene: owner,
                component: panel.component,
                owner: ui,
                node: display.node,
                share,
                layout: (key, display.logical_size, display.pixels_per_logical_unit),
            });
            self.ui
                .arrange(
                    ui,
                    math::Vec2::new(
                        display.logical_size[0] as f32,
                        display.logical_size[1] as f32,
                    ),
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn world_ui_outputs(
        &self,
        scene: OwnerHandle,
    ) -> BTreeMap<ProjectedComponentId, (OwnerHandle, eui::UiSurfaceOutput)> {
        self.world_mounts
            .iter()
            .filter_map(|m| {
                let component = self
                    .scene_host
                    .surface_in_scene(scene, m.scene, m.component)?;
                let driver = self.ui.driver(m.owner).ok()?;
                let (view, id) = driver.surface_view(m.node)?;
                let mut output = driver.view_scene(view)?.surface_output(id)?;
                let offset = self.ui.surface_view_offset(m.owner, view)?;
                output.rect =
                    math::Rect::from_min_max(output.rect.min + offset, output.rect.max + offset);
                Some((component, (m.owner, output)))
            })
            .collect()
    }
}
