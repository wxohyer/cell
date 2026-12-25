//! RuntimeUiHost 输入门控同步、事件路由、泵送、挂载计划执行与值转换辅助。

use super::*;

fn point_drag_values(
    point: &cell_ui_eui::plot::PointDrag,
    parameters: &[EntryPort],
    values: &mut NamedValues,
) -> Result<()> {
    let [id, x, y] = parameters else {
        return Err(RuntimeUiHostError::InvalidValue);
    };
    if id.name != "id"
        || id.ty != ValueType::Str
        || x.name != "x"
        || x.ty != ValueType::Float
        || y.name != "y"
        || y.ty != ValueType::Float
        || point.id.is_empty()
        || !point.x.is_finite()
        || !point.y.is_finite()
    {
        return Err(RuntimeUiHostError::InvalidValue);
    }
    values.insert(id.id, Value::Str(point.id.clone()));
    values.insert(x.id, Value::Float(point.x));
    values.insert(y.id, Value::Float(point.y));
    Ok(())
}

impl RuntimeUiHost {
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
    pub(super) fn update_driver_input(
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
    pub(super) fn route_frame_events(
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
    pub(super) fn route_event(
        &mut self,
        session: &mut RunSession,
        instance: InstanceHandle,
        source: SourceOwner,
        event: &RuntimeUiEvent,
    ) -> Result<()> {
        let name = match event.kind {
            RuntimeUiEventKind::Activated => "ui.activate",
            RuntimeUiEventKind::ValueChanged => "ui.value_changed",
            RuntimeUiEventKind::EditConfirmed => "ui.edit_confirmed",
            RuntimeUiEventKind::Submitted => "ui.submitted",
            RuntimeUiEventKind::PlotPointDragged => "plot.point_dragged",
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
            if event.sensitive && !route.parameters.is_empty() {
                return Err(RuntimeUiHostError::SensitiveValueUnsupported);
            }
            if event.kind == RuntimeUiEventKind::PlotPointDragged {
                let point = event
                    .plot_point
                    .as_ref()
                    .ok_or(RuntimeUiHostError::InvalidValue)?;
                point_drag_values(point, &route.parameters, &mut values)?;
                continue;
            }
            for parameter in route.parameters {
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
    pub(super) fn begin_mount_reservation(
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

    pub(super) fn execute_pending(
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
    pub(super) fn finish_mount(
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
pub(super) fn from_ui_value(value: UiValue) -> Result<Value> {
    Ok(match value {
        UiValue::Text(v) => Value::Str(v),
        UiValue::Number(v) => Value::Float(v),
        UiValue::Bool(v) => Value::Bool(v),
        // Blueprint arrays require an explicit declared TypeKey. A range cannot
        // be coerced to a scalar or an invented array identity by the UI Host.
        UiValue::Range { .. } => return Err(RuntimeUiHostError::InvalidValue),
    })
}
pub(super) fn to_ui_value(value: &Value) -> Result<UiValue> {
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
pub(super) fn check_args(spec: &HostOperationSpec, args: &HostValues) -> Result<()> {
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

#[test]
fn plot_point_dragged_maps_coordinates_to_exact_typed_ports() {
    let point = cell_ui_eui::plot::PointDrag {
        id: "control".into(),
        x: -1.25,
        y: 2.5,
    };
    let mut ports = [
        ("id", ValueType::Str),
        ("x", ValueType::Float),
        ("y", ValueType::Float),
    ]
    .map(|(name, ty)| EntryPort {
        id: SystemIdGenerator.generate(),
        name: name.into(),
        ty,
    });
    let mut values = NamedValues::new();
    point_drag_values(&point, &ports, &mut values).unwrap();
    assert_eq!(values[&ports[0].id], Value::Str("control".into()));
    assert_eq!(values[&ports[1].id], Value::Float(-1.25));
    assert_eq!(values[&ports[2].id], Value::Float(2.5));
    values.clear();
    ports[2].ty = ValueType::Int;
    assert_eq!(
        point_drag_values(&point, &ports, &mut values),
        Err(RuntimeUiHostError::InvalidValue)
    );
    assert!(values.is_empty());
}
