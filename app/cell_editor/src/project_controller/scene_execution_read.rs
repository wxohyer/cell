//! Separately authorized runtime resource read; never replaces the editor's scene snapshot.
use super::scene_read_retry::RetryingSceneReadPort;
use super::*;
use crate::scene_execution::ScenePreparationTicket;

pub(crate) struct SceneExecutionRead {
    session: ProjectSessionHandle,
    cache: Arc<editor_resources::resource_cache::ResourceCache>,
    ticket: ScenePreparationTicket,
    previous: Arc<SceneResourceSnapshot>,
    plan: Option<scene_editor::SceneLoadPlan>,
    batch_bytes: u64,
    batch_objects: usize,
}
impl ProjectController {
    /// Cheap live-session guard: no descriptor/blob IO, decoding, or renderer work. ReadOnly
    /// still permits preview; failed access queries and missing/conflicted sources do not.
    /// For now ANY project revision change requires an explicit restart. A future descriptor-only
    /// reauthorization may prove an unrelated change harmless before calling Session::reauthorize.
    pub(crate) fn scene_execution_source_is_current(
        &self,
        source: &SceneResourceSnapshot,
    ) -> Result<(), String> {
        let session = self
            .session
            .as_ref()
            .ok_or("项目会话已关闭，场景运行已失效")?;
        session
            .access_mode()
            .map_err(|error| format!("项目访问状态已失效：{error}"))?;
        let current = session
            .current_explorer_snapshot()
            .map_err(|error| format!("无法验证运行来源：{error}"))?;
        validate_execution_identity(session.manifest().project_id, &current, source)?;
        if let Some(author) = self.scene.snapshot.as_ref().filter(|author| {
            author.project == source.project
                && author.scene_asset == source.scene_asset
                && author.project_revision == source.project_revision
        }) && author.author_revision != source.author_revision
        {
            return Err("场景作者状态已改变，请重新运行".into());
        }
        Ok(())
    }
    pub(crate) fn scene_execution_source(&self) -> Result<Arc<SceneResourceSnapshot>, String> {
        self.current_scene_snapshot()
            .map_err(|error| error.status)?;
        if self.has_pending_author_operation() {
            return Err("请等待已提交的场景操作完成".into());
        }
        self.scene
            .snapshot
            .clone()
            .ok_or_else(|| "场景尚未就绪".into())
    }
    pub(crate) fn scene_execution_read(
        &self,
        ticket: ScenePreparationTicket,
    ) -> Result<SceneExecutionRead, String> {
        let previous = self.scene_execution_source()?;
        if previous.project != ticket.project
            || previous.scene_asset != ticket.scene
            || previous.project_revision != ticket.revision
        {
            return Err("运行来源已改变，请重新运行".into());
        }
        let session = self.session.clone().ok_or("项目会话已关闭")?;
        Ok(SceneExecutionRead {
            session,
            cache: self.resource_cache.clone(),
            ticket,
            previous,
            plan: None,
            batch_bytes: 16 * 1024 * 1024,
            batch_objects: super::scene_loading::DEFAULT_SCENE_LOAD_OBJECTS,
        })
    }
}
pub(crate) struct SceneExecutionReadStep {
    pub next: Option<SceneExecutionRead>,
    pub snapshot: Arc<SceneResourceSnapshot>,
    pub pending: usize,
    pub failed: usize,
}
impl SceneExecutionRead {
    pub(crate) async fn step(mut self) -> Result<SceneExecutionReadStep, String> {
        let source = scene_editor::ProjectSceneReadPort::new(self.session.as_ref());
        let reader = RetryingSceneReadPort::new(&source);
        let limit = if cfg!(target_arch = "wasm32") {
            512 * 1024 * 1024
        } else {
            768 * 1024 * 1024
        };
        let progress = if let Some(plan) = &mut self.plan {
            plan.step_with_reader_yield(
                &reader,
                scene_editor::SceneLoadStepBudget {
                    max_payload_bytes: self.batch_bytes,
                    max_objects: self.batch_objects,
                },
                Some(&self.previous),
                super::scene_loading::yield_scene_batch,
            )
            .await
            .map_err(|e| e.to_string())?
        } else {
            self.plan = Some(
                scene_editor::SceneLoadPlan::describe_with_reader(
                    &reader,
                    self.ticket.project,
                    self.ticket.scene,
                    self.ticket.revision,
                    SceneSnapshotLimits {
                        max_resource_bytes: limit,
                        ..Default::default()
                    },
                    self.ticket.context.clone(),
                    cell_3d::display::ResourceDemand::FULL,
                    Some(self.cache.clone()),
                )
                .await
                .map_err(|e| e.to_string())?,
            );
            scene_editor::SceneLoadProgress::default()
        };
        if let Some(required) = progress.minimum_required_payload_bytes {
            if required > limit {
                return Err("场景资源超过运行内存预算".into());
            }
            self.batch_bytes = required;
        } else {
            self.batch_bytes = 16 * 1024 * 1024;
        }
        let plan = self.plan.as_ref().unwrap();
        let complete = plan.is_complete();
        let snapshot = Arc::new(plan.snapshot().clone());
        Ok(SceneExecutionReadStep {
            snapshot,
            pending: progress.pending_resources,
            failed: progress.failed_resources,
            next: if complete { None } else { Some(self) },
        })
    }
}

fn validate_execution_identity(
    project: db::ProjectId,
    current: &cell_project::ProjectExplorerSnapshot,
    source: &SceneResourceSnapshot,
) -> Result<(), String> {
    if project != source.project || current.project_id != source.project {
        return Err("项目已切换，运行来源已失效".into());
    }
    if current.generation != source.project_revision.value() {
        return Err("项目状态已改变，请重新运行场景".into());
    }
    let entry = current
        .entries
        .iter()
        .find(|entry| {
            entry.key
                == ProjectEntryRef::Asset {
                    id: source.scene_asset,
                }
        })
        .ok_or("运行来源场景已不存在或不可访问")?;
    if entry.kind
        != (ProjectEntryKind::Asset {
            asset_kind: AssetKind::Scene,
        })
    {
        return Err("运行来源已不再是场景资源".into());
    }
    if !matches!(
        entry.state,
        cell_project::ProjectEntryState::Clean
            | cell_project::ProjectEntryState::Dirty
            | cell_project::ProjectEntryState::ReadOnly
            | cell_project::ProjectEntryState::Generated
    ) {
        return Err("运行来源场景当前不可用或存在冲突".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    fn source() -> SceneResourceSnapshot {
        let mut ids = SystemIdGenerator;
        SceneResourceSnapshot {
            provenance: None,
            project: ids.generate(),
            project_revision: cell_project::ProjectRevision::new(7),
            scene_asset: ids.generate(),
            author_revision: 3,
            author_dirty: true,
            scene: cell_3d::document::SceneDocument::new("Run authority"),
            resources: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: Default::default(),
            gaussians: Default::default(),
            blocks: Default::default(),
            current_versions: Default::default(),
            projection: Default::default(),
            stats: Default::default(),
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: Default::default(),
        }
    }
    fn current(
        source: &SceneResourceSnapshot,
        state: cell_project::ProjectEntryState,
    ) -> cell_project::ProjectExplorerSnapshot {
        cell_project::ProjectExplorerSnapshot {
            project_id: source.project,
            generation: source.project_revision.value(),
            entries: vec![cell_project::ProjectEntrySnapshot {
                key: ProjectEntryRef::Asset {
                    id: source.scene_asset,
                },
                parent: None,
                display_name: "Run authority".into(),
                relative_path: None,
                kind: ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Scene,
                },
                state,
            }],
        }
    }
    #[test]
    fn live_guard_allows_confirmed_dirty_and_read_only_views_without_author_mutation() {
        let source = source();
        for state in [
            cell_project::ProjectEntryState::Clean,
            cell_project::ProjectEntryState::Dirty,
            cell_project::ProjectEntryState::ReadOnly,
        ] {
            validate_execution_identity(source.project, &current(&source, state), &source).unwrap();
        }
        assert!(source.author_dirty);
        assert_eq!(source.author_revision, 3);
    }
    #[test]
    fn live_guard_rejects_revision_project_kind_missing_and_conflicted_source() {
        let source = source();
        let base = current(&source, cell_project::ProjectEntryState::Clean);
        let mut newer = base.clone();
        newer.generation += 1;
        assert!(validate_execution_identity(source.project, &newer, &source).is_err());
        let mut foreign = base.clone();
        foreign.project_id = SystemIdGenerator.generate();
        assert!(validate_execution_identity(source.project, &foreign, &source).is_err());
        assert!(validate_execution_identity(SystemIdGenerator.generate(), &base, &source).is_err());
        let mut missing = base.clone();
        missing.entries.clear();
        assert!(validate_execution_identity(source.project, &missing, &source).is_err());
        let mut kind = base.clone();
        kind.entries[0].kind = ProjectEntryKind::Folder;
        assert!(validate_execution_identity(source.project, &kind, &source).is_err());
        for state in [
            cell_project::ProjectEntryState::Missing,
            cell_project::ProjectEntryState::Conflict,
            cell_project::ProjectEntryState::Error,
            cell_project::ProjectEntryState::Loading,
        ] {
            assert!(
                validate_execution_identity(source.project, &current(&source, state), &source)
                    .is_err()
            );
        }
        assert!(
            ProjectController::new()
                .scene_execution_source_is_current(&source)
                .is_err()
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
#[ignore = "read-only real FX project progressive Runtime step diagnostics; CELL_FX_PROJECT required"]
fn real_main_runtime_read_steps_complete_without_losing_mechanical_resources() {
    pollster::block_on(async {
        use cell_project::{
            DesktopProjectStoreProvider, ProjectAccessMode, ProjectDomainAdapter, ProjectLocator,
            ProjectStoreProvider,
        };
        let path =
            std::path::PathBuf::from(std::env::var_os("CELL_FX_PROJECT").expect("CELL_FX_PROJECT"));
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(std::env::temp_dir().join(format!(
                "cell-runtime-read-diagnostic-{}",
                std::process::id()
            )));
        let session = provider
            .open_project(
                ProjectLocator::DesktopPath(path),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        for adapter in [
            Arc::new(scene_editor::SceneProjectAdapter::new_effects())
                as Arc<dyn ProjectDomainAdapter>,
            Arc::new(scene_editor::PrefabProjectAdapter::new_effects()),
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            Arc::new(scene_editor::ImportRecordAdapter::new()),
            Arc::new(scene_editor::EffectAdapter::new()),
        ] {
            session.register_domain_adapter(adapter).unwrap();
        }
        let catalog = session.current_catalog().unwrap();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let project = session.manifest().project_id;
        let scene = catalog
            .asset_by_path(&db::AssetPath::new("Main.scene").unwrap())
            .unwrap()
            .id;
        let described = scene_editor::SceneLoadPlan::describe(
            session.as_ref(),
            project,
            scene,
            revision,
            SceneSnapshotLimits {
                max_resource_bytes: 768 * 1024 * 1024,
                ..Default::default()
            },
            Default::default(),
            cell_3d::display::ResourceDemand::FULL,
            None,
        )
        .await
        .unwrap();
        let original = Arc::new(described.snapshot().clone());
        let cache = Arc::new(editor_resources::resource_cache::ResourceCache::new(
            editor_resources::resource_cache::ResourceCacheLimits {
                max_total_bytes: 1536 * 1024 * 1024,
                ..Default::default()
            },
        ));
        let modes: Vec<(&str, usize)> = if std::env::var_os("CELL_RUN_READ_COMPARE").is_some() {
            vec![("fresh64", 64), ("warm4", 4), ("warm64", 64)]
        } else {
            vec![("fresh", super::scene_loading::DEFAULT_SCENE_LOAD_OBJECTS)]
        };
        for (mode, objects) in modes {
            let mut execution = crate::scene_execution::SceneExecutionSession::default();
            let ticket = execution
                .start(crate::scene_execution::SceneExecutionStart {
                    source: original.clone(),
                    observer: Default::default(),
                    options: Default::default(),
                })
                .unwrap();
            let before_cache = cache.stats();
            let mut read = SceneExecutionRead {
                session: session.clone(),
                cache: cache.clone(),
                ticket,
                previous: original.clone(),
                plan: None,
                batch_bytes: 16 * 1024 * 1024,
                batch_objects: objects,
            };
            let mut first_draw_ms = None;
            let mut complete = false;
            let start = std::time::Instant::now();
            let mut old_blocks = 0usize;
            let mut old_generation = 0;
            let mut no_progress = 0;
            for index in 0..2048 {
                let cap = read.batch_bytes;
                let step_started = std::time::Instant::now();
                let step = read.step().await.unwrap();
                let snapshot = &step.snapshot;
                let models_ready = snapshot
                    .resources
                    .models
                    .values()
                    .filter(|m| snapshot.resource_is_ready(m.version))
                    .count();
                let pending_versions: Vec<_> = snapshot
                    .readiness
                    .iter()
                    .filter(|(_, state)| {
                        matches!(state, scene_editor::SceneResourceReadiness::Pending)
                    })
                    .map(|(v, _)| {
                        format!(
                            "{}:{}",
                            v.asset,
                            catalog
                                .assets
                                .get(&v.asset)
                                .map(|a| a.path.as_str())
                                .unwrap_or("?")
                        )
                    })
                    .collect();
                let next_cap = step.next.as_ref().map(|n| n.batch_bytes);
                let ready_draws = snapshot.ready_projection().draws.len();
                if ready_draws > 0 && first_draw_ms.is_none() {
                    first_draw_ms = Some(start.elapsed().as_secs_f64() * 1000.);
                }
                eprintln!(
                    "RUNTIME_READ_STEP mode={mode} objects={objects} index={index} ms={:.2} cap={cap} next_cap={next_cap:?} generation={} blocks={} added={} read_bytes={} auth_bytes={} pending={} failed={} models_ready={}/{} draws_ready={} remaining={pending_versions:?}",
                    step_started.elapsed().as_secs_f64() * 1000.,
                    snapshot.residency_generation,
                    snapshot.blocks.len(),
                    snapshot.blocks.len().saturating_sub(old_blocks),
                    snapshot.stats.resource_bytes_read,
                    snapshot.stats.authorization_bytes_read,
                    step.pending,
                    step.failed,
                    models_ready,
                    snapshot.resources.models.len(),
                    snapshot.ready_projection().draws.len()
                );
                if snapshot.residency_generation == old_generation
                    && snapshot.blocks.len() == old_blocks
                    && step.pending > 0
                    && cap == next_cap.unwrap_or(0)
                {
                    no_progress += 1;
                } else {
                    no_progress = 0;
                }
                assert!(
                    no_progress < 5,
                    "runtime read stalled with no new blocks and unchanged admission cap"
                );
                old_blocks = snapshot.blocks.len();
                old_generation = snapshot.residency_generation;
                let Some(next) = step.next else {
                    assert_eq!(step.failed, 0);
                    assert!(models_ready > 0);
                    assert_eq!(models_ready, snapshot.resources.models.len());
                    assert_eq!(
                        snapshot.ready_projection().draws.len(),
                        snapshot.projection.draws.len()
                    );
                    assert_eq!(snapshot.author_revision, original.author_revision);
                    assert_eq!(snapshot.author_dirty, original.author_dirty);
                    assert_eq!(
                        session.current_explorer_snapshot().unwrap().generation,
                        revision.value()
                    );
                    assert_eq!(session.current_catalog().unwrap(), catalog);
                    let after_cache = cache.stats();
                    eprintln!(
                        "RUNTIME_READ_CACHE mode={mode} new_preparations={} hits={} raw_read_bytes={} auth_bytes={} first_draw_ms={first_draw_ms:?}",
                        after_cache.preparations - before_cache.preparations,
                        after_cache.cache_hits - before_cache.cache_hits,
                        snapshot.stats.resource_bytes_read,
                        snapshot.stats.authorization_bytes_read
                    );
                    if mode.starts_with("warm") {
                        assert_eq!(snapshot.stats.resource_bytes_read, 0);
                        assert_eq!(after_cache.preparations, before_cache.preparations);
                    }
                    eprintln!(
                        "RUNTIME_READ_COMPLETE mode={mode} objects={objects} steps={} ms={:.2} models_ready={models_ready} draws={} author={} dirty={}",
                        index + 1,
                        start.elapsed().as_secs_f64() * 1000.,
                        snapshot.projection.draws.len(),
                        snapshot.author_revision,
                        snapshot.author_dirty
                    );
                    complete = true;
                    break;
                };
                read = next;
            }
            assert!(complete, "runtime read exceeded 2048 bounded steps");
        }
    });
}
