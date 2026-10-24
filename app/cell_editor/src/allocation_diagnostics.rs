//! Opt-in synchronous allocation attribution and bounded real-stack backends.
//! No author state, query change, executor or async context propagation.
use cell_perf::allocation::{
    self, AllocationSnapshot, AllocationWindow, DiagnosticsConfig, StackSampleOutcome,
    StackSampleTicket, StackSamplingConfig, StageGuard,
};
use serde::Serialize;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

pub(crate) const UI_UPDATE: u16 = 1;
pub(crate) const PROCESS_FRAME: u16 = 2;
pub(crate) const INSPECTOR_PREPARE: u16 = 3;
pub(crate) const INSPECTOR_REFRESH: u16 = 4;
pub(crate) const HIERARCHY_ROOTS: u16 = 5;
pub(crate) const HIERARCHY_KEYS: u16 = 6;
pub(crate) const HIERARCHY_RECONCILE: u16 = 7;
pub(crate) const PREVIEW_DOCUMENT_SYNC: u16 = 8;
pub(crate) const RECEIPT_PROJECTION: u16 = 9;
pub(crate) const OBSERVER_RUST: u16 = 10;
pub(crate) const HIERARCHY_REFRESH: u16 = 11;
const STACK_CAPACITY: usize = 1024;
const FRAME_LIMIT: usize = 128;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SETTINGS: OnceLock<Settings> = OnceLock::new();
static NEXT_CORRELATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Phases,
    Stacks,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Settings {
    mode: Option<Mode>,
    denominator: u32,
    seed: u64,
    selected: Vec<usize>,
}
#[derive(Serialize)]
pub(crate) struct Provenance {
    mode: Mode,
    probability_denominator: u32,
    seed: u64,
    selected_formal_commands: Vec<usize>,
    stack_capacity_per_window: usize,
    stack_frame_limit: usize,
    stack_text_limit_utf16_code_units: Option<usize>,
    large_allocation_threshold_bytes: u64,
    phase_names: &'static [(u16, &'static str)],
    attribution_scope: &'static str,
    observer_scope: &'static str,
    timing_scope: &'static str,
    stack_scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_images: Option<NativeImages>,
}
const PHASE_NAMES: &[(u16, &str)] = &[
    (0, "other_process_unclassified"),
    (UI_UPDATE, "UiUpdate_other"),
    (PROCESS_FRAME, "ProcessFrame_other"),
    (INSPECTOR_PREPARE, "InspectorFieldPrepare"),
    (INSPECTOR_REFRESH, "InspectorRefresh"),
    (HIERARCHY_ROOTS, "HierarchyRoots"),
    (HIERARCHY_KEYS, "HierarchyKeys"),
    (HIERARCHY_RECONCILE, "HierarchyReconcile"),
    (PREVIEW_DOCUMENT_SYNC, "PreviewDocumentSync"),
    (RECEIPT_PROJECTION, "ReceiptProjection"),
    (OBSERVER_RUST, "ObserverRust"),
    (HIERARCHY_REFRESH, "HierarchyRefresh_other"),
];

/// Parse a bounded explicit environment/query protocol, separate from the old Config wire.
pub(crate) fn configure_platform() -> Result<(), String> {
    if SETTINGS.get().is_some() {
        return Ok(());
    }
    let read = |key: &str| -> Result<Option<String>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::env::var(key).map(Some).or_else(|e| match e {
                std::env::VarError::NotPresent => Ok(None),
                _ => Err("allocation diagnostic parameter must be UTF-8".into()),
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let query = web_sys::UrlSearchParams::new_with_str(
                &web_sys::window()
                    .ok_or("window missing")?
                    .location()
                    .search()
                    .map_err(|_| "page query missing")?,
            )
            .map_err(|_| "page query invalid")?;
            let key = match key {
                "CELL_UI_ALLOCATION_MODE" => "allocation_mode",
                "CELL_UI_ALLOCATION_STACK_DENOMINATOR" => "allocation_stack_denominator",
                "CELL_UI_ALLOCATION_STACK_SEED" => "allocation_stack_seed",
                _ => "allocation_stack_commands",
            };
            if query.get_all(key).length() > 1 {
                return Err("duplicate allocation diagnostic parameter".into());
            }
            Ok(query.get(key))
        }
    };
    let mode = match read("CELL_UI_ALLOCATION_MODE")?.as_deref() {
        None => None,
        Some("phases") => Some(Mode::Phases),
        Some("stacks") => Some(Mode::Stacks),
        _ => return Err("allocation mode requires phases or stacks".into()),
    };
    let denominator = read("CELL_UI_ALLOCATION_STACK_DENOMINATOR")?
        .map(|s| s.parse::<u32>().map_err(|_| "invalid stack denominator"))
        .transpose()?
        .unwrap_or(2048);
    let seed = read("CELL_UI_ALLOCATION_STACK_SEED")?
        .map(|s| s.parse::<u64>().map_err(|_| "invalid stack seed"))
        .transpose()?
        .unwrap_or(20261024);
    let selected = read("CELL_UI_ALLOCATION_STACK_COMMANDS")?.unwrap_or_else(|| "0,49,99".into());
    if selected.len() > 64 {
        return Err("stack command selection budget".into());
    }
    let selected: Vec<usize> = selected
        .split(',')
        .map(|s| {
            s.parse::<usize>()
                .map_err(|_| "invalid stack command index")
        })
        .collect::<Result<_, _>>()?;
    if denominator == 0
        || denominator > 1_048_576
        || selected.is_empty()
        || selected.len() > 4
        || selected.iter().any(|i| *i >= 100)
        || selected.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err("stack p/selected command budget or ordering invalid".into());
    }
    if mode == Some(Mode::Stacks) {
        warm_stack_backend()?;
    }
    SETTINGS
        .set(Settings {
            mode,
            denominator,
            seed,
            selected,
        })
        .map_err(|_| "diagnostics already configured")?;
    ACTIVE.store(mode.is_some(), Ordering::Release);
    Ok(())
}
pub(crate) fn stage(phase: u16) -> Option<StageGuard> {
    ACTIVE
        .load(Ordering::Relaxed)
        .then(|| StageGuard::enter(phase))
}
#[derive(Clone, Serialize)]
struct NativeImage {
    path: String,
    load_address: u64,
    lookup: &'static str,
}
#[derive(Clone, Serialize)]
struct NativeImages {
    executable_path: String,
    architecture: &'static str,
    images: Vec<NativeImage>,
    resolved_image_count: usize,
    identity_binding: &'static str,
}
static NATIVE_IMAGES: OnceLock<NativeImages> = OnceLock::new();
#[cfg(target_os = "macos")]
fn capture_native_images() -> Result<(), String> {
    let executable_path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: dladdr is the SDK's thread-safe lookup. The address is this
    // process's own live Rust function; its containing image cannot unload
    // while executing this code. Copy the returned path; no dyld enumeration.
    let found = unsafe {
        libc::dladdr(
            capture_native_images as *const () as *const std::ffi::c_void,
            info.as_mut_ptr(),
        )
    };
    if found == 0 {
        return Err("dladdr could not resolve the live Rust image".into());
    }
    let info = unsafe { info.assume_init() };
    if info.dli_fname.is_null() || info.dli_fbase.is_null() {
        return Err("dladdr image path/base missing".into());
    }
    let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }.to_string_lossy();
    if path.len() > 4096 {
        return Err("dladdr path budget".into());
    }
    let images = vec![NativeImage {
        path: path.into_owned(),
        load_address: info.dli_fbase as usize as u64,
        lookup: "thread-safe dladdr of live Rust self-function; only this image is resolved",
    }];
    NATIVE_IMAGES.set(NativeImages{executable_path,architecture:std::env::consts::ARCH,resolved_image_count:images.len(),images,identity_binding:"join the resolved Rust image path/base with the QA exact image/dSYM SHA256+UUID for offline atos -l; this is not a global loaded-image map; PCs outside this image remain unresolved until independently mapped"}).map_err(|_|"Native image metadata already recorded".to_owned())
}
pub(crate) fn provenance() -> Option<Provenance> {
    let s = SETTINGS.get()?;
    Some(Provenance {
        mode: s.mode?,
        probability_denominator: s.denominator,
        seed: s.seed,
        selected_formal_commands: s.selected.clone(),
        stack_capacity_per_window: STACK_CAPACITY,
        stack_frame_limit: FRAME_LIMIT,
        stack_text_limit_utf16_code_units: if cfg!(target_arch = "wasm32") {
            Some(65536)
        } else {
            None
        },
        large_allocation_threshold_bytes: 4096,
        phase_names: PHASE_NAMES,
        attribution_scope: "synchronous executing-thread phase; all other Command/background/uncovered work remains process-unclassified; no ownership-live attribution",
        observer_scope: "stack callback nested Rust allocations and marked app UiObservations are isolated as ObserverRust; other existing Core recorder costs may remain in their executing stage; observer cost is not subtracted",
        timing_scope: "diagnostic instrumentation timings; stacks mode is not a product P95 baseline",
        stack_scope: if cfg!(target_arch = "wasm32") {
            "real Error.stack at wasm allocation; JS allocations and transient Error memory excluded from Rust counters; offline exact-wasm symbolization required"
        } else {
            "libc backtrace raw PCs at allocation; direct C/unwinder allocations excluded from Rust counters; offline exact-image/dSYM symbolization required"
        },
        native_images: NATIVE_IMAGES.get().cloned(),
    })
}
pub(crate) fn stack_mode() -> bool {
    SETTINGS.get().is_some_and(|s| s.mode == Some(Mode::Stacks))
}

pub(crate) fn start_window(formal_index: Option<usize>) -> Result<AllocationWindow, String> {
    let Some(settings) = SETTINGS.get().filter(|s| s.mode.is_some()) else {
        return AllocationWindow::start().map_err(|_| "allocation window busy".into());
    };
    let correlation = NEXT_CORRELATION.fetch_add(1, Ordering::Relaxed);
    let stack = if settings.mode == Some(Mode::Stacks)
        && formal_index.is_some_and(|i| settings.selected.contains(&i))
    {
        if allocation::stack_callbacks_inflight() != 0 {
            return Err("old stack callbacks still inflight; do not replace capture".into());
        }
        prepare_collector(correlation)?;
        Some(StackSamplingConfig {
            probability_denominator: settings.denominator,
            large_threshold_bytes: 4096,
            seed: settings.seed,
            max_selected: STACK_CAPACITY as u32,
            collector: capture_stack,
        })
    } else {
        None
    };
    AllocationWindow::start_with_diagnostics(DiagnosticsConfig {
        phases: true,
        observer_phase: OBSERVER_RUST,
        correlation,
        stack,
    })
    .map_err(|_| "diagnostic allocation window busy".into())
}

#[derive(Clone, Copy, Serialize)]
struct RawStack {
    ticket: StackSampleTicket,
    #[serde(serialize_with = "serialize_frames")]
    frames: [u64; FRAME_LIMIT],
    frame_count: usize,
    js_slot: Option<u32>,
    truncated: bool,
}
fn serialize_frames<S: serde::Serializer>(
    frames: &[u64; FRAME_LIMIT],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    frames.as_slice().serialize(serializer)
}
struct Collector {
    correlation: u64,
    slots: [Option<RawStack>; STACK_CAPACITY],
    late: u64,
}
static COLLECTOR: Mutex<Collector> = Mutex::new(Collector {
    correlation: 0,
    slots: [None; STACK_CAPACITY],
    late: 0,
});
#[derive(Serialize)]
pub(crate) struct StackDetails {
    correlation: u64,
    raw: Vec<RawStack>,
    late_or_wrong_epoch: u64,
    raw_js_stacks: Option<String>,
    symbolization: &'static str,
    snapshot_capture_id: u64,
    identity_matches: bool,
    callbacks_drained: bool,
    endpoint_inflight: u64,
    retained_at_endpoint: u64,
    retained_after_drain: usize,
    retained_count_matches_endpoint: bool,
    retained_after_drain_not_in_endpoint_count: u64,
}
impl StackDetails {
    pub(crate) fn complete(&self) -> bool {
        self.callbacks_drained
            && self.identity_matches
            && self.retained_count_matches_endpoint
            && self.endpoint_inflight == 0
            && self.late_or_wrong_epoch == 0
            && self
                .raw
                .iter()
                .all(|r| r.js_slot.is_some() || r.frame_count > 0)
    }
}
fn prepare_collector(correlation: u64) -> Result<(), String> {
    if stacks_pending() {
        return Err("cannot reset stack collector while old callbacks are inflight".into());
    }
    let mut collector = COLLECTOR.lock().unwrap_or_else(|p| p.into_inner());
    collector.correlation = correlation;
    collector.slots.fill(None);
    collector.late = 0;
    drop(collector);
    #[cfg(target_arch = "wasm32")]
    js_prepare(correlation as u32, (correlation >> 32) as u32);
    Ok(())
}
fn capture_stack(ticket: StackSampleTicket) -> StackSampleOutcome {
    let slot = ticket
        .ordinal
        .checked_sub(1)
        .and_then(|v| usize::try_from(v).ok());
    let Some(slot) = slot.filter(|slot| *slot < STACK_CAPACITY) else {
        return StackSampleOutcome {
            retained: false,
            truncated: false,
        };
    };
    let mut raw = RawStack {
        ticket,
        frames: [0; FRAME_LIMIT],
        frame_count: 0,
        js_slot: None,
        truncated: false,
    };
    #[cfg(target_os = "macos")]
    {
        let mut pointers = [std::ptr::null_mut::<std::ffi::c_void>(); FRAME_LIMIT];
        // SAFETY: libc writes at most the supplied fixed pointer buffer length.
        let count = unsafe { libc::backtrace(pointers.as_mut_ptr(), FRAME_LIMIT as i32) };
        if count <= 0 {
            return StackSampleOutcome {
                retained: false,
                truncated: false,
            };
        }
        raw.frame_count = (count as usize).min(FRAME_LIMIT);
        raw.truncated = raw.frame_count == FRAME_LIMIT;
        for (output, pointer) in raw.frames.iter_mut().zip(pointers) {
            *output = pointer as usize as u64;
        }
    }
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
    {
        return StackSampleOutcome {
            retained: false,
            truncated: false,
        };
    }
    #[cfg(target_arch = "wasm32")]
    {
        let status = js_capture(
            ticket.correlation as u32,
            (ticket.correlation >> 32) as u32,
            slot as u32,
        );
        if status == 0 {
            return StackSampleOutcome {
                retained: false,
                truncated: false,
            };
        }
        raw.js_slot = Some(slot as u32);
        raw.truncated = status == 2;
    }
    let mut collector = COLLECTOR.lock().unwrap_or_else(|p| p.into_inner());
    if collector.correlation != ticket.correlation {
        collector.late = collector.late.saturating_add(1);
        return StackSampleOutcome {
            retained: false,
            truncated: raw.truncated,
        };
    }
    collector.slots[slot] = Some(raw);
    StackSampleOutcome {
        retained: true,
        truncated: raw.truncated,
    }
}
pub(crate) fn stacks_pending() -> bool {
    allocation::stack_callbacks_inflight() != 0
}
pub(crate) fn details(snapshot: &AllocationSnapshot) -> Option<StackDetails> {
    let stack = snapshot.diagnostics.as_ref()?.stack.as_ref()?;
    let callbacks_drained = !stacks_pending();
    let collector = COLLECTOR.lock().unwrap_or_else(|p| p.into_inner());
    let raw: Vec<_> = collector.slots.iter().flatten().copied().collect();
    let identity_matches = raw.iter().all(|r| {
        r.ticket.capture_id == snapshot.capture_id && r.ticket.correlation == collector.correlation
    });
    let retained_after_drain = raw.len();
    let retained_count_matches_endpoint = if stack.inflight == 0 {
        retained_after_drain as u64 == stack.retained
    } else {
        (retained_after_drain as u64) >= stack.retained
            && (retained_after_drain as u64) <= stack.retained.saturating_add(stack.inflight)
    };
    let details = StackDetails {
        correlation: collector.correlation,
        raw,
        late_or_wrong_epoch: collector.late,
        raw_js_stacks: None,
        snapshot_capture_id: snapshot.capture_id,
        identity_matches,
        callbacks_drained,
        endpoint_inflight: stack.inflight,
        retained_at_endpoint: stack.retained,
        retained_after_drain,
        retained_count_matches_endpoint,
        retained_after_drain_not_in_endpoint_count: (retained_after_drain as u64)
            .saturating_sub(stack.retained),
        symbolization: "raw actual stacks; source resolution must use exact Native executable/startup load map/dSYM or wasm/name/DWARF artifact; unresolved frames remain unresolved; endpoint inflight invalidates sample, drained raw is still retained",
    };
    drop(collector);
    #[cfg(target_arch = "wasm32")]
    {
        let mut details = details;
        details.raw_js_stacks = Some(js_export());
        return Some(details);
    }
    #[cfg(not(target_arch = "wasm32"))]
    Some(details)
}
fn warm_stack_backend() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut pointers = [std::ptr::null_mut::<std::ffi::c_void>(); FRAME_LIMIT];
        let count = unsafe { libc::backtrace(pointers.as_mut_ptr(), FRAME_LIMIT as i32) };
        if count <= 0 {
            return Err("Native backtrace warmup returned no frames".into());
        }
        capture_native_images()?;
    }
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "macos")))]
    return Err("Native allocation stack backend currently requires macOS".into());
    #[cfg(target_arch = "wasm32")]
    {
        js_prepare(0, 0);
        if js_capture(0, 0, 0) == 0 {
            return Err("Web actual Error.stack warmup failed".into());
        }
        js_prepare(0, 0);
    }
    Ok(())
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
let state={lo:0,hi:0,slots:new Array(1024).fill(null),busy:false};
export function cellAllocationStacksPrepare(lo,hi){state={lo:lo>>>0,hi:hi>>>0,slots:new Array(1024).fill(null),busy:false};}
export function cellAllocationStacksCapture(lo,hi,slot){
 if(state.busy||state.lo!==(lo>>>0)||state.hi!==(hi>>>0)||slot>=1024)return 0;
 state.busy=true;let saved;let changed=false;
 try{
  saved=Error.stackTraceLimit;Error.stackTraceLimit=128;changed=true;
  const raw=String(new Error('cell allocation diagnostic actual wasm stack').stack||'');
  if(!raw.trim()||!raw.includes('\n'))return 0;
  const truncated=raw.length>65536||raw.split('\n').length-1>=128;
  state.slots[slot]=raw.slice(0,65536);return truncated?2:1;
 }catch(_){return 0;}finally{if(changed){try{Error.stackTraceLimit=saved;}catch(_){}}state.busy=false;}
}
export function cellAllocationStacksExport(){return JSON.stringify({correlation_lo:state.lo,correlation_hi:state.hi,stacks:state.slots,scope:'actual Error.stack; retained text limit65536 UTF-16 code units and128frames; transient JS Error allocations are outside Rust GlobalAlloc'});}
"#)]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_name=cellAllocationStacksPrepare)]
    fn js_prepare(lo: u32, hi: u32);
    #[wasm_bindgen::prelude::wasm_bindgen(js_name=cellAllocationStacksCapture)]
    fn js_capture(lo: u32, hi: u32, slot: u32) -> u32;
    #[wasm_bindgen::prelude::wasm_bindgen(js_name=cellAllocationStacksExport)]
    fn js_export() -> String;
}
