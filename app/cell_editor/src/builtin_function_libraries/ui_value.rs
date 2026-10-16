//! Exact trusted UI number functions. Actual object and current grants are
//! supplied only by the Runtime-authorized application adapter, never by pins.
use super::*;

pub(crate) const READ: &str = "ui.get_value";
pub(crate) const WRITE: &str = "ui.set_value";

#[blueprint_function(
    id = "read_number",
    version = "1.0.0",
    name = "读取控件数值",
    category = "界面/数值",
    pure,
    call = "function",
    reads = "host",
    host_context = "ui_widget",
    capabilities("ui.get_value"),
    outputs(value(id = "value"))
)]
fn read_number(context: &QueryContext<'_>) -> NodeResult<f64> {
    f64::from_value(&context.get_bound_value()?)
}

#[blueprint_function(
    id = "write_number",
    version = "1.0.0",
    name = "设置控件数值",
    category = "界面/数值",
    impure,
    call = "function",
    reads = "host",
    host_context = "ui_widget",
    capabilities("ui.set_value"),
    inputs(value(id = "value", default = 0.0))
)]
fn write_number(context: &mut EffectContext<'_>, value: f64) -> NodeResult<()> {
    context.set_bound_value(value.into_value()?)
}

blueprint_library! {
    id: "org.cell.ui_value", namespace: "028c07fe-e352-4d33-aa69-beeefa0bf613",
    version: "1.0.0", name: "Cell 控件数值", functions: [read_number, write_number],
}
pub(crate) fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-ui-value-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("trusted bound UI library must validate")
    })
}

pub(crate) fn authorize(
    frozen: &[blueprint_editor::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
) -> Result<(), LibraryCallError> {
    let library = registered();
    let id = binding.spec().id.as_str();
    let capability = match id {
        "read_number" => READ,
        "write_number" => WRITE,
        _ => return Err(denied()),
    };
    let expected = library.exact_ref(id).map_err(sdk_error)?;
    if binding.reference() != &expected
        || library
            .spec()
            .functions
            .iter()
            .find(|function| function.id == id)
            != Some(binding.spec())
        || binding.is_task()
        || binding.context_target().is_none()
        || binding.spec().capabilities != [capability]
        || !frozen.iter().any(|entry| {
            entry.package_source.is_none()
                && entry.reference == expected
                && entry.library.as_ref() == library.spec()
        })
    {
        return Err(denied());
    }
    Ok(())
}
fn denied() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Permission,
        "cell.library.ui_identity",
        "UI object access requires this exact trusted frozen contract and binding",
    )
}

pub(crate) fn invoke(
    frozen: &[blueprint_editor::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
    arguments: NamedValues,
    context: NativeCallContext<'_>,
) -> Result<NamedValues, LibraryCallError> {
    authorize(frozen, binding)?;
    let inputs = arguments
        .into_iter()
        .map(|(id, value)| {
            let port = binding.inputs().get(&id).ok_or_else(denied)?;
            Ok((port.key.clone(), blueprint::scalar_from_value(value)?))
        })
        .collect::<Result<BTreeMap<_, _>, LibraryCallError>>()?;
    // This release declares no properties; reject rather than invent defaults.
    if !binding.spec().parameters.is_empty() {
        return Err(denied());
    }
    let outputs = registered()
        .invoke_exact(
            binding.reference(),
            CallArguments {
                inputs,
                parameters: BTreeMap::new(),
            },
            context,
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
                blueprint::value_from_scalar(outputs.get(&port.key).ok_or_else(denied)?.clone()),
            ))
        })
        .collect()
}
