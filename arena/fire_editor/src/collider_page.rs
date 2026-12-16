//! 将碰撞体的已确认属性投影到编辑器，并提交字段编辑。

use cell_fire_lab::{
    FireLab,
    library::handles::{AnalyticCollider, ObjectId},
};
use eui::{
    InputNumber, Select, UiAction, UiActionKind, UiActionValue, UiScene, WidgetId,
    WidgetVisibility, layout::Visibility,
};
use eui_winit::EuiApplication;

use crate::inspector::label;

pub(crate) struct ColliderPage {
    title: WidgetId,
    position: [WidgetId; 3],
    rotation: [WidgetId; 3],
    shape: WidgetId,
    size: [WidgetId; 3],
    radius: WidgetId,
    box_fields: WidgetId,
    sphere_fields: WidgetId,
}

impl ColliderPage {
    pub(crate) fn new(id: &impl Fn(&str) -> WidgetId) -> Self {
        Self {
            title: id("collider-title"),
            position: [
                "collider-position-x",
                "collider-position-y",
                "collider-position-z",
            ]
            .map(id),
            rotation: [
                "collider-rotation-x",
                "collider-rotation-y",
                "collider-rotation-z",
            ]
            .map(id),
            shape: id("collider-shape"),
            size: ["collider-size-x", "collider-size-y", "collider-size-z"].map(id),
            radius: id("collider-radius"),
            box_fields: id("collider-box-fields"),
            sphere_fields: id("collider-sphere-fields"),
        }
    }

    pub(crate) fn project(&self, lab: &mut FireLab, object: ObjectId, name: &str) {
        label(lab.runtime_mut().scene_mut(), self.title, name.to_owned());
        self.project_fields(lab, object);
    }

    fn project_fields(&self, lab: &mut FireLab, object: ObjectId) {
        let Some(pose) = lab.preview_object_pose(object) else {
            return;
        };
        let shape = analytic_shape(lab, object);
        let scene = lab.runtime_mut().scene_mut();
        for (id, value) in self.position.into_iter().zip(pose.position).chain(
            self.rotation
                .into_iter()
                .zip(pose.rotation.unwrap_or_default()),
        ) {
            set_number(scene, id, value);
        }
        scene.with_widget_mut_preserving_structure(self.shape, |widget| {
            let select = widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .expect("碰撞形状选项");
            select.set_selected(match shape {
                Some(AnalyticCollider::Box { .. }) => Some(0),
                Some(AnalyticCollider::Sphere { .. }) => Some(1),
                Some(AnalyticCollider::Ellipsoid { .. }) | None => None,
            });
        });
        for (id, visible) in [
            (
                self.box_fields,
                matches!(shape, Some(AnalyticCollider::Box { .. })),
            ),
            (
                self.sphere_fields,
                matches!(shape, Some(AnalyticCollider::Sphere { .. })),
            ),
        ] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Visibility>()
                    .expect("碰撞形状属性组")
                    .set_visibility(if visible {
                        WidgetVisibility::Visible
                    } else {
                        WidgetVisibility::Collapsed
                    });
            });
        }
        match shape {
            Some(AnalyticCollider::Box { size }) => {
                for (id, value) in self.size.into_iter().zip(size) {
                    set_number(scene, id, value);
                }
            }
            Some(AnalyticCollider::Sphere { radius }) => set_number(scene, self.radius, radius),
            Some(AnalyticCollider::Ellipsoid { .. }) | None => {}
        }
    }

    pub(crate) fn route(&self, lab: &mut FireLab, object: ObjectId, action: &UiAction) -> bool {
        let Some(shape) = analytic_shape(lab, object) else {
            return false;
        };
        let mut next_shape = shape;
        let mut pose_edit = None;
        match (action.kind, &action.value) {
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if action.source == self.shape =>
            {
                // 切换形状时，以球直径或盒体最长边作为新形状的尺度。
                next_shape = match (*index, shape) {
                    (0, AnalyticCollider::Sphere { radius }) => AnalyticCollider::Box {
                        size: [radius * 2.; 3],
                    },
                    (1, AnalyticCollider::Box { size }) => AnalyticCollider::Sphere {
                        radius: (size.into_iter().fold(0., f32::max) * 0.5).max(0.01),
                    },
                    (0..=1, _) => shape,
                    _ => return false,
                };
            }
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)) if value.is_finite() => {
                let value = *value as f32;
                if let Some(axis) = self.position.iter().position(|id| *id == action.source) {
                    let Some(mut pose) = lab.preview_object_pose(object) else {
                        return false;
                    };
                    if pose.position[axis] != value {
                        pose.position[axis] = value;
                        pose_edit = Some(pose);
                    }
                } else if let Some(axis) = self.rotation.iter().position(|id| *id == action.source)
                {
                    let Some(mut pose) = lab.preview_object_pose(object) else {
                        return false;
                    };
                    let Some(rotation) = pose.rotation.as_mut() else {
                        return false;
                    };
                    if rotation[axis] != value {
                        rotation[axis] = value;
                        pose_edit = Some(pose);
                    }
                } else {
                    match &mut next_shape {
                        AnalyticCollider::Box { size } => {
                            let Some(axis) = self.size.iter().position(|id| *id == action.source)
                            else {
                                return false;
                            };
                            size[axis] = value;
                        }
                        AnalyticCollider::Sphere { radius } if action.source == self.radius => {
                            *radius = value
                        }
                        _ => return false,
                    }
                }
            }
            _ => return false,
        }
        let result = if let Some(pose) = pose_edit {
            lab.set_preview_object_pose(object, pose)
        } else {
            lab.configure_preview_collider(object, next_shape)
        };
        if let Err(error) = result {
            lab.report_preview_error(error);
        }
        self.project_fields(lab, object);
        true
    }
}

fn analytic_shape(lab: &FireLab, id: ObjectId) -> Option<AnalyticCollider> {
    lab.preview_scene().collider(id)?.analytic_shape()
}

fn set_number(scene: &mut UiScene, id: WidgetId, value: f32) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<InputNumber>()
            .expect("碰撞体数字字段")
            .set_value(f64::from(value));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        FireEditor,
        hierarchy_edit::{ObjectKey, ObjectKind},
        preset_data, preset_exchange,
    };

    #[test]
    fn collider_edits_commit_in_place_and_roundtrip() {
        let mut editor = FireEditor::init();
        let id = editor
            .lab
            .add_preview_collider(AnalyticCollider::Box { size: [1.; 3] })
            .unwrap();
        editor.colliders.push((id, "测试碰撞体".into()));
        editor.select_after_edit(Some(ObjectKey {
            kind: ObjectKind::Collider,
            id,
        }));
        let page = &editor.inspector.collider;
        let (position, rotation, size, radius, shape) = (
            page.position[0],
            page.rotation[1],
            page.size[2],
            page.radius,
            page.shape,
        );
        let initial = editor.lab.preview_object_pose(id).unwrap();
        let send = |editor: &mut FireEditor, source, kind, value| {
            editor.route_recorded_edit(&UiAction::new(source, kind).with_value(value))
        };
        send(
            &mut editor,
            position,
            UiActionKind::EditStarted,
            UiActionValue::None,
        );
        send(
            &mut editor,
            position,
            UiActionKind::ValueChanged,
            UiActionValue::Number(2.),
        );
        assert_eq!(editor.lab.preview_object_pose(id), Some(initial));
        send(
            &mut editor,
            position,
            UiActionKind::EditCancelled,
            UiActionValue::None,
        );
        assert_eq!(editor.lab.preview_object_pose(id), Some(initial));

        for (source, value) in [(position, 2.), (rotation, 30.), (size, 3.)] {
            assert!(send(
                &mut editor,
                source,
                UiActionKind::EditConfirmed,
                UiActionValue::Number(value)
            ));
        }
        assert_eq!(
            analytic_shape(&editor.lab, id),
            Some(AnalyticCollider::Box { size: [1., 1., 3.] })
        );
        let pose = editor.lab.preview_object_pose(id).unwrap();
        assert_eq!(pose.position[0], 2.);
        assert!((pose.rotation.unwrap()[1] - 30.).abs() < 0.001);

        assert!(send(
            &mut editor,
            shape,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index: 1,
                key: None
            }
        ));
        assert!(send(
            &mut editor,
            radius,
            UiActionKind::EditConfirmed,
            UiActionValue::Number(0.75)
        ));
        assert_eq!(editor.lab.preview_object_pose(id), Some(pose));
        assert_eq!(
            analytic_shape(&editor.lab, id),
            Some(AnalyticCollider::Sphere { radius: 0.75 })
        );

        let document = preset_exchange::snapshot(&editor, "collider-test", "测试碰撞体").unwrap();
        let loaded = preset_data::imported(&document).unwrap();
        let (loaded_id, _) = loaded.colliders.first().unwrap();
        assert_eq!(
            loaded.scene.collider(*loaded_id).unwrap().analytic_shape(),
            analytic_shape(&editor.lab, id)
        );
        assert_eq!(document["colliders"][0]["position"][0], 2.);
    }
}
