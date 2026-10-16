//! Exact trusted Scene Animator seconds functions. Actual object and current grants are
//! supplied only by the Runtime-authorized application adapter, never by pins.
use super::*;

pub(crate) const READ: &str = "animator.get_phase";
pub(crate) const WRITE: &str = "animator.seek";

#[blueprint_function(
    id = "read_seconds",
    version = "1.0.0",
    name = "读取动画秒数",
    category = "场景/动画",
    pure,
    call = "function",
    reads = "host",
    host_context = "animator",
    capabilities("animator.get_phase"),
    outputs(seconds(id = "seconds"))
)]
fn read_seconds(context: &QueryContext<'_>) -> NodeResult<f64> {
    f64::from_value(&context.get_bound_value()?)
}

#[blueprint_function(
    id = "seek_seconds",
    version = "1.0.0",
    name = "定位动画秒数",
    category = "场景/动画",
    impure,
    call = "function",
    reads = "host",
    host_context = "animator",
    capabilities("animator.seek"),
    inputs(seconds(id = "seconds", default = 0.0))
)]
fn seek_seconds(context: &mut EffectContext<'_>, seconds: f64) -> NodeResult<()> {
    context.set_bound_value(seconds.into_value()?)
}

blueprint_library! {
    id: "org.cell.scene_animator", namespace: "01a8f594-5302-448d-add9-91eff0badcdc",
    version: "1.0.0", name: "Cell 场景动画", functions: [read_seconds, seek_seconds],
}
pub(crate) fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-scene-animator-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("trusted bound Animator library must validate")
    })
}

pub(crate) fn authorize(
    frozen: &[blueprint_editor::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
) -> Result<(), LibraryCallError> {
    let library = registered();
    let id = binding.spec().id.as_str();
    let capability = match id {
        "read_seconds" => READ,
        "seek_seconds" => WRITE,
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
        "cell.library.animator_identity",
        "Animator access requires this exact trusted frozen contract and binding",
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
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn animator_release_freezes_exact_seconds_context_and_rejects_a_ui_contract() {
        let mut ids = SequenceIdGenerator::new(94_150_000);
        let target = ids.generate();
        for (id, effect, epoch, capability) in [
            (
                "read_seconds",
                CallableEffect::Query,
                QueryEpoch::HostEpoch,
                READ,
            ),
            (
                "seek_seconds",
                CallableEffect::Write,
                QueryEpoch::None,
                WRITE,
            ),
        ] {
            let library = registered();
            let reference = library.exact_ref(id).unwrap();
            let binding = CompiledLibraryCall::new_bound(
                reference.clone(),
                library.spec(),
                &reference.identity.contract_digest,
                Default::default(),
                target,
            )
            .unwrap();
            assert_eq!(binding.spec().effect, effect);
            assert_eq!(binding.spec().query_epoch, epoch);
            assert_eq!(
                binding.spec().host_context,
                Some(HostContextSpec::BoundObject {
                    object_kind: HostContextObjectKind::Animator,
                })
            );
            assert_eq!(binding.spec().capabilities, [capability]);
            assert!(authorize(catalog(), &binding).is_ok());
            assert!(super::super::ui_value::authorize(catalog(), &binding).is_err());
            let mut missing = catalog().to_vec();
            missing.retain(|entry| entry.library.id != "org.cell.scene_animator");
            assert!(authorize(&missing, &binding).is_err());
        }
    }
}
