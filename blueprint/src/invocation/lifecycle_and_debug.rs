//! `ProgramInvocation` 的构造、调试策略/断点/单步控制与取消生命周期。

use super::*;

impl ProgramInvocation {
    pub(super) fn body_control_bytes() -> usize {
        std::mem::size_of::<Self>() + 64 + RunBudget::control_allocation_bytes()
    }
    /// Minimum before private Budget Arc allocation; actual frames/args/locals
    /// are also precharged and remain cumulative after return or cancellation.
    pub fn base_control_bytes() -> usize {
        Self::body_control_bytes() + Frame::control_bytes()
    }

    pub fn new(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }
    /// Start a private invocation over a shared immutable execution plan. Plan
    /// reservations belong to Runtime; this VM's budget accounts private state only.
    pub fn new_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_prepared_internal(prepared, entry, scope, args, limits, true)
    }

    /// 供双引擎对拍测试强制使用旧图求值器构造实例。
    #[cfg(test)]
    pub(crate) fn new_prepared_legacy(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_prepared_internal(prepared, entry, scope, args, limits, false)
    }

    /// 仅供微基准示例（`examples/vm_bench.rs`）同机对照旧图求值器基线，非正式公开 API。
    #[doc(hidden)]
    pub fn new_prepared_legacy_for_bench(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_prepared_internal(prepared, entry, scope, args, limits, false)
    }

    fn new_prepared_internal(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
        allow_fast_vm: bool,
    ) -> Result<Self, String> {
        let program = prepared.program().clone();
        scope.validate()?;
        if limits.steps == 0
            || limits.steps > 100_000
            || limits.depth == 0
            || limits.depth > 64
            || limits.retained_bytes > 16 * 1024 * 1024
            || limits.value_bytes > 1024 * 1024
        {
            return Err("execution limits exceed the supported invocation bounds".into());
        }
        let compiled = prepared.entry_directory(entry)?.entry.clone();
        let graph = program
            .graphs
            .get(&compiled.graph)
            .ok_or_else(|| "entry graph is missing".to_owned())?
            .clone();
        let minimum = Self::base_control_bytes()
            .checked_add(compiled.node.len())
            .ok_or("invocation private control budget exhausted")?;
        if limits.retained_bytes < minimum {
            return Err("invocation private control budget exhausted".into());
        }
        // Compare BEFORE RunBudget::with_limits allocates its three Arc cells.
        let budget = RunBudget::with_limits(limits);
        budget.retain(Self::body_control_bytes())?;
        let args = canonical_owned_arguments(
            &program.types,
            &compiled.inputs,
            args,
            &budget,
            limits.value_bytes,
        )?;
        for value in args.values() {
            validate_value(value, limits.value_bytes)?;
            // Invocation ingress is one logical delivery, separate from reference retention.
            budget.process_value(value)?;
            // The sealed canonical ingress already checked the actual table
            // and recursive shape without allocating a second validation stack.
            budget.retain(value_bytes(value))?;
        }

        // 若程序已编译出 M1 寄存器字节码模块，直接构建轻量 FastVm，避免分配旧 Frame 及多张 HashMap。
        if allow_fast_vm
            && let Some(module) = prepared.bytecode().cloned()
        {
            let min_frame_bytes = Frame::control_bytes()
                .checked_add(compiled.node.len())
                .ok_or("invocation private control budget exhausted")?;
            let fast = crate::vm::FastVm::new(
                prepared.clone(),
                module,
                entry,
                scope,
                args,
                limits,
                budget.clone(),
                min_frame_bytes,
            )?;
            return Ok(Self {
                program,
                prepared,
                scope,
                limits,
                budget,
                sync_tick_remaining: 0,
                sync_tick_used: 0,
                frames: Vec::new(),
                state: InvocationState::Ready,
                host_epoch: None,
                suspended_node: None,
                deferred_wait_ordinal: None,
                suspended_outputs: BTreeMap::new(),
                suspended_host_outputs: None,
                last_source: None,
                library_error: None,
                suspended_library: None,
                synchronous: false,
                public_synchronous: false,
                emitted_messages: 0,
                debug: None,
                capture: Default::default(),
                entry_key: entry,
                fast_vm: Some(fast),
            });
        }

        let frame = Frame::new(
            Some(entry),
            graph,
            compiled,
            matches!(entry, EntryKey::Function(_)),
            false,
            args,
            budget.clone(),
            &prepared,
        )?;
        Ok(Self {
            program,
            prepared,
            scope,
            limits,
            budget,
            sync_tick_remaining: 0,
            sync_tick_used: 0,
            frames: vec![frame],
            state: InvocationState::Ready,
            host_epoch: None,
            suspended_node: None,
            deferred_wait_ordinal: None,
            suspended_outputs: BTreeMap::new(),
            suspended_host_outputs: None,
            last_source: None,
            library_error: None,
            suspended_library: None,
            synchronous: false,
            public_synchronous: false,
            emitted_messages: 0,
            debug: None,
            capture: Default::default(),
            entry_key: entry,
            fast_vm: None,
        })
    }

    /// 当调用方开启断点调试或故障/轨迹捕获时：
    /// - 若尚未开始步进，平滑切换至旧图求值器以保持全部既有细粒度测试契约；
    /// - 若已在 `FastVm` 中步进（运行中动态附加断点/捕获），原地开启 `FastVm` 调试追踪并走 `exec_debug` 轨，永不报错或 panic。
    pub(super) fn ensure_legacy_for_debug(&mut self) -> Result<(), String> {
        let Some(mut fast) = self.fast_vm.take() else {
            return Ok(());
        };
        if fast.has_stepped() {
            fast.enable_debug_tracking();
            self.fast_vm = Some(fast);
            return Ok(());
        }
        let args = fast.extract_root_args();
        // 退还 FastVm 根帧控制字节，避免与下面旧 Frame::new 重复计费。
        self.budget.refund_retained(fast.initial_frame_bytes());
        let compiled = self.prepared.entry_directory(self.entry_key)?.entry.clone();
        let graph = self
            .program
            .graphs
            .get(&compiled.graph)
            .ok_or_else(|| "entry graph is missing".to_owned())?
            .clone();
        let frame = Frame::new(
            Some(self.entry_key),
            graph,
            compiled,
            matches!(self.entry_key, EntryKey::Function(_)),
            false,
            args,
            self.budget.clone(),
            &self.prepared,
        )?;
        self.frames.push(frame);
        Ok(())
    }
    /// Lifecycle segments forbid explicit yielding, waits and task calls. The
    /// mode follows all child frames and does not statically reject unused graph branches.
    pub fn new_synchronous(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_synchronous_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }

    /// Public Function/Command segments retain the real VM's debug and CPU-slice
    /// continuation. Only Runtime-owned synchronous public calls may suspend them;
    /// explicit yields, waits, task calls and subscriptions remain forbidden.
    pub fn new_public_synchronous(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_public_synchronous_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }

    pub fn new_synchronous_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let mut invocation = Self::new_prepared(prepared, entry, scope, args, limits)?;
        invocation.synchronous = true;
        if let Some(fast) = &mut invocation.fast_vm {
            fast.set_synchronous(true);
        }
        Ok(invocation)
    }
    pub fn new_public_synchronous_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let mut invocation = Self::new_prepared(prepared, entry, scope, args, limits)?;
        invocation.public_synchronous = true;
        if let Some(fast) = &mut invocation.fast_vm {
            fast.set_public_synchronous(true);
        }
        Ok(invocation)
    }
    pub fn prepared_program(&self) -> &Arc<PreparedProgram> {
        &self.prepared
    }

    pub fn validate_debug_policy(&self, policy: &crate::DebugPolicy) -> Result<(), String> {
        self.debug_policy_growth(policy).map(|_| ())
    }
    pub fn debug_policy_growth(&self, policy: &crate::DebugPolicy) -> Result<usize, String> {
        if self.synchronous {
            return Err("synchronous lifecycle/function cannot acquire debug pause".into());
        }
        self.prepared.validate_debug_policy(policy)?;
        // Account for the declaration and hash table conservatively. Retain a
        // high-water charge so toggling the same capacity does not spend it again.
        let size = std::mem::size_of::<crate::debug::InvocationDebug>().saturating_add(
            policy
                .breakpoints
                .len()
                .saturating_mul(std::mem::size_of::<SourceLocation>() * 4 + 32),
        );
        let previous = self.debug.as_ref().map_or(0, |debug| debug.policy_charge);
        let growth = size.saturating_sub(previous);
        if growth > self.budget.remaining_bytes() {
            return Err("debug policy exceeds invocation memory budget".into());
        }
        Ok(growth)
    }
    pub fn set_debug_policy(&mut self, policy: crate::DebugPolicy) -> Result<(), String> {
        let growth = self.debug_policy_growth(&policy)?;
        let bound = self.prepared.bind_debug_policy(&policy)?;
        self.ensure_legacy_for_debug()?;
        self.budget.retain(growth)?;
        if let Some(debug) = &mut self.debug {
            debug.policy = policy;
            debug.bound = bound;
            debug.policy_charge += growth;
            return Ok(());
        }
        let request = policy
            .stop_on_entry
            .then_some(crate::DebugCommand::PauseNext);
        let request_granularity = request.map(|_| policy.granularity);
        self.debug = Some(crate::debug::InvocationDebug {
            policy,
            generation: 0,
            request,
            request_granularity,
            origin: None,
            origin_cursor: None,
            bound,
            policy_charge: growth,
            breakpoint_visits: Default::default(),
            skip: None,
            progress: false,
            candidate: None,
            pause: None,
            install: None,
        });
        Ok(())
    }
    pub fn debug_request_pause(&mut self) -> Result<(), String> {
        if self.synchronous || self.is_terminal() {
            return Err("invocation cannot acquire debug pause".into());
        }
        if self.debug.is_none() {
            if self.fast_vm.is_some() && matches!(self.state, InvocationState::Suspended(_)) {
                let policy = crate::DebugPolicy::default();
                let growth = self.debug_policy_growth(&policy)?;
                let bound = self.prepared.bind_debug_policy(&policy)?;
                self.budget.retain(growth)?;
                self.debug = Some(crate::debug::InvocationDebug {
                    policy,
                    generation: 0,
                    request: None,
                    request_granularity: None,
                    origin: None,
                    origin_cursor: None,
                    bound,
                    policy_charge: growth,
                    breakpoint_visits: Default::default(),
                    skip: None,
                    progress: false,
                    candidate: None,
                    pause: None,
                    install: None,
                });
            } else {
                self.set_debug_policy(Default::default())?;
            }
        }
        if matches!(self.state, InvocationState::Suspended(_)) {
            let (frame_id, graph_id, node_id, ordinal) =
                if let Some(fast) = self.fast_vm.as_mut() {
                    fast.suspended_debug_meta()
                        .ok_or("waiting invocation frame missing")?
                } else {
                    let frame = self
                        .frames
                        .last()
                        .ok_or("waiting invocation frame missing")?;
                    let node = self
                        .suspended_node
                        .as_deref()
                        .ok_or("waiting invocation source missing")?;
                    (
                        frame.id,
                        frame.graph_id,
                        node.to_owned(),
                        self.deferred_wait_ordinal.unwrap_or(frame.ordinal),
                    )
                };
            let cursor = self.make_debug_cursor(
                frame_id,
                graph_id,
                &node_id,
                ordinal,
                crate::DebugPhase::AfterEffect,
            );
            let debug = self.debug.as_mut().unwrap();
            debug.generation = debug
                .generation
                .checked_add(1)
                .ok_or("debug generation exhausted")?;
            let pause = crate::DebugPause {
                generation: debug.generation,
                reason: crate::DebugPauseReason::Requested,
                cursor,
            };
            debug.pause = Some(pause);
            debug.request = None;
            debug.request_granularity = None;
            return Ok(());
        }
        let debug = self.debug.as_mut().unwrap();
        debug.origin_cursor = None;
        debug.request = Some(crate::DebugCommand::PauseNext);
        debug.request_granularity = Some(debug.policy.granularity);
        Ok(())
    }
    pub fn debug_pause(&self) -> Option<&crate::DebugPause> {
        self.debug.as_ref().and_then(|debug| debug.pause.as_ref())
    }
    pub fn debug_install_identity(&self) -> Option<&crate::DebugInstallIdentity> {
        self.debug.as_ref().and_then(|debug| debug.install.as_ref())
    }
    /// The accepted request follows synchronous public-call receipts unchanged.
    /// Reading it never creates a pause or advances the VM.
    pub fn debug_pending_command(&self) -> Option<crate::DebugCommand> {
        self.debug.as_ref().and_then(|debug| debug.request)
    }
    /// Runtime uses this for Continue across a synchronous call chain. Preserve
    /// any actual pause lease, suspension, ticket and accepted effect receipt.
    pub fn debug_clear_step_request(&mut self) {
        if let Some(debug) = &mut self.debug {
            debug.request = None;
            debug.request_granularity = None;
            debug.origin = None;
            debug.origin_cursor = None;
            debug.candidate = None;
            debug.progress = false;
        }
    }
    pub fn debug_resume(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
    ) -> Result<(), String> {
        self.debug_resume_request(expected_pause, command, None)
    }
    /// Resume with a mode belonging only to this request. This does not replace
    /// the breakpoint policy or change the default for later debugger clients.
    pub fn debug_resume_with_granularity(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
        granularity: crate::DebugGranularity,
    ) -> Result<(), String> {
        self.debug_resume_request(expected_pause, command, Some(granularity))
    }
    pub(super) fn debug_resume_request(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
        granularity: Option<crate::DebugGranularity>,
    ) -> Result<(), String> {
        if self.is_terminal() {
            return Err("debug invocation retired".into());
        }
        let debug = self.debug.as_mut().ok_or("debugging is not enabled")?;
        let pause = debug
            .pause
            .as_ref()
            .ok_or("invocation has no debug pause lease")?;
        if pause.generation != expected_pause {
            return Err("debug pause generation changed".into());
        }
        if command == crate::DebugCommand::Cancel {
            return Err("debug cancel must go through Runtime cancellation host".into());
        }
        if debug.install.is_some() {
            return Err("debug effect is awaiting exact installation acknowledgement".into());
        }
        let cursor = pause.cursor.clone();
        debug.generation = debug
            .generation
            .checked_add(1)
            .ok_or("debug generation exhausted")?;
        debug.skip = Some(cursor.clone());
        debug.candidate = None;
        debug.progress = false;
        let current_depth = self
            .fast_vm
            .as_ref()
            .map_or(self.frames.len(), |fast| fast.frame_depth());
        debug.origin = Some((cursor.frame, current_depth));
        debug.origin_cursor = Some(cursor.clone());
        debug.request = Some(command);
        debug.request_granularity = Some(granularity.unwrap_or(debug.policy.granularity));
        debug.install = None;
        debug.pause = None;
        if matches!(self.state, InvocationState::DebugPaused(_)) {
            self.state = InvocationState::Ready;
            if let Some(fast) = self.fast_vm.as_mut() {
                fast.set_state(InvocationState::Ready);
            }
        }
        Ok(())
    }
    pub fn debug_ack_install(
        &mut self,
        identity: &crate::DebugInstallIdentity,
    ) -> Result<(), String> {
        let debug = self.debug.as_mut().ok_or("debugging is not enabled")?;
        if debug.install.as_ref() != Some(identity) || identity.scope != self.scope {
            return Err("debug install acknowledgement has stale or foreign effect".into());
        }
        debug.install = None;
        Ok(())
    }
    pub(super) fn validate_debug_install(
        &self,
        identity: &crate::DebugInstallIdentity,
        call: &EffectCallId,
    ) -> Result<(), String> {
        if identity.scope != self.scope
            || identity.call != *call
            || identity
                .ticket
                .is_some_and(|ticket| ticket.instance != self.scope.instance)
        {
            return Err("debug install identity differs from executed effect".into());
        }
        Ok(())
    }
    pub(super) fn record_debug_wait(&mut self, call: &EffectCallId) {
        if !self.trace_enabled() {
            return;
        }
        if let Some((fid, graph, _, _)) = self
            .fast_vm
            .as_mut()
            .and_then(|fast| fast.suspended_debug_meta())
        {
            let cursor = self.make_debug_cursor(
                fid,
                graph,
                &call.node,
                call.ordinal,
                crate::DebugPhase::AfterEffect,
            );
            self.record_debug_trace(&cursor);
        } else if let Some(frame) = self.frames.last() {
            let cursor = self.make_debug_cursor(
                frame.id,
                frame.graph_id,
                &call.node,
                call.ordinal,
                crate::DebugPhase::AfterEffect,
            );
            self.record_debug_trace(&cursor);
        }
    }
    pub(super) fn capture_debug_wait(&mut self, host: &dyn Host, call: &EffectCallId) -> Result<(), String> {
        self.record_debug_wait(call);
        self.capture_debug_wait_pause(host, call)
    }

    pub(super) fn capture_debug_wait_pause(
        &mut self,
        host: &dyn Host,
        call: &EffectCallId,
    ) -> Result<(), String> {
        if self.debug.as_ref().is_none_or(|debug| {
            !matches!(
                debug.request,
                Some(
                    crate::DebugCommand::PauseNext
                        | crate::DebugCommand::StepInto
                        | crate::DebugCommand::StepOver
                        | crate::DebugCommand::StepOut
                )
            )
        }) {
            return Ok(());
        }
        let identity = host.debug_install_identity(&self.scope, call)?;
        if let Some(identity) = &identity {
            self.validate_debug_install(identity, call)?;
        }
        self.debug_request_pause()?;
        let debug = self.debug.as_mut().unwrap();
        debug.install = identity;
        if debug.install.is_some()
            && let Some(pause) = &mut debug.pause
        {
            pause.cursor.phase = crate::DebugPhase::AwaitInstall;
            pause.reason = crate::DebugPauseReason::HostBoundary;
        }
        Ok(())
    }
    pub(super) fn make_debug_cursor(
        &self,
        frame: FrameId,
        graph: GraphId,
        node: &str,
        ordinal: u64,
        phase: crate::DebugPhase,
    ) -> crate::DebugCursor {
        let source = self
            .prepared
            .source_location(graph, node)
            .cloned()
            .unwrap_or(SourceLocation {
                owner: self.program.owner,
                graph,
                node: None,
                pin: None,
                port: None,
            });
        crate::DebugCursor {
            scope: self.scope,
            frame,
            source,
            runtime_node: node.to_owned(),
            ordinal,
            phase,
        }
    }
    pub(super) fn debug_before(&mut self) -> Result<bool, String> {
        if (self.debug.is_none() && !self.trace_enabled())
            || (self.synchronous && !self.trace_enabled())
        {
            return Ok(false);
        }
        let Some(frame) = self.frames.last() else {
            return Ok(false);
        };
        let candidate = if frame.eval.is_empty() {
            frame.next.as_ref().map(|node| {
                self.make_debug_cursor(
                    frame.id,
                    frame.graph_id,
                    node,
                    frame.ordinal.saturating_add(1),
                    crate::DebugPhase::BeforeNode,
                )
            })
        } else {
            let top = frame.eval.last().unwrap();
            if top.index >= top.keys.len() && top.waiting.is_none() {
                Some(self.make_debug_cursor(
                    frame.id,
                    frame.graph_id,
                    &top.node.id,
                    top.ordinal,
                    if top.node.kind.is_effect() {
                        crate::DebugPhase::BeforeEffect
                    } else {
                        crate::DebugPhase::BeforeNode
                    },
                ))
            } else {
                None
            }
        };
        match candidate {
            Some(cursor) => self.debug_checkpoint(cursor, false),
            None => Ok(false),
        }
    }
    pub(super) fn debug_checkpoint(
        &mut self,
        cursor: crate::DebugCursor,
        after: bool,
    ) -> Result<bool, String> {
        let kind = self
            .program
            .sources
            .debug_sources
            .get(&(cursor.source.graph, cursor.runtime_node.clone()))
            .copied()
            .unwrap_or(if cursor.source.pin.is_some() {
                crate::DebugSourceKind::GeneratedDefault
            } else {
                crate::DebugSourceKind::Authored
            });
        if kind != crate::DebugSourceKind::Authored {
            return Ok(false);
        }
        self.record_debug_trace(&cursor);
        let depth = self
            .fast_vm
            .as_ref()
            .map_or(self.frames.len(), |fast| fast.frame_depth());
        let is_fast_vm = self.fast_vm.is_some();
        let Some(debug) = &mut self.debug else {
            return Ok(false);
        };
        if debug.candidate.as_ref() == Some(&cursor) {
            return Ok(false);
        }
        debug.candidate = Some(cursor.clone());
        if debug.skip.as_ref() == Some(&cursor) {
            debug.skip = None;
            return Ok(false);
        }
        let visit = cursor
            .source
            .node
            .map(|node| (cursor.frame, cursor.source.graph, node));
        let breakpoint = cursor.phase == crate::DebugPhase::BeforeNode
            && debug.bound.contains(&cursor.source)
            && visit.is_some_and(|key| debug.breakpoint_visits.get(&key) != Some(&cursor.ordinal));
        let same_visit = debug.origin_cursor.as_ref().is_some_and(|origin| {
            origin.frame == cursor.frame
                && origin.runtime_node == cursor.runtime_node
                && origin.ordinal == cursor.ordinal
        });
        let origin_pending = debug.origin_cursor.as_ref().is_some_and(|origin| {
            self.frames
                .iter()
                .find(|frame| frame.id == origin.frame)
                .is_some_and(|frame| {
                    frame.eval.iter().any(|eval| {
                        eval.node.id == origin.runtime_node && eval.ordinal == origin.ordinal
                    })
                })
        });
        let node_boundary = !same_visit
            && match cursor.phase {
                crate::DebugPhase::BeforeNode
                | crate::DebugPhase::BeforeEffect
                | crate::DebugPhase::CallEnter
                | crate::DebugPhase::CallReturn => true,
                crate::DebugPhase::AfterEffect | crate::DebugPhase::AwaitInstall => false,
            };
        let requested = if debug.request_granularity == Some(crate::DebugGranularity::Node) {
            match debug.request {
                Some(crate::DebugCommand::PauseNext | crate::DebugCommand::StepInto) => {
                    node_boundary
                }
                Some(crate::DebugCommand::StepOver) => {
                    node_boundary
                        && !origin_pending
                        && debug.origin.is_some_and(|(_, target)| depth <= target)
                }
                Some(crate::DebugCommand::StepOut) => {
                    node_boundary && debug.origin.is_some_and(|(_, target)| depth < target)
                }
                _ => false,
            }
        } else {
            match debug.request {
                Some(crate::DebugCommand::PauseNext) => true,
                Some(crate::DebugCommand::StepInto) => true,
                Some(crate::DebugCommand::StepOver) => {
                    debug.origin.is_some_and(|(frame, target)| {
                        depth <= target
                            && (cursor.frame != frame
                                || after
                                || cursor.phase == crate::DebugPhase::BeforeNode
                                    && (is_fast_vm
                                        || self
                                            .frames
                                            .last()
                                            .is_some_and(|frame| frame.eval.is_empty())))
                    })
                }
                Some(crate::DebugCommand::StepOut) => {
                    debug.origin.is_some_and(|(_, target)| depth < target)
                }
                _ => false,
            }
        };
        let install_boundary = debug.install.is_some()
            && matches!(
                debug.request,
                Some(
                    crate::DebugCommand::PauseNext
                        | crate::DebugCommand::StepInto
                        | crate::DebugCommand::StepOver
                        | crate::DebugCommand::StepOut
                )
            );
        if !breakpoint && !requested && !install_boundary {
            return Ok(false);
        }
        if breakpoint {
            let key = visit.unwrap();
            if !debug.breakpoint_visits.contains_key(&key) {
                self.budget.retain(std::mem::size_of_val(&key) + 64)?;
            }
            debug.breakpoint_visits.insert(key, cursor.ordinal);
        }
        debug.generation = debug
            .generation
            .checked_add(1)
            .ok_or("debug generation exhausted")?;
        let pause = crate::DebugPause {
            generation: debug.generation,
            reason: if breakpoint {
                crate::DebugPauseReason::Breakpoint
            } else if debug.install.is_some() {
                crate::DebugPauseReason::HostBoundary
            } else if debug.request == Some(crate::DebugCommand::PauseNext) {
                crate::DebugPauseReason::Requested
            } else {
                crate::DebugPauseReason::Step
            },
            cursor,
        };
        self.last_source = Some(pause.cursor.source.clone());
        debug.request = None;
        debug.request_granularity = None;
        debug.pause = Some(pause.clone());
        self.state = InvocationState::DebugPaused(Box::new(pause));
        Ok(true)
    }
    pub fn debug_snapshot(
        &self,
        expected_pause: u64,
        limits: crate::DebugSnapshotLimits,
    ) -> Result<crate::InvocationDebugSnapshot, String> {
        self.inspection_snapshot(expected_pause, limits)
    }
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn state(&self) -> &InvocationState {
        &self.state
    }
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            InvocationState::Completed(_)
                | InvocationState::Cancelled
                | InvocationState::Faulted(_)
        )
    }
    pub fn suspended_library_call(&self) -> Option<&crate::CompiledLibraryCall> {
        self.suspended_library.as_deref()
    }
    /// 供单测检查当前栈顶帧中指定节点是否已发布输出（兼容 FastVm 与旧 Frame）。
    #[cfg(test)]
    pub(super) fn has_effect_output(&self, node: &str) -> bool {
        if let Some(fast) = &self.fast_vm {
            return fast.has_effect_output(node);
        }
        self.frames
            .last()
            .is_some_and(|frame| frame.effects.contains_key(node))
    }
    pub fn library_error(&self) -> Option<&crate::LibraryCallError> {
        self.library_error.as_ref()
    }
    pub(super) fn record_library_error(
        &mut self,
        call: &crate::CompiledLibraryCall,
        error: crate::LibraryCallError,
    ) -> String {
        let error = error.attributed(call, self.last_source.clone());
        let message = error.to_string();
        self.library_error = Some(error);
        message
    }
    pub(super) fn capture_budget_result<T>(
        &mut self,
        call: &crate::CompiledLibraryCall,
        result: Result<T, String>,
    ) -> Result<T, String> {
        result.map_err(|message| {
            self.record_library_error(
                call,
                crate::LibraryCallError::new(
                    crate::LibraryCallErrorKind::Budget,
                    "cell.library.capture_budget",
                    message,
                ),
            )
        })
    }
    pub(super) fn resume_budget_result<T>(
        &mut self,
        result: Result<T, String>,
        captured: bool,
    ) -> Result<T, String> {
        if !captured {
            return result;
        }
        let call = self
            .suspended_library
            .clone()
            .ok_or("captured resume has no frozen library binding")?;
        self.capture_budget_result(&call, result)
    }
    pub fn source_location(&self) -> Option<SourceLocation> {
        self.last_source.clone()
    }
    pub fn cancel(&mut self, host: &mut dyn Host) {
        if let InvocationState::Suspended(Suspension::HostTask { ticket }) = self.state {
            host.cancel_task(&self.scope, ticket);
        }
        self.budget.cancel();
        if let Some(mut fast) = self.fast_vm.take() {
            fast.cancel();
        }
        self.state = InvocationState::Cancelled;
        self.frames.clear();
        if let Some(debug) = &mut self.debug {
            debug.pause = None;
            debug.install = None;
            debug.request = None;
            debug.request_granularity = None;
        }
    }
    pub(super) fn invalidate(&mut self) {
        for frame in &mut self.frames {
            frame.cache.clear();
        }
    }
}
