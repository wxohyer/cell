//! Public UI slots are declared capabilities, separate from private widget objects.
use crate::*;
use blueprint::*;
use cell_id::CellId;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Default)]
pub(crate) struct PublicSlots {
    pub slots: BTreeMap<(OwnerHandle, CellId), RuntimePublicSlotHandle>,
    pub sources: BTreeMap<OwnerHandle, FrozenResourceRef>,
}
impl RunSession {
    /// Trusted UI preparation supplies the validated frozen source and its declared public Slot IDs.
    pub fn declare_public_slots(
        &mut self,
        owner: OwnerHandle,
        source: FrozenResourceRef,
        slots: Vec<CellId>,
    ) -> RuntimeResult<Vec<RuntimePublicSlotHandle>> {
        let record = self.owners.get(self.run, owner)?;
        if record.kind != OwnerKind::Ui
            || record.state != OwnerState::Preparing
            || source.kind != ResourceKind::Ui
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "public slots declare only on a Preparing UI owner",
            ));
        }
        self.validate_resource(source)?;
        if self.instances.values().any(|instance| {
            instance.handle.owner == owner
                && instance
                    .source_resource
                    .is_some_and(|resource| resource != source)
        }) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "public UI slot source differs from its prepared behavior endpoint",
            ));
        }
        if self.public_slots.sources.contains_key(&owner) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "UI slot manifest is already declared",
            ));
        }
        if slots.len() > 256
            || self.public_slots.slots.len().saturating_add(slots.len()) > self.limits.objects
            || slots.iter().copied().collect::<BTreeSet<_>>().len() != slots.len()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public slot declaration count or identity is invalid",
            ));
        }
        if self
            .live_bytes()
            .saturating_add(slots.len() * std::mem::size_of::<RuntimePublicSlotHandle>())
            .saturating_add(std::mem::size_of::<(OwnerHandle, FrozenResourceRef)>())
            > self.limits.live_bytes
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public slot manifest cannot fit run capacity",
            ));
        }
        let handles = slots
            .into_iter()
            .map(|slot| RuntimePublicSlotHandle {
                owner,
                resource: source,
                slot,
                generation: 1,
            })
            .collect::<Vec<_>>();
        for handle in &handles {
            self.public_slots
                .slots
                .insert((owner, handle.slot), *handle);
        }
        self.public_slots.sources.insert(owner, source);
        Ok(handles)
    }
    pub fn public_slot(
        &self,
        owner: OwnerHandle,
        slot: CellId,
    ) -> RuntimeResult<RuntimePublicSlotHandle> {
        let handle = self
            .public_slots
            .slots
            .get(&(owner, slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "public slot is not declared by exact owner",
                )
            })?;
        self.validate_public_slot(handle)?;
        Ok(handle)
    }
    pub(crate) fn validate_public_slot(
        &self,
        handle: RuntimePublicSlotHandle,
    ) -> RuntimeResult<()> {
        let owner = self.owner_context(handle.owner)?;
        if owner.kind != OwnerKind::Ui
            || owner.state != OwnerState::Ready
            || handle.resource.kind != ResourceKind::Ui
            || self.public_slots.sources.get(&handle.owner) != Some(&handle.resource)
            || self.public_slots.slots.get(&(handle.owner, handle.slot)) != Some(&handle)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "public slot owner/source/id/generation is stale or private",
            ));
        }
        self.validate_resource(handle.resource)
    }
    pub fn observe_public_slots(
        &self,
        owner: OwnerHandle,
    ) -> RuntimeResult<Vec<RuntimePublicSlotHandle>> {
        self.owner_context(owner)?;
        self.public_slots
            .slots
            .values()
            .filter(|handle| handle.owner == owner)
            .map(|handle| {
                self.validate_public_slot(*handle)?;
                Ok(*handle)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn public_slot_requires_declared_exact_ui_source_owner_and_generation() {
        let raw = || SystemIdGenerator.generate::<OwnerId>().into_raw();
        let source = FrozenResourceRef {
            project: raw(),
            resource: raw(),
            kind: ResourceKind::Ui,
            version: ResourceVersion::Published { revision: raw() },
        };
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session.freeze_resources(vec![source]).unwrap();
        let mut host = NullHost;
        let a = session.create_owner(OwnerKind::Ui, None).unwrap();
        let b = session.create_owner(OwnerKind::Ui, None).unwrap();
        let slot = raw();
        let handle = session.declare_public_slots(a, source, vec![slot]).unwrap()[0];
        assert!(session.public_slot(a, slot).is_err());
        assert!(session.declare_public_slots(a, source, vec![slot]).is_err());
        session.mount_owner(a, &mut host).unwrap();
        session.mount_owner(b, &mut host).unwrap();
        assert_eq!(session.public_slot(a, slot).unwrap(), handle);
        assert!(
            session
                .public_value(&Value::Handle(RuntimeHandle::PublicSlot(handle)))
                .is_ok()
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::PublicSlot(RuntimePublicSlotHandle {
                    owner: b,
                    ..handle
                }))
                .is_err()
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::PublicSlot(RuntimePublicSlotHandle {
                    slot: raw(),
                    ..handle
                }))
                .is_err()
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::PublicSlot(RuntimePublicSlotHandle {
                    generation: 2,
                    ..handle
                }))
                .is_err()
        );
        assert!(
            session
                .validate_handle(RuntimeHandle::PublicSlot(RuntimePublicSlotHandle {
                    resource: FrozenResourceRef {
                        version: ResourceVersion::Published { revision: raw() },
                        ..source
                    },
                    ..handle
                }))
                .is_err()
        );
        session.close_owner(a, &mut host).unwrap();
        assert!(session.public_slot(a, slot).is_err());
        assert!(
            session
                .validate_handle(RuntimeHandle::PublicSlot(handle))
                .is_err()
        );
    }
    #[test]
    fn duplicate_or_over_budget_slot_manifest_is_atomic() {
        let raw = || SystemIdGenerator.generate::<OwnerId>().into_raw();
        let source = FrozenResourceRef {
            project: raw(),
            resource: raw(),
            kind: ResourceKind::Ui,
            version: ResourceVersion::Published { revision: raw() },
        };
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session.freeze_resources(vec![source]).unwrap();
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let slot = raw();
        assert!(
            session
                .declare_public_slots(owner, source, vec![slot, slot])
                .is_err()
        );
        assert!(session.public_slots.sources.is_empty());
        let before = session.live_bytes();
        session.limits.live_bytes = before;
        assert!(session.declare_public_slots(owner, source, vec![]).is_err());
        assert!(session.public_slots.sources.is_empty());
    }
}
