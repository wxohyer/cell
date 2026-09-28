/// All session-level capacities are explicit. Per-invocation VM budgets are separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunLimits {
    pub owners: usize,
    pub instances: usize,
    pub objects: usize,
    pub resources: usize,
    pub bindings_per_instance: usize,
    pub tasks: usize,
    pub waiters: usize,
    pub queued_events: usize,
    pub ready_items: usize,
    pub variables_per_instance: usize,
    pub variable_bytes_per_instance: usize,
    pub event_bytes: usize,
    pub live_bytes: usize,
    pub allocation_bytes_per_tick: usize,
    pub events_per_tick: usize,
    pub frame_steps: usize,
    pub owner_slice_steps: usize,
    pub diagnostics: usize,
    pub diagnostic_message_bytes: usize,
    pub instance_faults: usize,
}
impl Default for RunLimits {
    fn default() -> Self {
        Self {
            owners: 256,
            instances: 256,
            objects: 4096,
            resources: 4096,
            bindings_per_instance: 256,
            tasks: 1024,
            waiters: 1024,
            queued_events: 4096,
            ready_items: 8192,
            variables_per_instance: 256,
            variable_bytes_per_instance: 2 * 1024 * 1024,
            event_bytes: 1024 * 1024,
            live_bytes: 64 * 1024 * 1024,
            allocation_bytes_per_tick: 8 * 1024 * 1024,
            events_per_tick: 256,
            frame_steps: 10_000,
            owner_slice_steps: 256,
            diagnostics: 4096,
            diagnostic_message_bytes: 4096,
            instance_faults: 3,
        }
    }
}
impl RunLimits {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.owners == 0
            || self.instances == 0
            || self.objects == 0
            || self.resources == 0
            || self.bindings_per_instance == 0
            || self.tasks == 0
            || self.waiters == 0
            || self.queued_events == 0
            || self.ready_items == 0
            || self.variables_per_instance == 0
            || self.variable_bytes_per_instance == 0
            || self.event_bytes == 0
            || self.live_bytes == 0
            || self.allocation_bytes_per_tick == 0
            || self.events_per_tick == 0
            || self.frame_steps == 0
            || self.owner_slice_steps == 0
            || self.diagnostics == 0
            || self.diagnostic_message_bytes == 0
            || self.instance_faults == 0
            || self.owner_slice_steps > self.frame_steps
        {
            return Err(
                "runtime capacities must be positive and owner slice must fit frame budget",
            );
        }
        Ok(())
    }
}
