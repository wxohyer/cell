//! Exact shared event reads. Historical code is a disposable, read-only projection.
use super::*;
use blueprint_editor::{BlueprintEditor, GraphTarget, NodeId};
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectSavedAuthorDocumentRequest, task_host::ProjectTaskHost,
};
use eui::{UiActionKind, Widget};
use std::sync::Arc;
#[derive(Default)]
pub(super) struct Navigation {
    pub tasks: ProjectTaskHost<(u64, u64, Result<Loaded, String>)>,
    serial: u64,
    pub(super) views: Option<crate::blueprint_surface::BlueprintViews>,
    pub(super) close: Option<WidgetId>,
    focus: Option<NodeId>,
    owner: Option<(db::ProjectId, db::AssetId, u64)>,
}
pub(super) struct Loaded {
    project: db::ProjectId,
    source: db::AssetId,
    graph: GraphTarget,
    entry: NodeId,
    pin: Option<db::AssetRevisionId>,
    editor: Arc<BlueprintEditor>,
}
impl CellEditor {
    pub(super) fn shared_event_modal(&self) -> Option<WidgetId> {
        self.declarative.output().id("shared-event-modal")
    }
    pub(super) fn start_shared_event_navigation(
        &mut self,
        intent: ui_editor_frontend::author_view::UiEventHandlerIntent,
    ) -> Result<(), String> {
        let snapshot = self
            .project_controller
            .ui_snapshot()
            .ok_or("界面作者快照缺失")?;
        if snapshot.project != intent.project || snapshot.asset != intent.asset {
            return Err("来源宿主已变化".into());
        }
        let document = snapshot.document.as_ref().ok_or("界面尚未读取")?.clone();
        let attachment = document.attachment.as_ref().ok_or("没有外部来源")?;
        let blueprint_editor::BehaviorSource::Shared {
            resource,
            definition,
        } = &attachment.source
        else {
            return Err("当前行为不是外部来源".into());
        };
        let resource = resource.clone();
        let expected_definition = *definition;
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let owner_revision = snapshot.document_revision;
        self.shared_event_navigation.serial += 1;
        let serial = self.shared_event_navigation.serial;
        self.shared_event_navigation.owner = Some((intent.project, intent.asset, owner_revision));
        self.shared_event_navigation
            .tasks
            .dispatch(move || async move {
                let result = async {
                    let bytes = if let Some(pin) = resource.pinned_revision {
                        let read = session
                            .read_saved_author_document(
                                ProjectSavedAuthorDocumentRequest {
                                    project: intent.project,
                                    asset: resource.asset,
                                    revision: pin,
                                    expected_project_revision: revision,
                                    max_bytes: 32 * 1024 * 1024,
                                },
                                Default::default(),
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        if read.project != intent.project
                            || read.asset != resource.asset
                            || read.revision != pin
                            || read.kind != blueprint_editor::library_document::library_asset_kind()
                        {
                            return Err("历史来源完整身份不匹配".into());
                        }
                        read.bytes
                    } else {
                        session
                            .read_author_document(
                                ProjectAuthorDocumentRequest {
                                    project: intent.project,
                                    asset: resource.asset,
                                    expected_project_revision: revision,
                                    max_bytes: 32 * 1024 * 1024,
                                },
                                Default::default(),
                            )
                            .await
                            .map_err(|e| e.to_string())?
                            .document
                            .bytes
                            .as_ref()
                            .clone()
                    };
                    let library = blueprint_editor::library_document::decode_library(&bytes)
                        .map_err(|e| e.to_string())?;
                    if library.definition.id != expected_definition {
                        return Err("共享定义身份已改变".into());
                    }
                    let (graph, entry) = ui_editor::behavior::event_handler_entry_resolved(
                        &document,
                        &library.definition,
                        &intent.host_event,
                        intent.target,
                    )
                    .ok_or(
                        "蓝图库没有与此宿主事件/目标绑定相符的入口；请在实例参数中配置已声明的目标",
                    )?;
                    let GraphTarget::Definition { graph: id, .. } = graph;
                    let data = &library
                        .definition
                        .graphs
                        .iter()
                        .find(|g| g.id == id)
                        .ok_or("来源图已缺失")?
                        .data;
                    Ok(Loaded {
                        project: intent.project,
                        source: resource.asset,
                        graph,
                        entry,
                        pin: resource.pinned_revision,
                        editor: Arc::new(
                            BlueprintEditor::from_graph_data(data).map_err(|e| e.to_string())?,
                        ),
                    })
                }
                .await;
                (serial, generation, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn poll_shared_event_navigation(&mut self) {
        if self
            .shared_event_navigation
            .owner
            .is_some_and(|(project, _, _)| {
                self.project_controller.current_project_id() != Some(project)
            })
        {
            if let Some(id) = self.shared_event_modal() {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(false)
                    });
            }
            self.shared_event_navigation.serial += 1;
            self.shared_event_navigation.owner = None;
            self.shared_event_navigation.views = None;
            self.shared_event_navigation.focus = None;
        }
        if let Some(Ok((serial, generation, result))) = self.shared_event_navigation.tasks.poll() {
            let valid = serial == self.shared_event_navigation.serial
                && generation == self.project_controller.application_session_generation()
                && self
                    .shared_event_navigation
                    .owner
                    .is_some_and(|(project, asset, revision)| {
                        self.project_controller.ui_snapshot().is_some_and(|s| {
                            s.project == project
                                && s.asset == asset
                                && s.document_revision == revision
                        })
                    });
            if valid {
                match result {
                    Ok(loaded) if loaded.pin.is_none() => {
                        let outcome = self
                            .project_controller
                            .open_document(loaded.project, loaded.source);
                        self.apply_project_outcome(outcome);
                        self.project_controller
                            .select_blueprint_graph_target(loaded.graph);
                        // Revision is read again after authorized source delivery before focus.
                        self.shared_event_navigation.focus = Some(loaded.entry);
                    }
                    Ok(loaded) => {
                        let (canvas, document) =
                            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                                &self.declarative.theme(),
                            );
                        document.views.sync(
                            Some(loaded.editor),
                            Some(loaded.entry),
                            "历史来源 · 只读".into(),
                        );
                        document.views.set_edit_context(None, true, false);
                        let close = eui::Button::new("关闭历史来源");
                        let close_id = close.id();
                        let mut body = eui::VBox::new();
                        body.add_child(Box::new(eui::Label::new(format!(
                            "历史蓝图库 · {} · 只读",
                            loaded.pin.unwrap()
                        ))));
                        body.add_child(canvas);
                        body.add_child(Box::new(close));
                        let mut size = eui::SizeBox::new();
                        size.set_width(Some(900.));
                        size.set_height(Some(620.));
                        size.set_child(Box::new(body));
                        if let Some(modal) = self.shared_event_modal() {
                            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                                modal,
                                |w| {
                                    let modal =
                                        w.as_any_mut().downcast_mut::<eui::Modal>().unwrap();
                                    modal.set_content(Box::new(size));
                                    modal.set_visible(true);
                                },
                            );
                        }
                        self.shared_event_navigation.views = Some(document.views);
                        self.shared_event_navigation.close = Some(close_id);
                        self.shared_event_navigation.focus = Some(loaded.entry);
                    }
                    Err(error) => {
                        self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                    }
                }
            }
        }
        if let Some(node) = self.shared_event_navigation.focus {
            if let Some(views) = &self.shared_event_navigation.views {
                if views.focus_node(self.declarative.runtime_mut().scene_mut(), node) {
                    self.shared_event_navigation.focus = None;
                }
            } else if self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Blueprint)
                && self
                    .blueprint_views
                    .focus_node(self.declarative.runtime_mut().scene_mut(), node)
            {
                self.shared_event_navigation.focus = None;
            }
        }
        if self.shared_event_modal().is_some_and(|id| {
            self.declarative.runtime().scene().with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Modal>()
                    .is_some_and(eui::Modal::is_visible)
            }) == Some(false)
        }) {
            self.shared_event_navigation.views = None;
            self.shared_event_navigation.close = None;
        }
    }
    pub(super) fn shared_event_action(&mut self, action: &eui::UiAction) -> bool {
        if self
            .shared_event_navigation
            .views
            .as_ref()
            .is_some_and(|views| views.handle_action(action))
        {
            return true;
        }
        if self.shared_event_navigation.close == Some(action.source)
            && action.kind == UiActionKind::Activated
        {
            if let Some(id) = self.shared_event_modal() {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(false)
                    });
            }
            self.shared_event_navigation.views = None;
            self.shared_event_navigation.focus = None;
            self.shared_event_navigation.serial += 1;
            return true;
        }
        false
    }
}
