use super::*;
use crate::hierarchy_views::HierarchyKind;









/// UI interaction timing only: no document, revision, history or save ticket.
/// Sampling an idle frame does not extend the quiet window. The temporary
/// pre-action frame fence in the shell must not be sampled as a real Draft.
#[derive(Default)]
pub(super) struct AuthorPublicationQuiet {
    was_active: bool,
    quiet_since: Option<web_time::Instant>,
}

impl AuthorPublicationQuiet {
    fn blocks(&mut self, active: bool) -> bool {
        self.blocks_at(active, web_time::Instant::now())
    }

    fn blocks_at(&mut self, active: bool, now: web_time::Instant) -> bool {
        if active {
            self.was_active = true;
            self.quiet_since = None;
            return true;
        }
        if std::mem::take(&mut self.was_active) {
            self.quiet_since = Some(now);
        }
        let idle = std::time::Duration::from_millis(1_500);
        self.quiet_since
            .is_some_and(|since| now.saturating_duration_since(since) < idle)
    }
}


impl CellEditor {
    pub(super) fn has_blueprint_member_draft(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        self.variable_tree
            .as_ref()
            .is_some_and(|tree| tree.has_draft(scene))
            || self
                .function_tree
                .as_ref()
                .is_some_and(|tree| tree.has_draft(scene))
            || [&self.blueprint_variables, &self.blueprint_functions]
                .into_iter()
                .flatten()
                .any(|form| form.has_draft(scene))
    }

    pub(super) fn sync_author_interaction_hint(&mut self) {
        let active = self.author_interaction_active(HierarchyKind::Blueprint)
            || self.author_interaction_active(HierarchyKind::Ui)
            || self.author_interaction_active(HierarchyKind::Scene)
            || self.scene_parameter_draft.is_some()
            || self.editor_documents.effect_author_interaction_active()
            || self.recipe_inspector.has_unconfirmed_draft()
            || self
                .scene_ui
                .has_unconfirmed_author_draft(self.declarative.runtime().scene())
            || self
                .behavior_reuse
                .has_unconfirmed_draft(self.declarative.runtime().scene())
            || self.has_blueprint_member_draft();
        self.project_controller
            .set_author_interaction_active(self.author_publication_quiet.blocks(active));
    }

    pub(super) fn recovery_prompt_needs_frame(&self) -> bool {
        {
            false
        }
    }




    pub(super) fn poll_recovery_prompt(&mut self) {
    }
}

