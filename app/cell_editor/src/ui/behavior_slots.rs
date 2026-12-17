//! Authorized instance-slot projection over the actual owner, without a graph alias.
use super::*;
use blueprint_editor_frontend::slot_inspector::{
    SlotEditorKind, SlotEntry, SlotInspector, SlotTypes,
};
use cell_semantics::{SemanticNode, SemanticValue};
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SlotLease {
    project: db::ProjectId,
    asset: db::AssetId,
    revision: cell_project::ProjectRevision,
    session: u64,
    sequence: u64,
    document_revision: Option<u64>,
    edit_cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Clone)]
enum SlotPhase {
    Nodes(cell_project::ProjectDomainQuery),
    Assets(cell_project::ProjectAssetQuery),
}
pub(super) enum SlotReply {
    Nodes(Box<cell_project::ProjectDomainView>),
    Assets(cell_project::ProjectAssetPage),
}
#[derive(Clone)]
pub(super) struct SlotRead {
    lease: SlotLease,
    session: cell_project::ProjectSessionHandle,
    phase: SlotPhase,
    nodes: Vec<SemanticNode>,
    assets: Vec<cell_project::AuthorizedAssetEntry>,
    document_revision: Option<u64>,
    pages: usize,
    bytes: usize,
    retries: u8,
}
fn key(s: &str) -> cell_semantics::SemanticName {
    s.parse().unwrap()
}
fn property<'a>(node: &'a SemanticNode, key_: &str) -> Option<&'a SemanticValue> {
    node.properties.get(&key(key_)).map(|p| &p.value)
}
fn text_property<'a>(node: &'a SemanticNode, key_: &str) -> Option<&'a str> {
    match property(node, key_) {
        Some(SemanticValue::Text(s)) => Some(s),
        _ => None,
    }
}
fn raw(value: &SemanticValue, depth: usize) -> Result<serde_json::Value, String> {
    if depth > 32 {
        return Err("类型深度超出预算".into());
    }
    Ok(match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => (*v).into(),
        SemanticValue::Integer(v) => (*v).into(),
        SemanticValue::Number(v) => serde_json::Number::from_f64(*v)
            .ok_or("类型包含非有限数值")?
            .into(),
        SemanticValue::Text(v) => v.clone().into(),
        SemanticValue::List(v) => serde_json::Value::Array(
            v.iter()
                .map(|v| raw(v, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        SemanticValue::Object(v) => serde_json::Value::Object(
            v.iter()
                .map(|(k, v)| {
                    Ok((
                        k.as_str()
                            .strip_prefix("behavior.")
                            .ok_or("类型元数据命名空间错误")?
                            .to_string(),
                        raw(v, depth + 1)?,
                    ))
                })
                .collect::<Result<_, String>>()?,
        ),
        _ => return Err("类型元数据不是纯声明".into()),
    })
}
fn kind_key(kind: &db::AssetKind) -> Option<&str> {
    Some(match kind {
        db::AssetKind::Blueprint => "blueprint",
        db::AssetKind::Scene => "scene",
        db::AssetKind::Prefab => "prefab",
        db::AssetKind::Model => "model",
        db::AssetKind::Material => "material",
        db::AssetKind::Texture => "texture",
        db::AssetKind::Animation => "animation",
        db::AssetKind::Custom(name) => match name.as_str() {
            "ui" => "ui",
            "blueprint_library" => "blueprint_library",
            "cell.effect" => "effect",
            "gaussian-splat" => "gaussian",
            _ => return None,
        },
        _ => return None,
    })
}
fn resource_value(asset: &cell_project::AuthorizedAssetEntry) -> SemanticValue {
    let expected = match &asset.kind {
        db::AssetKind::Custom(value) => value.as_str(),
        other => kind_key(other).unwrap_or("binary"),
    };
    SemanticValue::Object(
        [
            (
                key("behavior.asset"),
                SemanticValue::Text(asset.asset.to_string()),
            ),
            (
                key("behavior.expected_kind"),
                SemanticValue::Text(expected.into()),
            ),
        ]
        .into(),
    )
}
fn entries(read: &SlotRead) -> Result<Vec<SlotEntry>, String> {
    let mut types = SlotTypes::default();
    if let Some(attachment) = read
        .nodes
        .iter()
        .find(|n| n.kind.as_str() == "behavior.attachment")
    {
        if let Some(value) = property(attachment, "behavior.types") {
            if *value == SemanticValue::Null {
                return Err("类型声明超过查询预算，请先在蓝图库缩小声明范围".into());
            }
            types.local = serde_json::from_value(raw(value, 0)?).map_err(|e| e.to_string())?;
        }
        if let Some(value) = property(attachment, "behavior.library_types") {
            if *value == SemanticValue::Null {
                return Err("库类型声明超过查询预算，请缩小声明范围".into());
            }
            types.libraries = serde_json::from_value(raw(value, 0)?).map_err(|e| e.to_string())?;
        }
        if let Some(value) = property(attachment, "behavior.import_types") {
            let imports = match value {
                SemanticValue::List(imports) => imports,
                SemanticValue::Null => {
                    return Err("导入类型声明超过查询预算，请缩小声明范围".into());
                }
                _ => return Err("导入类型元数据错误".into()),
            };
            for import in imports {
                let SemanticValue::Object(fields) = import else {
                    return Err("导入类型元数据错误".into());
                };
                let Some(SemanticValue::Text(id)) = fields.get(&key("behavior.import")) else {
                    return Err("导入身份缺失".into());
                };
                let signature = blueprint_editor::public_interface::parse_signature_value(
                    fields
                        .get(&key("behavior.signature"))
                        .ok_or("导入类型签名缺失")?,
                )
                .map_err(|e| e.to_string())?;
                let import_id = id.parse().map_err(|_| "导入类型身份错误")?;
                types
                    .imported_libraries
                    .insert(import_id, signature.required_library_types.clone());
                types.imported.insert(
                    import_id,
                    signature
                        .required_types
                        .into_iter()
                        .chain(
                            signature
                                .required_import_types
                                .into_iter()
                                .flat_map(|contract| contract.types),
                        )
                        .collect(),
                );
            }
        }
    }
    for node in &read.nodes {
        if node.kind.as_str() == "behavior.slot_binding"
            && let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                &node.reference.identity
        {
            let id = path
                .as_str()
                .rsplit('/')
                .next()
                .ok_or("绑定目标缺失")?
                .parse()
                .map_err(|_| "绑定目标身份错误")?;
            types.bindings.push((
                node.label.clone(),
                id,
                text_property(node, "behavior.binding_kind") == Some("resource"),
            ));
        }
    }
    let mut result = vec![];
    for node in &read.nodes {
        let editor = match node.kind.as_str() {
            "behavior.slot_variable" => {
                let ty = blueprint_editor::public_interface::parse_pin_type_semantic(
                    property(node, "behavior.type").ok_or("变量类型缺失")?,
                )
                .map_err(|e| e.to_string())?;
                let value = blueprint_editor::behavior::parse_author_value(
                    property(node, "behavior.value").ok_or("变量值缺失")?,
                )
                .map_err(|e| e.to_string())?;
                SlotEditorKind::Value {
                    ty,
                    value,
                    types: types.clone(),
                }
            }
            "behavior.slot_binding" => match text_property(node, "behavior.binding_kind") {
                Some("resource") => {
                    let expected = text_property(node, "behavior.resource_kind")
                        .ok_or("资源参数缺少已授权类型约束")?;
                    SlotEditorKind::Resource(
                        read.assets
                            .iter()
                            .filter(|a| kind_key(&a.kind) == Some(expected))
                            .map(|a| {
                                (
                                    format!("{} · {}", a.display_name, a.relative_path.as_str()),
                                    resource_value(a),
                                )
                            })
                            .collect(),
                    )
                }
                Some("local") | Some("local_target") => {
                    let expected = text_property(node, "behavior.object_kind")
                        .ok_or("局部参数缺少宿主对象约束")?;
                    SlotEditorKind::Local(
                        read.nodes
                            .iter()
                            .filter(|candidate| match expected {
                                "ui_widget" => candidate.kind.as_str() == "ui.widget.layout",
                                "entity" => matches!(
                                    candidate.kind.as_str(),
                                    "scene.entity" | "prefab.entity"
                                ),
                                "animator" => matches!(
                                    candidate.kind.as_str(),
                                    "scene.component.animator" | "prefab.component.animator"
                                ),
                                "audio_source" => matches!(
                                    candidate.kind.as_str(),
                                    "scene.component.audio_source"
                                        | "prefab.component.audio_source"
                                ),
                                "component" => {
                                    candidate.kind.as_str().starts_with("scene.component.")
                                        || candidate.kind.as_str().starts_with("prefab.component.")
                                }
                                "effect_anchor" => candidate.kind.as_str() == "effect.anchor",
                                "effect_emitter" => candidate.kind.as_str() == "effect.emitter",
                                "effect_sound" => candidate.kind.as_str() == "effect.sound",
                                _ => false,
                            })
                            .map(|candidate| (candidate.label.clone(), candidate.reference.clone()))
                            .collect(),
                    )
                }
                _ => return Err("实例参数缺少绑定类别".into()),
            },
            _ => continue,
        };
        result.push(SlotEntry {
            target: node.reference.clone(),
            label: node.label.clone(),
            editor,
        });
    }
    Ok(result)
}
impl CellEditor {
    pub(super) fn current_behavior_owner_context(&self) -> Option<BehaviorSourceContext> {
        if let Some(context) = self.behavior_reuse.owner_context.as_ref()
            && self
                .behavior_read_epoch(
                    context.project,
                    context.asset,
                    context.project_revision,
                    self.behavior_reuse.session_generation,
                    context.edit_cursor,
                )
                .ok()
                == Some(true)
        {
            return Some(context.clone());
        }
        self.project_controller.behavior_source_context()
    }
    pub(super) fn has_slot_projection_for(
        &self,
        context: &BehaviorSourceContext,
    ) -> Result<bool, String> {
        let Some(read) = self.behavior_reuse.slot_projection.as_ref() else {
            return Ok(false);
        };
        if read.lease.project != context.project
            || read.lease.asset != context.asset
            || read.lease.revision != context.project_revision
            || read.lease.edit_cursor != context.edit_cursor
            || read.document_revision != Some(context.document_revision)
        {
            return Ok(false);
        }
        self.behavior_read_epoch(
            read.lease.project,
            read.lease.asset,
            read.lease.revision,
            read.lease.session,
            read.lease.edit_cursor,
        )
        .map_err(|e| e.to_string())
    }
    pub(super) fn start_behavior_slots_read(&mut self) -> Result<(), String> {
        if self.behavior_reuse.slot_tasks.is_pending() {
            return Err("参数读取正在执行".into());
        }
        let (project, asset, revision) = self
            .project_controller
            .behavior_source_owner()
            .ok_or("没有可读取的作者宿主")?;
        let (session, current, generation) = self.behavior_read_source()?;
        if current != revision {
            return Err("作者来源版本已变化".into());
        }
        self.behavior_reuse.slot_sequence = self
            .behavior_reuse
            .slot_sequence
            .checked_add(1)
            .ok_or("参数读取代际耗尽")?;
        let lease = SlotLease {
            project,
            asset,
            revision,
            session: generation,
            sequence: self.behavior_reuse.slot_sequence,
            document_revision: None,
            edit_cursor: read_cursor(session.as_ref())?,
        };
        let mut query = cell_project::ProjectDomainQuery::new(asset);
        query.query.limit = Some(256);
        self.behavior_reuse.slot_completion = None;
        self.behavior_reuse.slot_retry = None;
        self.behavior_reuse.slot_lease = None;
        self.retire_behavior_slot_view("正在读取实例参数…");
        self.behavior_reuse.slot_status = "正在读取实例参数和真实局部目标…".into();
        self.behavior_reuse.slot_read = Some(SlotRead {
            lease,
            session,
            phase: SlotPhase::Nodes(query),
            nodes: vec![],
            assets: vec![],
            document_revision: None,
            pages: 0,
            bytes: 0,
            retries: 0,
        });
        self.dispatch_slot_read()
    }
    fn dispatch_slot_read(&self) -> Result<(), String> {
        let read = self
            .behavior_reuse
            .slot_read
            .as_ref()
            .ok_or("参数读取已取消")?;
        let session = read.session.clone();
        let lease = read.lease.clone();
        let phase = read.phase.clone();
        self.behavior_reuse
            .slot_tasks
            .dispatch(move || async move {
                let result = match phase {
                    SlotPhase::Nodes(query) => session
                        .query_domain(query)
                        .await
                        .map(|view| SlotReply::Nodes(Box::new(view))),
                    SlotPhase::Assets(query) => {
                        session.query_assets(query).await.map(SlotReply::Assets)
                    }
                };
                (lease, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn slot_lease_current(&self, lease: &SlotLease) -> bool {
        self.behavior_read_epoch(
            lease.project,
            lease.asset,
            lease.revision,
            lease.session,
            lease.edit_cursor,
        )
        .unwrap_or(false)
            && lease.document_revision.is_none_or(|revision| {
                self.behavior_reuse
                    .owner_context
                    .as_ref()
                    .is_some_and(|context| context.document_revision == revision)
            })
    }
    pub(super) fn poll_behavior_slots(&mut self) {
        if let Some((at, dispatch)) = self.behavior_reuse.slot_retry {
            if web_time::Instant::now() < at {
                return;
            }
            self.behavior_reuse.slot_retry = None;
            if dispatch {
                if let Err(error) = self.dispatch_slot_read() {
                    self.behavior_reuse.slot_status = error;
                    self.behavior_reuse.slot_read = None;
                }
                return;
            }
        }
        let event = if let Some(reply) = self.behavior_reuse.slot_completion.take() {
            Some(Ok(reply))
        } else {
            self.behavior_reuse.slot_tasks.poll()
        };
        let Some(event) = event else {
            return;
        };
        let result = (|| -> Result<(), String> {
            let (lease, reply) = event.map_err(|e| e.to_string())?;
            if self
                .behavior_reuse
                .slot_read
                .as_ref()
                .is_none_or(|read| read.lease != lease)
            {
                return Ok(());
            }

            match self.behavior_read_epoch(
                lease.project,
                lease.asset,
                lease.revision,
                lease.session,
                lease.edit_cursor,
            ) {
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    if let Some(read) = self
                        .behavior_reuse
                        .slot_read
                        .as_mut()
                        .filter(|read| read.lease == lease && read.retries < 8)
                    {
                        read.retries += 1;
                        self.behavior_reuse.slot_retry = Some((read_retry_at(read.retries), false));
                        self.behavior_reuse.slot_completion = Some((lease, reply));
                        return Ok(());
                    }
                    return Err(error.to_string());
                }
                Err(error) => return Err(error.to_string()),
                Ok(false) => return Err("实例参数来源已过期".into()),
                Ok(true) => {}
            }
            if self
                .behavior_reuse
                .slot_read
                .as_ref()
                .is_none_or(|r| r.lease != lease)
                || self
                    .behavior_reuse
                    .slot_read
                    .as_ref()
                    .is_none_or(|r| r.lease != lease)
            {
                return Err("实例参数来源已过期".into());
            }
            if let Err(error) = &reply
                && error.code() == cell_project::ProjectSessionErrorCode::Busy
            {
                let read = self.behavior_reuse.slot_read.as_mut().unwrap();
                if read.retries < 8 {
                    read.retries += 1;
                    self.behavior_reuse.slot_retry = Some((read_retry_at(read.retries), true));
                    return Ok(());
                }
            }
            let reply = reply.map_err(|e| e.to_string())?;
            let read = self.behavior_reuse.slot_read.as_mut().unwrap();
            read.retries = 0;
            read.pages += 1;
            if read.pages > 32 {
                return Err("参数读取超过 32 页预算".into());
            }
            match reply {
                SlotReply::Nodes(view) => {
                    let view = *view;
                    if view.project != lease.project
                        || view.asset != lease.asset
                        || view.project_revision != lease.revision
                        || read
                            .document_revision
                            .is_some_and(|rev| rev != view.document_revision)
                    {
                        return Err("参数查询身份或版本不一致".into());
                    }
                    read.document_revision = Some(view.document_revision);
                    read.bytes += serde_json::to_vec(&view.snapshot)
                        .map_err(|e| e.to_string())?
                        .len();
                    read.nodes.extend(view.snapshot.nodes);
                    if read.nodes.len() > 4096 || read.bytes > 4 * 1024 * 1024 {
                        return Err("实例参数查询超过 4096 项 / 4 MiB 预算".into());
                    }
                    if let Some(cursor) = view.snapshot.next_cursor {
                        let SlotPhase::Nodes(query) = &mut read.phase else {
                            return Err("参数读取阶段错误".into());
                        };
                        query.query.cursor = Some(cursor);
                        return self.dispatch_slot_read();
                    }
                    let mut query = cell_project::ProjectAssetQuery::new(lease.project);
                    query.expected_revision = Some(lease.revision);
                    query.limit = 128;
                    read.phase = SlotPhase::Assets(query);
                    return self.dispatch_slot_read();
                }
                SlotReply::Assets(page) => {
                    if page.project != lease.project || page.project_revision != lease.revision {
                        return Err("参数资源目录版本已变化".into());
                    }
                    read.bytes += page
                        .assets
                        .iter()
                        .map(|a| a.display_name.len() + a.relative_path.as_str().len() + 128)
                        .sum::<usize>();
                    read.assets.extend(page.assets);
                    if read.assets.len() > 1024 || read.bytes > 4 * 1024 * 1024 {
                        return Err("参数资源选项超过 1024 项 / 4 MiB 预算".into());
                    }
                    if let Some(cursor) = page.next_cursor {
                        let SlotPhase::Assets(query) = &mut read.phase else {
                            return Err("资源读取阶段错误".into());
                        };
                        query.cursor = Some(cursor);
                        return self.dispatch_slot_read();
                    }
                }
            }
            let read = self.behavior_reuse.slot_read.take().unwrap();
            let attachment = read
                .nodes
                .iter()
                .find(|n| n.kind.as_str() == "behavior.attachment")
                .map(|n| n.reference.clone());
            let target = attachment
                .clone()
                .or_else(|| {
                    read.nodes
                        .iter()
                        .find(|n| n.kind.as_str() == "behavior.owner")
                        .map(|n| n.reference.clone())
                })
                .ok_or("宿主未提供行为来源；请先为当前资源配置行为声明")?;
            self.behavior_reuse.owner_context = Some(BehaviorSourceContext {
                project: lease.project,
                asset: lease.asset,
                project_revision: lease.revision,
                document_revision: read.document_revision.ok_or("作者修订缺失")?,
                target,
                attachment_target: attachment,
                edit_cursor: lease.edit_cursor,
            });
            self.behavior_reuse.shared_library = read
                .nodes
                .iter()
                .find(|n| n.kind.as_str() == "behavior.attachment")
                .and_then(|node| property(node, "behavior.attachment_record"))
                .and_then(|record| raw(record, 0).ok())
                .and_then(|record| {
                    record
                        .get("source")
                        .and_then(|source| source.get("resource"))
                        .cloned()
                })
                .and_then(|resource| serde_json::from_value(resource).ok());
            let entries = entries(&read)?;
            let count = entries.len();
            let (root, slot) = SlotInspector::new(entries, &self.declarative.theme())?;
            self.mount_behavior_slot_root(root)?;
            self.behavior_reuse.slot_ui = Some(slot);
            self.behavior_reuse.slot_lease = Some(SlotLease {
                document_revision: read.document_revision,
                ..lease
            });
            self.behavior_reuse.source_parameter_asset = None;
            self.behavior_reuse.source_parameters.clear();
            self.behavior_reuse.slot_projection = Some(read);
            self.behavior_reuse.slot_status =
                format!("已读取 {count} 个实例参数；确认只修改宿主槽。共享代码仍在蓝图库中。");
            self.sync_behavior_slots();
            Ok(())
        })();
        if let Err(error) = result {
            self.behavior_reuse.slot_read = None;
            self.behavior_reuse.slot_completion = None;
            self.behavior_reuse.slot_retry = None;
            self.behavior_reuse.slot_lease = None;
            self.behavior_reuse.slot_ui = None;
            self.retire_behavior_slot_view(&error);
            self.behavior_reuse.slot_status = error.clone();
            self.behavior_reuse.library_status = error;
            self.sync_behavior_form();
        }
    }
    fn mount_behavior_slot_root(&mut self, root: eui::WidgetRef) -> Result<(), String> {
        let panel = self
            .behavior_reuse
            .form
            .as_ref()
            .map(|f| f.slot_panel())
            .or_else(|| {
                self.behavior_reuse
                    .source_view
                    .as_ref()
                    .map(|v| v.slot_panel())
            })
            .ok_or("参数表单已关闭")?;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(panel, |w| {
                let panel = w.as_any_mut().downcast_mut::<eui::OverlayPanel>().unwrap();
                let old = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                panel
                    .add_child(root, eui::OverlaySlot::default())
                    .expect("slot inspector layout");
            });
        Ok(())
    }
    pub(super) fn sync_behavior_slots(&mut self) {
        if !self.blueprint_declaration_visible("behavior-reuse") {
            return;
        }
        let enabled = !self.behavior_reuse.library_tasks.is_pending()
            && !self.behavior_reuse.slot_tasks.is_pending()
            && self
                .behavior_reuse
                .slot_lease
                .as_ref()
                .is_some_and(|lease| self.slot_lease_current(lease))
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        if let Some(slot) = &self.behavior_reuse.slot_ui {
            slot.sync(
                &mut self.declarative,
                enabled,
                &self.behavior_reuse.slot_status,
            );
        }
    }
    pub(super) fn handle_behavior_slot_action(&mut self, action: &UiAction) -> bool {
        let Some(lease) = self.behavior_reuse.slot_lease.clone() else {
            return false;
        };
        if !self.slot_lease_current(&lease)
            || self.project_controller.has_pending_operation()
            || (!self.project_controller.can_modify_project()
                && !self
                    .behavior_reuse
                    .slot_ui
                    .as_ref()
                    .is_some_and(|slot| slot.is_navigation(action)))
        {
            return false;
        }
        let Some(slot) = self.behavior_reuse.slot_ui.as_mut() else {
            return false;
        };
        match slot.action(action) {
            Ok(None) => false,
            Err(error) => {
                self.behavior_reuse.slot_status = error;
                self.sync_behavior_slots();
                true
            }
            Ok(Some(None)) => {
                if let Some(root) = self
                    .behavior_reuse
                    .slot_ui
                    .as_mut()
                    .and_then(|slot| slot.take_rebuild(&self.declarative.theme()))
                    && let Err(error) = self.mount_behavior_slot_root(root)
                {
                    self.behavior_reuse.slot_status = error;
                }
                self.sync_behavior_slots();
                true
            }
            Ok(Some(Some(intent))) => {
                if self
                    .behavior_reuse
                    .slot_ui
                    .as_ref()
                    .is_some_and(|slot| slot.has_composition(self.declarative.runtime().scene()))
                {
                    self.behavior_reuse.slot_status = "请先结束输入法组合再确认参数".into();
                    self.sync_behavior_slots();
                    return true;
                }
                if self.behavior_reuse.source_parameter_asset.is_some() {
                    if intent.operation.as_str() == "behavior.slot_initial_remove" {
                        self.behavior_reuse.source_parameters.remove(&intent.target);
                    } else {
                        self.behavior_reuse
                            .source_parameters
                            .insert(intent.target.clone(), intent);
                    }
                    if let Some(slot) = self.behavior_reuse.slot_ui.as_mut() {
                        slot.accept_staged_candidate();
                    }
                    self.behavior_reuse.slot_status =
                        "参数已暂存。点击「应用来源与参数」才会提交一次作品事务。".into();
                    self.sync_behavior_slots();
                    return true;
                }
                let Some(context) = self.current_behavior_owner_context() else {
                    return true;
                };
                let request = cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                };
                let outcome = self
                    .project_controller
                    .apply_behavior_slot_request(context, request);
                self.behavior_reuse.slot_status = outcome.status.clone();
                self.apply_project_outcome(outcome);
                self.sync_behavior_slots();
                true
            }
        }
    }
}

pub(super) fn read_cursor(
    session: &dyn cell_project::ProjectSessionPort,
) -> Result<Option<cell_project::ProjectEditCursor>, String> {
    session.author_cursor().map_err(|e| e.to_string())
}

impl CellEditor {
    pub(super) fn start_source_parameters_read(&mut self) -> Result<(), String> {
        if self.behavior_reuse.library_tasks.is_pending() {
            return Err("来源查询尚未结束，请稍后重新选择".into());
        }
        let projection = self
            .behavior_reuse
            .slot_projection
            .as_ref()
            .ok_or("请先读取当前宿主实例参数与局部目标")?;
        if !self.slot_lease_current(&projection.lease) {
            return Err("宿主参数已过期，请重新读取".into());
        }
        let choice = self
            .behavior_reuse
            .library_selected
            .and_then(|i| self.behavior_reuse.library_choices.get(i))
            .ok_or("请选择已授权蓝图库")?;
        let asset = choice.asset;
        let context = self.current_behavior_owner_context().ok_or("宿主已退休")?;
        let (session, revision, generation) = self.behavior_read_source()?;
        if revision != context.project_revision {
            return Err("宿主版本已变化".into());
        }
        self.behavior_reuse.library_sequence = self
            .behavior_reuse
            .library_sequence
            .checked_add(1)
            .ok_or("来源代际耗尽")?;
        let lease = LibraryLease {
            context,
            session: generation,
            sequence: self.behavior_reuse.library_sequence,
        };
        let mut query = cell_project::ProjectDomainQuery::new(asset);
        query.query.limit = Some(128);
        self.behavior_reuse.library_completion = None;
        self.behavior_reuse.library_read = Some(LibraryRead {
            lease,
            session,
            phase: LibraryPhase::Parameters { asset, query },
            assets: Default::default(),
            choices: vec![],
            pages: 0,
            bytes: 0,
            retries: 0,
            nodes: vec![],
        });
        self.behavior_reuse.library_status =
            "正在读取所选库的类型与参数声明；不会修改作品。".into();
        self.dispatch_library_read()
    }
    pub(super) fn install_source_parameters(
        &mut self,
        asset: db::AssetId,
        nodes: Vec<SemanticNode>,
    ) -> Result<(), String> {
        let mut projection = self
            .behavior_reuse
            .slot_projection
            .clone()
            .ok_or("宿主局部目标已退休")?;
        if !self.slot_lease_current(&projection.lease) {
            return Err("宿主局部目标已过期".into());
        }
        projection.nodes.retain(|node| {
            node.kind.as_str().starts_with("ui.")
                || node.kind.as_str().starts_with("scene.")
                || node.kind.as_str().starts_with("prefab.")
                || node.kind.as_str().starts_with("effect.")
        });
        for mut node in nodes {
            match node.kind.as_str() {
                "blueprint.definition" => {
                    node.kind = key("behavior.attachment");
                    projection.nodes.push(node);
                }
                "blueprint.variable" => {
                    node.kind = key("behavior.slot_variable");
                    let value = node
                        .properties
                        .get(&key("behavior.default"))
                        .cloned()
                        .ok_or("变量默认值没有完整读取")?;
                    node.properties.insert(key("behavior.value"), value);
                    projection.nodes.push(node);
                }
                "blueprint.binding" => {
                    node.kind = key("behavior.slot_binding");
                    if let Some(SemanticValue::Object(requirement)) =
                        property(&node, "behavior.requirement").cloned()
                    {
                        for source in [
                            "behavior.kind",
                            "behavior.object_kind",
                            "behavior.resource_kind",
                        ] {
                            if let Some(value) = requirement.get(&key(source)) {
                                node.properties.insert(
                                    key(if source == "behavior.kind" {
                                        "behavior.binding_kind"
                                    } else {
                                        source
                                    }),
                                    cell_semantics::SemanticProperty {
                                        value: value.clone(),
                                        mutable: false,
                                        sensitive: false,
                                    },
                                );
                            }
                        }
                    }
                    projection.nodes.push(node);
                }
                _ => {}
            }
        }
        let entries = entries(&projection)?;
        let count = entries.len();
        let (root, mut slot) = SlotInspector::new(entries, &self.declarative.theme())?;
        slot.set_staging(true);
        self.mount_behavior_slot_root(root)?;
        self.behavior_reuse.slot_ui = Some(slot);
        self.behavior_reuse.source_parameter_asset = Some(asset);
        self.behavior_reuse.source_parameters.clear();
        self.behavior_reuse.slot_status = format!(
            "所选蓝图库有 {count} 个参数。逐项暂存后，点击「应用来源与参数」一次提交；不同来源会替换原实例槽配置。"
        );
        self.sync_behavior_slots();
        Ok(())
    }
}

impl CellEditor {
    pub(super) fn behavior_read_source(
        &self,
    ) -> Result<
        (
            cell_project::ProjectSessionHandle,
            cell_project::ProjectRevision,
            u64,
        ),
        String,
    > {
        self.project_controller
            .behavior_author_source()
            .map_err(|e| e.to_string())
    }
    pub(super) fn behavior_read_epoch(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        revision: cell_project::ProjectRevision,
        generation: u64,
        cursor: Option<cell_project::ProjectEditCursor>,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        if self.project_controller.current_project_id() != Some(project)
            || self
                .project_controller
                .active_document()
                .is_none_or(|(id, _)| id != asset)
            || self.project_controller.application_session_generation() != generation
        {
            return Ok(false);
        }
        let (session, current, generation_now) =
            self.project_controller.behavior_author_source()?;
        if session.manifest().project_id != project
            || current != revision
            || generation_now != generation
        {
            return Ok(false);
        }
        let current = session.author_cursor()?;
        Ok(current == cursor)
    }
}

impl CellEditor {
    pub(super) fn retire_behavior_slot_view(&mut self, message: &str) {
        self.behavior_reuse.slot_ui = None;
        let _ = self.mount_behavior_slot_root(Box::new(eui::Label::new(message)));
    }
}
