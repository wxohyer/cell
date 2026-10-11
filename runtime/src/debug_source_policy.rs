//! Desired policies belong to exact frozen code, independently of host endpoints.
use crate::*;
use blueprint::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

type SourcePolicies = BTreeMap<DefinitionSourceKey, DebugPolicy>;
type InstancePolicies = BTreeMap<InstanceHandle, DebugPolicy>;

pub(crate) fn registry_bytes(sources: &SourcePolicies, overrides: &InstancePolicies) -> usize {
    sources.len() * std::mem::size_of::<DefinitionSourceKey>()
        + overrides.len() * std::mem::size_of::<InstanceHandle>()
        + sources
            .values()
            .chain(overrides.values())
            .map(|policy| {
                std::mem::size_of::<DebugPolicy>()
                    + policy.breakpoints.len() * std::mem::size_of::<SourceLocation>()
            })
            .sum::<usize>()
}

fn effective<'a>(
    instance: InstanceHandle,
    program: &CompiledProgram,
    sources: &'a SourcePolicies,
    overrides: &'a InstancePolicies,
) -> Option<&'a DebugPolicy> {
    overrides.get(&instance).or_else(|| {
        program
            .definition_source
            .and_then(|source| sources.get(&source))
    })
}

fn same_policy(a: Option<&DebugPolicy>, b: Option<&DebugPolicy>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.source == b.source
                && a.breakpoints == b.breakpoints
                && a.granularity == b.granularity
                && a.stop_on_entry == b.stop_on_entry
        }
        _ => false,
    }
}

fn validate(program: &CompiledProgram, policy: &DebugPolicy) -> RuntimeResult<()> {
    if policy.breakpoints.len() > 1024 {
        return Err(RuntimeError::new(
            RuntimeErrorKind::Budget,
            "debug policy exceeds per-instance breakpoint capacity",
        ));
    }
    program
        .validate_debug_policy(policy)
        .map_err(|message| RuntimeError::new(RuntimeErrorKind::InvalidHandle, message))
}

impl RunSession {
    /// Replace the entire desired source batch. Missing keys are removed, including
    /// their breakpoints in existing VMs. Explicit instance overrides take precedence.
    /// Uninstantiated keys are retained for future registration; executable sites are
    /// checked before such an instance is published. Raw programs never match a key.
    /// A missing policy.source is filled from the tuple key; a different key is rejected.
    pub fn set_debug_source_policies(
        &mut self,
        policies: Vec<(DefinitionSourceKey, DebugPolicy)>,
    ) -> RuntimeResult<()> {
        if policies.len() > 4096 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "too many debug sources",
            ));
        }
        let mut sources = BTreeMap::new();
        for (source, mut policy) in policies {
            if policy.source.is_some_and(|key| key != source) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "debug policy source differs from its exact batch key",
                ));
            }
            if policy.breakpoints.len() > 1024 {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "too many breakpoints",
                ));
            }
            let mut seen = HashSet::new();
            for site in &policy.breakpoints {
                if site.owner.project != source.resource.project
                    || site.owner.resource != source.resource.resource
                    || site.owner.definition != source.definition
                    || site.node.is_none()
                    || site.pin.is_some()
                    || site.port.is_some()
                    || !seen.insert(site.clone())
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidHandle,
                        "breakpoint must name a unique author node in the exact code source",
                    ));
                }
            }
            policy.source = Some(source);
            if sources.insert(source, policy).is_some() {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "duplicate source in debug policy batch",
                ));
            }
        }
        self.replace_debug_policy_registry(sources, self.debug.policies.clone())
    }

    /// Remove an explicit override and resume following the exact source policy.
    pub fn clear_debug_policy_override(&mut self, instance: InstanceHandle) -> RuntimeResult<()> {
        self.instance(instance)?;
        let mut overrides = self.debug.policies.clone();
        overrides.remove(&instance);
        self.replace_debug_policy_registry(self.debug.source_policies.clone(), overrides)
    }

    pub fn debug_code_source(
        &self,
        instance: InstanceHandle,
    ) -> RuntimeResult<Option<DefinitionSourceKey>> {
        Ok(self.instance(instance)?.program.definition_source)
    }

    /// Executable author sites of the instance's immutable code, never its host asset.
    pub fn debug_sites(&self, instance: InstanceHandle) -> RuntimeResult<Vec<DebugSite>> {
        Ok(self.instance(instance)?.program.debug_sites())
    }

    /// Unique code sources of the currently registered instances. No task is required.
    pub fn debug_code_sources(&self) -> Vec<DefinitionSourceKey> {
        self.instances
            .values()
            .filter_map(|record| record.program.definition_source)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn effective_debug_policy(
        &self,
        instance: InstanceHandle,
        program: &CompiledProgram,
    ) -> Option<&DebugPolicy> {
        effective(
            instance,
            program,
            &self.debug.source_policies,
            &self.debug.policies,
        )
    }

    pub(crate) fn preflight_inherited_debug_policy(
        &self,
        program: &CompiledProgram,
    ) -> RuntimeResult<()> {
        let Some(policy) = program
            .definition_source
            .and_then(|source| self.debug.source_policies.get(&source))
        else {
            return Ok(());
        };
        validate(program, policy)?;
        let count = self
            .instances
            .values()
            .fold(policy.breakpoints.len(), |count, record| {
                count.saturating_add(
                    self.effective_debug_policy(record.handle, &record.program)
                        .map_or(0, |policy| policy.breakpoints.len()),
                )
            });
        if count > 4096 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "inherited debug policies exceed run breakpoint capacity",
            ));
        }
        Ok(())
    }

    pub(crate) fn replace_debug_policy_registry(
        &mut self,
        sources: SourcePolicies,
        overrides: InstancePolicies,
    ) -> RuntimeResult<()> {
        let declaration_count = sources
            .values()
            .chain(overrides.values())
            .fold(0usize, |n, p| n.saturating_add(p.breakpoints.len()));
        if sources.len().saturating_add(overrides.len()) > 4096 || declaration_count > 4096 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug registry capacity exceeded",
            ));
        }
        let mut updates = BTreeMap::new();
        let mut count = 0usize;
        for record in self.instances.values() {
            // Validate source declarations even when this instance has an override.
            if let Some(policy) = record
                .program
                .definition_source
                .and_then(|key| sources.get(&key))
            {
                validate(&record.program, policy)?;
            }
            let old = self.effective_debug_policy(record.handle, &record.program);
            let new = effective(record.handle, &record.program, &sources, &overrides);
            if let Some(policy) = new {
                validate(&record.program, policy)?;
                count = count.saturating_add(policy.breakpoints.len());
            }
            if !same_policy(old, new) {
                updates.insert(record.handle, new.cloned().unwrap_or_default());
            }
        }
        if count > 4096 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "expanded debug policy capacity exceeded",
            ));
        }
        self.apply_debug_policy_updates(&updates, registry_bytes(&sources, &overrides))?;
        self.debug.source_policies = sources;
        self.debug.policies = overrides;
        Ok(())
    }

    fn apply_debug_policy_updates(
        &mut self,
        updates: &InstancePolicies,
        next_registry_bytes: usize,
    ) -> RuntimeResult<()> {
        self.ensure_open()?;
        if self.debug.installing.is_some() || !self.debug.permits.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "pending exact installation must finish before updating debug policy",
            ));
        }
        let generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        let mut vm_growth = 0usize;
        for (id, task) in &self.scheduler.tasks {
            // Preserve the existing public synchronous-call exclusion. Other
            // synchronous VMs still reject policy installation in their own preflight.
            if self.public.requests.get(id).is_some_and(|request| {
                request.lease.kind() != blueprint_definition::InterfaceKind::Task
            }) {
                continue;
            }
            if let Some(policy) = updates.get(&task.scope.instance) {
                vm_growth =
                    vm_growth.saturating_add(task.vm.debug_policy_growth(policy).map_err(
                        |message| RuntimeError::new(RuntimeErrorKind::Protocol, message),
                    )?);
            }
        }
        let old_registry = registry_bytes(&self.debug.source_policies, &self.debug.policies);
        if self
            .live_bytes()
            .saturating_sub(old_registry)
            .saturating_add(next_registry_bytes)
            .saturating_add(vm_growth)
            > self.limits.live_bytes
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug policy VM indexes exceed run capacity",
            ));
        }
        // No callbacks or VM progress occur between preflight and installation.
        // All fallible checks in set_debug_policy were covered by debug_policy_growth.
        for (id, task) in &mut self.scheduler.tasks {
            if self.public.requests.get(id).is_some_and(|request| {
                request.lease.kind() != blueprint_definition::InterfaceKind::Task
            }) {
                continue;
            }
            if let Some(policy) = updates.get(&task.scope.instance) {
                task.vm.set_debug_policy(policy.clone()).expect(
                    "debug policy installation was preflighted without intervening VM changes",
                );
            }
        }
        self.debug.generation = generation;
        if let Some(selected) = &mut self.debug.selected {
            if let Some(task) = self.scheduler.tasks.get(&selected.scope.task) {
                selected.core_pause = task.vm.debug_pause().map(|pause| pause.generation);
            }
        }
        Ok(())
    }

    /// Arm already queued startup invocations without creating instance overrides.
    /// This preserves the effective source/override policy and its node granularity.
    /// Only pristine Ready tasks are accepted; synchronous Host limitations are unchanged.
    pub fn arm_debug_startup(&mut self) -> RuntimeResult<()> {
        let mut updates = BTreeMap::new();
        let mut tasks = Vec::new();
        for (id, task) in &self.scheduler.tasks {
            if self.public.requests.get(id).is_some_and(|request| {
                request.lease.kind() != blueprint_definition::InterfaceKind::Task
            }) {
                continue;
            }
            if !matches!(task.vm.state(), InvocationState::Ready) || task.vm.steps_used() != 0 {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::NotReady,
                    "startup task has already advanced",
                ));
            }
            let mut policy = self.debug_policy(task.scope.instance)?;
            policy.granularity = DebugGranularity::Node;
            policy.stop_on_entry = true;
            updates.insert(task.scope.instance, policy);
            tasks.push(*id);
        }
        self.apply_debug_policy_updates(
            &updates,
            registry_bytes(&self.debug.source_policies, &self.debug.policies),
        )?;
        // Existing VM debug state already has a policy, so setting stop_on_entry
        // alone does not request a new pause. These preflighted Ready VMs cannot fail.
        for id in tasks {
            self.scheduler
                .tasks
                .get_mut(&id)
                .unwrap()
                .vm
                .debug_request_pause()
                .expect("pristine asynchronous startup VM was preflighted");
        }
        Ok(())
    }
}
