//! 独立蓝图成员面板验收。只操作本示例新建的 v3 工程。
#![cfg(not(target_arch = "wasm32"))]

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, anyhow, ensure};
use blueprint_editor::{
    AuthorValue, BehaviorAttachment, BlueprintProgramDocument, BlueprintProjectAdapter, NodeData,
    NodeProperty, NodeTemplate, PinType, VariableDeclaration, behavior, encode_program,
    working_definition_from_state,
};
use blueprint_editor_frontend::{
    author_members::DeclarationContext,
    blueprint_availability::{BlueprintAvailability, BlueprintOperationState},
    member_variables::{
        MemberVariablesAuthor, MemberVariablesEvent, MemberVariablesOutcome, MemberVariablesPanel,
        MemberVariablesSubmission,
    },
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCreateRequest,
    ProjectDocumentBaseline, ProjectDocumentInitialState, ProjectDocumentProjectHandle,
    ProjectDocumentSnapshot, ProjectDomainProjection, ProjectDomainQuery, ProjectLifecycleCommands,
    ProjectLocator, ProjectStoreProvider,
};
use cell_semantics::SemanticActionRequest;
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use eui::{
    Align, DeclarativeUi, FontAtlas, Label, Message, OverlayPanel, OverlaySlot, Theme, UiAction,
    UiActionKind, UiFrame, UiRuntime, WidgetFactoryRegistry,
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
    fn create(root: &Path) -> Result<Self> {
        let assets: [AssetId; 2] = std::array::from_fn(|_| SystemIdGenerator.generate());
        let directory = root.join(assets[0].to_string());
        std::fs::create_dir_all(&directory)?;
        let provider = DesktopProjectStoreProvider::with_user_state_root(directory.join("state"));
        provider.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])?;
        let locator = ProjectLocator::DesktopPath(directory.join("成员变量验收.cell"));
        let session = block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: "成员变量验收".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(assets[0]),
                    assets: vec![
                        import(assets[0], "Main.bp", true)?,
                        import(assets[1], "Other.bp", false)?,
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

    fn submit(&self, submission: &MemberVariablesSubmission) -> Result<MemberVariablesOutcome> {
        let baseline = self.snapshot()?.baseline;
        let context = submission.context;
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
        let request = &submission.request;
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
        Ok(
            if receipt.baseline.document_revision() == baseline.document_revision() {
                MemberVariablesOutcome::Unchanged
            } else {
                MemberVariablesOutcome::Changed
            },
        )
    }
}

fn import(asset: AssetId, name: &str, referenced: bool) -> Result<AssetImport> {
    let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = initial
        .definition
        .main_event_graph
        .context("验收蓝图缺少主图")?;
    if referenced {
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
    members: MemberVariablesPanel,
    project: AuthorProject,
}

impl Acceptance {
    fn create(root: &Path) -> Result<Self> {
        let theme = Theme::dark();
        let mut ui = DeclarativeUi::new_with_theme(
            XML,
            "",
            &WidgetFactoryRegistry::new(),
            Default::default(),
            theme,
            FontAtlas::default(),
        )?;
        let (panel_root, members) = MemberVariablesPanel::new(&theme);
        let slot = ui.output().id("members").context("缺少成员面板容器")?;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<OverlayPanel>()
                    .expect("OverlayPanel")
                    .add_child(
                        panel_root,
                        OverlaySlot {
                            horizontal: Align::Stretch,
                            vertical: Align::Stretch,
                            ..Default::default()
                        },
                    )
            })
            .context("未挂载成员面板")??;
        let mut app = Self {
            ui,
            members,
            project: AuthorProject::create(root)?,
        };
        app.refresh()?;
        Ok(app)
    }

    fn refresh(&mut self) -> Result<()> {
        let author = self.project.projection()?;
        let snapshot = self.project.snapshot()?;
        let history = self
            .project
            .session()?
            .document_history(snapshot.baseline)?;
        self.members
            .set_author(&mut self.ui, Some(author))
            .map_err(|error| anyhow!(error))?;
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
                self.members
                    .set_author(&mut self.ui, None)
                    .map_err(|error| anyhow!(error))?;
                self.project.reopen()?;
                self.refresh()?;
                return Ok(true);
            }
            let baseline = self.project.snapshot()?.baseline;
            match command {
                "main" | "other" => {
                    let target = usize::from(command == "other");
                    if target != self.project.active {
                        block_on(
                            self.project
                                .session()?
                                .open_document(self.project.assets[target]),
                        )?;
                        self.project.active = target;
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
        match self.members.action(&mut self.ui, action) {
            MemberVariablesEvent::Ignored => Ok(false),
            MemberVariablesEvent::Handled => Ok(true),
            MemberVariablesEvent::Submit(submission) => {
                let result = self.project.submit(&submission);
                let refresh = result.is_ok();
                self.members.finish_submission(
                    &mut self.ui,
                    &submission,
                    result.map_err(|error| error.to_string()),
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
        let root = std::env::var_os("CELL_MEMBER_VARIABLES_QA_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from("/Volumes/App/codex/blueprint-variable-viewer/member-variables")
            });
        Self::create(&root).expect("初始化成员变量验收工程")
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
            FrameOutput::new(self.ui.runtime_mut().render(size), true)
        } else {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
        }
    }
}

fn main() -> Result<()> {
    run_app::<Acceptance>(
        WindowSpec::new("蓝图成员变量", (760, 640))
            .with_app_name("Blueprint Member Variables QA")
            .with_min_size(530, 430),
    )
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
            .control_id(key)
            .with_context(|| format!("缺少 {key}"))?;
        click(app, id)
    }

    fn text(app: &mut Acceptance, key: &str, value: &str) -> Result<()> {
        let id = app
            .members
            .control_id(key)
            .with_context(|| format!("缺少 {key}"))?;
        app.ui.runtime_mut().focus_widget(id);
        frame(app)?;
        app.ui.runtime_mut().select_all();
        app.ui.runtime_mut().insert_text(value);
        frame(app)
    }

    fn select(app: &mut Acceptance, variable: VariableId) -> Result<()> {
        let id = app.members.control_id("member-grid").unwrap();
        let row = app.members.row_id(variable).context("变量行未展示")?;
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
    fn mounted_panel_uses_one_project_transaction_per_confirmed_edit() -> Result<()> {
        let root = Path::new("/Volumes/App/codex/blueprint-variable-viewer/member-variables");
        let mut app = Acceptance::create(root)?;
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
            .control_id("member-delete-usages")
            .context("缺少引用预览")?;
        let usage = app
            .ui
            .runtime()
            .scene()
            .with_widget(usages_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_string()
            })
            .unwrap();
        assert!(usage.contains("1 处引用"), "{usage}");
        member(&mut app, "member-confirm-delete")?;
        assert_eq!(app.project.snapshot()?.baseline, baseline);
        assert_eq!(definition(&app)?, updated);
        if app.members.control_id("member-cancel").is_some() {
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
