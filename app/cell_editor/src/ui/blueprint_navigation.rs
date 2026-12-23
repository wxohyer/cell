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
    debugger_pause: Option<PauseNavigation>,
}
struct PauseNavigation {
    proof: super::debugger::DebugHostProof,
    lease: cell_runtime::DebugTaskLease,
    close: Option<WidgetId>,
    author_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    trial_canvas: bool,
    node: blueprint_editor::NodeId,
    pending_focus: bool,
    views: crate::blueprint_surface::BlueprintViews,
}

fn author_matches_pause(
    context: crate::blueprint_actions::BlueprintEditContext,
    source: ::blueprint::DefinitionSourceKey,
    graph: blueprint_editor::GraphId,
) -> bool {
    context.project.into_raw() == source.resource.project
        && context.asset.into_raw() == source.resource.resource
        && context.graph
            == (GraphTarget::Definition {
                definition: source.definition,
                graph,
            })
        && matches!(source.resource.version,
            ::blueprint::ResourceVersion::Author { project_revision, document_revision, .. }
                if context.project_revision.value() == project_revision
                    && context.document_revision == document_revision)
}

fn validate_pause_identity(
    proof: super::debugger::DebugHostProof,
    lease: &cell_runtime::DebugTaskLease,
    current: Option<&cell_runtime::DebugTaskLease>,
) -> Result<(), String> {
    if lease.scope.run != proof.run
        || current != Some(lease)
        || lease.core_pause_generation.is_none()
    {
        return Err("暂停导航租约已退休，或调用尚未到达真实暂停位置".into());
    }
    lease.scope.validate()?;
    if lease.task.instance != lease.scope.instance || lease.task.task != lease.scope.task {
        return Err("暂停导航的任务与调用身份不匹配".into());
    }
    Ok(())
}

/// Select the code body by its full frozen resource key, never the endpoint or
/// an author read. Author versions include the exact unsaved byte fingerprint.
pub(super) fn frozen_pause_definition(
    input: &crate::run_compile::PreparedRunInput,
    source: ::blueprint::DefinitionSourceKey,
    location: &::blueprint::SourceLocation,
    runtime_node: &::blueprint::NodeId,
) -> Result<BlueprintDefinition, String> {
    if source.resource.project != input.frozen.project.into_raw()
        || location.owner.project != source.resource.project
        || location.owner.resource != source.resource.resource
        || location.owner.definition != source.definition
    {
        return Err("暂停位置不属于此冻结代码来源".into());
    }
    if !input.programs.values().any(|program| {
        program.definition_source == Some(source)
            && program.debug_sites().iter().any(|site| {
                site.definition_source == Some(source)
                    && site.source == *location
                    && site.runtime_node == *runtime_node
            })
    }) {
        return Err("暂停位置没有对应的完整冻结作者调试位置".into());
    }
    let definition = frozen_blueprint_definition(input, source)?;
    if !definition.graphs.iter().any(|graph| {
        graph.id == location.graph
            && graph
                .data
                .nodes
                .iter()
                .any(|node| Some(node.id) == location.node)
    }) {
        return Err("冻结作者定义、图或节点身份与暂停位置不匹配".into());
    }
    Ok(definition)
}

pub(super) fn frozen_blueprint_definition(
    input: &crate::run_compile::PreparedRunInput,
    source: ::blueprint::DefinitionSourceKey,
) -> Result<BlueprintDefinition, String> {
    if source.resource.project != input.frozen.project.into_raw() {
        return Err("冻结代码来源属于其他项目".into());
    }
    let asset = input
        .frozen
        .assets
        .iter()
        .find_map(|(key, asset)| {
            (key.asset.into_raw() == source.resource.resource
                && crate::run_compile::frozen_reference(&input.frozen, key.asset, key.pinned).ok()
                    == Some(source.resource))
            .then_some(asset)
        })
        .ok_or("暂停代码的确切冻结字节不存在")?;
    if db::BlobId::for_bytes(&asset.bytes) != asset.fingerprint {
        return Err("冻结代码字节与来源指纹不匹配".into());
    }
    let definition = match &asset.kind {
        db::AssetKind::Blueprint => blueprint_editor::decode_program(&asset.bytes)
            .map_err(|e| e.to_string())?
            .attachment
            .inline_definition()
            .cloned(),
        db::AssetKind::Custom(kind) if kind == "blueprint_library" => Some(
            blueprint_editor::library_document::decode_library(&asset.bytes)
                .map_err(|e| e.to_string())?
                .definition,
        ),
        db::AssetKind::Custom(kind) if kind == "ui" => ui_editor::UiProjectAdapter::new()
            .decode_layout(&asset.bytes)
            .map_err(|e| e.to_string())?
            .attachment
            .as_ref()
            .and_then(|a| a.inline_definition())
            .cloned(),
        db::AssetKind::Scene => scene_editor::SceneProjectAdapter::new()
            .decode(&asset.bytes)
            .map_err(|e| e.to_string())?
            .attachment
            .as_ref()
            .and_then(|a| a.inline_definition())
            .cloned(),
        db::AssetKind::Prefab => scene_editor::PrefabProjectAdapter::new()
            .decode(&asset.bytes)
            .map_err(|e| e.to_string())?
            .scene
            .attachment
            .as_ref()
            .and_then(|a| a.inline_definition())
            .cloned(),
        db::AssetKind::Effect => {
            let doc = scene_editor::EffectAdapter::new()
                .decode(&asset.bytes)
                .map_err(|e| e.to_string())?;
            match doc.data {
                cell_3d::asset::AssetData::Effect(effect) => effect
                    .attachment
                    .as_ref()
                    .and_then(|a| a.inline_definition())
                    .cloned(),
                _ => None,
            }
        }
        db::AssetKind::Custom(kind) if kind == "cell.effect" => {
            let doc = scene_editor::EffectAdapter::new()
                .decode(&asset.bytes)
                .map_err(|e| e.to_string())?;
            match doc.data {
                cell_3d::asset::AssetData::Effect(effect) => effect
                    .attachment
                    .as_ref()
                    .and_then(|a| a.inline_definition())
                    .cloned(),
                _ => None,
            }
        }
        _ => None,
    }
    .ok_or("冻结代码来源不包含独立或内嵌作者定义")?;
    if definition.id != source.definition {
        return Err("冻结作者定义身份不匹配".into());
    }
    Ok(definition)
}
pub(super) struct Loaded {
    level: Level,
    pin: Option<db::AssetRevisionId>,
    definition: BlueprintDefinition,
}
struct ReferenceRead {
    project: db::ProjectId,
    owner: db::AssetId,
    owner_kind: EditorKind,
    owner_revision: u64,
    revision: cell_project::ProjectRevision,
    binding: blueprint_editor::BindingId,
    qualified: Option<blueprint_editor::QualifiedInterface>,
}

/// Keep the accepted navigation lease and original revisions while one read is busy.
/// Completed stages are never replayed; non-Busy failures remain terminal.
async fn read_blueprint_reference(
    session: &dyn cell_project::ProjectSessionQueryPort,
    request: ReferenceRead,
    context: &cell_storage::OperationContext,
) -> Result<Loaded, String> {
    let ReferenceRead {
        project,
        owner,
        owner_kind,
        owner_revision,
        revision,
        binding,
        qualified,
    } = request;
    let own = crate::run_input::read_with_backoff(context, || {
        session.read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: owner,
                expected_project_revision: revision,
                max_bytes: 32 * 1024 * 1024,
            },
            context.clone(),
        )
    })
    .await
    .map_err(|e| e.to_string())?;
    if own.project != project
        || own.asset != owner
        || own.project_revision != revision
        || own.document.revision != owner_revision
    {
        return Err("来源作者版本已改变".into());
    }
    // 按宿主资源类型解析当前蓝图槽位的资源绑定，支持纯蓝图及 UI/场景/预制体内嵌蓝图
    let reference = match owner_kind {
        EditorKind::Blueprint => {
            blueprint_editor::program_document::decode_program(&own.document.bytes)
                .map_err(|e| e.to_string())?
                .attachment
                .slot
                .resources
                .get(&binding)
                .cloned()
        }
        EditorKind::Ui => ui_editor::UiProjectAdapter::new()
            .decode_layout(&own.document.bytes)
            .map_err(|e| e.to_string())?
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.slot.resources.get(&binding))
            .cloned(),
        EditorKind::Scene => scene_editor::SceneProjectAdapter::new()
            .decode(&own.document.bytes)
            .map_err(|e| e.to_string())?
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.slot.resources.get(&binding))
            .map(|resource| cell_project::ProjectDomainAssetReference {
                asset: resource.asset,
                pinned_revision: resource.revision,
                expected_kind: Some(resource.kind.clone()),
            }),
        EditorKind::Prefab => scene_editor::PrefabProjectAdapter::new()
            .decode(&own.document.bytes)
            .map_err(|e| e.to_string())?
            .scene
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.slot.resources.get(&binding))
            .map(|resource| cell_project::ProjectDomainAssetReference {
                asset: resource.asset,
                pinned_revision: resource.revision,
                expected_kind: Some(resource.kind.clone()),
            }),
        EditorKind::Effect => {
            let doc = scene_editor::EffectAdapter::new()
                .decode(&own.document.bytes)
                .map_err(|e| e.to_string())?;
            match doc.data {
                cell_3d::asset::AssetData::Effect(effect) => effect
                    .attachment
                    .as_ref()
                    .and_then(|attachment| attachment.slot.resources.get(&binding))
                    .map(|resource| cell_project::ProjectDomainAssetReference {
                        asset: resource.asset,
                        pinned_revision: resource.revision,
                        expected_kind: Some(resource.kind.clone()),
                    }),
                _ => None,
            }
        }
        _ => return Err("当前资源不支持蓝图引用导航".into()),
    }
    .ok_or("资源绑定尚未配置")?;
    let metadata = crate::run_input::read_with_backoff(context, || {
        session.read_asset_metadata(project, reference.asset, revision)
    })
    .await
    .map_err(|e| e.to_string())?;
    if metadata.asset != reference.asset {
        return Err("目标资源身份不匹配".into());
    }
    let target = if let Some(pin) = reference.pinned_revision {
        let read = crate::run_input::read_with_backoff(context, || {
            session.read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project,
                    asset: reference.asset,
                    revision: pin,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                context.clone(),
            )
        })
        .await
        .map_err(|e| e.to_string())?;
        if read.asset != reference.asset || read.project != project || read.revision != pin {
            return Err("历史引用身份不匹配".into());
        }
        (read.kind, read.bytes)
    } else {
        let read = crate::run_input::read_with_backoff(context, || {
            session.read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: reference.asset,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                context.clone(),
            )
        })
        .await
        .map_err(|e| e.to_string())?;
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
    // 目标资源支持纯蓝图、蓝图库以及携带内嵌/共享行为的 UI、场景、预制体
    let target_source = match &target.0 {
        db::AssetKind::Blueprint => {
            let program = blueprint_editor::program_document::decode_program(&target.1)
                .map_err(|e| e.to_string())?;
            Some((program.attachment.source, Some(program.main_graph)))
        }
        db::AssetKind::Custom(kind) if kind == "ui" => {
            let layout = ui_editor::UiProjectAdapter::new()
                .decode_layout(&target.1)
                .map_err(|e| e.to_string())?;
            let attachment = layout.attachment.ok_or("目标界面尚未配置蓝图逻辑")?;
            let main = attachment
                .inline_definition()
                .and_then(|definition| definition.main_event_graph);
            Some((attachment.source, main))
        }
        db::AssetKind::Scene => {
            let scene = scene_editor::SceneProjectAdapter::new()
                .decode(&target.1)
                .map_err(|e| e.to_string())?;
            let attachment = scene.attachment.ok_or("目标场景尚未配置蓝图逻辑")?;
            let main = attachment
                .inline_definition()
                .and_then(|definition| definition.main_event_graph);
            let source = match attachment.source {
                blueprint_editor::BehaviorSource::Inline { definition } => {
                    blueprint_editor::BehaviorSource::Inline { definition }
                }
                blueprint_editor::BehaviorSource::Shared {
                    resource,
                    definition,
                } => blueprint_editor::BehaviorSource::Shared {
                    resource: cell_project::ProjectDomainAssetReference {
                        asset: resource.asset,
                        pinned_revision: resource.revision,
                        expected_kind: Some(resource.kind),
                    },
                    definition,
                },
            };
            Some((source, main))
        }
        db::AssetKind::Prefab => {
            let prefab = scene_editor::PrefabProjectAdapter::new()
                .decode(&target.1)
                .map_err(|e| e.to_string())?;
            let attachment = prefab
                .scene
                .attachment
                .ok_or("目标预制体尚未配置蓝图逻辑")?;
            let main = attachment
                .inline_definition()
                .and_then(|definition| definition.main_event_graph);
            let source = match attachment.source {
                blueprint_editor::BehaviorSource::Inline { definition } => {
                    blueprint_editor::BehaviorSource::Inline { definition }
                }
                blueprint_editor::BehaviorSource::Shared {
                    resource,
                    definition,
                } => blueprint_editor::BehaviorSource::Shared {
                    resource: cell_project::ProjectDomainAssetReference {
                        asset: resource.asset,
                        pinned_revision: resource.revision,
                        expected_kind: Some(resource.kind),
                    },
                    definition,
                },
            };
            Some((source, main))
        }
        kind if matches!(kind, db::AssetKind::Effect)
            || matches!(kind, db::AssetKind::Custom(name) if name == "cell.effect") =>
        {
            let doc = scene_editor::EffectAdapter::new()
                .decode(&target.1)
                .map_err(|e| e.to_string())?;
            let cell_3d::asset::AssetData::Effect(effect) = doc.data else {
                return Err("目标资源不是特效文档".into());
            };
            let attachment = effect.attachment.ok_or("目标特效尚未配置蓝图逻辑")?;
            let main = attachment
                .inline_definition()
                .and_then(|definition| definition.main_event_graph);
            let source = match attachment.source {
                blueprint_editor::BehaviorSource::Inline { definition } => {
                    blueprint_editor::BehaviorSource::Inline { definition }
                }
                blueprint_editor::BehaviorSource::Shared {
                    resource,
                    definition,
                } => blueprint_editor::BehaviorSource::Shared {
                    resource: cell_project::ProjectDomainAssetReference {
                        asset: resource.asset,
                        pinned_revision: resource.revision,
                        expected_kind: Some(resource.kind),
                    },
                    definition,
                },
            };
            Some((source, main))
        }
        _ => None,
    };
    let (definition, main) = if let Some((behavior_source, main)) = target_source {
        let definition = match behavior_source {
            blueprint_editor::BehaviorSource::Inline { definition } => *definition,
            blueprint_editor::BehaviorSource::Shared {
                resource,
                definition: expected,
            } => {
                let entry = crate::run_input::read_with_backoff(context, || {
                    session.read_asset_metadata(project, resource.asset, revision)
                })
                .await
                .map_err(|e| e.to_string())?;
                if entry.asset != resource.asset {
                    return Err("共享代码来源身份不匹配".into());
                }
                if entry.kind != blueprint_editor::library_document::library_asset_kind() {
                    return Err("共享代码来源不是蓝图库".into());
                }
                let bytes = if let Some(pin) = resource.pinned_revision {
                    crate::run_input::read_with_backoff(context, || {
                        session.read_saved_author_document(
                            ProjectSavedAuthorDocumentRequest {
                                project,
                                asset: resource.asset,
                                revision: pin,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            context.clone(),
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .bytes
                } else {
                    crate::run_input::read_with_backoff(context, || {
                        session.read_author_document(
                            ProjectAuthorDocumentRequest {
                                project,
                                asset: resource.asset,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            context.clone(),
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .document
                    .bytes
                    .as_ref()
                    .clone()
                };
                let library = blueprint_editor::library_document::decode_library(&bytes)
                    .map_err(|e| e.to_string())?;
                if library.definition.id != expected {
                    return Err("共享定义身份已改变".into());
                }
                code_asset = resource.asset;
                code_pin = code_pin.or(resource.pinned_revision);
                library.definition
            }
        };
        let main = main.or(definition.main_event_graph);
        (definition, main)
    } else if target.0 == blueprint_editor::library_document::library_asset_kind() {
        let library = blueprint_editor::library_document::decode_library(&target.1)
            .map_err(|e| e.to_string())?;
        let main = library.definition.main_event_graph;
        (library.definition, main)
    } else {
        return Err("所选资源不是蓝图、蓝图库或带逻辑的宿主资源".into());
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
impl CellEditor {
    fn close_previous_pause_modal(&mut self) {
        let Some(previous) = self.blueprint_navigation.debugger_pause.take() else {
            return;
        };
        if previous.close.is_none() || self.shared_event_navigation.close != previous.close {
            return;
        }
        previous.views.set_debug_context(None);
        if let Some(modal) = self.shared_event_modal() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(modal, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Modal>()
                        .unwrap()
                        .set_visible(false);
                });
        }
        self.shared_event_navigation.views = None;
        self.shared_event_navigation.close = None;
    }

    pub(super) fn debug_author_canvas_visible(&self) -> bool {
        self.editor_area_visible()
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(self.ids.workbench, |widget| {
                    !widget
                        .as_any()
                        .downcast_ref::<Workbench>()
                        .unwrap()
                        .has_exclusive_body()
                })
                .unwrap_or(false)
    }
    /// Runtime hits always show the actual frozen code, including unsaved author
    /// versions. No Project Command, asynchronous author read or Run control occurs.
    pub(super) fn focus_debugger_pause(
        &mut self,
        lease: &cell_runtime::DebugTaskLease,
    ) -> Result<(), String> {
        use blueprint_editor_frontend::blueprint_debug::BlueprintDebugContext;
        let proof = self.authorize_debug_access(super::debugger::DebugAccess::Inspect)?;
        let (source, endpoint, location, runtime_node) = {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("调试运行已退休")?;
            let session = live.run.session();
            validate_pause_identity(proof, lease, session.debug_selection().as_ref())?;
            let target = session
                .debug_targets(session.limits().tasks)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|target| target.task == lease.task && target.scope == lease.scope)
                .ok_or("暂停调用已退休")?;
            if !matches!(target.state, cell_runtime::DebugTargetState::Paused) {
                return Err("调用尚未在真实代码位置暂停".into());
            }
            let cursor = target.cursor.ok_or("暂停调用没有代码位置")?;
            if cursor.scope != lease.scope {
                return Err("暂停游标属于其他调用".into());
            }
            let source = target.code_source.ok_or("暂停调用没有冻结代码来源")?;
            (
                source,
                target.endpoint_source,
                cursor.source,
                cursor.runtime_node,
            )
        };
        let node = location.node.ok_or("暂停位置没有作者节点")?;
        if let Some(canvas) = &self.application_run_ui.graph_trial_canvas
            && canvas.source == source
            && canvas.graph == location.graph
        {
            let views = canvas.views.clone();
            self.set_graph_trial_canvas_visible(true)?;
            self.close_previous_pause_modal();
            self.blueprint_navigation.debugger_pause = Some(PauseNavigation {
                proof,
                lease: lease.clone(),
                close: None,
                author_context: None,
                trial_canvas: true,
                node,
                pending_focus: true,
                views,
            });
            self.poll_debugger_pause_navigation();
            return Ok(());
        }
        let definition = {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("调试运行已退休")?;
            frozen_pause_definition(live.run.prepared_input(), source, &location, &runtime_node)?
        };
        let config_generation = self
            .project_controller
            .breakpoint_configuration()?
            .generation();
        let modal = self.shared_event_modal().ok_or("冻结代码视图容器不存在")?;
        let graph = definition
            .graphs
            .iter()
            .find(|g| g.id == location.graph)
            .ok_or("冻结代码图不存在")?;
        let editor = blueprint_editor::BlueprintEditor::from_graph_data(&graph.data)
            .map_err(|e| e.to_string())?;
        // Do not force a modal into every step when the visible author's exact
        // version already matches this frozen code. Other versions stay read-only.
        if let Some(context) = self
            .project_controller
            .blueprint_edit_context()
            .filter(|context| {
                author_matches_pause(*context, source, location.graph)
                    && self.debug_author_canvas_visible()
                    && self
                        .blueprint_views
                        .canvas_geometry()
                        .is_some_and(|geometry| geometry.context == *context)
            })
        {
            self.blueprint_views
                .set_debug_context(Some(BlueprintDebugContext {
                    project: context.project,
                    asset: context.asset,
                    definition: source.definition,
                    graph: location.graph,
                    session_generation: proof.session_generation,
                    config_generation,
                    source: Some(source),
                }));
            self.close_previous_pause_modal();
            self.blueprint_navigation.debugger_pause = Some(PauseNavigation {
                proof,
                lease: lease.clone(),
                close: None,
                author_context: Some(context),
                trial_canvas: false,
                node,
                pending_focus: true,
                views: self.blueprint_views.clone(),
            });
            self.poll_debugger_pause_navigation();
            return Ok(());
        }
        let (canvas, document) =
            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                &self.declarative.theme(),
            );
        document.views.sync(
            Some(std::sync::Arc::new(editor)),
            None,
            "运行冻结代码 · 只读".into(),
        );
        document.views.set_edit_context(None, true, false);
        document
            .views
            .set_debug_context(Some(BlueprintDebugContext {
                project: db::ProjectId::from_raw(source.resource.project),
                asset: db::AssetId::from_raw(source.resource.resource),
                definition: source.definition,
                graph: location.graph,
                session_generation: proof.session_generation,
                config_generation,
                source: Some(source),
            }));
        let close = eui::Button::new("关闭冻结代码，返回调试控制");
        let close_id = close.id();
        let mut body = eui::VBox::new();
        let version = match source.resource.version {
            ::blueprint::ResourceVersion::Author {
                project_revision,
                document_revision,
                ..
            } => {
                format!("作者版本 P{project_revision} / D{document_revision}")
            }
            ::blueprint::ResourceVersion::Published { revision } => {
                format!("已发布版本 {revision}")
            }
        };
        // Renaming an interface preserves its backing graph. Resolve the
        // entry from the same frozen definition used by the call stack.
        let graph_name: String = graph
            .data
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::FunctionEntry)
            .and_then(|entry| match entry.property {
                NodeProperty::Export(Some(id)) => definition
                    .interfaces
                    .iter()
                    .find(|item| item.id == id && item.graph == Some(graph.id)),
                _ => None,
            })
            .map_or(&graph.name, |item| &item.name)
            .chars()
            .filter(|ch| !ch.is_control())
            .take(48)
            .collect();
        let endpoint_label = endpoint
            .map(|endpoint| endpoint.resource.to_string())
            .unwrap_or_else(|| "无".into());
        body.add_child(Box::new(eui::Label::new(format!(
            "运行冻结代码 · {graph_name} · 只读\n代码 {} · {version}\n宿主端点 {endpoint_label}\n关闭此视图后可继续或单步，运行保持暂停。",
            source.resource.resource,
        ))));
        body.add_child(canvas);
        body.add_child(Box::new(close));
        // Retire competing delayed navigation deliveries before installing this
        // independent runtime view. Dropped reads contain no author writes.
        self.shared_event_navigation = Default::default();
        self.blueprint_navigation.serial = self.blueprint_navigation.serial.wrapping_add(1);
        self.blueprint_navigation.origin = None;
        self.blueprint_navigation.read_source = None;
        self.blueprint_navigation.selecting = None;
        if let Some(previous) = self.blueprint_navigation.debugger_pause.take()
            && previous.close.is_some()
        {
            previous.views.set_debug_context(None);
            previous.views.set_debug_markers(Vec::new());
        }
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(modal, |widget| {
                let modal = widget.as_any_mut().downcast_mut::<eui::Modal>().unwrap();
                let mut size = eui::SizeBox::new();
                size.set_width(Some(900.));
                size.set_height(Some(620.));
                size.set_child(Box::new(body));
                modal.set_content(Box::new(size));
                modal.set_visible(true);
            });
        self.shared_event_navigation.close = Some(close_id);
        self.shared_event_navigation.views = Some(document.views.clone());
        self.blueprint_navigation.debugger_pause = Some(PauseNavigation {
            proof,
            lease: lease.clone(),
            close: Some(close_id),
            author_context: None,
            trial_canvas: false,
            node,
            pending_focus: true,
            views: document.views,
        });
        self.poll_debugger_pause_navigation();
        Ok(())
    }

    /// Call before processing modal breakpoint requests. Layout-delayed focus
    /// must revalidate the complete pause lease, not merely a node or Run ID.
    pub(super) fn poll_debugger_pause_navigation(&mut self) {
        let Some(mut navigation) = self.blueprint_navigation.debugger_pause.take() else {
            return;
        };
        let owns_modal =
            navigation.close.is_some() && self.shared_event_navigation.close == navigation.close;
        let visible = self.shared_event_modal().is_some_and(|id| {
            self.declarative.runtime().scene().with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Modal>()
                    .is_some_and(eui::Modal::is_visible)
            }) == Some(true)
        });
        let valid_surface = if navigation.trial_canvas {
            self.application_run_ui
                .graph_trial_canvas
                .as_ref()
                .is_some_and(|canvas| {
                    canvas.views.debug_canvas_widget() == navigation.views.debug_canvas_widget()
                })
        } else if let Some(context) = navigation.author_context {
            self.project_controller.blueprint_edit_context() == Some(context)
                && self.debug_author_canvas_visible()
        } else {
            owns_modal && visible
        };
        let valid = valid_surface
            && self
                .authorize_debug_access(super::debugger::DebugAccess::Inspect)
                .ok()
                == Some(navigation.proof)
            && self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    validate_pause_identity(
                        navigation.proof,
                        &navigation.lease,
                        live.run.session().debug_selection().as_ref(),
                    )
                    .is_ok()
                });
        if !valid {
            if navigation.close.is_some() {
                navigation.views.set_debug_context(None);
                navigation.views.set_debug_markers(Vec::new());
            }
            if owns_modal {
                if let Some(id) = self.shared_event_modal() {
                    self.declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Modal>()
                                .unwrap()
                                .set_visible(false);
                        });
                }
                self.shared_event_navigation.views = None;
                self.shared_event_navigation.close = None;
            }
            return;
        }
        if navigation.pending_focus {
            navigation.pending_focus = !navigation
                .views
                .focus_node(self.declarative.runtime_mut().scene_mut(), navigation.node);
        }
        self.blueprint_navigation.debugger_pause = Some(navigation);
    }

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
        // 纯蓝图及 UI/场景/预制体逻辑视图均维护面包屑导航路径
        let current = snapshot
            .filter(|_| self.author_surface_is_blueprint())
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
        self.inspector_host
            .blueprint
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
        let (_, owner_kind) = self
            .project_controller
            .active_document()
            .ok_or("当前没有激活的资源文档")?;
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
                let result = read_blueprint_reference(
                    session.as_ref(),
                    ReferenceRead {
                        project,
                        owner,
                        owner_kind,
                        owner_revision,
                        revision,
                        binding,
                        qualified,
                    },
                    &Default::default(),
                )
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "debug_breakpoint_navigation_tests.rs"]
mod debug_breakpoint_navigation_tests;
