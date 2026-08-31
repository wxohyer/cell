use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectRevision(u64);

impl ProjectRevision {
    pub const INITIAL: Self = Self(0);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Result<Self, ProjectRevisionError> {
        self.0.checked_add(1).map(Self).ok_or(ProjectRevisionError)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("project revision overflow")]
pub struct ProjectRevisionError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_is_monotonic_and_overflow_is_explicit() {
        assert_eq!(ProjectRevision::INITIAL.next().unwrap().value(), 1);
        assert_eq!(
            ProjectRevision::new(u64::MAX).next(),
            Err(ProjectRevisionError)
        );
    }
}
