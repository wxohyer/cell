//! Narrow Shell adapter for the Resource Browser's Project Command intents.
use super::*;
use resource_browser::{BrowserCompletion, BrowserProjectPort};

impl BrowserProjectPort for ProjectController {
    type Outcome = ProjectControllerOutcome;

    fn resolve_destination(
        &self,
        entry: Option<&ProjectBrowserEntryRef>,
    ) -> Result<ProjectEntryRef, Self::Outcome> {
        ProjectController::resolve_destination(self, entry)
    }
    fn resolve_entry(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntryRef, Self::Outcome> {
        ProjectController::resolve_entry(self, entry)
    }
    fn resolve_entry_snapshot(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntrySnapshot, Self::Outcome> {
        ProjectController::resolve_entry_snapshot(
            self,
            entry,
            ProjectControllerErrorCode::StaleEntry,
        )
    }
    fn unique_child_name(&self, parent_key: &str, stem: &str, extension: &str) -> String {
        ProjectController::unique_child_name(self, parent_key, stem, extension)
    }
    fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        completion: BrowserCompletion,
    ) -> Self::Outcome {
        let effects = match completion {
            BrowserCompletion::None => CommandCompletionEffects::default(),
            BrowserCompletion::FinishRename => CommandCompletionEffects::finish_rename(),
        };
        ProjectController::execute(self, command, label, effects)
    }
    fn execute_drop(
        &mut self,
        source_id: &str,
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    ) -> Self::Outcome {
        ProjectController::execute_drop(self, source_id, keys, destination_key, copy)
    }
    fn refresh_external(&mut self) -> Self::Outcome {
        ProjectController::refresh_external(self)
    }
    fn select_asset(&mut self, entry: &ProjectBrowserEntryRef) -> Self::Outcome {
        ProjectController::select_browser_asset(self, entry)
    }
    fn open_asset(&mut self, entry: &ProjectBrowserEntryRef, pinned: bool) -> Self::Outcome {
        ProjectController::open_asset(self, entry, pinned)
    }
    fn status(&self, message: String) -> Self::Outcome {
        outcome(message)
    }
    fn stale_source(&self, source_id: &str) -> Self::Outcome {
        stale_source(source_id)
    }
    fn stale_destination(&self) -> Self::Outcome {
        controller_error(
            ProjectControllerErrorCode::StaleDestination,
            "复制目标的父目录已经变化，请刷新后重试",
        )
    }
}
