//! Bounded owning environment setup for current-format codec fixtures.
use cell_project::ProjectDomainAdapter;

#[derive(Default)]
pub(super) struct PreparationBudget([u64; 3]);
impl cell_project::ProjectDomainPreparationBudget for PreparationBudget {
    fn reserve(
        &mut self,
        work: u64,
        stage: u64,
        resident: u64,
    ) -> Result<(), cell_project::ProjectCommandError> {
        for (used, next) in self.0.iter_mut().zip([work, stage, resident]) {
            *used = used
                .checked_add(next)
                .filter(|total| *total <= 64 << 20)
                .ok_or_else(|| {
                    cell_project::ProjectCommandError::new(
                        cell_project::ProjectErrorCode::BudgetExceeded,
                        "factory test environment budget",
                    )
                })?;
        }
        Ok(())
    }
}

pub fn prepared_adapter() -> blueprint_editor::BlueprintProjectAdapter {
    let adapter = blueprint_editor::BlueprintProjectAdapter::new();
    adapter
        .prepare_environment(&mut PreparationBudget::default())
        .unwrap();
    adapter
}
