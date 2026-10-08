//! Read-only evidence for a verified Head candidate before explicit writer recovery installs it.
use super::*;

pub(crate) enum PreparedPublicationOutcome {
    Applied(u64),
    NotApplied,
}
impl<S: AsyncStorage> ProjectPublisher<S> {
    pub(crate) async fn prepared_outcome_proof(
        &self,
        commit: ProjectCommitId,
        original: &ProjectHead,
        installed: &ProjectHead,
    ) -> Result<Option<PreparedPublicationOutcome>, ProjectCommitError> {
        self.ensure_settled(None).await?;
        if self.head().await?.as_ref() != Some(installed) || !self.has_journal(commit).await? {
            return Ok(None);
        }
        let journal = self.journal(commit).await?;
        if journal.before.as_ref() != Some(original) {
            return Ok(None);
        }
        let outcome = match journal.phase {
            Phase::Applied if self.includes(&journal.after).await? => Some(
                PreparedPublicationOutcome::Applied(journal.after.generation),
            ),
            Phase::Aborted if installed == original => Some(PreparedPublicationOutcome::NotApplied),
            _ => None,
        };
        // A Head replacement, including one at the same generation, is not this proof.
        if self.head().await?.as_ref() != Some(installed) {
            return Ok(None);
        }
        Ok(outcome)
    }
}
