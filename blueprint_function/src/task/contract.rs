//! Interpret the owned Task subset of CallableSpec before handing it to a factory.
use super::*;
use crate::native::prepare_inputs;

pub const LOG_CAPABILITY: &str = "cell.diagnostic.log";
pub const PROGRESS_CAPABILITY: &str = "cell.diagnostic.progress";

/// Keep the checked operation bound to the exact descriptor through startup.
pub(crate) struct TaskContract<'a> {
    spec: &'a CallableSpec,
    exchange: NumberExchange,
    diagnostics: Diagnostics,
}

impl<'a> TaskContract<'a> {
    pub(crate) fn check(spec: &'a CallableSpec) -> NodeResult<Self> {
        if spec.host_context
            == Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            })
        {
            return Err(NodeError::invalid_contract(
                "legacy animator_host task profile was removed; use cell.node.v2",
            ));
        }
        if spec.host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
            crate::native::require_scalar_contract(spec)?;
            let invalid = || {
                NodeError::invalid_contract(
                    "public Number requires the exact restricted Task contract",
                )
            };
            if spec.call_kind != CallableKind::Task
                || spec.effect != CallableEffect::Write
                || spec.query_epoch != QueryEpoch::None
                || spec.state_model != CallableStateModel::Invocation
                || !spec.parameters.is_empty()
                || !spec.errors.is_empty()
            {
                return Err(invalid());
            }
            let operation = match (
                spec.capabilities.as_slice(),
                spec.inputs.as_slice(),
                spec.outputs.as_slice(),
            ) {
                ([cap], [], [output])
                    if cap == "ui.public_property.read"
                        && output.value_type == ScalarType::Number =>
                {
                    NumberOperation::PublicRead
                }
                ([cap], [input], [])
                    if cap == "ui.public_property.write"
                        && input.value_type == ScalarType::Number =>
                {
                    NumberOperation::PublicWrite
                }
                _ => return Err(invalid()),
            };
            return Ok(Self {
                spec,
                exchange: NumberExchange::Required(operation),
                diagnostics: Diagnostics::default(),
            });
        }
        crate::native::require_no_host_context(spec)?;
        crate::native::require_scalar_contract(spec)?;
        let invalid = || {
            NodeError::invalid_contract(
                "owned Task requires scalar compute/invocation and only explicit diagnostic capabilities",
            )
        };
        if spec.call_kind != CallableKind::Task
            || spec.effect != CallableEffect::Compute
            || spec.state_model != CallableStateModel::Invocation
        {
            return Err(invalid());
        }
        let mut diagnostics = Diagnostics::default();
        for capability in &spec.capabilities {
            match capability.as_str() {
                LOG_CAPABILITY => diagnostics.log = true,
                PROGRESS_CAPABILITY => {
                    diagnostics.progress_milestones.get_or_insert(32);
                }
                // The initial zero takes one Host exchange. If both progress
                // capabilities are present, this limit wins in either order.
                HOST_PROGRESS_CAPABILITY => {
                    diagnostics.progress_milestones =
                        Some(u64::from(host_task::MAX_HOST_REQUESTS) - 1);
                }
                _ => return Err(invalid()),
            }
        }
        Ok(Self {
            spec,
            exchange: NumberExchange::NotRequired,
            diagnostics,
        })
    }
    pub(crate) fn start(
        self,
        args: CallArguments,
        limits: TaskLimits,
        cancellation: TaskCancellation,
        factory: fn(&PreparedInputs, OwnedTaskContext) -> NodeResult<NativeTask>,
    ) -> NodeResult<NativeTask> {
        let spec = self.spec.clone();
        let limits = limits.checked()?;
        let mut budget = ValueBudget::new(limits.invocation);
        let inputs = prepare_inputs(&spec, args, &mut budget)?;
        let context = OwnedTaskContext(Rc::new(RefCell::new(State {
            budget,
            diagnostics: self.diagnostics,
            limits,
            cancellation,
            fatal: None,
            sequence: 0,
            observation_bytes: 0,
            work_units: 0,
            outbox: Vec::new(),
            exchange: self.exchange,
        })));
        context.check()?;
        let result = factory(&inputs, context.clone());
        context.check()?;
        let mut task = result.map_err(|e| validate_error(&spec, e, limits.invocation))?;
        if !Rc::ptr_eq(&context.0, &task.context.0) {
            return Err(NodeError::sdk(
                NodeErrorKind::IdentityMismatch,
                "factory returned a Task from another call",
            ));
        }
        task.spec = Some(spec);
        Ok(task)
    }
}
