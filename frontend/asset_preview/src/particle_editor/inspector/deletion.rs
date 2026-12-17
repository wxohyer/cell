//! 层级、视口和属性按钮使用相同的删除语义与草稿历史。
use super::*;
use cell_3d::effects::fire_object_ops;

impl ParticleInspector {
    pub fn delete_selection(&mut self, ui: &mut DeclarativeUi) -> bool {
        self.delete_target(ui, self.path_edit_mode())
    }

    /// A hierarchy command always refers to the entire row, even in curve edit mode.
    pub fn delete_hierarchy_node(
        &mut self,
        ui: &mut DeclarativeUi,
        target: ParticleSelection,
    ) -> bool {
        if !self.is_writable()
            || self
                .draft
                .as_ref()
                .is_none_or(|d| target.clamp(d) != target)
        {
            return false;
        }
        self.set_selected(ui, target);
        self.delete_target(ui, false)
    }

    fn delete_target(&mut self, ui: &mut DeclarativeUi, point: bool) -> bool {
        use ParticleSelection::*;
        if !self.is_writable() || self.editing.is_some() || self.pre_edit_draft.is_some() {
            return false;
        }
        match self.selected {
            Global | AudioTrack(_) | CurveFolder | ForceField | ColliderFolder | FluidBaffle(_) => {
                return false;
            }
            Path(index) if point => return self.delete_path_point(ui, index),
            _ => {}
        }
        let changed = self.change_structure(ui, |asset, selection| {
            let next = match *selection {
                Emitter(i) => {
                    let parent = asset.emitter_system(i).ok_or("发射器已失效")?;
                    ops::delete_emitter(asset, i)?;
                    System(parent)
                }
                System(i) => {
                    ops::delete_system(asset, i)?;
                    Global
                }
                FireObject(i, j) => {
                    fire_object_ops::delete_in_effect(asset, i, j)?;
                    System(i)
                }
                Force(i) => {
                    asset.force_fields.get(i).ok_or("力场已失效")?;
                    asset.force_fields.remove(i);
                    ForceField
                }
                Collider(i) => {
                    ops::delete_collider(asset, i)?;
                    ColliderFolder
                }
                Path(i) => {
                    ops::delete_path(asset, i)?;
                    CurveFolder
                }
                Anchor(i) => {
                    ops::delete_anchor(asset, i)?;
                    Global
                }
                Resource(i) => {
                    ops::delete_resource(asset, i)?;
                    Global
                }
                Surface(i) | Volume(i) => {
                    let mut next = asset.clone();
                    if matches!(selection, Surface(_)) {
                        next.surfaces.get(i).ok_or("表面已失效")?;
                        next.surfaces.remove(i);
                    } else {
                        next.volumes.get(i).ok_or("体积层已失效")?;
                        next.volumes.remove(i);
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    *asset = next;
                    Global
                }
                Global | AudioTrack(_) | CurveFolder | ForceField | ColliderFolder
                | FluidBaffle(_) => {
                    return Err("该项不可删除".into());
                }
            };
            Ok(next)
        });
        if changed {
            self.burst_index = 0;
            self.size_key_index = 0;
            self.color_key_index = 0;
            self.vol_color_index = 0;
            self.path_seg_index = 0;
            self.path_point_index = 0;
        }
        changed
    }

    fn delete_path_point(&mut self, ui: &mut DeclarativeUi, index: usize) -> bool {
        let Some(asset) = self.draft.as_ref() else {
            return false;
        };
        let result = (|| -> Result<_, String> {
            let id = self
                .transform_target(asset)
                .and_then(|t| t.active_handle(asset))
                .and_then(|h| h.point_id())
                .ok_or("请选择原生曲线的控制点，旧版路径请使用删除段")?;
            let mut next = asset.clone();
            let curve = next.paths[index].curve.as_mut().ok_or("曲线已失效")?;
            // 路径要求单条连续样条。场景的溶解操作只移除该点，不切断内点两侧的路径。
            curve
                .dissolve_vertices(&[id].into())
                .map_err(|_| "曲线至少需要保留两个控制点")?;
            let count = curve.splines[0].point_count();
            ops::sync_scene_path(&mut next, index)?;
            next.validate().map_err(|e| e.to_string())?;
            Ok((next, count))
        })();
        let changed = match result {
            Ok((next, count)) => {
                self.retire_inputs(ui);
                self.path_seg_index = self.path_seg_index.min(count - 1);
                self.path_point_index = 0;
                self.draft = Some(next);
                self.mark_dirty();
                true
            }
            Err(message) => {
                self.message = Some(message);
                false
            }
        };
        self.refresh(ui);
        changed
    }
}
