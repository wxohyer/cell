//! Real external public endpoint read/write Tasks. No target or authorization
//! enters guest memory; parent supplies only typed Number results/acknowledgement.
use cell_blueprint_function::{
    BlueprintTask, OwnedTaskContext, blueprint_function, blueprint_library,
};
#[blueprint_function(
    id = "read_seconds",
    version = "1.0.0",
    name = "读取动画秒数（外部Task）",
    impure,
    call = "task",
    host_context = "animator",
    capabilities("animator.get_phase"),
    outputs(seconds(id = "seconds"))
)]
pub fn read_seconds(ctx: OwnedTaskContext) -> BlueprintTask<f64> {
    ctx.animator_read()
}
#[blueprint_function(
    id = "seek_seconds",
    version = "1.0.0",
    name = "定位动画秒数（外部Task）",
    impure,
    call = "task",
    host_context = "animator",
    capabilities("animator.seek"),
    inputs(seconds(id = "seconds"))
)]
pub fn seek_seconds(ctx: OwnedTaskContext, seconds: f64) -> BlueprintTask<()> {
    ctx.animator_seek(seconds)
}
blueprint_library! {id:"org.cell.probe.animator_host",namespace:"bac86097-548c-4c17-8729-07649d97ec24",version:"1.0.0",guest:true,profile:"cell.host.animator.task.v1",functions:[read_seconds,seek_seconds]}
