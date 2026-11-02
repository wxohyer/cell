//! CC0-1.0: real SDK PinShape task, exported as a portable host-task guest.

use cell_blueprint_function::*;
#[blueprint_function(
    id = "bounded",
    version = "1.0.0",
    name = "PinShape bounded task",
    category = "PinShape SDK",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.host.progress"),
    deterministic,
    errors(range(id = "range", name = "Range", description = "Declared failure")),
    inputs(value(id = "value", default = 2.0)),
    outputs(result(id = "result"))
)]
fn bounded(ctx: OwnedTaskContext, value: f64) -> BlueprintTask<NodeResult<f64>> {
    ctx.finite_fold(1, value, |_, _, _| Ok(()), |value| Ok(value))
}
blueprint_library! {id:"org.qa.pinshape.dynamic",namespace:"96751325-0827-49a9-b9e6-b0880b0a1e45",version:"1.0.0",name:"PinShape SDK",guest:true,profile:"cell.host.task.v1",functions:[bounded]}
