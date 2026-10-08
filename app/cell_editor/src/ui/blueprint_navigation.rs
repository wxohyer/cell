//! Navigation is a bounded disposable path; every external read uses ProjectSession.
use super::*;
use blueprint_editor::{BlueprintDefinition, GraphTarget, NodeProperty};
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectSavedAuthorDocumentRequest, task_host::ProjectTaskHost,
};
use eui::Widget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Level {
    project: db::ProjectId,
    asset: db::AssetId,
    graph: GraphTarget,
    label: String,
}
#[derive(Default)]
pub(super) struct Navigation {
    levels: Vec<Level>,
    serial: u64,
    pub(super) tasks: ProjectTaskHost<(u64, u64, Result<Loaded, String>)>,
    origin: Option<(db::ProjectId, db::AssetId, u64, blueprint_editor::NodeId)>,
    read_source: Option<(
        cell_project::ProjectSessionHandle,
        cell_project::ProjectRevision,
        GraphTarget,
    )>,
    selecting: Option<Level>,
}
pub(super) struct Loaded {
    level: Level,
    pin: Option<db::AssetRevisionId>,
    definition: BlueprintDefinition,
}
impl Navigation {
    pub(super) fn selecting_pending(&self) -> bool {
        self.selecting.is_some()
    }
}
fn key(level: &Level, serial: u64) -> String {
    format!(
        "{serial}:{}:{}:{:?}",
        level.project, level.asset, level.graph
    )
}
// Called only inside ProjectTaskHost: Native waits on its worker, Web awaits a timer.
// A successful stage is retained; permissions/conflicts are never retried.
async fn navigation_read<T, F, Fut>(read: F) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, cell_project::ProjectSessionPortError>>,
{
    crate::run_input::read_with_backoff(&cell_storage::OperationContext::default(), read)
        .await
        .map_err(|error| error.to_string())
}
impl CellEditor {
    pub(super) fn advance_blueprint_navigation(&mut self) {
        let Some(level) = self.blueprint_navigation.selecting.clone() else {
            return;
        };
        let active = self.project_controller.current_project_id().zip(
            self.project_controller
                .active_document()
                .map(|(asset, _)| asset),
        );
        if active != Some((level.project, level.asset)) {
            if !self.project_controller.has_pending_operation() {
                self.blueprint_navigation.selecting = None;
            }
            return;
        }
        let Some(snapshot) = self.project_controller.blueprint_snapshot() else {
            return;
        };
        let Some(def) = snapshot.author_definition.as_ref() else {
            return;
        };
        let GraphTarget::Definition { definition, graph } = level.graph;
        if def.id != definition || !def.graphs.iter().any(|g| g.id == graph) {
            self.blueprint_navigation.selecting = None;
            self.with_workbench_mut(|w| {
                w.chrome_mut().status_left = "导航实现图已变化，请重新打开引用".into()
            });
            return;
        }
        self.blueprint_navigation.selecting = None;
        self.project_controller
            .select_blueprint_graph_target(level.graph);
    }
    pub(super) fn sync_blueprint_breadcrumb(&mut self) {
        let snapshot = self.project_controller.blueprint_snapshot();
        let current = snapshot
            .filter(|_| {
                self.project_controller
                    .active_document()
                    .is_some_and(|(_, kind)| kind == EditorKind::Blueprint)
            })
            .map(|s| {
                let name = self
                    .project_controller
                    .document_catalog()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|(id, _, _)| *id == s.asset)
                    .map(|(_, name, _)| name)
                    .unwrap_or_else(|| s.asset.to_string());
                let GraphTarget::Definition { graph, .. } = s.graph;
                let graph_name = s
                    .author_definition
                    .as_ref()
                    .and_then(|d| d.graphs.iter().find(|g| g.id == graph))
                    .map(|g| g.name.as_str())
                    .unwrap_or("main");
                Level {
                    project: s.project,
                    asset: s.asset,
                    graph: s.graph,
                    label: format!("{name} · {graph_name}"),
                }
            });
        if let Some(current) = current {
            let nav = &mut self.blueprint_navigation;
            if nav.origin.is_none() && nav.selecting.is_none() {
                if let Some(index) = nav.levels.iter().position(|l| {
                    l.project == current.project
                        && l.asset == current.asset
                        && l.graph == current.graph
                }) {
                    if index + 1 != nav.levels.len() {
                        nav.levels.truncate(index + 1);
                        nav.serial += 1;
                    }
                    nav.levels[index].label = current.label;
                } else if nav
                    .levels
                    .last()
                    .is_some_and(|l| l.project == current.project && l.asset == current.asset)
                {
                    *nav.levels.last_mut().unwrap() = current;
                    nav.serial += 1;
                } else {
                    nav.levels = vec![current];
                    nav.serial += 1;
                }
            }
        } else if self
            .blueprint_navigation
            .levels
            .first()
            .is_some_and(|l| Some(l.project) != self.project_controller.current_project_id())
        {
            self.blueprint_navigation.levels.clear();
            self.blueprint_navigation.origin = None;
            self.blueprint_navigation.read_source = None;
            self.blueprint_navigation.selecting = None;
            self.blueprint_navigation.serial += 1;
        }
        let nav = &self.blueprint_navigation;
        let items = nav
            .levels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                eui::BreadcrumbItem::new(eui::UiSelectionKey::Text(key(l, nav.serial)), &l.label)
                    .with_enabled(i + 1 != nav.levels.len())
            })
            .collect();
        let enabled = self
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|_| self.project_controller.blueprint_selected_node().is_some())
            && nav.origin.is_none()
            && !self.application_input_owned();
        self.editor_documents
            .sync_blueprint_navigation(&mut self.declarative, items, enabled);
    }
    pub(super) fn process_blueprint_breadcrumb_action(&mut self, action: &eui::UiAction) -> bool {
        let Some((breadcrumb, open)) = self
            .editor_documents
            .blueprint_navigation_ids(&self.declarative)
        else {
            return false;
        };
        if action.source != breadcrumb && action.source != open {
            return false;
        }
        if action.kind != eui::UiActionKind::Activated {
            return true;
        }
        if self.application_input_owned() {
            return true;
        }
        if action.source == open {
            if let Err(error) = self.open_selected_blueprint_reference() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
            }
        } else if let eui::UiActionValue::Selection {
            key: Some(eui::UiSelectionKey::Text(request)),
            ..
        } = &action.value
        {
            let nav = &mut self.blueprint_navigation;
            if let Some(index) = nav
                .levels
                .iter()
                .position(|l| key(l, nav.serial) == *request)
            {
                let level = nav.levels[index].clone();
                if Some(level.project) != self.project_controller.current_project_id() {
                    return true;
                }
                nav.serial += 1;
                nav.origin = None;
                nav.read_source = None;
                nav.levels.truncate(index + 1);
                nav.selecting = Some(level.clone());
                self.cancel_blueprint_navigation_drafts();
                let outcome = self
                    .project_controller
                    .open_document(level.project, level.asset);
                self.apply_project_outcome(outcome);
            }
        }
        true
    }
    fn cancel_blueprint_navigation_drafts(&mut self) {
        self.blueprint_inspector_rows
            .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
        self.blueprint_views
            .cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        self.basic_edits.retire_view_offers();
    }
    pub(super) fn open_selected_blueprint_reference(&mut self) -> Result<(), String> {
        if self.blueprint_navigation.tasks.is_pending()
            || self.blueprint_navigation.origin.is_some()
            || self.blueprint_navigation.selecting.is_some()
        {
            return Err("引用读取或导航正在进行，请等待完成".into());
        }
        let snapshot = self
            .project_controller
            .blueprint_snapshot()
            .ok_or("蓝图快照缺失")?
            .clone();
        let definition = snapshot
            .author_definition
            .as_ref()
            .ok_or("定义尚未读取")?
            .clone();
        let node = snapshot
            .document
            .node(
                self.project_controller
                    .blueprint_selected_node()
                    .ok_or("请选择引用节点或函数/任务调用节点")?,
            )
            .ok_or("选中节点已经失效")?;
        if self.blueprint_navigation.levels.len() >= 32 {
            return Err("导航深度已达32层，请先返回祖先".into());
        }
        if let NodeProperty::Export(Some(export)) = node.property {
            let graph = definition
                .interfaces
                .iter()
                .find(|i| i.id == export)
                .and_then(|i| i.graph)
                .ok_or("此接口没有实现图")?;
            let GraphTarget::Definition { graph: current, .. } = snapshot.graph;
            if graph == current {
                return Ok(());
            }
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph,
            };
            self.cancel_blueprint_navigation_drafts();
            self.project_controller
                .select_blueprint_graph_target(target);
            let name = definition
                .graphs
                .iter()
                .find(|g| g.id == graph)
                .unwrap()
                .name
                .clone();
            self.blueprint_navigation.levels.push(Level {
                project: snapshot.project,
                asset: snapshot.asset,
                graph: target,
                label: name,
            });
            self.blueprint_navigation.serial += 1;
            self.refresh_scene_ui();
            return Ok(());
        }
        let GraphTarget::Definition { graph, .. } = snapshot.graph;
        let data = &definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .ok_or("来源图缺失")?
            .data;
        let (binding, qualified) = match &node.property {
            NodeProperty::Binding(Some(binding)) => (*binding, None),
            NodeProperty::PublicInterface(p) => {
                let imported = definition
                    .imports
                    .iter()
                    .find(|i| Some(i.id) == p.import)
                    .ok_or("公开调用未绑定导入")?;
                (imported.binding, Some(imported.signature.qualified))
            }
            NodeProperty::HostCall(p)
                if p.operation == Some(::blueprint::HostOperation::BlueprintCreate) =>
            {
                let source = data
                    .connections
                    .iter()
                    .filter(|c| c.to_node == node.id)
                    .find_map(|c| {
                        let actual = data.nodes.iter().find(|n| n.id == node.id)?;
                        let pin = actual.pins.iter().position(|p| *p == c.to_pin)?;
                        if node.dynamic_pins.get(pin)?.id != "resource" {
                            return None;
                        }
                        data.nodes.iter().find(|n| n.id == c.from_node)
                    })
                    .ok_or("创建节点未连接资源绑定")?;
                let NodeProperty::Binding(Some(binding)) = source.property else {
                    return Err("资源输入不是可导航的绑定节点".into());
                };
                (binding, None)
            }
            _ => return Err("请选择资源绑定、创建蓝图或公开接口调用节点".into()),
        };
        if self.blueprint_navigation.levels.len() >= 32 {
            return Err("导航深度已达32层，请先返回祖先".into());
        }
        let selected = node.id;
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let project = snapshot.project;
        let owner = snapshot.asset;
        let owner_revision = snapshot.document_revision;
        let nav = &mut self.blueprint_navigation;
        nav.serial += 1;
        let serial = nav.serial;
        nav.origin = Some((project, owner, owner_revision, selected));
        nav.read_source = Some((session.clone(), revision, snapshot.graph));
        nav.tasks
            .dispatch(move || async move {
                let result = async {
                    let own = navigation_read(|| {
                        session.read_author_document(
                            ProjectAuthorDocumentRequest {
                                project,
                                asset: owner,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            Default::default(),
                        )
                    })
                    .await?;
                    if own.project != project
                        || own.asset != owner
                        || own.project_revision != revision
                        || own.document.revision != owner_revision
                    {
                        return Err("来源作者版本已改变".into());
                    }
                    let program =
                        blueprint_editor::program_document::decode_program(&own.document.bytes)
                            .map_err(|e| e.to_string())?;
                    let reference = program
                        .attachment
                        .slot
                        .resources
                        .get(&binding)
                        .ok_or("资源绑定尚未配置")?
                        .clone();
                    let metadata = navigation_read(|| {
                        session.read_asset_metadata(project, reference.asset, revision)
                    })
                    .await?;
                    if metadata.asset != reference.asset {
                        return Err("目标资源身份不匹配".into());
                    }
                    let target = if let Some(pin) = reference.pinned_revision {
                        let read = navigation_read(|| {
                            session.read_saved_author_document(
                                ProjectSavedAuthorDocumentRequest {
                                    project,
                                    asset: reference.asset,
                                    revision: pin,
                                    expected_project_revision: revision,
                                    max_bytes: 32 * 1024 * 1024,
                                },
                                Default::default(),
                            )
                        })
                        .await?;
                        if read.asset != reference.asset
                            || read.project != project
                            || read.revision != pin
                        {
                            return Err("历史引用身份不匹配".into());
                        }
                        (read.kind, read.bytes)
                    } else {
                        let read = navigation_read(|| {
                            session.read_author_document(
                                ProjectAuthorDocumentRequest {
                                    project,
                                    asset: reference.asset,
                                    expected_project_revision: revision,
                                    max_bytes: 32 * 1024 * 1024,
                                },
                                Default::default(),
                            )
                        })
                        .await?;
                        if read.project != project
                            || read.asset != reference.asset
                            || read.project_revision != revision
                        {
                            return Err("目标作者身份或发布版本已改变".into());
                        }
                        (metadata.kind.clone(), read.document.bytes.as_ref().clone())
                    };
                    let mut code_asset = reference.asset;
                    let mut code_pin = reference.pinned_revision;
                    let (definition, main) = if target.0 == db::AssetKind::Blueprint {
                        let program = blueprint_editor::program_document::decode_program(&target.1)
                            .map_err(|e| e.to_string())?;
                        let main = program.main_graph;
                        let definition = match program.attachment.source {
                            blueprint_editor::BehaviorSource::Inline { definition } => definition,
                            blueprint_editor::BehaviorSource::Shared {
                                resource,
                                definition: expected,
                            } => {
                                let entry = navigation_read(|| {
                                    session.read_asset_metadata(project, resource.asset, revision)
                                })
                                .await?;
                                if entry.asset != resource.asset {
                                    return Err("共享代码来源身份不匹配".into());
                                }
                                if entry.kind
                                    != blueprint_editor::library_document::library_asset_kind()
                                {
                                    return Err("共享代码来源不是蓝图库".into());
                                }
                                let bytes = if let Some(pin) = resource.pinned_revision {
                                    navigation_read(|| {
                                        session.read_saved_author_document(
                                            ProjectSavedAuthorDocumentRequest {
                                                project,
                                                asset: resource.asset,
                                                revision: pin,
                                                expected_project_revision: revision,
                                                max_bytes: 32 * 1024 * 1024,
                                            },
                                            Default::default(),
                                        )
                                    })
                                    .await?
                                    .bytes
                                } else {
                                    navigation_read(|| {
                                        session.read_author_document(
                                            ProjectAuthorDocumentRequest {
                                                project,
                                                asset: resource.asset,
                                                expected_project_revision: revision,
                                                max_bytes: 32 * 1024 * 1024,
                                            },
                                            Default::default(),
                                        )
                                    })
                                    .await?
                                    .document
                                    .bytes
                                    .as_ref()
                                    .clone()
                                };
                                let library =
                                    blueprint_editor::library_document::decode_library(&bytes)
                                        .map_err(|e| e.to_string())?;
                                if library.definition.id != expected {
                                    return Err("共享定义身份已改变".into());
                                }
                                code_asset = resource.asset;
                                code_pin = code_pin.or(resource.pinned_revision);
                                library.definition
                            }
                        };
                        (definition, Some(main))
                    } else if target.0 == blueprint_editor::library_document::library_asset_kind() {
                        let library = blueprint_editor::library_document::decode_library(&target.1)
                            .map_err(|e| e.to_string())?;
                        let main = library.definition.main_event_graph;
                        (library.definition, main)
                    } else {
                        return Err("所选资源不是蓝图或蓝图库".into());
                    };
                    let graph = if let Some(q) = qualified {
                        if q.project != project.into_raw()
                            || q.owner_asset != reference.asset.into_raw()
                            || q.definition != definition.id
                        {
                            return Err("引用的公开接口身份已改变".into());
                        }
                        definition
                            .interfaces
                            .iter()
                            .find(|i| i.id == q.export)
                            .and_then(|i| i.graph)
                            .ok_or("公开接口没有实现图")?
                    } else {
                        main.or_else(|| definition.graphs.first().map(|g| g.id))
                            .ok_or("来源蓝图没有图")?
                    };
                    if !definition.graphs.iter().any(|g| g.id == graph) {
                        return Err("来源实现图不存在".into());
                    }
                    Ok(Loaded {
                        level: Level {
                            project,
                            asset: code_asset,
                            graph: GraphTarget::Definition {
                                definition: definition.id,
                                graph,
                            },
                            label: format!(
                                "{} · {}",
                                metadata.display_name,
                                definition
                                    .graphs
                                    .iter()
                                    .find(|g| g.id == graph)
                                    .unwrap()
                                    .name
                            ),
                        },
                        pin: code_pin,
                        definition,
                    })
                }
                .await;
                (serial, generation, result)
            })
            .map_err(|e| {
                self.blueprint_navigation.origin = None;
                self.blueprint_navigation.read_source = None;
                e.to_string()
            })?;
        Ok(())
    }
    pub(super) fn poll_blueprint_reference_navigation(&mut self) {
        if let Some(Ok((serial, generation, result))) = self.blueprint_navigation.tasks.poll() {
            let valid = serial == self.blueprint_navigation.serial
                && self.blueprint_navigation.read_source.as_ref().is_some_and(
                    |(source, published, graph)| {
                        self.project_controller
                            .application_source_is_current(source, generation)
                            && self.project_controller.blueprint_snapshot().is_some_and(
                                |snapshot| {
                                    snapshot.project_revision == *published
                                        && snapshot.graph == *graph
                                },
                            )
                    },
                )
                && self.blueprint_navigation.origin.is_some_and(
                    |(project, asset, revision, node)| {
                        self.project_controller
                            .blueprint_snapshot()
                            .is_some_and(|s| {
                                s.project == project
                                    && s.asset == asset
                                    && s.document_revision == revision
                                    && self.project_controller.blueprint_selected_node()
                                        == Some(node)
                            })
                    },
                );
            if !valid {
                if serial == self.blueprint_navigation.serial {
                    self.blueprint_navigation.origin = None;
                    self.blueprint_navigation.read_source = None;
                }
                return;
            }
            self.blueprint_navigation.origin = None;
            self.blueprint_navigation.read_source = None;
            match result {
                Ok(loaded) if loaded.pin.is_none() => {
                    self.cancel_blueprint_navigation_drafts();
                    self.blueprint_navigation.levels.push(loaded.level.clone());
                    self.blueprint_navigation.selecting = Some(loaded.level.clone());
                    let outcome = self
                        .project_controller
                        .open_document(loaded.level.project, loaded.level.asset);
                    self.apply_project_outcome(outcome);
                }
                Ok(loaded) => {
                    self.show_pinned_blueprint_reference(loaded);
                }
                Err(error) => {
                    self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                }
            }
        }
    }
    fn show_pinned_blueprint_reference(&mut self, loaded: Loaded) {
        let GraphTarget::Definition { graph, .. } = loaded.level.graph;
        let Some(data) = loaded.definition.graphs.iter().find(|g| g.id == graph) else {
            return;
        };
        let Ok(editor) = blueprint_editor::BlueprintEditor::from_graph_data(&data.data) else {
            return;
        };
        let (canvas, document) =
            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                &self.declarative.theme(),
            );
        document.views.sync(
            Some(std::sync::Arc::new(editor)),
            None,
            "历史蓝图 · 只读".into(),
        );
        document.views.set_edit_context(None, true, false);
        let close = eui::Button::new("关闭历史来源");
        self.shared_event_navigation.close = Some(close.id());
        let mut body = eui::VBox::new();
        body.add_child(Box::new(eui::Label::new(format!(
            "历史蓝图 {} · {} · 只读",
            loaded.level.asset,
            loaded.pin.unwrap()
        ))));
        body.add_child(canvas);
        body.add_child(Box::new(close));
        if let Some(id) = self.shared_event_modal() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    let modal = w.as_any_mut().downcast_mut::<eui::Modal>().unwrap();
                    let mut size = eui::SizeBox::new();
                    size.set_width(Some(900.));
                    size.set_height(Some(620.));
                    size.set_child(Box::new(body));
                    modal.set_content(Box::new(size));
                    modal.set_visible(true);
                });
        }
        self.shared_event_navigation.views = Some(document.views);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_navigation_tests.rs"]
mod tests;
