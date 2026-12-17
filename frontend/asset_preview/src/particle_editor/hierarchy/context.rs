use super::*;
use eui::WidgetSurface;
use eui::widgets::MenuItem;

pub(super) fn rename_input() -> TextInput {
    let mut input = TextInput::new();
    input.set_enabled(false);
    input.set_submit_on_blur(true);
    input.set_theme_style(|_, style| {
        style.min_size = Vec2::ZERO;
        style.padding = Vec2::new(3., 0.);
        style.font_size = 13.;
    });
    input
}

impl EffectHierarchyDragHost {
    pub(super) fn layout_rename(&mut self) {
        let Some(key) = &self.rename_key else { return };
        let Some(slot) = self.tree().and_then(|tree| tree.label_bounds_for_key(key)) else {
            self.end_rename();
            return;
        };
        let offset = self.scroll.scroll_offset();
        let bounds = math::Rect::from_min_max(slot.min - offset, slot.max - offset);
        if self.rename.bounds() != bounds {
            self.rename.arrange_in_slot(bounds);
            self.dirty = true;
        }
    }

    pub(super) fn end_rename(&mut self) -> Option<String> {
        let key = self.rename_key.take()?;
        self.tree_mut()?.set_inline_edit_key(None);
        self.rename.set_enabled(false);
        self.rename.set_text_silent("");
        self.rename.layout(self.bounds.min, Vec2::ZERO);
        self.dirty = true;
        Some(key)
    }

    fn begin_rename(&mut self, key: &str, name: String) {
        self.menu.set_visible(false);
        self.rename_key = Some(key.to_owned());
        if let Some(tree) = self.tree_mut() {
            tree.set_inline_edit_key(Some(key));
        }
        self.rename.set_enabled(true);
        self.rename.set_text_silent(name);
        self.rename.select_all();
        self.layout_rename();
        self.dirty = true;
    }
}

impl ParticleSelection {
    pub(in crate::particle_editor) fn editable_name(&self, asset: &EffectAsset) -> Option<String> {
        use ParticleSelection::*;
        let name: &str = match *self {
            Global => &asset.name,
            System(i) => &asset.systems.get(i)?.name,
            FireObject(i, j) => &asset.systems.get(i)?.fire()?.objects.get(j)?.name,
            Force(i) => &asset.force_fields.get(i)?.object.name,
            Collider(i) => &asset.colliders.get(i)?.name,
            Emitter(i) => return Some(emitter_name(asset, &asset.emitter(i)?.id)),
            Path(i) => {
                let p = asset.paths.get(i)?;
                p.display_name.as_deref().unwrap_or(p.id.as_str())
            }
            Anchor(i) => {
                let a = asset.anchors.get(i)?;
                a.display_name.as_deref().unwrap_or(a.id.as_str())
            }
            Surface(i) => {
                let s = asset.surfaces.get(i)?;
                s.display_name.as_deref().unwrap_or(s.id.as_str())
            }
            Volume(i) => {
                let v = asset.volumes.get(i)?;
                v.display_name.as_deref().unwrap_or(v.id.as_str())
            }
            Resource(i) => {
                let r = asset.resources.get(i)?;
                r.display_name.as_deref().unwrap_or(r.id.as_str())
            }
            FluidBaffle(_) | AudioTrack(_) | CurveFolder | ColliderFolder | ForceField => {
                return None;
            }
        };
        Some(name.to_owned())
    }
}

impl ParticleHierarchyPanel {
    /// A late menu event must never be resolved against another document or draft.
    pub fn sync_source(
        &mut self,
        scene: &mut UiScene,
        inspector: &super::super::ParticleInspector,
    ) {
        let source = inspector.hierarchy_source();
        if self.source != source {
            self.dismiss_context(scene);
            self.source = source;
        }
    }

    pub fn dismiss_context(&self, scene: &mut UiScene) {
        scene.with_widget_mut_preserving_structure(self.drag_host, |w| {
            let host = w
                .as_any_mut()
                .downcast_mut::<EffectHierarchyDragHost>()
                .unwrap();
            host.end_rename();
            host.menu.set_visible(false);
            let _ = host.menu.set_items(Vec::new());
        });
    }

    pub fn context_action(
        &self,
        scene: &mut UiScene,
        asset: &EffectAsset,
        action: &UiAction,
    ) -> Option<ParticleHierarchyAction> {
        use ParticleHierarchyAction::*;
        if action.source == self.rename {
            if action.kind != UiActionKind::Submitted {
                return Some(Handled);
            }
            let key = scene
                .with_widget_mut_preserving_structure(self.drag_host, |w| {
                    w.as_any_mut()
                        .downcast_mut::<EffectHierarchyDragHost>()?
                        .end_rename()
                })
                .flatten()?;
            if scene.focused_widget() == Some(self.rename) {
                scene.request_focus(self.tree);
            }
            if self.last_key.as_ref()?.writable
                && let UiActionValue::Text(text) = &action.value
                && let Some(target) = ParticleSelection::from_key(&key, asset)
            {
                return Some(RenameNode(target, text.clone()));
            }
            return Some(Handled);
        }
        if action.source == self.menu {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::StableId(id)),
                ..
            } = action.value
            else {
                return Some(ParticleHierarchyAction::Handled);
            };
            if action.kind != UiActionKind::SelectionChanged {
                return Some(ParticleHierarchyAction::Handled);
            }
            let writable = self.last_key.as_ref()?.writable;
            let Some(key) = scene
                .with_widget(self.menu, |w| {
                    w.as_any()
                        .downcast_ref::<eui::ContextMenu>()?
                        .items()
                        .iter()
                        .find(|item| item.id == id && item.is_actionable())?
                        .key
                        .clone()
                })
                .flatten()
            else {
                return (!writable).then_some(Handled);
            };
            if let Some(row) = key.strip_prefix("jump-blueprint/") {
                return Some(match ParticleSelection::from_key(row, asset) {
                    Some(target @ ParticleSelection::AudioTrack(_)) => JumpToBlueprint(target),
                    _ => Handled,
                });
            }
            if !writable {
                return Some(Handled);
            }
            match key.as_str() {
                "new-particles" => return Some(AddSystem(SystemTemplate::ParticleSystem)),
                "new-fire" => return Some(AddSystem(SystemTemplate::FireSimulation)),
                "new-fluid" => return Some(AddSystem(SystemTemplate::FluidSystem)),
                "new-anchor" => return Some(AddAnchor),
                _ => {}
            }
            if let Some((command, target_key)) = key.split_once('/')
                && let Some(target) = ParticleSelection::from_key(target_key, asset)
            {
                return Some(match command {
                    "clear-audio" => match target {
                        ParticleSelection::AudioTrack(id) => ClearAudio(id),
                        _ => Handled,
                    },
                    "rename" => {
                        let name = target.editable_name(asset)?;
                        scene.with_widget_mut_preserving_structure(self.drag_host, |w| {
                            w.as_any_mut()
                                .downcast_mut::<EffectHierarchyDragHost>()
                                .unwrap()
                                .begin_rename(target_key, name);
                        });
                        scene.request_focus(self.rename);
                        Handled
                    }
                    "delete" => DeleteNode(target),
                    "new-emitter" => AddEmitterTo(target),
                    "fire-emitter" => AddFireObjectTo(target, FireObjectType::Emitter),
                    "fire-collider" => AddFireObjectTo(target, FireObjectType::Collider),
                    _ => Handled,
                });
            }
            if key == "new-path" {
                return Some(ParticleHierarchyAction::AddPath);
            }
            if key == "new-nurbs" {
                return Some(ParticleHierarchyAction::AddNurbs);
            }
            if let Some(kind) = key.strip_prefix("collider:") {
                let primitive = match kind {
                    "box" => ColliderPrimitive::Box,
                    "sphere" => ColliderPrimitive::Sphere,
                    "ellipsoid" => ColliderPrimitive::Ellipsoid,
                    _ => return None,
                };
                return Some(
                    if asset.colliders.len() < cell_3d::effects::MAX_EFFECT_COLLIDERS {
                        ParticleHierarchyAction::CreateCollider(primitive)
                    } else {
                        ParticleHierarchyAction::Handled
                    },
                );
            }
            let index: usize = key.strip_prefix("force:")?.parse().ok()?;
            return Some(
                if index < FORCE_KINDS.len()
                    && asset.force_fields.len() < cell_3d::effects::MAX_EFFECT_FORCES
                {
                    ParticleHierarchyAction::CreateForce(index)
                } else {
                    ParticleHierarchyAction::Handled
                },
            );
        }
        if action.source != self.tree || action.kind != UiActionKind::ContextRequested {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return None;
        };
        let writable = self.last_key.as_ref()?.writable;
        let target = ParticleSelection::from_key(key, asset);
        let group = match target {
            Some(ParticleSelection::Path(_)) => "group:paths",
            Some(ParticleSelection::Collider(_)) => "group:colliders",
            Some(ParticleSelection::Force(_)) => "field:wind",
            Some(ParticleSelection::Anchor(_)) => "group:anchors",
            _ => key.as_str(),
        };
        let mut items: Vec<MenuItem> = match group {
            "group:colliders" => [
                ("新建盒形碰撞体", "collider:box", COLLIDER_BOX),
                ("新建球形碰撞体", "collider:sphere", COLLIDER_SPHERE),
                ("新建椭球碰撞体", "collider:ellipsoid", COLLIDER_ELLIPSOID),
            ]
            .into_iter()
            .map(|(title, key, icon)| {
                let mut item = MenuItem::new(title)
                    .with_key(key)
                    .with_icon_ref(IconRef::from_static(icon));
                item.enabled =
                    writable && asset.colliders.len() < cell_3d::effects::MAX_EFFECT_COLLIDERS;
                item
            })
            .collect(),
            "group:paths" => {
                let used: usize = asset.paths.iter().map(|path| path.segments.len()).sum();
                // The default Scene Path spans one NURBS knot interval sampled into four cubic segments.
                [
                    (
                        "新建 Bézier 曲线",
                        "new-path",
                        "cell/resources/curve-bezier",
                        1,
                    ),
                    (
                        "新建 NURBS 路径",
                        "new-nurbs",
                        "cell/resources/curve-nurbs",
                        4,
                    ),
                ]
                .into_iter()
                .map(|(title, key, icon, required)| {
                    let mut item = MenuItem::new(title)
                        .with_key(key)
                        .with_icon_ref(IconRef::from_static(icon));
                    item.enabled = writable && asset.paths.len() < 8 && used + required <= 64;
                    item
                })
                .collect()
            }
            "field:wind" => FORCE_KINDS
                .into_iter()
                .enumerate()
                .map(|(i, label)| {
                    let mut item = MenuItem::new(format!("新建{label}力场"))
                        .with_icon_ref(IconRef::from_static(FORCE_ICONS[i]))
                        .with_key(format!("force:{i}"));
                    item.enabled =
                        writable && asset.force_fields.len() < cell_3d::effects::MAX_EFFECT_FORCES;
                    item
                })
                .collect(),
            _ => Vec::new(),
        };
        if matches!(target, Some(ParticleSelection::AudioTrack(_))) {
            items.push(MenuItem::new("定位蓝图节点").with_key(format!("jump-blueprint/{key}")));
            let mut remove = MenuItem::new("移除音轨")
                .with_danger(true)
                .with_key(format!("clear-audio/{key}"));
            remove.enabled = writable;
            items.push(remove);
        }
        let mut add = |title: &str, command: &str, enabled: bool| {
            let mut item = MenuItem::new(title).with_key(command);
            item.enabled = writable && enabled;
            items.push(item);
        };
        if group == "global" {
            let room = asset.systems.len() < MAX_EFFECT_SYSTEMS;
            add(
                "添加粒子系统",
                "new-particles",
                room && asset.emitter_count() < MAX_EFFECT_EMITTERS,
            );
            add(
                "添加烟火模拟",
                "new-fire",
                room && asset.fire_count() < MAX_FIRE_SYSTEMS,
            );
            add(
                "添加流体系统",
                "new-fluid",
                room && asset.fluid_count() < MAX_FLUID_SYSTEMS,
            );
        }
        if matches!(group, "global" | "group:anchors") {
            add("添加锚点", "new-anchor", asset.anchors.len() < 8);
        }
        if let Some(i) = target.as_ref().and_then(|s| s.system_index(asset))
            && let Some(system) = asset.systems.get(i)
        {
            if let Some(fire) = system.fire() {
                let space = fire.objects.len() < MAX_FIRE_OBJECTS;
                add("添加烟火发射器", &format!("fire-emitter/{key}"), space);
                add("添加烟火碰撞体", &format!("fire-collider/{key}"), space);
            } else if system.particles().is_some() {
                add(
                    "添加发射器",
                    &format!("new-emitter/{key}"),
                    asset.emitter_count() < MAX_EFFECT_EMITTERS
                        && asset
                            .resources
                            .iter()
                            .any(|r| r.kind == ResourceKind::Texture),
                );
            }
        }
        if let Some(target) = target
            && target.editable_name(asset).is_some()
        {
            if !items.is_empty() {
                items.push(MenuItem::separator());
            }
            let mut rename = MenuItem::new("重命名").with_key(format!("rename/{key}"));
            rename.enabled = writable;
            items.push(rename);
            if target != ParticleSelection::Global {
                let mut delete = MenuItem::new("删除")
                    .with_danger(true)
                    .with_key(format!("delete/{key}"));
                delete.enabled = writable
                    && !(matches!(target, ParticleSelection::Anchor(_))
                        && asset.anchors.len() <= 1);
                items.push(delete);
            }
        }
        if items.is_empty() {
            scene.with_widget_mut_preserving_structure(self.menu, |w| {
                if let Some(menu) = w.as_any_mut().downcast_mut::<eui::ContextMenu>() {
                    menu.set_visible(false);
                }
            });
            return None;
        }
        let row = self.resource_row_bounds(scene, key)?;
        let bounds = scene.root().bounds();
        scene.with_widget_mut_preserving_structure(self.menu, |w| {
            if let Some(menu) = w.as_any_mut().downcast_mut::<eui::ContextMenu>()
                && menu.set_items(items).is_ok()
            {
                menu.open_at(Vec2::new(row.min.x + 48., row.max.y), bounds);
            }
        });
        Some(ParticleHierarchyAction::Handled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ParticleHierarchyAction::*;
    use eui::UiInput;

    #[test]
    fn audio_rows_follow_the_sound_id_for_search_selection_jump_and_removal() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let mut asset = super::super::super::tests::sample_particle_asset();
        let clip = cell_3d::asset::AssetRef {
            asset: SystemIdGenerator.generate(),
            revision: None,
        };
        asset.preview_audio = Some(clip);
        for label in ["voice", "chime"] {
            asset.sounds.push(cell_3d::effects::EffectSound {
                id: LocalId::new(label).unwrap(),
                clip,
                name: format!("{label}.wav"),
                volume: 1.,
                looping: false,
            });
        }
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(320., 850.);
        scene.update(size, UiInput::default());
        let selected = ParticleSelection::from_key("audio:audio", &asset).unwrap();
        let row_key = "audio:chime";
        let id = asset.sounds[1].id.clone();
        let chime = ParticleSelection::AudioTrack(id.clone());
        panel.set_primary_audio_name(Some("Main.wav"));
        panel.set_query("wav".into());
        panel.sync(
            &mut scene,
            Some(&asset),
            &selected,
            &Default::default(),
            true,
        );
        scene.update(size, UiInput::default());
        scene.with_widget(panel.tree, |w| {
            let tree = w.as_any().downcast_ref::<TreeView>().unwrap();
            let rows = &tree.roots()[0].children[0].children;
            assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Main.wav", "voice.wav", "chime.wav"]);
            assert!(rows.iter().all(|r| matches!(&r.icon, Some(TreeNodeIcon::Ref(icon)) if icon.as_str() == "cell/resources/audio")));
        }).unwrap();
        let row_action = |kind| {
            UiAction::new(panel.tree, kind).with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(row_key.into())),
            })
        };
        assert_eq!(
            panel.action(Some(&asset), &row_action(UiActionKind::SelectionChanged)),
            Some(Select(chime.clone()))
        );
        let open = row_action(UiActionKind::ContextRequested);
        assert_eq!(
            panel.context_action(&mut scene, &asset, &open),
            Some(Handled)
        );
        let menu = |label: &str| {
            scene
                .with_widget(panel.menu, |w| {
                    let items = w
                        .as_any()
                        .downcast_ref::<eui::ContextMenu>()
                        .unwrap()
                        .items();
                    let (index, item) = items
                        .iter()
                        .enumerate()
                        .find(|(_, item)| item.label == label)
                        .unwrap();
                    UiAction::new(panel.menu, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index,
                            key: Some(UiSelectionKey::StableId(item.id)),
                        },
                    )
                })
                .unwrap()
        };
        let jump = menu("定位蓝图节点");
        let remove = menu("移除音轨");
        asset.sounds.reverse();
        assert_eq!(chime.clamp(&asset), chime);
        assert_eq!(
            panel.context_action(&mut scene, &asset, &jump),
            Some(JumpToBlueprint(chime.clone()))
        );
        assert_eq!(
            panel.context_action(&mut scene, &asset, &remove),
            Some(ClearAudio(id))
        );
        asset.sounds.remove(0);
        assert_ne!(chime.clamp(&asset), chime);
        assert_eq!(
            panel.context_action(&mut scene, &asset, &jump),
            Some(Handled)
        );
        assert_eq!(ParticleSelection::from_key(row_key, &asset), None);
    }

    #[test]
    fn hierarchy_context_right_click_targets_the_row_and_accepts_inline_text() {
        let mut asset = super::super::super::tests::sample_particle_asset();
        let selected = ParticleSelection::Emitter(0);
        let key = selected.key(&asset);
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(310., 700.);
        scene.update(size, UiInput::default());
        panel.sync(
            &mut scene,
            Some(&asset),
            &selected,
            &Default::default(),
            true,
        );
        scene.update(size, UiInput::default());
        let row = panel.resource_row_bounds(&scene, &key).unwrap();
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: (row.min + row.max) * 0.5,
                    pressed: true,
                    ..Default::default()
                }),
                secondary_pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in frame.actions {
            panel.context_action(&mut scene, &asset, &action);
        }
        let menu_action = |scene: &UiScene, label: &str| {
            scene
                .with_widget(panel.menu, |w| {
                    let menu = w.as_any().downcast_ref::<eui::ContextMenu>().unwrap();
                    assert!(menu.is_visible());
                    let (index, item) = menu
                        .items()
                        .iter()
                        .enumerate()
                        .find(|(_, i)| i.label == label)
                        .unwrap();
                    UiAction::new(panel.menu, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index,
                            key: Some(UiSelectionKey::StableId(item.id)),
                        },
                    )
                })
                .unwrap()
        };
        let add = menu_action(&scene, "添加发射器");
        let delete = menu_action(&scene, "删除");
        let rename = menu_action(&scene, "重命名");
        assert_eq!(
            panel.context_action(&mut scene, &asset, &add),
            Some(AddEmitterTo(selected.clone()))
        );
        assert_eq!(
            panel.context_action(&mut scene, &asset, &delete),
            Some(DeleteNode(selected.clone()))
        );
        assert_eq!(
            panel.context_action(&mut scene, &asset, &rename),
            Some(Handled)
        );
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(panel.rename));
        let cancelled = scene.update(
            size,
            UiInput {
                cancel: true,
                ..Default::default()
            },
        );
        for action in cancelled.actions {
            assert!(!matches!(
                panel.context_action(&mut scene, &asset, &action),
                Some(RenameNode(..))
            ));
        }
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(panel.tree));
        assert_eq!(
            panel.context_action(&mut scene, &asset, &rename),
            Some(Handled)
        );
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(panel.rename));
        let mut commands = Vec::new();
        for edit in [
            eui::TextEditState {
                select_all: true,
                ..Default::default()
            },
            eui::TextEditState {
                insert: Some("火星".into()),
                ..Default::default()
            },
            eui::TextEditState {
                submit: true,
                ..Default::default()
            },
        ] {
            let frame = scene.update(
                size,
                UiInput {
                    text_edit: Some(edit),
                    ..Default::default()
                },
            );
            for action in frame.actions {
                if let Some(command) = panel.context_action(&mut scene, &asset, &action)
                    && command != Handled
                {
                    commands.push(command);
                }
            }
        }
        assert_eq!(commands, [RenameNode(selected.clone(), "火星".into())]);
        assert!(asset.emitter(0).unwrap().display_name.is_none());
        asset.emitter_mut(0).unwrap().display_name = Some("火星".into());
        for search in ["火星", "core_sparks"] {
            let roots = build_tree_nodes(
                panel.tree,
                &asset,
                &selected,
                &Default::default(),
                search,
                &[],
            );
            let child = &roots[0].children[0];
            assert_eq!(child.key, key);
            assert_eq!(child.label, "火星");
        }
        panel.sync(
            &mut scene,
            Some(&asset),
            &selected,
            &Default::default(),
            false,
        );
        assert_eq!(
            panel.context_action(&mut scene, &asset, &delete),
            Some(Handled)
        );
        panel.sync(
            &mut scene,
            Some(&asset),
            &selected,
            &Default::default(),
            true,
        );
        assert!(panel.context_action(&mut scene, &asset, &delete).is_none());
    }
}
