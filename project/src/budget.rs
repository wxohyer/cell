//! Standalone domain preparation budget and native allocation upper-bound helpers
//! for V3 document-addressed operations.

use std::mem::size_of;

use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainPreparationBudget, ProjectErrorCode,
};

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

/// Bounded native allocation estimator for closed Rust containers.
pub(crate) struct Native(pub(crate) u64);

impl Native {
    pub(crate) fn add(&mut self, bytes: u64) -> Option<()> {
        self.0 = self.0.checked_add(bytes)?;
        Some(())
    }

    #[cfg(test)]
    pub(crate) fn text(&mut self, text: &str) -> Option<()> {
        self.add(u64::try_from(text.len()).ok()?.checked_add(32)?)
    }

    pub(crate) fn vector<T>(&mut self, count: usize) -> Option<()> {
        self.add(
            u64::try_from(count)
                .ok()?
                .checked_mul(size_of::<T>() as u64)?
                .checked_add(size_of::<Vec<T>>() as u64)?
                .checked_add(256)?,
        )
    }
}
