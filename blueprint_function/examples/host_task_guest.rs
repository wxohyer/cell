//! Real cooperative Rust guest. Native oracle shares the arithmetic function,
//! while expected values bypass SDK Task scheduling and acknowledgement code.
use cell_blueprint_function::{
    BlueprintTask, OwnedTaskContext, blueprint_function, blueprint_library,
};
pub fn accumulate(sum: &mut i64, index: u64) {
    *sum += (index + 1) as i64;
}
pub fn direct_sum(iterations: i64) -> (i64, i64) {
    assert!((1..=4096).contains(&iterations));
    let mut sum = 0;
    for index in 0..iterations as u64 {
        accumulate(&mut sum, index)
    }
    (sum, iterations)
}
#[blueprint_function(
    id = "sum",
    version = "1.0.0",
    name = "受控进度求和",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.host.progress"),
    inputs(iterations(id = "iterations", min = 1, max = 4096)),
    outputs(sum(id = "sum"), iterations(id = "completed_iterations"))
)]
pub fn sum(ctx: OwnedTaskContext, iterations: i64) -> BlueprintTask<(i64, i64)> {
    ctx.finite_fold(
        iterations as u64,
        0i64,
        |_, state, index| {
            accumulate(state, index);
            Ok(())
        },
        move |sum| (sum, iterations),
    )
    .with_progress("sum")
}
blueprint_library! {id:"org.cell.probe.host_task",namespace:"0707ed55-f9e7-46a3-a1b5-8f0d4530746d",version:"1.0.0",guest:true,profile:"cell.host.task.v1",functions:[sum]}
