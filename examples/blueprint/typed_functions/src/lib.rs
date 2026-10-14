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
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "settings", name = "Settings")]
pub struct Settings {
    #[blueprint(key = "scale", min = 0.0, max = 2.0)]
    pub scale: f32,
    #[blueprint(key = "caption")]
    pub caption: String,
    #[blueprint(key = "offset")]
    pub offset: Vector,
    #[blueprint(key = "accent")]
    pub accent: Color,
    #[blueprint(key = "mode")]
    pub mode: State,
}
pub const DEFAULT_SAMPLES: StaticAuthorValue = StaticAuthorValue::List {
    ty: "samples",
    items: &[StaticAuthorValue::Record {
        ty: "sample",
        fields: &[
            ("count", StaticAuthorValue::Integer(2)),
            ("gain", StaticAuthorValue::Number(0.1)),
            ("color", StaticAuthorValue::Color([0.2, -0., 1.5, 1.])),
            ("position", StaticAuthorValue::Vector([-0., 1.25, -2.])),
        ],
    }],
};
pub const DEFAULT_SETTINGS: StaticAuthorValue = StaticAuthorValue::Record {
    ty: "settings",
    fields: &[
        ("scale", StaticAuthorValue::Number(1.0)),
        ("caption", StaticAuthorValue::String("复合默认值")),
        ("offset", StaticAuthorValue::Vector([-0., 0.5, 0.])),
        ("accent", StaticAuthorValue::Color([0.25, -0., 1.5, 1.])),
        (
            "mode",
            StaticAuthorValue::TagEnum {
                ty: "state",
                variant: "ready",
            },
        ),
    ],
};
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
#[blueprint_function(id="author_demo",version="1.0.0",name="Compound author values",pure,call="task",deterministic,typed=true,
    inputs(samples(id="samples",default_value=DEFAULT_SAMPLES)),parameters(settings(id="settings",default_value=DEFAULT_SETTINGS)),
    outputs(result(id="result"),state(id="state"),maximum(id="maximum"),caption(id="caption")),
    errors(range(id="range",name="Range",description="Result exceeds the allowed gain range")))]
pub fn author_demo(
    samples: Samples,
    settings: Settings,
) -> NodeResult<(Samples, State, i64, String)> {
    let (mut samples, _, maximum) = transform(samples, settings.scale)?;
    for sample in &mut samples.0 {
        for i in 0..3 {
            sample.position.0[i] += settings.offset.0[i];
        }
        sample.color = Color(settings.accent.0);
    }
    Ok((samples, settings.mode, maximum, settings.caption))
}
blueprint_library! {id:"test.typed",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",name:"Typed data conformance",profile:"cell.typed.v1",guest:true,types:[Sample,Samples,State,Settings],functions:[transform,author_demo]}
