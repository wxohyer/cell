//! 将 EUI 层级操作转成当前试炼会话的对象编辑。

use anyhow::{Context, Result, ensure};
use cell_fire_lab::library::{
    handles::{AnalyticCollider, ObjectId},
    options::ForceField,
};
use cell_icons::IconRef;
use eui::{
    ContextMenu, Modal, TextInput, TreeView, UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    WidgetId,
};
use eui_winit::EuiApplication;
use math::{Rect, Vec2};

use crate::{FireEditor, Selection, hierarchy_icons};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObjectKind {
    Emitter,
    Force,
    Collider,
}

impl ObjectKind {
    pub(crate) const ALL: [Self; 3] = [Self::Emitter, Self::Force, Self::Collider];

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Emitter => "emitters",
            Self::Force => "forces",
            Self::Collider => "colliders",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Emitter => "发射器",
            Self::Force => "力场",
            Self::Collider => "碰撞体",
        }
    }

    pub(crate) fn icon(self) -> IconRef {
        match self {
            Self::Emitter => hierarchy_icons::FLAME,
            Self::Force => hierarchy_icons::WIND,
            Self::Collider => hierarchy_icons::BOX,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ObjectKey {
    pub(crate) kind: ObjectKind,
    pub(crate) id: ObjectId,
}

impl ObjectKey {
    pub(crate) fn parse(key: &str) -> Option<Self> {
        let (group, id) = key.split_once('/')?;
        let kind = ObjectKind::ALL
            .into_iter()
            .find(|kind| kind.group() == group)?;
        Some(Self {
            kind,
            id: id.parse().ok()?,
        })
    }

    pub(crate) fn tree_key(self) -> String {
        format!("{}/{}", self.kind.group(), self.id)
    }
}

pub(crate) struct HierarchyEdit {
    add_button: WidgetId,
    add_menu: WidgetId,
    object_menu: WidgetId,
    rename_dialog: WidgetId,
    name: WidgetId,
    confirm: WidgetId,
    cancel: WidgetId,
    menu_target: Option<ObjectKey>,
    rename_target: Option<ObjectKey>,
}

impl HierarchyEdit {
    pub(crate) fn new(id: impl Fn(&str) -> WidgetId) -> Self {
        Self {
            add_button: id("hierarchy-add"),
            add_menu: id("hierarchy-add-menu"),
            object_menu: id("hierarchy-object-menu"),
            rename_dialog: id("hierarchy-rename"),
            name: id("hierarchy-name"),
            confirm: id("hierarchy-confirm"),
            cancel: id("hierarchy-cancel"),
            menu_target: None,
            rename_target: None,
        }
    }
}

impl FireEditor {
    pub(crate) fn hierarchy_objects(&self, kind: ObjectKind) -> &[(ObjectId, String)] {
        match kind {
            ObjectKind::Emitter => &self.emitters,
            ObjectKind::Force => &self.forces,
            ObjectKind::Collider => &self.colliders,
        }
    }

    fn hierarchy_objects_mut(&mut self, kind: ObjectKind) -> &mut Vec<(ObjectId, String)> {
        match kind {
            ObjectKind::Emitter => &mut self.emitters,
            ObjectKind::Force => &mut self.forces,
            ObjectKind::Collider => &mut self.colliders,
        }
    }

    fn object_name(&self, key: ObjectKey) -> Option<&str> {
        self.hierarchy_objects(key.kind)
            .iter()
            .find(|(id, _)| *id == key.id)
            .map(|(_, name)| name.as_str())
    }

    fn check_object_budget(&self, kind: ObjectKind) -> Result<()> {
        ensure!(
            self.hierarchy_objects(kind).len() < 32,
            "每组最多包含 32 个对象"
        );
        Ok(())
    }

    fn add_hierarchy_object(&mut self, command: &str) -> Result<ObjectKey> {
        use ObjectKind::{Collider, Emitter, Force};
        let (kind, label) = match command {
            "emitter" => (Emitter, "发射器"),
            "wind" => (Force, "风"),
            "turbulence" => (Force, "湍流"),
            "vortex" => (Force, "涡旋"),
            "radial" => (Force, "径向力"),
            "box" => (Collider, "盒形碰撞体"),
            "sphere" => (Collider, "球形碰撞体"),
            _ => anyhow::bail!("未知的添加操作"),
        };
        self.check_object_budget(kind)?;
        let target = (self.selection == Selection::Emitter
            && !self.lab.preview_emitter().burst_mode)
            .then(|| self.emitters.get(self.emitter).map(|(id, _)| *id))
            .flatten();
        let id = match command {
            "emitter" => self.lab.add_preview_emitter(),
            "box" => self
                .lab
                .add_preview_collider(AnalyticCollider::Box { size: [0.8; 3] }),
            "sphere" => self
                .lab
                .add_preview_collider(AnalyticCollider::Sphere { radius: 0.4 }),
            command => self.lab.add_preview_force(
                match command {
                    "wind" => ForceField::Wind {
                        direction: [1.0, 0.0, 0.0],
                        strength: 0.5,
                    },
                    "turbulence" => ForceField::Turbulence {
                        strength: 1.0,
                        scale: 3.0,
                    },
                    "vortex" => ForceField::Vortex {
                        center: [0.0; 3],
                        axis: [0.0, 1.0, 0.0],
                        strength: 1.0,
                        radius: 2.0,
                        lift: 0.0,
                        inward: 0.0,
                    },
                    "radial" => ForceField::Radial {
                        center: [0.0; 3],
                        strength: 1.0,
                        radius: 2.0,
                    },
                    _ => unreachable!("添加命令已校验"),
                },
                target,
            ),
        }?;
        self.hierarchy_objects_mut(kind).push((id, label.into()));
        Ok(ObjectKey { kind, id })
    }

    fn duplicate_hierarchy_object(&mut self, key: ObjectKey) -> Result<ObjectKey> {
        self.check_object_budget(key.kind)?;
        let name = format!("{} 副本", self.object_name(key).context("对象已不存在")?);
        let id = self.lab.duplicate_preview_object(key.id)?;
        self.hierarchy_objects_mut(key.kind).push((id, name));
        Ok(ObjectKey { id, ..key })
    }

    fn remove_hierarchy_object(&mut self, key: ObjectKey) -> Result<()> {
        let objects = self.hierarchy_objects(key.kind);
        let index = objects
            .iter()
            .position(|(id, _)| *id == key.id)
            .context("对象已不存在")?;
        ensure!(self.lab.remove_preview_object(key.id), "对象已不存在");
        let objects = self.hierarchy_objects_mut(key.kind);
        objects.remove(index);
        let fallback = objects.first().map(|(id, _)| *id);
        // 删掉当前对象时切到同组首项，清空最后一项后仍可继续运行和添加。
        match key.kind {
            ObjectKind::Emitter => {
                if self.emitter == index {
                    self.emitter = 0;
                    if let Some(id) = fallback {
                        self.lab.select_preview_emitter(id);
                    }
                } else if self.emitter > index {
                    self.emitter -= 1;
                }
            }
            ObjectKind::Force => {
                if self.force == index {
                    self.force = 0;
                    if let Some(id) = fallback {
                        self.lab.select_preview_force(id);
                    }
                } else if self.force > index {
                    self.force -= 1;
                }
            }
            ObjectKind::Collider => {}
        }
        Ok(())
    }

    pub(crate) fn select_after_edit(&mut self, selected: Option<ObjectKey>) {
        self.project_hierarchy(selected, true);
        if let Some(key) = selected {
            self.select_hierarchy(&key.tree_key());
        } else {
            self.selection = Selection::Simulation;
            self.project_objects();
            self.inspector.reset(&mut self.lab);
        }
        self.inspector.project(&mut self.lab, self.selection);
    }

    pub(crate) fn open_hierarchy_menu(&mut self, menu: WidgetId, position: Vec2) {
        let bounds = self.runtime().scene().root().bounds();
        let opened = self
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(menu, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ContextMenu>()
                    .expect("层级菜单")
                    .open_at(position, bounds)
            });
        if opened == Some(true) {
            self.runtime_mut().focus_widget(menu);
        }
    }

    fn widget_bounds(&self, id: WidgetId) -> Option<Rect> {
        self.runtime()
            .scene()
            .with_widget(id, |widget| widget.bounds())
    }

    pub(crate) fn hierarchy_menu_command(&self, action: &UiAction) -> Option<String> {
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::StableId(id)),
            ..
        } = action.value
        else {
            return None;
        };
        self.runtime()
            .scene()
            .with_widget(action.source, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ContextMenu>()?
                    .items()
                    .iter()
                    .find(|item| item.id == id && item.enabled)?
                    .key
                    .clone()
            })
            .flatten()
    }

    fn set_rename_visible(&mut self, visible: bool) {
        let dialog = self.hierarchy_edit.rename_dialog;
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(dialog, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .expect("重命名对话框")
                    .set_visible(visible);
            });
    }

    fn begin_hierarchy_rename(&mut self, key: ObjectKey) -> Result<()> {
        let name = self.object_name(key).context("对象已不存在")?.to_owned();
        self.hierarchy_edit.rename_target = Some(key);
        self.set_rename_visible(true);
        let input = self.hierarchy_edit.name;
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .expect("对象名称");
                input.set_text_silent(name);
                input.select_all();
            });
        self.runtime_mut().focus_widget(input);
        Ok(())
    }

    fn finish_hierarchy_rename(&mut self) -> Result<()> {
        let key = self
            .hierarchy_edit
            .rename_target
            .context("未选择重命名对象")?;
        let name = self
            .runtime()
            .scene()
            .with_widget(self.hierarchy_edit.name, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .expect("对象名称")
                    .text()
                    .trim()
                    .to_owned()
            })
            .context("找不到对象名称")?;
        ensure!(
            !name.is_empty() && name.chars().count() <= 80,
            "名称须包含 1 到 80 个字符"
        );
        let (_, target) = self
            .hierarchy_objects_mut(key.kind)
            .iter_mut()
            .find(|(id, _)| *id == key.id)
            .context("对象已不存在")?;
        *target = name;
        self.hierarchy_edit.rename_target = None;
        self.set_rename_visible(false);
        self.select_after_edit(Some(key));
        let tree = self.hierarchy;
        self.runtime_mut().focus_widget(tree);
        Ok(())
    }

    pub(crate) fn close_hierarchy_menu(&mut self, menu: WidgetId) {
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(menu, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ContextMenu>()
                    .expect("层级菜单")
                    .set_visible(false);
            });
    }

    pub(crate) fn close_hierarchy_overlays(&mut self) {
        for menu in [
            self.hierarchy_edit.add_menu,
            self.hierarchy_edit.object_menu,
        ] {
            self.close_hierarchy_menu(menu);
        }
        self.hierarchy_edit.menu_target = None;
        self.hierarchy_edit.rename_target = None;
        self.set_rename_visible(false);
    }

    pub(crate) fn is_hierarchy_confirmation(&self, action: &UiAction) -> bool {
        action.source == self.hierarchy_edit.confirm && action.kind == UiActionKind::Activated
    }

    pub(crate) fn route_hierarchy_edit(&mut self, action: &UiAction) -> bool {
        let source = action.source;
        let edit = &self.hierarchy_edit;
        let result = if source == edit.add_button && action.kind == UiActionKind::Activated {
            if let Some(bounds) = self.widget_bounds(source) {
                self.open_hierarchy_menu(edit.add_menu, Vec2::new(bounds.max.x, bounds.max.y));
            }
            Ok(())
        } else if source == self.hierarchy
            && matches!(
                action.kind,
                UiActionKind::Custom | UiActionKind::ContextRequested
            )
        {
            if let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
                && let Some(target) = ObjectKey::parse(key)
                && self.object_name(target).is_some()
            {
                let row = self
                    .runtime()
                    .scene()
                    .with_widget(source, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<TreeView>()?
                            .row_bounds_for_key(key)
                    })
                    .flatten();
                if let Some(row) = row {
                    let menu = edit.object_menu;
                    self.hierarchy_edit.menu_target = Some(target);
                    self.open_hierarchy_menu(menu, row.max);
                }
            }
            Ok(())
        } else if source == edit.add_menu && action.kind == UiActionKind::SelectionChanged {
            let Some(command) = self.hierarchy_menu_command(action) else {
                return true;
            };
            self.close_hierarchy_menu(source);
            let add = self.hierarchy_edit.add_button;
            self.runtime_mut().focus_widget(add);
            self.add_hierarchy_object(&command)
                .map(|key| self.select_after_edit(Some(key)))
        } else if source == edit.object_menu && action.kind == UiActionKind::SelectionChanged {
            let Some(command) = self.hierarchy_menu_command(action) else {
                return true;
            };
            self.close_hierarchy_menu(source);
            let tree = self.hierarchy;
            self.runtime_mut().focus_widget(tree);
            let Some(key) = self.hierarchy_edit.menu_target.take() else {
                return true;
            };
            match command.as_str() {
                "rename" => self.begin_hierarchy_rename(key),
                "duplicate" => self
                    .duplicate_hierarchy_object(key)
                    .map(|key| self.select_after_edit(Some(key))),
                "delete" => self.remove_hierarchy_object(key).map(|()| {
                    let selected = self
                        .runtime()
                        .scene()
                        .with_widget(self.hierarchy, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<TreeView>()?
                                .state()
                                .selected_key
                                .as_deref()
                                .and_then(ObjectKey::parse)
                        })
                        .flatten()
                        .filter(|selected| {
                            *selected != key && self.object_name(*selected).is_some()
                        });
                    self.select_after_edit(selected);
                }),
                _ => Ok(()),
            }
        } else if (source == edit.confirm && action.kind == UiActionKind::Activated)
            || (source == edit.name && action.kind == UiActionKind::Submitted)
        {
            self.finish_hierarchy_rename()
        } else if (source == edit.cancel && action.kind == UiActionKind::Activated)
            || (source == edit.rename_dialog && action.kind == UiActionKind::Dismissed)
        {
            self.hierarchy_edit.rename_target = None;
            self.set_rename_visible(false);
            let tree = self.hierarchy;
            self.runtime_mut().focus_widget(tree);
            Ok(())
        } else {
            return false;
        };
        if let Err(error) = result {
            self.lab.report_preview_error(error);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu_action(editor: &FireEditor, menu: WidgetId, key: &str) -> UiAction {
        let (index, id) = editor
            .runtime()
            .scene()
            .with_widget(menu, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ContextMenu>()
                    .unwrap()
                    .items()
                    .iter()
                    .enumerate()
                    .find_map(|(index, item)| {
                        (item.key.as_deref() == Some(key)).then_some((index, item.id))
                    })
                    .unwrap()
            })
            .unwrap();
        UiAction::new(menu, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::StableId(id)),
        })
    }

    #[test]
    fn hierarchy_actions_add_duplicate_rename_and_delete_stable_objects() {
        let mut editor = FireEditor::init();
        for (command, kind) in [
            ("emitter", ObjectKind::Emitter),
            ("vortex", ObjectKind::Force),
            ("sphere", ObjectKind::Collider),
        ] {
            let initial_count = editor.hierarchy_objects(kind).len();
            let add = menu_action(&editor, editor.hierarchy_edit.add_menu, command);
            assert!(editor.route(&add));
            let id = editor.hierarchy_objects(kind).last().unwrap().0;
            let source = ObjectKey { kind, id };
            editor.hierarchy_edit.menu_target = Some(source);
            let duplicate = menu_action(&editor, editor.hierarchy_edit.object_menu, "duplicate");
            assert!(editor.route(&duplicate));
            let copy = ObjectKey {
                kind,
                id: editor.hierarchy_objects(kind).last().unwrap().0,
            };
            assert_ne!(source, copy);
            assert_eq!(editor.hierarchy_objects(kind).len(), initial_count + 2);

            editor.hierarchy_edit.menu_target = Some(copy);
            let rename = menu_action(&editor, editor.hierarchy_edit.object_menu, "rename");
            assert!(editor.route(&rename));
            let input = editor.hierarchy_edit.name;
            editor
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(input, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TextInput>()
                        .unwrap()
                        .set_text_silent("已改名");
                });
            assert_ne!(editor.object_name(copy), Some("已改名"));
            assert!(editor.route(&UiAction::new(
                editor.hierarchy_edit.confirm,
                UiActionKind::Activated
            )));
            assert_eq!(editor.object_name(copy), Some("已改名"));

            editor.hierarchy_edit.menu_target = Some(source);
            let delete = menu_action(&editor, editor.hierarchy_edit.object_menu, "delete");
            assert!(editor.route(&delete));
            assert!(editor.object_name(source).is_none());
            assert_eq!(editor.object_name(copy), Some("已改名"));
        }

        for kind in [ObjectKind::Emitter, ObjectKind::Force] {
            while let Some((id, _)) = editor.hierarchy_objects(kind).last() {
                editor
                    .remove_hierarchy_object(ObjectKey { kind, id: *id })
                    .unwrap();
            }
        }
        editor.select_after_edit(None);
        editor.lab.campfire_settings();
        assert!(editor.hierarchy_objects(ObjectKind::Emitter).is_empty());
        assert!(editor.hierarchy_objects(ObjectKind::Force).is_empty());
    }
}
