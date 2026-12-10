use crate::{RuntimeError, RuntimeErrorKind, RuntimeResult};
use blueprint::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerKind {
    Application,
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Effect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerState {
    Preparing,
    Ready,
    Closing,
}
#[derive(Clone, Debug)]
pub(crate) struct OwnerRecord {
    pub handle: OwnerHandle,
    pub kind: OwnerKind,
    pub parent: Option<OwnerHandle>,
    pub state: OwnerState,
    pub prepared: bool,
}
#[derive(Default)]
pub(crate) struct OwnerRegistry {
    pub records: BTreeMap<OwnerId, OwnerRecord>,
}
impl OwnerRegistry {
    pub fn insert(
        &mut self,
        run: RunId,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
        limit: usize,
    ) -> RuntimeResult<OwnerHandle> {
        if self.records.len() >= limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "owner limit exceeded",
            ));
        }
        if let Some(parent) = parent {
            self.get(run, parent)?;
        }
        let handle = OwnerHandle {
            run,
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        if self
            .records
            .insert(
                handle.owner,
                OwnerRecord {
                    handle,
                    kind,
                    parent,
                    state: OwnerState::Preparing,
                    prepared: false,
                },
            )
            .is_some()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "owner identity collision",
            ));
        }
        Ok(handle)
    }
    pub fn get(&self, run: RunId, handle: OwnerHandle) -> RuntimeResult<&OwnerRecord> {
        self.records
            .get(&handle.owner)
            .filter(|r| handle.run == run && r.handle == handle && r.state != OwnerState::Closing)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "foreign, closed or stale owner",
                )
            })
    }
    pub fn descendants(&self, root: OwnerHandle) -> Vec<OwnerHandle> {
        let mut result = vec![root];
        let mut i = 0;
        while i < result.len() {
            let owner = result[i];
            result.extend(
                self.records
                    .values()
                    .filter(|r| r.parent == Some(owner))
                    .map(|r| r.handle),
            );
            i += 1;
        }
        result
    }
}
