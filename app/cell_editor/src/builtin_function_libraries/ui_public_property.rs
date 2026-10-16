//! Exact trusted UI public variable Number functions. The actual receiver remains
//! a Runtime Host pin and lease; the SDK receives only its bounded Number value.
use super::*;
use cell_blueprint_function::task::{BlueprintTask, OwnedTaskContext};

pub(crate) const READ: &str = "ui.public_property.read";
pub(crate) const WRITE: &str = "ui.public_property.write";

#[blueprint_function(
    id = "read_number",
    version = "1.0.0",
    name = "读取公开数值",
    category = "界面/公开属性",
    pure,
    call = "function",
    reads = "host",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.read"),
    outputs(value(id = "value"))
)]
fn read_number(context: &QueryContext<'_>) -> NodeResult<f64> {
    f64::from_value(&context.get_bound_value()?)
}

#[blueprint_function(
    id = "write_number",
    version = "1.0.0",
    name = "设置公开数值",
    category = "界面/公开属性",
    impure,
    call = "task",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.write"),
    inputs(value(id = "value", default = 0.0))
)]
fn write_number(context: OwnedTaskContext, value: f64) -> BlueprintTask<()> {
    context.public_number_write(value)
}

blueprint_library! {
    id: "org.cell.ui_public_property", namespace: "687ec3d2-3de6-4ea6-927f-0d2310deef29",
    version: "1.0.0", name: "Cell 公开属性", functions: [read_number, write_number],
}
pub(crate) fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-ui-public-property-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("trusted UI public Number library must validate")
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
        || binding.is_task() != (id == "write_number")
        || binding.public_context_import().is_none()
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
        "cell.library.public_number_identity",
        "UI public Number access requires the exact trusted frozen contract and import",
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

#[cfg(test)]
mod tests {
    use super::*;
    use cell_blueprint_function::task::{
        NativeTaskPoll, PublicNumberWriteFailure, TaskCancellation, TaskLimits,
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn exact_public_number_release_runs_real_task_factory_and_typed_ack() {
        let library = registered();
        let import = SystemIdGenerator.generate();
        for (id, kind, effect, epoch, capability) in [
            (
                "read_number",
                CallableKind::Function,
                CallableEffect::Query,
                QueryEpoch::HostEpoch,
                READ,
            ),
            (
                "write_number",
                CallableKind::Task,
                CallableEffect::Write,
                QueryEpoch::None,
                WRITE,
            ),
        ] {
            let reference = library.exact_ref(id).unwrap();
            let binding = CompiledLibraryCall::new_public_property(
                reference.clone(),
                library.spec(),
                &reference.identity.contract_digest,
                Default::default(),
                import,
            )
            .unwrap();
            assert_eq!(
                binding.spec().host_context,
                Some(HostContextSpec::UiPublicPropertyNumber)
            );
            assert_eq!(binding.spec().call_kind, kind);
            assert_eq!(binding.spec().effect, effect);
            assert_eq!(binding.spec().query_epoch, epoch);
            assert_eq!(binding.spec().capabilities, [capability]);
            assert!(authorize(catalog(), &binding).is_ok());
            assert!(super::super::ui_value::authorize(catalog(), &binding).is_err());
        }
        for accepted in [true, false] {
            let mut task = library
                .start_task_exact(
                    &library.exact_ref("write_number").unwrap(),
                    CallArguments {
                        inputs: [("value".into(), ScalarValue::Number(42.5))].into(),
                        parameters: Default::default(),
                    },
                    &[WRITE.to_owned()].into(),
                    TaskLimits::default(),
                    TaskCancellation::new(),
                )
                .unwrap();
            assert!(matches!(task.poll(1), NativeTaskPoll::Pending { .. }));
            assert_eq!(task.take_public_number_write_request(), Some(42.5));
            assert_eq!(task.take_public_number_write_request(), None);
            assert!(matches!(task.poll(1), NativeTaskPoll::Pending { .. }));
            if accepted {
                task.complete_public_number_write(Ok(())).unwrap();
            } else {
                assert_eq!(
                    task.reject_public_number_write(PublicNumberWriteFailure::PermissionDenied)
                        .unwrap_err()
                        .kind(),
                    NodeErrorKind::PermissionDenied
                );
            }
            match task.poll(1) {
                NativeTaskPoll::Ready { result, .. } if accepted => {
                    assert!(result.unwrap().values().is_empty())
                }
                NativeTaskPoll::Ready { result, .. } => {
                    assert_eq!(result.unwrap_err().kind(), NodeErrorKind::PermissionDenied)
                }
                _ => panic!("original SDK task did not complete"),
            }
        }
    }
}
