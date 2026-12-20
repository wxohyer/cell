use super::Runtime;

#[derive(Clone, Debug)]
pub(crate) struct LiveSource {
    project: db::ProjectId,
    epoch: crate::ProjectEditSessionId,
    ordinal: u64,
}
impl PartialEq for LiveSource {
    fn eq(&self, other: &Self) -> bool {
        self.project == other.project
            && self.epoch == other.epoch
            && self.ordinal == other.ordinal
    }
}
impl Eq for LiveSource {}
impl Runtime {
    pub(crate) fn live_source(&self) -> LiveSource {
        LiveSource {
            project: self.project,
            epoch: self.head.head.root_view.wal_epoch,
            ordinal: self.sequence,
        }
    }
}
