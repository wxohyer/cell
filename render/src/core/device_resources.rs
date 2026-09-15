//! Explicit owner of one wgpu Device/Queue and its resource accounting domain.
use super::resource_budget::{DeviceBudget, DeviceBudgetLimits, FramePins, ResourceBudgetError};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug)]
pub struct DeviceResources {
    instance: Arc<wgpu::Instance>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    budget: Arc<DeviceBudget>,
}
impl DeviceResources {
    /// Use a newly requested device here. Share this Arc for additional contexts/views; do not
    /// clone raw wgpu handles into a second owner and thereby manufacture a second budget.
    pub fn new(
        instance: Arc<wgpu::Instance>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        limits: DeviceBudgetLimits,
    ) -> Arc<Self> {
        static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
        let generation = NEXT_GENERATION
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("device generation exhausted");
        let budget = Arc::new(DeviceBudget::new(generation, limits));
        let lost_budget = budget.clone();
        device.set_device_lost_callback(move |_, _| {
            // This is terminal device loss, not a surface resize/reconfiguration.
            lost_budget.invalidate();
        });
        Arc::new(Self {
            instance,
            device: Arc::new(device),
            queue: Arc::new(queue),
            budget,
        })
    }
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }
    pub fn shared_device(&self) -> Arc<wgpu::Device> {
        self.device.clone()
    }
    pub fn budget(&self) -> &DeviceBudget {
        &self.budget
    }
    pub fn new_frame(&self) -> Result<FramePins, ResourceBudgetError> {
        FramePins::new(&self.budget)
    }
    /// Bind the pins to this submission, never to a process/device-global "next frame" list.
    /// The runtime must continue normal queue/device polling while completion callbacks remain.
    pub fn submit_tracked(
        &self,
        command: wgpu::CommandBuffer,
        pins: FramePins,
    ) -> Result<wgpu::SubmissionIndex, ResourceBudgetError> {
        if !pins.belongs_to(&self.budget) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !self.budget.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        let receipt = pins.submit()?;
        let index = self.queue.submit([command]);
        self.queue.on_submitted_work_done(move || {
            receipt.complete();
        });
        Ok(index)
    }
    pub fn has_pending_frames(&self) -> bool {
        self.budget.stats().submitted_frames != 0
    }
}
