//! Value semantics shared by the legacy adapter and the resumable VM.
//! This module does not own a graph walker, debugger, frame stack or Host controller.
use crate::run_support::{
    MAX_RECORDS, MAX_VALUE_BYTES, RunBudget, ScreenMessage, check_value_size, checked_duration,
    value_bytes,
};
use crate::{Node, NodeKind, Value, ValueType};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct FrameValues {
    /// Stable PortId namespace; never overwritten by a display-name alias.
    pub inputs: HashMap<String, Value>,
    pub named_inputs: HashMap<String, Value>,
    pub outputs: HashMap<String, Value>,
    pub event_inbox: HashMap<String, Value>,
    pub async_inbox: HashMap<String, Value>,
    pub console_messages: Vec<String>,
    pub screen_messages: Vec<ScreenMessage>,
}
impl FrameValues {
    pub fn input(&self, name: &str) -> Option<&Value> {
        self.inputs
            .get(name)
            .or_else(|| self.named_inputs.get(name))
    }
}
pub(crate) trait ValueMachine {
    fn budget(&self) -> &RunBudget;
    fn read_input(&mut self, node: &Node, pin: &str) -> Result<Value, String>;
    fn input(&self, name: &str) -> Option<&Value>;
    fn take_event(&mut self, name: &str) -> Option<Value>;
    fn take_async(&mut self, name: &str) -> Option<Value>;
    fn set_output(&mut self, name: String, value: Value);
    fn console(&mut self, text: String);
    fn screen(&mut self, message: ScreenMessage);
}
struct ResolvedValues<'a> {
    values: &'a mut FrameValues,
    budget: &'a RunBudget,
    inputs: &'a HashMap<String, Value>,
}
impl ValueMachine for ResolvedValues<'_> {
    fn budget(&self) -> &RunBudget {
        self.budget
    }
    fn read_input(&mut self, node: &Node, pin: &str) -> Result<Value, String> {
        self.inputs
            .get(pin)
            .cloned()
            .ok_or_else(|| format!("resolved input missing {}.{pin}", node.id))
    }
    fn input(&self, name: &str) -> Option<&Value> {
        self.values.input(name)
    }
    fn take_event(&mut self, name: &str) -> Option<Value> {
        self.values.event_inbox.remove(name)
    }
    fn take_async(&mut self, name: &str) -> Option<Value> {
        self.values.async_inbox.remove(name)
    }
    fn set_output(&mut self, name: String, value: Value) {
        self.values.outputs.insert(name, value);
    }
    fn console(&mut self, text: String) {
        if self.values.console_messages.len() < MAX_RECORDS {
            self.values.console_messages.push(text);
        }
    }
    fn screen(&mut self, message: ScreenMessage) {
        push_screen_message(&mut self.values.screen_messages, message);
    }
}
pub(crate) fn push_screen_message(messages: &mut Vec<ScreenMessage>, message: ScreenMessage) {
    if let Some(key) = message.key.as_deref()
        && let Some(existing) = messages
            .iter_mut()
            .find(|existing| existing.key.as_deref() == Some(key))
    {
        *existing = message;
    } else if messages.len() < MAX_RECORDS {
        messages.push(message);
    }
}
pub(crate) fn compute_resolved(
    node: &Node,
    values: &mut FrameValues,
    budget: &RunBudget,
    inputs: &HashMap<String, Value>,
) -> Result<Value, String> {
    compute(
        node,
        &mut ResolvedValues {
            values,
            budget,
            inputs,
        },
    )
}
pub(crate) fn compute(node: &Node, machine: &mut dyn ValueMachine) -> Result<Value, String> {
    if matches!(
        node.kind,
        NodeKind::Add
            | NodeKind::Mul
            | NodeKind::Compare { .. }
            | NodeKind::Subtract
            | NodeKind::Divide
            | NodeKind::Equal
            | NodeKind::Less
    ) {
        compute_numeric(node, machine)
    } else {
        compute_other(node, machine)
    }
}
#[inline(never)]
fn compute_numeric(node: &Node, machine: &mut dyn ValueMachine) -> Result<Value, String> {
    match &node.kind {
        NodeKind::Add => {
            let lhs = machine.read_input(node, "lhs")?;
            let rhs = machine.read_input(node, "rhs")?;
            if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                a.checked_add(b)
                    .map(Value::Int)
                    .ok_or_else(|| "integer addition overflow".into())
            } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                Ok(Value::Float(a + b))
            } else {
                Err("Add expects numeric inputs".into())
            }
        }
        NodeKind::Mul => {
            let lhs = machine.read_input(node, "lhs")?;
            let rhs = machine.read_input(node, "rhs")?;
            if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                a.checked_mul(b)
                    .map(Value::Int)
                    .ok_or_else(|| "integer multiplication overflow".into())
            } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                Ok(Value::Float(a * b))
            } else {
                Err("Mul expects numeric inputs".into())
            }
        }
        NodeKind::Compare { mode } => {
            let lhs = machine.read_input(node, "lhs")?;
            let rhs = machine.read_input(node, "rhs")?;
            let order = match (&lhs, &rhs) {
                (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
                _ => match (lhs.as_f64(), rhs.as_f64()) {
                    (Some(a), Some(b)) if a.is_finite() && b.is_finite() => a.partial_cmp(&b),
                    _ => None,
                },
            };
            use blueprint_definition::CompareMode::*;
            let equality =
                order.map_or_else(|| lhs == rhs, |order| order == std::cmp::Ordering::Equal);
            let result = match mode {
                Equal => equality,
                NotEqual => !equality,
                Less => {
                    order.ok_or("Compare order expects finite compatible numbers")?
                        == std::cmp::Ordering::Less
                }
                LessEqual => {
                    order.ok_or("Compare order expects finite compatible numbers")?
                        != std::cmp::Ordering::Greater
                }
                Greater => {
                    order.ok_or("Compare order expects finite compatible numbers")?
                        == std::cmp::Ordering::Greater
                }
                GreaterEqual => {
                    order.ok_or("Compare order expects finite compatible numbers")?
                        != std::cmp::Ordering::Less
                }
            };
            Ok(Value::Bool(result))
        }
        NodeKind::Subtract | NodeKind::Divide | NodeKind::Equal | NodeKind::Less => {
            let lhs = machine.read_input(node, "lhs")?;
            let rhs = machine.read_input(node, "rhs")?;
            match node.kind {
                NodeKind::Equal => Ok(Value::Bool(lhs == rhs)),
                NodeKind::Less => Ok(Value::Bool(
                    lhs.as_f64().ok_or("Less expects numeric lhs")?
                        < rhs.as_f64().ok_or("Less expects numeric rhs")?,
                )),
                NodeKind::Subtract => {
                    if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        a.checked_sub(b)
                            .map(Value::Int)
                            .ok_or("integer subtraction overflow".into())
                    } else {
                        let value = lhs.as_f64().ok_or("Subtract expects numeric lhs")?
                            - rhs.as_f64().ok_or("Subtract expects numeric rhs")?;
                        if !value.is_finite() {
                            return Err("nonfinite subtraction".into());
                        }
                        Ok(Value::Float(value))
                    }
                }
                _ => {
                    let denominator = rhs.as_f64().ok_or("Divide expects numeric rhs")?;
                    if denominator == 0.0 {
                        return Err("division by zero".into());
                    }
                    let value = lhs.as_f64().ok_or("Divide expects numeric lhs")? / denominator;
                    if !value.is_finite() {
                        return Err("nonfinite division".into());
                    }
                    Ok(Value::Float(value))
                }
            }
        }
        _ => Err("node is not a numeric operation".into()),
    }
}

#[inline(never)]
fn compute_other(node: &Node, machine: &mut dyn ValueMachine) -> Result<Value, String> {
    match &node.kind {
        NodeKind::GetLocal { .. } | NodeKind::SetLocal { .. } => {
            Err("lexical locals require ProgramInvocation frames".into())
        }
        NodeKind::ArrayMake { .. }
        | NodeKind::ArrayGet { .. }
        | NodeKind::ArraySet { .. }
        | NodeKind::StructMake { .. }
        | NodeKind::StructGet { .. }
        | NodeKind::StructSet { .. }
        | NodeKind::EnumConst { .. }
        | NodeKind::EnumIs { .. }
        | NodeKind::ForEach { .. } => {
            Err("controlled collection operations require ProgramInvocation/type table".into())
        }

        NodeKind::FlowControl(_) | NodeKind::BeginPlay | NodeKind::Branch | NodeKind::Delay => Err(format!(
            "node {} requires execution-pin evaluation",
            node.id
        )),
        NodeKind::Input { name, .. } => machine
            .input(name)
            .cloned()
            .ok_or_else(|| format!("missing input {}", name)),
        NodeKind::Const { value } => Ok(value.clone()),
        NodeKind::Add
        | NodeKind::Mul
        | NodeKind::Compare { .. }
        | NodeKind::Subtract
        | NodeKind::Divide
        | NodeKind::Equal
        | NodeKind::Less => Err("numeric dispatch requires narrow helper".into()),
        NodeKind::Not => {
            let value = machine.read_input(node, "in")?;
            let Some(Value::Bool(value)) = value.cast_to(&ValueType::Bool) else {
                return Err("Not expects boolean".into());
            };
            Ok(Value::Bool(!value))
        }
        NodeKind::Cast { ty } => {
            let value = machine.read_input(node, "in")?;
            value
                .cast_to(ty)
                .ok_or_else(|| "conversion is incompatible".into())
        }
        NodeKind::GetVariable { .. }
        | NodeKind::SetVariable { .. }
        | NodeKind::SelfValue
        | NodeKind::OwnerValue
        | NodeKind::GetBinding { .. }
        | NodeKind::HostQuery { .. }
        | NodeKind::HostCommand { .. }
        | NodeKind::HostTask { .. }
        | NodeKind::LibraryFunction { .. }
        | NodeKind::LibraryTask { .. }
        | NodeKind::EmitEvent { .. }
        | NodeKind::WaitEvent { .. }
        | NodeKind::Yield
        | NodeKind::CallFunction { .. }
        | NodeKind::CallTask { .. }
        | NodeKind::PublicCall { .. }
        | NodeKind::GetPublicProperty { .. }
        | NodeKind::SubscribePublicSignal { .. }
        | NodeKind::Return { .. } => {
            Err("typed program node requires ProgramInvocation and Host".into())
        }
        NodeKind::Conditional => {
            let cond = machine.read_input(node, "condition")?;
            let cond_bool = cond
                .cast_to(&ValueType::Bool)
                .ok_or_else(|| format!("Conditional expects bool, got {:?}", cond.value_type()))?;
            let branch_pin = match cond_bool {
                Value::Bool(true) => "true",
                Value::Bool(false) => "false",
                _ => unreachable!(),
            };
            machine.read_input(node, branch_pin)
        }
        NodeKind::Event { name, .. } => machine
            .take_event(name)
            .ok_or_else(|| format!("event {} not available", name)),
        NodeKind::AsyncWait { key, .. } => machine
            .take_async(key)
            .ok_or_else(|| format!("async result {} not ready", key)),
        NodeKind::Loop | NodeKind::SubGraph { .. } => {
            Err("nested evaluation requires the owning controller".into())
        }
        NodeKind::Output { name, .. } => {
            let value = machine.read_input(node, "in")?;
            check_value_size(value_bytes(&value))?;
            machine
                .budget()
                .retain(value_bytes(&value).saturating_add(name.len()))?;
            machine.set_output(name.clone(), value.clone());
            Ok(value)
        }
        NodeKind::ConsoleLog { prefix } => {
            let value = machine.read_input(node, "in")?;
            check_value_size(
                value_bytes(&value).saturating_add(prefix.as_ref().map_or(0, String::len)),
            )?;
            let msg = match prefix {
                Some(prefix) => format!("{}{}", prefix, value.to_string_lossy()),
                None => value.to_string_lossy(),
            };
            machine.budget().retain(msg.len())?;
            machine.console(msg);
            Ok(value)
        }
        NodeKind::PrintString => {
            let value = machine.read_input(node, "in")?;
            check_value_size(value_bytes(&value))?;
            let message = value.to_string_lossy();
            let print_to_screen = machine
                .read_input(node, "print_to_screen")?
                .cast_to(&ValueType::Bool);
            let print_to_log = machine
                .read_input(node, "print_to_log")?
                .cast_to(&ValueType::Bool);
            let text_color = machine.read_input(node, "text_color")?;
            let duration = machine
                .read_input(node, "duration")?
                .as_f64()
                .ok_or_else(|| format!("Print String expects number on {}.duration", node.id))?;
            let key = machine.read_input(node, "key")?;
            let print_to_screen = matches!(print_to_screen, Some(Value::Bool(true)));
            let print_to_log = matches!(print_to_log, Some(Value::Bool(true)));
            let Value::Color(text_color) = text_color else {
                return Err(format!(
                    "Print String expects color on {}.text_color",
                    node.id
                ));
            };
            let key = match key {
                Value::Name(key) | Value::Str(key) if !key.is_empty() => Some(key),
                Value::Name(_) | Value::Str(_) => None,
                _ => return Err(format!("Print String expects name on {}.key", node.id)),
            };
            let duration = checked_duration(duration)?;
            machine.budget().retain(message.len().saturating_mul(2))?;
            if print_to_log {
                machine.console(message.clone());
            }
            if print_to_screen {
                machine.screen(ScreenMessage {
                    text: message,
                    color: text_color,
                    duration,
                    key,
                });
            }
            Ok(value)
        }
        NodeKind::FormatText { arguments } => {
            let template = machine.read_input(node, "format")?.to_string_lossy();
            check_value_size(template.len())?;
            let mut replacements = Vec::new();
            for index in 0..*arguments {
                machine.budget().step()?;
                replacements.push(
                    machine
                        .read_input(node, &format!("arg{index}"))?
                        .to_string_lossy(),
                );
            }
            Ok(Value::Str(format_text(&template, &replacements)?))
        }
        NodeKind::Timeline(_) => Err(format!(
            "node {} requires execution-pin evaluation",
            node.id
        )),
        NodeKind::MathExpression(expr) => {
            let mut inputs = Vec::with_capacity(expr.inputs().len());
            for input in expr.inputs() {
                let raw = machine.read_input(node, &input.name)?;
                let value = match input.data_type {
                    blueprint_definition::MathExprType::Number => raw
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .map(blueprint_definition::MathValue::Number)
                        .ok_or_else(|| {
                            format!("Math Expression 引脚 {} 需要有限数值", input.name)
                        })?,
                    blueprint_definition::MathExprType::Boolean => {
                        match raw.cast_to(&ValueType::Bool) {
                            Some(Value::Bool(b)) => blueprint_definition::MathValue::Boolean(b),
                            _ => {
                                return Err(format!(
                                    "Math Expression 引脚 {} 需要布尔值",
                                    input.name
                                ));
                            }
                        }
                    }
                    blueprint_definition::MathExprType::Vector => match raw {
                        Value::Vector(v) if v.iter().all(|c| c.is_finite()) => {
                            blueprint_definition::MathValue::Vector(v)
                        }
                        _ => {
                            return Err(format!(
                                "Math Expression 引脚 {} 需要有限向量",
                                input.name
                            ));
                        }
                    },
                };
                inputs.push(value);
            }
            let result = expr.eval_with_values(&inputs, || machine.budget().step())?;
            Ok(match result {
                blueprint_definition::MathValue::Number(v) => Value::Float(v),
                blueprint_definition::MathValue::Boolean(v) => Value::Bool(v),
                blueprint_definition::MathValue::Vector(v) => Value::Vector(v),
            })
        }
        NodeKind::Append => {
            let a = machine.read_input(node, "a")?.to_string_lossy();
            let b = machine.read_input(node, "b")?.to_string_lossy();
            check_value_size(a.len().saturating_add(b.len()))?;
            Ok(Value::Str(format!("{a}{b}")))
        }
    }
}

fn format_text(template: &str, replacements: &[String]) -> Result<String, String> {
    let mut result = String::new();
    let mut literal_start = 0;
    for (start, _) in template.match_indices('{') {
        if start < literal_start {
            continue;
        }
        let tail = &template[start + 1..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || (digits > 1 && tail.starts_with('0')) {
            continue;
        }
        let after_idx = &tail[digits..];
        let (precision, closing_offset) = if after_idx.starts_with('}') {
            (None, digits + 1)
        } else if let Some(spec_tail) = after_idx.strip_prefix(":.") {
            let p_digits = spec_tail.bytes().take_while(u8::is_ascii_digit).count();
            let after_p = &spec_tail[p_digits..];
            let (has_f, close_ch) = if let Some(rest) = after_p.strip_prefix('f') {
                (1, rest.as_bytes().first().copied())
            } else {
                (0, after_p.as_bytes().first().copied())
            };
            if p_digits == 0 || close_ch != Some(b'}') {
                continue;
            }
            let Ok(prec) = spec_tail[..p_digits].parse::<usize>() else {
                continue;
            };
            (Some(prec.min(12)), digits + 2 + p_digits + has_f + 1)
        } else {
            continue;
        };
        if let Some(replacement) = tail[..digits]
            .parse::<usize>()
            .ok()
            .and_then(|index| replacements.get(index))
        {
            append_format_text(&mut result, &template[literal_start..start])?;
            if let Some(prec) = precision {
                if let Ok(num) = replacement.trim().parse::<f64>() {
                    if num.is_finite() {
                        let factor = 10f64.powi(prec as i32);
                        let rounded = (num * factor).round() / factor;
                        let clean = if rounded == 0.0 { 0.0 } else { rounded };
                        let formatted = format!("{clean:.prec$}");
                        append_format_text(&mut result, &formatted)?;
                    } else {
                        append_format_text(&mut result, replacement)?;
                    }
                } else {
                    append_format_text(&mut result, replacement)?;
                }
            } else {
                append_format_text(&mut result, replacement)?;
            }
            literal_start = start + 1 + closing_offset;
        }
    }
    append_format_text(&mut result, &template[literal_start..])?;
    Ok(result)
}

fn append_format_text(result: &mut String, part: &str) -> Result<(), String> {
    let len = result.len().saturating_add(part.len());
    check_value_size(len)?;
    if len > result.capacity() {
        let capacity = len
            .max(result.capacity().saturating_mul(2))
            .min(MAX_VALUE_BYTES);
        result.reserve_exact(capacity - result.len());
    }
    result.push_str(part);
    Ok(())
}

#[cfg(test)]
mod format_text_tests {
    use super::format_text;

    #[test]
    fn format_text_precision_specifiers() {
        let args = ["3.1415926".to_owned(), "-0.0001".to_owned(), "abc".to_owned()];
        assert_eq!(format_text("val={0:.2}, z={1:.2f}, s={2:.2}", &args).unwrap(), "val=3.14, z=0.00, s=abc");
        assert_eq!(format_text("raw={0}, int={0:.0}", &args).unwrap(), "raw=3.1415926, int=3");
    }
}
