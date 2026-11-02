//! Actual external SDK declaration reused by PinShape command tests.

use cell_blueprint_function::*;
#[blueprint_function(
    id = "bounded",
    version = "1.0.0",
    name = "PinShape bounded task",
    category = "PinShape SDK",
    pure,
    call = "task",
    observations = true,
    deterministic,
    errors(range(id = "range", name = "Range", description = "Declared failure")),
    inputs(value(id = "value", default = 2.0)),
    outputs(result(id = "result"))
)]
fn bounded(ctx: OwnedTaskContext, value: f64) -> BlueprintTask<NodeResult<f64>> {
    ctx.finite_fold(1, value, |_, _, _| Ok(()), |value| Ok(value))
}
blueprint_library! {id:"org.qa.pinshape.dynamic",namespace:"96751325-0827-49a9-b9e6-b0880b0a1e45",version:"1.0.0",name:"PinShape SDK",functions:[bounded]}
pub fn registered() -> NativeLibrary {
    blueprint_library(
        "pinshape-sdk",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
