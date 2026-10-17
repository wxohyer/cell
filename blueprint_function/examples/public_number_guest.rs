//! Real external public endpoint read/write Tasks. No target or authorization
//! enters guest memory; parent supplies only typed Number results/acknowledgement.
use cell_blueprint_function::{
    BlueprintTask, OwnedTaskContext, blueprint_function, blueprint_library,
};
#[blueprint_function(
    id = "read_number",
    version = "1.0.0",
    name = "读取公开数值（外部Task）",
    impure,
    call = "task",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.read"),
    outputs(value(id = "value"))
)]
pub fn read_number(ctx: OwnedTaskContext) -> BlueprintTask<f64> {
    ctx.public_number_read()
}
#[blueprint_function(
    id = "write_number",
    version = "1.0.0",
    name = "写入公开数值（外部Task）",
    impure,
    call = "task",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.write"),
    inputs(value(id = "value"))
)]
pub fn write_number(ctx: OwnedTaskContext, value: f64) -> BlueprintTask<()> {
    ctx.public_number_write(value)
}
blueprint_library! {id:"org.cell.probe.public_number_host",namespace:"7b07e241-a4a5-4307-8439-f8b0b2cb42a5",version:"1.0.0",guest:true,profile:"cell.host.public_number.task.v1",functions:[read_number,write_number]}
