//! 独立蓝图成员面板验收。只操作本示例新建的 v3 工程。
#![cfg(not(target_arch = "wasm32"))]

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, anyhow, ensure};
use blueprint_editor::{
    AuthorValue, BehaviorAttachment, BlueprintEditor, BlueprintProgramDocument,
    BlueprintProjectAdapter, FunctionPurity, GraphData, GraphDefinition, GraphId, GraphTarget,
    InterfaceDeclaration, InterfaceKind, InterfaceVisibility, NodeData, NodeProperty, NodeTemplate,
    PinType, VariableDeclaration, behavior, encode_program, function_layout, node_semantic_ref,
    working_definition_from_state,
};
use blueprint_editor_frontend::{
    author_members::{AuthorMemberRequest, DeclarationContext},
    blueprint_availability::{BlueprintAvailability, BlueprintOperationState},
    blueprint_surface::BlueprintViews,
    member_functions::{
        MemberFunctionsAuthor, MemberFunctionsEvent, MemberFunctionsOutcome, MemberFunctionsPanel,
    },
    member_variables::{
        MemberVariablesAuthor, MemberVariablesEvent, MemberVariablesOutcome, MemberVariablesPanel,
    },
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCreateRequest,
    ProjectDocumentBaseline, ProjectDocumentInitialState, ProjectDocumentProjectHandle,
    ProjectDocumentSnapshot, ProjectDomainProjection, ProjectDomainQuery, ProjectLifecycleCommands,
    ProjectLocator, ProjectSessionPortError, ProjectStoreProvider,
};
use cell_semantics::SemanticActionRequest;
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use eui::{
    Align, DeclarativeUi, FontAtlas, Label, Message, OverlayPanel, OverlaySlot, Theme, TreeGrid,
    TreeGridColumn, UiAction, UiActionKind, UiFrame, UiRuntime, WidgetFactoryRegistry, WidgetRef,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;
use pollster::block_on;

const XML: &str = r#"
<VBox padding="12" spacing="8">
  <HBox spacing="8">
    <Button text="Main.bp" on-click="main"/>
    <Button text="Other.bp" on-click="other"/>
    <Button text="撤销" on-click="undo"/>
    <Button text="重做" on-click="redo"/>
    <Button text="保存" on-click="save"/>
    <Button text="重开工程" on-click="reopen"/>
  </HBox>
  <Label id="history" text=""/>
  <OverlayPanel id="members" slot-grow="1" slot-cross-align="stretch"/>
  <Message id="feedback"/>
</VBox>
"#;

struct AuthorProject {
    provider: DesktopProjectStoreProvider,
    locator: ProjectLocator,
    session: Option<ProjectDocumentProjectHandle>,
    assets: [AssetId; 2],
    active: usize,
    shown: ProjectDocumentBaseline,
}

impl AuthorProject {
    fn create(root: &Path, functions: bool) -> Result<Self> {
        let assets: [AssetId; 2] = std::array::from_fn(|_| SystemIdGenerator.generate());
        let directory = root.join(assets[0].to_string());
        std::fs::create_dir_all(&directory)?;
        let provider = DesktopProjectStoreProvider::with_user_state_root(directory.join("state"));
        provider.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])?;
        let name = if functions {
            "函数管理验收"
        } else {
            "成员变量验收"
        };
        let locator = ProjectLocator::DesktopPath(directory.join(format!("{name}.cell")));
        let session = block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: name.into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(assets[0]),
                    assets: vec![
                        import(assets[0], "Main.bp", true, functions)?,
                        import(assets[1], "Other.bp", false, functions)?,
                    ],
                },
            ),
        )?;
        let shown = block_on(session.open_document(assets[0]))?.baseline;
        Ok(Self {
            provider,
            locator,
            session: Some(session),
            assets,
            active: 0,
            shown,
        })
    }

    fn session(&self) -> Result<&ProjectDocumentProjectHandle> {
        self.session.as_ref().context("工程未打开")
    }

    fn reopen(&mut self) -> Result<()> {
        if let Some(session) = self.session.as_ref() {
            block_on(session.flush_document_recovery())?;
        }
        self.session = None;
        let reopened = block_on(
            self.provider
                .open_document_project(self.locator.clone(), ProjectAccessMode::Writable),
        )?;
        block_on(reopened.open_document(self.assets[self.active]))?;
        self.session = Some(reopened);
        Ok(())
    }

    fn snapshot(&self) -> Result<ProjectDocumentSnapshot> {
        let session = self.session()?;
        let snapshot = session.current_open_document(self.assets[self.active])?;
        session.authorize_document_view(snapshot.baseline)?;
        Ok(snapshot)
    }

    fn projection(&mut self) -> Result<MemberVariablesAuthor> {
        let snapshot = self.snapshot()?;
        let baseline = snapshot.baseline;
        let definition = working_definition_from_state(snapshot.working.as_ref())
            .context("文档缺少蓝图定义")?
            .materialize();
        let context = DeclarationContext {
            project: baseline.project(),
            asset: baseline.asset(),
            definition: definition.id,
            graph: definition.main_event_graph,
            project_revision: baseline.project_revision(),
            document_revision: baseline.document_revision(),
        };
        let discovery = block_on(self.session()?.query_projected_document(
            baseline,
            ProjectDomainQuery::new(context.asset),
            ProjectDomainProjection {
                schema_only: true,
                include_schema: true,
                ..Default::default()
            },
        ))?;
        let availability = BlueprintAvailability {
            context: context.graph_context(),
            operations: discovery
                .schema
                .context("文档没有命令清单")?
                .operations
                .into_iter()
                .map(|operation| {
                    (
                        operation.action.operation.to_string(),
                        BlueprintOperationState {
                            enabled: !discovery.read_only,
                            reason: None,
                        },
                    )
                })
                .collect(),
            ..Default::default()
        };
        self.shown = baseline;
        Ok(MemberVariablesAuthor {
            context,
            definition: Arc::new(definition),
            availability,
        })
    }

    fn submit(&self, context: DeclarationContext, request: &AuthorMemberRequest) -> Result<bool> {
        let baseline = self.snapshot()?.baseline;
        ensure!(
            baseline == self.shown
                && context.project == baseline.project()
                && context.asset == baseline.asset()
                && context.document_revision == baseline.document_revision()
                && context.project_revision == baseline.project_revision(),
            "成员草稿的文档版本已改变",
        );
        let session = self.session()?;
        session.authorize_document_edit(baseline)?;
        // 独立示例没有工作台的后台发布任务。下一次命令先排空已经接受的恢复队列。
        block_on(session.flush_document_recovery())?;
        let receipt = block_on(session.execute_document_command(
            baseline,
            ProjectCommand::ApplySemanticAction {
                asset: baseline.asset(),
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: request.target.clone(),
                    operation: request.operation.clone(),
                    arguments: request.arguments.clone(),
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
            },
        ))?;
        Ok(receipt.baseline.document_revision() != baseline.document_revision())
    }

    fn remove_sample_call(&mut self) -> Result<()> {
        let author = self.projection()?;
        let graph = author.context.graph.context("缺少主事件图")?;
        let function = author
            .definition
            .interfaces
            .iter()
            .find(|row| row.name == SAMPLE_FUNCTION)
            .context("当前文档没有示例函数")?;
        let caller = author
            .definition
            .graph(graph)
            .and_then(|data| {
                data.nodes.iter().find(|node| {
                    node.template == NodeTemplate::CallFunction
                        && node.property == NodeProperty::Export(Some(function.id))
                })
            })
            .context("主图已没有示例调用")?;
        self.submit(
            author.context,
            &AuthorMemberRequest {
                operation: "blueprint.node_delete".parse()?,
                target: node_semantic_ref(
                    author.context.asset.into_raw(),
                    GraphTarget::Definition {
                        definition: author.context.definition,
                        graph,
                    },
                    caller.id,
                ),
                arguments: Default::default(),
            },
        )?;
        Ok(())
    }
}

const SAMPLE_FUNCTION: &str = "SampleFunction";

fn import(asset: AssetId, name: &str, referenced: bool, functions: bool) -> Result<AssetImport> {
    let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = initial
        .definition
        .main_event_graph
        .context("验收蓝图缺少主图")?;
    if referenced && functions {
        let id = SystemIdGenerator.generate();
        let body = SystemIdGenerator.generate();
        initial.definition.graphs.push(GraphDefinition {
            id: body,
            name: SAMPLE_FUNCTION.into(),
            locals: Vec::new(),
            data: GraphData::default(),
        });
        initial.definition.interfaces.push(InterfaceDeclaration {
            id,
            name: SAMPLE_FUNCTION.into(),
            graph: Some(body),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Private,
            inputs: Vec::new(),
            outputs: Vec::new(),
            variable: None,
            event: None,
        });
        function_layout::initialize_function(&mut initial.definition, id)?;
        let caller = SystemIdGenerator.generate();
        initial.definition.graphs[0].data.push_node(
            NodeData::new(caller, NodeTemplate::CallFunction),
            [300., 50.],
        );
        blueprint_editor::author_signature::configure_node(
            &mut initial.definition,
            graph,
            caller,
            NodeProperty::Export(Some(id)),
            &blueprint::builtin_operation_specs(),
        )?;
    } else if referenced {
        let id = SystemIdGenerator.generate();
        initial.definition.variables.push(VariableDeclaration {
            id,
            name: "Speed".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(12),
        });
        let mut reader = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::GetVariable);
        reader.property = NodeProperty::Variable(Some(id));
        let node = reader.id;
        initial.definition.graphs[0]
            .data
            .push_node(reader, [300., 50.]);
        blueprint_editor::author_signature::configure_node(
            &mut initial.definition,
            graph,
            node,
            NodeProperty::Variable(Some(id)),
            &blueprint::builtin_operation_specs(),
        )?;
    }
    let document = BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(SystemIdGenerator.generate(), initial),
        graph,
    );
    Ok(AssetImport {
        id: asset,
        kind: AssetKind::Blueprint,
        path: AssetPath::new(name)?,
        display_name: name.into(),
        tags: Default::default(),
        message: String::new(),
        bytes: encode_program(&document)?,
    })
}

struct Acceptance {
    ui: DeclarativeUi,
    members: Option<MemberVariablesPanel>,
    functions: Option<MemberFunctionsPanel>,
    canvas: Option<BlueprintViews>,
    open_graph: Option<GraphId>,
    preview_source: Option<(AssetId, GraphId)>,
    project: AuthorProject,
}

fn member_error_message(error: anyhow::Error, operation: &str) -> String {
    let Some(session) = error.downcast_ref::<ProjectSessionPortError>() else {
        return error.to_string();
    };
    let message = session.provider_message();
    match operation {
        "behavior.variable_delete"
            if message == "NeedsRebind: deleted declaration still has current references" =>
        {
            "变量仍被引用，请先移除对该变量的引用。".into()
        }
        "behavior.interface_delete" if message.starts_with("函数仍被调用，") => {
            "函数仍被调用，请先移除上方列出的引用。".into()
        }
        _ => message.into(),
    }
}

impl Acceptance {
    fn create(root: &Path, functions: bool) -> Result<Self> {
        let theme = Theme::dark();
        let function_xml = functions.then(|| {
            XML.replace(
                r#"<OverlayPanel id="members" slot-grow="1" slot-cross-align="stretch"/>"#,
                r#"<HBox slot-grow="1" slot-cross-align="stretch" spacing="12">
                 <VBox width="480" spacing="8" slot-cross-align="stretch">
                   <OverlayPanel id="members" slot-grow="1" slot-cross-align="stretch"/>
                 </VBox>
                 <VBox slot-grow="1" spacing="6" slot-cross-align="stretch">
                   <HBox spacing="8">
                     <Button text="返回主图" on-click="main-graph"/>
                     <Button text="删除示例调用" on-click="remove-sample-call"/>
                   </HBox>
                   <Label id="graph-title" text=""/>
                   <OverlayPanel id="canvas" slot-grow="1" slot-cross-align="stretch"/>
                 </VBox>
               </HBox>"#,
            )
        });
        let mut ui = DeclarativeUi::new_with_theme(
            function_xml.as_deref().unwrap_or(XML),
            "",
            &WidgetFactoryRegistry::new(),
            Default::default(),
            theme,
            FontAtlas::default(),
        )?;
        let mut icons = cell_icons::IconRegistry::default();
        icons.register_pack(cell_icons::builtin::pack()?)?;
        ui.runtime_mut()
            .scene_mut()
            .set_icon_resources(eui::IconResourceContext::shared(icons));
        let mut app = Self {
            ui,
            members: None,
            functions: None,
            canvas: None,
            open_graph: None,
            preview_source: None,
            project: AuthorProject::create(root, functions)?,
        };
        if functions {
            let (root, panel) = MemberFunctionsPanel::new(&theme);
            app.mount("members", root)?;
            let grid = panel.control_id("function-grid").context("缺少函数树")?;
            app.ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(grid, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TreeGrid>()
                        .expect("函数树")
                        .set_columns(vec![
                            TreeGridColumn::new("名称", 156.),
                            TreeGridColumn::new("签名", 294.),
                        ]);
                });
            let canvas = BlueprintViews::new();
            app.mount("canvas", canvas.canvas_widget())?;
            app.functions = Some(panel);
            app.canvas = Some(canvas);
        } else {
            let (root, panel) = MemberVariablesPanel::new(&theme);
            app.mount("members", root)?;
            app.members = Some(panel);
        }
        app.refresh()?;
        Ok(app)
    }

    fn mount(&mut self, key: &str, root: WidgetRef) -> Result<()> {
        let slot = self.ui.output().id(key).context("缺少挂载容器")?;
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<OverlayPanel>()
                    .expect("OverlayPanel")
                    .add_child(
                        root,
                        OverlaySlot {
                            horizontal: Align::Stretch,
                            vertical: Align::Stretch,
                            ..Default::default()
                        },
                    )
            })
            .context("挂载容器未就绪")??;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        let author = self.project.projection()?;
        let snapshot = self.project.snapshot()?;
        let history = self
            .project
            .session()?
            .document_history(snapshot.baseline)?;
        if let Some(members) = &mut self.members {
            members
                .set_author(&mut self.ui, Some(author))
                .map_err(|error| anyhow!(error))?;
        } else if let Some(functions) = &mut self.functions {
            self.open_graph = self
                .open_graph
                .filter(|graph| author.definition.graph(*graph).is_some());
            let graph = self
                .open_graph
                .or(author.context.graph)
                .and_then(|id| author.definition.graphs.iter().find(|graph| graph.id == id));
            if let (Some(canvas), Some(graph)) = (&self.canvas, graph) {
                let editor = BlueprintEditor::from_graph_data(&graph.data)?;
                canvas.sync(Some(Arc::new(editor)), None, graph.name.clone());
                let title = self.ui.output().id("graph-title").expect("正文标题");
                let scene = self.ui.runtime_mut().scene_mut();
                let source = (author.context.asset, graph.id);
                if self.preview_source != Some(source) {
                    self.preview_source = Some(source);
                    canvas.fit_canvas(scene);
                }
                canvas.invalidate_changed_views(scene);
                scene.with_widget_mut_preserving_structure(title, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Label>()
                        .expect("Label")
                        .set_text(&graph.name);
                });
            }
            functions
                .set_author(
                    &mut self.ui,
                    Some(MemberFunctionsAuthor {
                        context: author.context,
                        definition: author.definition,
                        availability: author.availability,
                    }),
                )
                .map_err(|error| anyhow!(error))?;
        }
        let id = self.ui.output().id("history").expect("历史标签");
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .expect("Label")
                    .set_text(format!(
                        "{}  ·  {}  ·  撤销 {}  ·  重做 {}",
                        snapshot.asset.display_name,
                        if snapshot.dirty {
                            "未保存"
                        } else {
                            "已保存"
                        },
                        history.undo_len,
                        history.redo_len,
                    ));
            });
        Ok(())
    }

    fn feedback(&mut self, text: impl Into<String>, warning: bool) {
        let id = self.ui.output().id("feedback").expect("Message");
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let message = widget
                    .as_any_mut()
                    .downcast_mut::<Message>()
                    .expect("Message");
                if warning {
                    message.warning(text);
                } else {
                    message.info(text);
                }
            });
    }

    fn handle(&mut self, action: &UiAction) -> Result<bool> {
        if action.kind == UiActionKind::Activated
            && let Some(command) = self.ui.command_for(action.source)
        {
            if command == "reopen" {
                if let Some(members) = &mut self.members {
                    members
                        .set_author(&mut self.ui, None)
                        .map_err(|error| anyhow!(error))?;
                }
                if let Some(functions) = &mut self.functions {
                    functions
                        .set_author(&mut self.ui, None)
                        .map_err(|error| anyhow!(error))?;
                }
                self.project.reopen()?;
                self.refresh()?;
                return Ok(true);
            }
            let baseline = self.project.snapshot()?.baseline;
            match command {
                "main-graph" => self.open_graph = None,
                "remove-sample-call" => self.project.remove_sample_call()?,
                "main" | "other" => {
                    let target = usize::from(command == "other");
                    if target != self.project.active {
                        block_on(
                            self.project
                                .session()?
                                .open_document(self.project.assets[target]),
                        )?;
                        self.project.active = target;
                        self.open_graph = None;
                    }
                }
                "undo" | "redo" => {
                    let command = if command == "undo" {
                        ProjectCommand::Undo
                    } else {
                        ProjectCommand::Redo
                    };
                    let session = self.project.session()?;
                    block_on(session.flush_document_recovery())?;
                    block_on(session.execute_document_command(baseline, command))?;
                }
                "save" => {
                    block_on(
                        self.project
                            .session()?
                            .save_document_project(baseline, SystemIdGenerator.generate()),
                    )?;
                    self.feedback("已保存工程", false);
                }
                _ => return Ok(false),
            }
            self.refresh()?;
            return Ok(true);
        }
        if let Some(functions) = &mut self.functions {
            return match functions.action(&mut self.ui, action) {
                MemberFunctionsEvent::Ignored => Ok(false),
                MemberFunctionsEvent::Handled => Ok(true),
                MemberFunctionsEvent::Navigate(context, graph) => {
                    let baseline = self.project.snapshot()?.baseline;
                    ensure!(
                        baseline == self.project.shown
                            && baseline.asset() == context.asset
                            && baseline.project() == context.project
                            && baseline.document_revision() == context.document_revision
                            && baseline.project_revision() == context.project_revision,
                        "函数正文的来源已失效"
                    );
                    self.open_graph = Some(graph);
                    self.refresh()?;
                    Ok(true)
                }
                MemberFunctionsEvent::Submit(submission) => {
                    let result = self.project.submit(submission.context, &submission.request);
                    let refresh = result.is_ok();
                    functions.finish_submission(
                        &mut self.ui,
                        &submission,
                        result
                            .map(|changed| {
                                if changed {
                                    MemberFunctionsOutcome::Changed
                                } else {
                                    MemberFunctionsOutcome::Unchanged
                                }
                            })
                            .map_err(|error| {
                                member_error_message(error, submission.request.operation.as_str())
                            }),
                    );
                    if refresh {
                        self.refresh()?;
                    }
                    Ok(true)
                }
            };
        }
        let members = self.members.as_mut().expect("成员变量面板");
        match members.action(&mut self.ui, action) {
            MemberVariablesEvent::Ignored => Ok(false),
            MemberVariablesEvent::Handled => Ok(true),
            MemberVariablesEvent::Submit(submission) => {
                let result = self.project.submit(submission.context, &submission.request);
                let refresh = result.is_ok();
                members.finish_submission(
                    &mut self.ui,
                    &submission,
                    result
                        .map(|changed| {
                            if changed {
                                MemberVariablesOutcome::Changed
                            } else {
                                MemberVariablesOutcome::Unchanged
                            }
                        })
                        .map_err(|error| {
                            member_error_message(error, submission.request.operation.as_str())
                        }),
                );
                if refresh {
                    self.refresh()?;
                }
                Ok(true)
            }
        }
    }
}

impl EuiApplication for Acceptance {
    fn init() -> Self {
        let functions = function_mode();
        let root = std::env::var_os("CELL_MEMBER_VARIABLES_QA_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new("/Volumes/App/codex/blueprint-variable-viewer").join(if functions {
                    "member-functions"
                } else {
                    "member-variables"
                })
            });
        Self::create(&root, functions).expect("初始化蓝图成员验收工程")
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = false;
        for action in &frame.actions {
            match self.handle(action) {
                Ok(handled) => changed |= handled,
                Err(error) => {
                    self.feedback(error.to_string(), true);
                    changed = true;
                }
            }
        }
        if changed {
            let (base, overlay) = self.ui.runtime_mut().render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}

fn main() -> Result<()> {
    let (title, size, minimum) = if function_mode() {
        ("蓝图函数管理", (1120, 690), (900, 480))
    } else {
        ("蓝图成员变量", (760, 640), (530, 430))
    };
    run_app::<Acceptance>(
        WindowSpec::new(title, size)
            .with_app_name("Blueprint Member Variables QA")
            .with_min_size(minimum.0, minimum.1),
    )
}

fn function_mode() -> bool {
    std::env::args_os().any(|arg| arg == "--functions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::{BlueprintDefinition, VariableId};
    use eui::{TreeGrid, WidgetId};

    const SIZE: Vec2 = Vec2::new(760., 640.);

    fn frame(app: &mut Acceptance) -> Result<()> {
        let frame = app.ui.runtime_mut().update(SIZE);
        for action in &frame.actions {
            app.handle(action)?;
        }
        app.ui.runtime_mut().render(SIZE);
        Ok(())
    }

    fn click_at(app: &mut Acceptance, point: Vec2) -> Result<()> {
        let runtime = app.ui.runtime_mut();
        runtime.pointer_moved(point);
        runtime.pointer_pressed();
        runtime.pointer_released();
        frame(app)
    }

    fn click(app: &mut Acceptance, id: WidgetId) -> Result<()> {
        let bounds = app
            .ui
            .runtime()
            .scene()
            .with_widget(id, |widget| widget.bounds())
            .context("控件未挂载")?;
        ensure!(
            bounds.width() > 0. && bounds.height() > 0.,
            "控件没有可点击矩形"
        );
        click_at(app, (bounds.min + bounds.max) * 0.5)
    }

    fn member(app: &mut Acceptance, key: &str) -> Result<()> {
        let id = app
            .members
            .as_ref()
            .unwrap()
            .control_id(key)
            .with_context(|| format!("缺少 {key}"))?;
        click(app, id)
    }

    fn text(app: &mut Acceptance, key: &str, value: &str) -> Result<()> {
        let id = app
            .members
            .as_ref()
            .unwrap()
            .control_id(key)
            .with_context(|| format!("缺少 {key}"))?;
        app.ui.runtime_mut().focus_widget(id);
        frame(app)?;
        app.ui.runtime_mut().select_all();
        app.ui.runtime_mut().insert_text(value);
        frame(app)
    }

    fn select(app: &mut Acceptance, variable: VariableId) -> Result<()> {
        let id = app
            .members
            .as_ref()
            .unwrap()
            .control_id("member-grid")
            .unwrap();
        let row = app
            .members
            .as_ref()
            .unwrap()
            .row_id(variable)
            .context("变量行未展示")?;
        let bounds = app
            .ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TreeGrid>()
                    .unwrap()
                    .row_bounds(row)
            })
            .flatten()
            .context("变量行没有可点击矩形")?;
        click_at(app, (bounds.min + bounds.max) * 0.5)
    }

    fn definition(app: &Acceptance) -> Result<BlueprintDefinition> {
        let snapshot = app.project.snapshot()?;
        Ok(working_definition_from_state(snapshot.working.as_ref())
            .unwrap()
            .materialize())
    }

    #[test]
    fn mounted_function_panel_opens_body_and_preserves_callers() -> Result<()> {
        let root = Path::new("/Volumes/App/codex/blueprint-variable-viewer/member-variables");
        let mut app = Acceptance::create(root, true)?;
        frame(&mut app)?;
        let original = definition(&app)?;
        let interface = original
            .interfaces
            .iter()
            .find(|row| row.name == SAMPLE_FUNCTION)
            .context("缺少示例函数")?;
        let graph = interface.graph.context("缺少示例正文")?;
        let panel = app.functions.as_ref().unwrap();
        let grid = panel.control_id("function-grid").context("缺少函数树")?;
        let row = panel.row_id(interface.id).context("缺少函数行")?;
        let bounds = app
            .ui
            .runtime()
            .scene()
            .with_widget(grid, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TreeGrid>()
                    .unwrap()
                    .row_bounds(row)
            })
            .flatten()
            .context("函数行未布局")?;
        click_at(&mut app, (bounds.min + bounds.max) * 0.5)?;
        let activate = |app: &mut Acceptance, key: &str| {
            let id = app
                .functions
                .as_ref()
                .unwrap()
                .control_id(key)
                .with_context(|| format!("缺少 {key}"))?;
            click(app, id)
        };
        activate(&mut app, "function-open")?;
        assert_eq!(app.open_graph, Some(graph));
        let unchanged = app.project.snapshot()?.baseline;
        activate(&mut app, "function-remove")?;
        activate(&mut app, "function-confirm-delete")?;
        assert_eq!(app.project.snapshot()?.baseline, unchanged);
        assert_eq!(definition(&app)?, original);
        activate(&mut app, "member-cancel")?;
        app.project.remove_sample_call()?;
        app.refresh()?;
        frame(&mut app)?;
        activate(&mut app, "function-remove")?;
        activate(&mut app, "function-confirm-delete")?;
        assert!(definition(&app)?.graph(graph).is_none());
        assert_eq!(app.open_graph, None);
        let baseline = app.project.snapshot()?.baseline;
        let session = app.project.session()?;
        assert_eq!(session.document_history(baseline)?.undo_len, 2);
        block_on(session.flush_document_recovery())?;
        block_on(session.execute_document_command(baseline, ProjectCommand::Undo))?;
        assert_eq!(definition(&app)?.graph(graph), original.graph(graph));
        Ok(())
    }

    #[test]
    fn mounted_panel_uses_one_project_transaction_per_confirmed_edit() -> Result<()> {
        let root = Path::new("/Volumes/App/codex/blueprint-variable-viewer/member-variables");
        let mut app = Acceptance::create(root, false)?;
        frame(&mut app)?;
        let initial = app.project.snapshot()?.baseline;
        let referenced = definition(&app)?.variables[0].id;

        member(&mut app, "member-add")?;
        text(&mut app, "member-name", "Discarded")?;
        member(&mut app, "member-cancel")?;
        assert_eq!(app.project.snapshot()?.baseline, initial);

        member(&mut app, "member-add")?;
        text(&mut app, "member-name", "Counter")?;
        text(&mut app, "member-initial", "7")?;
        member(&mut app, "member-apply")?;
        let created = definition(&app)?;
        let id = created
            .variables
            .iter()
            .find(|row| row.name == "Counter")
            .unwrap()
            .id;
        let baseline = app.project.snapshot()?.baseline;
        assert_eq!(
            app.project.session()?.document_history(baseline)?.undo_len,
            1
        );
        assert_eq!(
            created
                .variables
                .iter()
                .find(|row| row.id == id)
                .unwrap()
                .default,
            AuthorValue::Integer(7)
        );

        select(&mut app, id)?;
        member(&mut app, "member-edit")?;
        text(&mut app, "member-initial", "11")?;
        member(&mut app, "member-apply")?;
        let updated = definition(&app)?;
        let baseline = app.project.snapshot()?.baseline;
        assert_eq!(
            app.project.session()?.document_history(baseline)?.undo_len,
            2
        );
        assert_eq!(
            updated
                .variables
                .iter()
                .find(|row| row.id == id)
                .unwrap()
                .default,
            AuthorValue::Integer(11)
        );

        select(&mut app, id)?;
        member(&mut app, "member-edit")?;
        member(&mut app, "member-apply")?;
        assert_eq!(app.project.snapshot()?.baseline, baseline);

        select(&mut app, referenced)?;
        member(&mut app, "member-remove")?;
        let usages_id = app
            .members
            .as_ref()
            .unwrap()
            .control_id("member-delete-usages")
            .context("缺少引用预览")?;
        let usage = app
            .ui
            .runtime()
            .scene()
            .with_widget(usages_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Typography>()
                    .unwrap()
                    .text_content()
                    .to_string()
            })
            .unwrap();
        assert!(usage.contains("1 处引用"), "{usage}");
        member(&mut app, "member-confirm-delete")?;
        assert_eq!(app.project.snapshot()?.baseline, baseline);
        assert_eq!(definition(&app)?, updated);
        let message_id = app
            .members
            .as_ref()
            .unwrap()
            .control_id("member-feedback")
            .context("缺少删除反馈控件")?;
        let displayed = app
            .ui
            .runtime()
            .scene()
            .with_widget(message_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Message>()
                    .unwrap()
                    .items()
                    .iter()
                    .any(|item| item.content() == "变量仍被引用，请先移除对该变量的引用。")
            })
            .unwrap();
        assert!(displayed, "引用保护应通过 Message 显示");
        if app
            .members
            .as_ref()
            .unwrap()
            .control_id("member-cancel")
            .is_some()
        {
            member(&mut app, "member-cancel")?;
        }

        select(&mut app, id)?;
        member(&mut app, "member-remove")?;
        member(&mut app, "member-confirm-delete")?;
        let baseline = app.project.snapshot()?.baseline;
        assert_eq!(
            app.project.session()?.document_history(baseline)?.undo_len,
            3
        );
        assert!(!definition(&app)?.variables.iter().any(|row| row.id == id));
        let session = app.project.session()?;
        block_on(session.flush_document_recovery())?;
        block_on(session.execute_document_command(baseline, ProjectCommand::Undo))?;
        assert_eq!(definition(&app)?, updated);
        let baseline = app.project.snapshot()?.baseline;
        block_on(
            app.project
                .session()?
                .save_document_project(baseline, SystemIdGenerator.generate()),
        )?;
        app.project.reopen()?;
        assert_eq!(definition(&app)?, updated);
        Ok(())
    }
}
