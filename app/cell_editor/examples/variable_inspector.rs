//! 独立窗口承载真实 RunSession。只创建内存中的验收蓝图。
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use blueprint::{
    CompiledEntry, CompiledProgram, CompiledStructField, CompiledTypeDeclaration,
    DebugCapturePolicy, DebugCommand, DebugGranularity, DebugPauseReason, DebugPolicy,
    DebugSnapshotLimits, DefinitionSourceKey, EntryKey, FrozenResourceRef, Graph, Node, NodeKind,
    OwnerId, ResourceKind, ResourceVersion, SourceLocation, SourceOwner, TypeKey, TypedStructValue,
    Value, ValueType,
};
use blueprint_definition::{GraphId, VariableId};
use blueprint_editor_frontend::variable_inspection::{
    BlueprintMember, BlueprintMemberPage, BlueprintVariableInspection,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_runtime::{DebugFrameLease, DebugTaskLease, NullHost, OwnerKind, RunSession};
use eui::{
    Align, Button, HBox, LinearSlot, Message, UiActionKind, UiFrame, UiRuntime, UiScene, VBox,
    WidgetId,
};
use eui_components::variable_inspector::{
    VariableInspector, VariableInspectorAction, VariableInspectorContext,
    VariableInspectorContextKind, VariableInspectorReadError, VariableInspectorRequest,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use uuid::Uuid;

const LIMITS: DebugSnapshotLimits = DebugSnapshotLimits {
    frames: 8,
    values: 96,
    bytes: 16 * 1024,
};
const PAGE: usize = 64;

struct Fixture {
    program: Arc<CompiledProgram>,
    key: EntryKey,
    function: GraphId,
    breakpoint: SourceLocation,
    watch: SourceLocation,
    names: BTreeMap<VariableId, String>,
}

fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(9401);
    let source_owner = SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(source_owner);
    let speed = ids.generate();
    program
        .variables
        .insert(speed, (ValueType::Int, Value::Int(12)));
    let caption = ids.generate();
    program.variables.insert(
        caption,
        (ValueType::Str, Value::Str("private fixture text".into())),
    );
    let position = ids.generate();
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: source_owner.project,
            resource: source_owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        },
        definition: source_owner.definition,
    };
    program.definition_source = Some(source);
    let position_type = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    let x = ids.generate();
    let y = ids.generate();
    program.types.insert(
        position_type.clone(),
        CompiledTypeDeclaration::Struct {
            fields: BTreeMap::from([(x, field("x")), (y, field("y"))]),
        },
    );
    let point = TypedStructValue::new(
        &program.types,
        position_type.clone(),
        BTreeMap::from([(x, Value::Int(12)), (y, Value::Int(4))]),
    )
    .unwrap();
    program.variables.insert(
        position,
        (ValueType::Typed(position_type), Value::Struct(point)),
    );
    let mut names = BTreeMap::from([
        (speed, "Speed".into()),
        (caption, "Caption".into()),
        (position, "Position".into()),
    ]);
    for index in 0..72 {
        let id = ids.generate();
        program
            .variables
            .insert(id, (ValueType::Int, Value::Int(index)));
        names.insert(id, format!("Sample_{index:02}"));
    }
    let export = ids.generate();
    let root_id = ids.generate();
    let function = ids.generate();
    let key = EntryKey::Task(ids.generate());
    let mut root = Graph::new();
    root.add_node(Node::new("begin", NodeKind::BeginPlay));
    root.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            export,
            purity: Default::default(),
            inputs: Default::default(),
            outputs: Default::default(),
        },
    ));
    root.connect_execution("begin", "then", "call").unwrap();

    let mut child = Graph::new();
    child.add_node(Node::new("begin", NodeKind::BeginPlay));
    child.add_node(Node::new(
        "next",
        NodeKind::Const {
            value: Value::Int(16),
        },
    ));
    child.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: speed,
            ty: ValueType::Int,
        },
    ));
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: Default::default(),
        },
    ));
    child.connect_execution("begin", "then", "set").unwrap();
    child.connect_execution("set", "then", "return").unwrap();
    child.connect("next", "out", "set", "value").unwrap();

    let local = ids.generate();
    program.locals.insert(
        function,
        BTreeMap::from([(
            local,
            blueprint::CompiledLocalVariable {
                id: local,
                name: "StepCount".into(),
                data_type: ValueType::Int,
                default: Value::Int(3),
            },
        )]),
    );
    for (graph, code) in [(root_id, root), (function, child)] {
        for node in code.nodes.keys() {
            program.sources.nodes.insert(
                (graph, node.clone()),
                SourceLocation {
                    owner: source_owner,
                    graph,
                    node: Some(ids.generate()),
                    pin: None,
                    port: None,
                },
            );
        }
        program.graphs.insert(graph, Arc::new(code));
    }
    for (key, graph) in [(key, root_id), (EntryKey::Function(export), function)] {
        program.entries.insert(
            key,
            CompiledEntry {
                graph,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
    }
    let breakpoint = program.sources.nodes[&(function, "set".into())].clone();
    let watch = SourceLocation {
        pin: Some(ids.generate()),
        ..breakpoint.clone()
    };
    program
        .sources
        .pins
        .insert((function, "set".into(), "value".into()), watch.clone());
    Fixture {
        program: Arc::new(program),
        key,
        function,
        breakpoint,
        watch,
        names,
    }
}

fn field(name: &str) -> CompiledStructField {
    CompiledStructField {
        name: name.into(),
        data_type: ValueType::Int,
        numeric: None,
    }
}

struct InspectionRun {
    session: RunSession,
    series: Uuid,
    capture: Uuid,
    instance_name: &'static str,
}

impl InspectionRun {
    fn start(fixture: &Fixture, instance_name: &'static str) -> Result<Self> {
        let mut session = RunSession::new(Default::default(), Default::default())?;
        let source = fixture
            .program
            .definition_source
            .context("验收蓝图缺少冻结来源")?;
        session.freeze_resources(vec![source.resource])?;
        session.set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())?;
        let owner = session.create_owner(OwnerKind::Ui, None)?;
        let instance = session.register_instance(
            owner,
            Arc::clone(&fixture.program),
            Default::default(),
            &NullHost,
        )?;
        session.mount_owner(owner, &mut NullHost)?;
        session.set_debug_policy(
            instance,
            DebugPolicy {
                breakpoints: vec![fixture.breakpoint.clone()],
                granularity: DebugGranularity::Node,
                source: fixture.program.definition_source,
                ..Default::default()
            },
        )?;
        session.start(instance, fixture.key, Default::default())?;
        session.tick(Duration::ZERO, &mut NullHost)?;
        let lease = session.debug_selection().context("蓝图未暂停")?;
        let snapshot = session.debug_frames(&lease, LIMITS)?;
        ensure!(
            snapshot.pause.reason == DebugPauseReason::Breakpoint && snapshot.frames.len() == 2,
            "验收应在嵌套函数的真实断点暂停"
        );
        Ok(Self {
            session,
            series: Uuid::new_v4(),
            capture: Uuid::new_v4(),
            instance_name,
        })
    }

    fn lease(&self) -> Result<DebugTaskLease> {
        self.session.debug_selection().context("当前没有暂停调用")
    }
}

struct Acceptance {
    runtime: UiRuntime,
    fixture: Fixture,
    run: Option<InspectionRun>,
    view: Option<BlueprintVariableInspection>,
    caller: bool,
    panel: WidgetId,
    message: WidgetId,
    run_a: WidgetId,
    run_b: WidgetId,
    frame: WidgetId,
    step: WidgetId,
    resume: WidgetId,
    stop: WidgetId,
}

impl Acceptance {
    fn inspector<R>(&mut self, operation: impl FnOnce(&mut VariableInspector) -> R) -> R {
        self.runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(self.panel, |widget| {
                operation(
                    widget
                        .as_any_mut()
                        .downcast_mut::<VariableInspector>()
                        .expect("验收查看器"),
                )
            })
            .expect("已挂载查看器")
    }

    fn show_pause(&mut self) -> Result<()> {
        let run = self.run.as_ref().context("当前没有运行")?;
        let lease = run.lease()?;
        let snapshot = run.session.debug_frames(&lease, LIMITS)?;
        let frame = snapshot
            .frames
            .iter()
            .find(|frame| (frame.graph != self.fixture.function) == self.caller)
            .or_else(|| snapshot.frames.last())
            .context("暂停没有调用帧")?;
        let context = VariableInspectorContext {
            id: Uuid::new_v4(),
            capture: run.capture,
            comparison_session: run.series,
            kind: VariableInspectorContextKind::Paused,
            reason: if snapshot.pause.reason == DebugPauseReason::Breakpoint {
                "断点暂停"
            } else {
                "单步暂停"
            }
            .into(),
            instance: run.instance_name.into(),
            frame: Some(
                if frame.graph == self.fixture.function {
                    "更新速度"
                } else {
                    "主图"
                }
                .into(),
            ),
        };
        let mut projection = self.projection(&context, frame, &lease)?;
        let page = run.session.debug_variables(&lease, 0, PAGE, LIMITS.bytes)?;
        with_members(&page, &self.fixture.names, |members| {
            projection.set_members(members)
        });
        let rows = projection.rows();
        let markers = projection.take_type_markers();
        self.inspector(|inspector| {
            inspector.set_context_with_type_markers(context, rows, markers)
        })?;
        self.view = Some(projection);
        Ok(())
    }

    fn projection(
        &self,
        context: &VariableInspectorContext,
        frame: &blueprint::DebugFrameSnapshot,
        lease: &DebugTaskLease,
    ) -> Result<BlueprintVariableInspection> {
        let run = self.run.as_ref().context("当前没有运行")?;
        let mut projection =
            BlueprintVariableInspection::paused(context, frame, &self.fixture.program.types);
        if frame.graph == self.fixture.function {
            let pin = run.session.debug_watch(
                &DebugFrameLease {
                    task: lease.clone(),
                    frame: frame.frame,
                },
                &self.fixture.watch,
                LIMITS,
            )?;
            projection.add_pin("设置速度 · value", &pin);
        }
        Ok(projection)
    }

    fn fetch_page(
        &mut self,
        request: &VariableInspectorRequest,
    ) -> Result<eui_components::variable_inspector::VariableInspectorPage> {
        let projection = self.view.as_mut().context("现场已切换")?;
        let run = self.run.as_ref().context("当前没有运行")?;
        let lease = run.lease()?;
        let page = if let Some(offset) = projection.member_request_offset(request) {
            let page = run.session.debug_variables(
                &lease,
                usize::try_from(offset)?,
                PAGE.min(request.limit),
                LIMITS.bytes,
            )?;
            with_members(&page, &self.fixture.names, |members| {
                projection.member_page(request, members)
            })
        } else {
            projection.page(request)
        };
        page.context("此现场没有更多子项")
    }

    fn handle(&mut self, action: &eui::UiAction) -> Result<()> {
        if action.kind == UiActionKind::Activated {
            if action.source == self.run_a || action.source == self.run_b {
                self.run = Some(InspectionRun::start(
                    &self.fixture,
                    if action.source == self.run_a {
                        "实例 A"
                    } else {
                        "实例 B"
                    },
                )?);
                self.caller = false;
                self.inspector(VariableInspector::clear);
                return self.show_pause();
            }
            if action.source == self.frame {
                self.caller = !self.caller;
                return self.show_pause();
            }
            if action.source == self.step || action.source == self.resume {
                let advance = action.source == self.step;
                let run = self.run.as_mut().context("当前没有运行")?;
                let lease = run.lease()?;
                run.session.debug_control(
                    &lease,
                    if advance {
                        DebugCommand::StepOver
                    } else {
                        DebugCommand::Continue
                    },
                    &mut NullHost,
                )?;
                if advance && run.session.debug_selection().is_some() {
                    run.capture = Uuid::new_v4();
                    self.caller = false;
                    return self.show_pause();
                }
                run.session.tick(Duration::ZERO, &mut NullHost)?;
                self.view = None;
                self.inspector(VariableInspector::retain);
                return Ok(());
            }
            if action.source == self.stop {
                self.run = None;
                self.view = None;
                self.inspector(VariableInspector::clear);
                return Ok(());
            }
        }
        if let Some(VariableInspectorAction::Read(request)) =
            self.inspector(|inspector| inspector.handle_action(action))
        {
            let page = self
                .fetch_page(&request)
                .map_err(|_| VariableInspectorReadError::Unavailable);
            let markers = self
                .view
                .as_mut()
                .map(BlueprintVariableInspection::take_type_markers)
                .unwrap_or_default();
            self.inspector(|inspector| {
                inspector.apply_page_with_type_markers(&request, page, markers)
            })?;
        }
        Ok(())
    }
}

fn with_members<R>(
    page: &cell_runtime::DebugVariablePage,
    names: &BTreeMap<VariableId, String>,
    use_page: impl FnOnce(BlueprintMemberPage<'_>) -> R,
) -> R {
    let values: Vec<_> = page
        .values
        .iter()
        .map(|value| BlueprintMember {
            id: value.id,
            name: names[&value.id].as_str(),
            ty: &value.ty,
            value: value.value.as_ref(),
            truncated: value.truncated,
        })
        .collect();
    use_page(BlueprintMemberPage {
        values: &values,
        next_cursor: page.next_offset.map(|offset| offset as u64),
        truncated: false,
    })
}

impl EuiApplication for Acceptance {
    fn init() -> Self {
        let mut controls = HBox::new();
        let run_a = controls.push(Button::new("断点 · 实例 A"));
        let run_b = controls.push(Button::new("断点 · 实例 B"));
        let frame = controls.push(Button::new("切换帧"));
        let step = controls.push(Button::new("步过"));
        let resume = controls.push(Button::new("继续"));
        let stop = controls.push(Button::new("停止"));
        let mut root = VBox::new();
        root.push(controls);
        let panel = root
            .add_child_with_slot(
                Box::new(VariableInspector::new()),
                LinearSlot {
                    grow: 1.0,
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("验收面板 Slot");
        let message = root.push(Message::new());
        Self {
            runtime: UiRuntime::new(UiScene::new(root)),
            fixture: fixture(),
            run: None,
            view: None,
            caller: false,
            panel,
            message,
            run_a,
            run_b,
            frame,
            step,
            resume,
            stop,
        }
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut processed = false;
        for action in &frame.actions {
            if let Err(error) = self.handle(action) {
                self.runtime
                    .scene_mut()
                    .with_widget_mut_preserving_structure(self.message, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<Message>()
                            .expect("Message")
                            .warning(error.to_string());
                    });
            }
            processed = true;
        }
        if processed {
            let (base, overlay) = self.runtime.render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}

fn main() -> Result<()> {
    run_app::<Acceptance>(
        WindowSpec::new("变量查看器", (850, 680))
            .with_app_name("Variable Inspector QA")
            .with_min_size(540, 330),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_components::VariableInspectorValue;

    #[test]
    fn real_nested_breakpoint_supplies_variable_pages_and_step_comparison() -> Result<()> {
        let mut app = Acceptance::init();
        app.run = Some(InspectionRun::start(&app.fixture, "实例 A")?);
        app.show_pause()?;
        let projection = app.view.as_ref().unwrap();
        let rows = projection.rows();
        let member_group = projection.member_group().unwrap();
        let speed = rows.iter().find(|row| row.name == "Speed").unwrap().id;
        let position = rows.iter().find(|row| row.name == "Position").unwrap().id;
        assert!(rows.iter().any(|row| row.name == "StepCount"));
        assert!(
            rows.iter()
                .any(|row| row.name == "Caption" && row.value == VariableInspectorValue::Hidden)
        );
        assert!(rows.iter().any(|row| row.name == "设置速度 · value"
            && row.value == VariableInspectorValue::Unevaluated));
        assert_eq!(
            rows.iter()
                .filter(|row| row.parent == Some(member_group))
                .count(),
            64
        );

        let expansion = app
            .inspector(|inspector| inspector.request_children(position))
            .unwrap();
        let fields = app.fetch_page(&expansion)?;
        let children: BTreeMap<_, _> = fields
            .rows
            .iter()
            .map(|row| (row.name.as_str(), &row.value))
            .collect();
        assert_eq!(children["x"], &VariableInspectorValue::Public("12".into()));
        assert_eq!(children["y"], &VariableInspectorValue::Public("4".into()));
        assert!(app.inspector(|inspector| inspector.apply_page(&expansion, Ok(fields)))?);
        let continuation = app
            .inspector(|inspector| inspector.request_children(member_group))
            .unwrap();
        assert_eq!(continuation.cursor, Some(64));
        let remaining = app.fetch_page(&continuation)?;
        assert_eq!(remaining.rows.len(), 11);
        assert_eq!(remaining.next_cursor, None);
        assert!(app.inspector(|inspector| inspector.apply_page(&continuation, Ok(remaining)))?);

        app.caller = true;
        app.show_pause()?;
        assert!(
            !app.view
                .as_ref()
                .unwrap()
                .rows()
                .iter()
                .any(|row| row.name == "StepCount")
        );
        let step = eui::UiAction::new(app.step, UiActionKind::Activated);
        app.handle(&step)?;
        assert!(
            app.view
                .as_ref()
                .unwrap()
                .rows()
                .iter()
                .any(|row| row.id == speed
                    && row.value == VariableInspectorValue::Public("16".into()))
        );
        assert!(app.inspector(|inspector| inspector.previous_value(speed).is_some()));
        assert!(!app.inspector(|inspector| inspector.apply_page(
            &expansion,
            Err(VariableInspectorReadError::PermissionDenied)
        ))?);

        app.handle(&eui::UiAction::new(app.resume, UiActionKind::Activated))?;
        assert!(app.view.is_none());
        assert!(
            app.inspector(|inspector| inspector.request_children(member_group))
                .is_none()
        );
        app.handle(&eui::UiAction::new(app.run_b, UiActionKind::Activated))?;
        assert!(app.inspector(|inspector| inspector.previous_value(speed).is_none()));
        Ok(())
    }
}
