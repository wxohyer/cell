//! 场景实体选择、变换/材质/预制体编辑、拖放导入、GLB 导入与项目关闭逻辑。

use super::*;

impl ProjectController {
    pub fn scene_selection(&self) -> &scene_editor_frontend::selection::SceneSelection {
        &self.scene.selection
    }

    pub fn scene_selected_entity(&self) -> Option<SceneEntityId> {
        self.active_scene_asset()
            .and(self.scene.selection.primary())
    }

    pub fn scene_selected_entities(&self) -> Vec<SceneEntityId> {
        if self.active_scene_asset().is_some() {
            self.scene.selection.entities().to_vec()
        } else {
            Vec::new()
        }
    }

    pub fn scene_selected_prefab(&self) -> Option<AssetId> {
        self.scene.selected_prefab
    }

    /// Last successful immutable input. If `scene_error` is set this may represent an older
    /// revision or previously opened Scene: retain its picture, but do not edit its properties.
    pub fn set_scene_resource_demand(&mut self, demand: cell_3d::display::ResourceDemand) -> bool {
        if self
            .scene
            .display_demand
            .unwrap_or(cell_3d::display::ResourceDemand::UNLIT)
            == demand
            && (self.scene.pending.is_some()
                || self.scene.refresh_requested
                || self.scene.load_plan.is_some()
                || self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                    snapshot.demand.covers(demand)
                        && (!demand.studio_ibl || snapshot.demand.studio_ibl)
                }))
        {
            return false;
        }
        self.scene.display_demand = Some(demand);
        if self.scene.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.demand.covers(demand) && (!demand.studio_ibl || snapshot.demand.studio_ibl)
        }) {
            // Most preset/tab switches are already covered. Do not even clone the retained
            // author/projection maps just to discover that there is no residency work.
            return true;
        }
        // A display preference is not an author invalidation. A running batch will
        // consume the latest demand on completion; otherwise extend the retained plan.
        if !self.scene.refresh_requested
            && self.scene.pending.is_none()
            && let Some(asset) = self.active_scene_asset()
            && let Some(mut plan) = self
                .scene
                .load_plan
                .take()
                .or_else(|| self.scene.cached_load_plans.get(&asset).cloned())
        {
            match plan.request_demand(demand) {
                Ok(changed) => {
                    if changed {
                        let snapshot = Arc::new(plan.snapshot().clone());
                        self.scene.cached_snapshots.insert(asset, snapshot.clone());
                        self.scene.snapshot = Some(snapshot);
                        self.scene.cached_load_plans.insert(asset, plan.clone());
                    }
                    if !plan.is_complete() {
                        self.scene.load_plan = Some(plan);
                    }
                }
                Err(error) => {
                    self.scene.load_plan = (!plan.is_complete()).then_some(plan);
                    self.scene.loading_notice = Some(error.to_string());
                }
            }
        }
        if self.scene.pending.is_none()
            && self.active_scene_asset().is_some()
            && self.scene.load_plan.is_none()
            && self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                !snapshot.demand.covers(demand)
                    || (demand.studio_ibl && !snapshot.demand.studio_ibl)
            })
        {
            // Keep the retained author picture. The existing scoped read path
            // coalesces this cold demand and validates its source before install.
            self.scene.refresh_requested = true;
        }
        true
    }

    pub fn scene_snapshot(&self) -> Option<&SceneResourceSnapshot> {
        self.scene.snapshot.as_deref()
    }

    pub fn scene_error(&self) -> Option<&str> {
        self.scene.error.as_deref()
    }

    /// Saved project Materials only. UI callers cache this projection per snapshot revision.
    pub fn scene_material_options(
        &self,
    ) -> Result<Vec<(AssetId, String, db::AssetRevisionId)>, String> {
        self.current_scene_snapshot()
            .map_err(|error| error.status)?;
        let catalog = self.current_catalog()?;
        let mut result = Vec::new();
        for asset in catalog
            .assets
            .values()
            .filter(|asset| asset.kind == AssetKind::Material)
        {
            let Some(revision) = asset.current_revision else {
                continue;
            };
            if result.len() >= 2048 {
                return Err("项目材质过多，超出属性列表预算".into());
            }
            let label = if asset.display_name.trim().is_empty() {
                asset.path.as_str().rsplit('/').next().unwrap().to_owned()
            } else {
                asset.display_name.clone()
            };
            result.push((asset.id, label, revision));
        }
        let mut counts = std::collections::BTreeMap::new();
        for (_, label, _) in &result {
            *counts.entry(label.clone()).or_insert(0usize) += 1;
        }
        for (id, label, _) in &mut result {
            if counts[label] > 1 {
                *label = format!("{label} · {}", catalog.assets[id].path.as_str());
            }
        }
        result.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        Ok(result)
    }

    pub fn scene_set_material_binding(
        &mut self,
        target: SceneMaterialTarget,
        value: SceneMaterialValue,
    ) -> ProjectControllerOutcome {
        if self.scene_selected_entity() != Some(target.entity()) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "材质编辑对象已改变，请重新选择槽位",
            );
        }
        self.execute_scene_edit(
            SceneEditRequest::SetMaterialBinding { target, value },
            "设置场景材质",
            false,
        )
    }

    pub fn scene_status(&self) -> String {
        if !self.scene_editor_active() {
            return self.active_editor_status();
        }
        if let Some(error) = &self.scene.error {
            return if self.scene.snapshot.is_some() {
                format!("{error} · 画面保留上次成功结果，属性暂不可编辑")
            } else {
                error.clone()
            };
        }
        let Some(asset) = self.active_scene_asset() else {
            return "请在项目资源中打开一个 Scene".into();
        };
        let Some(snapshot) = self
            .scene
            .snapshot
            .as_ref()
            .filter(|s| s.scene_asset == asset)
        else {
            return "正在加载场景…".into();
        };
        let name = self
            .model
            .items
            .iter()
            .find(|item| item.key == asset.to_string())
            .map_or_else(|| "场景".into(), |item| item.label.clone());
        format!(
            "{name} · {} 实体 · {}{}",
            snapshot.scene.entities.len(),
            if snapshot.author_dirty {
                "未保存"
            } else {
                "已保存"
            },
            self.scene
                .loading_notice
                .as_ref()
                .map_or(String::new(), |notice| format!(" · {notice}"))
        )
    }

    pub fn select_scene_entity(&mut self, entity: SceneEntityId) -> ProjectControllerOutcome {
        self.select_scene_entities(vec![entity], Some(entity))
    }

    /// Selection belongs to the view session; it never prepares a Project command.
    pub fn select_scene_entities(
        &mut self,
        nodes: Vec<SceneEntityId>,
        primary: Option<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        if nodes
            .iter()
            .any(|id| !snapshot.scene.entities.contains_key(id))
            || primary.is_some_and(|id| !nodes.contains(&id))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "选择包含不属于当前 Scene 的实体，或主选择不在选择集合中",
            );
        }
        let mut unique = std::collections::BTreeSet::new();
        let nodes: Vec<_> = nodes.into_iter().filter(|id| unique.insert(*id)).collect();
        let primary = primary.or_else(|| nodes.last().copied());
        let status = primary.map_or_else(
            || "已清空场景选择".into(),
            |id| {
                if nodes.len() == 1 {
                    format!("选中场景对象 {}", snapshot.scene.entities[&id].name)
                } else {
                    format!("已选择 {} 个场景对象", nodes.len())
                }
            },
        );
        self.scene.selection.set_many(nodes, primary);
        outcome(status)
    }

    pub fn pick_scene_entity(
        &mut self,
        entity: SceneEntityId,
        mode: scene_editor_frontend::selection::SelectionMode,
    ) -> ProjectControllerOutcome {
        let mut next = self.scene.selection.clone();
        next.apply_pick(entity, mode);
        self.select_scene_entities(next.entities().to_vec(), next.primary())
    }

    pub fn clear_scene_selection(&mut self) -> ProjectControllerOutcome {
        self.scene.selection.clear();
        outcome("已清空场景选择")
    }

    /// Capture immutable author content from the current authorized snapshot; read-only is valid.
    pub fn scene_copy_fragment(&self, nodes: &[SceneEntityId]) -> Result<String, String> {
        let snapshot = self
            .current_scene_snapshot()
            .map_err(|outcome| outcome.status)?;
        scene_editor::copy_scene_fragment(
            snapshot.project,
            snapshot.scene_asset,
            &snapshot.scene,
            nodes,
        )
        .map_err(|error| error.to_string())
    }

    pub fn scene_paste_fragment(
        &mut self,
        payload: String,
        parent: Option<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::PasteFragment { payload, parent },
            "粘贴场景对象",
            true,
        )
    }

    pub fn scene_delete_entities(&mut self, nodes: Vec<SceneEntityId>) -> ProjectControllerOutcome {
        if nodes.is_empty() {
            return outcome("没有选中的场景对象");
        }
        self.execute_scene_edit(
            SceneEditRequest::DeleteEntities { entities: nodes },
            "删除场景对象",
            false,
        )
    }

    pub fn scene_duplicate_entities(
        &mut self,
        nodes: Vec<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        if nodes.is_empty() {
            return outcome("没有选中的场景对象");
        }
        self.execute_scene_edit(
            SceneEditRequest::CloneEntities { entities: nodes },
            "生成场景对象副本",
            true,
        )
    }

    #[cfg(test)]
    pub fn scene_set_translation_axis(
        &mut self,
        axis: usize,
        value: f64,
    ) -> ProjectControllerOutcome {
        if axis >= 3 || !value.is_finite() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "平移轴或数值无效",
            );
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis,
                value,
            },
            "设置实体平移",
            false,
        )
    }

    /// Complete local TRS for the selected Scene author entity (including placement roots).
    pub fn scene_set_transform(
        &mut self,
        transform: cell_3d::document::SceneTransform,
    ) -> ProjectControllerOutcome {
        if let Err(error) = transform.validate() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                format!("变换无效：{error}"),
            );
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTransform { entity, transform },
            "设置实体变换",
            false,
        )
    }

    /// 原子批量更新多个选中实体的局部变换（单次历史记录）。
    pub fn scene_set_transforms(
        &mut self,
        transforms: Vec<(SceneEntityId, cell_3d::document::SceneTransform)>,
    ) -> ProjectControllerOutcome {
        if transforms.is_empty() {
            return outcome("没有可提交的实体变换");
        }
        for (_, transform) in &transforms {
            if let Err(error) = transform.validate() {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    format!("变换无效：{error}"),
                );
            }
        }
        self.execute_scene_edit(
            SceneEditRequest::SetTransforms { transforms },
            "批量设置实体变换",
            false,
        )
    }

    pub(crate) fn scene_confirm_viewport_transform(
        &mut self,
        lease: crate::scene_interaction::Lease,
        transform: cell_3d::document::SceneTransform,
    ) -> ProjectControllerOutcome {
        // 读取驻留资源期间也可确认草稿。已有队列会保留同一版本并在提交前复核。
        let valid = self.scene_selected_entity() == Some(lease.entity)
            && self.active_scene_asset() == Some(lease.asset)
            && self.scene_snapshot().is_some_and(|snapshot| {
                crate::scene_interaction::Lease::new(snapshot, lease.entity) == lease
            });
        if !valid || self.has_pending_author_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "变换开始时的对象或版本已变化，请重新操作",
            );
        }
        self.scene_set_transform(transform)
    }

    pub(crate) fn scene_confirm_viewport_transforms(
        &mut self,
        lease: crate::scene_interaction::Lease,
        transforms: Vec<(SceneEntityId, cell_3d::document::SceneTransform)>,
    ) -> ProjectControllerOutcome {
        let valid = self.scene_selected_entity() == Some(lease.entity)
            && self.active_scene_asset() == Some(lease.asset)
            && self.scene_snapshot().is_some_and(|snapshot| {
                crate::scene_interaction::Lease::new(snapshot, lease.entity) == lease
            });
        if !valid || self.has_pending_author_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "变换开始时的对象或版本已变化，请重新操作",
            );
        }
        self.scene_set_transforms(transforms)
    }

    #[cfg(test)]
    pub fn scene_set_translation(&mut self, translation: [f64; 3]) -> ProjectControllerOutcome {
        if !translation.iter().all(|value| value.is_finite()) {
            return scene_controller_error(ProjectSessionErrorCode::InvalidRequest, "平移数值无效");
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTranslation {
                entity,
                translation,
            },
            "设置实体平移",
            false,
        )
    }

    pub fn scene_move_entity(
        &mut self,
        entity: SceneEntityId,
        parent: Option<SceneEntityId>,
        index: usize,
        same_parent: bool,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            if same_parent {
                SceneEditRequest::ReorderEntity { entity, index }
            } else {
                SceneEditRequest::ReparentEntity {
                    entity,
                    parent,
                    index,
                }
            },
            "调整场景层级",
            false,
        )
    }

    /// 原子批量移动多个选中实体到目标父级与基准索引（单次历史记录）。
    pub fn scene_move_entities(
        &mut self,
        entities: Vec<SceneEntityId>,
        parent: Option<SceneEntityId>,
        index: usize,
    ) -> ProjectControllerOutcome {
        if entities.is_empty() {
            return outcome("没有可移动的场景对象");
        }
        self.execute_scene_edit(
            SceneEditRequest::ReparentEntities {
                entities,
                parent,
                index,
            },
            "批量调整场景层级",
            false,
        )
    }

    pub fn scene_create_entity(&mut self) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Entity".into(),
            },
            "创建场景实体",
            true,
        )
    }

    pub fn scene_instantiate_selected_prefab(&mut self) -> ProjectControllerOutcome {
        let Some(prefab) = self.scene.selected_prefab else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请在项目资源中明确选择 Prefab",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab,
                name: "Prefab Instance".into(),
            },
            "放置 Prefab",
            true,
        )
    }

    /// A display credential for one author snapshot. It is compared as an opaque value;
    /// possession does not bypass the session's live revision or resource authorization.
    pub fn scene_drop_target_id(&self) -> Option<String> {
        if !self.can_modify_project() || self.scene.error.is_some() {
            return None;
        }
        let key = self.scene_request_key()?;
        let snapshot = self.scene.snapshot.as_ref()?;
        if snapshot.project != key.project || snapshot.scene_asset != key.scene {
            return None;
        }
        Some(format!(
            "scene-drop:{}:{}:{}:{}:{}",
            key.project,
            key.scene,
            key.generation,
            snapshot.project_revision.value(),
            snapshot.author_revision,
        ))
    }

    /// Place the entry carried by the completed gesture, independent of Browser selection.
    pub fn scene_drop_resource(
        &mut self,
        target: &str,
        entry: ProjectBrowserEntryRef,
    ) -> ProjectControllerOutcome {
        if self.scene_drop_target_id().as_deref() != Some(target) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "放置目标已改变，请重新拖入当前场景",
            );
        }
        let resource =
            match self.resolve_entry_snapshot(&entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(resource) => resource,
                Err(error) => return error,
            };
        let name = resource.display_name.clone();
        let request = match (resource.key, resource.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Audio,
                },
            ) => {
                let source = cell_3d::audio::AudioSource {
                    clip: Some(cell_3d::asset::AssetRef {
                        asset: id,
                        revision: None,
                    }),
                    ..Default::default()
                };
                SceneEditRequest::CreateAudioSource {
                    parent: None,
                    name: name.clone(),
                    source,
                    transform: Default::default(),
                }
            }
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                },
            ) => SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: id,
                name: name.clone(),
            },
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Effect,
                },
            ) => SceneEditRequest::InstantiateEffect {
                parent: None,
                effect: id,
                name: name.clone(),
            },
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Custom(kind),
                },
            ) if kind == "cell.effect" => SceneEditRequest::InstantiateEffect {
                parent: None,
                effect: id,
                name: name.clone(),
            },
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Custom(kind),
                },
            ) if kind == "gaussian-splat" => SceneEditRequest::InstantiateGaussian {
                parent: None,
                source: id,
                name: name.clone(),
            },
            _ => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "场景拖入只接受当前项目的单个 Prefab、特效、高斯模型或声音",
                );
            }
        };
        // execute_scene_edit rechecks the live project revision, then prepares and applies
        // through the existing task host. A stale display credential never retargets itself.
        self.execute_scene_edit(request, "拖入场景资源", true)
    }

    pub fn scene_delete_entity(&mut self) -> ProjectControllerOutcome {
        self.scene_delete_entities(self.scene_selected_entities())
    }

    pub fn scene_rename_entity(
        &mut self,
        entity: SceneEntityId,
        name: impl Into<String>,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::RenameEntity {
                entity,
                name: name.into(),
            },
            "重命名场景实体",
            false,
        )
    }

    #[cfg(test)]
    pub fn scene_duplicate_entity(&mut self, entity: SceneEntityId) -> ProjectControllerOutcome {
        self.scene_duplicate_entities(vec![entity])
    }

    pub fn scene_save(&mut self) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::Save {
                message: "Cell Editor Scene save".into(),
            },
            "保存场景",
            false,
        )
    }

    #[cfg(test)]
    pub fn scene_import_glb(
        &mut self,
        bytes: Vec<u8>,
        source_name: String,
    ) -> ProjectControllerOutcome {
        self.scene_import_source_into(
            crate::gltf_source::GltfSource::self_contained(bytes, source_name),
            None,
        )
    }

    pub(crate) fn scene_import_target(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Result<(ProjectId, ProjectEntryRef), ProjectControllerOutcome> {
        if self.has_pending_operation() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍后导入",
            ));
        }
        if !self.can_modify_project() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "项目不可写",
            ));
        }
        let project = self.current_project_id().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "请先打开项目")
        })?;
        let destination = self.resolve_destination(Some(target))?;
        if !matches!(destination, ProjectEntryRef::Folder { .. }) {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请选择项目文件夹",
            ));
        }
        Ok((project, destination))
    }

    pub(crate) fn scene_import_source_into(
        &mut self,
        source: crate::gltf_source::GltfSource,
        destination: Option<ProjectEntryRef>,
    ) -> ProjectControllerOutcome {
        let crate::gltf_source::GltfSource {
            bytes,
            name: source_name,
            mut dependencies,
        } = source;
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再导入",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        if bytes.len() as u64 > scene_editor::MAX_SELF_CONTAINED_GLB_BYTES {
            return scene_controller_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "glTF 根文件超过 64 MiB 输入限制",
            );
        }
        let session = self.session.as_ref().unwrap().clone();
        let project = session.manifest().project_id;
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == project => current,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目身份不一致",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = cell_project::ProjectRevision::new(current.generation);
        let generation = self.session_binding_generation;
        let destination = if let Some(destination) = destination {
            let target = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
            match self.resolve_destination(Some(&target)) {
                Ok(current)
                    if current == destination
                        && (matches!(current, ProjectEntryRef::Folder { .. })
                            || current == (ProjectEntryRef::Project { id: project })) =>
                {
                    current
                }
                Ok(_) => {
                    return scene_controller_error(
                        ProjectSessionErrorCode::InvalidTarget,
                        "目标目录已改变，未导入模型",
                    );
                }
                Err(error) => return error,
            }
        } else {
            ProjectEntryRef::Project { id: project }
        };
        self.invalidate_scene_snapshot();
        let context = OperationContext::default();
        self.scene_import_cancel = Some(context.cancellation.clone());
        #[cfg(not(target_arch = "wasm32"))]
        if session.document_session().is_some() {
            return self.import_document_gltf(
                session,
                revision,
                generation,
                destination,
                crate::gltf_source::GltfSource {
                    bytes,
                    name: source_name,
                    dependencies,
                },
                context,
            );
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            let cursor = match session.edit_cursor() {
                Ok(cursor) => cursor,
                Err(error) => {
                    self.scene_import_cancel = None;
                    return scene_port_outcome(error);
                }
            };
            return self.dispatch_task(
                move || async move {
                    let prepared = match scene_editor::prepare_gltf_source_auto_into_retained(
                        session.as_ref(),
                        project,
                        revision,
                        &bytes,
                        &source_name,
                        &mut dependencies,
                        &mut cell_id::SystemIdGenerator,
                        context.clone(),
                        destination,
                        if cfg!(target_arch = "wasm32") {
                            scene_editor::GltfImportProfile::Standard
                        } else {
                            scene_editor::GltfImportProfile::Extended
                        },
                    )
                    .await
                    {
                        Ok(prepared) => prepared,
                        Err(failure) => {
                            return match failure.cleanup {
                                Some(cleanup) => ProjectTaskEvent::PackageImportCleanupRequired {
                                    session,
                                    cleanup: Arc::new(
                                        resource_packages::OriginalImportCleanup::Gltf(cleanup),
                                    ),
                                    context,
                                    error: ProjectSessionPortError::new(
                                        ProjectSessionErrorCode::StorageUnavailable,
                                        "prepare glTF import",
                                        failure.error.to_string(),
                                    ),
                                },
                                None => ProjectTaskEvent::SceneSessionImportCompleted {
                                    project,
                                    session,
                                    result: Err(failure.error),
                                },
                            };
                        }
                    };
                    let (plan, cleanup, prefab) = prepared.into_parts();
                    let cleanup = Arc::new(resource_packages::OriginalImportCleanup::Gltf(cleanup));
                    let ticket = match plan.outcome_ticket() {
                        Ok(ticket) => ticket,
                        Err(error) => {
                            return ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup,
                                context,
                                error,
                            };
                        }
                    };
                    let accepted = match session.accept_prepared_session_edit(plan, cursor).await {
                        Ok(accepted) => accepted,
                        Err(error) => {
                            return resource_packages::unknown_import_event(
                                session,
                                cleanup,
                                ticket,
                                Some(cursor),
                                "导入glTF",
                                Some(prefab),
                                error,
                            );
                        }
                    };
                    if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
                    {
                        let error = ProjectSessionPortError::new(
                            if accepted.status == cell_project::ProjectSessionEditStatus::Conflict {
                                ProjectSessionErrorCode::RevisionConflict
                            } else {
                                ProjectSessionErrorCode::InvalidRequest
                            },
                            "accept glTF import",
                            format!("import was not accepted: {:?}", accepted.status),
                        );
                        return match cleanup.cancel(session.as_ref(), context.clone()).await {
                            Ok(()) => ProjectTaskEvent::SceneSessionImportCompleted {
                                project,
                                session,
                                result: Err(scene_editor::GltfImportError::Session(error)),
                            },
                            Err(cleanup_error) => ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup,
                                context,
                                error: cleanup_error,
                            },
                        };
                    }
                    ProjectTaskEvent::SceneSessionImportCompleted {
                        project,
                        session,
                        result: Ok((prefab, accepted)),
                    }
                },
                "正在导入 glTF 到项目会话…".into(),
            );
        }
        let dispatched = self.dispatch_task(
            move || async move {
                let prepared = match scene_editor::prepare_gltf_source_auto_into_retained(
                    session.as_ref(),
                    project,
                    revision,
                    &bytes,
                    &source_name,
                    &mut dependencies,
                    &mut cell_id::SystemIdGenerator,
                    context.clone(),
                    destination,
                    if cfg!(target_arch = "wasm32") {
                        scene_editor::GltfImportProfile::Standard
                    } else {
                        scene_editor::GltfImportProfile::Extended
                    },
                )
                .await
                {
                    Ok(prepared) => prepared,
                    Err(failure) => {
                        return match failure.cleanup {
                            Some(cleanup) => ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup: Arc::new(resource_packages::OriginalImportCleanup::Gltf(
                                    cleanup,
                                )),
                                context,
                                error: ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::StorageUnavailable,
                                    "prepare glTF import",
                                    failure.error.to_string(),
                                ),
                            },
                            None => ProjectTaskEvent::SceneImportCompleted {
                                project,
                                session,
                                generation,
                                result: Err(failure.error),
                            },
                        };
                    }
                };
                let (plan, cleanup, prefab) = prepared.into_parts();
                let cleanup = Arc::new(resource_packages::OriginalImportCleanup::Gltf(cleanup));
                let ticket = match plan.outcome_ticket() {
                    Ok(ticket) => ticket,
                    Err(error) => {
                        return ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        };
                    }
                };
                let applied = match session.apply_prepared(plan).await {
                    Ok(result) => result,
                    Err(error) => {
                        return resource_packages::unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            None,
                            "导入glTF",
                            Some(prefab),
                            error,
                        );
                    }
                };
                if !matches!(
                    applied.status,
                    ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                ) {
                    return match cleanup.cancel(session.as_ref(), context.clone()).await {
                        Ok(()) => ProjectTaskEvent::SceneImportCompleted {
                            project,
                            session,
                            generation,
                            result: Err(scene_editor::GltfImportError::NotApplied(Box::new(
                                applied,
                            ))),
                        },
                        Err(error) => ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        },
                    };
                }
                ProjectTaskEvent::SceneImportCompleted {
                    project,
                    session,
                    generation,
                    result: Ok(scene_editor::ImportedScenePrefab { prefab, applied }),
                }
            },
            "正在导入 glTF…".into(),
        );
        if dispatched.error_code.is_some() {
            self.scene_import_cancel = None;
        }
        dispatched
    }

    pub fn scene_cancel_import(&mut self) -> ProjectControllerOutcome {
        if self.import_unknown.is_some() {
            return outcome("原导入应用结果尚未确认，保留原票据；不能按取消清理或重新应用");
        }
        if let Some(token) = &self.scene_import_cancel {
            token.cancel();
            outcome("已请求取消导入，正在等待结果与清理…")
        } else {
            outcome("当前没有正在进行的模型导入")
        }
    }

    pub fn scene_refresh(&mut self) -> ProjectControllerOutcome {
        if self.active_scene_asset().is_none() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先打开一个 Scene",
            );
        }
        self.invalidate_scene_snapshot();
        self.start_scene_refresh()
            .unwrap_or_else(|| outcome("场景刷新已合并，将在当前项目操作完成后读取"))
    }

    #[cfg(feature = "scene-demo")]
    pub fn create_scene_demo(&mut self, request: ProjectCreateRequest) -> ProjectControllerOutcome {
        if self.has_open_project() || self.has_pending_operation() {
            return outcome("请在未打开项目且空闲的验收窗口创建新夹具");
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目服务尚未就绪");
        };
        #[cfg(target_arch = "wasm32")]
        let known = self.web.projects.clone();
        self.dispatch_task(
            move || async move {
                #[cfg(not(target_arch = "wasm32"))]
                let event = match crate::scene_demo::create_demo(provider.as_ref(), request).await {
                    Ok(demo) => {
                        // The demo has already been saved. A discovery failure must not
                        // discard its session or turn the successful publication into failure.
                        let projects = provider.list_projects().await.unwrap_or_default();
                        ProjectTaskEvent::SceneDemoReady { demo, projects }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(error)),
                };
                #[cfg(target_arch = "wasm32")]
                let event = match scene_demo_document::create_demo(provider.as_ref(), request).await
                {
                    Ok(source) => crate::project_controller::task_polling::finish_web_document_open(
                        &provider,
                        source,
                        known,
                        "已保存独立三维验收工程",
                        false,
                    )
                    .await
                    .unwrap_or_else(ProjectTaskEvent::Failed),
                    Err(error) => ProjectTaskEvent::Failed(error),
                };
                event
            },
            "正在创建独立三维验收工程…".into(),
        )
    }

    #[cfg(test)]
    pub fn close_project(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() || self.session_save_pending() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再关闭项目",
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.guard_document_recovery_transition() {
            return outcome;
        }
        self.browser_state_writer.request_flush();
        self.reset_scene_state();
        if let Some(session) = self.session.take() {
            #[cfg(feature = "memory-authoring-test")]
            {
                self.session_recovery.retire(&session);
                self.retire_authoring_activation_binding(&session, self.session_binding_generation);
            }
            #[cfg(not(feature = "memory-authoring-test"))]
            let _ = session;
        }
        self.session_binding_generation = self.session_binding_generation.wrapping_add(1);
        self.blueprint_capabilities.retire();
        self.asset_creation.retire();
        self.bind_breakpoint_session();
        self.model = ProjectExplorerModel::default();
        self.restored_browser_state = None;
        self.restored_scene_tool_state = None;
        self.browser_projection = BrowserProjection::Full;
        self.clear_clipboard();
        ProjectControllerOutcome {
            status: "已关闭项目".into(),
            model_changed: true,
            restore_browser_state: true,
            ..Default::default()
        }
    }
}
