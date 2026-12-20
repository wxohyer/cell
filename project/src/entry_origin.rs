//! Process-local historical producer association. Not a payload hash/seal,
//! accepted receipt, permission grant, semantic image or persistent entry ID.

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnprovenReason {
    Constructed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EntryOrigin {
    #[cfg(test)]
    Unproven(UnprovenReason),
    MergedUnproven,
}

impl EntryOrigin {
    /// Fixed conservative charge for every state; apply/revert/rebase never
    /// changes it, and merged scratch admission remains the existing db rule.
    pub(crate) const fn charge() -> usize {
        std::mem::size_of::<Self>() + 2 * std::mem::size_of::<usize>()
    }
}
