//! Navigation history is Provider user state; these tasks never modify a project.
use super::*;

#[derive(Default)]
pub(super) struct RecentProjects {
    #[cfg(test)]
    pub enabled_for_test: bool,
    pub records: Vec<ProjectStoreRecord>,
    pub generation: u64,
    pub(super) tasks: ProjectTaskHost<(Option<Vec<ProjectStoreRecord>>, Option<String>)>,
    queued: VecDeque<(ProjectStoreProviderHandle, Option<ProjectSessionHandle>)>,
}
impl RecentProjects {
    pub fn is_pending(&self) -> bool {
        self.tasks.is_pending() || !self.queued.is_empty()
    }
    fn request(
        &mut self,
        provider: ProjectStoreProviderHandle,
        session: Option<ProjectSessionHandle>,
    ) {
        if self.tasks.is_pending() {
            // Keep the last ten successful opens in order; pure refreshes can coalesce.
            if session.is_none() && !self.queued.is_empty() {
                return;
            }
            if self.queued.len() == 10 {
                self.queued.pop_front();
            }
            self.queued.push_back((provider, session));
            return;
        }
        let _ = self.tasks.dispatch(move || async move {
            let mut warning = None;
            if let Some(session) = session {
                let project = session.manifest().project_id;
                #[cfg(not(target_arch = "wasm32"))]
                let locator = async {
                    let context = cell_storage::OperationContext::default();
                    let baseline = cell_project::retry_immutable_session_read(
                        &context,
                        "remember recent project",
                        || std::future::ready(session.current_explorer_snapshot()),
                    )
                    .await
                    .map_err(|e| e.to_string())?
                    .generation;
                    cell_project::retry_immutable_session_read(
                        &context,
                        "remember recent project",
                        || {
                            session.query_local_project_root(
                                project,
                                cell_project::ProjectRevision::new(baseline),
                            )
                        },
                    )
                    .await
                    .map(ProjectLocator::DesktopPath)
                    .map_err(|e| e.to_string())
                }
                .await;
                #[cfg(target_arch = "wasm32")]
                let locator: Result<ProjectLocator, String> =
                    Ok(ProjectLocator::BrowserProject(project));
                match locator {
                    Ok(locator) => {
                        let record = ProjectStoreRecord {
                            project_id: project,
                            name: session.manifest().name.clone(),
                            locator,
                        };
                        if let Err(error) = provider.remember_recent_project(record).await {
                            warning = Some(error.to_string());
                        }
                    }
                    Err(error) => warning = Some(error),
                }
            }
            match provider.list_recent_projects().await {
                Ok(mut records) => {
                    records.truncate(10);
                    (Some(records), warning)
                }
                Err(error) => (None, Some(error.to_string())),
            }
        });
    }
}
impl ProjectController {
    pub(crate) fn recent_projects_pending(&self) -> bool {
        self.recent_projects.is_pending()
    }
    pub(crate) fn recent_projects(&self) -> &[ProjectStoreRecord] {
        &self.recent_projects.records
    }
    pub(crate) fn recent_projects_generation(&self) -> u64 {
        self.recent_projects.generation
    }
    pub(super) fn refresh_recent_projects(&mut self, session: Option<ProjectSessionHandle>) {
        #[cfg(test)]
        if !self.recent_projects.enabled_for_test {
            return;
        }
        if let Some(provider) = self.provider.clone() {
            self.recent_projects.request(provider, session);
        }
    }
    pub(super) fn poll_recent_projects(&mut self) -> Option<ProjectControllerOutcome> {
        let result = self.recent_projects.tasks.poll()?;
        let result = match result {
            Ok((records, warning)) => {
                let mut changed = false;
                if let Some(records) = records
                    && self.recent_projects.records != records
                {
                    changed = true;
                    self.recent_projects.records = records;
                    self.recent_projects.generation =
                        self.recent_projects.generation.wrapping_add(1);
                }
                warning
                    .map(|warning| {
                        outcome(format!("最近项目记录不可用（项目内容未受影响）：{warning}"))
                    })
                    .or_else(|| {
                        changed.then(|| ProjectControllerOutcome {
                            status: "最近项目已更新".into(),
                            project_list_changed: true,
                            ..Default::default()
                        })
                    })
            }
            Err(error) => Some(outcome(format!("最近项目记录不可用：{error}"))),
        };
        if let Some((provider, session)) = self.recent_projects.queued.pop_front() {
            self.recent_projects.request(provider, session);
        }
        result
    }
}
