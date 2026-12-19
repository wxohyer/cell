//! 发射器按当前选择反查独立力场和碰撞体。
use std::collections::BTreeSet;

use super::*;
use cell_3d::effects::{CollisionResponse, FireObjectKind, ForceEmitter};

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
    select_row: WidgetId,
    select: WidgetId,
}

impl BindingList {
    pub(super) fn new(
        root: &mut eui::VBox,
        kind: BindingKind,
        numbers: &mut Vec<(FieldSpec, WidgetId)>,
    ) -> Self {
        let (key, title) = match kind {
            BindingKind::Force => ("force_bindings", "作用力场"),
            BindingKind::Collider => ("collider_bindings", "碰撞体"),
        };
        let mut body = inspector_vbox();
        let collision = matches!(kind, BindingKind::Collider)
            .then(|| CollisionControls::new(&mut body, numbers));
        let hint = body.push(inspector_note_label(""));
        let mut select = inspector_select_widget();
        select.set_multiple(true);
        select.set_allow_clear(true);
        select.set_show_search(true);
        select.set_popup_row_limit(Some(8));
        let select_id = select.id();
        let select_row = push_vis(&mut body, Box::new(select), false);
        let mut panel = inspector_collapse();
        system_panel::section(&mut panel, key, title, body, true);
        let section = push_vis(root, Box::new(panel), false);
        Self {
            kind,
            section,
            hint,
            collision,
            select_row,
            select: select_id,
        }
    }

    pub(super) fn owns_response(&self, source: WidgetId) -> bool {
        self.collision
            .as_ref()
            .is_some_and(|c| c.response == source)
    }

    pub(super) fn owns_select(&self, source: WidgetId) -> bool {
        self.select == source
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
        let is_empty = match self.kind {
            BindingKind::Force => asset.force_fields.is_empty(),
            BindingKind::Collider => asset.colliders.is_empty(),
        };
        set_label(
            scene,
            self.hint,
            match self.kind {
                BindingKind::Force if !supported => "爆发发射器不支持力场，请切换为持续模式。",
                BindingKind::Force if is_empty => "右键层级中的「力场」新建力场。",
                BindingKind::Force => "选择应用到此发射器的力场，可多选。",
                BindingKind::Collider if is_empty => "右键资源槽中的「碰撞体」新建碰撞体。",
                BindingKind::Collider => "选择参与碰撞的碰撞体，可多选。",
            },
        );
        set_vis(scene, self.select_row, !is_empty);
        if is_empty {
            return;
        }
        let generation = inspector.option_generation;
        let mut options = Vec::new();
        let mut selected = Vec::new();
        let count = match self.kind {
            BindingKind::Force => asset.force_fields.len(),
            BindingKind::Collider => asset.colliders.len(),
        };
        for index in 0..count {
            let (object, checked) = match self.kind {
                BindingKind::Force => {
                    let force = &asset.force_fields[index];
                    (&force.object, force.emitters.contains(&target))
                }
                BindingKind::Collider => {
                    let object = &asset.colliders[index];
                    (object, asset.collider_selected(index, &target))
                }
            };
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
            let value = format!("{generation}:{index}");
            if checked {
                selected.push(value.clone());
            }
            options.push(
                eui::SelectOption::new(value, label).with_disabled(incompatible && !checked),
            );
        }
        let placeholder = match self.kind {
            BindingKind::Force => "请选择力场（可多选）",
            BindingKind::Collider => "请选择碰撞体（可多选）",
        };
        let enabled = supported && inspector.is_writable();
        scene.with_widget_mut_preserving_structure(self.select, |w| {
            let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            if select.options() != options {
                select.set_option_items(options);
            }
            let selected_refs: Vec<&str> = selected.iter().map(String::as_str).collect();
            select.set_values(&selected_refs);
            select.set_placeholder_override(Some(placeholder.to_string()));
            select.set_enabled(enabled);
        });
    }
}

fn parse_selection_set(action: &UiAction, expected_generation: u64) -> Option<BTreeSet<usize>> {
    match (&action.kind, &action.value) {
        (UiActionKind::Cleared, _) => Some(BTreeSet::new()),
        (UiActionKind::SelectionChanged, UiActionValue::SelectionSet { keys, .. }) => {
            let mut indices = BTreeSet::new();
            for key in keys {
                let UiSelectionKey::Text(text) = key else {
                    return None;
                };
                let (generation, value) = text.split_once(':')?;
                if generation.parse::<u64>().ok()? != expected_generation {
                    return None;
                }
                indices.insert(value.parse().ok()?);
            }
            Some(indices)
        }
        _ => None,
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

    /// 返回当前发射器上的作用力场多选下拉框，供宿主定位与交互验收。
    pub fn force_select(&self) -> Option<WidgetId> {
        let asset = self.draft.as_ref()?;
        emitter(asset, &self.selected)?;
        if asset.force_fields.is_empty() {
            return None;
        }
        Some(self.systems.bindings.select)
    }

    /// 返回当前发射器上的碰撞体多选下拉框，供宿主定位与交互验收。
    pub fn collider_select(&self) -> Option<WidgetId> {
        let asset = self.draft.as_ref()?;
        emitter(asset, &self.selected)?;
        if asset.colliders.is_empty() {
            return None;
        }
        Some(self.systems.collider_bindings.select)
    }

    pub(super) fn update_bindings(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: BindingKind,
        action: &UiAction,
    ) {
        let Some(selected) = parse_selection_set(action, self.option_generation) else {
            return;
        };
        let Some(asset) = self.draft.as_mut() else {
            return;
        };
        let Some((target, supports_force)) = emitter(asset, &self.selected) else {
            return;
        };
        let mut changed = false;
        match kind {
            BindingKind::Collider => {
                for index in 0..asset.colliders.len() {
                    let want = selected.contains(&index);
                    if asset.collider_selected(index, &target) == want {
                        continue;
                    }
                    if let Err(message) = asset.set_collider_selected(index, target.clone(), want) {
                        self.message = Some(message);
                        self.refresh(ui);
                        return;
                    }
                    changed = true;
                }
            }
            BindingKind::Force if !supports_force => return,
            BindingKind::Force => {
                for (index, force) in asset.force_fields.iter_mut().enumerate() {
                    let want = selected.contains(&index);
                    let has = force.emitters.contains(&target);
                    if has == want {
                        continue;
                    }
                    if want {
                        force.emitters.push(target.clone());
                    } else {
                        force.emitters.retain(|item| *item != target);
                    }
                    changed = true;
                }
            }
        }
        if changed {
            self.mark_dirty();
        }
        self.refresh(ui);
    }
}
