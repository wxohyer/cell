use std::collections::HashMap;

use crate::action::{ActionId, TriggerState};
use crate::config::TriggerConfig;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TriggerInput {
    pub(crate) active: bool,
    pub(crate) started: bool,
    pub(crate) completed: bool,
}

#[derive(Clone, Debug)]
enum ConditionRuntime {
    Hold { elapsed: f32 },
    Tap { elapsed: f32, armed: bool },
    Chord,
}

#[derive(Clone, Debug)]
pub(crate) struct ActionTriggerRuntime {
    configs: Vec<TriggerConfig>,
    conditions: Vec<ConditionRuntime>,
}

impl ActionTriggerRuntime {
    pub(crate) fn new(configs: Vec<TriggerConfig>) -> Self {
        let conditions = configs
            .iter()
            .map(|config| match config {
                TriggerConfig::Hold { .. } => ConditionRuntime::Hold { elapsed: 0.0 },
                TriggerConfig::Tap { .. } => ConditionRuntime::Tap {
                    elapsed: 0.0,
                    armed: false,
                },
                TriggerConfig::Chord { .. } => ConditionRuntime::Chord,
            })
            .collect();
        Self {
            configs,
            conditions,
        }
    }

    pub(crate) fn matches(&self, configs: &[TriggerConfig]) -> bool {
        self.configs == configs
    }

    pub(crate) fn is_plain(&self) -> bool {
        self.configs.is_empty()
    }

    pub(crate) fn is_instant_chord(&self) -> bool {
        !self.configs.is_empty()
            && self
                .configs
                .iter()
                .all(|c| matches!(c, TriggerConfig::Chord { .. }))
    }
}

pub(crate) fn evaluate_triggers(
    runtimes: &mut HashMap<ActionId, ActionTriggerRuntime>,
    inputs: &HashMap<ActionId, TriggerInput>,
    delta_seconds: f32,
) -> HashMap<ActionId, TriggerState> {
    fn evaluate_one(
        id: &ActionId,
        runtimes: &mut HashMap<ActionId, ActionTriggerRuntime>,
        inputs: &HashMap<ActionId, TriggerInput>,
        delta_seconds: f32,
        memo: &mut HashMap<ActionId, TriggerState>,
    ) -> TriggerState {
        if let Some(state) = memo.get(id.as_str()) {
            return *state;
        }
        let input = inputs.get(id.as_str()).copied().unwrap_or_default();
        let Some(mut runtime) = runtimes.remove(id.as_str()) else {
            return TriggerState::None;
        };

        if runtime.configs.is_empty() {
            let state = if input.active {
                TriggerState::Triggered
            } else {
                TriggerState::None
            };
            runtimes.insert(id.clone(), runtime);
            memo.insert(id.clone(), state);
            return state;
        }

        let has_source_condition = runtime.configs.iter().any(|config| {
            matches!(
                config,
                TriggerConfig::Hold { .. } | TriggerConfig::Tap { .. }
            )
        });
        let mut states = Vec::with_capacity(runtime.configs.len() + 1);
        if !has_source_condition {
            states.push(if input.active {
                TriggerState::Triggered
            } else {
                TriggerState::None
            });
        }

        for (config, condition) in runtime.configs.iter().zip(&mut runtime.conditions) {
            let state = match (config, condition) {
                (TriggerConfig::Hold { duration }, ConditionRuntime::Hold { elapsed }) => {
                    if input.active {
                        *elapsed += delta_seconds;
                        if *elapsed >= *duration {
                            TriggerState::Triggered
                        } else {
                            TriggerState::Ongoing
                        }
                    } else {
                        *elapsed = 0.0;
                        TriggerState::None
                    }
                }
                (TriggerConfig::Tap { max_duration }, ConditionRuntime::Tap { elapsed, armed }) => {
                    if input.started {
                        *elapsed = 0.0;
                        *armed = true;
                    }
                    if input.active || (input.completed && *armed) {
                        *elapsed += delta_seconds;
                    }
                    if *elapsed > *max_duration {
                        *armed = false;
                    }
                    if input.completed {
                        let triggered = *armed && *elapsed <= *max_duration;
                        *armed = false;
                        if triggered {
                            TriggerState::Triggered
                        } else {
                            TriggerState::None
                        }
                    } else if input.active {
                        TriggerState::Ongoing
                    } else {
                        TriggerState::None
                    }
                }
                (TriggerConfig::Chord { action }, ConditionRuntime::Chord) => {
                    let chord = ActionId::from(action.as_str());
                    evaluate_one(&chord, runtimes, inputs, delta_seconds, memo)
                }
                _ => unreachable!("trigger runtime is built from the same configuration"),
            };
            states.push(state);
        }

        let state = if states.iter().all(|state| *state == TriggerState::Triggered) {
            TriggerState::Triggered
        } else if input.active || states.contains(&TriggerState::Ongoing) {
            TriggerState::Ongoing
        } else {
            TriggerState::None
        };
        runtimes.insert(id.clone(), runtime);
        memo.insert(id.clone(), state);
        state
    }

    let ids = runtimes.keys().cloned().collect::<Vec<_>>();
    let mut memo = HashMap::with_capacity(ids.len());
    for id in ids {
        evaluate_one(&id, runtimes, inputs, delta_seconds, &mut memo);
    }
    memo
}
