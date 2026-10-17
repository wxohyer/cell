//! Run with `cargo run --locked -p cell_blueprint_function --example tagged_library`.
use cell_blueprint_function::*;
use std::collections::{BTreeMap, BTreeSet};

#[blueprint_function(
    id = "lerp",
    version = "1.0.0",
    name = "线性插值",
    category = "数学/插值",
    pure,
    call = "function",
    deterministic,
    inputs(
        a(id = "a", default = 0.0),
        b(id = "b", default = 1.0),
        t(id = "t", default = 0.5)
    ),
    outputs(result(id = "result"))
)]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[blueprint_function(
    id = "describe",
    version = "1.0.0",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value")),
    outputs(double(id = "double"), text(id = "text"))
)]
fn describe(value: f64) -> (f64, String) {
    (value * 2.0, format!("当前值：{value}"))
}

#[blueprint_function(
    id = "greet",
    version = "1.0.0",
    pure,
    call = "function",
    deterministic,
    inputs(name(id = "name", max_bytes = 64)),
    outputs(greeting(id = "greeting"))
)]
fn greet(name: String) -> String {
    format!("你好，{name}！")
}

#[blueprint_function(
    id = "read_bound",
    version = "1.0.0",
    pure,
    call = "function",
    reads = "host",
    capabilities("cell.bound_scalar.read"),
    outputs(value(id = "value"))
)]
fn read_bound(context: &QueryContext<'_>) -> NodeResult<f64> {
    f64::from_value(&context.get_bound_value()?)
}

#[blueprint_function(
    id = "set_bound",
    version = "1.0.0",
    impure,
    call = "function",
    reads = "host",
    capabilities("cell.bound_scalar.write"),
    inputs(value(id = "value"))
)]
fn set_bound(context: &mut EffectContext<'_>, value: f64) -> NodeResult<()> {
    context.set_bound_value(value.into_value()?)
}

#[blueprint_function(
    id = "positive",
    version = "1.0.0",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value")),
    outputs(result(id = "result")),
    errors(negative(
        id = "negative",
        name = "数值不能小于零",
        description = "请提供非负输入"
    ))
)]
fn positive(value: f64) -> NodeResult<f64> {
    if value < 0.0 {
        Err(
            NodeError::business("org.example.sdk_demo.negative", "输入不能为负数")
                .with_field("value"),
        )
    } else {
        Ok(value)
    }
}

struct ExampleTarget {
    value: f64,
    epoch: u64,
    writes: usize,
}
impl BoundScalarQuery for ExampleTarget {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        self.value.into_value()
    }
    fn state_epoch(&self) -> u64 {
        self.epoch
    }
}
impl BoundScalarEffect for ExampleTarget {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        self.value = f64::from_value(&value)?;
        self.epoch += 1;
        self.writes += 1;
        Ok(())
    }
}

blueprint_library! {
    id:"org.example.sdk_demo",
    namespace:"993570bb-8375-4d09-91d9-6af6418c9ed5",
    version:"1.0.0",
    name:"Rust 函数 SDK 示例",
    functions:[lerp,describe,greet,read_bound,set_bound,positive],
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let library = blueprint_library(
        "sdk-demo-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )?;
    let arguments = CallArguments {
        inputs: BTreeMap::from([
            ("a".into(), ScalarValue::Number(10.0)),
            ("b".into(), ScalarValue::Number(30.0)),
            ("t".into(), ScalarValue::Number(0.25)),
        ]),
        parameters: BTreeMap::new(),
    };
    let result = library.invoke_exact(
        &library.exact_ref("lerp")?,
        arguments,
        NativeCallContext::None,
        Default::default(),
    )?;
    assert_eq!(
        result.values()["result"],
        ScalarValue::Number(lerp(10.0, 30.0, 0.25))
    );
    println!("direct Rust: {}", lerp(10.0, 30.0, 0.25));
    println!(
        "registered lerp: {}",
        serde_json::to_string(result.values())?
    );
    let arguments = CallArguments {
        inputs: BTreeMap::from([("value".into(), ScalarValue::Number(15.0))]),
        parameters: BTreeMap::new(),
    };
    let result = library.invoke_exact(
        &library.exact_ref("describe")?,
        arguments,
        NativeCallContext::None,
        Default::default(),
    )?;
    println!(
        "registered tuple: {}",
        serde_json::to_string(result.values())?
    );
    println!(
        "frozen contract: {}",
        library.exact_ref("lerp")?.identity.contract_digest
    );
    let result = library.invoke_exact(
        &library.exact_ref("greet")?,
        CallArguments {
            inputs: [("name".into(), ScalarValue::String("蓝图开发者".into()))].into(),
            ..Default::default()
        },
        NativeCallContext::None,
        Default::default(),
    )?;
    assert_eq!(
        result.values()["greeting"],
        ScalarValue::String("你好，蓝图开发者！".into())
    );
    println!(
        "registered Chinese input: {}",
        serde_json::to_string(result.values())?
    );

    let mut target = ExampleTarget {
        value: 2.0,
        epoch: 1,
        writes: 0,
    };
    let grants: BTreeSet<_> = [
        "cell.bound_scalar.read".into(),
        "cell.bound_scalar.write".into(),
    ]
    .into();
    library.invoke_exact(
        &library.exact_ref("set_bound")?,
        CallArguments {
            inputs: [("value".into(), ScalarValue::Number(42.0))].into(),
            ..Default::default()
        },
        NativeCallContext::Effect {
            host: &mut target,
            capabilities: &grants,
        },
        Default::default(),
    )?;
    let result = library.invoke_exact(
        &library.exact_ref("read_bound")?,
        CallArguments::default(),
        NativeCallContext::Query {
            host: &target,
            capabilities: &grants,
        },
        Default::default(),
    )?;
    assert_eq!(target.writes, 1);
    assert_eq!(target.epoch, 2);
    assert_eq!(result.values()["value"], ScalarValue::Number(42.0));
    println!(
        "bound query/effect: value={}, writes={}, epoch={}",
        target.value, target.writes, target.epoch
    );

    let error = library
        .invoke_exact(
            &library.exact_ref("positive")?,
            CallArguments {
                inputs: [("value".into(), ScalarValue::Number(-1.0))].into(),
                ..Default::default()
            },
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    println!("declared failure: {}", serde_json::to_string(&error)?);
    Ok(())
}
