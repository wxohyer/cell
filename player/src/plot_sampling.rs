//! Blueprint-backed sampling coordinator. It never advances Runtime or accesses
//! widgets: the application ticks once, then consumes/schedules bounded waves.
use blueprint::{InstanceHandle, NamedValues};
use cell_runtime::{
    HostDispatcher, NumericBatchHandle, NumericBatchLimits, NumericFunctionHandle, RunSession,
    RuntimeError, RuntimeErrorKind, RuntimeResult,
};
use math::plot::{FunctionSampler, Sample, SampledCurve, SamplingConfig};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurveGeneration {
    pub instance: InstanceHandle,
    pub generation: u64,
    pub parameters: u64,
    pub view: u64,
    pub pixels: [u32; 2],
}
#[derive(Clone, Copy, Debug)]
pub struct CurveBudget {
    pub steps: u64,
    pub retained_bytes: usize,
}
impl Default for CurveBudget {
    fn default() -> Self {
        Self {
            steps: 100_000,
            retained_bytes: 12 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurveWorkStats {
    pub steps: u64,
    pub retained_bytes: usize,
    pub evaluations: usize,
    pub waves: usize,
}
pub struct BlueprintCurveJob {
    tag: CurveGeneration,
    plan: NumericFunctionHandle,
    parameters: NamedValues,
    sampler: Option<FunctionSampler>,
    pending: Option<(NumericBatchHandle, usize)>,
    budget: CurveBudget,
    stats: CurveWorkStats,
    terminal: Option<RuntimeResult<Arc<SampledCurve>>>,
}
fn failure(kind: RuntimeErrorKind, message: &str) -> RuntimeError {
    RuntimeError {
        kind,
        message: message.into(),
        scope: None,
        source: None,
        library_error: None,
    }
}
fn budget_error(message: &str) -> RuntimeError {
    failure(RuntimeErrorKind::Budget, message)
}
fn protocol_error(message: &str) -> RuntimeError {
    failure(RuntimeErrorKind::Protocol, message)
}
impl BlueprintCurveJob {
    pub fn new(
        tag: CurveGeneration,
        plan: NumericFunctionHandle,
        parameters: NamedValues,
        config: SamplingConfig,
        budget: CurveBudget,
    ) -> RuntimeResult<Self> {
        if budget.steps == 0 || budget.retained_bytes == 0 {
            return Err(budget_error("empty curve work budget"));
        }
        let sampler = FunctionSampler::new(config).map_err(|e| protocol_error(&e.to_string()))?;
        Ok(Self {
            tag,
            plan,
            parameters,
            sampler: Some(sampler),
            pending: None,
            budget,
            stats: CurveWorkStats::default(),
            terminal: None,
        })
    }
    pub fn generation(&self) -> CurveGeneration {
        self.tag
    }
    pub fn stats(&self) -> CurveWorkStats {
        self.stats
    }
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn is_finished(&self) -> bool {
        self.terminal.is_some()
    }
    pub fn result(&self) -> Option<&RuntimeResult<Arc<SampledCurve>>> {
        self.terminal.as_ref()
    }

    /// Only consumes a reliable result owned by this job. No VM executes here.
    pub fn poll(&mut self, session: &mut RunSession) {
        let Some((handle, count)) = self.pending else {
            return;
        };
        let result = match session.take_numeric_batch_result(handle) {
            Ok(None) => return,
            result => result,
        };
        self.pending = None;
        match result {
            Ok(Some(result)) => {
                self.stats.steps = self.stats.steps.saturating_add(result.steps);
                self.stats.retained_bytes = self
                    .stats
                    .retained_bytes
                    .saturating_add(result.retained_bytes);
                if self.stats.steps > self.budget.steps
                    || self.stats.retained_bytes > self.budget.retained_bytes
                {
                    self.fail(budget_error("curve cumulative VM budget exhausted"));
                    return;
                }
                if result.samples.len() != count {
                    self.fail(protocol_error("numeric wave result count mismatch"));
                    return;
                }
                for sample in result.samples {
                    let sampler = self.sampler.as_mut().expect("live sampler");
                    if sampler
                        .next_x()
                        .is_none_or(|x| x.to_bits() != sample.x.to_bits())
                        || !sample.y.is_finite()
                    {
                        self.fail(protocol_error(
                            "numeric wave result order or finite value mismatch",
                        ));
                        return;
                    }
                    let value = if sample.valid {
                        Sample::Valid(sample.y)
                    } else {
                        Sample::gap()
                    };
                    if let Err(error) = sampler.submit(value) {
                        self.fail(protocol_error(&error.to_string()));
                        return;
                    }
                    self.stats.evaluations += 1;
                }
                // Completion is established by requesting the next wave; do not
                // publish an unvalidated interval just because a VM wave ended.
                self.prepare_wave();
            }
            Err(error) => self.fail(error),
            Ok(None) => unreachable!(),
        }
    }
    fn fail(&mut self, error: RuntimeError) {
        self.sampler = None;
        self.terminal = Some(Err(error));
    }
    fn prepare_wave(&mut self) -> Vec<f64> {
        let Some(sampler) = self.sampler.as_mut() else {
            return Vec::new();
        };
        let xs = sampler.next_batch(256);
        if xs.is_empty() && sampler.is_finished() {
            self.terminal = Some(
                self.sampler
                    .take()
                    .unwrap()
                    .finish()
                    .map(Arc::new)
                    .map_err(|e| protocol_error(&e.to_string())),
            );
        }
        xs
    }
    /// Scheduling is separate from polling so a host can give all waiting
    /// curves a fair turn before immediately resubmitting a completed curve.
    /// Capacity errors leave the exact request untouched for a bounded retry.
    pub fn try_start_wave(&mut self, session: &mut RunSession) -> RuntimeResult<bool> {
        if self.pending.is_some() || self.terminal.is_some() {
            return Ok(false);
        }
        let xs = self.prepare_wave();
        if xs.is_empty() {
            return Ok(false);
        }
        let steps = self.budget.steps.saturating_sub(self.stats.steps);
        let retained_bytes = self
            .budget
            .retained_bytes
            .saturating_sub(self.stats.retained_bytes);
        if steps == 0 || retained_bytes < 4096 {
            let error = budget_error("curve cumulative VM budget exhausted");
            self.fail(error.clone());
            return Err(error);
        }
        let count = xs.len();
        let limits = NumericBatchLimits {
            max_samples: xs.capacity().max(count),
            steps,
            retained_bytes,
        };
        let handle = match session.begin_numeric_batch(
            self.tag.instance,
            self.plan.clone(),
            self.parameters.clone(),
            xs,
            limits,
        ) {
            Ok(handle) => handle,
            Err(error) => {
                let capacity = error.kind == RuntimeErrorKind::Budget
                    && (error.message.contains("capacity")
                        || error.message.contains("reservation"));
                if !capacity {
                    self.fail(error.clone());
                }
                return Err(error);
            }
        };
        self.pending = Some((handle, count));
        self.stats.waves += 1;
        Ok(true)
    }
    pub fn cancel(
        &mut self,
        session: &mut RunSession,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        self.sampler = None;
        self.terminal = Some(Err(failure(
            RuntimeErrorKind::Stopped,
            "curve generation cancelled",
        )));
        if let Some((handle, _)) = self.pending.take() {
            session.cancel_numeric_batch(handle, host)?;
        }
        Ok(())
    }
}
