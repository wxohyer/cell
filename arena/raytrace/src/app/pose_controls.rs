//! Temporary Native pose preview. Semantic intents own Draft/confirmation;
//! widgets never become source data or a Project authoring authority.
use super::*;
use crate::{
    cpu_budget::{CpuOwned, host_cpu_budget},
    input::{IDENTITY, Matrix4},
    snapshot::{
        instance_pose::{PoseDescription, PoseOverride, SharedPreparedInstancePose},
        pose_source::SharedFrozenPoseSource,
    },
};
use render::pathtrace::job::InstanceRefitRequest;
use std::{mem::size_of, sync::Weak};

const MAX_ENTRIES: usize = 256;
const FIELD_NAMES: [&str; 9] = [
    "pose-tx", "pose-ty", "pose-tz", "pose-rx", "pose-ry", "pose-rz", "pose-sx", "pose-sy",
    "pose-sz",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalPoseDelta {
    pub translation: [f64; 3],
    pub rotation_degrees: [f64; 3],
    pub scale: [f64; 3],
}
impl Default for LocalPoseDelta {
    fn default() -> Self {
        Self {
            translation: [0.; 3],
            rotation_degrees: [0.; 3],
            scale: [1.; 3],
        }
    }
}
impl LocalPoseDelta {
    fn values(self) -> [f64; 9] {
        [
            self.translation[0],
            self.translation[1],
            self.translation[2],
            self.rotation_degrees[0],
            self.rotation_degrees[1],
            self.rotation_degrees[2],
            self.scale[0],
            self.scale[1],
            self.scale[2],
        ]
    }
    fn with_field(mut self, index: usize, value: f64) -> Self {
        match index {
            0..=2 => self.translation[index] = value,
            3..=5 => self.rotation_degrees[index - 3] = value,
            _ => self.scale[index - 6] = value,
        };
        self
    }
    fn validate(self) -> Result<(), String> {
        if self.values().iter().any(|v| !v.is_finite())
            || self.translation.iter().any(|v| v.abs() > 1e6)
            || self.rotation_degrees.iter().any(|v| v.abs() > 360.)
            || self.scale.iter().any(|v| v.abs() < 1e-6 || v.abs() > 100.)
        {
            return Err("本地姿态需要有限平移/旋转和非零缩放；保留已确认姿态".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub enum PosePreviewIntent {
    Select(u32),
    Update(LocalPoseDelta),
    Apply,
    RestoreSelected,
    RestoreAll,
    CancelDraft,
}
#[derive(Clone, Copy)]
struct Entry {
    ordinal: u32,
    delta: LocalPoseDelta,
}
struct Plan {
    entries: CpuOwned<Vec<Entry>>,
    description: CpuOwned<PoseDescription>,
    request: InstanceRefitRequest,
    generation: u64,
    serial: u64,
    device: Weak<render::core::device_resources::DeviceResources>,
}
struct Work {
    plan: Plan,
    cancel: Arc<AtomicBool>,
    receiver: Receiver<Result<SharedPreparedInstancePose, String>>,
}
pub(super) struct PoseControls {
    pub(super) source: Option<SharedFrozenPoseSource>,
    pub(super) staged_source: Option<(u64, Result<SharedFrozenPoseSource, String>)>,
    entries: Vec<Entry>,
    selected: u32,
    draft: LocalPoseDelta,
    pub(super) current: Option<SharedPreparedInstancePose>,
    work: Option<Work>,
    queued: Option<Plan>,
    serial: u64,
    comparison_restricted: bool,
    last_presented_tag: Option<u64>,
    last_pending: bool,
}
impl PoseControls {
    pub(super) fn new() -> Result<CpuOwned<Box<Self>>, String> {
        let bytes = size_of::<Self>() + size_of::<Box<Self>>() + MAX_ENTRIES * size_of::<Entry>();
        let mut phase = host_cpu_budget()
            .reserve(bytes)
            .map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(MAX_ENTRIES)
            .map_err(|_| "姿态控件分配失败")?;
        let retained =
            size_of::<Self>() + size_of::<Box<Self>>() + entries.capacity() * size_of::<Entry>();
        phase
            .own(
                Box::new(Self {
                    source: None,
                    staged_source: None,
                    entries,
                    selected: 0,
                    draft: Default::default(),
                    current: None,
                    work: None,
                    queued: None,
                    serial: 0,
                    comparison_restricted: false,
                    last_presented_tag: None,
                    last_pending: false,
                }),
                retained,
            )
            .map_err(|e| e.to_string())
    }
    fn selected_delta(&self) -> LocalPoseDelta {
        self.entries
            .iter()
            .find(|v| v.ordinal == self.selected)
            .map_or(Default::default(), |v| v.delta)
    }
    fn dirty(&self) -> bool {
        self.draft != self.selected_delta()
    }
    fn stop_work(&mut self) {
        if let Some(work) = &self.work {
            work.cancel.store(true, Ordering::Release);
        }
        self.queued = None;
    }
    fn reset_source(&mut self, source: Option<SharedFrozenPoseSource>) {
        self.stop_work();
        self.source = source;
        self.current = None;
        self.entries.clear();
        self.selected = 0;
        self.draft = Default::default();
    }
    fn non_base(&self) -> bool {
        !self.entries.is_empty()
            || self
                .current
                .as_ref()
                .is_some_and(|v| v.candidate().statistics().changed_instances != 0)
    }
}
impl Drop for PoseControls {
    fn drop(&mut self) {
        self.stop_work();
    }
}

fn multiply(a: Matrix4, b: Matrix4) -> Matrix4 {
    std::array::from_fn(|column| {
        std::array::from_fn(|row| (0..4).map(|i| a[i][row] * b[column][i]).sum())
    })
}
/// Absolute source world = original baseWorld * T * Rz * Ry * Rx * S.
/// Identity uses the original bits, including signed zero; there is no TRS
/// decomposition of potentially nonuniform/sheared imported matrices.
fn absolute_world(base: Matrix4, delta: LocalPoseDelta) -> Result<Matrix4, String> {
    delta.validate()?;
    if delta == LocalPoseDelta::default() {
        return Ok(base);
    }
    let mut t = IDENTITY;
    for i in 0..3 {
        t[3][i] = delta.translation[i];
    }
    let [x, y, z] = delta.rotation_degrees.map(f64::to_radians);
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    let rx = [
        [1., 0., 0., 0.],
        [0., cx, sx, 0.],
        [0., -sx, cx, 0.],
        [0., 0., 0., 1.],
    ];
    let ry = [
        [cy, 0., -sy, 0.],
        [0., 1., 0., 0.],
        [sy, 0., cy, 0.],
        [0., 0., 0., 1.],
    ];
    let rz = [
        [cz, sz, 0., 0.],
        [-sz, cz, 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let mut scale = IDENTITY;
    for i in 0..3 {
        scale[i][i] = delta.scale[i];
    }
    Ok(multiply(
        base,
        multiply(t, multiply(rz, multiply(ry, multiply(rx, scale)))),
    ))
}

impl RaytraceApp {
    pub(super) fn stage_pose_source(
        &mut self,
        generation: u64,
        result: Result<SharedFrozenPoseSource, String>,
    ) {
        if generation == self.generation {
            if let Some(pose) = &mut self.pose_controls {
                pose.staged_source = Some((generation, result));
            }
        }
    }
    pub(super) fn accept_pose_source(&mut self) {
        let Some(mut pose) = self.pose_controls.take() else {
            return;
        };
        let result = pose
            .staged_source
            .take()
            .filter(|(generation, _)| *generation == self.generation)
            .map(|(_, v)| v);
        let source = match result {
            Some(Ok(source)) => Some(source),
            Some(Err(error)) => {
                self.status(format!("姿态来源冻结失败：{error}；普通渲染可继续"));
                None
            }
            None => None,
        };
        pose.reset_source(source);
        self.pose_controls = Some(pose);
        self.sync_pose_controls();
    }
    pub(super) fn invalidate_pose_work(&mut self) {
        if let Some(pose) = &mut self.pose_controls {
            pose.stop_work();
        }
    }
    pub(super) fn pose_export_qualification(
        &self,
    ) -> Result<Option<SharedPreparedInstancePose>, String> {
        let Some(pose) = &self.pose_controls else {
            return Ok(None);
        };
        if pose.dirty() || pose.work.is_some() || pose.queued.is_some() {
            return Err("姿态草稿或准备尚未确认，请应用或取消编辑后导出".into());
        }
        let Some(current) = &pose.current else {
            return Ok(None);
        };
        let job = self.job.as_ref().ok_or("姿态作业尚未建立")?;
        if !job.tracer.instance_refit_pending()
            && current.candidate().statistics().changed_instances == 0
            && job.tracer.applied_instance_refit().is_none()
        {
            return Ok(if pose.non_base() {
                Some(current.clone())
            } else {
                None
            });
        }
        if job.tracer.instance_refit_pending()
            || !job
                .tracer
                .applied_instance_refit()
                .is_some_and(|v| v.dynamic_digest() == current.candidate().dynamic_digest())
        {
            return Err("姿态尚未完成 GPU 准备，请等待后导出".into());
        }
        Ok(if pose.non_base() {
            Some(current.clone())
        } else {
            None
        })
    }
    pub(super) fn pose_allows_render_mode(&mut self, key: &str) -> bool {
        if key != "trace"
            && self
                .pose_controls
                .as_ref()
                .is_some_and(|pose| pose.comparison_restricted)
        {
            self.status("预览姿态仅支持光追；光栅与分屏尚未投影此姿态，请先恢复全部");
            self.sync_render_mode();
            return false;
        }
        true
    }
    pub(super) fn sync_pose_controls(&mut self) {
        let (count, selected, delta, dirty, work, non_base) = self.pose_controls.as_ref().map_or(
            (0, 0, Default::default(), false, false, false),
            |p| {
                (
                    p.source.as_ref().map_or(0, |v| v.instance_count()),
                    p.selected,
                    p.draft,
                    p.dirty(),
                    p.work.is_some() || p.queued.is_some(),
                    p.non_base(),
                )
            },
        );
        let enabled = count > 0 && self.loading.is_none() && self.next_source.is_none();
        self.number_control("pose-instance", selected as f64, enabled);
        if let Some(id) = self.ui.output().id("pose-instance") {
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(n) = w.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        n.set_bounds(Some(0.), Some(count.saturating_sub(1) as f64));
                    }
                });
        }
        for (name, value) in FIELD_NAMES.into_iter().zip(delta.values()) {
            self.number_control(name, value, enabled);
        }
        for name in [
            "pose-apply",
            "pose-restore-selected",
            "pose-restore-all",
            "pose-cancel-draft",
        ] {
            if let Some(id) = self.ui.output().id(name) {
                self.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(button) = w.as_any_mut().downcast_mut::<eui::Button>() {
                            button.set_enabled(enabled);
                        }
                    });
            }
        }
        let state = if count == 0 {
            "冻结来源尚未就绪，姿态输入不可用".into()
        } else if work {
            format!(
                "实例 {selected} / {} · 后台准备；保留已确认完整图",
                count - 1
            )
        } else if dirty {
            format!("实例 {selected} / {} · 草稿未应用", count - 1)
        } else {
            let waiting = self.job.as_ref().is_some_and(|j| {
                j.tracer.instance_refit_pending()
                    || (non_base
                        && j.tracer
                            .presented_view()
                            .is_none_or(|v| v.host_view_tag != self.material_generation))
            });
            format!(
                "实例 {selected} / {} · {}",
                count - 1,
                if waiting {
                    "已确认，等待新完整图"
                } else if non_base {
                    "预览姿态已应用 · 仅光追"
                } else {
                    "基底姿态"
                }
            )
        };
        self.set_text("lab.pose-state", state);
        self.pending_ui = true;
        let restricted = self
            .pose_controls
            .as_ref()
            .is_some_and(|p| p.comparison_restricted);
        self.select(
            "render-mode",
            Some(vec![
                eui::SelectOption::new("trace", "光追"),
                eui::SelectOption::new("raster", "光栅").with_disabled(restricted),
                eui::SelectOption::new("split", "同镜头分屏").with_disabled(restricted),
            ]),
            match self.render_mode {
                raster_controls::RenderMode::Trace => "trace",
                raster_controls::RenderMode::Raster => "raster",
                raster_controls::RenderMode::Split => "split",
            },
        );
    }
    pub(super) fn change_pose_number(&mut self, name: &str, value: f64) -> bool {
        if name == "pose-instance" {
            let result = if value.is_finite()
                && value >= 0.
                && value.fract() == 0.
                && value <= u32::MAX as f64
            {
                self.pose_preview(PosePreviewIntent::Select(value as u32))
            } else {
                Err("实例序号需要整数".into())
            };
            if let Err(e) = result {
                self.status(e);
                self.sync_pose_controls();
            }
            return true;
        }
        let Some(index) = FIELD_NAMES.iter().position(|v| *v == name) else {
            return false;
        };
        if let Some(pose) = &self.pose_controls {
            let delta = pose.draft.with_field(index, value);
            if let Err(e) = self.pose_preview(PosePreviewIntent::Update(delta)) {
                self.status(e);
                self.sync_pose_controls();
            }
        }
        true
    }
    /// Device-independent temporary preview intents, shared by commands/tests.
    /// No author document, source world, Undo or Project history is mutated.
    pub fn pose_preview(&mut self, intent: PosePreviewIntent) -> Result<(), String> {
        let mut pose = self.pose_controls.take().ok_or("姿态控件预算不可用")?;
        let result = (|| {
            if matches!(intent, PosePreviewIntent::CancelDraft) {
                pose.stop_work();
                pose.draft = pose.selected_delta();
                return Ok(());
            }
            let source = pose.source.as_ref().ok_or("冻结姿态来源尚未就绪")?;
            if self.loading.is_some() || self.next_source.is_some() {
                return Err("来源正在加载，请稍后编辑预览姿态".into());
            }
            match intent {
                PosePreviewIntent::Select(index) => {
                    if index as usize >= source.instance_count() {
                        return Err("实例序号超出冻结来源".into());
                    }
                    if index != pose.selected {
                        pose.stop_work();
                        pose.selected = index;
                        pose.draft = pose.selected_delta();
                    }
                }
                PosePreviewIntent::Update(delta) => {
                    if delta.values().iter().any(|v| !v.is_finite()) {
                        return Err("姿态字段必须有限".into());
                    }
                    if delta != pose.draft {
                        pose.stop_work();
                        pose.draft = delta;
                    }
                }
                _ => {
                    let budget = host_cpu_budget();
                    let mut phase = budget
                        .reserve(size_of::<Vec<Entry>>() + MAX_ENTRIES * size_of::<Entry>())
                        .map_err(|e| e.to_string())?;
                    let mut entries = Vec::new();
                    entries
                        .try_reserve_exact(MAX_ENTRIES)
                        .map_err(|_| "姿态计划分配失败")?;
                    entries.extend_from_slice(&pose.entries);
                    if matches!(intent, PosePreviewIntent::RestoreAll) {
                        entries.clear();
                    } else {
                        if matches!(intent, PosePreviewIntent::Apply) {
                            pose.draft.validate()?;
                        }
                        entries.retain(|v| v.ordinal != pose.selected);
                        if matches!(intent, PosePreviewIntent::Apply)
                            && pose.draft != LocalPoseDelta::default()
                        {
                            if entries.len() == MAX_ENTRIES {
                                return Err("预览姿态最多256个实例".into());
                            }
                            entries.push(Entry {
                                ordinal: pose.selected,
                                delta: pose.draft,
                            });
                        }
                        // Ordinals are unique; in-place sorting needs no stable
                        // merge scratch outside this plan's admitted allocation.
                        entries.sort_unstable_by_key(|v| v.ordinal);
                    }
                    let retained =
                        size_of::<Vec<Entry>>() + entries.capacity() * size_of::<Entry>();
                    let entries = phase.own(entries, retained).map_err(|e| e.to_string())?;
                    let mut phase = budget
                        .reserve(
                            size_of::<PoseDescription>() + MAX_ENTRIES * size_of::<PoseOverride>(),
                        )
                        .map_err(|e| e.to_string())?;
                    let mut overrides = Vec::new();
                    overrides
                        .try_reserve_exact(entries.len().max(1))
                        .map_err(|_| "姿态描述分配失败")?;
                    for entry in entries.iter() {
                        overrides.push(PoseOverride::new(
                            entry.ordinal,
                            absolute_world(
                                source.original_worlds()[entry.ordinal as usize],
                                entry.delta,
                            )?,
                        )?);
                    }
                    if overrides.is_empty() {
                        overrides.push(PoseOverride::new(
                            pose.selected,
                            source.original_worlds()[pose.selected as usize],
                        )?);
                    }
                    let description = PoseDescription { overrides };
                    let retained = description.retained_bytes();
                    let description = phase
                        .own(description, retained)
                        .map_err(|e| e.to_string())?;
                    let job = self
                        .job
                        .as_mut()
                        .ok_or("GPU 作业尚未建立，请等待首帧后应用姿态")?;
                    let request = job.begin_instance_refit_request()?;
                    let serial = pose.serial.checked_add(1).ok_or("姿态请求序号耗尽")?;
                    pose.serial = serial;
                    let plan = Plan {
                        entries,
                        description,
                        request,
                        generation: self.generation,
                        serial,
                        device: Arc::downgrade(&job.domain),
                    };
                    if let Some(work) = &pose.work {
                        work.cancel.store(true, Ordering::Release);
                    }
                    pose.queued = Some(plan);
                }
            }
            Ok(())
        })();
        if result.is_err()
            && matches!(
                intent,
                PosePreviewIntent::Apply
                    | PosePreviewIntent::RestoreAll
                    | PosePreviewIntent::RestoreSelected
            )
        {
            pose.draft = pose.selected_delta();
        }
        self.pose_controls = Some(pose);
        self.start_pose_worker();
        self.sync_pose_controls();
        result
    }
    pub(super) fn start_pose_worker(&mut self) {
        let Some(mut pose) = self.pose_controls.take() else {
            return;
        };
        if pose.work.is_some() {
            self.pose_controls = Some(pose);
            return;
        }
        let Some(plan) = pose.queued.take() else {
            self.pose_controls = Some(pose);
            return;
        };
        let Some(source) = pose.source.clone() else {
            self.pose_controls = Some(pose);
            return;
        };
        let cancel_bytes = crate::cpu_resources::ARC_HEADER + size_of::<AtomicBool>();
        let mut cancel_phase = match host_cpu_budget().reserve(cancel_bytes) {
            Ok(phase) => phase,
            Err(error) => {
                pose.draft = pose.selected_delta();
                self.pose_controls = Some(pose);
                self.status(format!("姿态取消标记准入失败：{error}"));
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        if let Err(error) = cancel_phase.bind_arc(&cancel, cancel_bytes) {
            pose.draft = pose.selected_delta();
            self.pose_controls = Some(pose);
            self.status(format!("姿态取消标记登记失败：{error}"));
            return;
        }
        let stop = cancel.clone();
        let wake = self.wake.clone();
        let (send, receiver) = mpsc::channel();
        // The bounded description stays owned by the UI plan; a separately
        // admitted clone follows the worker. No geometry or App/Job is captured.
        let budget = host_cpu_budget();
        let bytes = plan.description.retained_bytes();
        let description = match budget.reserve(bytes).and_then(|mut phase| {
            let value = (*plan.description).clone();
            phase.own(value, bytes)
        }) {
            Ok(value) => value,
            Err(e) => {
                pose.draft = pose.selected_delta();
                self.pose_controls = Some(pose);
                self.status(format!("姿态准备准入失败：{e}"));
                return;
            }
        };
        std::thread::spawn(move || {
            let result = source
                .prepare_description(&description, budget, &|| stop.load(Ordering::Acquire))
                .and_then(|value| SharedPreparedInstancePose::new(value, budget));
            let _ = send.send(result);
            if let Some(wake) = wake {
                wake();
            }
        });
        pose.work = Some(Work {
            plan,
            cancel,
            receiver,
        });
        self.pose_controls = Some(pose);
    }
    pub(super) fn pump_pose(&mut self) {
        let Some(mut pose) = self.pose_controls.take() else {
            return;
        };
        let mut changed = false;
        let result = pose
            .work
            .as_ref()
            .and_then(|work| match work.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("姿态准备线程已退出".into())),
            });
        if let Some(result) = result {
            changed = true;
            let work = pose.work.take().unwrap();
            let current = !work.cancel.load(Ordering::Acquire)
                && work.plan.serial == pose.serial
                && work.plan.generation == self.generation
                && work.plan.device.upgrade().is_some_and(|device| {
                    self.domain
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(&device, current))
                });
            if current {
                let accepted = result.and_then(|pair| {
                    if !self
                        .prepared
                        .as_ref()
                        .is_some_and(|base| Arc::ptr_eq(base, pair.candidate().base_scene()))
                    {
                        return Err("姿态来源已更换，保留当前预览".into());
                    }
                    let tag = self
                        .material_generation
                        .checked_add(1)
                        .ok_or("预览帧标记耗尽")?;
                    let changed = self
                        .job
                        .as_mut()
                        .ok_or("姿态作业已更换")?
                        .apply_instance_refit_request(
                            &work.plan.request,
                            pair.candidate().clone(),
                            tag,
                        )?;
                    Ok((pair, changed, tag))
                });
                match accepted {
                    Ok((pair, changed, tag)) => {
                        pose.entries.clear();
                        pose.entries.extend_from_slice(&work.plan.entries);
                        pose.draft = pose.selected_delta();
                        pose.current = Some(pair);
                        if changed {
                            self.material_generation = tag;
                            self.retire_denoise();
                            self.export_requested = None;
                            self.sampling_clock.reset_at(Instant::now());
                            self.navigation_invalidate("pose_changed");
                        }
                        if pose.non_base() {
                            pose.comparison_restricted = true;
                            self.render_mode = raster_controls::RenderMode::Trace;
                            self.sync_render_mode();
                        }
                        self.status("预览姿态已确认 · 等待新完整画面；源资产未修改");
                    }
                    Err(error) => {
                        pose.draft = pose.selected_delta();
                        self.status(format!("姿态应用失败：{error}；保留已确认姿态"));
                    }
                }
            }
        }
        let tag = self
            .job
            .as_ref()
            .and_then(|j| j.tracer.presented_view().map(|v| v.host_view_tag));
        let pending = self
            .job
            .as_ref()
            .is_some_and(|j| j.tracer.instance_refit_pending());
        if tag != pose.last_presented_tag || pending != pose.last_pending {
            pose.last_presented_tag = tag;
            pose.last_pending = pending;
            changed = true;
        }
        if pose.comparison_restricted
            && !pose.non_base()
            && !pending
            && tag == Some(self.material_generation)
            && self.job.as_ref().is_some_and(|j| {
                j.tracer
                    .applied_instance_refit()
                    .is_none_or(|v| v.statistics().changed_instances == 0)
            })
        {
            pose.comparison_restricted = false;
            changed = true;
        }
        self.pose_controls = Some(pose);
        self.start_pose_worker();
        self.sync_pose_current_job();
        if changed {
            self.sync_pose_controls();
        }
    }
    pub(super) fn sync_pose_current_job(&mut self) {
        let pair = self.pose_controls.as_ref().and_then(|p| p.current.clone());
        let Some(pair) = pair else {
            return;
        };
        let Some(job) = &mut self.job else {
            return;
        };
        // Automatic replay after an ABI/job replacement must not reinterpret
        // Cancel as a reset. Retain current until an explicit reset/restore.
        if job.cancelled || job.tracer.instance_refit_pending() {
            return;
        }
        let current = job
            .tracer
            .applied_instance_refit()
            .map(|v| v.dynamic_digest());
        if current == Some(pair.candidate().dynamic_digest())
            || (current.is_none() && pair.candidate().statistics().changed_instances == 0)
        {
            return;
        }
        if let Err(e) =
            job.set_instance_refit_tagged(pair.candidate().clone(), self.material_generation)
        {
            self.status(format!("姿态重建失败：{e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> RaytraceApp {
        RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        )
    }
    fn load_into(app: &mut RaytraceApp) {
        app.selected_model = "materials".into();
        app.selected_environment = "original".into();
        app.stage = StageOptions::default();
        let loaded = crate::loader::load(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Materials,
                environment: EnvironmentSource::Original,
                stage: StageOptions::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        let source = SharedFrozenPoseSource::from_source(
            &loaded.scene,
            &loaded.prepared,
            host_cpu_budget(),
            &|| false,
        )
        .unwrap();
        let (send, receiver) = mpsc::channel();
        send.send((app.generation, LoadEvent::PoseSource(Ok(source))))
            .unwrap();
        send.send((app.generation, LoadEvent::Finished(Ok(loaded))))
            .unwrap();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_load();
        app.pump_load();
    }
    fn number(app: &mut RaytraceApp, name: &str, value: f64) {
        app.adjust(
            &UiAction::new(
                app.ui.output().id(name).unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Number(value)),
        );
    }

    #[test]
    fn local_postmultiply_keeps_identity_bits_and_imported_shear() {
        let mut base = IDENTITY;
        base[0][0] = 2.;
        base[1][1] = 3.;
        base[2][2] = 4.;
        base[0][1] = 0.25;
        base[1][0] = -0.;
        base[3] = [1e7 + 0.125, 2., 3., 1.];
        assert_eq!(
            absolute_world(base, Default::default())
                .unwrap()
                .map(|v| v.map(f64::to_bits)),
            base.map(|v| v.map(f64::to_bits))
        );
        let result = absolute_world(
            base,
            LocalPoseDelta {
                translation: [0.5, -0.25, 1.],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result[3], [1e7 + 1.125, 1.375, 7., 1.]);
        assert_eq!(result[0], base[0]);
        let rotated = absolute_world(
            IDENTITY,
            LocalPoseDelta {
                rotation_degrees: [0., 0., 90.],
                scale: [-2., 3., 4.],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(rotated[0][0].abs() < 1e-12 && (rotated[0][1] + 2.).abs() < 1e-12);
        assert!((rotated[1][0] + 3.).abs() < 1e-12 && rotated[1][1].abs() < 1e-12);
        assert_eq!(rotated[2][2], 4.);
        assert!(
            absolute_world(
                base,
                LocalPoseDelta {
                    scale: [0., 1., 1.],
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            absolute_world(
                base,
                LocalPoseDelta {
                    translation: [f64::NAN, 0., 0.],
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    #[test]
    fn pose_commands_and_draft_do_not_mutate_source_or_create_gpu_work() {
        let mut app = app();
        for name in [
            "pose-apply",
            "pose-cancel-draft",
            "pose-restore-selected",
            "pose-restore-all",
        ] {
            assert_eq!(
                app.ui.command_for(app.ui.output().id(name).unwrap()),
                Some(name)
            );
        }
        assert!(app.pose_preview(PosePreviewIntent::Select(0)).is_err());
        load_into(&mut app);
        let source = app
            .source
            .as_ref()
            .unwrap()
            .instances
            .iter()
            .map(|v| v.world.map(|v| v.map(f64::to_bits)))
            .collect::<Vec<_>>();
        let camera = app.camera;
        let settings = app.settings;
        let generation = app.material_generation;
        number(&mut app, "pose-instance", 1.);
        number(&mut app, "pose-tx", 0.2);
        number(&mut app, "pose-ry", 30.);
        number(&mut app, "pose-sx", -1.);
        let draft = app.pose_controls.as_ref().unwrap().draft;
        number(&mut app, "pose-instance", 1.);
        app.pose_preview(PosePreviewIntent::Update(draft)).unwrap();
        assert_eq!(
            app.pose_controls.as_ref().unwrap().draft,
            draft,
            "same target/value cannot discard a draft"
        );
        assert!(app.pose_controls.as_ref().unwrap().dirty());
        assert!(app.pose_controls.as_ref().unwrap().entries.is_empty());
        assert!(app.job.is_none());
        assert_eq!(app.camera, camera);
        assert_eq!(app.settings, settings);
        assert_eq!(app.material_generation, generation);
        assert!(app.pose_export_qualification().is_err());
        app.execute("pose-cancel-draft");
        assert!(!app.pose_controls.as_ref().unwrap().dirty());
        assert!(app.pose_controls.as_ref().unwrap().current.is_none());
        number(&mut app, "pose-sx", 0.);
        app.execute("pose-apply");
        assert_eq!(
            app.pose_controls.as_ref().unwrap().draft,
            LocalPoseDelta::default()
        );
        assert!(
            app.pose_preview(PosePreviewIntent::Select(u32::MAX))
                .is_err()
        );
        assert_eq!(
            app.source
                .as_ref()
                .unwrap()
                .instances
                .iter()
                .map(|v| v.world.map(|v| v.map(f64::to_bits)))
                .collect::<Vec<_>>(),
            source
        );
    }
    #[test]
    fn missing_frozen_event_disables_pose_without_changing_load_success() {
        let mut app = app();
        let loaded = crate::loader::load(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Materials,
                environment: EnvironmentSource::Original,
                stage: StageOptions::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        let (send, receiver) = mpsc::channel();
        send.send((app.generation, LoadEvent::Finished(Ok(loaded))))
            .unwrap();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_load();
        assert!(app.prepared.is_some());
        assert!(app.pose_controls.as_ref().unwrap().source.is_none());
        assert!(
            app.pose_preview(PosePreviewIntent::Update(Default::default()))
                .is_err()
        );
    }

    fn gpu_domain() -> Arc<render::core::device_resources::DeviceResources> {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    apply_limit_buckets: false,
                    ..Default::default()
                })
                .await
                .unwrap();
            let profile = render::core::device_profile::for_adapter(
                &adapter,
                render::core::device_profile::GpuRequirements {
                    required_compute_storage_buffers: 8,
                    preferred_compute_storage_buffers: 8,
                },
            )
            .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            eprintln!("pose controller GPU {:?}", adapter.get_info());
            render::core::device_resources::DeviceResources::new(
                instance,
                device,
                queue,
                Default::default(),
            )
        })
    }
    fn until(app: &mut RaytraceApp, done: impl Fn(&RaytraceApp) -> bool) {
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        while !done(app) {
            assert!(Instant::now() < deadline, "pose controller watchdog");
            app.pump();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    #[test]
    #[ignore = "actual GPU controller Draft/confirm, coalescing, restore and ABI replay; no Window"]
    fn actual_controller_pose_confirmation_replay_restore_and_abi_replacement() {
        let mut app = app();
        load_into(&mut app);
        let domain = gpu_domain();
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        app.domain = Some(domain.clone());
        app.resolution = 64;
        app.target_spp = 4;
        app.settings.seed = 137;
        app.denoise_enabled = false;
        until(&mut app, |app| {
            app.job.as_ref().is_some_and(|j| j.is_complete())
        });
        let original = app.job.as_ref().unwrap().image.clone().unwrap();
        let original_epoch = app.job.as_ref().unwrap().tracer.epoch();
        let source = app
            .source
            .as_ref()
            .unwrap()
            .instances
            .iter()
            .map(|v| v.world.map(|v| v.map(f64::to_bits)))
            .collect::<Vec<_>>();
        number(&mut app, "pose-instance", 1.);
        number(&mut app, "pose-tx", 0.2);
        number(&mut app, "pose-sx", -1.);
        assert_eq!(app.job.as_ref().unwrap().tracer.epoch(), original_epoch);
        assert!(app.capture_render_snapshot().is_err());
        app.execute("pose-apply");
        number(&mut app, "pose-tx", 0.35);
        app.execute("pose-apply");
        until(&mut app, |app| {
            app.pose_controls
                .as_ref()
                .is_some_and(|p| p.current.is_some() && p.work.is_none() && p.queued.is_none())
                && app.job.as_ref().is_some_and(|j| j.is_complete())
        });
        assert_eq!(
            app.pose_controls.as_ref().unwrap().entries[0]
                .delta
                .translation[0],
            0.35
        );
        assert_eq!(app.render_mode, raster_controls::RenderMode::Trace);
        assert!(!app.pose_allows_render_mode("split"));
        let accepted = app.job.as_ref().unwrap().image.clone().unwrap();
        let captured = app
            .capture_render_snapshot()
            .unwrap()
            .freeze(host_cpu_budget())
            .unwrap();
        assert!(captured.has_instance_pose());
        let bytes = captured.encode(host_cpu_budget()).unwrap();
        let decoded =
            crate::snapshot::RenderJobSnapshot::decode(&bytes, host_cpu_budget(), &|| false)
                .unwrap();
        let loaded = decoded
            .load(
                std::path::Path::new("/Volumes/App/codex/Cell-raytrace-qa/rt4q"),
                &|| false,
            )
            .unwrap();
        let pair = decoded
            .prepare_pose(&loaded, host_cpu_budget(), &|| false)
            .unwrap()
            .unwrap();
        let mut reference = RenderJob::new_with_priority_and_abi(
            domain.clone(),
            loaded.prepared.clone(),
            crate::snapshot::camera(&decoded.parameters, loaded.prepared.origin()).unwrap(),
            64,
            64,
            4,
            render::core::gpu_work::GpuWorkPriority::Background,
            render::pathtrace::TraceAbi::Compact4,
        )
        .unwrap();
        reference.settings =
            crate::snapshot::trace_settings_at(&decoded.parameters, loaded.prepared.origin())
                .unwrap();
        reference
            .set_instance_refit(pair.candidate().clone())
            .unwrap();
        reference.tile_pixels = decoded.parameters.output.batch_pixels;
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        while !reference.is_complete() {
            assert!(Instant::now() < deadline);
            reference.advance().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&accepted.pixels),
            bytemuck::cast_slice::<_, u8>(&reference.image.as_ref().unwrap().pixels)
        );
        assert_eq!(accepted.samples, reference.image.as_ref().unwrap().samples);
        app.select_buffer_abi("extended8");
        assert!(
            app.job
                .as_ref()
                .unwrap()
                .tracer
                .applied_instance_refit()
                .is_none()
        );
        assert!(!app.job.as_ref().unwrap().tracer.instance_refit_pending());
        let current_pose_digest = app
            .pose_controls
            .as_ref()
            .unwrap()
            .current
            .as_ref()
            .unwrap()
            .candidate()
            .dynamic_digest();
        app.execute("cancel");
        let cancelled_epoch = app.job.as_ref().unwrap().tracer.epoch();
        let cancelled_upload = app.job.as_ref().unwrap().tracer.preparation_progress();
        for _ in 0..4 {
            app.pump();
            domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(2)),
                })
                .unwrap();
            app.pump();
            let job = app.job.as_ref().unwrap();
            assert!(job.cancelled, "automatic pose replay cannot clear Cancel");
            assert!(!job.tracer.instance_refit_pending());
            assert!(job.tracer.applied_instance_refit().is_none());
            assert_eq!(job.completed_spp(), 0);
            assert_eq!(job.tracer.epoch(), cancelled_epoch);
            assert_eq!(
                job.tracer.preparation_progress(),
                cancelled_upload,
                "cancelled replacement must not start scene uploads"
            );
            assert_eq!(
                app.pose_controls
                    .as_ref()
                    .unwrap()
                    .current
                    .as_ref()
                    .unwrap()
                    .candidate()
                    .dynamic_digest(),
                current_pose_digest
            );
        }
        app.execute("reset"); // Explicit intent makes replay eligible again.
        assert!(!app.job.as_ref().unwrap().cancelled);
        until(&mut app, |app| {
            app.job.as_ref().is_some_and(|j| j.is_complete())
        });
        assert_eq!(
            app.job.as_ref().unwrap().tracer.actual_abi(),
            render::pathtrace::TraceAbi::Extended8
        );
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&accepted.pixels),
            bytemuck::cast_slice::<_, u8>(
                &app.job.as_ref().unwrap().image.as_ref().unwrap().pixels
            )
        );
        number(&mut app, "pose-tx", 0.8);
        app.execute("pose-cancel-draft");
        assert_eq!(
            app.pose_controls.as_ref().unwrap().draft.translation[0],
            0.35
        );
        app.execute("pose-restore-all");
        until(&mut app, |app| {
            app.pose_controls.as_ref().is_some_and(|p| {
                p.entries.is_empty() && p.work.is_none() && !p.comparison_restricted
            }) && app.job.as_ref().is_some_and(|j| j.is_complete())
        });
        assert!(app.pose_allows_render_mode("split"));
        assert!(
            !app.capture_render_snapshot()
                .unwrap()
                .freeze_with_abi(host_cpu_budget(), render::pathtrace::TraceAbi::Extended8)
                .unwrap()
                .has_instance_pose()
        );
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&original.pixels),
            bytemuck::cast_slice::<_, u8>(
                &app.job.as_ref().unwrap().image.as_ref().unwrap().pixels
            )
        );
        assert_eq!(
            app.source
                .as_ref()
                .unwrap()
                .instances
                .iter()
                .map(|v| v.world.map(|v| v.map(f64::to_bits)))
                .collect::<Vec<_>>(),
            source
        );
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}
