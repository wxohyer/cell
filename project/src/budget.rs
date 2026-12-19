//! Standalone domain preparation budget for V3 document-addressed operations.
//!
//! Tracks work, staged, and resident byte limits without pulling in V2
//! `reference_format` retention or pack-store machinery.

use crate::{ProjectCommandError, ProjectDomainAdapter, ProjectDomainPreparationBudget, ProjectErrorCode};

pub(crate) struct ColdDomainBudget {
    work: u64,
    stage: u64,
    resident: u64,
}

impl ColdDomainBudget {
    pub(crate) const COLD_WORK_UNITS: u64 = 64 << 30;
    pub(crate) const COLD_STAGED_BYTES: u64 = 8 << 30;
    pub(crate) const COLD_RESIDENT_BYTES: u64 = 2048 << 20;

    pub(crate) fn new() -> Self {
        Self {
            work: Self::COLD_WORK_UNITS,
            stage: Self::COLD_STAGED_BYTES,
            resident: Self::COLD_RESIDENT_BYTES,
        }
    }

    fn take(axis: &mut u64, n: u64, label: &str) -> Result<(), ProjectCommandError> {
        *axis = axis
            .checked_sub(n)
            .ok_or_else(|| ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, label))?;
        Ok(())
    }

    pub(crate) fn work(&mut self, n: u64) -> Result<(), ProjectCommandError> {
        Self::take(&mut self.work, n, "domain work budget exceeded")
    }

    pub(crate) fn stage(&mut self, n: u64) -> Result<(), ProjectCommandError> {
        Self::take(&mut self.stage, n, "domain stage budget exceeded")
    }

    pub(crate) fn resident(&mut self, n: u64) -> Result<(), ProjectCommandError> {
        Self::take(&mut self.resident, n, "domain resident budget exceeded")
    }

    pub(crate) fn prepare_environment(
        &mut self,
        adapter: &dyn ProjectDomainAdapter,
    ) -> Result<(), ProjectCommandError> {
        adapter.prepare_environment(self)
    }
}

impl ProjectDomainPreparationBudget for ColdDomainBudget {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.work(work)?;
        self.stage(stage)?;
        self.resident(resident)
    }
}
