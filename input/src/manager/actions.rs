//! InputManager 动作采样、触发器同步与生命周期状态协调实现。

use super::*;

impl InputManager {
    pub(super) fn sort_contexts(&mut self) {
        self.contexts
            .sort_by_key(|context| Reverse(context.priority()));
    }

    pub(super) fn trigger_definitions(&self) -> HashMap<ActionId, Vec<TriggerConfig>> {
        let mut definitions = HashMap::new();
        for context in &self.contexts {
            for (id, _, triggers) in context.action_definitions() {
                definitions
                    .entry(id.clone())
                    .or_insert_with(|| triggers.to_vec());
            }
        }
        definitions
    }

    pub(super) fn sync_trigger_runtimes(&mut self) {
        let definitions = self.trigger_definitions();
        self.trigger_runtimes.retain(|id, runtime| {
            definitions
                .get(id.as_str())
                .is_some_and(|triggers| runtime.matches(triggers))
        });
        for (id, triggers) in definitions {
            self.trigger_runtimes
                .entry(id)
                .or_insert_with(|| ActionTriggerRuntime::new(triggers));
        }
    }

    pub(super) fn current_action_samples(&self) -> HashMap<ActionId, ActionSample> {
        let mut samples = Vec::new();
        for context in &self.contexts {
            context.collect_current_samples(&mut samples);
        }
        resolve_action_samples(samples)
    }

    /// Keep an instantaneous chord's actual overlap edge, even if all keys are
    /// released before the application samples its frame. Mere unrelated taps
    /// in the same frame do not overlap. Clone timed state for observation only:
    /// Hold/Tap clocks still advance exactly once, at the frame boundary.
    pub(super) fn record_instant_chord_starts(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
    ) {
        // Pointer motion that changes magnitude but no activation cannot create
        // a chord edge; keep its high-frequency path free of trigger clones.
        if !before.keys().chain(after.keys()).any(|id| {
            before.get(id).is_some_and(|s| s.value.is_active(s.kind))
                != after.get(id).is_some_and(|s| s.value.is_active(s.kind))
        }) {
            return;
        }
        if !self
            .trigger_runtimes
            .values()
            .any(ActionTriggerRuntime::is_instant_chord)
        {
            return;
        }
        let states = |samples: &HashMap<ActionId, ActionSample>| {
            let inputs = samples
                .iter()
                .map(|(id, s)| {
                    (
                        id.clone(),
                        TriggerInput {
                            active: s.value.is_active(s.kind),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            evaluate_triggers(&mut self.trigger_runtimes.clone(), &inputs, 0.)
        };
        let before_states = states(before);
        let after_states = states(after);
        for (id, runtime) in &self.trigger_runtimes {
            if runtime.is_instant_chord()
                && after_states.get(id) == Some(&TriggerState::Triggered)
                && before_states.get(id) != Some(&TriggerState::Triggered)
            {
                self.pending_chord_starts.insert(id.clone());
            }
        }
    }

    /// 只记录这次底层事件真正改变的全局 Action。
    ///
    /// 瞬时 Binding 在上一次取样后内部已归零，因此不能把每个不相关
    /// 事件都当成它的 Completed；只对 before/after 发生变化的 ID 对齐
    /// 语义状态。
    pub(super) fn record_changed_action_states(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
    ) {
        let ids = before
            .keys()
            .chain(after.keys())
            .cloned()
            .collect::<HashSet<_>>();
        for id in ids {
            let before_sample = before.get(id.as_str());
            let after_sample = after.get(id.as_str());
            let before_state = before_sample.map(PreviousAction::from_sample);
            let after_state = after_sample.map(PreviousAction::from_sample);
            let owner_changed = before_sample.and_then(|sample| sample.owner.as_deref())
                != after_sample.and_then(|sample| sample.owner.as_deref());
            if before_state != after_state || owner_changed {
                self.reconcile_action_state(&id, before_sample, after_sample);
            }
        }
    }

    /// Context 生命周期变化只强制对齐它当前真正提供的 Action。
    ///
    /// 这一点对瞬时输入很重要：取样后所有 Context 的 delta 都已内部
    /// 归零，禁用一个从未提供同名 Action 的空闲 Context，不应打断
    /// 另一个 Context 的连续 delta 生命周期。
    pub(super) fn record_lifecycle_action_states(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
        changed_owner: &Arc<str>,
    ) {
        let ids = before
            .keys()
            .chain(after.keys())
            .chain(self.live_actions.keys())
            .cloned()
            .collect::<HashSet<_>>();
        for id in ids {
            let before_sample = before.get(id.as_str());
            let after_sample = after.get(id.as_str());
            let before_active =
                before_sample.is_some_and(|sample| sample.value.is_active(sample.kind));
            let after_active =
                after_sample.is_some_and(|sample| sample.value.is_active(sample.kind));
            let active_owner_changed = (before_active || after_active)
                && before_sample.and_then(|sample| sample.owner.as_deref())
                    != after_sample.and_then(|sample| sample.owner.as_deref());
            let live_owner_changed = self
                .live_action_owners
                .get(id.as_str())
                .is_some_and(|owner| owner == changed_owner);

            if before_active != after_active || active_owner_changed || live_owner_changed {
                self.reconcile_action_state(&id, before_sample, after_sample);
            }
        }
    }

    /// 将指定 Action 的语义状态对齐到当前全局解析结果。
    pub(super) fn reconcile_action_ids(
        &mut self,
        current: &HashMap<ActionId, ActionSample>,
        ids: impl IntoIterator<Item = ActionId>,
    ) {
        for id in ids {
            self.reconcile_action_state(&id, None, current.get(id.as_str()));
        }
    }

    pub(super) fn reconcile_all_action_states(&mut self, current: &HashMap<ActionId, ActionSample>) {
        let ids = self
            .live_actions
            .keys()
            .chain(self.previous_actions.keys())
            .chain(current.keys())
            .cloned()
            .collect::<HashSet<_>>();
        self.reconcile_action_ids(current, ids);
    }

    pub(super) fn reconcile_action_state(
        &mut self,
        id: &ActionId,
        raw_before: Option<&ActionSample>,
        current: Option<&ActionSample>,
    ) {
        let raw_before = raw_before.map(PreviousAction::from_sample);
        let current_state = current.map(PreviousAction::from_sample);
        let semantic_before = self
            .live_actions
            .get(id.as_str())
            .copied()
            .or(raw_before)
            .or_else(|| self.previous_actions.get(id.as_str()).copied());
        let was_active = semantic_before.is_some_and(|state| state.active);
        let active = current_state.is_some_and(|state| state.active);

        if was_active != active {
            let kind = if active {
                current_state
                    .expect("active Action must have a current state")
                    .kind
            } else {
                semantic_before
                    .expect("an active Action must have a previous state")
                    .kind
            };
            let plain = self
                .trigger_runtimes
                .get(id.as_str())
                .is_none_or(ActionTriggerRuntime::is_plain);
            let edges = self
                .pending_edges
                .entry(id.clone())
                .or_insert(PendingEdges {
                    kind,
                    started: false,
                    completed: false,
                    plain,
                });
            debug_assert_eq!(edges.kind, kind);
            if active {
                edges.started = true;
            } else {
                edges.completed = true;
            }
        }

        if let Some(state) = current_state {
            self.live_actions.insert(id.clone(), state);
            if let Some(owner) = current.and_then(|sample| sample.owner.as_ref()) {
                self.live_action_owners
                    .insert(id.clone(), Arc::clone(owner));
            } else {
                self.live_action_owners.remove(id.as_str());
            }
        } else {
            self.live_actions.remove(id.as_str());
            self.live_action_owners.remove(id.as_str());
        }
    }

    pub(super) fn validate_tracked_action_kind(
        &self,
        id: &ActionId,
        kind: crate::ActionKind,
    ) -> Result<(), InputConfigError> {
        let conflicting = self
            .pending_edges
            .get(id.as_str())
            .map(|edges| edges.kind)
            .or_else(|| {
                self.live_actions
                    .get(id.as_str())
                    .filter(|state| state.active)
                    .map(|state| state.kind)
            })
            .or_else(|| {
                self.previous_actions
                    .get(id.as_str())
                    .filter(|state| state.active)
                    .map(|state| state.kind)
            })
            .filter(|tracked| *tracked != kind);
        if let Some(first) = conflicting {
            return Err(InputConfigError::ConflictingActionKind {
                action: id.to_string(),
                first,
                second: kind,
            });
        }
        Ok(())
    }

    pub(super) fn validate_tracked_action_triggers(
        &self,
        id: &ActionId,
        triggers: &[TriggerConfig],
    ) -> Result<(), InputConfigError> {
        let tracked = self.pending_edges.contains_key(id.as_str())
            || self
                .live_actions
                .get(id.as_str())
                .is_some_and(|state| state.active)
            || self
                .previous_trigger_states
                .get(id.as_str())
                .is_some_and(|state| *state != TriggerState::None);
        if tracked
            && self
                .trigger_runtimes
                .get(id.as_str())
                .is_some_and(|runtime| !runtime.matches(triggers))
        {
            return Err(InputConfigError::ConflictingActionTriggers {
                action: id.to_string(),
            });
        }
        Ok(())
    }
}

pub(super) fn resolve_action_samples(samples: Vec<ActionSample>) -> HashMap<ActionId, ActionSample> {
    let mut selected = HashMap::<ActionId, ActionSample>::new();
    for sample in samples {
        match selected.entry(sample.id.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(sample);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                // Context 已按优先级排列：高优先级值未激活时，低优先级
                // 同名 Action 可以提供活动值。
                let existing = entry.get();
                if !existing.value.is_active(existing.kind) && sample.value.is_active(sample.kind) {
                    entry.insert(sample);
                }
            }
        }
    }
    selected
}

