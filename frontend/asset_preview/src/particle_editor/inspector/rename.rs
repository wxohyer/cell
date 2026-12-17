//! Rename the label in the parameter draft. All references keep their original LocalId.
use super::*;

impl ParticleInspector {
    pub fn rename_hierarchy_node(
        &mut self,
        ui: &mut DeclarativeUi,
        target: ParticleSelection,
        name: &str,
    ) -> bool {
        use ParticleSelection::*;
        if !self.is_writable() {
            return false;
        }
        let name = name.trim();
        let Some(old) = self
            .draft
            .as_ref()
            .and_then(|asset| target.editable_name(asset))
        else {
            return false;
        };
        if old == name {
            return false;
        }
        self.change_structure(ui, |asset, _| {
            if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
                return Err("名称不能为空、含控制字符或超过 128 字节".into());
            }
            let mut next = asset.clone();
            match target {
                Global => next.name = name.into(),
                System(i) => next.systems[i].name = name.into(),
                FireObject(i, j) => {
                    next.systems[i].fire_mut().ok_or("烟火对象已失效")?.objects[j].name =
                        name.into()
                }
                Force(i) => next.force_fields[i].object.name = name.into(),
                Collider(i) => next.colliders[i].name = name.into(),
                Emitter(i) => {
                    next.emitter_mut(i).ok_or("发射器已失效")?.display_name = Some(name.into())
                }
                Path(i) => next.paths[i].display_name = Some(name.into()),
                Anchor(i) => next.anchors[i].display_name = Some(name.into()),
                Resource(i) => next.resources[i].display_name = Some(name.into()),
                Surface(i) => next.surfaces[i].display_name = Some(name.into()),
                Volume(i) => next.volumes[i].display_name = Some(name.into()),
                AudioTrack(_) | CurveFolder | ForceField | ColliderFolder | FluidBaffle(_) => {
                    return Err("该项不可重命名".into());
                }
            }
            next.validate().map_err(|e| e.to_string())?;
            *asset = next;
            Ok(target)
        })
    }
}
