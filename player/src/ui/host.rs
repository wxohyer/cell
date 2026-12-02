//! Frozen UI runtime host. It owns live UI instances, never a Project writer or author view.
use super::runtime_instance::{
    RuntimeInputGate, RuntimeInputLease, RuntimeUiEvent, RuntimeUiEventKind, RuntimeUiFrame,
    RuntimeUiInstance as GenericRuntimeUiInstance,
};
use crate::{
    ApplicationHost,
    prepared::{
        FrozenAssetKey, PlayerRunAsset as FrozenRunAsset, PreparedPlayerInput as PreparedRunInput,
        frozen_reference,
    },
};
use blueprint::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
use cell_ui::UiNodeId;
use eui::{
    SharedFontAtlas, SharedImageAtlas, Theme, UiEventKind, UiInput, UiScene, UiValue,
    WidgetFactoryRegistry,
};
use math::Vec2;
use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    sync::Arc,
};
type RuntimeUiInstance = GenericRuntimeUiInstance<FrozenResourceRef>;

mod accessibility;
mod input_frame;
mod plot;
pub use input_frame::{RuntimeUiInputBatch, RuntimeUiInputDisposition, RuntimeUiInputStep};
mod library_number;
mod resource_input;
mod resource_mount;
mod resource_navigation;
pub use resource_mount::RuntimeUiStaticChildPlan;

#[derive(Clone, Copy, Debug)]
pub struct RuntimeUiHostLimits {
    pub instances: usize,
    pub pending: usize,
    pub source_bytes: usize,
    pub diagnostics: usize,
    pub nodes: usize,
    pub depth: usize,
}
impl Default for RuntimeUiHostLimits {
    fn default() -> Self {
        Self {
            instances: 64,
            pending: 256,
            source_bytes: 64 * 1024 * 1024,
            diagnostics: 64,
            nodes: 20_000,
            depth: 32,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeUiHostError {
    Unsupported,
    InvalidHandle,
    NotReady,
    Paused,
    RegionUnknown,
    RegionBusy,
    Budget,
    InvalidValue,
    SensitiveValueUnsupported,
    Driver(String),
    Runtime(String),
}
impl fmt::Display for RuntimeUiHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Driver(message) => write!(f, "UiDriver: {message}"),
            Self::Runtime(message) => write!(f, "UiRuntime: {message}"),
            other => write!(f, "UiHost.{other:?}"),
        }
    }
}
impl std::error::Error for RuntimeUiHostError {}
type Result<T> = std::result::Result<T, RuntimeUiHostError>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeUiInputLease {
    pub owner: OwnerHandle,
    pub region_generation: u64,
    pub driver: RuntimeInputLease,
}
/// Runtime focus request; this never activates a platform window.
pub type RuntimeUiFocusIntent = RuntimeUiInputLease;
#[derive(Clone, Debug)]
pub struct RuntimeUiRenderable {
    pub owner: OwnerHandle,
    pub asset: FrozenAssetKey,
    pub root: UiNodeId,
    pub region: String,
    pub mount_generation: u64,
}
#[derive(Default, Debug)]
pub struct RuntimeUiPumpReport {
    pub created: usize,
    pub mounted: usize,
    pub closed: usize,
    pub errors: Vec<RuntimeUiHostError>,
}
struct OwnerMeta {
    kind: OwnerKind,
    parent: Option<OwnerHandle>,
}
struct UiRecord {
    plots: BTreeMap<UiNodeId, plot::PlotState>,
    key: FrozenAssetKey,
    root: UiNodeId,
    source: SourceOwner,
    binding_owner: Option<BindingOwner>,
    driver: RuntimeUiInstance,
    instance: Option<InstanceHandle>,
    objects: BTreeMap<UiNodeId, RuntimeObjectHandle>,
    region: Option<(String, u64)>,
    mount_pending: bool,
    close_pending: bool,
    bytes: usize,
    nodes: usize,
    internal_mount: Option<resource_mount::InternalMount>,
    children_prepared: bool,
    public_slots: BTreeMap<cell_ui::UiPublicSlotId, RuntimePublicSlotHandle>,
}
impl UiRecord {
    fn mount_generation(&self) -> Option<u64> {
        self.region
            .as_ref()
            .map(|(_, generation)| *generation)
            .or_else(|| self.internal_mount.as_ref().map(|mount| mount.generation))
    }
}
#[derive(Default)]
struct Region {
    size: Vec2,
    generation: u64,
    occupant: Option<OwnerHandle>,
    reserved: Option<OwnerHandle>,
}
#[cfg(any(test, not(target_arch = "wasm32")))]
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiRegionObservation {
    pub run: RunId,
    pub name: String,
    pub generation: u64,
    pub size: Vec2,
    pub available: bool,
    pub occupant: Option<OwnerHandle>,
    pub reserved: Option<OwnerHandle>,
}
enum PumpEffect {
    Created,
    Mounted,
    Closed,
}
pub struct RuntimeUiInstallPlan {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub ticket: HostTaskHandle,
    pub key: FrozenAssetKey,
    pub resource: FrozenResourceRef,
    pub overrides: BTreeMap<blueprint_definition::VariableId, Value>,
}
pub struct RuntimeUiMountPlan {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub owner: OwnerHandle,
    pub region: String,
    pub generation: u64,
}
pub struct RuntimeUiClosePlan {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub owner: OwnerHandle,
}
/// Move-only requests. The composition root consumes each at one Host safe point.
/// A plan is not a newly executed side effect and carries no author mutation port.
pub enum RuntimeUiPlan {
    Create(RuntimeUiInstallPlan),
    Mount(RuntimeUiMountPlan),
    Close(RuntimeUiClosePlan),
}
impl RuntimeUiPlan {
    pub fn effect_identity(&self) -> DebugInstallIdentity {
        let (scope, call, ticket) = match self {
            Self::Create(p) => (p.scope, p.call.clone(), Some(p.ticket)),
            Self::Mount(p) => (p.scope, p.call.clone(), None),
            Self::Close(p) => (p.scope, p.call.clone(), None),
        };
        DebugInstallIdentity {
            scope,
            call,
            ticket,
        }
    }
    pub fn scope(&self) -> InvocationScope {
        match self {
            Self::Create(p) => p.scope,
            Self::Mount(p) => p.scope,
            Self::Close(p) => p.scope,
        }
    }
}
type Pending = RuntimeUiPlan;
/// A single frozen closure and registered region table. All objects use runtime owner generations.
pub struct RuntimeUiHost {
    world_regions: BTreeMap<OwnerHandle, String>,
    world_input: super::world_input::WorldInput,
    plot_cursor: usize,
    input: Arc<PreparedRunInput>,
    preparation_error: Option<String>,
    accessibility_namespace: eui::WidgetId,
    canonical_accessibility_actions: VecDeque<accessibility::QueuedAccessibilityAction>,
    canonical_region_capture: BTreeMap<OwnerHandle, (bool, bool)>,
    canonical_focused_region: Option<OwnerHandle>,
    canonical_window_focused: bool,
    canonical_clipboard_completions: VecDeque<(OwnerHandle, eui::ClipboardCompletion)>,
    registry: WidgetFactoryRegistry,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    theme: Theme,
    limits: RuntimeUiHostLimits,
    owners: BTreeMap<OwnerHandle, OwnerMeta>,
    ui: BTreeMap<OwnerHandle, UiRecord>,
    regions: BTreeMap<String, Region>,
    pending: VecDeque<Pending>,
    focus_intents: VecDeque<RuntimeUiFocusIntent>,
    diagnostics: VecDeque<RuntimeUiHostError>,
    logs: VecDeque<String>,
    mount_target: Option<(OwnerHandle, String)>,
    debug_scope: Option<InvocationScope>,
    host_gate: RuntimeInputGate,
    staged_children: BTreeMap<OwnerHandle, (OwnerHandle, RuntimeUiStaticChildPlan)>,
    focused_leaf: BTreeMap<OwnerHandle, OwnerHandle>,
    internal_capture: BTreeMap<OwnerHandle, RuntimeUiInputLease>,
    invalidated_captures: std::collections::BTreeSet<OwnerHandle>,
    last_pointers: BTreeMap<(OwnerHandle, UiNodeId), eui::PointerState>,
    deferred_frames: VecDeque<(OwnerHandle, RuntimeUiFrame)>,
    content_mounts: BTreeMap<(OwnerHandle, UiNodeId), resource_mount::ContentMount>,
}
impl RuntimeUiHost {
    pub fn new(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
    ) -> Self {
        Self::new_with_window_focus(input, registry, font, images, theme, true)
    }
    /// Seed only a newly constructed Host from the platform's actual focus.
    /// No existing Host/Owner can be passed here to reset an input epoch.
    pub fn new_with_window_focus(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        initial_window_focused: bool,
    ) -> Self {
        Self::with_limits_and_window_focus(
            input,
            registry,
            font,
            images,
            theme,
            Default::default(),
            initial_window_focused,
        )
    }
    pub fn with_limits(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        limits: RuntimeUiHostLimits,
    ) -> Self {
        Self::with_limits_and_window_focus(input, registry, font, images, theme, limits, true)
    }
    fn with_limits_and_window_focus(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        limits: RuntimeUiHostLimits,
        initial_window_focused: bool,
    ) -> Self {
        Self {
            plot_cursor: 0,
            input,
            preparation_error: None,
            accessibility_namespace: eui::WidgetId::new_v4(),
            canonical_accessibility_actions: VecDeque::new(),
            world_regions: BTreeMap::new(),
            world_input: Default::default(),
            canonical_region_capture: BTreeMap::new(),
            canonical_focused_region: None,
            canonical_window_focused: initial_window_focused,
            canonical_clipboard_completions: VecDeque::new(),
            registry,
            font,
            images,
            theme,
            limits,
            owners: BTreeMap::new(),
            ui: BTreeMap::new(),
            regions: ["main", "left", "right"]
                .into_iter()
                .map(|name| (name.into(), Region::default()))
                .collect(),
            pending: VecDeque::new(),
            focus_intents: VecDeque::new(),
            diagnostics: VecDeque::new(),
            logs: VecDeque::new(),
            mount_target: None,
            debug_scope: None,
            host_gate: RuntimeInputGate::Running,
            staged_children: BTreeMap::new(),
            focused_leaf: BTreeMap::new(),
            internal_capture: BTreeMap::new(),
            invalidated_captures: Default::default(),
            last_pointers: BTreeMap::new(),
            content_mounts: BTreeMap::new(),
            deferred_frames: VecDeque::new(),
        }
    }
    /// A failed author/loader preparation is a permanently rejected candidate.
    /// It can never enter an owner lifecycle or execute work using partial data.
    pub fn reject_prepared_input(&mut self, error: String) {
        self.preparation_error = Some(error);
    }
    pub fn instance_count(&self) -> usize {
        self.ui.len()
    }
    pub fn set_node_budget(&mut self, count: usize) {
        self.limits.nodes = count;
    }
    pub fn set_source_byte_budget(&mut self, bytes: usize) {
        self.limits.source_bytes = bytes;
    }
    pub fn owner_region(&self, owner: OwnerHandle) -> Result<Option<(String, u64)>> {
        Ok(self.record(owner)?.region.clone())
    }
    pub fn input_captures(&self) -> BTreeMap<OwnerHandle, RuntimeUiInputLease> {
        self.internal_capture.clone()
    }
    pub fn invalidated_capture_owners(&self) -> Vec<OwnerHandle> {
        self.invalidated_captures.iter().copied().collect()
    }
    pub fn current_debug_scope(&self) -> Option<InvocationScope> {
        self.debug_scope
    }
    pub fn current_input_gate(&self) -> RuntimeInputGate {
        self.host_gate
    }
    pub fn active_mount_target(&self) -> Option<(OwnerHandle, String)> {
        self.mount_target.clone()
    }
    pub fn mounted_content_geometry(&self) -> Vec<super::resource_proxy::UiResourceProxyGeometry> {
        self.content_mounts
            .values()
            .map(|mount| mount.view.geometry())
            .collect()
    }
    pub fn focus_composed_root(&mut self, owner: OwnerHandle) -> Result<()> {
        let target = self.main_target(owner)?;
        self.focus_leaf(owner, Some(target))
    }
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn inject_pending_close(
        &mut self,
        scope: InvocationScope,
        call: EffectCallId,
        owner: OwnerHandle,
    ) -> Result<()> {
        self.enqueue(Pending::Close(RuntimeUiClosePlan { scope, call, owner }))
    }
    pub fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        if site.project != self.input.frozen.project.into_raw()
            || site.asset != asset.key.asset.into_raw()
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        // Materialization validates exact frozen bytes. Code identity is never
        // used as the physical UI binding owner.
        self.prepare_asset(owner, asset)?;
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        if record.driver.binding_slot() != Some(site.slot.into_raw()) {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.binding_owner = Some(site);
        record.source.project = site.project;
        record.source.resource = site.asset;
        Ok(record
            .driver
            .node_ids()
            .into_iter()
            .map(|node| OwnerLocalSource {
                owner: site,
                kind: ObjectKind::UiWidget,
                object: node.into_raw(),
            })
            .collect())
    }
    pub fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        let site = record
            .binding_owner
            .ok_or(RuntimeUiHostError::InvalidHandle.to_string())?;
        let nodes = record.driver.node_ids();
        let mut mapped = BTreeMap::new();
        for (source, handle) in objects {
            let node = UiNodeId::from_raw(source.object);
            if source.owner != site
                || source.kind != ObjectKind::UiWidget
                || handle.owner != owner
                || handle.kind != ObjectKind::UiWidget
                || !nodes.contains(&node)
                || mapped.insert(node, *handle).is_some()
            {
                return Err(RuntimeUiHostError::InvalidHandle.to_string());
            }
        }
        if mapped.len() != nodes.len() {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.objects = mapped;
        Ok(())
    }
    pub fn frozen_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    pub(crate) fn surface_view_offset(&self, owner: OwnerHandle, view: UiNodeId) -> Option<Vec2> {
        Some(
            self.target_rect(resource_input::Target { owner, view }, 0)
                .ok()?
                .min,
        )
    }
    fn valid_world_hit(
        &self,
        hit: super::world_input::WorldPointerHit,
    ) -> Option<super::world_input::WorldPointerHit> {
        if self.world_input.is_captured() {
            return Some(hit);
        }
        let driver = self.driver(hit.owner).ok()?;
        let (view, boundary) = driver.surface_view(hit.node)?;
        let scene = driver.view_scene(view)?;
        if scene.surface_output(boundary)?.hit_revision != hit.hit_revision {
            return None;
        }
        let point = hit.point - self.surface_view_offset(hit.owner, view)?;
        scene.hit_within(boundary, point).then_some(hit)
    }
    pub fn world_pointer_at(&mut self, p: Vec2) -> Option<super::world_input::WorldPointerHit> {
        let hit = self.world_input.hit(p)?;
        self.valid_world_hit(hit)
    }
    fn world_ray_at(
        &mut self,
        ray: Option<cell_3d::picking::PickRay>,
    ) -> Option<super::world_input::WorldPointerHit> {
        let hit = self.world_input.sample_ray(ray)?;
        self.valid_world_hit(hit)
    }
    pub fn world_input(&mut self) -> &mut super::world_input::WorldInput {
        &mut self.world_input
    }
    pub fn world_ui_caret(&self, owner: OwnerHandle, point: Vec2) -> Option<Vec2> {
        self.world_input.caret(owner, point)
    }
    pub fn world_ui_size(&self, owner: OwnerHandle) -> Option<Vec2> {
        self.regions
            .get(self.world_regions.get(&owner)?)
            .map(|r| r.size)
    }
    pub fn world_ui_owners(&self) -> impl Iterator<Item = OwnerHandle> + '_ {
        self.world_regions.keys().copied()
    }
    pub(crate) fn begin_world_mount(&mut self, owner: OwnerHandle, extent: [u32; 2]) -> Result<()> {
        if self.world_regions.len() >= self.limits.instances || self.mount_target.is_some() {
            return Err(RuntimeUiHostError::Budget);
        }
        let name = format!("$surface/{owner:?}");
        self.regions.insert(
            name.clone(),
            Region {
                size: Vec2::new(extent[0] as f32, extent[1] as f32),
                generation: 0,
                occupant: None,
                reserved: Some(owner),
            },
        );
        self.mount_target = Some((owner, name.clone()));
        self.world_regions.insert(owner, name);
        Ok(())
    }
    /// Collect detached and embedded widget scenes for the window GPU scheduler.
    pub fn export_gpu_plans(&self, plans: &mut Vec<eui::UiSurfacePlan>) {
        for record in self
            .ui
            .values()
            .filter(|r| !r.close_pending && (r.region.is_some() || r.internal_mount.is_some()))
        {
            for view in record.driver.view_roots() {
                if let Some(scene) = record.driver.view_scene(view) {
                    plans.extend_from_slice(scene.surface_plans());
                }
            }
        }
    }
    pub fn accept_gpu_surface(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.ui
            .values_mut()
            .any(|r| r.driver.set_surface_ready(image, generation, ready))
    }

    /// The display host replaced its renderer and all detached texture allocations.
    pub fn invalidate_gpu_surface_residency(&mut self) {
        for record in self.ui.values_mut() {
            record.driver.invalidate_surface_residency();
        }
    }

    pub fn renderables(&self) -> Vec<RuntimeUiRenderable> {
        self.ui
            .iter()
            .filter(|(owner, _)| !self.world_regions.contains_key(owner))
            .filter_map(|(owner, record)| {
                record
                    .region
                    .as_ref()
                    .filter(|_| !record.close_pending)
                    .map(|(region, generation)| RuntimeUiRenderable {
                        owner: *owner,
                        asset: record.key,
                        root: record.root,
                        region: region.clone(),
                        mount_generation: *generation,
                    })
            })
            .collect()
    }
    /// Read the registered table, including empty and pending mount regions.
    /// The caller authorizes the exact Run's frozen resource closure.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn observe_regions(&self, run: RunId) -> Result<Vec<RuntimeUiRegionObservation>> {
        if self.owners.keys().any(|owner| owner.run != run)
            || self.regions.values().any(|region| {
                region
                    .occupant
                    .into_iter()
                    .chain(region.reserved)
                    .any(|owner| owner.run != run)
            })
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        Ok(self
            .regions
            .iter()
            .map(|(name, region)| RuntimeUiRegionObservation {
                run,
                name: name.clone(),
                generation: region.generation,
                size: region.size,
                available: region.occupant.is_none() && region.reserved.is_none(),
                occupant: region.occupant,
                reserved: region.reserved,
            })
            .collect())
    }
    pub fn scene(&self, owner: OwnerHandle) -> Result<&UiScene> {
        Ok(self.record(owner)?.driver.main_scene())
    }
    pub fn blur_owner(&mut self, owner: OwnerHandle) -> Result<()> {
        if let Some(leaf) = self.focused_leaf.remove(&owner)
            && leaf != owner
        {
            self.record_mut(leaf)?
                .driver
                .set_host_focus(false)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        }
        self.internal_capture.remove(&owner);
        self.record_mut(owner)?
            .driver
            .set_host_focus(false)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))
    }
    pub fn finish_input_batch(&mut self, owner: OwnerHandle) -> Result<()> {
        self.record_mut(owner)?.driver.finish_input_batch();
        Ok(())
    }
    pub fn composition_lease(&self, owner: OwnerHandle) -> Result<Option<RuntimeUiInputLease>> {
        let record = self.record(owner)?;
        let generation = record
            .mount_generation()
            .ok_or(RuntimeUiHostError::NotReady)?;
        Ok(record
            .driver
            .composition_lease()
            .map(|driver| RuntimeUiInputLease {
                owner,
                region_generation: generation,
                driver,
            }))
    }
    pub fn driver(&self, owner: OwnerHandle) -> Result<&RuntimeUiInstance> {
        Ok(&self.record(owner)?.driver)
    }
    pub fn driver_mut(&mut self, owner: OwnerHandle) -> Result<&mut RuntimeUiInstance> {
        Ok(&mut self.record_mut(owner)?.driver)
    }
    pub fn behavior_instance(&self, owner: OwnerHandle) -> Result<Option<InstanceHandle>> {
        Ok(self.record(owner)?.instance)
    }
    pub fn owner_asset(&self, owner: OwnerHandle) -> Result<FrozenAssetKey> {
        Ok(self.record(owner)?.key)
    }
    pub fn widget_handle(&self, owner: OwnerHandle, node: UiNodeId) -> Result<RuntimeObjectHandle> {
        self.record(owner)?
            .objects
            .get(&node)
            .copied()
            .ok_or(RuntimeUiHostError::InvalidHandle)
    }
    pub fn diagnostics(&self) -> impl Iterator<Item = &RuntimeUiHostError> {
        self.diagnostics.iter()
    }
    pub fn logs(&self) -> impl Iterator<Item = &str> {
        self.logs.iter().map(String::as_str)
    }
    pub fn take_focus_intents(&mut self) -> Vec<RuntimeUiFocusIntent> {
        self.focus_intents.drain(..).collect()
    }
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
    pub fn owner_metadata(&self) -> Vec<(OwnerHandle, OwnerKind, Option<OwnerHandle>)> {
        self.owners
            .iter()
            .map(|(owner, meta)| (*owner, meta.kind, meta.parent))
            .collect()
    }
    fn diagnose(&mut self, error: RuntimeUiHostError) {
        if self.diagnostics.len() == self.limits.diagnostics {
            self.diagnostics.pop_front();
        }
        if self.limits.diagnostics > 0 {
            self.diagnostics.push_back(error);
        }
    }
    fn record(&self, owner: OwnerHandle) -> Result<&UiRecord> {
        self.ui.get(&owner).ok_or(RuntimeUiHostError::InvalidHandle)
    }
    fn record_mut(&mut self, owner: OwnerHandle) -> Result<&mut UiRecord> {
        self.ui
            .get_mut(&owner)
            .ok_or(RuntimeUiHostError::InvalidHandle)
    }
    fn caller(&self, scope: &InvocationScope) -> Result<()> {
        if let Some(error) = &self.preparation_error {
            return Err(RuntimeUiHostError::Driver(error.clone()));
        }
        scope
            .validate()
            .map_err(|_| RuntimeUiHostError::InvalidHandle)?;
        if !self.owners.contains_key(&scope.owner) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        Ok(())
    }
    pub fn effect_scope(&self, scope: &InvocationScope) -> Result<()> {
        self.caller(scope)?;
        if self.host_gate != RuntimeInputGate::Running && self.debug_scope != Some(*scope) {
            return Err(RuntimeUiHostError::Paused);
        }
        Ok(())
    }
    fn admit_value_budget(&mut self, owner: OwnerHandle) -> Result<()> {
        let base = self
            .ui
            .values()
            .map(|r| r.bytes)
            .sum::<usize>()
            .saturating_add(
                self.canonical_clipboard_completions
                    .iter()
                    .map(|(_, value)| input_frame::completion_bytes(value))
                    .sum::<usize>(),
            );
        let others = self
            .ui
            .iter()
            .filter(|(candidate, _)| **candidate != owner)
            .map(|(_, r)| r.driver.retained_value_bytes().saturating_mul(2))
            .sum::<usize>();
        let remaining = self
            .limits
            .source_bytes
            .checked_sub(base.saturating_add(others))
            .ok_or(RuntimeUiHostError::Budget)?
            / 2;
        self.record_mut(owner)?
            .driver
            .set_state_budget(remaining)
            .map_err(|_| RuntimeUiHostError::Budget)
    }
    fn resource_key(&self, resource: FrozenResourceRef) -> Result<FrozenAssetKey> {
        if resource.kind != ResourceKind::Ui {
            return Err(RuntimeUiHostError::Unsupported);
        }
        for key in self.input.frozen.assets.keys() {
            if frozen_reference(&self.input.frozen, key.asset, key.pinned).ok() == Some(resource) {
                return Ok(*key);
            }
        }
        Err(RuntimeUiHostError::InvalidHandle)
    }
    fn ui_owner(&self, scope: &InvocationScope, value: &Value) -> Result<OwnerHandle> {
        self.caller(scope)?;
        let owner = match value {
            Value::Handle(RuntimeHandle::Owner(owner)) => *owner,
            Value::Handle(RuntimeHandle::Instance(instance)) => {
                let record = self.record(instance.owner)?;
                if record.instance != Some(*instance) {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                instance.owner
            }
            _ => return Err(RuntimeUiHostError::InvalidHandle),
        };
        let meta = self
            .owners
            .get(&owner)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        if meta.kind != OwnerKind::Ui
            || owner.run != scope.run
            || (scope.owner != owner && meta.parent != Some(scope.owner))
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        self.record(owner)?;
        Ok(owner)
    }
    fn widget_target(
        &self,
        scope: &InvocationScope,
        value: &Value,
    ) -> Result<(OwnerHandle, UiNodeId)> {
        self.caller(scope)?;
        let Value::Handle(RuntimeHandle::Object(handle)) = value else {
            return Err(RuntimeUiHostError::InvalidHandle);
        };
        if handle.owner != scope.owner || handle.kind != ObjectKind::UiWidget {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let record = self.record(handle.owner)?;
        let node = record
            .objects
            .iter()
            .find(|(_, candidate)| *candidate == handle)
            .map(|(node, _)| *node)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        Ok((handle.owner, node))
    }
    pub fn reserve_mount(&mut self, owner: OwnerHandle, region: &str) -> Result<u64> {
        let record = self.record(owner)?;
        if record.region.is_some() || record.mount_pending || record.close_pending {
            return Err(RuntimeUiHostError::NotReady);
        }
        let region_record = self
            .regions
            .get_mut(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        if region_record.occupant.is_some() || region_record.reserved.is_some() {
            return Err(RuntimeUiHostError::RegionBusy);
        }
        region_record.reserved = Some(owner);
        let generation = region_record.generation;
        self.record_mut(owner)?.mount_pending = true;
        Ok(generation)
    }
    fn enqueue(&mut self, pending: Pending) -> Result<()> {
        if self.pending.len() >= self.limits.pending {
            return Err(RuntimeUiHostError::Budget);
        }
        self.pending.push_back(pending);
        Ok(())
    }
    pub fn input_lease(&self, owner: OwnerHandle) -> Result<RuntimeUiInputLease> {
        let record = self.record(owner)?;
        let generation = record
            .mount_generation()
            .ok_or(RuntimeUiHostError::NotReady)?;
        if record.close_pending {
            return Err(RuntimeUiHostError::NotReady);
        }
        Ok(RuntimeUiInputLease {
            owner,
            region_generation: generation,
            driver: record.driver.input_lease(),
        })
    }
    fn retire_unconsumed_input(&mut self) {
        // Retire only unconsumed input from the previous interaction epoch.
        // VM events, installation/task receipts and their unknown outcomes
        // have independent protocols and are deliberately left untouched.
        self.canonical_accessibility_actions.clear();
        self.canonical_clipboard_completions.clear();
        self.canonical_region_capture.clear();
        self.canonical_focused_region = None;
        self.focus_intents.clear();
        self.retire_internal_capture(|_, _| true);
        self.last_pointers.clear();
        for (_, frame) in &mut self.deferred_frames {
            frame.events.clear();
            frame.frame.actions.clear();
            frame.frame.ui_events.clear();
            frame.frame.clipboard_requests.clear();
            frame.frame.clipboard_text = None;
            frame.frame.ime_position = None;
        }
        // Reports acknowledge already consumed platform work; retain those
        // even though their former input batch can no longer be replayed.
        self.deferred_frames
            .retain(|(_, frame)| !frame.frame.clipboard_reports.is_empty());
    }
    pub fn synchronize_gate(&mut self, state: RunState) -> Result<()> {
        let gate = if state == RunState::Paused {
            RuntimeInputGate::Paused
        } else if matches!(
            state,
            RunState::Stopped | RunState::Faulted | RunState::Completed
        ) {
            RuntimeInputGate::Closing
        } else {
            RuntimeInputGate::Running
        };
        if self.host_gate != gate && gate != RuntimeInputGate::Running {
            self.retire_unconsumed_input();
        }
        self.host_gate = gate;
        for record in self.ui.values_mut() {
            let gate = if record.close_pending {
                RuntimeInputGate::Closing
            } else if record.region.is_none() && record.internal_mount.is_none() {
                RuntimeInputGate::Paused
            } else {
                gate
            };
            record
                .driver
                .set_input_gate(gate)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        }
        Ok(())
    }
    pub fn update_with_lease(
        &mut self,
        session: &mut RunSession,
        size: Vec2,
        input: UiInput,
        event: Option<UiEventKind>,
        lease: RuntimeUiInputLease,
    ) -> Result<RuntimeUiFrame> {
        self.synchronize_gate(session.observe().state)?;
        if session.observe().state != RunState::Running {
            return Err(RuntimeUiHostError::Paused);
        }
        session
            .validate_handle(RuntimeHandle::Owner(lease.owner))
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        self.update_composed_input(session, size, input, event, lease)
    }
    fn update_driver_input(
        &mut self,
        session: &mut RunSession,
        size: Vec2,
        input: UiInput,
        event: Option<UiEventKind>,
        lease: RuntimeUiInputLease,
        pointer_only: bool,
    ) -> Result<RuntimeUiFrame> {
        self.admit_value_budget(lease.owner)?;
        let record = self.record_mut(lease.owner)?;
        if record.close_pending || record.mount_generation() != Some(lease.region_generation) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let frame = if pointer_only {
            record
                .driver
                .update_pointer_view(lease.driver.view(), size, input, event, lease.driver)
        } else {
            record
                .driver
                .update_view(lease.driver.view(), size, input, event, lease.driver)
        }
        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        self.route_frame_events(session, lease.owner, &frame)?;
        Ok(frame)
    }
    fn route_frame_events(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
        frame: &RuntimeUiFrame,
    ) -> Result<()> {
        let record = self.record(owner)?;
        let source = record.source;
        let instance = record.instance;
        let nodes = record.objects.keys().copied().collect::<Vec<_>>();
        if let Some(instance) = instance
            && !frame.events.is_empty()
        {
            session
                .invalidate_host_state(instance)
                .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        }
        for event in &frame.events {
            if !nodes.contains(&event.source) {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if event.kind == RuntimeUiEventKind::PlotViewRequested {
                self.plot_intent(owner, event)?;
                continue;
            }
            if let Some(instance) = instance
                && let Err(error) = self.route_event(session, instance, source, event)
            {
                let _ = session.report_host_failure(instance, format!("UI事件分发失败：{error}"));
                self.diagnose(error);
            }
        }
        Ok(())
    }
    fn route_event(
        &mut self,
        session: &mut RunSession,
        instance: InstanceHandle,
        source: SourceOwner,
        event: &RuntimeUiEvent,
    ) -> Result<()> {
        let name = match event.kind {
            RuntimeUiEventKind::Activated => "ui.activate",
            RuntimeUiEventKind::ValueChanged => "ui.value_changed",
            RuntimeUiEventKind::Submitted => "ui.submitted",
            RuntimeUiEventKind::PlotViewRequested => return Err(RuntimeUiHostError::InvalidValue),
        };
        let target = LocalSource {
            owner: source,
            kind: ObjectKind::UiWidget,
            object: event.source.into_raw(),
        };
        let routes = session
            .host_event_routes(instance, name, Some(target))
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        let mut values = NamedValues::new();
        for route in routes {
            for parameter in route.parameters {
                if event.sensitive {
                    return Err(RuntimeUiHostError::SensitiveValueUnsupported);
                }
                if parameter.name != "value" {
                    return Err(RuntimeUiHostError::InvalidValue);
                }
                let value = event
                    .value
                    .as_ref()
                    .ok_or(RuntimeUiHostError::InvalidValue)?;
                let value = from_ui_value(value.clone())?;
                let value = value
                    .cast_to(&parameter.ty)
                    .ok_or(RuntimeUiHostError::InvalidValue)?;
                values.insert(parameter.id, value);
            }
        }
        let emitted = session.emit_host_event(instance, name, Some(target), values);
        if eui::input_diagnostics::enabled() {
            eui::input_diagnostics::emit(
                "vm_event",
                format_args!(
                    "run={:?} instance={instance:?} source={:?} event={name} accepted={} claim=runtime_queue_not_business_result",
                    session.observe().run,
                    event.source,
                    emitted.is_ok()
                ),
            );
        }
        emitted.map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        Ok(())
    }
    pub fn arrange(&mut self, owner: OwnerHandle, size: Vec2) -> Result<RuntimeUiFrame> {
        let mut frame = self
            .record_mut(owner)?
            .driver
            .arrange(size)
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        self.refresh_resource_views(owner)?;
        frame.frame.mesh = self.record(owner)?.driver.cached_mesh();
        Ok(frame)
    }
    pub fn set_region_size(&mut self, name: &str, size: Vec2) -> Result<()> {
        if !size.x.is_finite() || !size.y.is_finite() || size.x < 0. || size.y < 0. {
            return Err(RuntimeUiHostError::InvalidValue);
        }
        let region = self
            .regions
            .get(name)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        if region.size == size {
            return Ok(());
        }
        let next = region
            .generation
            .checked_add(1)
            .ok_or(RuntimeUiHostError::Budget)?;
        let occupant = region.occupant;
        if let Some(owner) = occupant {
            self.arrange(owner, size)?;
            self.record_mut(owner)?.region = Some((name.into(), next));
        }
        let region = self.regions.get_mut(name).unwrap();
        region.size = size;
        region.generation = next;
        Ok(())
    }
    pub fn set_theme(&mut self, theme: Theme) -> Result<()> {
        for record in self.ui.values_mut() {
            record
                .driver
                .set_theme(theme)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        }
        self.theme = theme;
        Ok(())
    }
    /// Safe-point API. Only the frozen closure is read; every side effect is runtime state.
    pub fn pump(&mut self, session: &mut RunSession) -> RuntimeUiPumpReport {
        let mut report = RuntimeUiPumpReport::default();
        for request in self.take_plans(session) {
            match self.execute_pending(session, request) {
                Ok(PumpEffect::Created) => report.created += 1,
                Ok(PumpEffect::Mounted) => report.mounted += 1,
                Ok(PumpEffect::Closed) => report.closed += 1,
                Err(error) => {
                    self.diagnose(error.clone());
                    if report.errors.len() < self.limits.diagnostics {
                        report.errors.push(error);
                    }
                }
            }
        }
        if let Err(error) = self.pump_plots(session) {
            self.diagnose(error.clone());
            report.errors.push(error);
        }
        report
    }
    /// Drain only currently admissible requests, in their original FIFO order.
    /// The caller must revalidate every scope immediately before execution: an
    /// earlier Close in this batch can retire a later request's original caller.
    pub fn take_plans(&mut self, session: &RunSession) -> Vec<RuntimeUiPlan> {
        let paused = session.observe().state == RunState::Paused;
        let count = self.pending.len();
        let mut plans = Vec::with_capacity(count);
        for _ in 0..count {
            let request = self.pending.pop_front().expect("bounded pending count");
            if paused && !matches!(request, Pending::Close(_)) {
                self.pending.push_back(request);
            } else {
                plans.push(request);
            }
        }
        plans
    }

    /// Extract one exact VM effect only inside its consumed install permit.
    /// Unrelated requests retain their original FIFO position, including Close.
    pub fn take_plans_for_debug(
        &mut self,
        session: &RunSession,
        identity: &DebugInstallIdentity,
    ) -> Vec<RuntimeUiPlan> {
        if !session.debug_is_installing(identity) {
            return Vec::new();
        }
        let mut selected = Vec::new();
        let count = self.pending.len();
        for _ in 0..count {
            let plan = self.pending.pop_front().expect("bounded pending count");
            if plan.effect_identity() == *identity {
                selected.push(plan);
            } else {
                self.pending.push_back(plan);
            }
        }
        selected
    }

    /// Retire only the external request represented by a terminally rejected
    /// debug permit. Close leaves the original owner live; Mount returns its
    /// unmounted candidate for the Composite's silent cleanup.
    pub fn cancel_debug_install(&mut self, identity: &DebugInstallIdentity) -> Vec<OwnerHandle> {
        let mut candidates = Vec::new();
        let count = self.pending.len();
        for _ in 0..count {
            let plan = self.pending.pop_front().expect("bounded pending count");
            if plan.effect_identity() != *identity {
                self.pending.push_back(plan);
                continue;
            }
            match plan {
                RuntimeUiPlan::Create(_) => {}
                RuntimeUiPlan::Mount(plan) => {
                    if let Some(region) = self.regions.get_mut(&plan.region)
                        && region.reserved == Some(plan.owner)
                        && region.generation == plan.generation
                    {
                        region.reserved = None;
                    }
                    if let Some(record) = self.ui.get_mut(&plan.owner) {
                        record.mount_pending = false;
                        if record.region.is_none() && record.internal_mount.is_none() {
                            candidates.push(plan.owner);
                        }
                    }
                }
                RuntimeUiPlan::Close(plan) => {
                    if let Some(record) = self.ui.get_mut(&plan.owner) {
                        record.close_pending = false;
                    }
                }
            }
        }
        candidates
    }
    pub fn begin_mount_plan(&mut self, plan: &RuntimeUiMountPlan) -> Result<()> {
        self.caller(&plan.scope)?;
        self.ui_owner(
            &plan.scope,
            &Value::Handle(RuntimeHandle::Owner(plan.owner)),
        )?;
        self.begin_mount_reservation(plan.owner, &plan.region, plan.generation)
    }
    fn begin_mount_reservation(
        &mut self,
        owner: OwnerHandle,
        region: &str,
        generation: u64,
    ) -> Result<()> {
        if self.mount_target.is_some() {
            return Err(RuntimeUiHostError::NotReady);
        }
        let entry = self
            .regions
            .get(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        let record = self.record(owner)?;
        if entry.generation != generation
            || entry.reserved != Some(owner)
            || entry.occupant.is_some()
            || !record.mount_pending
            || record.close_pending
            || record.region.is_some()
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        self.mount_target = Some((owner, region.into()));
        Ok(())
    }
    pub fn end_mount_plan(&mut self) {
        self.mount_target = None;
    }

    fn execute_pending(
        &mut self,
        session: &mut RunSession,
        pending: Pending,
    ) -> Result<PumpEffect> {
        match pending {
            Pending::Create(RuntimeUiInstallPlan {
                scope,
                ticket,
                resource,
                overrides,
                ..
            }) => {
                session
                    .validate_handle(RuntimeHandle::Instance(scope.instance))
                    .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                match self.prepare_instance(session, scope.owner, resource, overrides) {
                    Ok(owner) => {
                        if let Err(error) = session.complete_host_task(
                            ticket,
                            Ok(HostValues::from([(
                                "instance".into(),
                                Value::Handle(RuntimeHandle::Owner(owner)),
                            )])),
                        ) {
                            let _ = session.destroy_owner(owner, self);
                            return Err(RuntimeUiHostError::Runtime(error.to_string()));
                        }
                        Ok(PumpEffect::Created)
                    }
                    Err(error) => {
                        let _ = session.complete_host_task(ticket, Err(error.to_string()));
                        Err(error)
                    }
                }
            }
            Pending::Mount(RuntimeUiMountPlan {
                scope,
                owner,
                region,
                generation,
                ..
            }) => {
                if let Err(error) = session.validate_handle(RuntimeHandle::Instance(scope.instance))
                {
                    let _ = session.destroy_owner(owner, self);
                    return Err(RuntimeUiHostError::Runtime(error.to_string()));
                }
                if self
                    .regions
                    .get(&region)
                    .is_none_or(|r| r.generation != generation || r.reserved != Some(owner))
                {
                    let _ = session.destroy_owner(owner, self);
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                self.finish_mount(session, owner, &region)?;
                Ok(PumpEffect::Mounted)
            }
            Pending::Close(RuntimeUiClosePlan { scope, owner, .. }) => {
                session
                    .validate_handle(RuntimeHandle::Instance(scope.instance))
                    .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                session
                    .close_owner(owner, self)
                    .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
                Ok(PumpEffect::Closed)
            }
        }
    }
    fn finish_mount(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
        region: &str,
    ) -> Result<()> {
        let generation = self
            .regions
            .get(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?
            .generation;
        self.begin_mount_reservation(owner, region, generation)?;
        let result = session
            .mount_owner(owner, self)
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()));
        self.end_mount_plan();
        result?;
        if let Some(instance) = self.record(owner)?.instance
            && let Err(error) = session.start_startup(instance)
        {
            let _ = session.destroy_owner(owner, self);
            return Err(RuntimeUiHostError::Runtime(error.to_string()));
        }
        Ok(())
    }
    /// Initial application mounting and trusted callers use the same exclusive region policy.
    pub fn mount_prepared(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
        region: &str,
    ) -> Result<()> {
        if session.observe().state == RunState::Paused {
            return Err(RuntimeUiHostError::Paused);
        }
        if let Err(error) = self.reserve_mount(owner, region) {
            if self.record(owner).is_ok_and(|r| r.region.is_none()) {
                let _ = session.destroy_owner(owner, self);
            }
            return Err(error);
        }
        self.finish_mount(session, owner, region)
    }
    /// Trusted public Rust initialization. Overrides are checked by the same runtime instance authority.
    pub fn prepare_instance(
        &mut self,
        session: &mut RunSession,
        parent: OwnerHandle,
        resource: FrozenResourceRef,
        overrides: BTreeMap<blueprint_definition::VariableId, Value>,
    ) -> Result<OwnerHandle> {
        session
            .validate_resource(resource)
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        let key = self.resource_key(resource)?;
        let owner = session
            .create_owner(OwnerKind::Ui, Some(parent))
            .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
        let input = self.input.clone();
        let result = crate::prepare_runtime_instance_with_overrides(
            input.as_ref(),
            key,
            session,
            self,
            owner,
            overrides,
        )
        .map_err(RuntimeUiHostError::Runtime);
        match result {
            Ok(_) => Ok(owner),
            Err(error) => {
                let _ = session.destroy_owner(owner, self);
                Err(error)
            }
        }
    }
}
fn from_ui_value(value: UiValue) -> Result<Value> {
    Ok(match value {
        UiValue::Text(v) => Value::Str(v),
        UiValue::Number(v) => Value::Float(v),
        UiValue::Bool(v) => Value::Bool(v),
        // Blueprint arrays require an explicit declared TypeKey. A range cannot
        // be coerced to a scalar or an invented array identity by the UI Host.
        UiValue::Range { .. } => return Err(RuntimeUiHostError::InvalidValue),
    })
}
fn to_ui_value(value: &Value) -> Result<UiValue> {
    Ok(match value {
        Value::Str(v) | Value::Text(v) => UiValue::Text(v.clone()),
        Value::Bool(v) => UiValue::Bool(*v),
        Value::Float(v) if v.is_finite() => UiValue::Number(*v),
        Value::Int(v) if (-9_007_199_254_740_991..=9_007_199_254_740_991).contains(v) => {
            UiValue::Number(*v as f64)
        }
        _ => return Err(RuntimeUiHostError::InvalidValue),
    })
}
fn check_args(spec: &HostOperationSpec, args: &HostValues) -> Result<()> {
    if args.len() != spec.inputs.len()
        || spec.inputs.iter().any(|p| {
            args.get(&p.name).is_none_or(|v| {
                !p.ty.can_cast_from(&v.value_type())
                    || matches!(p.ty, ValueType::Handle) && !matches!(v, Value::Handle(_))
                    || matches!(p.ty, ValueType::Resource) && !matches!(v, Value::Resource(_))
            })
        })
    {
        return Err(RuntimeUiHostError::InvalidValue);
    }
    Ok(())
}
impl ApplicationHost<FrozenRunAsset> for RuntimeUiHost {
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        RuntimeUiHost::prepare_binding_asset(self, owner, asset, site)
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        RuntimeUiHost::bind_binding_objects(self, owner, objects)
    }
    fn declare_ui_slots(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> std::result::Result<(), String> {
        let (source, slots) = self
            .public_slot_declarations(owner)
            .map_err(|e| e.to_string())?;
        let handles = session
            .declare_public_slots(owner, source, slots)
            .map_err(|e| e.to_string())?;
        self.bind_public_slots(owner, &handles)
            .map_err(|e| e.to_string())
    }

    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> std::result::Result<Vec<LocalSource>, String> {
        (|| -> Result<Vec<LocalSource>> {
            if let Some(error) = &self.preparation_error {
                return Err(RuntimeUiHostError::Driver(error.clone()));
            }

            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if meta.kind != OwnerKind::Ui
                || asset.source.is_none()
                || !matches!(&asset.kind,db::AssetKind::Custom(name)if name=="ui")
            {
                return Err(RuntimeUiHostError::Unsupported);
            }
            if self
                .staged_children
                .get(&owner)
                .is_some_and(|(_, plan)| plan.key != asset.key)
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if self.ui.contains_key(&owner) {
                return Err(RuntimeUiHostError::NotReady);
            }
            let frozen = self
                .input
                .frozen
                .assets
                .get(&asset.key)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if frozen.fingerprint != asset.fingerprint
                || frozen.source != asset.source
                || frozen.logical_bytes != asset.logical_bytes
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if self.ui.len() >= self.limits.instances
                || self
                    .ui
                    .values()
                    .map(|r| r.bytes)
                    .sum::<usize>()
                    .saturating_add(asset.logical_bytes)
                    > self.limits.source_bytes
            {
                return Err(RuntimeUiHostError::Budget);
            }
            let prepared = self.input.ui_documents.get(&asset.key).ok_or_else(|| {
                RuntimeUiHostError::Driver("prepared UI runtime document is missing".into())
            })?;
            if prepared.node_ids().len() > 4096 {
                return Err(RuntimeUiHostError::Budget);
            }
            let source = self
                .input
                .programs
                .get(&asset.key)
                .map(|p| p.owner)
                .unwrap_or_else(|| SourceOwner {
                    project: self.input.frozen.project.into_raw(),
                    resource: asset.key.asset.into_raw(),
                    definition: NamespacedIdGenerator::new(asset.key.asset.into_raw())
                        .derive("runtime/ui-static-definition"),
                });
            let root = prepared.root;
            let nodes = prepared.node_ids().len();
            if self
                .ui
                .values()
                .map(|record| record.nodes)
                .sum::<usize>()
                .saturating_add(nodes)
                > self.limits.nodes
            {
                return Err(RuntimeUiHostError::Budget);
            }
            let base_bytes = asset
                .logical_bytes
                .checked_mul(4)
                .and_then(|n| n.checked_add(nodes.saturating_mul(1024)))
                .ok_or(RuntimeUiHostError::Budget)?;
            let retained = self
                .ui
                .values()
                .map(|r| {
                    r.bytes
                        .saturating_add(r.driver.retained_value_bytes().saturating_mul(2))
                })
                .sum::<usize>();
            if retained.saturating_add(base_bytes) > self.limits.source_bytes {
                return Err(RuntimeUiHostError::Budget);
            }
            let mut driver = RuntimeUiInstance::build(
                prepared,
                &self.registry,
                self.font.clone(),
                self.images.clone(),
                self.theme,
            )
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            driver
                .set_state_budget((self.limits.source_bytes - retained - base_bytes) / 2)
                .map_err(|_| RuntimeUiHostError::Budget)?;
            let sources = prepared
                .node_ids()
                .into_iter()
                .map(|node| LocalSource {
                    owner: source,
                    kind: ObjectKind::UiWidget,
                    object: node.into_raw(),
                })
                .collect();
            let plots = Self::initialize_plots(&mut driver)?;
            self.ui.insert(
                owner,
                UiRecord {
                    plots,
                    key: asset.key,
                    root,
                    source,
                    binding_owner: None,
                    driver,
                    instance: None,
                    objects: BTreeMap::new(),
                    region: None,
                    mount_pending: false,
                    close_pending: false,
                    bytes: base_bytes,
                    nodes,
                    internal_mount: None,
                    children_prepared: false,
                    public_slots: BTreeMap::new(),
                },
            );
            Ok(sources)
        })()
        .map_err(|e| e.to_string())
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let record = self.record_mut(owner)?;
            let nodes = record.driver.node_ids();
            let mut mapped = BTreeMap::new();
            for (source, object) in objects {
                let node = UiNodeId::from_raw(source.object);
                if source.owner != record.source
                    || source.kind != ObjectKind::UiWidget
                    || object.owner != owner
                    || object.kind != ObjectKind::UiWidget
                    || !nodes.contains(&node)
                    || mapped.insert(node, *object).is_some()
                {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
            }
            if mapped.len() != nodes.len() {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            record.objects = mapped;
            Ok(())
        })()
        .map_err(|e| e.to_string())
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> std::result::Result<(), String> {
        if !self
            .owners
            .get(&owner)
            .is_some_and(|meta| meta.kind == OwnerKind::Ui)
        {
            return Ok(());
        }
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        if instance.is_some_and(|instance| instance.owner != owner) {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.instance = instance;
        Ok(())
    }
}
impl HostDispatcher for RuntimeUiHost {
    fn authorize_library_call(
        &self,
        scope: &InvocationScope,
        binding: &blueprint::CompiledLibraryCall,
    ) -> std::result::Result<(), blueprint::LibraryCallError> {
        self.caller(scope).map_err(|e| {
            blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Permission,
                "cell.library.scope",
                e.to_string(),
            )
        })?;
        crate::functions::builtin::authorize(&self.input.library_catalog, binding)
    }
    fn library_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &blueprint::CompiledLibraryCall,
        arguments: blueprint::NamedValues,
        _policy: cell_runtime::LibraryHostPolicy,
    ) -> std::result::Result<blueprint::NamedValues, blueprint::LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if call.invocation != scope.invocation {
            return Err(blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Protocol,
                "cell.library.scope",
                "library effect identity differs from caller",
            ));
        }
        crate::functions::builtin::invoke(&self.input.library_catalog, binding, arguments)
    }

    fn debug_step_enter(&mut self, scope: &InvocationScope) -> std::result::Result<(), String> {
        if self.debug_scope.is_some()
            || scope.validate().is_err()
            || !self.owners.contains_key(&scope.owner)
            || self.host_gate == RuntimeInputGate::Closing
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        self.debug_scope = Some(*scope);
        Ok(())
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        if self.debug_scope == Some(*scope) {
            self.debug_scope = None;
        }
    }
    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> std::result::Result<Option<DebugInstallIdentity>, String> {
        Ok(self
            .pending
            .iter()
            .find(|plan| plan.scope() == *scope && plan.effect_identity().call == *call)
            .map(RuntimeUiPlan::effect_identity))
    }
    fn safe_point_required(&self) -> bool {
        self.pending
            .iter()
            .any(|p| matches!(p, Pending::Mount(_) | Pending::Close(_)))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        if plot::supports(operation)
            || matches!(
                operation,
                HostOperation::UiCreate
                    | HostOperation::UiMount
                    | HostOperation::UiClose
                    | HostOperation::UiGetResourceInstance
                    | HostOperation::UiGetSlot
                    | HostOperation::UiGetText
                    | HostOperation::UiSetText
                    | HostOperation::UiGetValue
                    | HostOperation::UiSetValue
                    | HostOperation::UiSetVisible
                    | HostOperation::UiSetEnabled
                    | HostOperation::UiFocus
                    | HostOperation::RuntimeLog
            )
        {
            blueprint::builtin_operation_specs()
                .into_iter()
                .find(|s| s.operation == operation)
        } else {
            None
        }
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> std::result::Result<(), String> {
        if let Some(error) = &self.preparation_error {
            return Err(error.clone());
        }

        if self.owners.contains_key(&owner) {
            return Err(RuntimeUiHostError::NotReady.to_string());
        }
        if let Some(parent) = parent
            && (parent.run != owner.run || !self.owners.contains_key(&parent))
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        self.owners.insert(owner, OwnerMeta { kind, parent });
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if meta.kind != OwnerKind::Ui {
                return if meta.kind == OwnerKind::Application {
                    Ok(())
                } else {
                    Err(RuntimeUiHostError::Unsupported)
                };
            }
            if let Some((parent, plan)) = self.staged_children.remove(&owner) {
                return self.mount_static_child_record(owner, parent, &plan);
            }
            let region = self
                .mount_target
                .as_ref()
                .filter(|(target, _)| *target == owner)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| "main".into());
            if self.record(owner)?.region.is_some() || self.record(owner)?.close_pending {
                return Err(RuntimeUiHostError::NotReady);
            }
            let entry = self
                .regions
                .get(&region)
                .ok_or(RuntimeUiHostError::RegionUnknown)?;
            if entry.occupant.is_some() || entry.reserved.is_some_and(|reserved| reserved != owner)
            {
                return Err(RuntimeUiHostError::RegionBusy);
            }
            let size = entry.size;
            let next = entry
                .generation
                .checked_add(1)
                .ok_or(RuntimeUiHostError::Budget)?;
            self.record_mut(owner)?
                .driver
                .set_input_gate(RuntimeInputGate::Running)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            self.record_mut(owner)?
                .driver
                .arrange(size)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            let entry = self.regions.get_mut(&region).unwrap();
            entry.generation = next;
            entry.occupant = Some(owner);
            entry.reserved = None;
            let record = self.record_mut(owner)?;
            record.region = Some((region, next));
            record.mount_pending = false;
            Ok(())
        })()
        .map_err(|e| e.to_string())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        if let Some(region) = self.world_regions.remove(&owner) {
            self.regions.remove(&region);
        }
        self.world_input.retire(owner);
        self.canonical_region_capture.remove(&owner);
        self.canonical_accessibility_actions
            .retain(|action| action.root != owner);
        self.canonical_clipboard_completions
            .retain(|(candidate, _)| *candidate != owner);
        if self.canonical_focused_region == Some(owner) {
            self.canonical_focused_region = None;
        }

        self.staged_children.remove(&owner);
        self.content_mounts.retain(|_, mount| {
            if mount.caller == owner || mount.resource_owner == owner {
                mount.view.retire();
                false
            } else {
                true
            }
        });
        self.last_pointers
            .retain(|(candidate, _), _| *candidate != owner);
        self.deferred_frames
            .retain(|(candidate, _)| *candidate != owner);
        self.focused_leaf
            .retain(|root, leaf| *root != owner && *leaf != owner);
        self.retire_internal_capture(|root, lease| root == owner || lease.owner == owner);
        self.invalidated_captures.remove(&owner);
        if let Some(mut record) = self.ui.remove(&owner) {
            if let Some(mount) = &record.internal_mount {
                mount.view.retire();
            }
            let _ = record.driver.close();
        }
        self.owners.remove(&owner);
        self.focus_intents.retain(|intent| intent.owner != owner);
        for region in self.regions.values_mut() {
            if region.occupant == Some(owner) || region.reserved == Some(owner) {
                region.occupant = None;
                region.reserved = None;
                region.generation = region.generation.saturating_add(1);
            }
        }
        self.pending.retain(|p| {
            p.scope().owner != owner
                && match p {
                    Pending::Mount(plan) => plan.owner != owner,
                    Pending::Close(plan) => plan.owner != owner,
                    Pending::Create(_) => true,
                }
        });
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<HostValues> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeUiHostError::Unsupported)?;
            check_args(&spec, &args)?;
            self.effect_scope(scope)?;
            if plot::supports(operation) {
                return self.plot_operation(scope, operation, &args);
            }
            if operation == HostOperation::UiGetSlot {
                let owner = self.ui_owner(
                    scope,
                    args.get("target").ok_or(RuntimeUiHostError::InvalidValue)?,
                )?;
                let Value::Str(slot) = &args["slot"] else {
                    return Err(RuntimeUiHostError::InvalidValue);
                };
                let slot: cell_ui::UiPublicSlotId =
                    slot.parse().map_err(|_| RuntimeUiHostError::InvalidValue)?;
                let record = self.record(owner)?;
                if record.close_pending
                    || (record.region.is_none() && record.internal_mount.is_none())
                {
                    return Err(RuntimeUiHostError::NotReady);
                }
                let handle = *record
                    .public_slots
                    .get(&slot)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                return Ok(HostValues::from([(
                    "slot_handle".into(),
                    Value::Handle(RuntimeHandle::PublicSlot(handle)),
                )]));
            }
            let (owner, node) = self.widget_target(
                scope,
                args.get("target").ok_or(RuntimeUiHostError::InvalidValue)?,
            )?;
            let record = self.record(owner)?;
            if record.region.is_none() && record.internal_mount.is_none() {
                return Err(RuntimeUiHostError::NotReady);
            }
            if operation == HostOperation::UiGetResourceInstance {
                let child = self
                    .ui
                    .iter()
                    .find_map(|(child, record)| {
                        record
                            .internal_mount
                            .as_ref()
                            .filter(|mount| {
                                mount.parent == owner && mount.node == node && !record.close_pending
                            })
                            .map(|_| *child)
                    })
                    .ok_or(RuntimeUiHostError::NotReady)?;
                return Ok(HostValues::from([(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(child)),
                )]));
            }
            let value = match operation {
                HostOperation::UiGetText => Value::Text(
                    record
                        .driver
                        .get_text(node)
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                ),
                HostOperation::UiGetValue => from_ui_value(
                    record
                        .driver
                        .get_value(node)
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                )?,
                _ => return Err(RuntimeUiHostError::Unsupported),
            };
            Ok(HostValues::from([("value".into(), value)]))
        })()
        .map_err(|e| e.to_string())
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<HostValues> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeUiHostError::Unsupported)?;
            if spec.kind != HostOperationKind::Command {
                return Err(RuntimeUiHostError::Unsupported);
            }
            check_args(&spec, &args)?;
            if operation == HostOperation::RuntimeLog {
                self.caller(scope)?;
            } else {
                self.effect_scope(scope)?;
            }
            if plot::supports(operation) {
                return self.plot_operation(scope, operation, &args);
            }
            match operation {
                HostOperation::UiMount => {
                    if self.pending.len() >= self.limits.pending {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    let owner = self.ui_owner(scope, &args["instance"])?;
                    let Value::Name(region) = &args["region"] else {
                        return Err(RuntimeUiHostError::InvalidValue);
                    };
                    match self.reserve_mount(owner, region) {
                        Ok(generation) => self.enqueue(Pending::Mount(RuntimeUiMountPlan {
                            scope: *scope,
                            call: call.clone(),
                            owner,
                            region: region.clone(),
                            generation,
                        }))?,
                        Err(error) => {
                            if self.record(owner)?.region.is_none()
                                && !self.record(owner)?.close_pending
                            {
                                self.record_mut(owner)?.close_pending = true;
                                self.enqueue(Pending::Close(RuntimeUiClosePlan {
                                    scope: *scope,
                                    call: call.clone(),
                                    owner,
                                }))?;
                            }
                            return Err(error);
                        }
                    }
                }
                HostOperation::UiClose => {
                    if self.pending.len() >= self.limits.pending {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    let owner = self.ui_owner(scope, &args["instance"])?;
                    if self.record(owner)?.close_pending {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    self.record_mut(owner)?.close_pending = true;
                    self.enqueue(Pending::Close(RuntimeUiClosePlan {
                        scope: *scope,
                        call: call.clone(),
                        owner,
                    }))?;
                }
                HostOperation::RuntimeLog => {
                    let value = &args["value"];
                    if matches!(value, Value::Handle(_) | Value::Resource(_)) {
                        return Err(RuntimeUiHostError::InvalidValue);
                    }
                    let text = value.to_string_lossy();
                    if text.len() > 1024 * 1024 {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    if self.logs.len() == 64 {
                        self.logs.pop_front();
                    }
                    self.logs.push_back(text);
                }
                HostOperation::UiSetText
                | HostOperation::UiSetValue
                | HostOperation::UiSetVisible
                | HostOperation::UiSetEnabled
                | HostOperation::UiFocus => {
                    let (owner, node) = self.widget_target(scope, &args["target"])?;
                    if operation == HostOperation::UiFocus
                        && self.focus_intents.len() >= 64
                        && !self.focus_intents.iter().any(|i| i.owner == owner)
                    {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    if operation == HostOperation::UiFocus && self.record(owner)?.close_pending {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    self.admit_value_budget(owner)?;
                    let record = self.record_mut(owner)?;
                    if record.region.is_none() && record.internal_mount.is_none() {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    match operation {
                        HostOperation::UiSetText => {
                            let (Value::Text(text) | Value::Str(text)) = &args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_text(node, text)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetValue => {
                            record
                                .driver
                                .set_value(node, to_ui_value(&args["value"])?)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetVisible => {
                            let Value::Bool(value) = args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_visible(node, value)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetEnabled => {
                            let Value::Bool(value) = args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_enabled(node, value)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiFocus => record
                            .driver
                            .focus(node)
                            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                        _ => unreachable!(),
                    }
                    if operation == HostOperation::UiFocus {
                        let intent = self.input_lease(owner)?;
                        self.focus_intents.retain(|i| i.owner != owner);
                        self.focus_intents.push_back(intent);
                    }
                }
                _ => return Err(RuntimeUiHostError::Unsupported),
            }
            Ok(HostValues::new())
        })()
        .map_err(|e| e.to_string())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostTaskHandle, String> {
        (|| -> Result<HostTaskHandle> {
            if operation != HostOperation::UiCreate {
                return Err(RuntimeUiHostError::Unsupported);
            }
            self.effect_scope(scope)?;
            check_args(&self.operation_spec(operation).unwrap(), &args)?;
            let Value::Resource(resource) = args["resource"] else {
                return Err(RuntimeUiHostError::InvalidValue);
            };
            self.resource_key(resource)?;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            self.enqueue(Pending::Create(RuntimeUiInstallPlan {
                scope: *scope,
                call: call.clone(),
                ticket,
                key: self.resource_key(resource)?,
                resource,
                overrides: Default::default(),
            }))?;
            Ok(ticket)
        })()
        .map_err(|e| e.to_string())
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.pending
            .retain(|p| !matches!(p,Pending::Create(p)if p.ticket==ticket && p.scope==*scope));
    }
}

#[path = "host/automation.rs"]
mod automation;
pub use super::runtime_instance::{RuntimeUiAutomationAction, RuntimeUiAutomationActionKind};
pub use automation::{RuntimeUiHostAutomationNode, RuntimeUiHostObservation, RuntimeUiHostTarget};

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub enum RuntimeUiTestFault {
    Unmounted,
    Closing,
    InstanceGeneration,
    BindingSlot,
    SourceResource,
    ObjectGeneration(UiNodeId),
    RemoveObject(UiNodeId),
    AliasObject { target: UiNodeId, other: UiNodeId },
}
#[cfg(feature = "test-support")]
impl RuntimeUiHost {
    /// Narrow corruption probes for actual VM source-proof regression tests.
    /// This feature is absent from production Cell and exposes no author state.
    #[doc(hidden)]
    pub fn inject_runtime_fault(
        &mut self,
        owner: OwnerHandle,
        fault: RuntimeUiTestFault,
    ) -> Result<()> {
        let record = self.record_mut(owner)?;
        match fault {
            RuntimeUiTestFault::Unmounted => record.region = None,
            RuntimeUiTestFault::Closing => record.close_pending = true,
            RuntimeUiTestFault::InstanceGeneration => {
                record
                    .instance
                    .as_mut()
                    .ok_or(RuntimeUiHostError::NotReady)?
                    .generation += 1
            }
            RuntimeUiTestFault::BindingSlot => {
                record
                    .binding_owner
                    .as_mut()
                    .ok_or(RuntimeUiHostError::NotReady)?
                    .slot = SystemIdGenerator.generate()
            }
            RuntimeUiTestFault::SourceResource => {
                record.source.resource = cell_id::IdGenerator::next_raw(&mut SystemIdGenerator)
            }
            RuntimeUiTestFault::ObjectGeneration(node) => {
                record
                    .objects
                    .get_mut(&node)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?
                    .generation += 1
            }
            RuntimeUiTestFault::RemoveObject(node) => {
                record.objects.remove(&node);
            }
            RuntimeUiTestFault::AliasObject { target, other } => {
                let handle = *record
                    .objects
                    .get(&other)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                record.objects.insert(target, handle);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "host/gate_tests.rs"]
mod gate_tests;
#[cfg(test)]
#[path = "host/input_frame_tests.rs"]
mod input_frame_tests;

#[cfg(all(test, feature = "functions"))]
#[path = "host/plot_tests.rs"]
mod plot_tests;

#[cfg(test)]
#[path = "host/world_input_tests.rs"]
mod world_input_tests;
