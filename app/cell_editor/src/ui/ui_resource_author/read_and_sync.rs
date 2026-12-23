//! UI 资源编辑面板的打开挂载、异步快照读取轮询与表单视图同步。

use super::*;

impl CellEditor {
    pub(in super::super) fn open_ui_resource_author(&mut self) -> Result<(), String> {
        if self.ui_resource_author.opened
            && self
                .ui_resource_author
                .has_unconfirmed_draft(self.declarative.runtime().scene())
        {
            return Err("请先确认或取消资源组合草稿".into());
        }
        self.ui_resource_author.opened = true;
        self.refresh_ui_resource_author()
    }
    pub(super) fn resource_context_current(&self, context: UiResourceAuthorContext) -> bool {
        self.resource_context_qualification(context)
            .unwrap_or(false)
    }
    pub(super) fn resource_context_qualification(
        &self,
        context: UiResourceAuthorContext,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        let current = self.project_controller.ui_resource_author_context_result();
        #[cfg(test)]
        RESOURCE_GUARD_DIAGNOSTIC_STATE.with(|previous| {
            let state=(current != Ok(Some(context))).then(|| format!("expected={context:?} result={current:?} verified={:?} read={} submitted={} pending={} publication={} author_pending={}",
                self.ui_resource_author.verified,self.ui_resource_author.read.is_some(),self.ui_resource_author.submitted.is_some(),
                self.project_controller.has_pending_operation(),self.project_controller.has_pending_publication(),self.project_controller.has_pending_author_operation()));
            let changed=previous.borrow().as_ref()!=state.as_ref();
            if changed {
                if let Some(state)=&state { eprintln!("UI_RESOURCE_GUARD {state}"); }
                *previous.borrow_mut()=state;
            }
        });
        current.map(|actual| actual == Some(context))
    }

    pub(super) fn mount_ui_resource_form(&mut self) -> Result<(), String> {
        let mut template = TEMPLATE
            .with(|p| p.instantiate(&WidgetFactoryRegistry::new(), &self.declarative.theme()))
            .map_err(|e| e.to_string())?;
        let root = template.take_root();
        self.replace_resource_panel(self.ids.ui_resource_author_panel, root)?;
        self.ui_resource_author.template = Some(template);
        self.ui_resource_author.properties = None;
        Ok(())
    }
    pub(super) fn replace_resource_panel(
        &mut self,
        id: WidgetId,
        root: eui::WidgetRef,
    ) -> Result<(), String> {
        let mut result = Err("资源面板已退休".into());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                let Some(panel) = w.as_any_mut().downcast_mut::<eui::OverlayPanel>() else {
                    return;
                };
                let old = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(root, eui::OverlaySlot::default())
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            });
        result
    }
    pub(super) fn reconcile_ui_resource_submission(&mut self) -> bool {
        let Some(submitted) = self.ui_resource_author.submitted.as_ref() else {
            return true;
        };
        let resolution = self.project_controller.ui_resource_submission_resolution(
            submitted.context,
            &submitted.request,
            &submitted.session,
        );
        match resolution {
            None => false,
            Some(Err(error)) => {
                self.ui_resource_author.submitted.as_mut().unwrap().unknown = true;
                self.ui_resource_author.status =
                    format!("Submitted resource result is unresolved; do not retry: {error}");
                false
            }
            Some(Ok(false)) => {
                self.ui_resource_author.submitted = None;
                self.ui_resource_author.status =
                    "Resource command rejected; the original draft is retained".into();
                true
            }
            Some(Ok(true)) => {
                let submitted = self.ui_resource_author.submitted.take().unwrap();
                if self.ui_resource_author.context == Some(submitted.context) {
                    self.ui_resource_author.dirty = false;
                    self.ui_resource_author.properties = None;
                    self.ui_resource_author.context = None;
                    self.ui_resource_author.verified = None;
                    self.ui_resource_author.read = None;
                    if let Err(error) = self.mount_ui_resource_form() {
                        self.ui_resource_author.status = error;
                    }
                }
                true
            }
        }
    }
    pub(super) fn refresh_ui_resource_author(&mut self) -> Result<(), String> {
        if !self.reconcile_ui_resource_submission() {
            self.sync_ui_resource_form();
            return Ok(());
        }
        let context = self
            .project_controller
            .ui_resource_author_context()
            .ok_or("请先打开界面并选择容器或资源实例")?;
        let session = self.project_controller.ui_resource_author_source(context)?;
        let revision = context.project_revision;
        self.ui_resource_author.context = Some(context);
        self.ui_resource_author.verified = None;
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.read = None;
        self.ui_resource_author.resources.clear();
        self.ui_resource_author.exports.clear();
        self.ui_resource_author.child_slots.clear();
        self.ui_resource_author.parents.clear();
        self.ui_resource_author.contents.clear();
        self.ui_resource_author.local_slots.clear();
        self.mount_ui_resource_form()?;
        let doc = self
            .project_controller
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .ok_or("UI 作者文档未就绪")?;
        if doc.nodes.len() > 4096 || doc.public_slots.len() > 1024 {
            return Err("资源组合面板的作者选择超过预算；可通过正式分页命令操作".into());
        }
        let ancestors = ancestor_ids(doc, context.node);
        let registry = WidgetFactoryRegistry::new();
        self.ui_resource_author.parents = doc
            .nodes
            .values()
            .filter(|n| {
                n.resource_instance.is_none()
                    && doc.default_slot(n.id, &registry).is_ok()
                    && registry.descriptor(&n.tag).is_some_and(|d| {
                        !matches!(
                            d.child_policy,
                            eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
                        ) || n.children.is_empty()
                    })
            })
            .map(|n| (n.id, n.name.clone()))
            .collect();
        self.ui_resource_author.contents = doc
            .nodes
            .values()
            .filter(|n| n.id != doc.root && n.id != context.node && !ancestors.contains(&n.id))
            .map(|n| (n.id, n.name.clone()))
            .collect();
        self.ui_resource_author.local_slots = doc.public_slots.values().cloned().collect();
        if self.ui_resource_author.parents.len() > 4096
            || self.ui_resource_author.contents.len() > 4096
        {
            return Err("UI 容器与内容选择超过预算".into());
        }
        self.ui_resource_author.context = Some(context);
        self.ui_resource_author.verified = None;
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.resource = None;
        self.ui_resource_author.parent = self
            .ui_resource_author
            .parents
            .iter()
            .position(|p| p.0 == context.node)
            .or_else(|| (!self.ui_resource_author.parents.is_empty()).then_some(0));
        self.ui_resource_author.content = None;
        self.ui_resource_author.child_slot = None;
        self.ui_resource_author.local_slot = None;
        self.ui_resource_author.exports.clear();
        self.ui_resource_author.child_slots.clear();
        self.ui_resource_author.resources.clear();
        self.ui_resource_author.name = "Component".into();
        self.ui_resource_author.slot_name = "Content".into();
        self.ui_resource_author.row = "0".into();
        self.ui_resource_author.column = "0".into();
        self.ui_resource_author.dock_size = "160".into();
        self.ui_resource_author.dock = 4;
        self.ui_resource_author.sequence = self
            .ui_resource_author
            .sequence
            .checked_add(1)
            .ok_or("资源读取代际已耗尽")?;
        let mut query = ProjectAssetQuery::new(context.project);
        query.expected_revision = Some(revision);
        query.kinds = vec![db::AssetKind::Custom("ui".into())];
        query.limit = 128;
        self.ui_resource_author.read = Some(Read {
            context,
            session,
            sequence: self.ui_resource_author.sequence,
            phase: Phase::Assets(query),
            resources: vec![],
            pages: 0,
            bytes: 0,
            retries: 0,
            started: web_time::Instant::now(),
            retry_after: web_time::Instant::now(),
        });
        self.ui_resource_author.status = "正在读取授权 UI 资源与公开接口…".into();
        self.sync_ui_resource_form();
        self.dispatch_ui_resource_read()
    }
    pub(super) fn dispatch_ui_resource_read(&mut self) -> Result<(), String> {
        let r = self
            .ui_resource_author
            .read
            .as_ref()
            .ok_or("资源读取已取消")?;
        if r.started.elapsed() >= std::time::Duration::from_secs(30) {
            self.ui_resource_author.read = None;
            return Err("资源读取等待超过 30 秒，请刷新".into());
        }
        if web_time::Instant::now() < r.retry_after {
            return Ok(());
        }
        let context = r.context;
        let sequence = r.sequence;
        let phase = r.phase.clone();
        let session = r.session.clone();
        let dispatched = self.ui_resource_author.tasks.dispatch(move || async move {
            let result = match phase {
                Phase::Assets(q) => session.query_assets(q).await.map(Reply::Assets),
                Phase::Contract(q) => session
                    .query_domain(q)
                    .await
                    .map(|view| Reply::Contract(Box::new(view))),
            };
            (context, sequence, result)
        });
        if let Err(error) = dispatched {
            self.ui_resource_author.read = None;
            return Err(error.to_string());
        }
        Ok(())
    }
    pub(in super::super) fn poll_ui_resource_author(&mut self) {
        if !self.ui_resource_author.opened {
            return;
        }
        if !self.reconcile_ui_resource_submission() {
            self.sync_ui_resource_form();
            return;
        }
        let current = match self.project_controller.ui_resource_author_context_result() {
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => return,
            Ok(current) => current,
            Err(_) => None,
        };
        if self
            .ui_resource_author
            .context
            .is_some_and(|context| current != Some(context))
        {
            if self
                .ui_resource_author
                .has_unconfirmed_draft(self.declarative.runtime().scene())
            {
                self.ui_resource_author.read = None;
                self.ui_resource_author.status =
                    "Resource source changed; confirm or cancel the retained draft explicitly"
                        .into();
                self.sync_ui_resource_form();
                return;
            }
            self.ui_resource_author.read = None;
            self.ui_resource_author.context = None;
            self.ui_resource_author.dirty = false;
            self.ui_resource_author.properties = None;
            if current.is_some() {
                if let Err(error) = self.refresh_ui_resource_author() {
                    self.ui_resource_author.status = error;
                }
            } else {
                self.ui_resource_author.status = "原 UI 作者来源已退休；请打开界面并刷新".into();
                let _ = self.mount_ui_resource_form();
            }
        }
        if self.ui_resource_author.context.is_none()
            && self.ui_resource_author.read.is_none()
            && !self.project_controller.has_pending_author_operation()
            && current.is_some()
            && let Err(error) = self.refresh_ui_resource_author()
        {
            self.ui_resource_author.status = error;
        }
        if self.ui_resource_author.read.is_some()
            && !self.ui_resource_author.tasks.is_pending()
            && let Err(error) = self.dispatch_ui_resource_read()
        {
            self.ui_resource_author.status = error;
        }
        if let Some(task) = self.ui_resource_author.tasks.poll() {
            let Ok((context, sequence, result)) = task else {
                self.ui_resource_author.read = None;
                self.ui_resource_author.status = "资源读取任务失败，请刷新".into();
                return;
            };
            if current != Some(context)
                || self
                    .ui_resource_author
                    .read
                    .as_ref()
                    .is_none_or(|r| r.context != context || r.sequence != sequence)
            {
                return;
            }
            let result = self.consume_ui_resource_read(result);
            if let Err(error) = result {
                self.ui_resource_author.read = None;
                self.ui_resource_author.verified = None;
                self.ui_resource_author.resources.clear();
                self.ui_resource_author.exports.clear();
                self.ui_resource_author.child_slots.clear();
                self.ui_resource_author.properties = None;
                if let Some(id) = self.ui_resource_author.id("resource-properties") {
                    let _ = self.replace_resource_panel(id, Box::new(Label::new(error.clone())));
                }
                self.ui_resource_author.status = error;
            }
        }
        self.sync_ui_resource_form();
    }
    pub(super) fn consume_ui_resource_read(
        &mut self,
        result: Result<Reply, cell_project::ProjectSessionPortError>,
    ) -> Result<(), String> {
        let mut read = self
            .ui_resource_author
            .read
            .take()
            .ok_or("资源读取已退休")?;
        let reply = match result {
            Ok(v) => {
                read.retries = 0;
                v
            }
            Err(e)
                if e.code() == cell_project::ProjectSessionErrorCode::Busy
                    && read.retries < 64
                    && read.started.elapsed() < std::time::Duration::from_secs(30) =>
            {
                read.retries += 1;
                read.retry_after = web_time::Instant::now()
                    + std::time::Duration::from_millis(
                        (10u64 << u32::from(read.retries.min(6))).min(500),
                    );
                self.ui_resource_author.read = Some(read);
                // Keep the immutable source lease and yield to the next UI
                // frame, so an ordinary background reader can release its lock.
                return Ok(());
            }
            Err(e) => {
                return Err(format!(
                    "资源读取失败（Busy 重试 {} 次，已等待 {:.1} 秒）：{e}",
                    read.retries,
                    read.started.elapsed().as_secs_f64()
                ));
            }
        };
        if read
            .session
            .author_cursor()
            .map_err(|error| error.to_string())?
            != read.context.edit_cursor
        {
            return Err("共享来源读取后作者会话已变化，请刷新".into());
        }
        match reply {
            Reply::Assets(page) => {
                if page.project != read.context.project
                    || page.project_revision != read.context.project_revision
                {
                    return Err("资源列表版本已变化".into());
                }
                read.pages += 1;
                read.bytes += serde_json::to_vec(&page).map_err(|e| e.to_string())?.len();
                if read.pages > 16
                    || read.bytes > 2 * 1024 * 1024
                    || read.resources.len() + page.assets.len() > 2048
                {
                    return Err("授权 UI 资源列表超过预算".into());
                }
                for asset in page.assets {
                    if asset.asset != read.context.asset
                        && !read.resources.iter().any(|r| r.asset == asset.asset)
                    {
                        read.resources.push(asset);
                    }
                }
                if let Some(cursor) = page.next_cursor {
                    let Phase::Assets(mut q) = read.phase else {
                        return Err("资源分页阶段无效".into());
                    };
                    q.cursor = Some(cursor);
                    read.phase = Phase::Assets(q);
                } else {
                    let mut q = ProjectDomainQuery::new(read.context.asset);
                    q.query.scope = Some(UiProjectAdapter::widget_reference(
                        read.context.asset,
                        read.context.node,
                    ));
                    q.query.limit = Some(1);
                    read.phase = Phase::Contract(q);
                }
                self.ui_resource_author.read = Some(read);
                self.dispatch_ui_resource_read()
            }
            Reply::Contract(view) => {
                let view = *view;
                if view.project != read.context.project
                    || view.asset != read.context.asset
                    || view.project_revision != read.context.project_revision
                    || view.document_revision != read.context.document_revision
                    || view.snapshot.next_cursor.is_some()
                {
                    return Err("UI 资源接口的完整作者来源已变化".into());
                }
                let node = view
                    .snapshot
                    .nodes
                    .iter()
                    .find(|n| {
                        n.reference
                            == UiProjectAdapter::widget_reference(
                                read.context.asset,
                                read.context.node,
                            )
                    })
                    .ok_or("UI 资源接口缺少原完整节点，请刷新")?;
                let contract = node
                    .properties
                    .get(&key("ui.resource_contract"))
                    .map(|p| &p.value);
                if node.properties.contains_key(&key("ui.resource_instance")) && contract.is_none()
                {
                    return Err("UI 资源实例缺少实际公开接口，请刷新".into());
                }
                let (exports, child_slots) = resource_contract(contract)?;
                self.ui_resource_author.resources = read.resources;
                self.ui_resource_author.exports = exports;
                self.ui_resource_author.child_slots = child_slots;
                self.install_ui_constructor_form()?;
                self.ui_resource_author.verified = Some(read.context);
                self.ui_resource_author.status =
                    "接口与布局选择已就绪；确认一次提交，取消保留作品状态。".into();
                Ok(())
            }
        }
    }
    pub(super) fn install_ui_constructor_form(&mut self) -> Result<(), String> {
        let Some(ctx) = self.ui_resource_author.context else {
            return Ok(());
        };
        let instance = self
            .project_controller
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .and_then(|d| d.nodes.get(&ctx.node))
            .and_then(|n| n.resource_instance.as_ref());
        let mut entries = Vec::new();
        for (index, record) in self.ui_resource_author.exports.iter().enumerate() {
            if record.signature.kind != blueprint_editor::InterfaceKind::Property
                || record.signature.inputs.len() != 1
            {
                continue;
            }
            let types = SlotTypes::from_public_signature(&record.signature)?;
            let ty = record.signature.inputs[0].data_type;
            let value = if let Some(property) =
                instance.and_then(|i| i.properties.get(&record.signature.qualified.export))
            {
                property.value.clone()
            } else {
                blueprint_editor_frontend::slot_inspector::default_value(&types, ty, 0)?
            };
            entries.push(SlotEntry {
                target: record.reference.clone(),
                label: if record.name.is_empty() {
                    format!("公开属性 {}", index + 1)
                } else {
                    record.name.clone()
                },
                editor: SlotEditorKind::Value { ty, value, types },
            });
        }
        let Some(id) = self.ui_resource_author.id("resource-properties") else {
            return Err("构造属性容器已退休".into());
        };
        if entries.is_empty() {
            self.ui_resource_author.properties = None;
            self.replace_resource_panel(
                id,
                Box::new(Label::new("该资源没有可修改的公开构造属性")),
            )?;
        } else {
            let (root, form) = SlotInspector::new(entries, &self.declarative.theme())?;
            self.replace_resource_panel(id, root)?;
            self.ui_resource_author.properties = Some(form);
        }
        Ok(())
    }
    pub(super) fn sync_ui_resource_form(&mut self) {
        let ready = self.ui_resource_author.context.is_some_and(|c| {
            self.resource_context_current(c) && self.ui_resource_author.verified == Some(c)
        }) && self.ui_resource_author.submitted.is_none()
            && self.ui_resource_author.read.is_none()
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_author_operation();
        for key in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<TextInput>()
                            .unwrap()
                            .set_read_only(!ready);
                    });
            }
        }
        let lists = [
            (
                "resource-choice",
                self.ui_resource_author
                    .resources
                    .iter()
                    .map(|r| r.display_name.clone())
                    .collect::<Vec<_>>(),
                self.ui_resource_author.resource,
            ),
            (
                "resource-parent",
                self.ui_resource_author
                    .parents
                    .iter()
                    .map(|p| p.1.clone())
                    .collect(),
                self.ui_resource_author.parent,
            ),
            (
                "resource-content",
                self.ui_resource_author
                    .contents
                    .iter()
                    .map(|p| p.1.clone())
                    .collect(),
                self.ui_resource_author.content,
            ),
            (
                "resource-local-slot",
                self.ui_resource_author
                    .local_slots
                    .iter()
                    .map(|p| p.name.clone())
                    .collect(),
                self.ui_resource_author.local_slot,
            ),
            (
                "resource-child-slot",
                self.ui_resource_author
                    .child_slots
                    .iter()
                    .map(|p| p.declaration.name.clone())
                    .collect(),
                self.ui_resource_author.child_slot,
            ),
            (
                "resource-dock",
                vec![
                    "左".into(),
                    "右".into(),
                    "上".into(),
                    "下".into(),
                    "铺满剩余区域".into(),
                ],
                Some(self.ui_resource_author.dock),
            ),
        ];
        for (key, labels, selection) in lists {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        let s = w.as_any_mut().downcast_mut::<Select>().unwrap();
                        s.set_option_items(
                            labels
                                .into_iter()
                                .enumerate()
                                .map(|(i, label)| SelectOption::new(i.to_string(), label))
                                .collect(),
                        );
                        s.set_selected(selection);
                        s.set_enabled(ready);
                    });
            }
        }
        let selected_node = self.ui_resource_author.context.and_then(|c| {
            self.project_controller
                .ui_snapshot()
                .and_then(|s| s.document.as_ref())
                .and_then(|d| d.nodes.get(&c.node))
        });
        let is_resource = selected_node.is_some_and(|n| n.resource_instance.is_some());
        let context_name = selected_node.map_or("请选择界面作者节点".into(), |n| {
            format!("当前作者节点：{}", n.name)
        });
        for (key, text) in [
            ("resource-context", context_name),
            ("resource-status", self.ui_resource_author.status.clone()),
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Label>()
                            .unwrap()
                            .set_text(text)
                    });
            }
        }
        for key in [
            "resource-create",
            "resource-rebind",
            "resource-slot-declare",
            "resource-slot-remove",
            "resource-content-attach",
            "resource-content-detach",
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                let enabled = ready
                    && match key {
                        "resource-create" => {
                            self.ui_resource_author.resource.is_some()
                                && self.ui_resource_author.parent.is_some()
                        }
                        "resource-rebind" => {
                            is_resource && self.ui_resource_author.resource.is_some()
                        }
                        "resource-slot-declare" => !is_resource,
                        "resource-slot-remove" => self.ui_resource_author.local_slot.is_some(),
                        "resource-content-attach" => {
                            is_resource
                                && self.ui_resource_author.child_slot.is_some()
                                && self.ui_resource_author.content.is_some()
                        }
                        "resource-content-detach" => {
                            is_resource
                                && self.ui_resource_author.content.is_some()
                                && self.ui_resource_author.parent.is_some()
                        }
                        _ => false,
                    };
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Button>()
                            .unwrap()
                            .set_enabled(enabled)
                    });
            }
        }
        if let Some(p) = &self.ui_resource_author.properties {
            p.sync(
                &mut self.declarative,
                ready,
                &self.ui_resource_author.status,
            );
        }
    }
}
