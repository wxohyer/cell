//! Bounded observations of the existing VM. No Host calls or demand evaluation.
use super::*;
use crate::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct DebugCapture {
    pub policy: DebugCapturePolicy,
    trace_charge: usize,
    fault_charge: usize,
    trace: VecDeque<DebugTraceRecord>,
    trace_bytes: usize,
    total: u64,
    dropped: u64,
}

fn valid_limits(limits: DebugSnapshotLimits) -> Result<(), String> {
    if limits.frames == 0
        || limits.frames > 64
        || limits.values == 0
        || limits.values > 4096
        || limits.bytes == 0
        || limits.bytes > 1024 * 1024
    {
        return Err("debug snapshot limits invalid".into());
    }
    Ok(())
}
fn trace_bytes(record: &DebugTraceRecord) -> usize {
    std::mem::size_of::<DebugTraceRecord>().saturating_add(record.cursor.runtime_node.len())
}
struct SnapshotBudget {
    limits: DebugSnapshotLimits,
    bytes: usize,
    rows: usize,
    truncated: bool,
}
impl SnapshotBudget {
    fn new(limits: DebugSnapshotLimits, header: usize) -> Result<Self, String> {
        valid_limits(limits)?;
        if header > limits.bytes {
            return Err("debug snapshot header exceeds byte budget".into());
        }
        Ok(Self {
            limits,
            bytes: header,
            rows: 0,
            truncated: false,
        })
    }
    fn take(&mut self, bytes: usize) -> bool {
        if bytes > self.limits.bytes.saturating_sub(self.bytes) {
            self.truncated = true;
            false
        } else {
            self.bytes += bytes;
            true
        }
    }
    fn row(&mut self, bytes: usize) -> bool {
        if self.rows >= self.limits.values {
            self.truncated = true;
            return false;
        }
        if !self.take(bytes) {
            return false;
        }
        self.rows += 1;
        true
    }
    fn value(
        &mut self,
        name: &str,
        port: Option<PortId>,
        ty: ValueType,
        value: Option<&Value>,
    ) -> Option<DebugValueSnapshot> {
        if !self.row(std::mem::size_of::<DebugValueSnapshot>().saturating_add(name.len())) {
            return None;
        }
        let truncated = value.is_some_and(|v| !self.take(value_bytes(v)));
        Some(DebugValueSnapshot {
            name: name.to_owned(),
            port,
            ty,
            value: if truncated { None } else { value.cloned() },
            truncated,
        })
    }
}

impl ProgramInvocation {
    fn capture_capacity(policy: &DebugCapturePolicy) -> Result<(usize, usize), String> {
        if policy.trace_events > 4096
            || policy.trace_bytes > 1024 * 1024
            || (policy.trace_events == 0) != (policy.trace_bytes == 0)
        {
            return Err("debug trace capture limits invalid".into());
        }
        if policy.capture_faults {
            valid_limits(policy.fault_limits)?;
        }
        // Reserve retained diagnostics AND one exported snapshot. VecDeque's
        // capacity may round up; frame visit ordinals require no node strings. The high water is
        // cumulative even when capture is disabled, resized or cleared.
        let trace = if policy.trace_events == 0 {
            0
        } else {
            policy
                .trace_bytes
                .saturating_mul(3)
                .saturating_add(std::mem::size_of::<DebugTraceSnapshot>())
                .saturating_add(64 * std::mem::size_of::<(u64, u8)>())
        };
        // Export Vec capacities may exceed their initialized row payload.
        let fault = if policy.capture_faults {
            policy.fault_limits.bytes.saturating_mul(2)
        } else {
            0
        };
        Ok((trace, fault))
    }
    pub fn debug_capture_policy_growth(
        &self,
        policy: &DebugCapturePolicy,
    ) -> Result<usize, String> {
        let (trace, fault) = Self::capture_capacity(policy)?;
        let growth = trace
            .saturating_sub(self.capture.trace_charge)
            .saturating_add(fault.saturating_sub(self.capture.fault_charge));
        if growth > self.budget.remaining_bytes() {
            return Err("debug capture exceeds invocation memory budget".into());
        }
        Ok(growth)
    }
    pub fn set_debug_capture_policy(&mut self, policy: DebugCapturePolicy) -> Result<(), String> {
        let growth = self.debug_capture_policy_growth(&policy)?;
        if policy.trace_events > 0 || policy.capture_faults {
            self.ensure_legacy_for_debug()?;
        }
        self.budget.retain(growth)?;
        let (trace, fault) = Self::capture_capacity(&policy)?;
        self.capture.trace_charge = self.capture.trace_charge.max(trace);
        self.capture.fault_charge = self.capture.fault_charge.max(fault);
        self.capture.policy = policy;
        // Preallocate only slots that fit the byte bound. Exact reservation
        // avoids a first push allocating several unbudgeted spare rows.
        let capacity = policy
            .trace_events
            .min(policy.trace_bytes / std::mem::size_of::<DebugTraceRecord>());
        if capacity > self.capture.trace.capacity() {
            self.capture
                .trace
                .reserve_exact(capacity.saturating_sub(self.capture.trace.len()));
        }
        while self.capture.trace.len() > policy.trace_events
            || self.capture.trace_bytes > policy.trace_bytes
        {
            self.drop_trace_front();
        }
        Ok(())
    }
    pub(super) fn trace_enabled(&self) -> bool {
        self.capture.policy.trace_events != 0
    }
    fn drop_trace_front(&mut self) {
        if let Some(record) = self.capture.trace.pop_front() {
            self.capture.trace_bytes = self
                .capture
                .trace_bytes
                .saturating_sub(trace_bytes(&record));
            self.capture.dropped = self.capture.dropped.saturating_add(1);
        }
    }
    pub(super) fn record_debug_trace(&mut self, cursor: &DebugCursor) {
        if !self.trace_enabled()
            || cursor.source.node.is_none()
            || cursor.source.pin.is_some()
            || cursor.source.port.is_some()
        {
            return;
        }
        if self
            .program
            .sources
            .debug_sources
            .get(&(cursor.source.graph, cursor.runtime_node.clone()))
            .is_some_and(|kind| *kind != DebugSourceKind::Authored)
        {
            return;
        }
        let mask = 1u8 << (cursor.phase as u8);
        if let Some(fast) = self.fast_vm.as_mut() {
            let Some(slot) = fast.frame_trace_visit_mut(cursor.frame) else {
                return;
            };
            let duplicate = slot
                .as_ref()
                .is_some_and(|(ordinal, phases)| *ordinal == cursor.ordinal && phases & mask != 0);
            if duplicate {
                return;
            }
            match slot {
                Some((ordinal, phases)) if *ordinal == cursor.ordinal => *phases |= mask,
                other => *other = Some((cursor.ordinal, mask)),
            }
        } else {
            let Some(index) = self
                .frames
                .iter()
                .position(|frame| frame.id == cursor.frame)
            else {
                return;
            };
            let duplicate = self.frames[index]
                .trace_visit
                .as_ref()
                .is_some_and(|(ordinal, phases)| *ordinal == cursor.ordinal && phases & mask != 0);
            let evaluation = self.frames[index]
                .eval
                .iter_mut()
                .rev()
                .find(|eval| eval.node.id == cursor.runtime_node && eval.ordinal == cursor.ordinal);
            if duplicate
                || evaluation
                    .as_ref()
                    .is_some_and(|eval| eval.trace_phases & mask != 0)
            {
                return;
            }
            if let Some(eval) = evaluation {
                eval.trace_phases |= mask;
            }
            let frame = &mut self.frames[index];
            match &mut frame.trace_visit {
                Some((ordinal, phases)) if *ordinal == cursor.ordinal => *phases |= mask,
                slot => *slot = Some((cursor.ordinal, mask)),
            }
        }
        self.capture.total = self.capture.total.saturating_add(1);
        let cost =
            std::mem::size_of::<DebugTraceRecord>().saturating_add(cursor.runtime_node.len());
        if cursor.runtime_node.len() > 1024 || cost > self.capture.policy.trace_bytes {
            self.capture.dropped = self.capture.dropped.saturating_add(1);
            return;
        }
        while self.capture.trace.len() >= self.capture.policy.trace_events
            || self.capture.trace_bytes.saturating_add(cost) > self.capture.policy.trace_bytes
        {
            self.drop_trace_front();
        }
        self.capture.trace.push_back(DebugTraceRecord {
            sequence: self.capture.total,
            steps_used: self.steps_used(),
            cursor: cursor.clone(),
        });
        self.capture.trace_bytes += cost;
    }
    pub fn debug_trace(&self, limit: usize, bytes: usize) -> Result<DebugTraceSnapshot, String> {
        if limit > 4096 || bytes > 1024 * 1024 {
            return Err("debug trace query limits invalid".into());
        }
        let mut used = std::mem::size_of::<DebugTraceSnapshot>();
        if used > bytes {
            return Err("debug trace header exceeds byte budget".into());
        }
        let mut count = 0;
        // Return the newest suffix, ordered by sequence, without cloning omitted rows.
        for record in self.capture.trace.iter().rev().take(limit) {
            let cost = trace_bytes(record);
            if cost > bytes.saturating_sub(used) {
                break;
            }
            used += cost;
            count += 1;
        }
        let mut events = Vec::with_capacity(count);
        events.extend(self.capture.trace.iter().rev().take(count).cloned());
        events.reverse();
        Ok(DebugTraceSnapshot {
            scope: self.scope,
            definition_source: self.program.definition_source,
            truncated: self.capture.dropped != 0 || events.len() < self.capture.trace.len(),
            events,
            total: self.capture.total,
            dropped: self.capture.dropped,
            enabled: self.trace_enabled(),
        })
    }
    pub fn clear_debug_trace(&mut self) -> Result<(), String> {
        self.capture.dropped = self
            .capture
            .dropped
            .saturating_add(self.capture.trace.len() as u64);
        self.capture.trace.clear();
        self.capture.trace_bytes = 0;
        Ok(())
    }
    fn pin_value<'a>(
        &'a self,
        frame: &'a Frame,
        key: &(GraphId, NodeId, String),
        source: &SourceLocation,
        input: bool,
    ) -> (Option<&'a Value>, DebugPinState) {
        let Some(node) = frame.graph.nodes.get(&key.1) else {
            return (None, DebugPinState::Unavailable);
        };
        let active = frame
            .eval
            .iter()
            .rev()
            .find(|eval| eval.node.id == key.1)
            .or_else(|| {
                frame
                    .iteration
                    .as_ref()
                    .map(|it| &it.evaluation)
                    .filter(|eval| eval.node.id == key.1)
            })
            .or_else(|| {
                self.frames.iter().enumerate().find_map(|(index, child)| {
                    (index > 0 && self.frames[index - 1].id == frame.id)
                        .then_some(child.return_evaluation.as_ref())
                        .flatten()
                        .filter(|eval| eval.node.id == key.1)
                })
            });
        let value = if input {
            active
                .and_then(|eval| eval.inputs.get(&key.2))
                .or_else(|| match &node.kind {
                    NodeKind::Output { name, .. } if key.2 == "in" => {
                        frame.context.outputs.get(name)
                    }
                    NodeKind::Return { .. } => frame.context.outputs.get(&key.2),
                    _ => None,
                })
        } else if let NodeKind::Input { name, .. } = &node.kind {
            // Synthesized entry bindings expose the actual invocation input even
            // before the binding node has been demanded.
            if source
                .port
                .is_none_or(|id| frame.entry.inputs.iter().any(|port| port.id == id))
            {
                frame.context.input(name)
            } else {
                return (None, DebugPinState::Unavailable);
            }
        } else if node.kind.is_effect() {
            frame
                .effects
                .get(&key.1)
                .filter(|effect| {
                    effect.ordinal <= frame.ordinal
                        && active.is_none_or(|eval| effect.ordinal == eval.ordinal)
                        && self.debug_pause().is_none_or(|pause| {
                            pause.cursor.frame != frame.id
                                || pause.cursor.runtime_node != key.1
                                || !matches!(
                                    pause.cursor.phase,
                                    DebugPhase::BeforeNode | DebugPhase::BeforeEffect
                                )
                                || pause.cursor.ordinal == effect.ordinal
                        })
                })
                .and_then(|effect| effect.values.get(&key.2))
        } else {
            frame.cache.get(&(key.1.clone(), key.2.clone()))
        };
        (
            value,
            if value.is_some() {
                DebugPinState::Cached
            } else {
                DebugPinState::NotEvaluated
            },
        )
    }
    fn pin_snapshot(
        &self,
        frame: &Frame,
        key: &(GraphId, NodeId, String),
        source: &SourceLocation,
        input: bool,
        ty: ValueType,
        budget: &mut SnapshotBudget,
    ) -> Option<DebugPinSnapshot> {
        if !budget.row(std::mem::size_of::<DebugPinSnapshot>()) {
            return None;
        }
        let (value, mut state) = self.pin_value(frame, key, source, input);
        let value = match value {
            Some(value)
                if ty != ValueType::Any
                    && ty != value.value_type()
                    && !(value.value_type() == ValueType::None
                        && matches!(
                            ty,
                            ValueType::Handle | ValueType::Resource | ValueType::Object
                        )) =>
            {
                state = DebugPinState::Unavailable;
                None
            }
            Some(value) if budget.take(value_bytes(value)) => Some(value.clone()),
            Some(_) => {
                state = DebugPinState::Truncated;
                None
            }
            None => None,
        };
        Some(DebugPinSnapshot {
            source: source.clone(),
            frame: frame.id,
            ty,
            value,
            state,
        })
    }
    pub fn debug_watch(
        &self,
        expected_pause: u64,
        frame: FrameId,
        pin: &SourceLocation,
        limits: DebugSnapshotLimits,
    ) -> Result<DebugPinSnapshot, String> {
        if self.is_terminal() {
            return Err("debug invocation retired".into());
        }
        self.debug_pause()
            .filter(|pause| pause.generation == expected_pause)
            .ok_or("debug pause generation changed")?;
        valid_limits(limits)?;
        if let Some(fast) = &self.fast_vm {
            if pin.owner != self.program.owner {
                return Err("debug pin has a foreign program or frame context".into());
            }
            let (key, input, ty) = self
                .prepared
                .pin_site(pin)
                .ok_or("debug pin is not an actual author pin in this program")?;
            let (raw_value, mut state) = fast.read_debug_pin(
                frame,
                pin.graph,
                &key.1,
                &key.2,
                input,
                self.debug_pause(),
            )?;
            let mut budget = SnapshotBudget::new(limits, 0)?;
            if !budget.row(std::mem::size_of::<DebugPinSnapshot>()) {
                return Err("debug pin header exceeds byte budget".into());
            }
            let value = match raw_value {
                Some(v)
                    if ty != ValueType::Any
                        && ty != v.value_type()
                        && !(v.value_type() == ValueType::None
                            && matches!(
                                ty,
                                ValueType::Handle | ValueType::Resource | ValueType::Object
                            )) =>
                {
                    state = DebugPinState::Unavailable;
                    None
                }
                Some(v) if budget.take(value_bytes(&v)) => Some(v),
                Some(_) => {
                    state = DebugPinState::Truncated;
                    None
                }
                None => None,
            };
            return Ok(DebugPinSnapshot {
                source: pin.clone(),
                frame,
                ty,
                value,
                state,
            });
        }
        let frame = self
            .frames
            .iter()
            .find(|candidate| candidate.id == frame)
            .ok_or("debug frame is stale or foreign")?;
        if pin.owner != self.program.owner
            || pin.graph != frame.graph_id
            || !self
                .program
                .graphs
                .get(&frame.graph_id)
                .is_some_and(|graph| Arc::ptr_eq(graph, &frame.graph))
        {
            return Err("debug pin has a foreign program or frame context".into());
        }
        let (key, input, ty) = self
            .prepared
            .pin_site(pin)
            .ok_or("debug pin is not an actual author pin in this program")?;
        let mut budget = SnapshotBudget::new(limits, 0)?;
        self.pin_snapshot(frame, key, pin, input, ty, &mut budget)
            .ok_or_else(|| "debug pin header exceeds byte budget".into())
    }
    fn frame_source(&self, frame: &Frame) -> Option<SourceLocation> {
        if let Some(pause) = self
            .debug_pause()
            .filter(|pause| pause.cursor.frame == frame.id)
        {
            return Some(pause.cursor.source.clone());
        }
        if self.frames.last().is_some_and(|top| top.id == frame.id)
            && let Some(source) = self
                .last_source
                .as_ref()
                .filter(|source| source.graph == frame.graph_id)
        {
            return Some(source.clone());
        }
        let pending = self.frames.iter().enumerate().find_map(|(index, child)| {
            (index > 0 && self.frames[index - 1].id == frame.id)
                .then_some(child.return_evaluation.as_ref())
                .flatten()
        });
        let node = frame
            .eval
            .last()
            .map(|eval| &eval.node.id)
            .or_else(|| pending.map(|eval| &eval.node.id))
            .or_else(|| frame.iteration.as_ref().map(|it| &it.evaluation.node.id))
            .or(frame.next.as_ref());
        node.and_then(|node| {
            self.program
                .sources
                .nodes
                .get(&(frame.graph_id, node.clone()))
                .cloned()
        })
    }
    fn snapshot_frames(&self, budget: &mut SnapshotBudget) -> Vec<DebugFrameSnapshot> {
        if let Some(fast) = &self.fast_vm {
            let raw_frames = fast.collect_debug_frames(self.debug_pause());
            let total_frames = raw_frames.len();
            let header = std::mem::size_of::<DebugFrameSnapshot>();
            let count = total_frames
                .min(budget.limits.frames)
                .min(budget.limits.bytes.saturating_sub(budget.bytes) / header);
            budget.take(count * header);
            let mut frames = Vec::with_capacity(count);
            for raw in raw_frames.into_iter().take(count) {
                let start_rows = budget.rows;
                let mut truncated = false;
                let mut arguments = Vec::new();
                for (name, port, ty, val) in &raw.arguments {
                    match budget.value(name, *port, ty.clone(), Some(val)) {
                        Some(row) => {
                            truncated |= row.truncated;
                            arguments.push(row);
                        }
                        None => {
                            truncated = true;
                            break;
                        }
                    }
                }
                let mut locals = Vec::new();
                for (id, name, ty, val) in &raw.locals {
                    if !budget.take(
                        std::mem::size_of::<DebugLocalSnapshot>()
                            .saturating_sub(std::mem::size_of::<DebugValueSnapshot>()),
                    ) {
                        truncated = true;
                        break;
                    }
                    match budget.value(name, None, ty.clone(), Some(val)) {
                        Some(row) => {
                            truncated |= row.truncated;
                            locals.push(DebugLocalSnapshot {
                                id: *id,
                                name: row.name,
                                ty: row.ty,
                                value: row.value,
                                truncated: row.truncated,
                            });
                        }
                        None => {
                            truncated = true;
                            break;
                        }
                    }
                }
                let mut outputs = Vec::new();
                for (name, port, ty, val) in &raw.outputs {
                    match budget.value(name, *port, ty.clone(), val.as_ref()) {
                        Some(row) => {
                            truncated |= row.truncated;
                            outputs.push(row);
                        }
                        None => {
                            truncated = true;
                            break;
                        }
                    }
                }
                let mut temporaries = Vec::new();
                for (name, ty, val) in &raw.temporaries {
                    match budget.value(name, None, ty.clone(), Some(val)) {
                        Some(row) => {
                            truncated |= row.truncated;
                            temporaries.push(row);
                        }
                        None => {
                            truncated = true;
                            break;
                        }
                    }
                }
                truncated |= budget.rows == start_rows
                    && (!raw.arguments.is_empty()
                        || !raw.locals.is_empty()
                        || !raw.outputs.is_empty());
                budget.truncated |= truncated;
                let source = raw
                    .node_id
                    .as_deref()
                    .and_then(|nid| self.prepared.source_location(raw.graph, nid).cloned());
                frames.push(DebugFrameSnapshot {
                    frame: raw.frame,
                    graph: raw.graph,
                    entry: Some(raw.entry),
                    source,
                    arguments,
                    locals,
                    local_epoch: raw.local_epoch,
                    outputs,
                    temporaries,
                    truncated,
                });
            }
            budget.truncated |= frames.len() < total_frames;
            return frames;
        }
        let mut frames = Vec::new();
        // Reserve the stack first. A large local in the innermost frame
        // must not crowd its callers out of a bounded snapshot.
        let header = std::mem::size_of::<DebugFrameSnapshot>();
        let count = self
            .frames
            .len()
            .min(budget.limits.frames)
            .min(budget.limits.bytes.saturating_sub(budget.bytes) / header);
        budget.take(count * header);
        for frame in self.frames.iter().rev().take(count) {
            let start_rows = budget.rows;
            let mut truncated = false;
            let mut arguments = Vec::new();
            for port in &frame.entry.inputs {
                match budget.value(
                    &port.name,
                    Some(port.id),
                    port.ty.clone(),
                    frame.context.inputs.get(&port.id.to_string()),
                ) {
                    Some(row) => {
                        truncated |= row.truncated;
                        arguments.push(row);
                    }
                    None => {
                        truncated = true;
                        break;
                    }
                }
            }
            let mut locals = Vec::new();
            if let Some(declarations) = self.program.locals.get(&frame.graph_id) {
                for local in declarations.values() {
                    // Local rows are slightly larger than ordinary value rows.
                    if !budget.take(
                        std::mem::size_of::<DebugLocalSnapshot>()
                            .saturating_sub(std::mem::size_of::<DebugValueSnapshot>()),
                    ) {
                        truncated = true;
                        break;
                    }
                    match budget.value(
                        &local.name,
                        None,
                        local.data_type.clone(),
                        frame.locals.get(&local.id),
                    ) {
                        Some(row) => {
                            truncated |= row.truncated;
                            locals.push(DebugLocalSnapshot {
                                id: local.id,
                                name: row.name,
                                ty: row.ty,
                                value: row.value,
                                truncated: row.truncated,
                            });
                        }
                        None => {
                            truncated = true;
                            break;
                        }
                    }
                }
            }
            let mut outputs = Vec::new();
            for port in &frame.entry.outputs {
                let value = frame
                    .context
                    .outputs
                    .get(&port.id.to_string())
                    .or_else(|| frame.context.outputs.get(&port.name))
                    .or_else(|| frame.latest_outputs.get(&port.id.to_string()))
                    .or_else(|| frame.latest_outputs.get(&port.name));
                match budget.value(&port.name, Some(port.id), port.ty.clone(), value) {
                    Some(row) => {
                        truncated |= row.truncated;
                        outputs.push(row);
                    }
                    None => {
                        truncated = true;
                        break;
                    }
                }
            }
            let mut temporaries = Vec::new();
            let pending = self.frames.iter().enumerate().find_map(|(index, child)| {
                (index > 0 && self.frames[index - 1].id == frame.id)
                    .then_some(child.return_evaluation.as_ref())
                    .flatten()
            });
            if let Some(eval) = frame
                .eval
                .last()
                .or(pending)
                .or_else(|| frame.iteration.as_ref().map(|it| &it.evaluation))
            {
                // Node key order is stable and already stored in the evaluator;
                // do not allocate an unbounded sort buffer just for inspection.
                for name in eval.keys.iter() {
                    if let Some(value) = eval.inputs.get(name) {
                        match budget.value(name, None, eval.node.input_type(name), Some(value)) {
                            Some(row) => {
                                truncated |= row.truncated;
                                temporaries.push(row);
                            }
                            None => {
                                truncated = true;
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(pause) = self
                .debug_pause()
                .filter(|pause| pause.cursor.frame == frame.id)
                && let Some(effect) = frame
                    .effects
                    .get(&pause.cursor.runtime_node)
                    .filter(|effect| effect.ordinal == pause.cursor.ordinal)
            {
                for (name, value) in &effect.values {
                    // Check prefix+name cost before allocating the display label.
                    if budget.rows >= budget.limits.values
                        || std::mem::size_of::<DebugValueSnapshot>() + name.len() + 7
                            > budget.limits.bytes.saturating_sub(budget.bytes)
                    {
                        budget.truncated = true;
                        truncated = true;
                        break;
                    }
                    if let Some(row) = budget.value(
                        &format!("output.{name}"),
                        None,
                        value.value_type(),
                        Some(value),
                    ) {
                        truncated |= row.truncated;
                        temporaries.push(row);
                    }
                }
            }
            truncated |= budget.rows == start_rows
                && (!frame.entry.inputs.is_empty()
                    || !frame.locals.is_empty()
                    || !frame.entry.outputs.is_empty());
            budget.truncated |= truncated;
            frames.push(DebugFrameSnapshot {
                frame: frame.id,
                graph: frame.graph_id,
                entry: frame.entry_key,
                source: self.frame_source(frame),
                arguments,
                locals,
                local_epoch: frame.local_epoch,
                outputs,
                temporaries,
                truncated,
            });
        }
        budget.truncated |= frames.len() < self.frames.len();
        frames
    }
    pub(super) fn inspection_snapshot(
        &self,
        expected_pause: u64,
        limits: DebugSnapshotLimits,
    ) -> Result<InvocationDebugSnapshot, String> {
        if self.is_terminal() {
            return Err("debug invocation retired".into());
        }
        let pause = self
            .debug_pause()
            .filter(|pause| pause.generation == expected_pause)
            .ok_or("debug pause generation changed")?;
        let mut budget = SnapshotBudget::new(
            limits,
            std::mem::size_of::<InvocationDebugSnapshot>() + pause.cursor.runtime_node.len(),
        )?;
        let frames = self.snapshot_frames(&mut budget);
        Ok(InvocationDebugSnapshot {
            scope: self.scope,
            pause: pause.clone(),
            definition_source: self.program.definition_source,
            frames,
            steps_used: self.steps_used(),
            charged_bytes: self.retained_bytes(),
            truncated: budget.truncated,
        })
    }
    pub fn debug_failure_snapshot(
        &self,
        message: &str,
        limits: DebugSnapshotLimits,
    ) -> Result<DebugFaultSnapshot, String> {
        if !self.capture.policy.capture_faults {
            return Err("debug fault capture is disabled".into());
        }
        let live_frame_count = self
            .fast_vm
            .as_ref()
            .map_or(self.frames.len(), |fast| fast.frame_depth());
        if live_frame_count == 0 {
            return Err("debug fault context has retired".into());
        }
        valid_limits(limits)?;
        let reserved = self.capture.policy.fault_limits;
        let limits = DebugSnapshotLimits {
            frames: limits.frames.min(reserved.frames),
            values: limits.values.min(reserved.values),
            bytes: limits.bytes.min(reserved.bytes),
        };
        let mut budget = SnapshotBudget::new(limits, std::mem::size_of::<DebugFaultSnapshot>())?;
        let mut length = message
            .len()
            .min(1024)
            .min(limits.bytes.saturating_sub(budget.bytes) / 4);
        while !message.is_char_boundary(length) {
            length -= 1;
        }
        budget.take(length);
        budget.truncated |= length < message.len();
        let message = message[..length].to_owned();
        // Pins first share the value-row budget with stack values. This ensures
        // fault source operands survive a stack with many declared arguments.
        let mut pins = Vec::new();
        let frame_headers = live_frame_count
            .min(limits.frames)
            .saturating_mul(std::mem::size_of::<DebugFrameSnapshot>());
        budget.limits.bytes = limits.bytes.saturating_sub(frame_headers);
        // Repeated call sites can exhaust the whole budget on pins alone.
        // Keep room for the selected frame's arguments and locals as well.
        if live_frame_count > 1 {
            budget.limits.values = limits.values.div_ceil(2);
            budget.limits.bytes =
                budget.bytes + budget.limits.bytes.saturating_sub(budget.bytes).div_ceil(2);
        }
        if let Some(fast) = &self.fast_vm {
            for (fid, graph_id, node_id) in
                fast.fault_frame_graphs().into_iter().take(limits.frames)
            {
                let source = node_id
                    .as_deref()
                    .and_then(|nid| self.prepared.source_location(graph_id, nid));
                for (key, pin_source, input, ty) in self
                    .prepared
                    .pins_for_node(graph_id, source.and_then(|s| s.node))
                {
                    if !budget.row(std::mem::size_of::<DebugPinSnapshot>()) {
                        break;
                    }
                    let (raw_value, mut state) = fast
                        .read_debug_pin(fid, graph_id, &key.1, &key.2, input, None)
                        .unwrap_or((None, DebugPinState::Unavailable));
                    let value = match raw_value {
                        Some(v) if budget.take(value_bytes(&v)) => Some(v),
                        Some(_) => {
                            state = DebugPinState::Truncated;
                            None
                        }
                        None => None,
                    };
                    pins.push(DebugPinSnapshot {
                        source: pin_source.clone(),
                        frame: fid,
                        ty,
                        value,
                        state,
                    });
                }
            }
        } else {
            for frame in self.frames.iter().rev().take(limits.frames) {
                if !self
                    .program
                    .graphs
                    .get(&frame.graph_id)
                    .is_some_and(|graph| Arc::ptr_eq(graph, &frame.graph))
                {
                    continue;
                }
                let source = self.frame_source(frame);
                for (key, pin_source, input, ty) in self.prepared.pins_for_node(
                    frame.graph_id,
                    source.as_ref().and_then(|source| source.node),
                ) {
                    if let Some(row) =
                        self.pin_snapshot(frame, key, pin_source, input, ty, &mut budget)
                    {
                        pins.push(row);
                    } else {
                        break;
                    }
                }
            }
        }
        budget.limits = limits;
        let frames = self.snapshot_frames(&mut budget);
        let fallback_source = frames.first().and_then(|f| f.source.clone());
        Ok(DebugFaultSnapshot {
            scope: self.scope,
            definition_source: self.program.definition_source,
            source: self.last_source.clone().or(fallback_source),
            frames,
            pins,
            message,
            steps_used: self.steps_used(),
            charged_bytes: self.retained_bytes(),
            truncated: budget.truncated,
        })
    }
}
