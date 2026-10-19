//! Test-only observations and finite fault injection. No mutable record maps escape.
use super::*;

#[derive(Clone)]
pub struct SceneRecordObservation {
    pub key: FrozenAssetKey,
    pub instance: Option<InstanceHandle>,
    pub source: SourceOwner,
    pub model_owner: OwnerHandle,
    pub objects: BTreeMap<cell_id::CellId, (RuntimeObjectHandle, Target)>,
    pub targets: BTreeMap<LocalSource, Target>,
    pub prefix: Option<PrefabInstanceId>,
    pub prepared_source: Arc<cell_resources::scene::SceneRuntimeSnapshot>,
    pub state_source: Option<Arc<cell_resources::scene::SceneRuntimeSnapshot>>,
    pub mounted: bool,
}
#[derive(Clone, Copy)]
pub struct SceneOwnerObservation {
    pub kind: OwnerKind,
    pub parent: Option<OwnerHandle>,
}
#[derive(Clone, Copy)]
pub struct ScenePendingObservation {
    pub sequence: u64,
    pub ticket: HostTaskHandle,
    pub service_owner: OwnerHandle,
}

#[derive(Clone, Copy)]
pub enum SceneHostFault {
    InstanceGeneration,
    SourceResource(cell_id::CellId),
    ModelOwnerGeneration,
    OwnerKind(OwnerKind),
    ObjectGenerations,
    DropObject(RuntimeObjectHandle),
    Unmounted,
    ObjectTarget { from: Target, to: Target },
    StateSourceStamp,
}
impl RuntimeSceneHost {
    pub fn test_record(&self, owner: OwnerHandle) -> Option<SceneRecordObservation> {
        let r = self.records.get(&owner)?;
        Some(SceneRecordObservation {
            key: r.key,
            instance: r.instance,
            source: r.source,
            model_owner: r.model_owner,
            objects: r.objects.clone(),
            targets: r.targets.clone(),
            prefix: r.prefix,
            prepared_source: r.prepared.source.clone(),
            state_source: r.state.as_ref().map(|state| state.source().clone()),
            mounted: r.mounted,
        })
    }
    pub fn test_owner(&self, owner: OwnerHandle) -> Option<SceneOwnerObservation> {
        self.owners.get(&owner).map(|r| SceneOwnerObservation {
            kind: r.kind,
            parent: r.parent,
        })
    }
    pub fn test_record_owners(&self) -> Vec<OwnerHandle> {
        self.records.keys().copied().collect()
    }
    pub fn test_record_count(&self) -> usize {
        self.records.len()
    }
    pub fn test_has_record(&self, owner: OwnerHandle) -> bool {
        self.records.contains_key(&owner)
    }
    pub fn test_pending(&self) -> Vec<ScenePendingObservation> {
        self.pending
            .iter()
            .map(|p| ScenePendingObservation {
                sequence: p.sequence,
                ticket: p.ticket,
                service_owner: p.service_owner,
            })
            .collect()
    }
    pub fn test_active(&self) -> Option<OwnerHandle> {
        self.active
    }
    pub fn test_debug_scope(&self) -> Option<InvocationScope> {
        self.debug_scope
    }
    pub fn test_prepared_count(&self) -> usize {
        self.prepared.len()
    }
    pub fn test_state(&self, owner: OwnerHandle) -> Option<&RuntimeSceneState> {
        self.state(owner).ok()
    }
    pub fn test_inject(&mut self, owner: OwnerHandle, fault: SceneHostFault) -> Result<()> {
        if let SceneHostFault::OwnerKind(kind) = fault {
            self.owners
                .get_mut(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?
                .kind = kind;
            return Ok(());
        }
        let record = self
            .records
            .get_mut(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        match fault {
            SceneHostFault::InstanceGeneration => {
                let instance = record
                    .instance
                    .as_mut()
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                instance.generation = instance
                    .generation
                    .checked_add(1)
                    .ok_or(RuntimeSceneHostError::Budget)?;
            }
            SceneHostFault::SourceResource(resource) => record.source.resource = resource,
            SceneHostFault::ModelOwnerGeneration => {
                record.model_owner.generation = record
                    .model_owner
                    .generation
                    .checked_add(1)
                    .ok_or(RuntimeSceneHostError::Budget)?
            }
            SceneHostFault::ObjectGenerations => {
                for (object, _) in record.objects.values_mut() {
                    object.generation = object
                        .generation
                        .checked_add(1)
                        .ok_or(RuntimeSceneHostError::Budget)?;
                }
            }
            SceneHostFault::DropObject(object) => {
                record.objects.retain(|_, (actual, _)| *actual != object)
            }
            SceneHostFault::Unmounted => record.mounted = false,
            SceneHostFault::ObjectTarget { from, to } => {
                for (_, target) in record.objects.values_mut() {
                    if *target == from {
                        *target = to;
                    }
                }
            }
            SceneHostFault::StateSourceStamp => {
                let state = record
                    .state
                    .as_ref()
                    .ok_or(RuntimeSceneHostError::NotReady)?;
                let mut source = state.source().as_ref().clone();
                let identity = source
                    .source_identity
                    .as_mut()
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                identity.source_stamp = db::BlobId::for_bytes(b"test-only changed source stamp");
                record.state = Some(RuntimeSceneState::new(Arc::new(source)).map_err(preparation)?);
            }
            SceneHostFault::OwnerKind(_) => unreachable!(),
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct SourceAllocationProbe {
    inner: SourceAllocationBudget,
}
impl SourceAllocationProbe {
    pub const MAX_BYTES: u64 = SourceAllocationBudget::MAX_BYTES;
    pub const MAX_SOURCES: usize = SourceAllocationBudget::MAX_SOURCES;
    pub fn allocation(&mut self, address: usize, bytes: u64) -> Result<()> {
        self.inner
            .allocation(address, bytes)
            .map_err(source_budget_error)
    }
    pub fn source(
        &mut self,
        source: &Arc<cell_resources::scene::SceneRuntimeSnapshot>,
    ) -> Result<()> {
        self.inner.source(source).map_err(source_budget_error)
    }
    pub fn source_count(&self) -> usize {
        self.inner.source_count()
    }
    pub fn retained_bytes(&self) -> u64 {
        self.inner.retained_bytes()
    }
    pub fn allocation_count(&self) -> usize {
        self.inner.allocation_count()
    }
}
pub fn append_prefab_projection_for_test(
    output: &mut cell_3d::projection::SceneProjection,
    source: &cell_3d::projection::SceneProjection,
    instance: PrefabInstanceId,
) -> Result<()> {
    super::append_prefab_projection(output, source, instance)
}

#[derive(Clone, Copy, Default)]
pub struct VolumeUsage {
    pub count: usize,
    pub bytes: usize,
    pub ray_steps: usize,
}
pub fn check_effect_totals_for_test(
    instances: usize,
    particles: usize,
    surfaces: usize,
    volumes: VolumeUsage,
    limits: render::effects::EffectRenderLimits,
) -> Result<()> {
    super::check_effect_totals(
        instances,
        particles,
        surfaces,
        super::VolumeFrameUsage {
            count: volumes.count,
            bytes: volumes.bytes,
            ray_steps: volumes.ray_steps,
        },
        limits,
    )
}
pub fn allocate_effect_identity_for_test(
    ids: &mut BTreeMap<(OwnerHandle, u64), u64>,
    next: &mut u64,
    owner: OwnerHandle,
    local: u64,
) -> Result<u64> {
    super::allocate_effect_identity(ids, next, owner, local)
}
pub fn seek_error_for_test(
    error: crate::scene::runtime_overrides::RuntimeAnimatorSeekError,
) -> LibraryCallError {
    super::library_animator::seek_error(error)
}
impl RuntimeSceneHost {
    pub fn test_animator_seek_then_reject(
        &mut self,
        owner: OwnerHandle,
        target: ProjectedComponentId,
        seconds: f64,
    ) -> std::result::Result<(), LibraryCallError> {
        self.mutate_state_with_error(
            owner,
            |state| {
                state
                    .animator_seek_checked(target, seconds)
                    .map_err(super::library_animator::seek_error)?;
                Err(LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.animator.test_budget",
                    "test-only failure after original seek",
                ))
            },
            super::library_animator::host_error,
        )
    }
}

pub fn statically_writes_camera_for_test(
    program: &CompiledProgram,
    plan: &InstanceBindingPlan,
    entity: SceneEntityId,
) -> bool {
    super::statically_writes_camera(program, plan, entity)
}
