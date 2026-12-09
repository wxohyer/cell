//! 流程控制指令。动态输出保留作者引脚的稳定角色和显示顺序。
use crate::{Value, ValueType};
use blueprint_definition::{MAX_FLOW_CASE_BYTES, MAX_FLOW_OUTPUTS};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowControl {
    SwitchOnInt {
        start_index: i64,
        has_default: bool,
        cases: Vec<String>,
    },
    SwitchOnString {
        has_default: bool,
        /// 是否区分大小写；默认 false，与 UE 5.5 行为一致。
        case_sensitive: bool,
        /// 稳定引脚角色与匹配文本；重命名文本时连线仍指向该角色。
        cases: Vec<(String, String)>,
    },
    DoN,
    DoOnce,
    FlipFlop,
    ForLoop,
    ForLoopWithBreak,
    Gate,
    MultiGate { outputs: Vec<String> },
    Sequence { outputs: Vec<String> },
    WhileLoop,
}

impl FlowControl {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let dynamic: &[String] = match self {
            Self::SwitchOnInt { start_index, cases, .. } => {
                if !cases.is_empty() && start_index.checked_add((cases.len() - 1) as i64).is_none() {
                    return Err("integer switch case exceeds i64 range".into());
                }
                cases
            }
            Self::SwitchOnString { case_sensitive, cases, .. } => {
                if cases.len() > MAX_FLOW_OUTPUTS {
                    return Err("too many string switch cases".into());
                }
                let mut names = HashSet::new();
                let mut roles = HashSet::new();
                for (role, label) in cases {
                    let normalized = if *case_sensitive {
                        label.clone()
                    } else {
                        label.to_lowercase()
                    };
                    if !role.starts_with("case_")
                        || role.len() > 1024
                        || label.len() > MAX_FLOW_CASE_BYTES
                        || !roles.insert(role)
                        || !names.insert(normalized)
                    {
                        return Err("invalid or duplicate string switch case".into());
                    }
                }
                return Ok(());
            }
            Self::Sequence { outputs } | Self::MultiGate { outputs } => {
                if outputs.is_empty() {
                    return Err("flow control node needs an output".into());
                }
                outputs
            }
            _ => return Ok(()),
        };
        let prefix = if matches!(self, Self::SwitchOnInt { .. }) {
            "case_"
        } else {
            "out_"
        };
        let mut roles = HashSet::new();
        if dynamic.len() > MAX_FLOW_OUTPUTS
            || dynamic.iter().any(|role| {
                !role.starts_with(prefix) || role.len() > 1024 || !roles.insert(role)
            })
        {
            return Err("invalid flow control output roles".into());
        }
        Ok(())
    }

    pub(crate) fn data_inputs(&self) -> &[(&'static str, ValueType)] {
        const INT_SELECTION: &[(&str, ValueType)] = &[("selection", ValueType::Int)];
        const STRING_SELECTION: &[(&str, ValueType)] = &[("selection", ValueType::Str)];
        const LIMIT: &[(&str, ValueType)] = &[("n", ValueType::Int)];
        const START_CLOSED: &[(&str, ValueType)] = &[("start_closed", ValueType::Bool)];
        const RANGE: &[(&str, ValueType)] = &[
            ("first_index", ValueType::Int),
            ("last_index", ValueType::Int),
        ];
        const MULTIGATE: &[(&str, ValueType)] = &[
            ("is_random", ValueType::Bool),
            ("loop", ValueType::Bool),
            ("start_index", ValueType::Int),
        ];
        const CONDITION: &[(&str, ValueType)] = &[("condition", ValueType::Bool)];
        match self {
            Self::SwitchOnInt { .. } => INT_SELECTION,
            Self::SwitchOnString { .. } => STRING_SELECTION,
            Self::DoN => LIMIT,
            Self::DoOnce | Self::Gate => START_CLOSED,
            Self::ForLoop | Self::ForLoopWithBreak => RANGE,
            Self::MultiGate { .. } => MULTIGATE,
            Self::WhileLoop => CONDITION,
            Self::FlipFlop | Self::Sequence { .. } => &[],
        }
    }

    pub(crate) fn data_outputs(&self) -> &[(&'static str, ValueType)] {
        const COUNTER: &[(&str, ValueType)] = &[("counter", ValueType::Int)];
        const IS_A: &[(&str, ValueType)] = &[("is_a", ValueType::Bool)];
        const INDEX: &[(&str, ValueType)] = &[("index", ValueType::Int)];
        match self {
            Self::DoN => COUNTER,
            Self::FlipFlop => IS_A,
            Self::ForLoop | Self::ForLoopWithBreak => INDEX,
            _ => &[],
        }
    }

    pub(crate) fn default_input(&self, key: &str) -> Option<Value> {
        match (self, key) {
            (Self::DoN, "n") => Some(Value::Int(1)),
            (Self::MultiGate { .. }, "start_index") => Some(Value::Int(-1)),
            (Self::Gate, "start_closed") => Some(Value::Bool(true)),
            _ => self
                .data_inputs()
                .iter()
                .find(|(pin, _)| *pin == key)
                .and_then(|(_, ty)| match ty {
                    ValueType::Int => Some(Value::Int(0)),
                    ValueType::Bool => Some(Value::Bool(false)),
                    ValueType::Str => Some(Value::Str(String::new())),
                    _ => None,
                }),
        }
    }

    pub(crate) fn stateful(&self) -> bool {
        matches!(
            self,
            Self::DoN | Self::DoOnce | Self::FlipFlop | Self::Gate | Self::MultiGate { .. }
        )
    }

    pub(crate) fn has_control_input(&self, key: &str) -> bool {
        match self {
            Self::DoN | Self::DoOnce | Self::MultiGate { .. } => key == "reset",
            Self::Gate => matches!(key, "open" | "close" | "toggle"),
            Self::ForLoopWithBreak => key == "break",
            _ => false,
        }
    }

    pub(crate) fn has_output(&self, key: &str) -> bool {
        match self {
            Self::SwitchOnInt { cases, has_default, .. } => {
                (*has_default && key == "default") || cases.iter().any(|role| role == key)
            }
            Self::SwitchOnString { cases, has_default, .. } => {
                (*has_default && key == "default") || cases.iter().any(|(role, _)| role == key)
            }
            Self::Sequence { outputs } | Self::MultiGate { outputs } => {
                outputs.iter().any(|role| role == key)
            }
            Self::DoOnce => key == "completed",
            Self::DoN | Self::Gate => key == "exit",
            Self::FlipFlop => matches!(key, "a" | "b"),
            Self::ForLoop | Self::ForLoopWithBreak | Self::WhileLoop => {
                matches!(key, "loop_body" | "completed")
            }
        }
    }
}

/// 每个实例、图、节点独立持有，实例销毁时由宿主一并释放。
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct FlowNodeState {
    pub(crate) count: i64,
    pub(crate) flag: Option<bool>,
    pub(crate) used: [u64; 4],
    pub(crate) cursor: usize,
    /// Timeline 当前播放时间（IEEE-754 位表示以保持 Eq）。
    pub(crate) timeline_time_bits: u64,
    /// Timeline 是否正在播放。
    pub(crate) timeline_playing: bool,
    /// Timeline 播放方向（true=Forward，false=Backward）。
    pub(crate) timeline_forward: bool,
    /// Timeline 播放代数，每次 Play/Reverse/Stop 递增以取消旧挂起续体。
    pub(crate) timeline_generation: u64,
}

impl FlowNodeState {
    pub(crate) fn timeline_time(&self) -> f64 {
        f64::from_bits(self.timeline_time_bits)
    }

    pub(crate) fn set_timeline_time(&mut self, time: f64) {
        let normalized = if time == 0.0 || !time.is_finite() {
            0.0
        } else {
            time
        };
        self.timeline_time_bits = normalized.to_bits();
    }
}
