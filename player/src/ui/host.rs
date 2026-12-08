//! 运行时 UI 宿主门面：定义限额、错误、挂载计划与 RuntimeUiHost 核心状态，并拆分生命周期状态、泵送挂载与应用分发子模块。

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

mod application_and_dispatch;
mod lifecycle_and_state;
mod pump_and_mount;

use pump_and_mount::{check_args, from_ui_value, to_ui_value};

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
