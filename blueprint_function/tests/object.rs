#[path = "../../examples/blueprint/object/engine.rs"]
mod guest;
use cell_blueprint_function::{node_v2::*, object::*};
use guest::{CELL_NODE_V2_ENTRIES, Engine};

fn call(index: usize, args: &[FrameValue]) -> NodeCallOutcome {
    let limits = FrameLimits::default();
    let bytes =
        (CELL_NODE_V2_ENTRIES[index].invoke)(&encode_request_frame(args, limits).unwrap()).unwrap();
    decode_response_frame(&bytes, limits).unwrap()
}

#[test]
fn derive_links_only_marked_methods_and_commits_events_on_success() {
    let api = Engine::api().unwrap();
    assert_eq!(api.methods.len(), 2);
    assert_eq!(api.methods[0].receiver, Receiver::Write);
    assert_eq!(api.methods[1].receiver, Receiver::Read);
    assert_eq!(
        api.nodes().unwrap(),
        CELL_NODE_V2_ENTRIES
            .iter()
            .map(|e| (e.contract)())
            .collect::<Vec<_>>()
    );
    let NodeCallOutcome::Ok(initial) = call(0, &[FrameValue::Float(710.), FrameValue::Int(0)])
    else {
        panic!()
    };
    let NodeCallOutcome::Ok(response) = call(1, &[initial[0].clone(), FrameValue::Float(20.)])
    else {
        panic!()
    };
    assert_eq!(
        Engine::from_frame_value(response[0].clone())
            .unwrap()
            .internal(),
        1
    );
    assert_eq!(response[1], FrameValue::Array(vec![FrameValue::Int(0)]));
    assert_eq!(
        call(2, &response[..1]),
        NodeCallOutcome::Ok(vec![FrameValue::Float(10.)])
    );
    assert!(matches!(
        call(1, &[initial[0].clone(), FrameValue::Float(-1.)]),
        NodeCallOutcome::BusinessError(_)
    ));
    let foreign: ObjectApi = serde_json::from_str(include_str!(
        "../../examples/blueprint/object/engine.api.json"
    ))
    .unwrap();
    assert_eq!(api, foreign);
}
