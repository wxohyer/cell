//! 发射器按当前选择反查独立力场和碰撞体。
use super::*;
use cell_3d::effects::{
    CollisionResponse, FireObjectKind, ForceEmitter, MAX_EFFECT_COLLIDERS, MAX_EFFECT_FORCES,
};

const RESPONSES: [(CollisionResponse, &str); 4] = [
    (CollisionResponse::Bounce, "反弹"),
    (CollisionResponse::Slide, "滑动"),
    (CollisionResponse::Stick, "停留"),
    (CollisionResponse::Destroy, "销毁"),
];

struct CollisionControls {
    section: WidgetId,
    response: WidgetId,
}

impl CollisionControls {
    fn new(body: &mut eui::VBox, numbers: &mut Vec<(FieldSpec, WidgetId)>) -> Self {
        let mut group = inspector_vbox();
        let response = add_select_row(&mut group, "碰撞响应");
        for (label, field) in [
            ("反弹系数", NumField::Emitter(EmitterField::Restitution)),
            ("摩擦系数", NumField::Emitter(EmitterField::Friction)),
        ] {
            add_num_row(
                &mut group,
                numbers,
                label,
                fspec(field, 0., 1., 0.01, false),
                None,
            );
        }
        Self {
            section: push_vis(body, Box::new(group), false),
            response,
        }
    }
    fn refresh(&self, scene: &mut eui::UiScene, inspector: &ParticleInspector) {
        let Some(response) = inspector.collision_response() else {
            set_vis(scene, self.section, false);
            return;
        };
        set_vis(scene, self.section, true);
        let generation = inspector.option_generation;
        let options = RESPONSES
            .iter()
            .enumerate()
            .map(|(i, (_, label))| eui::SelectOption::new(format!("{generation}:{i}"), *label))
            .collect();
        let selected = RESPONSES
            .iter()
            .position(|&(value, _)| value == response)
            .map(|i| format!("{generation}:{i}"));
        set_select(
            scene,
            self.response,
            options,
            selected.as_deref(),
            inspector.is_writable(),
        );
    }
}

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
    collision: Option<CollisionControls>,
    rows: Vec<(WidgetId, WidgetId)>,
}

impl BindingList {
    pub(super) fn new(
        root: &mut eui::VBox,
        kind: BindingKind,
        numbers: &mut Vec<(FieldSpec, WidgetId)>,
    ) -> Self {
        let (key, title, limit) = match kind {
            BindingKind::Force => ("force_bindings", "作用力场", MAX_EFFECT_FORCES),
            BindingKind::Collider => ("collider_bindings", "碰撞体", MAX_EFFECT_COLLIDERS),
        };
        let mut body = inspector_vbox();
        let collision = matches!(kind, BindingKind::Collider)
            .then(|| CollisionControls::new(&mut body, numbers));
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
            collision,
            rows,
        }
    }

    pub(super) fn owns_response(&self, source: WidgetId) -> bool {
        self.collision
            .as_ref()
            .is_some_and(|c| c.response == source)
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
        if let Some(controls) = &self.collision {
            controls.refresh(scene, inspector);
        }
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
                let incompatible = matches!(self.kind, BindingKind::Collider)
                    && object.motion.is_some()
                    && matches!(target, ForceEmitter::Particle(_));
                let label = if incompatible {
                    format!("{}（移动碰撞体仅支持烟火）", object.name)
                } else if object.enabled {
                    object.name.clone()
                } else {
                    format!("{}（已停用）", object.name)
                };
                if cb.label() != label {
                    cb.set_label(label);
                }
                cb.set_checked(checked);
                cb.set_enabled(supported && (!incompatible || checked) && inspector.is_writable());
            });
        }
    }
}

impl ParticleInspector {
    fn collision_response(&self) -> Option<CollisionResponse> {
        let ParticleSelection::Emitter(index) = self.selected else {
            return None;
        };
        Some(self.draft.as_ref()?.emitter(index)?.collision.response)
    }

    pub fn collision_response_select(&self) -> Option<WidgetId> {
        self.collision_response()?;
        Some(self.systems.collider_bindings.collision.as_ref()?.response)
    }

    pub(super) fn number_applicable(&self, field: NumField) -> bool {
        match field {
            NumField::Emitter(EmitterField::Restitution) => {
                self.collision_response() == Some(CollisionResponse::Bounce)
            }
            NumField::Emitter(EmitterField::Friction) => matches!(
                self.collision_response(),
                Some(CollisionResponse::Bounce | CollisionResponse::Slide)
            ),
            _ => true,
        }
    }

    pub(super) fn change_collision_response(&mut self, ui: &mut DeclarativeUi, action: &UiAction) {
        let ParticleSelection::Emitter(index) = self.selected else {
            return;
        };
        let Some(&(response, _)) = system_panel::selection_index(action, self.option_generation)
            .and_then(|i| RESPONSES.get(i))
        else {
            return;
        };
        if self.editing.is_some() || self.collision_response() == Some(response) {
            return;
        }
        if let Some(emitter) = self.draft.as_mut().and_then(|a| a.emitter_mut(index)) {
            emitter.collision.response = response;
            self.mark_dirty();
            self.refresh(ui);
        }
    }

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
