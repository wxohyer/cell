//! 按变换目标保留三行控件，并按轴投影作者值和视口草稿。
use std::collections::BTreeSet;

use cell_3d::document::SceneTransform;
use editor_ui_shared::{
    ParsedTemplate, TemplateInstance,
    inspector::{InspectorChange, InspectorController, InspectorDomain, RowSpec, RowState},
};
use eui::{BuildOutput, DeclarativeError, InputNumber, Label, Theme, UiScene, Widget, WidgetId};
use eui_components::{
    inspector::{InspectorPanel, InspectorRow},
    register_declarative_factories,
};

use super::patch_widget;
use crate::inspector_transform::{TransformDraft, TransformOwner};

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "inspector-transform-triplet", 1,
        include_str!("../ui/inspector_transform_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Scene Transform triplet");
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Axis {
    PositionX,
    PositionY,
    PositionZ,
    RotationX,
    RotationY,
    RotationZ,
    ScaleX,
    ScaleY,
    ScaleZ,
}

impl Axis {
    const ALL: [Self; 9] = [
        Self::PositionX,
        Self::PositionY,
        Self::PositionZ,
        Self::RotationX,
        Self::RotationY,
        Self::RotationZ,
        Self::ScaleX,
        Self::ScaleY,
        Self::ScaleZ,
    ];
    const FIELDS: [&str; 9] = [
        "position.x",
        "position.y",
        "position.z",
        "rotation.x",
        "rotation.y",
        "rotation.z",
        "scale.x",
        "scale.y",
        "scale.z",
    ];
    const NAMES: [&str; 9] = [
        "scene-position-x",
        "scene-position-y",
        "scene-position-z",
        "scene-rotation-x",
        "scene-rotation-y",
        "scene-rotation-z",
        "scene-scale-x",
        "scene-scale-y",
        "scene-scale-z",
    ];
    pub(super) fn index(self) -> usize {
        self as usize
    }

    pub(super) fn from_index(index: usize) -> Self {
        Self::ALL[index]
    }

    fn field(self) -> &'static str {
        Self::FIELDS[self.index()]
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Triplet {
    Position,
    Rotation,
    Scale,
}

impl Triplet {
    const ALL: [Self; 3] = [Self::Position, Self::Rotation, Self::Scale];

    fn label(self) -> &'static str {
        match self {
            Self::Position => "位置",
            Self::Rotation => "旋转",
            Self::Scale => "缩放",
        }
    }

    fn axes(self) -> [Axis; 3] {
        std::array::from_fn(|index| Axis::from_index(self as usize * 3 + index))
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Key {
    owner: TransformOwner,
    axis: Axis,
}

struct MountedRow {
    inputs: [WidgetId; 3],
    template: TemplateInstance,
}

#[derive(Clone, Copy)]
struct Projection {
    baseline: TransformDraft,
    shown: TransformDraft,
    enabled: bool,
    read_only: [bool; 9],
    mixed: [bool; 9],
}

#[derive(Clone, Copy, PartialEq)]
struct AxisValue {
    value: f64,
    enabled: bool,
    read_only: bool,
    mixed: bool,
}

impl Projection {
    fn axis_value(self, axis: Axis) -> AxisValue {
        let index = axis.index();
        let value = self.shown.value(index);
        AxisValue {
            value,
            enabled: self.enabled,
            read_only: self.read_only[index],
            mixed: self.mixed[index],
        }
    }
}

impl InspectorDomain for Projection {
    type Key = Key;
    type Dependency = Axis;
    type Value = AxisValue;

    fn read_row(&self, key: &Key) -> Option<RowState<AxisValue>> {
        (key.owner == self.baseline.owner()).then(|| RowState {
            value: self.axis_value(key.axis),
        })
    }
}

/// 一次变换投影实际读取的轴、控件写入和挂载变化。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TransformInspectorWork {
    pub reads: Vec<&'static str>,
    pub writes: Vec<&'static str>,
    pub mounted: usize,
    pub removed: usize,
    pub layout: usize,
    pub structure: bool,
}

pub(super) struct TransformRows {
    panel: InspectorPanel<(TransformOwner, Triplet), MountedRow>,
    controller: InspectorController<Projection>,
    ids: [Option<WidgetId>; 9],
    owner: Option<TransformOwner>,
    last_projected: Option<Projection>,
    last_viewport: Option<SceneTransform>,
    restore_axes: BTreeSet<Axis>,
    pub(super) work: TransformInspectorWork,
    trace: bool,
}

impl TransformRows {
    pub(super) fn new(container: WidgetId) -> Self {
        Self {
            panel: InspectorPanel::new(container),
            controller: InspectorController::default(),
            ids: [None; 9],
            owner: None,
            last_projected: None,
            last_viewport: None,
            restore_axes: BTreeSet::new(),
            work: TransformInspectorWork::default(),
            trace: cfg!(not(target_arch = "wasm32"))
                && std::env::var_os("CELL_INSPECTOR_TRACE").as_deref()
                    == Some(std::ffi::OsStr::new("1")),
        }
    }

    pub(super) fn outputs_mut(&mut self) -> impl Iterator<Item = &mut BuildOutput> {
        self.panel.rows_mut().map(|row| row.template.output_mut())
    }

    pub(super) fn control_id(&self, name: &str) -> Option<WidgetId> {
        self.ids[Axis::NAMES
            .iter()
            .position(|candidate| *candidate == name)?]
    }

    pub(super) fn axis_for(&self, source: WidgetId) -> Option<Axis> {
        self.ids
            .iter()
            .position(|id| *id == Some(source))
            .map(Axis::from_index)
    }

    /// 退役活动轴的输入租约，下一次同步恢复该控件的当前值。
    pub(super) fn retire_edit(&mut self, scene: &mut UiScene, axis: Axis) {
        let Some(id) = self.ids[axis.index()] else {
            return;
        };
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<InputNumber>()
                .unwrap()
                .cancel_edit();
        });
        scene.retire_widget_edit_session(id, true);
        self.restore_axis(axis);
    }

    pub(super) fn restore_axis(&mut self, axis: Axis) {
        self.restore_axes.insert(axis);
    }

    pub(super) fn has_unconfirmed_edit(&self, scene: &UiScene) -> bool {
        let Some(id) = scene
            .focused_widget()
            .filter(|id| self.axis_for(*id).is_some())
        else {
            return false;
        };
        scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<InputNumber>()
                    .is_some_and(InputNumber::has_unconfirmed_edit)
            })
            .unwrap_or(false)
    }

    pub(super) fn sync(
        &mut self,
        scene: &mut UiScene,
        theme: &Theme,
        baseline: Option<TransformDraft>,
        viewport: Option<SceneTransform>,
        open: bool,
        enabled: bool,
        read_only: bool,
        submitted: bool,
        mixed: [bool; 9],
    ) -> Result<(), DeclarativeError> {
        self.work.reads.clear();
        self.work.writes.clear();
        self.work.mounted = 0;
        self.work.removed = 0;
        self.work.layout = 0;
        self.work.structure = false;
        let viewport_changed = self.last_viewport != viewport;
        self.last_viewport = viewport;
        let owner = baseline.map(TransformDraft::owner);
        // 折叠会同时移除订阅和控件，排队中的动作随旧控件一起失效。
        let visible_owner = owner.filter(|_| open);
        if visible_owner != self.owner {
            self.mount(scene, theme, visible_owner)?;
        }
        if !open {
            self.last_projected = None;
            self.trace(owner, baseline, false, viewport_changed);
            return Ok(());
        }
        let Some(baseline) = baseline else {
            return Ok(());
        };
        let owner = baseline.owner();
        let shown = viewport.map_or(baseline, |value| baseline.with_viewport_candidate(value));
        let changed_from_baseline = baseline.axes_different(shown);
        let submitted_axes = if submitted {
            baseline.original_axes_different()
        } else {
            [false; 9]
        };
        let source = Projection {
            baseline,
            shown,
            enabled,
            read_only: std::array::from_fn(|axis| {
                read_only || changed_from_baseline[axis] || submitted_axes[axis]
            }),
            mixed,
        };
        let old = self.last_projected.replace(source);
        // 先比较精确值及编辑状态，再把发生变化的轴交给投影器，避免访问未变化的控件。
        let changed = old.map_or([true; 9], |old| old.shown.axes_different(source.shown));
        let affected = Axis::ALL
            .into_iter()
            .filter(|axis| {
                let index = axis.index();
                changed[index]
                    || old.is_some_and(|old| {
                        old.enabled != source.enabled
                            || old.read_only[index] != source.read_only[index]
                            || old.mixed[index] != source.mixed[index]
                    })
            })
            .collect::<Vec<_>>();
        let force = std::mem::take(&mut self.restore_axes);
        let mut applied = BTreeSet::new();
        let projection_work =
            self.controller
                .refresh(&source, InspectorChange::Fields(&affected), |key, row| {
                    applied.insert(key.axis);
                    present(
                        scene,
                        self.ids[key.axis.index()],
                        key.axis,
                        row.value,
                        &mut self.work,
                    );
                });
        debug_assert_eq!(projection_work.reads, affected.len());
        self.work
            .reads
            .extend(affected.iter().map(|axis| axis.field()));
        for axis in force.difference(&applied).copied() {
            let row = source.axis_value(axis);
            if !affected.contains(&axis) {
                self.work.reads.push(axis.field());
            }
            present(scene, self.ids[axis.index()], axis, row, &mut self.work);
        }
        self.trace(Some(owner), Some(baseline), true, viewport_changed);
        Ok(())
    }

    fn mount(
        &mut self,
        scene: &mut UiScene,
        theme: &Theme,
        owner: Option<TransformOwner>,
    ) -> Result<(), DeclarativeError> {
        let groups = owner.map_or_else(Vec::new, |owner| {
            Triplet::ALL
                .into_iter()
                .map(|triplet| (owner, triplet))
                .collect()
        });
        self.work.structure = self
            .panel
            .reconcile(scene, &groups, |(_, triplet)| build(theme, *triplet))?;
        if self.work.structure {
            self.work.removed = self.owner.map_or(0, |_| Triplet::ALL.len());
            self.work.mounted = groups.len();
            self.work.layout += 1;
        }
        self.ids = [None; 9];
        let mut specs = Vec::new();
        for (owner, triplet) in groups {
            let row = self
                .panel
                .row(&(owner, triplet))
                .expect("mounted Transform triplet");
            for (axis, input) in triplet.axes().into_iter().zip(row.inputs) {
                self.ids[axis.index()] = Some(input);
                specs.push(RowSpec {
                    key: Key { owner, axis },
                    dependencies: vec![axis],
                });
            }
        }
        self.controller.set_rows(&specs);
        self.owner = owner;
        self.last_projected = None;
        self.restore_axes.clear();
        Ok(())
    }

    fn trace(
        &self,
        owner: Option<TransformOwner>,
        baseline: Option<TransformDraft>,
        open: bool,
        viewport_changed: bool,
    ) {
        if self.trace && (viewport_changed || self.work != TransformInspectorWork::default()) {
            eprintln!(
                "CELL_INSPECTOR_TRACE domain=scene scope=transform target={owner:?} revision={:?} open={open} viewport={} viewport_changed={viewport_changed} reads={} read_fields={:?} writes={:?} mounted={} removed={} layout={} structure={}",
                baseline.map(|draft| draft.version.3),
                self.last_viewport.is_some(),
                self.work.reads.len(),
                self.work.reads,
                self.work.writes,
                self.work.mounted,
                self.work.removed,
                self.work.layout,
                self.work.structure,
            );
        }
    }
}

fn present(
    scene: &mut UiScene,
    input: Option<WidgetId>,
    axis: Axis,
    state: AxisValue,
    work: &mut TransformInspectorWork,
) {
    let Some(input) = input else { return };
    if let Some(layout) = patch_widget::<InputNumber>(
        scene,
        input,
        |input| {
            input.value() != state.value
                || input.is_enabled() != state.enabled
                || input.is_read_only() != state.read_only
                || input.is_mixed() != state.mixed
        },
        |input| {
            input.set_enabled(state.enabled);
            input.set_read_only(state.read_only);
            input.set_mixed(state.mixed);
            input.set_value(state.value);
        },
    ) {
        work.writes.push(axis.field());
        work.layout += usize::from(layout);
    }
}

fn build(theme: &Theme, triplet: Triplet) -> Result<InspectorRow<MountedRow>, DeclarativeError> {
    let mut factories = eui::WidgetFactoryRegistry::new();
    register_declarative_factories(&mut factories)?;
    let mut template = TEMPLATE.with(|template| template.instantiate(&factories, theme))?;
    let label = template.id("scene-transform-label").unwrap();
    let inputs = [
        "scene-transform-x",
        "scene-transform-y",
        "scene-transform-z",
    ]
    .map(|name| template.id(name).unwrap());
    template
        .with_unmounted_root_mut(|root| configure(root, label, inputs, triplet))
        .expect("unmounted Transform triplet");
    Ok(InspectorRow::new(
        template.take_root(),
        inputs.to_vec(),
        MountedRow { inputs, template },
    ))
}

fn configure(widget: &mut dyn Widget, label: WidgetId, inputs: [WidgetId; 3], triplet: Triplet) {
    if widget.id() == label {
        widget
            .as_any_mut()
            .downcast_mut::<Label>()
            .unwrap()
            .set_text(triplet.label());
    } else if inputs.contains(&widget.id()) {
        let number = widget.as_any_mut().downcast_mut::<InputNumber>().unwrap();
        match triplet {
            Triplet::Position => {}
            Triplet::Rotation => {
                number.set_step(1.);
                number.set_suffix("°");
            }
            Triplet::Scale => number.set_value(1.),
        }
    } else {
        widget.visit_all_children_mut(&mut |child| configure(child, label, inputs, triplet));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::ProjectRevision;

    fn base() -> TransformDraft {
        let mut ids = SystemIdGenerator;
        TransformDraft::new(
            (ids.generate(), ids.generate(), ProjectRevision::new(1), 1),
            ids.generate(),
            SceneTransform::default(),
        )
    }

    fn value(scene: &UiScene, id: WidgetId) -> (f64, bool) {
        scene
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<InputNumber>().unwrap();
                (input.value(), input.is_read_only())
            })
            .unwrap()
    }

    #[test]
    fn viewport_updates_touch_one_visible_axis_and_no_collapsed_rows() {
        let container = eui::VBox::new();
        let mut rows = TransformRows::new(container.id());
        let mut scene = UiScene::from_boxed(Box::new(container));
        let theme = Theme::default();
        let baseline = base();
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            None,
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work.mounted, 3);
        let x = rows.control_id("scene-position-x").unwrap();
        let y = rows.control_id("scene-position-y").unwrap();
        scene.update(math::Vec2::new(300., 400.), Default::default());
        let mut previous_row_bottom = 0.;
        for triplet in Triplet::ALL {
            let [x_bounds, y_bounds, z_bounds] = triplet.axes().map(|axis| {
                let input = rows.ids[axis.index()].unwrap();
                assert_eq!(rows.axis_for(input), Some(axis));
                scene
                    .with_widget(input, |widget| {
                        assert!(
                            widget
                                .as_any()
                                .downcast_ref::<InputNumber>()
                                .unwrap()
                                .drag_to_adjust()
                        );
                        widget.bounds()
                    })
                    .unwrap()
            });
            assert!(x_bounds.width() > 0.);
            assert!(
                x_bounds.min.x < 74.,
                "the compact label leaves room for the axis fields"
            );
            assert_eq!(x_bounds.min.y, y_bounds.min.y);
            assert_eq!(x_bounds.min.y, z_bounds.min.y);
            assert!(x_bounds.max.x <= y_bounds.min.x && y_bounds.max.x <= z_bounds.min.x);
            assert!(x_bounds.min.y >= previous_row_bottom);
            previous_row_bottom = x_bounds.max.y;
        }

        let mut candidate = baseline.transform;
        candidate.translation[0] = 1e-10;
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            Some(candidate),
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(
            rows.work,
            TransformInspectorWork {
                reads: vec!["position.x"],
                writes: vec!["position.x"],
                ..Default::default()
            }
        );
        assert_eq!(value(&scene, x), (1e-10, true));
        assert_eq!(value(&scene, y), (0., false));

        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            Some(candidate),
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work, TransformInspectorWork::default());

        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            Some(candidate),
            false,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work.removed, 3);
        assert!(rows.work.reads.is_empty());
        assert!(rows.axis_for(x).is_none());
        assert!(scene.with_widget(x, |_| ()).is_none());

        candidate.translation[0] = 7.;
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            Some(candidate),
            false,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work, TransformInspectorWork::default());
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            Some(candidate),
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        let reopened = rows.control_id("scene-position-x").unwrap();
        assert_ne!(x, reopened);
        assert_eq!(value(&scene, reopened), (7., true));
    }

    #[test]
    fn submitted_single_axis_keeps_y_available_and_revision_keeps_widget_identity() {
        let container = eui::VBox::new();
        let mut rows = TransformRows::new(container.id());
        let mut scene = UiScene::from_boxed(Box::new(container));
        let theme = Theme::default();
        let baseline = base();
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            None,
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        let x = rows.control_id("scene-position-x").unwrap();
        let y = rows.control_id("scene-position-y").unwrap();
        scene.update(math::Vec2::new(300., 400.), Default::default());
        let mut submitted = baseline;
        submitted.set_value(0, 12.5);
        rows.sync(
            &mut scene,
            &theme,
            Some(submitted),
            Some(submitted.transform),
            true,
            true,
            false,
            true,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work.reads, ["position.x"]);
        assert_eq!(rows.work.writes, ["position.x"]);
        assert_eq!(value(&scene, x), (12.5, true));
        assert_eq!(value(&scene, y), (0., false));

        let mut version = baseline.version;
        version.3 += 1;
        let accepted = TransformDraft::new(version, baseline.entity, submitted.transform);
        rows.sync(
            &mut scene,
            &theme,
            Some(accepted),
            None,
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work.reads, ["position.x"]);
        assert_eq!(rows.work.writes, ["position.x"]);
        assert!(!rows.work.structure);
        assert_eq!(rows.control_id("scene-position-x"), Some(x));
        assert_eq!(value(&scene, x), (12.5, false));
    }

    #[test]
    fn mixed_axis_updates_only_changed_axis_without_layout() {
        let container = eui::VBox::new();
        let mut rows = TransformRows::new(container.id());
        let mut scene = UiScene::from_boxed(Box::new(container));
        let theme = Theme::default();
        let baseline = base();
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            None,
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        let x = rows.control_id("scene-position-x").unwrap();
        let y = rows.control_id("scene-position-y").unwrap();
        scene.update(math::Vec2::new(300., 400.), Default::default());
        let mut mixed = [false; 9];
        mixed[0] = true;
        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            None,
            true,
            true,
            false,
            false,
            mixed,
        )
        .unwrap();
        assert_eq!(rows.work.reads, ["position.x"]);
        assert_eq!(rows.work.writes, ["position.x"]);
        assert_eq!(rows.work.layout, 0);
        let is_mixed = |scene: &UiScene, id: WidgetId| {
            scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .is_mixed()
                })
                .unwrap()
        };
        assert!(is_mixed(&scene, x));
        assert!(!is_mixed(&scene, y));

        rows.sync(
            &mut scene,
            &theme,
            Some(baseline),
            None,
            true,
            true,
            false,
            false,
            [false; 9],
        )
        .unwrap();
        assert_eq!(rows.work.reads, ["position.x"]);
        assert_eq!(rows.work.writes, ["position.x"]);
        assert!(!is_mixed(&scene, x));
    }
}
