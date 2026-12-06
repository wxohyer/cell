//! 顶栏视口工具与当前试炼会话的确认历史。

use std::collections::VecDeque;

use cell_fire::library::{
    fire_simulation::{ObjectPose, PreviewConfiguration},
    handles::EmitterPreview,
};
use eui::{
    Button, IconRef, PointerButton, TreeView, UiAction, UiActionKind, UiActionValue, WidgetId,
};
use eui_components::{
    ImageViewport, ImageViewportAction, ImageViewportGestureAction, ViewportGuide,
};
use eui_winit::EuiApplication;
use math::{Color32, Rect, Vec2};

use crate::{
    FireEditor, ObjectId, ObjectKey, ObjectKind, Selection, emitter_wireframe::WireframeGeometry,
};

const HISTORY_LIMIT: usize = 32;
const AXIS_COLOR: [Color32; 3] = [
    Color32::from_rgb(238, 99, 89),
    Color32::from_rgb(124, 204, 112),
    Color32::from_rgb(95, 164, 255),
];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Move,
    Rotate,
}

struct Gesture {
    object: ObjectKey,
    original: ObjectPose,
    displayed: ObjectPose,
    draft: ObjectPose,
    start: Vec2,
    axis: usize,
    screen_direction: Vec2,
    units_per_pixel: f32,
    mode: Mode,
}

impl Gesture {
    fn displayed_draft(&self) -> ObjectPose {
        // 动画只影响辅助线的基准，提交仍使用作者位姿上的增量。
        let mut pose = self.draft;
        pose.position = std::array::from_fn(|i| {
            self.displayed.position[i] + self.draft.position[i] - self.original.position[i]
        });
        if let (Some(base), Some(original), Some(draft)) = (
            self.displayed.rotation,
            self.original.rotation,
            self.draft.rotation,
        ) {
            pose.rotation = Some(std::array::from_fn(|i| {
                (base[i] + draft[i] - original[i]).rem_euclid(360.0)
            }));
        }
        pose
    }
}

pub(crate) struct Snapshot {
    configuration: PreviewConfiguration,
    sky: bool,
    selected: Option<ObjectKey>,
    emitters: Vec<(ObjectId, String)>,
    forces: Vec<(ObjectId, String)>,
    colliders: Vec<(ObjectId, String)>,
    emitter: usize,
    force: usize,
}

// 视角及形状不变时复用整组投影线，播放营火无需逐帧重建叠加网格。
#[derive(PartialEq)]
struct GuideProjection {
    revision: u64,
    camera: ([f32; 3], [f32; 3]),
    image: Rect,
    offset: Vec2,
    selected: Option<ObjectKey>,
    mode: Option<Mode>,
    draft: Option<ObjectPose>,
}

pub(crate) struct ViewportTools {
    buttons: [WidgetId; 6],
    mode: Option<Mode>,
    guides: bool,
    bricks: bool,
    drag: Option<Gesture>,
    before: VecDeque<Snapshot>,
    after: VecDeque<Snapshot>,
    projected_buttons: Option<[(bool, bool); 6]>,
    projected_guides: Option<GuideProjection>,
    projected_wireframe: Vec<WireframeGeometry>,
    wireframe_scratch: Vec<WireframeGeometry>,
    wireframe_points: Vec<[f32; 3]>,
}

impl ViewportTools {
    pub(crate) fn new(id: impl Fn(&str) -> WidgetId) -> Self {
        Self {
            buttons: [
                "tool-undo",
                "tool-redo",
                "tool-move",
                "tool-rotate",
                "tool-guides",
                "tool-bricks",
            ]
            .map(id),
            mode: Some(Mode::Move),
            guides: true,
            bricks: false,
            drag: None,
            before: VecDeque::new(),
            after: VecDeque::new(),
            projected_buttons: None,
            projected_guides: None,
            projected_wireframe: Vec::new(),
            wireframe_scratch: Vec::new(),
            wireframe_points: Vec::new(),
        }
    }

    pub(crate) fn reset_history(&mut self) {
        self.drag = None;
        self.projected_guides = None;
        self.projected_wireframe.clear();
        self.before.clear();
        self.after.clear();
    }

    fn record(&mut self, snapshot: Snapshot) {
        if self.before.len() == HISTORY_LIMIT {
            self.before.pop_front();
        }
        self.before.push_back(snapshot);
        self.after.clear();
    }
}

fn marker(center: Vec2, radius: f32, color: Color32) -> ViewportGuide {
    let x = Vec2::new(radius, 0.0);
    let y = Vec2::new(0.0, radius);
    ViewportGuide {
        points: vec![center - x, center - y, center + x, center + y, center - x],
        color,
        width: 1.5,
    }
}

impl FireEditor {
    pub(crate) fn current_object(&self) -> Option<ObjectKey> {
        match self.selection {
            Selection::Emitter => Some(ObjectKey {
                kind: ObjectKind::Emitter,
                id: self.emitters.get(self.emitter)?.0,
            }),
            Selection::Wind => Some(ObjectKey {
                kind: ObjectKind::Force,
                id: self.forces.get(self.force)?.0,
            }),
            Selection::Collider => self
                .runtime()
                .scene()
                .with_widget(self.hierarchy, |widget| {
                    let tree = widget.as_any().downcast_ref::<TreeView>()?;
                    ObjectKey::parse(tree.state().selected_key.as_deref()?)
                })
                .flatten(),
            _ => None,
        }
    }

    fn tool_snapshot(&self) -> Snapshot {
        Snapshot {
            configuration: self.lab.preview_configuration(),
            sky: self.sky,
            selected: self.current_object(),
            emitters: self.emitters.clone(),
            forces: self.forces.clone(),
            colliders: self.colliders.clone(),
            emitter: self.emitter,
            force: self.force,
        }
    }

    pub(crate) fn route_recorded_edit(&mut self, action: &UiAction) -> bool {
        match (action.kind, &action.value) {
            (UiActionKind::EditStarted, _) => {
                self.numeric_source = Some(action.source);
                self.lab.set_numeric_preview(None);
            }
            (UiActionKind::ValueChanged, UiActionValue::Number(value))
                if self.numeric_source == Some(action.source) && value.is_finite() =>
            {
                let draft = self
                    .inspector
                    .pages
                    .numeric_preview(&self.lab, action.source, *value)
                    .or_else(|| {
                        self.emitters.get(self.emitter).and_then(|(id, _)| {
                            self.inspector.emitter.numeric_preview(
                                &self.lab,
                                *id,
                                action.source,
                                *value,
                            )
                        })
                    })
                    .or_else(|| {
                        self.forces.get(self.force).and_then(|(id, _)| {
                            self.inspector.force.numeric_preview(
                                &self.lab,
                                *id,
                                action.source,
                                *value,
                            )
                        })
                    });
                self.lab.set_numeric_preview(draft);
                return false;
            }
            (UiActionKind::EditConfirmed | UiActionKind::EditCancelled, _)
                if self.numeric_source == Some(action.source) =>
            {
                self.numeric_source = None;
                self.lab.set_numeric_preview(None);
            }
            _ => {}
        }
        let candidate = matches!(
            action.kind,
            UiActionKind::EditConfirmed | UiActionKind::SelectionChanged | UiActionKind::Submitted
        ) || matches!(action.kind, UiActionKind::ValueChanged)
            && matches!(action.value, UiActionValue::Bool(_))
            || self.is_hierarchy_confirmation(action);
        let candidate =
            candidate && ![self.presets, self.hierarchy, self.reload].contains(&action.source);
        let before = candidate.then(|| (self.lab.preview_revision(), self.tool_snapshot()));
        let handled = self.route(action);
        if handled
            && let Some((revision, snapshot)) = before
            && (revision != self.lab.preview_revision()
                || snapshot.emitters != self.emitters
                || snapshot.forces != self.forces
                || snapshot.colliders != self.colliders)
        {
            self.tools.record(snapshot);
        }
        handled
    }

    fn apply_tool_history(&mut self, redo: bool) {
        self.numeric_source = None;
        self.lab.set_numeric_preview(None);
        let current = self.tool_snapshot();
        let (source, destination) = if redo {
            (&mut self.tools.after, &mut self.tools.before)
        } else {
            (&mut self.tools.before, &mut self.tools.after)
        };
        let Some(snapshot) = source.pop_back() else {
            return;
        };
        if let Err(error) = self.lab.restore_preview_configuration(
            &snapshot.configuration,
            snapshot.emitters.get(snapshot.emitter).map(|(id, _)| *id),
            snapshot.forces.get(snapshot.force).map(|(id, _)| *id),
        ) {
            source.push_back(snapshot);
            self.lab.report_preview_error(error);
            return;
        }
        destination.push_back(current);
        self.close_hierarchy_overlays();
        let Snapshot {
            selected,
            sky,
            emitters,
            forces,
            colliders,
            emitter,
            force,
            ..
        } = snapshot;
        (
            self.emitters,
            self.forces,
            self.colliders,
            self.emitter,
            self.force,
        ) = (emitters, forces, colliders, emitter, force);
        self.project_lights(sky);
        self.select_after_edit(selected);
    }

    pub(crate) fn route_viewport_tool(&mut self, action: &UiAction) -> bool {
        if action.source == self.lights && action.kind == UiActionKind::Activated {
            self.tools.record(self.tool_snapshot());
            self.project_lights(!self.sky);
            return true;
        }
        if action.kind == UiActionKind::Activated
            && let Some(index) = self
                .tools
                .buttons
                .iter()
                .position(|id| *id == action.source)
        {
            self.tools.drag = None;
            match index {
                0 => self.apply_tool_history(false),
                1 => self.apply_tool_history(true),
                2 => self.tools.mode = (self.tools.mode != Some(Mode::Move)).then_some(Mode::Move),
                3 => {
                    self.tools.mode =
                        (self.tools.mode != Some(Mode::Rotate)).then_some(Mode::Rotate)
                }
                4 => self.tools.guides = !self.tools.guides,
                5 => {
                    self.tools.bricks = !self.tools.bricks;
                    self.lab.set_preview_bricks(self.tools.bricks);
                }
                _ => unreachable!("工具栏按钮"),
            }
            return true;
        }
        if let Some(gesture) = ImageViewportGestureAction::from_ui(action, self.viewport) {
            self.discard_hidden_transform();
            match gesture {
                ImageViewportGestureAction::Begin {
                    button: PointerButton::Primary,
                    position,
                } => {
                    self.tools.drag = self.start_transform(position);
                }
                ImageViewportGestureAction::Update {
                    button: PointerButton::Primary,
                    position,
                } => {
                    self.update_transform(position);
                }
                ImageViewportGestureAction::End {
                    button: PointerButton::Primary,
                    position,
                } => {
                    self.update_transform(position);
                    if let Some(drag) = self.tools.drag.take()
                        && drag.original != drag.draft
                    {
                        let snapshot = self.tool_snapshot();
                        match self.lab.set_preview_object_pose(drag.object.id, drag.draft) {
                            Ok(()) => {
                                self.tools.record(snapshot);
                                self.inspector.reset(&mut self.lab);
                                if drag.object.kind == ObjectKind::Collider
                                    && let Some((_, name)) =
                                        self.colliders.iter().find(|(id, _)| *id == drag.object.id)
                                {
                                    self.inspector.collider.project(
                                        &mut self.lab,
                                        drag.object.id,
                                        name,
                                    );
                                }
                            }
                            Err(error) => self.lab.report_preview_error(error),
                        }
                    }
                }
                ImageViewportGestureAction::Cancel => self.tools.drag = None,
                _ => {}
            }
            return true;
        }
        if self.tools.guides
            && let Some(ImageViewportAction::Activate(point)) =
                ImageViewportAction::from_ui(action, self.viewport)
        {
            let picked = self
                .object_markers(&ObjectKind::ALL, None)
                .map(|(object, center)| (object, (point - center).length_squared()))
                .filter(|(_, distance)| *distance <= 81.0)
                .min_by(|(_, first), (_, second)| first.total_cmp(second))
                .map(|(object, _)| object);
            if let Some(object) = picked {
                self.select_after_edit(Some(object));
                return true;
            }
        }
        self.tools.drag.is_some()
            && matches!(
                ImageViewportAction::from_ui(action, self.viewport),
                Some(ImageViewportAction::PrimaryDrag(_))
            )
    }

    fn displayed_emitter(&self, id: ObjectId) -> Option<EmitterPreview> {
        let emitter = self.lab.displayed_emitter(id)?;
        if let Some(intake) = self.petrol_intake
            && self
                .petrol_emitters
                .contains(&(id, crate::petrol::PetrolRole::IntakeDisk))
        {
            return intake.gizmo(
                emitter,
                self.lab.preview_timing_state().0,
                self.lab.preview_is_playing(),
            );
        }
        Some(emitter)
    }

    fn displayed_pose(&self, object: ObjectKey) -> Option<ObjectPose> {
        let mut pose = self.lab.preview_object_pose(object.id)?;
        if object.kind == ObjectKind::Emitter {
            let emitter = self.displayed_emitter(object.id)?;
            pose.position = emitter.position;
            pose.rotation = Some(emitter.rotation);
        }
        Some(pose)
    }

    fn discard_hidden_transform(&mut self) {
        if self
            .tools
            .drag
            .as_ref()
            .is_some_and(|drag| self.displayed_pose(drag.object).is_none())
        {
            self.tools.drag = None;
        }
    }

    fn object_markers<'a>(
        &'a self,
        kinds: &'a [ObjectKind],
        excluded: Option<ObjectKey>,
    ) -> impl Iterator<Item = (ObjectKey, Vec2)> + 'a {
        let size = self.image_size();
        kinds.iter().copied().flat_map(move |kind| {
            self.hierarchy_objects(kind)
                .iter()
                .filter_map(move |(id, _)| {
                    let object = ObjectKey { kind, id: *id };
                    if Some(object) == excluded {
                        return None;
                    }
                    let pose = self.displayed_pose(object)?;
                    let (point, _) = self.lab.preview_project(pose.position, size?)?;
                    Some((object, point))
                })
        })
    }

    fn image_size(&self) -> Option<Vec2> {
        self.runtime()
            .scene()
            .with_widget(self.viewport, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .map(|view| view.image_draw_bounds().size())
            })
            .flatten()
    }

    /// 轴柄与命中测试共用同一投影折线，避免鼠标命中区和显示位置偏离。
    fn handles(&self, pose: ObjectPose, mode: Mode) -> Option<([Vec<Vec2>; 3], f32)> {
        let size = self.image_size()?;
        let (center, scale) = self.lab.preview_project(pose.position, size)?;
        let world_length = 48.0 / scale;
        let projected = std::array::from_fn(|axis| match mode {
            Mode::Move if pose.movable => {
                let mut point = pose.position;
                point[axis] += world_length;
                self.lab
                    .preview_project(point, size)
                    .map_or_else(Vec::new, |(tip, _)| {
                        if (tip - center).length() >= 10.0 {
                            vec![center, tip]
                        } else {
                            Vec::new()
                        }
                    })
            }
            Mode::Rotate if pose.rotation.is_some() => (0..=36)
                .filter_map(|step| {
                    let (sin, cos) = (step as f32 * std::f32::consts::TAU / 36.0).sin_cos();
                    let mut point = pose.position;
                    point[(axis + 1) % 3] += world_length * cos;
                    point[(axis + 2) % 3] += world_length * sin;
                    self.lab
                        .preview_project(point, size)
                        .map(|(point, _)| point)
                })
                .collect(),
            _ => Vec::new(),
        });
        Some((projected, world_length))
    }

    fn start_transform(&self, position: Vec2) -> Option<Gesture> {
        let mode = self.tools.mode.filter(|_| self.tools.guides)?;
        let object = self.current_object()?;
        let original = self.lab.preview_object_pose(object.id)?;
        let displayed = self.displayed_pose(object)?;
        let (handles, world_length) = self.handles(displayed, mode)?;
        let mut nearest = (8.0_f32, 0, Vec2::ZERO, 0.0);
        for (axis, points) in handles.iter().enumerate() {
            for pair in points.windows(2) {
                let delta = pair[1] - pair[0];
                let length = delta.length();
                if length < 0.5 {
                    continue;
                }
                let direction = delta / length;
                let distance = (position
                    - (pair[0]
                        + direction * (position - pair[0]).dot(direction).clamp(0.0, length)))
                .length();
                if distance < nearest.0 {
                    nearest = (distance, axis, direction, length);
                }
            }
        }
        let (_, axis, screen_direction, length) = nearest;
        if length == 0.0 {
            return None;
        }
        let units_per_pixel = match mode {
            Mode::Move => world_length / length,
            Mode::Rotate => (10.0 / length).clamp(0.5, 5.0),
        };
        Some(Gesture {
            object,
            original,
            displayed,
            draft: original,
            start: position,
            axis,
            screen_direction,
            units_per_pixel,
            mode,
        })
    }

    fn update_transform(&mut self, point: Vec2) {
        let Some(drag) = self.tools.drag.as_mut() else {
            return;
        };
        let offset = (point - drag.start).dot(drag.screen_direction) * drag.units_per_pixel;
        drag.draft = drag.original;
        match drag.mode {
            Mode::Move if offset.abs() > 0.0001 => {
                drag.draft.position[drag.axis] =
                    (drag.original.position[drag.axis] + offset).clamp(-100.0, 100.0)
            }
            Mode::Rotate if offset.abs() > 0.001 => {
                drag.draft = self
                    .lab
                    .rotate_preview_object_pose(drag.object.id, drag.original, drag.axis, offset)
                    .unwrap_or(drag.original);
            }
            Mode::Move | Mode::Rotate => {}
        }
    }

    fn guide_projection(&self, emitters: &mut Vec<WireframeGeometry>) -> Option<GuideProjection> {
        if !self.tools.guides {
            return None;
        }
        let (image, offset) = self
            .runtime()
            .scene()
            .with_widget(self.viewport, |widget| {
                let view = widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .expect("火焰视口");
                let image = view.image_draw_bounds();
                (image, image.min - widget.bounds().min)
            })?;
        let selected = self.current_object();
        let draft = self.tools.drag.as_ref().map(|drag| drag.draft);
        if let Some(object) = selected {
            let mut append = |id| {
                let Some(mut emitter) = self.displayed_emitter(id) else {
                    return;
                };
                if let Some(drag) = &self.tools.drag
                    && drag.object.kind == ObjectKind::Emitter
                    && drag.object.id == id
                {
                    let pose = drag.displayed_draft();
                    emitter.position = pose.position;
                    if let Some(rotation) = pose.rotation {
                        emitter.rotation = rotation;
                    }
                }
                emitters.push(WireframeGeometry::from_emitter(emitter));
            };
            match object.kind {
                ObjectKind::Emitter => append(object.id),
                ObjectKind::Force => {
                    if let Some(targets) = self.lab.preview_scene().force_targets(object.id) {
                        targets.iter().copied().for_each(append);
                    } else {
                        self.emitters.iter().map(|&(id, _)| id).for_each(append);
                    }
                }
                ObjectKind::Collider => {}
            }
        }
        Some(GuideProjection {
            revision: self.lab.preview_revision(),
            camera: self.lab.preview_camera(),
            image,
            offset,
            selected,
            mode: self.tools.mode,
            draft,
        })
    }

    pub(crate) fn project_viewport_tools(&mut self) -> bool {
        self.discard_hidden_transform();
        let mut changed = false;
        let states = [
            (!self.tools.before.is_empty(), false),
            (!self.tools.after.is_empty(), false),
            (true, self.tools.mode == Some(Mode::Move)),
            (true, self.tools.mode == Some(Mode::Rotate)),
            (true, self.tools.guides),
            (true, self.tools.bricks),
        ];
        if self.tools.projected_buttons != Some(states) {
            let buttons = self.tools.buttons;
            self.tools.projected_buttons = Some(states);
            let scene = self.runtime_mut().scene_mut();
            for (index, (enabled, active)) in states.into_iter().enumerate() {
                scene.with_widget_mut_preserving_structure(buttons[index], |widget| {
                    let button = widget
                        .as_any_mut()
                        .downcast_mut::<Button>()
                        .expect("视口工具按钮");
                    button.set_enabled(enabled);
                    let style = button.style_mut();
                    style.disabled.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
                    style.disabled.text_color = Color32::from_rgb(143, 161, 178);
                    if index >= 2 {
                        // 选中态在悬停、焦点和按下时保留蓝色图标。
                        let ink = if active {
                            Color32::from_rgb(0, 180, 248)
                        } else {
                            Color32::from_rgb(228, 235, 243)
                        };
                        style.normal.text_color = ink;
                        style.hover.text_color = ink;
                        style.focus.text_color = ink;
                        style.pressed.text_color = ink;
                        style.normal.background = if active {
                            Color32::from_rgb(16, 22, 30)
                        } else {
                            Color32::from_rgba_unmultiplied(0, 0, 0, 0)
                        };
                        style.hover.background = if active {
                            Color32::from_rgb(26, 36, 47)
                        } else {
                            Color32::from_rgb(36, 46, 58)
                        };
                        style.focus.background = style.hover.background;
                    }
                    if index == 4 {
                        let icon = if active {
                            "fire-editor/toolbar/eye"
                        } else {
                            "fire-editor/toolbar/eye-off"
                        };
                        button.set_icon_ref(Some(IconRef::from_static(icon)));
                        button.set_semantics_label(Some(
                            if active {
                                "隐藏辅助线"
                            } else {
                                "显示辅助线"
                            }
                            .into(),
                        ));
                    }
                });
            }
            changed = true;
        }
        // 持续采样动画位姿，用上次分配的缓冲收集发射器。
        let mut emitters = std::mem::take(&mut self.tools.wireframe_scratch);
        emitters.clear();
        let projection = self.guide_projection(&mut emitters);
        let wireframe_changed = self.tools.projected_wireframe != emitters;
        if self.tools.projected_guides == projection && !wireframe_changed {
            self.tools.wireframe_scratch = emitters;
            return changed;
        }
        if wireframe_changed {
            let mut vertices = Vec::new();
            for &emitter in &emitters {
                emitter.append_vertices(&mut vertices, &mut self.tools.wireframe_points);
            }
            self.lab.set_emitter_wireframe(vertices);
            std::mem::swap(&mut self.tools.projected_wireframe, &mut emitters);
            changed = true;
        }
        self.tools.wireframe_scratch = emitters;
        let selected = projection.as_ref().and_then(|state| state.selected);
        self.tools.projected_guides = projection;
        let mut guides = Vec::new();
        if self.tools.guides {
            guides.extend(
                self.object_markers(&[ObjectKind::Force, ObjectKind::Collider], selected)
                    .map(|(_, center)| marker(center, 3.0, Color32::from_rgb(192, 158, 136))),
            );
        }
        if self.tools.guides
            && let Some(object) = selected
            && let Some(pose) = self
                .tools
                .drag
                .as_ref()
                .filter(|drag| drag.object == object)
                .map(Gesture::displayed_draft)
                .or_else(|| self.displayed_pose(object))
        {
            if let Some((paths, _)) = self.tools.mode.and_then(|mode| self.handles(pose, mode)) {
                for (axis, points) in paths
                    .into_iter()
                    .enumerate()
                    .filter(|(_, points)| !points.is_empty())
                {
                    if points.len() == 2 {
                        let tip = points[1];
                        let direction = (tip - points[0]).normalize_or_zero();
                        let wing = Vec2::new(-direction.y, direction.x) * 4.0;
                        guides.push(ViewportGuide {
                            points: vec![
                                tip - direction * 9.0 + wing,
                                tip,
                                tip - direction * 9.0 - wing,
                            ],
                            color: AXIS_COLOR[axis],
                            width: 2.0,
                        });
                    }
                    guides.push(ViewportGuide {
                        points,
                        color: AXIS_COLOR[axis],
                        width: 2.0,
                    });
                }
            }
            if object.kind != ObjectKind::Emitter
                && let Some((center, _)) = self
                    .image_size()
                    .and_then(|size| self.lab.preview_project(pose.position, size))
            {
                guides.push(marker(center, 4.0, Color32::from_rgb(255, 205, 160)));
            }
        }
        let viewport = self.viewport;
        let unchanged = self.runtime().scene().with_widget(viewport, |widget| {
            widget
                .as_any()
                .downcast_ref::<ImageViewport>()
                .expect("火焰视口")
                .guides()
                == guides
        }) == Some(true);
        if unchanged {
            return changed;
        }
        changed
            | self
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(viewport, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ImageViewport>()
                        .expect("火焰视口")
                        .set_guides(guides)
                })
                .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emitter_wireframe_follows_the_guide_toggle_and_emitter_selection() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let frame = editor.update(&eui::UiInputFrame::default(), size);
        editor.process_frame(frame, size);
        let count = |editor: &FireEditor| editor.lab.emitter_wireframe_vertex_count();
        assert_eq!(count(&editor), 0);
        let emitter = ObjectKey {
            kind: ObjectKind::Emitter,
            id: editor.emitters[0].0,
        };
        editor.select_after_edit(Some(emitter));
        assert!(editor.project_viewport_tools());
        assert!(count(&editor) >= 80);
        assert!(!editor.project_viewport_tools());
        let mut preview = editor.lab.preview_emitter();
        preview.options.emission.heat += 0.25;
        assert!(editor.lab.configure_preview_emitter(preview));
        assert!(!editor.project_viewport_tools());
        preview.rotation[0] = 15.0;
        assert!(editor.lab.configure_preview_emitter(preview));
        assert!(editor.project_viewport_tools());
        let toggle = UiAction::new(editor.tools.buttons[4], UiActionKind::Activated);
        assert!(editor.route_viewport_tool(&toggle));
        assert!(editor.project_viewport_tools());
        assert_eq!(count(&editor), 0);
        assert!(editor.route_viewport_tool(&toggle));
        assert!(editor.project_viewport_tools());
        assert!(count(&editor) >= 80);
        editor.select_after_edit(None);
        assert!(editor.project_viewport_tools());
        assert_eq!(count(&editor), 0);
    }

    #[test]
    fn numeric_drag_previews_without_history_until_confirmation() {
        use cell_fire_lab::NumericPreview;

        let mut editor = FireEditor::init();
        let source = editor.inspector.pages.buoyancy;
        let initial = editor.lab.campfire_settings().1;
        let edit = |editor: &mut FireEditor, kind, value| {
            editor.route_recorded_edit(
                &UiAction::new(source, kind).with_value(UiActionValue::Number(value)),
            );
        };
        for ending in [UiActionKind::EditCancelled, UiActionKind::EditConfirmed] {
            edit(&mut editor, UiActionKind::EditStarted, 0.0);
            for value in [3.0, 2.0] {
                edit(&mut editor, UiActionKind::ValueChanged, value);
                let Some(NumericPreview::Simulation(draft)) = editor.lab.numeric_preview() else {
                    panic!("拖动应生成视口草稿");
                };
                assert_eq!(draft.motion.buoyancy, value as f32);
                assert_eq!(editor.lab.campfire_settings().1, initial);
                assert!(editor.tools.before.is_empty());
            }
            edit(&mut editor, ending, 2.0);
            assert!(editor.lab.numeric_preview().is_none());
            if ending == UiActionKind::EditCancelled {
                assert_eq!(editor.lab.campfire_settings().1, initial);
                assert!(editor.tools.before.is_empty());
            }
        }
        assert_eq!(editor.lab.campfire_settings().1.motion.buoyancy, 2.0);
        assert_eq!(editor.tools.before.len(), 1);
        editor.apply_tool_history(false);
        assert_eq!(editor.lab.campfire_settings().1, initial);
    }

    #[test]
    fn viewport_drag_commits_once_and_supports_undo_redo() {
        let mut editor = FireEditor::init();
        let size = Vec2::new(1320.0, 800.0);
        let input = editor.update(&eui::UiInputFrame::default(), size);
        editor.process_frame(input, size);
        let object = ObjectKey {
            kind: ObjectKind::Emitter,
            id: editor.emitters[0].0,
        };
        editor.select_after_edit(Some(object));
        let pose = editor.lab.preview_object_pose(object.id).unwrap();
        let (handles, _) = editor.handles(pose, Mode::Move).unwrap();
        let points = handles
            .iter()
            .filter(|points| points.len() == 2)
            .max_by(|a, b| (a[1] - a[0]).length().total_cmp(&(b[1] - b[0]).length()))
            .unwrap();
        let start = points[1];
        let end = start + (points[1] - points[0]).normalize_or_zero() * 30.0;
        let id = editor.viewport;
        let run = |editor: &mut FireEditor, action: ImageViewportGestureAction| {
            assert!(editor.route_viewport_tool(&action.to_ui(id)));
        };
        let button = PointerButton::Primary;
        run(
            &mut editor,
            ImageViewportGestureAction::Begin {
                button,
                position: start,
            },
        );
        run(
            &mut editor,
            ImageViewportGestureAction::Update {
                button,
                position: end,
            },
        );
        assert_eq!(editor.lab.preview_object_pose(object.id), Some(pose));
        run(&mut editor, ImageViewportGestureAction::Cancel);
        assert!(editor.tools.before.is_empty());
        run(
            &mut editor,
            ImageViewportGestureAction::Begin {
                button,
                position: start,
            },
        );
        run(
            &mut editor,
            ImageViewportGestureAction::End {
                button,
                position: end,
            },
        );
        let moved = editor.lab.preview_object_pose(object.id).unwrap();
        assert_ne!(moved.position, pose.position);
        assert_eq!(editor.tools.before.len(), 1);
        editor.apply_tool_history(false);
        assert_eq!(editor.lab.preview_object_pose(object.id), Some(pose));
        editor.apply_tool_history(true);
        assert_eq!(editor.lab.preview_object_pose(object.id), Some(moved));
    }
}
