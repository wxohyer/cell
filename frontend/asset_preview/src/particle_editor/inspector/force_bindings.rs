//! 发射器按当前选择反查独立力场和碰撞体。
use super::*;
use cell_3d::effects::{FireObjectKind, ForceEmitter, MAX_EFFECT_COLLIDERS, MAX_EFFECT_FORCES};

fn emitter(asset: &EffectAsset, selection: &ParticleSelection) -> Option<(ForceEmitter, bool)> {
    match *selection {
        ParticleSelection::Emitter(i) => {
            Some((ForceEmitter::Particle(asset.emitter(i)?.id.clone()), true))
        }
        ParticleSelection::FireObject(i, j) => {
            let system = asset.systems.get(i)?;
            let object = system.fire()?.objects.get(j)?;
            let FireObjectKind::Emitter(value) = &object.kind else {
                return None;
            };
            Some((
                ForceEmitter::Fire {
                    system: system.id.clone(),
                    object: object.id.clone(),
                },
                !value.burst_mode,
            ))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum BindingKind {
    Force,
    Collider,
}

pub(super) struct BindingList {
    kind: BindingKind,
    section: WidgetId,
    hint: WidgetId,
    rows: Vec<(WidgetId, WidgetId)>,
}

impl BindingList {
    pub(super) fn new(root: &mut eui::VBox, kind: BindingKind) -> Self {
        let (key, title, limit) = match kind {
            BindingKind::Force => ("force_bindings", "作用力场", MAX_EFFECT_FORCES),
            BindingKind::Collider => ("collider_bindings", "碰撞体", MAX_EFFECT_COLLIDERS),
        };
        let mut body = inspector_vbox();
        let hint = body.push(inspector_note_label(""));
        let rows = (0..limit)
            .map(|_| {
                let mut cb = eui::Checkbox::new("");
                cb.set_theme_style(|_, s| {
                    s.box_size = Vec2::splat(16.);
                    s.min_size = Vec2::new(18., 24.);
                    s.padding = Vec2::new(10., 2.);
                });
                let id = cb.id();
                let row = push_vis(&mut body, Box::new(cb), false);
                (row, id)
            })
            .collect();
        let mut panel = inspector_collapse();
        system_panel::section(&mut panel, key, title, body, true);
        let section = push_vis(root, Box::new(panel), false);
        Self {
            kind,
            section,
            hint,
            rows,
        }
    }

    pub(super) fn index(&self, source: WidgetId) -> Option<usize> {
        self.rows.iter().position(|&(_, id)| id == source)
    }

    pub(super) fn refresh(&self, scene: &mut eui::UiScene, inspector: &ParticleInspector) {
        let Some((asset, target, supported)) = inspector.draft.as_ref().and_then(|asset| {
            let (target, supported) = emitter(asset, &inspector.selected)?;
            Some((
                asset,
                target,
                supported || matches!(self.kind, BindingKind::Collider),
            ))
        }) else {
            set_vis(scene, self.section, false);
            return;
        };
        set_vis(scene, self.section, true);
        set_label(
            scene,
            self.hint,
            match self.kind {
                BindingKind::Force if !supported => "爆发发射器不支持力场，请切换为持续模式。",
                BindingKind::Force if asset.force_fields.is_empty() => {
                    "右键层级中的「力场」新建力场。"
                }
                BindingKind::Force => "勾选应用到此发射器的力场，可多选。",
                BindingKind::Collider if asset.colliders.is_empty() => {
                    "右键资源槽中的「碰撞体」新建碰撞体。"
                }
                BindingKind::Collider => "勾选参与碰撞的碰撞体，可多选。",
            },
        );
        for (index, &(row, id)) in self.rows.iter().enumerate() {
            let item = match self.kind {
                BindingKind::Force => asset
                    .force_fields
                    .get(index)
                    .map(|force| (&force.object, force.emitters.contains(&target))),
                BindingKind::Collider => asset
                    .colliders
                    .get(index)
                    .map(|object| (object, asset.collider_selected(index, &target))),
            };
            set_vis(scene, row, item.is_some());
            let Some((object, checked)) = item else {
                continue;
            };
            scene.with_widget_mut_preserving_structure(id, |w| {
                let cb = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                let label = if object.enabled {
                    object.name.clone()
                } else {
                    format!("{}（已停用）", object.name)
                };
                if cb.label() != label {
                    cb.set_label(label);
                }
                cb.set_checked(checked);
                cb.set_enabled(supported && inspector.is_writable());
            });
        }
    }
}

impl ParticleInspector {
    /// 返回当前发射器上的力场复选框，供宿主定位与交互验收。
    pub fn force_checkbox(&self, index: usize) -> Option<WidgetId> {
        let asset = self.draft.as_ref()?;
        emitter(asset, &self.selected)?;
        asset.force_fields.get(index)?;
        self.systems.bindings.rows.get(index).map(|&(_, id)| id)
    }

    pub fn collider_checkbox(&self, index: usize) -> Option<WidgetId> {
        let asset = self.draft.as_ref()?;
        emitter(asset, &self.selected)?;
        asset.colliders.get(index)?;
        self.systems
            .collider_bindings
            .rows
            .get(index)
            .map(|&(_, id)| id)
    }

    pub(super) fn toggle_binding(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: BindingKind,
        index: usize,
        action: &UiAction,
    ) {
        let (UiActionKind::ValueChanged, UiActionValue::Bool(checked)) =
            (&action.kind, &action.value)
        else {
            return;
        };
        let Some(asset) = self.draft.as_mut() else {
            return;
        };
        let Some((target, supports_force)) = emitter(asset, &self.selected) else {
            return;
        };
        match kind {
            BindingKind::Collider => {
                if asset.collider_selected(index, &target) == *checked {
                    return;
                }
                if let Err(message) = asset.set_collider_selected(index, target, *checked) {
                    self.message = Some(message);
                    self.refresh(ui);
                    return;
                }
            }
            BindingKind::Force if !supports_force => return,
            BindingKind::Force => {
                let Some(force) = asset.force_fields.get_mut(index) else {
                    return;
                };
                if force.emitters.contains(&target) == *checked {
                    return;
                }
                if *checked {
                    force.emitters.push(target)
                } else {
                    force.emitters.retain(|item| *item != target);
                }
            }
        }
        self.mark_dirty();
        self.refresh(ui);
    }
}
