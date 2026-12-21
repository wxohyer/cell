//! 按真实资源类型查询创建能力；只读旁路不占作者命令队列。
use super::*;

impl ProjectAssetTemplate {
    pub const ALL: [Self; 6] = [
        Self::Blueprint,
        Self::Ui,
        Self::Scene,
        Self::Prefab,
        Self::RenderRecipe,
        Self::ParticleSystem,
    ];
    pub fn asset_kind(self) -> AssetKind {
        match self {
            Self::Blueprint => AssetKind::Blueprint,
            Self::Ui => AssetKind::Custom("ui".into()),
            Self::Scene => AssetKind::Scene,
            Self::Prefab => AssetKind::Prefab,
            Self::RenderRecipe => scene_editor::render_recipe_asset_kind(),
            Self::ParticleSystem => scene_editor::effect_asset_kind(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    project: ProjectId,
    revision: cell_project::ProjectRevision,
    cursor: cell_project::ProjectEditCursor,
    binding: u64,
    writable: bool,
    epoch: u64,
}
struct Reply {
    key: Key,
    session: ProjectSessionHandle,
    value: Result<cell_project::ProjectEffectiveCapabilities, ProjectSessionPortError>,
}
pub(super) struct AssetCreationState {
    tasks: ProjectTaskHost<Reply>,
    cached: Option<(
        Key,
        Result<cell_project::ProjectEffectiveCapabilities, ProjectSessionPortError>,
    )>,
    attempted: Option<Key>,
    retry_due: Option<web_time::Instant>,
    retries: u8,
    epoch: u64,
    observed_access: Option<bool>,
}
impl Default for AssetCreationState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            cached: None,
            attempted: None,
            retry_due: None,
            retries: 0,
            epoch: 0,
            observed_access: None,
        }
    }
}
impl AssetCreationState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn needs_poll(&self) -> bool {
        self.tasks.is_pending() || self.retry_due.is_some()
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn retire(&mut self) {
        self.cached = None;
        self.attempted = None;
        self.retry_due = None;
        self.retries = 0;
        self.epoch = self.epoch.wrapping_add(1);
    }
}
impl ProjectController {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn has_pending_asset_creation_probe(&self) -> bool {
        self.authoring.asset_creation.needs_poll()
    }

    fn asset_creation_key(&self) -> Option<Key> {
        let session = self.session.as_ref()?;
        Some(Key {
            project: self.current_project_id()?,
            revision: session.current_project_revision().ok()?,
            cursor: session.author_cursor().ok().flatten()?,
            binding: self.session_binding_generation,
            writable: self.project_write_access_for_presentation(),
            epoch: self.authoring.asset_creation.epoch,
        })
    }
    /// 仅供显示；未知能力不当作支持，真正创建仍由原 CreateAsset 验证。
    pub fn asset_creation_disabled_reason(&self, template: ProjectAssetTemplate) -> Option<String> {
        if !self.has_open_project() {
            return Some("请先打开项目".into());
        }
        if self.has_pending_operation() {
            return Some("项目操作正在进行，请稍候".into());
        }
        if !self.project_write_access_for_presentation() {
            return Some("当前项目只读或没有创建权限".into());
        }
        let key = self.asset_creation_key();
        let Some((_, value)) = self
            .authoring.asset_creation
            .cached
            .as_ref()
            .filter(|(k, _)| Some(*k) == key)
        else {
            return Some("正在核对资源创建能力，请稍候".into());
        };
        let Ok(value) = value else {
            return Some("暂时无法核对资源创建能力".into());
        };
        let Some(capability) = value
            .asset_creation
            .iter()
            .find(|c| c.kind == template.asset_kind())
        else {
            return Some("当前项目尚未支持此资源创建".into());
        };
        if capability.supported && capability.implemented && capability.authorized {
            return None;
        }
        Some(
            match capability.reason.as_deref() {
                Some("read_only") => "当前项目只读，无法创建资源",
                Some("permission_denied") => "没有创建此资源的权限",
                Some("active_owner_limit") | Some("owner_limit") => "当前阶段项目资源容量已满",
                Some("known_identity_limit") => "项目已知资源身份容量已满",
                _ => "当前项目暂不允许创建此资源",
            }
            .into(),
        )
    }
    pub fn can_create_asset(&self, template: ProjectAssetTemplate) -> bool {
        self.asset_creation_disabled_reason(template).is_none()
    }
    pub(crate) fn refresh_asset_creation_capabilities(&mut self) {
        let writable = self.project_write_access_for_presentation();
        if self.authoring.asset_creation.observed_access != Some(writable) {
            self.authoring.asset_creation.retire();
            self.authoring.asset_creation.observed_access = Some(writable);
        }
        if self.has_pending_operation()
            || self.authoring.asset_creation.tasks.is_pending()
            || self.background_read_in_flight()
        {
            return;
        }
        let Some(key) = self.asset_creation_key() else {
            return;
        };
        if self.authoring.asset_creation.attempted == Some(key) {
            return;
        }
        if self
            .authoring.asset_creation
            .retry_due
            .is_some_and(|due| web_time::Instant::now() < due)
        {
            return;
        }
        self.authoring.asset_creation.retry_due = None;
        if self
            .authoring.asset_creation
            .cached
            .as_ref()
            .is_some_and(|(old, _)| *old != key)
        {
            self.authoring.asset_creation.cached = None;
            self.authoring.asset_creation.retries = 0;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let _ = self.has_project_write_access();
        let result = self.authoring.asset_creation.tasks.dispatch(move || async move {
            let value = session
                .query_effective_capabilities(cell_project::ProjectEffectiveCapabilitiesQuery {
                    project: key.project,
                    expected_revision: key.revision,
                    expected_cursor: key.cursor,
                    asset: None,
                    create_kinds: ProjectAssetTemplate::ALL
                        .into_iter()
                        .map(ProjectAssetTemplate::asset_kind)
                        .collect(),
                })
                .await;
            Reply {
                key,
                session,
                value,
            }
        });
        match result {
            Ok(ProjectTaskDispatch::Pending) => self.authoring.asset_creation.attempted = Some(key),
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(error) => {
                self.authoring.asset_creation.attempted = Some(key);
                self.authoring.asset_creation.cached = Some((
                    key,
                    Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Internal,
                        "asset creation capability task",
                        error.to_string(),
                    )),
                ));
            }
        }
    }
    pub(super) fn poll_asset_creation_capabilities(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.authoring.asset_creation.tasks.poll() {
            match event {
                Ok(reply) => {
                    let current = self
                        .session
                        .as_ref()
                        .is_some_and(|s| ProjectSessionHandle::ptr_eq(s, &reply.session))
                        && self.asset_creation_key() == Some(reply.key);
                    if current {
                        let value = reply.value.and_then(|value| {
                            if value.project != reply.key.project
                                || value.revision != reply.key.revision
                                || value.cursor != reply.key.cursor
                                || value.asset.is_some()
                            {
                                Err(ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::RevisionConflict,
                                    "asset creation capability reply",
                                    "source changed",
                                ))
                            } else {
                                Ok(value)
                            }
                        });
                        let transient = value.as_ref().err().is_some_and(|e| {
                            matches!(
                                e.code(),
                                ProjectSessionErrorCode::Busy
                                    | ProjectSessionErrorCode::RevisionConflict
                            )
                        });
                        self.authoring.asset_creation.cached = Some((reply.key, value));
                        if transient && self.authoring.asset_creation.retries < 3 {
                            self.authoring.asset_creation.retries += 1;
                            self.authoring.asset_creation.attempted = None;
                            self.authoring.asset_creation.retry_due = Some(
                                web_time::Instant::now() + std::time::Duration::from_millis(24),
                            );
                        }
                    } else {
                        self.authoring.asset_creation.attempted = None;
                    }
                }
                Err(error) => {
                    if let Some(key) = self.authoring.asset_creation.attempted {
                        self.authoring.asset_creation.cached = Some((
                            key,
                            Err(ProjectSessionPortError::new(
                                ProjectSessionErrorCode::Internal,
                                "asset creation capability task",
                                error.to_string(),
                            )),
                        ));
                    }
                }
            }
            return Some(ProjectControllerOutcome {
                asset_creation_capabilities_changed: true,
                ..Default::default()
            });
        }
        if self
            .authoring.asset_creation
            .retry_due
            .is_some_and(|due| web_time::Instant::now() >= due)
        {
            self.refresh_asset_creation_capabilities();
        }
        None
    }
}
