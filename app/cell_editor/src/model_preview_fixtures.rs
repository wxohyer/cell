//! Real GLB fixtures shared by model UI, source-association and GPU acceptance.
pub(crate) use crate::three_d_acceptance::animated_fixture;
use serde_json::json;

pub(crate) fn skinned_fixture() -> Vec<u8> {
    let bytes = crate::three_d_acceptance::skinned_fixture();
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut source: serde_json::Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
    let mut bin = bytes[28 + n..].to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let time_offset = bin.len();
    bin.extend([0_f32, 1., 2.].into_iter().flat_map(f32::to_le_bytes));
    let position_offset = bin.len();
    bin.extend(
        [0_f32, 0., 0., 0., 1., 0., 0., 0., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    let views = source["bufferViews"].as_array_mut().unwrap();
    let time_view = views.len();
    views.push(json!({"buffer":0,"byteOffset":time_offset,"byteLength":12}));
    let position_view = views.len();
    views.push(json!({"buffer":0,"byteOffset":position_offset,"byteLength":36}));
    let accessors = source["accessors"].as_array_mut().unwrap();
    let time_accessor = accessors.len();
    accessors.push(json!({"bufferView":time_view,"componentType":5126,"count":3,"type":"SCALAR","min":[0],"max":[2]}));
    let position_accessor = accessors.len();
    accessors
        .push(json!({"bufferView":position_view,"componentType":5126,"count":3,"type":"VEC3"}));
    source["animations"] = json!([{"name":"Joint Bounce","samplers":[{"input":time_accessor,"output":position_accessor,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":1,"path":"translation"}}]}]);
    source["buffers"][0]["byteLength"] = json!(bin.len());
    let mut header = serde_json::to_vec(&source).unwrap();
    while !header.len().is_multiple_of(4) {
        header.push(b' ');
    }
    let mut result = Vec::new();
    result.extend(b"glTF");
    result.extend(2_u32.to_le_bytes());
    result.extend(((28 + header.len() + bin.len()) as u32).to_le_bytes());
    result.extend((header.len() as u32).to_le_bytes());
    result.extend(b"JSON");
    result.extend(header);
    result.extend((bin.len() as u32).to_le_bytes());
    result.extend(b"BIN\0");
    result.extend(bin);
    result
}
