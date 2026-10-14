//! Real same-module typed guest for Native/Web conformance.
use cell_blueprint_function::{typed::*, *};
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "sample", name = "Sample")]
pub struct Sample {
    #[blueprint(key = "count", min = 1)]
    pub count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    pub gain: f32,
    #[blueprint(key = "color")]
    pub color: Color,
    #[blueprint(key = "position")]
    pub position: Vector,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "samples", name = "Samples", max_items = 16)]
pub struct Samples(pub Vec<Sample>);
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(tag_enum, key = "state", name = "State")]
pub enum State {
    #[blueprint(key = "ready")]
    Ready,
    #[blueprint(key = "done")]
    Done,
}
#[blueprint_function(
    id = "transform",
    version = "1.0.0",
    name = "Transform samples",
    pure,
    call = "task",
    deterministic,
    typed = true,
    inputs(samples(id = "samples")),
    parameters(scale(id = "scale", default = 1.0, min = 0.0, max = 2.0)),
    outputs(result(id = "result"), state(id = "state"), maximum(id = "maximum")),
    errors(range(
        id = "range",
        name = "Range",
        description = "Result exceeds the allowed gain range"
    ))
)]
pub fn transform(mut samples: Samples, scale: f32) -> NodeResult<(Samples, State, i64)> {
    for sample in &mut samples.0 {
        let gain = sample.gain * scale;
        if !gain.is_finite() || gain > 2.0 {
            return Err(NodeError::business(
                "test.typed.range",
                "gain result exceeds range",
            ));
        }
        sample.gain = gain;
    }
    Ok((samples, State::Done, i64::MAX))
}
blueprint_library! {id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",name:"Typed data conformance",profile:"cell.typed.v1",guest:true,types:[Sample,Samples,State],functions:[transform]}
