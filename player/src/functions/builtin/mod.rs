//! Shared immutable Rust function registration. No author document writes.
pub mod mathematics;
pub mod plot_types;
pub mod polynomials;
use blueprint::{CompiledLibraryCall, LibraryCallError, LibraryCallErrorKind, NamedValues};
use cell_blueprint_function::*;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

pub mod diagnostic;
mod numeric;
pub mod scene_animator;
pub mod ui_public_property;
pub mod ui_value;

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
/// 在 a、b 之间按 t 插值。t 可以超出 0～1；非有限结果由函数边界拒绝。
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[blueprint_function(
    id = "clamp",
    version = "1.0.0",
    name = "限制范围",
    category = "数学/范围",
    pure,
    call = "function",
    deterministic,
    inputs(
        value(id = "value", default = 0.0),
        min(id = "min", default = 0.0),
        max(id = "max", default = 1.0)
    ),
    outputs(result(id = "result")),
    errors(invalid_range(
        id = "invalid_range",
        name = "范围无效",
        description = "最小值不得大于最大值"
    ))
)]
fn clamp(value: f64, min: f64, max: f64) -> NodeResult<f64> {
    if min > max {
        return Err(
            NodeError::business("org.cell.standard.invalid_range", "最小值不得大于最大值")
                .with_field("min"),
        );
    }
    Ok(value.max(min).min(max))
}

#[blueprint_function(
    id = "remap",
    version = "1.0.0",
    name = "映射范围",
    category = "数学/范围",
    pure,
    call = "function",
    deterministic,
    inputs(
        value(id = "value", default = 0.0),
        source_min(id = "source_min", default = 0.0),
        source_max(id = "source_max", default = 1.0),
        target_min(id = "target_min", default = 0.0),
        target_max(id = "target_max", default = 100.0)
    ),
    outputs(result(id = "result")),
    errors(degenerate_range(
        id = "degenerate_range",
        name = "源范围长度为零",
        description = "源范围两端必须不同"
    ))
)]
/// 线性映射，允许反向范围与超范围外推。
fn remap(
    value: f64,
    source_min: f64,
    source_max: f64,
    target_min: f64,
    target_max: f64,
) -> NodeResult<f64> {
    if source_min == source_max {
        return Err(NodeError::business(
            "org.cell.standard.degenerate_range",
            "源范围两端必须不同",
        )
        .with_field("source_max"));
    }
    Ok(target_min + (value - source_min) / (source_max - source_min) * (target_max - target_min))
}

#[blueprint_function(
    id = "string_length",
    version = "1.0.0",
    name = "字符串字符数",
    category = "文本",
    pure,
    call = "function",
    deterministic,
    inputs(text(id = "text", default = "", max_bytes = 4096)),
    outputs(count(id = "count"))
)]
/// 计算 Unicode scalar 字符数，不是字节数或视觉字形数。
fn string_length(text: String) -> i64 {
    text.chars().count() as i64
}

#[blueprint_function(
    id = "concat",
    version = "1.0.0",
    name = "拼接字符串",
    category = "文本",
    pure,
    call = "function",
    deterministic,
    inputs(
        left(id = "left", default = "", max_bytes = 4096),
        right(id = "right", default = "", max_bytes = 4096)
    ),
    parameters(separator(id = "separator", default = "", max_bytes = 256)),
    outputs(result(id = "result", max_bytes = 8448))
)]
fn concat(left: String, right: String, separator: String) -> String {
    left + &separator + &right
}

#[blueprint_function(
    id = "min_max",
    version = "1.0.0",
    name = "最小值与最大值",
    category = "数学/范围",
    pure,
    call = "function",
    deterministic,
    inputs(a(id = "a", default = 0.0), b(id = "b", default = 1.0)),
    outputs(min(id = "min"), max(id = "max"))
)]
/// 同一次计算提供两个输出。
fn min_max(a: f64, b: f64) -> (f64, f64) {
    (a.min(b), a.max(b))
}

blueprint_library! {
 id:"org.cell.standard",namespace:"672c256f-d7e3-4eb7-9934-b38aa063dd25",version:"1.0.0",
 name:"Cell 标准函数库",functions:[lerp,clamp,remap,string_length,concat,min_max],
}

pub fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-standard-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("built-in function contract must validate")
    })
}
pub fn catalog() -> &'static [cell_blueprint_function::LibraryCatalogEntry] {
    static CATALOG: OnceLock<Vec<cell_blueprint_function::LibraryCatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        [
            registered(),
            numeric::registered(),
            mathematics::registered(),
            polynomials::registered(),
            plot_types::registered(),
            diagnostic::registered(),
            ui_value::registered(),
            scene_animator::registered(),
            ui_public_property::registered(),
        ]
        .into_iter()
        .flat_map(|registered| {
            let library = Arc::new(registered.spec().clone());
            library
                .functions
                .iter()
                .map(|function| cell_blueprint_function::LibraryCatalogEntry {
                    package_source: None,
                    library: library.clone(),
                    reference: registered
                        .exact_ref(&function.id)
                        .expect("registered function reference"),
                })
                .collect::<Vec<_>>()
        })
        .collect()
    })
}
fn unavailable(message: &str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Unavailable,
        "cell.library.unavailable",
        message,
    )
}
fn registered_for(
    binding: &CompiledLibraryCall,
) -> Result<&'static NativeLibrary, LibraryCallError> {
    [
        registered(),
        numeric::registered(),
        mathematics::registered(),
        polynomials::registered(),
        plot_types::registered(),
        diagnostic::registered(),
        ui_value::registered(),
        scene_animator::registered(),
        ui_public_property::registered(),
    ]
    .into_iter()
    .find(|library| library.spec().identity() == binding.reference().identity.library)
    .ok_or_else(|| unavailable("function library identity has no registered code"))
}
pub fn authorize(
    frozen: &[cell_blueprint_function::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
) -> Result<(), LibraryCallError> {
    if binding.spec().host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
        return ui_public_property::authorize(frozen, binding);
    }
    if binding.is_task() {
        return diagnostic::authorize(frozen, binding);
    }
    if binding.spec().host_context.is_some() {
        return match binding.spec().host_context {
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::UiWidget,
            }) => ui_value::authorize(frozen, binding),
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            }) => scene_animator::authorize(frozen, binding),
            Some(HostContextSpec::UiPublicPropertyNumber) => {
                ui_public_property::authorize(frozen, binding)
            }
            None => unreachable!(),
        };
    }
    if binding.spec().effect != CallableEffect::Compute
        || binding.is_task()
        || !binding.spec().capabilities.is_empty()
    {
        return Err(unavailable(
            "production scalar library supports compute Function only",
        ));
    }
    let entry = frozen
        .iter()
        .find(|entry| &entry.reference == binding.reference())
        .ok_or_else(|| unavailable("function implementation is absent from frozen run"))?;
    if entry
        .library
        .functions
        .iter()
        .find(|f| f.id == binding.spec().id)
        != Some(binding.spec())
        || registered_for(binding)?
            .exact_ref(&binding.spec().id)
            .map_err(sdk_error)?
            != *binding.reference()
    {
        return Err(unavailable(
            "function contract or implementation does not match registered code",
        ));
    }
    Ok(())
}
pub fn invoke(
    frozen: &[cell_blueprint_function::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
    arguments: NamedValues,
) -> Result<NamedValues, LibraryCallError> {
    authorize(frozen, binding)?;
    if binding.reference().identity.library.id == blueprint::plot_protocol::LIBRARY_ID {
        return invoke_plot_types(binding, &arguments);
    }
    let mut inputs = BTreeMap::new();
    for (id, value) in arguments {
        let port = binding
            .inputs()
            .get(&id)
            .ok_or_else(|| unavailable("unknown input port"))?;
        inputs.insert(port.key.clone(), blueprint::scalar_from_value(value)?);
    }
    let mut parameters = BTreeMap::new();
    for parameter in &binding.spec().parameters {
        let id = derive_parameter_id(
            binding.reference().identity.library.namespace,
            &binding.spec().id,
            &parameter.key,
        )
        .map_err(|e| unavailable(&e.to_string()))?;
        parameters.insert(parameter.key.clone(), binding.scalar_parameter(&id)?);
    }
    let output = registered_for(binding)?
        .invoke_exact(
            binding.reference(),
            CallArguments { inputs, parameters },
            NativeCallContext::None,
            Default::default(),
        )
        .map_err(sdk_error)?
        .into_values();
    binding
        .outputs()
        .iter()
        .map(|(id, port)| {
            Ok((
                *id,
                blueprint::value_from_scalar(
                    output
                        .get(&port.key)
                        .ok_or_else(|| unavailable("registered output missing"))?
                        .clone(),
                ),
            ))
        })
        .collect()
}
/// Typed candidates cross the existing bounded projection codec and the actual
/// SDK typed adapter. The source is the frozen, code-owned Plot contract; the
/// VM still validates/adopts every returned value against its receiving table.
fn invoke_plot_types(
    binding: &CompiledLibraryCall,
    arguments: &NamedValues,
) -> Result<NamedValues, LibraryCallError> {
    let source = binding
        .type_source()
        .ok_or_else(|| unavailable("Plot typed source missing"))?;
    if source != &blueprint::plot_protocol::source() {
        return Err(unavailable(
            "Plot typed source differs from trusted contract",
        ));
    }
    static TABLE: OnceLock<blueprint::TypeTable> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        blueprint::compile_library_type_table(
            &blueprint::plot_protocol::source(),
            &plot_types::registered().spec().types,
        )
        .expect("trusted Plot library table")
    });
    let limits = blueprint::LibraryProjectionLimits {
        bytes: 1024 * 1024,
        nodes: 4096,
        depth: 16,
        string_bytes: 32768,
    };
    let (inputs, parameters) = binding.project_task_arguments(table, arguments, limits)?;
    let outputs = plot_types::registered()
        .invoke_typed_exact(
            binding.reference(),
            typed::CallArguments { inputs, parameters },
            typed::DataLimits {
                value_bytes: 1024 * 1024,
                total_bytes: 1024 * 1024,
                nodes: 4096,
                depth: 16,
                string_bytes: 32768,
                ..Default::default()
            },
        )
        .map_err(sdk_error)?
        .into_values();
    binding.project_outputs(table, &outputs, limits)
}
pub fn sdk_error(error: NodeError) -> LibraryCallError {
    let kind = match error.kind() {
        NodeErrorKind::Business => LibraryCallErrorKind::Business,
        NodeErrorKind::InvalidInput => LibraryCallErrorKind::Input,
        NodeErrorKind::InvalidOutput => LibraryCallErrorKind::Output,
        NodeErrorKind::BudgetExceeded => LibraryCallErrorKind::Budget,
        NodeErrorKind::PermissionDenied => LibraryCallErrorKind::Permission,
        NodeErrorKind::Cancelled => LibraryCallErrorKind::Cancelled,
        NodeErrorKind::UnsupportedCall | NodeErrorKind::ContextUnavailable => {
            LibraryCallErrorKind::Unavailable
        }
        _ => LibraryCallErrorKind::Protocol,
    };
    let mut mapped = LibraryCallError::new(kind, error.code(), error.message());
    mapped.field = error.field().map(str::to_owned);
    mapped
}

#[cfg(test)]
mod tests {
    use super::*;
    fn numeric_binding(id: &str) -> CompiledLibraryCall {
        let entry = catalog()
            .iter()
            .find(|entry| {
                entry.library.id == "org.cell.numeric" && entry.reference.identity.function_id == id
            })
            .unwrap();
        CompiledLibraryCall::new(
            entry.reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap()
    }
    #[test]
    fn numeric_functions_use_exact_registration_and_binary32_vm_boundary() {
        let binding = numeric_binding("round_f32");
        assert_eq!(binding.spec().inputs[0].value_type, ScalarType::Number32);
        assert_eq!(binding.spec().outputs[0].value_type, ScalarType::Number32);
        let input = *binding.inputs().keys().next().unwrap();
        let output = *binding.outputs().keys().next().unwrap();
        let arguments = NamedValues::from([(input, blueprint::Value::Float(0.3))]);
        let normalized = binding.validate_inputs(arguments.clone(), 1024).unwrap();
        assert_eq!(normalized[&input], blueprint::Value::Float(0.3f32 as f64));
        let values = invoke(catalog(), &binding, arguments).unwrap();
        assert_eq!(values[&output], blueprint::Value::Float(0.3f32 as f64));
        let oversized = NamedValues::from([(input, blueprint::Value::Float(f64::MAX))]);
        assert_eq!(
            invoke(catalog(), &binding, oversized).unwrap_err().kind,
            LibraryCallErrorKind::Input
        );
        let mut foreign = catalog().to_vec();
        foreign.retain(|entry| entry.library.id != "org.cell.numeric");
        assert_eq!(
            invoke(&foreign, &binding, Default::default())
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Unavailable
        );
    }
    #[test]
    fn numeric_functions_preserve_narrow_integer_bounds_without_truncation() {
        for (id, min, max) in [
            ("checked_i8", i8::MIN as i64, i8::MAX as i64),
            ("checked_i16", i16::MIN as i64, i16::MAX as i64),
            ("checked_i32", i32::MIN as i64, i32::MAX as i64),
            ("checked_u8", 0, u8::MAX as i64),
            ("checked_u16", 0, u16::MAX as i64),
            ("checked_u32", 0, u32::MAX as i64),
        ] {
            let binding = numeric_binding(id);
            let input = *binding.inputs().keys().next().unwrap();
            let output = *binding.outputs().keys().next().unwrap();
            assert_eq!(
                binding.spec().inputs[0].constraints,
                ScalarConstraints::Integer {
                    min: Some(min),
                    max: Some(max)
                }
            );
            assert_eq!(
                binding.spec().outputs[0].constraints,
                ScalarConstraints::Integer {
                    min: Some(min),
                    max: Some(max)
                }
            );
            for value in [min, max] {
                let result = invoke(
                    catalog(),
                    &binding,
                    NamedValues::from([(input, blueprint::Value::Int(value))]),
                )
                .unwrap();
                assert_eq!(result[&output], blueprint::Value::Int(value));
            }
            for value in [min - 1, max + 1] {
                let before = NamedValues::from([(input, blueprint::Value::Int(value))]);
                assert_eq!(
                    binding
                        .validate_inputs(before.clone(), 1024)
                        .unwrap_err()
                        .kind,
                    LibraryCallErrorKind::Input
                );
                assert_eq!(
                    invoke(catalog(), &binding, before).unwrap_err().kind,
                    LibraryCallErrorKind::Input
                );
            }
        }
    }
    fn run(id: &str, inputs: BTreeMap<String, ScalarValue>) -> NodeResult<OwnedOutputs> {
        registered().invoke_exact(
            &registered().exact_ref(id)?,
            CallArguments {
                inputs,
                parameters: Default::default(),
            },
            NativeCallContext::None,
            Default::default(),
        )
    }
    #[test]
    fn tagged_standard_functions_compute_actual_scalar_algorithms() {
        assert_eq!(
            catalog().len(),
            6 + numeric::registered().spec().functions.len()
                + mathematics::registered().spec().functions.len()
                + polynomials::registered().spec().functions.len()
                + plot_types::registered().spec().functions.len()
                + diagnostic::registered().spec().functions.len()
                + ui_value::registered().spec().functions.len()
                + scene_animator::registered().spec().functions.len()
                + ui_public_property::registered().spec().functions.len()
        );
        assert_eq!(
            run(
                "lerp",
                BTreeMap::from([
                    ("a".into(), ScalarValue::Number(10.0)),
                    ("b".into(), ScalarValue::Number(30.0)),
                    ("t".into(), ScalarValue::Number(0.25))
                ])
            )
            .unwrap()
            .values()["result"],
            ScalarValue::Number(15.0)
        );
        assert_eq!(
            run(
                "clamp",
                BTreeMap::from([("value".into(), ScalarValue::Number(4.0))])
            )
            .unwrap()
            .values()["result"],
            ScalarValue::Number(1.0)
        );
        assert_eq!(
            run(
                "remap",
                BTreeMap::from([("value".into(), ScalarValue::Number(0.25))])
            )
            .unwrap()
            .values()["result"],
            ScalarValue::Number(25.0)
        );
        assert_eq!(
            run(
                "string_length",
                BTreeMap::from([("text".into(), ScalarValue::String("你好🙂".into()))])
            )
            .unwrap()
            .values()["count"],
            ScalarValue::Integer(3)
        );
        assert_eq!(
            run(
                "concat",
                BTreeMap::from([
                    ("left".into(), ScalarValue::String("你好".into())),
                    ("right".into(), ScalarValue::String("Cell".into()))
                ])
            )
            .unwrap()
            .values()["result"],
            ScalarValue::String("你好Cell".into())
        );
        let separated = registered()
            .invoke_exact(
                &registered().exact_ref("concat").unwrap(),
                CallArguments {
                    inputs: BTreeMap::from([
                        ("left".into(), ScalarValue::String("你好".into())),
                        ("right".into(), ScalarValue::String("Cell".into())),
                    ]),
                    parameters: BTreeMap::from([(
                        "separator".into(),
                        ScalarValue::String(" · ".into()),
                    )]),
                },
                NativeCallContext::None,
                Default::default(),
            )
            .unwrap();
        assert_eq!(
            separated.values()["result"],
            ScalarValue::String("你好 · Cell".into())
        );
        let outputs = run(
            "min_max",
            BTreeMap::from([
                ("a".into(), ScalarValue::Number(5.0)),
                ("b".into(), ScalarValue::Number(-2.0)),
            ]),
        )
        .unwrap();
        assert_eq!(outputs.values()["min"], ScalarValue::Number(-2.0));
        assert_eq!(outputs.values()["max"], ScalarValue::Number(5.0));
    }
    #[test]
    fn standard_functions_report_declared_failure_and_exact_release() {
        let error = run(
            "remap",
            BTreeMap::from([("source_max".into(), ScalarValue::Number(0.0))]),
        )
        .unwrap_err();
        assert_eq!(error.code(), "org.cell.standard.degenerate_range");
        assert_eq!(error.field(), Some("source_max"));
        let mut reference = registered().exact_ref("lerp").unwrap();
        reference.identity.contract_digest = format!("sha256:{}", "0".repeat(64));
        assert!(
            registered()
                .invoke_exact(
                    &reference,
                    Default::default(),
                    NativeCallContext::None,
                    Default::default()
                )
                .is_err()
        );
    }
}
