use std::collections::{HashMap, HashSet};

use crate::graph::{Graph, Node, NodeId, NodeKind};
use crate::value::Value;

/// Holds state for a single execution run.
#[derive(Clone, Debug, Default)]
pub struct ExecutionContext {
    pub inputs: HashMap<String, Value>,
    pub outputs: HashMap<String, Value>,
    pub cache: HashMap<(NodeId, String), Value>,
    pub call_stack: Vec<NodeId>,
    pub breakpoints: HashSet<NodeId>,
    pub debug_mode: bool,
}

/// Decision returned by a debugger when execution pauses at a node.
#[derive(Debug, PartialEq)]
pub enum DebugDecision {
    Continue,
    StepInto,
    StepOver,
    StepOut,
    Quit,
    PrintLocals,
}

#[derive(Debug, Clone)]
enum StepAction {
    PauseNext,
    Over(usize),
    Out(usize),
}

/// Debugger interface so different front-ends can control execution.
pub trait Debugger: Send + Sync {
    fn on_paused(&self, node_id: &NodeId, ctx: &ExecutionContext) -> DebugDecision;
    fn on_node_executed(&self, node_id: &NodeId, value: &Value);
}

/// Core interpreter capable of running a graph and honoring debugger requests.
pub struct Executor<'a> {
    graph: &'a Graph,
    debugger: Option<&'a dyn Debugger>,
    step_action: Option<StepAction>,
    pub want_quit: bool,
}

impl<'a> Executor<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        Self {
            graph,
            debugger: None,
            step_action: None,
            want_quit: false,
        }
    }

    pub fn with_debugger(mut self, dbg: &'a dyn Debugger) -> Self {
        self.debugger = Some(dbg);
        self
    }

    pub fn request_step_into(&mut self) {
        self.step_action = Some(StepAction::PauseNext);
    }

    pub fn request_step_over(&mut self, current_depth: usize) {
        self.step_action = Some(StepAction::Over(current_depth));
    }

    pub fn request_step_out(&mut self, current_depth: usize) {
        self.step_action = Some(StepAction::Out(current_depth));
    }

    pub fn eval_node(
        &mut self,
        node_id: &NodeId,
        ctx: &mut ExecutionContext,
    ) -> Result<Value, String> {
        let out_pin = self
            .graph
            .nodes
            .get(node_id)
            .and_then(|n| n.outputs.first().cloned())
            .unwrap_or_else(|| "out".into());
        if let Some(v) = ctx.cache.get(&(node_id.clone(), out_pin.clone())) {
            return Ok(v.clone());
        }

        let depth_before = ctx.call_stack.len();

        if ctx.debug_mode {
            let mut should_pause = false;
            if ctx.breakpoints.contains(node_id) {
                should_pause = true;
            } else if let Some(action) = &self.step_action {
                should_pause = match action {
                    StepAction::PauseNext => true,
                    StepAction::Over(target) => depth_before <= *target,
                    StepAction::Out(target) => depth_before < *target,
                };
            }
            if should_pause {
                if let Some(dbg) = self.debugger {
                    loop {
                        match dbg.on_paused(node_id, ctx) {
                            DebugDecision::Continue => {
                                self.step_action = None;
                                break;
                            }
                            DebugDecision::StepInto => {
                                self.step_action = Some(StepAction::PauseNext);
                                break;
                            }
                            DebugDecision::StepOver => {
                                self.step_action = Some(StepAction::Over(depth_before));
                                break;
                            }
                            DebugDecision::StepOut => {
                                self.step_action = Some(StepAction::Out(depth_before));
                                break;
                            }
                            DebugDecision::PrintLocals => continue,
                            DebugDecision::Quit => {
                                self.want_quit = true;
                                return Err("user quit".into());
                            }
                        }
                    }
                }
            }
        }

        ctx.call_stack.push(node_id.clone());

        let result = {
            let node = self
                .graph
                .nodes
                .get(node_id)
                .ok_or_else(|| format!("node not found: {}", node_id))?;
            match &node.kind {
                NodeKind::Input { name } => ctx
                    .inputs
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("missing input {}", name)),
                NodeKind::Const { value } => Ok(value.clone()),
                NodeKind::Add => {
                    let lhs = self.eval_pin_value(node, "lhs", ctx)?;
                    let rhs = self.eval_pin_value(node, "rhs", ctx)?;
                    if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        if lhs.as_i64().is_some() && rhs.as_i64().is_some() {
                            Ok(Value::Int((a as i64) + (b as i64)))
                        } else {
                            Ok(Value::Float(a + b))
                        }
                    } else {
                        Err("Add expects numeric inputs".into())
                    }
                }
                NodeKind::Mul => {
                    let lhs = self.eval_pin_value(node, "lhs", ctx)?;
                    let rhs = self.eval_pin_value(node, "rhs", ctx)?;
                    if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        if lhs.as_i64().is_some() && rhs.as_i64().is_some() {
                            Ok(Value::Int((a as i64) * (b as i64)))
                        } else {
                            Ok(Value::Float(a * b))
                        }
                    } else {
                        Err("Mul expects numeric inputs".into())
                    }
                }
                NodeKind::Output { name } => {
                    let v = self.eval_pin_value(node, "in", ctx)?;
                    ctx.outputs.insert(name.clone(), v.clone());
                    Ok(v)
                }
            }
        };

        ctx.call_stack.pop();

        if let Ok(ref val) = result {
            ctx.cache
                .insert((node_id.clone(), out_pin.clone()), val.clone());
            if let Some(dbg) = self.debugger {
                dbg.on_node_executed(node_id, val);
            }
        }

        result
    }

    fn eval_pin_value(
        &mut self,
        node: &Node,
        pin: &str,
        ctx: &mut ExecutionContext,
    ) -> Result<Value, String> {
        if let Some((from_node, _from_pin)) = node.inputs.get(pin) {
            self.eval_node(from_node, ctx)
        } else {
            Err(format!("pin '{}' not connected on node {}", pin, node.id))
        }
    }
}

/// Utility to build a demo graph: (a + b) -> result output.
pub fn build_sample_graph() -> Graph {
    let mut g = Graph::new();

    let mut n1 = Node::new("n1", NodeKind::Input { name: "a".into() });
    n1.label = Some("Input a".into());

    let mut n2 = Node::new("n2", NodeKind::Input { name: "b".into() });
    n2.label = Some("Input b".into());

    let mut n3 = Node::new("n3", NodeKind::Add);
    n3.label = Some("Add".into());

    let mut n4 = Node::new(
        "n4",
        NodeKind::Output {
            name: "result".into(),
        },
    );
    n4.label = Some("Output".into());

    g.add_node(n1);
    g.add_node(n2);
    g.add_node(n3);
    g.add_node(n4);

    g.connect("n1", "out", "n3", "lhs");
    g.connect("n2", "out", "n3", "rhs");
    g.connect("n3", "sum", "n4", "in");

    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_add_graph() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(3));
        ctx.inputs.insert("b".into(), Value::Int(7));
        ctx.debug_mode = false;

        let mut executor = Executor::new(&graph);
        let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(10));
        assert_eq!(ctx.outputs.get("result"), Some(&Value::Int(10)));
    }

    #[test]
    fn honors_breakpoints() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(2));
        ctx.inputs.insert("b".into(), Value::Int(5));
        ctx.debug_mode = true;
        ctx.breakpoints.insert("n3".into());

        struct BreakpointDebugger;
        impl Debugger for BreakpointDebugger {
            fn on_paused(&self, node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
                assert_eq!(node_id, "n3");
                DebugDecision::Continue
            }

            fn on_node_executed(&self, _node_id: &NodeId, _value: &Value) {}
        }

        let dbg = BreakpointDebugger;
        let mut executor = Executor::new(&graph).with_debugger(&dbg);
        let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(7));
        assert!(ctx.outputs.contains_key("result"));
    }

    #[test]
    fn supports_step_into() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(1));
        ctx.inputs.insert("b".into(), Value::Int(4));
        ctx.debug_mode = true;

        struct StepDebugger {
            steps: std::sync::Mutex<Vec<NodeId>>,
        }

        impl Debugger for StepDebugger {
            fn on_paused(&self, node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
                self.steps.lock().unwrap().push(node_id.clone());
                DebugDecision::StepInto
            }

            fn on_node_executed(&self, _node_id: &NodeId, _value: &Value) {}
        }

        let dbg = StepDebugger {
            steps: std::sync::Mutex::new(Vec::new()),
        };

        let mut executor = Executor::new(&graph).with_debugger(&dbg);
        executor.request_step_into();
        assert_eq!(
            executor.eval_node(&"n4".into(), &mut ctx).unwrap(),
            Value::Int(5)
        );
        let steps = dbg.steps.lock().unwrap();
        assert!(steps.contains(&"n4".into()));
        assert!(steps.contains(&"n1".into()));
        assert!(steps.contains(&"n2".into()));
        assert!(steps.contains(&"n3".into()));
    }
}
