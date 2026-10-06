//! Stable dynamic Inspector rows mounted in the Workbench's one UiScene.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use eui::layout::{Align, LinearSlot};
use eui::{
    BuildOutput, DeclarativeError, UiAction, UiActionKind, UiScene, VBox, WidgetId, WidgetRef,
};

use crate::TemplateInstance;

/// `T` is the frontend's complete persistent target identity (normally a
/// SemanticRef). Revision and selection generation belong to the edit lease,
/// not this widget-reuse key.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FieldRowKey<T: Ord + Clone> {
    pub view: WidgetId,
    pub targets: Vec<T>,
    pub field: String,
    pub variant: String,
}

impl<T: Ord + Clone> FieldRowKey<T> {
    pub fn new(
        view: WidgetId,
        targets: impl IntoIterator<Item = T>,
        field: impl Into<String>,
        variant: impl Into<String>,
    ) -> Self {
        let mut targets = targets.into_iter().collect::<Vec<_>>();
        targets.sort();
        targets.dedup();
        Self {
            view,
            targets,
            field: field.into(),
            variant: variant.into(),
        }
    }
}

struct MountedRow {
    root: WidgetId,
    template: TemplateInstance,
}

/// Owns metadata for rows in one dedicated VBox. Reordering moves retained
/// Widgets directly; unchanged fields keep focus, cursor and IME state.
pub struct KeyedFieldRows<T: Ord + Clone> {
    container: WidgetId,
    stretch_rows: bool,
    rows: BTreeMap<FieldRowKey<T>, MountedRow>,
    order: Vec<FieldRowKey<T>>,
    widget_owner: HashMap<WidgetId, FieldRowKey<T>>,
}

impl<T: Ord + Clone> KeyedFieldRows<T> {
    pub fn new(container: WidgetId) -> Self {
        Self {
            container,
            stretch_rows: false,
            rows: BTreeMap::new(),
            order: Vec::new(),
            widget_owner: HashMap::new(),
        }
    }

    /// Rows fill the dedicated VBox width; useful for Inspector fields whose
    /// trailing editor follows the Workbench panel's resize.
    pub fn new_stretched(container: WidgetId) -> Self {
        Self {
            stretch_rows: true,
            ..Self::new(container)
        }
    }

    pub fn row(&mut self, key: &FieldRowKey<T>) -> Option<&mut TemplateInstance> {
        self.rows.get_mut(key).map(|row| &mut row.template)
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows
            .values_mut()
            .map(|row| row.template.output_mut())
            .collect()
    }

    pub fn owner_for_widget(&self, source: WidgetId) -> Option<&FieldRowKey<T>> {
        self.widget_owner.get(&source)
    }

    pub fn command_for(&self, action: &UiAction) -> Option<(&FieldRowKey<T>, &str)> {
        if action.kind != UiActionKind::Activated {
            return None;
        }
        let owner = self.owner_for_widget(action.source)?;
        Some((
            owner,
            self.rows.get(owner)?.template.command_for(action.source)?,
        ))
    }

    /// Builds all missing rows before touching the live tree. The caller invokes
    /// this only when field membership, order or editor type changes.
    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[FieldRowKey<T>],
        mut build: impl FnMut(&FieldRowKey<T>) -> Result<TemplateInstance, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        let requested = desired.iter().cloned().collect::<BTreeSet<_>>();
        if requested.len() != desired.len() {
            return Err(error("duplicate field row key"));
        }
        if self.order == desired {
            return Ok(false);
        }
        let existing = self
            .order
            .iter()
            .map(|key| self.rows[key].root)
            .collect::<Vec<_>>();
        let current = scene
            .with_widget(self.container, |widget| {
                widget.as_any().downcast_ref::<VBox>().map(|box_layout| {
                    box_layout
                        .children()
                        .iter()
                        .map(|child| child.id())
                        .collect::<Vec<_>>()
                })
            })
            .flatten()
            .ok_or_else(|| error("field row container is not a mounted VBox"))?;
        if current != existing {
            return Err(error("field row container was mutated by another owner"));
        }

        let mut prepared =
            BTreeMap::<FieldRowKey<T>, (WidgetId, Option<WidgetRef>, TemplateInstance)>::new();
        for key in desired {
            if !self.rows.contains_key(key) {
                let mut template = build(key)?;
                let root = template.take_root();
                prepared.insert(key.clone(), (root.id(), Some(root), template));
            }
        }
        let final_ids = desired
            .iter()
            .map(|key| {
                self.rows
                    .get(key)
                    .map(|row| row.root)
                    .or_else(|| prepared.get(key).map(|(id, _, _)| *id))
                    .expect("prepared every missing row")
            })
            .collect::<Vec<_>>();
        let existing_set = existing.iter().copied().collect::<HashSet<_>>();
        if final_ids.iter().copied().collect::<HashSet<_>>().len() != final_ids.len()
            || final_ids
                .iter()
                .filter(|id| !existing_set.contains(id))
                .any(|id| scene.with_widget(*id, |_| ()).is_some())
        {
            return Err(error("new field row reuses a mounted WidgetId"));
        }
        let stale = self
            .order
            .iter()
            .filter(|key| !requested.contains(*key))
            .map(|key| self.rows[key].root)
            .collect::<Vec<_>>();
        let membership_changed = !stale.is_empty() || !prepared.is_empty();
        let stretch_rows = self.stretch_rows;
        scene
            .with_widget_mut(self.container, |widget| {
                let box_layout = widget.as_any_mut().downcast_mut::<VBox>().unwrap();
                for id in stale {
                    box_layout.remove_child(id).expect("validated old row");
                }
                for key in desired {
                    if let Some((_, root, _)) = prepared.get_mut(key) {
                        let root = root.take().expect("prepared new row");
                        if stretch_rows {
                            box_layout
                                .add_child_with_slot(
                                    root,
                                    LinearSlot {
                                        cross_align: Align::Stretch,
                                        ..Default::default()
                                    },
                                )
                                .expect("valid stretched field row slot");
                        } else {
                            box_layout.add_child(root);
                        }
                    }
                }
                box_layout
                    .reorder_children(&final_ids)
                    .expect("validated complete row identity set");
            })
            .ok_or_else(|| error("field row container disappeared before mutation"))?;
        self.rows.retain(|key, _| requested.contains(key));
        for (key, (id, root, template)) in prepared {
            debug_assert!(root.is_none());
            self.rows.insert(key, MountedRow { root: id, template });
        }
        self.order = desired.to_vec();
        if membership_changed {
            self.widget_owner.clear();
            for (key, row) in &self.rows {
                for id in row.template.output().source_widgets().values() {
                    self.widget_owner.insert(*id, key.clone());
                }
            }
        }
        Ok(true)
    }
}

fn error(message: &str) -> DeclarativeError {
    DeclarativeError::Build {
        tag: "KeyedFieldRows".into(),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ParsedTemplate;
    use eui::{TextInput, Theme, UiInput, Widget, WidgetFactoryRegistry};
    use math::Vec2;

    #[test]
    fn reordered_and_removed_rows_keep_edit_state_and_reject_stale_actions() {
        let mut root = VBox::new();
        let container = VBox::new();
        let container_id = container.id();
        root.add_child(Box::new(container));
        let mut scene = UiScene::new(root);
        let size = Vec2::new(400., 300.);
        scene.update(size, UiInput::default());

        let parsed = ParsedTemplate::parse(
            "test",
            "field",
            1,
            r#"<VBox id="row"><TextInput id="value" text="hello" bind="field.value"/><Button id="apply" text="Apply" on-click="apply-field"/></VBox>"#,
            "",
        )
        .unwrap();
        let factories = WidgetFactoryRegistry::new();
        let view = WidgetId::new_v4();
        let a = FieldRowKey::new(view, ["a".to_owned()], "title", "text");
        let b = FieldRowKey::new(view, ["b".to_owned()], "title", "text");
        let c = FieldRowKey::new(view, ["c".to_owned()], "title", "text");
        assert_eq!(
            FieldRowKey::new(view, ["b", "a", "a"], "mixed", "number"),
            FieldRowKey::new(view, ["a", "b"], "mixed", "number")
        );
        let mut rows = KeyedFieldRows::new(container_id);
        let build = |_: &FieldRowKey<String>| parsed.instantiate(&factories, &Theme::default());
        assert!(
            rows.reconcile(&mut scene, &[a.clone(), b.clone()], build)
                .unwrap()
        );
        let editor = rows.row(&a).unwrap().id("value").unwrap();
        let action = rows.row(&a).unwrap().id("apply").unwrap();
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(editor, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<TextInput>()
                .unwrap()
                .set_cursor(2);
        });
        scene.request_focus(editor);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(editor));

        assert!(
            rows.reconcile(&mut scene, &[b.clone(), a.clone()], |key| {
                panic!("unchanged key unexpectedly rebuilt: {key:?}")
            })
            .unwrap()
        );
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(editor));
        assert_eq!(
            scene.with_widget(editor, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .cursor()
            }),
            Some(2)
        );
        assert!(
            !rows
                .reconcile(&mut scene, &[b.clone(), a.clone()], |_| {
                    panic!("same rows unexpectedly rebuilt")
                })
                .unwrap()
        );
        assert_eq!(
            rows.command_for(&UiAction::new(action, UiActionKind::Activated))
                .map(|(owner, command)| (owner.clone(), command)),
            Some((a.clone(), "apply-field"))
        );
        assert!(
            rows.reconcile(&mut scene, &[b.clone(), c.clone()], |_| {
                parsed.instantiate(&factories, &Theme::default())
            })
            .unwrap()
        );
        scene.update(size, UiInput::default());
        assert!(scene.with_widget(editor, |_| ()).is_none());
        assert_ne!(scene.focused_widget(), Some(editor));
        assert!(rows.owner_for_widget(editor).is_none());
        assert!(
            rows.command_for(&UiAction::new(action, UiActionKind::Activated))
                .is_none()
        );
        let new_action = rows.row(&c).unwrap().id("apply").unwrap();
        assert_ne!(action, new_action);
        assert_eq!(
            rows.command_for(&UiAction::new(new_action, UiActionKind::Activated))
                .map(|(owner, _)| owner),
            Some(&c)
        );
        assert!(scene.duplicate_widget_ids().next().is_none());
    }

    #[test]
    fn failed_new_template_preserves_existing_rows() {
        let container = VBox::new();
        let container_id = container.id();
        let mut scene = UiScene::new(container);
        let parsed = ParsedTemplate::parse("test", "row", 1, "<Label id=\"name\"/>", "").unwrap();
        let factories = WidgetFactoryRegistry::new();
        let view = WidgetId::new_v4();
        let a = FieldRowKey::new(view, ["a"], "name", "label");
        let b = FieldRowKey::new(view, ["b"], "name", "label");
        let mut rows = KeyedFieldRows::new(container_id);
        rows.reconcile(&mut scene, std::slice::from_ref(&a), |_| {
            parsed.instantiate(&factories, &Theme::default())
        })
        .unwrap();
        let original = rows.row(&a).unwrap().id("name").unwrap();
        assert!(
            rows.reconcile(&mut scene, &[a.clone(), b.clone()], |_| {
                Err(error("deliberate field template failure"))
            })
            .is_err()
        );
        assert_eq!(rows.row(&a).unwrap().id("name"), Some(original));
        assert!(rows.row(&b).is_none());
        assert_eq!(
            scene.with_widget(container_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<VBox>()
                    .unwrap()
                    .children()
                    .len()
            }),
            Some(1)
        );
    }
}
