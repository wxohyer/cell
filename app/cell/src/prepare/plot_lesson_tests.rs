//! Acceptance of an officially published lesson. No author parser/compiler or second VM.
use super::*;
use blueprint::{EntryKey, LocalSource, NamedValues, NumericFunctionSelector, ObjectKind, Value};
use cell_player::{
    ApplicationRun, application_runtime_host::ApplicationRuntimeHost,
    functions::diagnostics::LibraryAdvanceDriver, ui::host::RuntimeUiHost,
};
use cell_ui::{UiNodeId, plot::PlotCurveBinding};
use eui_components::plot::{Plot, PlotAnnotation, PlotStatus, PlotView};
use std::{path::PathBuf, time::Duration};
const REQUIRED: &str = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE";
struct Lesson {
    input: Arc<PreparedPlayerInput>,
    run: ApplicationRun<PreparedPlayerInput>,
    host: ApplicationRuntimeHost,
    epochs: LibraryAdvanceDriver,
    names: BTreeMap<String, UiNodeId>,
    bindings: Vec<PlotCurveBinding>,
    last_steps: u64,
}
impl Lesson {
    fn load() -> Self {
        let path = PathBuf::from(std::env::var_os("CELL_PLOT_LESSON_PACKAGE").expect(REQUIRED));
        assert!(
            path.is_file(),
            "official .cellapp package must exist: {}",
            path.display()
        );
        let profile =
            std::env::var("CELL_PLOT_LESSON_PROFILE").unwrap_or_else(|_| "native.raster".into());
        let package = crate::package::open_file(&path, &profile, &crate::native::capabilities())
            .expect("official package loader");
        package.verify_all().unwrap();
        let registry = cell_ui_eui::author_registry();
        let input =
            pollster::block_on(package.prepare_player(&registry, ExecutionPolicy::default()))
                .expect("formal release preparation");
        let root = &input.ui_documents[&input.frozen.root];
        let names = root
            .nodes
            .values()
            .map(|node| (node.name.clone(), node.node))
            .collect();
        let bindings = root.plot_curves.clone();
        assert_eq!(
            bindings.len(),
            8,
            "published lesson must contain 3 ordinary forms and 5 gallery bindings"
        );
        assert_eq!(
            root.nodes
                .values()
                .filter(|node| node.tag == "Plot")
                .count(),
            6
        );
        let ui = RuntimeUiHost::new(
            input.clone(),
            registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
        let run = ApplicationRun::start(input.clone(), &mut host)
            .expect("actual published ApplicationRun");
        host.arrange(run.root_owner(), math::Vec2::new(1600., 1000.))
            .unwrap();
        Self {
            input,
            run,
            host,
            epochs: Default::default(),
            names,
            bindings,
            last_steps: 0,
        }
    }
    fn node(&self, name: &str) -> UiNodeId {
        *self.names.get(name).unwrap_or_else(|| {
            panic!(
                "missing published node {name}; names={:?}",
                self.names.keys()
            )
        })
    }
    fn binding(&self, label: &str) -> PlotCurveBinding {
        self.bindings
            .iter()
            .find(|b| b.label == label)
            .unwrap_or_else(|| panic!("missing binding {label}"))
            .clone()
    }
    fn frame(&mut self, delta: Duration) {
        self.epochs.begin_frame();
        let epoch = self.epochs.work_epoch();
        let report = self
            .run
            .drive_frame(&mut self.host, delta, Default::default(), epoch)
            .unwrap();
        self.last_steps = report.tick.as_ref().map(|tick| tick.steps).unwrap_or(0);
        self.epochs.end_frame();
        self.host
            .arrange(self.run.root_owner(), math::Vec2::new(1600., 1000.))
            .unwrap();
        assert_eq!(
            self.run.observe().faulted_instances,
            0,
            "{:?}",
            self.run.observe().diagnostics
        );
    }
    fn geometry(
        &self,
        binding: &PlotCurveBinding,
    ) -> (Option<PlotStatus>, math::plot::SampledCurve) {
        let driver = self.host.driver(self.run.root_owner()).unwrap();
        let widget = driver.widget_for(binding.target).unwrap();
        driver
            .scene()
            .with_widget(widget, |widget| {
                let plot = widget.as_any().downcast_ref::<Plot>().unwrap();
                (
                    plot.series_status(&binding.id.to_string()).cloned(),
                    plot.sampled_curve(&binding.id.to_string())
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .unwrap()
    }
    fn settle(&mut self, label: &str) {
        let binding = self.binding(label);
        for _ in 0..2000 {
            self.frame(Duration::from_millis(16));
            let (status, curve) = self.geometry(&binding);
            if matches!(status, Some(PlotStatus::Ready | PlotStatus::Limited))
                && !curve.segments.is_empty()
            {
                let instance = self.run.root_instance().unwrap();
                let observed = self.run.session().observe_instance(instance).unwrap();
                if observed.tasks == 0 && observed.queued_events == 0 {
                    return;
                }
            }
            if let Some(PlotStatus::Error(error)) = status {
                panic!("published curve {label}: {error}");
            }
        }
        panic!(
            "published curve {label} did not settle: {:?}",
            self.geometry(&binding).0
        );
    }
    fn text(&self, name: &str) -> String {
        self.host
            .driver(self.run.root_owner())
            .unwrap()
            .get_text(self.node(name))
            .unwrap()
    }
    fn number(&self, name: &str) -> f64 {
        self.host
            .driver(self.run.root_owner())
            .unwrap()
            .get_number(self.node(name))
            .unwrap()
    }
    fn emit(&mut self, node: &str, event: &str, value: Option<Value>) {
        let instance = self.run.root_instance().unwrap();
        let owner = self.input.programs[&self.input.frozen.root].owner;
        let target = Some(LocalSource {
            owner,
            kind: ObjectKind::UiWidget,
            object: self.node(node).into_raw(),
        });
        let routes = self
            .run
            .session()
            .host_event_routes(instance, event, target)
            .unwrap();
        assert_eq!(routes.len(), 1, "actual typed event route {node}/{event}");
        let mut values = NamedValues::new();
        for parameter in &routes[0].parameters {
            assert_eq!(parameter.name, "value");
            let value = value.clone().expect("event requires value");
            assert_eq!(value.value_type(), parameter.ty);
            values.insert(parameter.id, value);
        }
        let jobs = self
            .run
            .session_mut()
            .emit_host_event(instance, event, target, values)
            .unwrap();
        assert_eq!(jobs.len(), 1);
    }
    fn queue_number_actions(&mut self, actions: &[(String, f64)]) {
        let actions: Vec<_> = actions
            .iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    eui::SemanticsAction::SetValue(value.to_string()),
                )
            })
            .collect();
        self.queue_semantics_actions(&actions);
    }
    fn queue_semantics_actions(&mut self, actions: &[(String, eui::SemanticsAction)]) {
        let owner = self.run.root_owner();
        let mut collector = input::UiInputCollector::default();
        collector.focus_gained();
        self.host
            .update_input_frame(
                self.run.session_mut(),
                owner,
                math::Vec2::new(1600., 1000.),
                &collector.next_frame_with_delta(None, 0.),
            )
            .unwrap();
        for (name, action) in actions {
            let target = self
                .host
                .driver(owner)
                .unwrap()
                .widget_for(self.node(name))
                .unwrap();
            self.host
                .queue_accessibility_action_after_input(
                    eui::SemanticsActionRequest {
                        target,
                        action: action.clone(),
                    },
                    0,
                )
                .expect("actual Host semantic queue must accept numeric action");
        }
        self.host
            .update_input_frame(
                self.run.session_mut(),
                owner,
                math::Vec2::new(1600., 1000.),
                &collector.next_frame_with_delta(None, 0.),
            )
            .expect("canonical input batch must dispatch the queued accessibility values");
    }
    fn click(&mut self, name: &str) {
        self.emit(name, "ui.activate", None);
    }
    fn coefficient(&mut self, index: usize, value: f64) {
        self.emit(
            &format!("系数{index}数字"),
            "ui.value_changed",
            Some(Value::Float(value)),
        );
    }
    fn coefficients(&self) -> [f64; 3] {
        let binding = self.binding("一般式");
        let program = &self.input.programs[&self.input.frozen.root];
        let entry = &program.entries[&EntryKey::Function(binding.function)];
        ["a", "b", "c"].map(|name| {
            let port = entry.inputs.iter().find(|p| p.name == name).unwrap().id;
            let variable = binding.parameters[&port];
            let Value::Float(value) = self
                .run
                .session()
                .variable(self.run.root_instance().unwrap(), variable)
                .unwrap()
            else {
                panic!("non-number coefficient")
            };
            value
        })
    }
    fn assert_curve(&self, label: &str) {
        let binding = self.binding(label);
        let (status, curve) = self.geometry(&binding);
        assert!(matches!(
            status,
            Some(PlotStatus::Ready | PlotStatus::Limited)
        ));
        assert!(!curve.segments.is_empty());
        let [a, b, c] = self.coefficients();
        for point in curve.segments.iter().flatten() {
            assert!(point.x.is_finite() && point.y.is_finite());
            let expected = (a * point.x + b) * point.x + c;
            assert!(
                (point.y - expected).abs() <= 1e-9 * (1. + expected.abs()),
                "{label}: {point:?} != {expected}"
            );
        }
    }
    fn annotations(&self) -> Vec<PlotAnnotation> {
        let driver = self.host.driver(self.run.root_owner()).unwrap();
        let widget = driver.widget_for(self.node("函数曲线")).unwrap();
        driver
            .scene()
            .with_widget(widget, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Plot>()
                    .unwrap()
                    .annotations()
                    .to_vec()
            })
            .unwrap()
    }
    fn trace_points(&self) -> usize {
        let key = self.binding("一般式").id.to_string();
        let driver = self.host.driver(self.run.root_owner()).unwrap();
        let widget = driver.widget_for(self.node("函数曲线")).unwrap();
        driver
            .scene()
            .with_widget(widget, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Plot>()
                    .unwrap()
                    .trace_curve(&key)
                    .map(|curve| curve.segments.iter().map(Vec::len).sum())
                    .unwrap_or(0)
            })
            .unwrap()
    }
    fn assert_markers(&self, points: &[(f64, f64)]) {
        let actual: Vec<_> = self
            .annotations()
            .into_iter()
            .filter_map(|annotation| match annotation {
                PlotAnnotation::Point { position, .. } => Some(position),
                _ => None,
            })
            .collect();
        assert_eq!(
            actual.len(),
            points.len(),
            "published annotations must have exactly the current snapshot's vertex/root markers"
        );
        for (x, y) in points {
            assert!(
                actual
                    .iter()
                    .any(|p| (p.x - x).abs() < 1e-9 && (p.y - y).abs() < 1e-9),
                "missing current marker ({x},{y}) in {actual:?}"
            );
        }
    }
    fn view(&self) -> PlotView {
        let driver = self.host.driver(self.run.root_owner()).unwrap();
        let widget = driver.widget_for(self.node("函数曲线")).unwrap();
        driver
            .scene()
            .with_widget(widget, |widget| {
                widget.as_any().downcast_ref::<Plot>().unwrap().view()
            })
            .unwrap()
    }
}
impl Drop for Lesson {
    fn drop(&mut self) {
        self.run.stop(&mut self.host);
    }
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_eight_numeric_functions_and_mount_use_the_actual_prepared_program() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    assert_eq!(lesson.coefficients(), [1., -2., -3.]);
    lesson.assert_curve("一般式");
    lesson.assert_markers(&[(1., -4.), (-1., 0.), (3., 0.)]);
    assert_eq!(lesson.text("当前表达式"), "y=(1)x^2+(-2)x+(-3)");
    let properties = lesson.text("数学性质");
    assert!(properties.contains("顶点 (1, -4)"));
    assert!(properties.contains("-1") && properties.contains('3'));
    let instance = lesson.run.root_instance().unwrap();
    for binding in lesson.bindings.clone() {
        let plan = lesson
            .run
            .session()
            .numeric_function(
                instance,
                NumericFunctionSelector {
                    function: binding.function,
                    x: binding.x,
                    y: binding.y,
                    valid: binding.valid,
                },
            )
            .expect("each published ordinary function must qualify");
        let parameters = binding
            .parameters
            .iter()
            .map(|(port, variable)| {
                (
                    *port,
                    lesson.run.session().variable(instance, *variable).unwrap(),
                )
            })
            .collect();
        let handle = lesson
            .run
            .session_mut()
            .begin_numeric_batch(
                instance,
                plan,
                parameters,
                vec![-2., 0., 2.],
                Default::default(),
            )
            .unwrap();
        let result = (0..2000)
            .find_map(|_| {
                let result = lesson
                    .run
                    .session_mut()
                    .take_numeric_batch_result(handle)
                    .unwrap();
                if result.is_none() {
                    lesson.frame(Duration::ZERO);
                }
                result
            })
            .expect("published numeric batch must complete");
        for sample in result.samples {
            let expected = match binding.label.as_str() {
                "一般式" | "顶点式" | "交点式" => {
                    Some(sample.x * sample.x - 2. * sample.x - 3.)
                }
                "a·sin(bx+c)" => Some(sample.x.sin()),
                "a·exp(bx)" => Some(sample.x.exp()),
                "ln(x)" => (sample.x > 0.).then(|| sample.x.ln()),
                "1/x" => (sample.x != 0.).then(|| 1. / sample.x),
                "分段：x<0 时 -2，否则 2" => Some(if sample.x < 0. { -2. } else { 2. }),
                other => panic!("unexpected published curve {other}"),
            };
            assert_eq!(sample.valid, expected.is_some());
            assert!(sample.y.is_finite());
            if let Some(expected) = expected {
                assert!((sample.y - expected).abs() < 1e-12);
            }
        }
    }
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_typed_events_keep_formula_properties_and_curve_on_one_parameter_snapshot() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let view = lesson.view();
    lesson.coefficient(0, 2.);
    lesson.settle("一般式");
    assert_eq!(lesson.coefficients(), [2., -2., -3.]);
    lesson.assert_curve("一般式");
    lesson.assert_markers(&[
        (0.5, -3.5),
        ((1. - 7_f64.sqrt()) * 0.5, 0.),
        ((1. + 7_f64.sqrt()) * 0.5, 0.),
    ]);
    assert_eq!(lesson.text("当前表达式"), "y=(2)x^2+(-2)x+(-3)");
    assert!(lesson.text("数学性质").contains("顶点 (0.5, -3.5)"));
    for name in ["系数0数字", "系数0滑条"] {
        assert_eq!(lesson.number(name), 2.);
    }
    lesson.click("顶点式");
    lesson.settle("顶点式");
    assert_eq!(lesson.coefficients(), [2., -2., -3.]);
    lesson.assert_curve("顶点式");
    assert_eq!(lesson.view(), view);
    lesson.click("交点式");
    lesson.settle("交点式");
    lesson.assert_curve("交点式");
    assert_eq!(lesson.view(), view);
    lesson.click("一般式");
    lesson.settle("一般式");
    lesson.emit("独立探究", "ui.value_changed", Some(Value::Bool(true)));
    lesson.settle("一般式");
    lesson.coefficient(0, 3.);
    lesson.settle("一般式");
    lesson.click("顶点式");
    lesson.settle("顶点式");
    lesson.coefficient(1, 2.);
    lesson.settle("顶点式");
    lesson.click("一般式");
    lesson.settle("一般式");
    assert_eq!(lesson.coefficients(), [3., -2., -3.]);
    lesson.click("顶点式");
    lesson.settle("顶点式");
    assert_eq!(lesson.number("系数1数字"), 2.);
    lesson.assert_curve("顶点式");
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_strict_invalid_cancel_degenerate_and_no_real_root_transitions_preserve_authority()
 {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let old = lesson.coefficients();
    let formula = lesson.text("当前表达式");
    lesson.coefficient(0, 0.);
    for _ in 0..64 {
        lesson.frame(Duration::from_millis(16));
    }
    assert_eq!(lesson.coefficients(), old);
    assert_eq!(lesson.text("当前表达式"), formula);
    lesson.click("取消无效输入");
    lesson.settle("一般式");
    assert_eq!(lesson.number("系数0数字"), 1.);
    lesson.emit("观察退化", "ui.value_changed", Some(Value::Bool(true)));
    lesson.settle("一般式");
    lesson.click("顶点式");
    lesson.settle("顶点式");
    lesson.coefficient(0, 0.);
    lesson.settle("顶点式");
    assert_eq!(lesson.coefficients(), [0., 0., -4.]);
    lesson.assert_curve("顶点式");
    assert!(lesson.text("数学性质").contains("常函数"));
    lesson.click("重置参数");
    lesson.settle("一般式");
    lesson.click("无根");
    lesson.settle("一般式");
    let no_root = lesson.coefficients();
    assert_eq!(no_root, [1., -2., 2.]);
    lesson.assert_markers(&[(1., 1.)]);
    let view = lesson.view();
    lesson.click("交点式");
    for _ in 0..64 {
        lesson.frame(Duration::from_millis(16));
    }
    assert_eq!(lesson.coefficients(), no_root);
    assert!(lesson.text("数学性质").contains("无实根"));
    assert_eq!(lesson.view(), view);
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_viewport_gallery_and_pause_do_not_mutate_coefficients_or_publish_nonfinite_geometry()
 {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let coefficients = lesson.coefficients();
    let initial = lesson.view();
    let node = lesson.node("函数曲线");
    let driver = lesson.host.driver(lesson.run.root_owner()).unwrap();
    let widget = driver.widget_for(node).unwrap();
    let center = driver
        .scene()
        .with_widget(widget, |widget| {
            let r = widget.as_any().downcast_ref::<Plot>().unwrap().plot_rect();
            (r.min + r.max) * 0.5
        })
        .unwrap();
    let mut input = input::UiInputCollector::default();
    input.focus_gained();
    input.pointer_moved(center);
    input.pinch(0.2);
    let owner = lesson.run.root_owner();
    lesson
        .host
        .update_input_frame(
            lesson.run.session_mut(),
            owner,
            math::Vec2::new(1600., 1000.),
            &input.next_frame_with_delta(None, 0.),
        )
        .unwrap();
    lesson.settle("一般式");
    assert_ne!(lesson.view(), initial);
    assert_eq!(lesson.coefficients(), coefficients);
    lesson.emit("顶点轨迹", "ui.value_changed", Some(Value::Bool(true)));
    lesson.settle("一般式");
    let clock = lesson.run.observe().active_time;
    lesson.run.pause().unwrap();
    lesson.frame(Duration::from_secs(31));
    assert_eq!(lesson.run.observe().active_time, clock);
    lesson.run.resume().unwrap();
    lesson.click("通用函数画廊");
    for label in [
        "a·sin(bx+c)",
        "a·exp(bx)",
        "ln(x)",
        "1/x",
        "分段：x<0 时 -2，否则 2",
    ] {
        lesson.settle(label);
        let (status, curve) = lesson.geometry(&lesson.binding(label));
        eprintln!(
            "gallery {label}: {status:?}, {} segments, {} evaluations",
            curve.segments.len(),
            curve.evaluations
        );
        for point in curve.segments.iter().flatten() {
            assert!(point.x.is_finite() && point.y.is_finite());
        }
        if label == "ln(x)" {
            assert!(curve.segments.iter().flatten().all(|p| p.x > 0.));
        }
        if label.starts_with("分段") {
            for segment in &curve.segments {
                assert!(
                    !segment.iter().any(|p| p.y < 0.) || !segment.iter().any(|p| p.y > 0.),
                    "piecewise jump must not become a connecting stroke"
                );
            }
        }
        if label == "1/x" {
            for segment in &curve.segments {
                assert!(!segment.iter().any(|p| p.x < 0.) || !segment.iter().any(|p| p.x > 0.));
            }
        }
    }
    assert_eq!(lesson.coefficients(), coefficients);
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_trace_records_parameter_revisions_not_redraws_and_ages_only_in_running_time() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    lesson.emit("顶点轨迹", "ui.value_changed", Some(Value::Bool(true)));
    lesson.settle("一般式");
    let initial = lesson.trace_points();
    assert!(initial > 0);
    lesson.coefficient(0, 2.);
    lesson.settle("一般式");
    let second = lesson.trace_points();
    assert!(second > initial);
    lesson.coefficient(0, 3.);
    lesson.settle("一般式");
    let third = lesson.trace_points();
    assert!(third > second);
    for _ in 0..32 {
        lesson.frame(Duration::ZERO);
    }
    assert_eq!(
        lesson.trace_points(),
        third,
        "redraw/service turns must not append duplicate trajectory points"
    );
    let clock = lesson.run.observe().active_time;
    lesson.run.pause().unwrap();
    for _ in 0..31 {
        lesson.frame(Duration::from_secs(1));
    }
    assert_eq!(lesson.run.observe().active_time, clock);
    assert_eq!(
        lesson.trace_points(),
        third,
        "paused wall time must not expire active-time traces"
    );
    lesson.run.resume().unwrap();
    for _ in 0..31 {
        lesson.frame(Duration::from_secs(1));
    }
    assert!(lesson.run.observe().active_time >= clock + Duration::from_secs(31));
    assert_eq!(
        lesson.trace_points(),
        0,
        "30s trajectory samples must expire after running time advances"
    );
    lesson.coefficient(0, 4.);
    lesson.settle("一般式");
    assert!(lesson.trace_points() > 0);
    let coefficients = lesson.coefficients();
    let view = lesson.view();
    lesson.click("清除轨迹");
    lesson.settle("一般式");
    assert_eq!(lesson.trace_points(), 0);
    assert_eq!(lesson.coefficients(), coefficients);
    assert_eq!(lesson.view(), view);
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_rapid_real_host_numeric_batch_preserves_last_confirmation_per_field() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let view = lesson.view();
    let mut actions = vec![];
    for round in 0..20 {
        for (index, value) in [
            (0, 1. + (round % 4) as f64),
            (1, (round % 7) as f64 - 3.),
            (2, (round % 9) as f64 - 4.),
        ] {
            actions.push((format!("系数{index}数字"), value));
        }
    }
    assert_eq!(actions.len(), 60);
    lesson.queue_number_actions(&actions);
    let instance = lesson.run.root_instance().unwrap();
    assert!(
        lesson
            .run
            .session()
            .observe_instance(instance)
            .unwrap()
            .queued_events
            > 0,
        "the baseline must queue real handler work before its first Runtime drive"
    );
    let binding = lesson.binding("一般式");
    let retained = lesson.geometry(&binding).1.segments;
    assert!(!retained.is_empty());
    let mut complete = false;
    for _ in 0..2000 {
        lesson.frame(Duration::from_millis(16));
        let observed = lesson.run.session().observe_instance(instance).unwrap();
        let (status, curve) = lesson.geometry(&binding);
        if observed.tasks > 0 || observed.queued_events > 0 {
            assert_eq!(
                status,
                Some(PlotStatus::Sampling),
                "pending handlers must not present old geometry as accepted final data"
            );
            assert_eq!(
                curve.segments, retained,
                "pending handlers must preserve the last complete geometry without claiming current Ready"
            );
        } else if matches!(status, Some(PlotStatus::Ready | PlotStatus::Limited))
            && !curve.segments.is_empty()
        {
            complete = true;
            break;
        }
    }
    assert!(complete, "rapid actual UI handler batch did not settle");
    lesson.assert_curve("一般式");
    assert_eq!(
        lesson.coefficients(),
        [4., 2., -3.],
        "only the final confirmed a/b/c values may win"
    );
    for (index, expected) in [4., 2., -3.].into_iter().enumerate() {
        assert_eq!(lesson.number(&format!("系数{index}数字")), expected);
    }
    assert_eq!(lesson.text("当前表达式"), "y=(4)x^2+(2)x+(-3)");
    assert!(lesson.text("数学性质").contains("顶点 (-0.25, -3.25)"));
    lesson.assert_curve("一般式");
    assert_eq!(lesson.view(), view);
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_native_cpu_wall_parameter_to_ready_benchmark() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let binding = lesson.binding("一般式");
    let mut milliseconds = vec![];
    let mut evaluations = vec![];
    let mut maximum_frame_steps = 0;
    for round in 0..50 {
        let a = 2. + (round % 3) as f64;
        let started = std::time::Instant::now();
        lesson.queue_number_actions(&[("系数0数字".into(), a)]);
        let mut ready = false;
        for _ in 0..2000 {
            lesson.frame(Duration::from_millis(16));
            maximum_frame_steps = maximum_frame_steps.max(lesson.last_steps);
            let (status, curve) = lesson.geometry(&binding);
            let observed = lesson
                .run
                .session()
                .observe_instance(lesson.run.root_instance().unwrap())
                .unwrap();
            if observed.tasks == 0
                && observed.queued_events == 0
                && matches!(status, Some(PlotStatus::Ready | PlotStatus::Limited))
                && !curve.segments.is_empty()
            {
                evaluations.push(curve.evaluations);
                ready = true;
                break;
            }
        }
        assert!(ready);
        milliseconds.push(started.elapsed().as_secs_f64() * 1000.);
        assert_eq!(lesson.coefficients()[0], a);
        lesson.assert_curve("一般式");
    }
    let mut sorted = milliseconds.clone();
    sorted.sort_by(f64::total_cmp);
    let p50 = sorted[24];
    let p95 = sorted[47];
    println!(
        "{}",
        serde_json::json!({"benchmark":"published_lesson_parameter_confirmation_to_curve_ready","scope":"native headless CPU input/handler/sampling/layout; no GPU presentation; not RSS","rounds":50,"wall_ms":milliseconds,"p50_ms":p50,"p95_ms":p95,"goal_ms":50,"goal_p95_met":p95<=50.,"evaluations":evaluations,"max_single_drive_frame_vm_steps":maximum_frame_steps})
    );
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_gallery_explicit_parameters_change_real_numeric_plans_and_plot_projections_only()
{
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let canonical = lesson.coefficients();
    lesson.click("通用函数画廊");
    lesson.settle("a·sin(bx+c)");
    lesson.settle("a·exp(bx)");
    for (name, value) in [("画廊系数a", 2.), ("画廊系数b", 0.5), ("画廊系数c", 1.)] {
        lesson.emit(name, "ui.value_changed", Some(Value::Float(value)));
        lesson.settle("a·sin(bx+c)");
        lesson.settle("a·exp(bx)");
    }
    assert_eq!(
        lesson.coefficients(),
        canonical,
        "gallery parameters must never overwrite the lesson polynomial"
    );
    let instance = lesson.run.root_instance().unwrap();
    for label in ["a·sin(bx+c)", "a·exp(bx)"] {
        let binding = lesson.binding(label);
        let expected = |x: f64| {
            if label == "a·sin(bx+c)" {
                2. * (0.5 * x + 1.).sin()
            } else {
                2. * (0.5 * x).exp()
            }
        };
        let plan = lesson
            .run
            .session()
            .numeric_function(
                instance,
                NumericFunctionSelector {
                    function: binding.function,
                    x: binding.x,
                    y: binding.y,
                    valid: binding.valid,
                },
            )
            .unwrap();
        let parameters = binding
            .parameters
            .iter()
            .map(|(port, variable)| {
                (
                    *port,
                    lesson.run.session().variable(instance, *variable).unwrap(),
                )
            })
            .collect();
        let handle = lesson
            .run
            .session_mut()
            .begin_numeric_batch(
                instance,
                plan,
                parameters,
                vec![-2., 0., 2.],
                Default::default(),
            )
            .unwrap();
        let result = (0..2000)
            .find_map(|_| {
                let result = lesson
                    .run
                    .session_mut()
                    .take_numeric_batch_result(handle)
                    .unwrap();
                if result.is_none() {
                    lesson.frame(Duration::ZERO);
                }
                result
            })
            .unwrap();
        for sample in result.samples {
            assert!(sample.valid);
            assert!((sample.y - expected(sample.x)).abs() < 1e-12);
        }
        let (_, curve) = lesson.geometry(&binding);
        assert!(!curve.segments.is_empty());
        for point in curve.segments.iter().flatten() {
            let y = expected(point.x);
            assert!(
                (point.y - y).abs() < 1e-9 * (1. + y.abs()),
                "{label} stale projection {point:?} != {y}"
            );
        }
    }
}
#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_repeated_root_has_one_coincident_vertex_root_marker() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    lesson.click("重根");
    lesson.settle("一般式");
    assert_eq!(lesson.coefficients(), [1., -2., 1.]);
    lesson.assert_markers(&[(1., 0.)]);
    assert!(lesson.annotations().iter().any(
        |annotation| matches!(annotation,PlotAnnotation::Point{label,..} if label.contains("重根"))
    ));
    assert!(lesson.text("数学性质").contains("实根 x = 1"));
    lesson.assert_curve("一般式");
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_rapid_mixed_reset_form_and_numeric_semantics_respect_confirmation_order() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let view = lesson.view();
    let mut actions = vec![];
    for round in 0..16 {
        for (index, value) in [
            (0, 1. + (round % 4) as f64),
            (1, (round % 7) as f64 - 3.),
            (2, (round % 9) as f64 - 4.),
        ] {
            actions.push((
                format!("系数{index}数字"),
                eui::SemanticsAction::SetValue(value.to_string()),
            ));
        }
    }
    actions.extend([
        ("重置参数".into(), eui::SemanticsAction::Activate),
        ("顶点式".into(), eui::SemanticsAction::Activate),
        (
            "系数1数字".into(),
            eui::SemanticsAction::SetValue("2".into()),
        ),
        (
            "系数2数字".into(),
            eui::SemanticsAction::SetValue("5".into()),
        ),
    ]);
    assert_eq!(actions.len(), 52);
    lesson.queue_semantics_actions(&actions);
    lesson.settle("顶点式");
    assert_eq!(
        lesson.coefficients(),
        [1., -4., 9.],
        "late reset, form selection, h=2 and k=5 must supersede all earlier queued values"
    );
    assert_eq!(lesson.number("系数0数字"), 1.);
    assert_eq!(lesson.number("系数1数字"), 2.);
    assert_eq!(lesson.number("系数2数字"), 5.);
    assert_eq!(lesson.text("当前表达式"), "y=(1)(x-(2))^2+(5)");
    assert!(lesson.text("数学性质").contains("顶点 (2, 5)"));
    lesson.assert_curve("顶点式");
    assert_eq!(lesson.view(), view);
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_layout_keeps_numeric_controls_usable_and_long_formula_contained() {
    fn pump_handlers(lesson: &mut Lesson) {
        for _ in 0..2000 {
            lesson.frame(Duration::from_millis(16));
            let observed = lesson
                .run
                .session()
                .observe_instance(lesson.run.root_instance().unwrap())
                .unwrap();
            if observed.tasks == 0 && observed.queued_events == 0 {
                return;
            }
        }
        panic!("ordinary formula handlers failed to settle");
    }
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let bounds = |lesson: &Lesson, name: &str| {
        let driver = lesson.host.driver(lesson.run.root_owner()).unwrap();
        driver
            .scene()
            .with_widget(driver.widget_for(lesson.node(name)).unwrap(), |w| {
                w.bounds()
            })
            .unwrap()
    };
    for size in [math::Vec2::new(1180., 720.), math::Vec2::new(1600., 1000.)] {
        lesson.queue_number_actions(&[
            ("系数0数字".into(), 1.),
            ("系数1数字".into(), -2.),
            ("系数2数字".into(), -3.),
        ]);
        pump_handlers(&mut lesson);
        assert_eq!(lesson.text("当前表达式"), "y=(1)x^2+(-2)x+(-3)");
        let short_formula_len = lesson.text("当前表达式").len();
        lesson.host.arrange(lesson.run.root_owner(), size).unwrap();
        assert_eq!(
            lesson.text("坐标范围字段说明"),
            "坐标范围（从左到右）：x 最小 / x 最大 / y 最小 / y 最大"
        );
        let range_label = bounds(&lesson, "坐标范围字段说明");
        assert!(
            range_label.height() >= 20. && range_label.min.y >= 0. && range_label.max.y <= size.y,
            "range label not visible at {size:?}: {range_label:?}"
        );
        for name in ["x最小值", "x最大值", "y最小值", "y最大值"] {
            let r = bounds(&lesson, name);
            assert!(r.height() >= 28., "{size:?}/{name}: {r:?}");
        }
        let left = bounds(&lesson, "系数区独立滚动");
        for name in ["系数0数字", "系数1数字", "系数2数字"] {
            let r = bounds(&lesson, name);
            assert!(
                r.min.x >= left.min.x - 0.5 && r.max.x <= left.max.x + 0.5,
                "{size:?}/{name}: {r:?} outside {left:?}"
            );
        }
        let names = ["课题", "应用范围", "一般式", "函数曲线"];
        let before = names.map(|name| bounds(&lesson, name).width());
        lesson.queue_number_actions(&[
            ("系数0数字".into(), 1.2345678901234567),
            ("系数1数字".into(), -987654321.1234567),
            ("系数2数字".into(), 876543210.1234567),
        ]);
        pump_handlers(&mut lesson);
        let long_formula = lesson.text("当前表达式");
        assert!(
            long_formula.len() > short_formula_len + 20,
            "long formula not published: {long_formula}"
        );
        assert!(
            long_formula.contains("987654321"),
            "long coefficient missing: {long_formula}"
        );
        lesson.host.arrange(lesson.run.root_owner(), size).unwrap();
        for (name, width) in names.into_iter().zip(before) {
            let after = bounds(&lesson, name);
            assert!(
                (after.width() - width).abs() < 0.5
                    && after.min.x >= 0.
                    && after.max.x <= size.x + 0.5,
                "{size:?}/{name}: width {width} became {after:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires official recipe package via CELL_PLOT_LESSON_PACKAGE"]
fn official_lesson_unrelated_visibility_handler_never_erases_completed_curve() {
    let mut lesson = Lesson::load();
    lesson.settle("一般式");
    let binding = lesson.binding("一般式");
    let previous = lesson.geometry(&binding).1.segments;
    assert!(!previous.is_empty());
    let coefficients = lesson.coefficients();
    lesson.click("显示 / 隐藏性质答案");
    for _ in 0..1000 {
        lesson.frame(Duration::from_millis(16));
        assert_eq!(
            lesson.geometry(&binding).1.segments,
            previous,
            "unrelated answer visibility may not erase or resample stable curve"
        );
        let observed = lesson
            .run
            .session()
            .observe_instance(lesson.run.root_instance().unwrap())
            .unwrap();
        if observed.tasks == 0 && observed.queued_events == 0 {
            assert_eq!(lesson.coefficients(), coefficients);
            return;
        }
    }
    panic!("answer visibility handler did not settle");
}
