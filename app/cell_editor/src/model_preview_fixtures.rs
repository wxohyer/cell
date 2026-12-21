//! Real GLB fixtures shared by model UI and source-association tests.
#[allow(dead_code)]
mod mechanical_reference;
use serde_json::Value;
use serde_json::json;

pub(crate) fn skinned_fixture() -> Vec<u8> {
    let bytes = base_skinned_fixture();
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

pub(crate) fn animated_fixture() -> Vec<u8> {
    let (mut source, mut bin) = import_fixture();
    source["nodes"] = json!([
        {"name":"Four-Stroke Fixture", "children":[1,2,3,4,5]},
        {"name":"piston", "mesh":0}, {"name":"connecting_rod", "mesh":0},
        {"name":"crankshaft", "mesh":0}, {"name":"intake_valve", "mesh":0}, {"name":"exhaust_valve", "mesh":0}
    ]);
    let clip = mechanical_reference::FourStrokeMechanism {
        crank_radius: 0.95,
        connecting_rod: 3.4,
        crank_center_z: 0.8,
        phase_offset_degrees: 53.,
    }
    .teaching_clip(7.)
    .unwrap();
    let png = include_bytes!("../fixtures/import-checker.png");
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let image_offset = bin.len();
    bin.extend_from_slice(png);
    let image_view_index = source["bufferViews"].as_array().unwrap().len();
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":image_offset,"byteLength":png.len()}));
    source["images"] = json!([{ "bufferView": image_view_index, "mimeType": "image/png" }]);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let time_offset = bin.len();
    let times = match &clip.tracks[0].translation {
        Some(channel) => channel.times.clone(),
        None => unreachable!(),
    };
    bin.extend(times.iter().flat_map(|value| (*value as f32).to_le_bytes()));
    let mut views = vec![];
    let mut accessors = vec![];
    let time_view_index = image_view_index + 1;
    views.push(json!({"buffer":0,"byteOffset":time_offset,"byteLength":times.len()*4}));
    accessors.push(json!({"bufferView":time_view_index,"componentType":5126,"count":times.len(),"type":"SCALAR","min":[0],"max":[7]}));
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for (track_index, track) in clip.tracks.iter().enumerate() {
        let channel = track
            .translation
            .as_ref()
            .or(track.rotation.as_ref())
            .unwrap();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend(
            channel
                .values
                .iter()
                .map(|value| *value as f32)
                .flat_map(f32::to_le_bytes),
        );
        let view_index = time_view_index + 1 + track_index;
        let accessor_index = 6 + track_index;
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":channel.values.len()*4}));
        accessors.push(json!({"bufferView":view_index,"componentType":5126,"count":times.len(),"type":if channel.components == 4 {"VEC4"} else {"VEC3"}}));
        samplers.push(json!({"input":5,"output":accessor_index,"interpolation":"LINEAR"}));
        channels.push(json!({"sampler":track_index,"target":{"node":track_index+1,"path":if track.rotation.is_some() {"rotation"} else {"translation"}}}));
    }
    let mut base_views = source["bufferViews"].as_array().unwrap().clone();
    base_views.extend(views);
    source["bufferViews"] = Value::Array(base_views);
    let mut base_accessors = source["accessors"].as_array().unwrap().clone();
    base_accessors.extend(accessors);
    source["accessors"] = Value::Array(base_accessors);
    source["animations"] =
        json!([{"name":"Four-Stroke 720°","samplers":samplers,"channels":channels}]);
    source["buffers"][0]["byteLength"] = json!(bin.len());
    encode_glb(&source, &bin)
}

fn base_skinned_fixture() -> Vec<u8> {
    let (mut source, mut bin) = import_fixture();
    source["nodes"] = json!([{"name":"RiggedSimple","mesh":0,"skin":0},{"name":"Joint"}]);
    source["scenes"][0]["nodes"] = json!([0, 1]);
    source["skins"] = json!([{ "name": "Simple Skin", "joints": [1] }]);
    let png = include_bytes!("../fixtures/import-checker.png");
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let image_offset = bin.len();
    bin.extend_from_slice(png);
    let image_view = source["bufferViews"].as_array().unwrap().len();
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":image_offset,"byteLength":png.len()}));
    source["images"] = json!([{ "bufferView": image_view, "mimeType": "image/png" }]);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let joints_offset = bin.len();
    for _ in 0..24 {
        bin.extend([0_u16, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes));
    }
    let weights_offset = bin.len();
    for _ in 0..24 {
        bin.extend([1_f32, 0., 0., 0.].into_iter().flat_map(f32::to_le_bytes));
    }
    let joints_view = image_view + 1;
    let weights_view = image_view + 2;
    let mut views = source["bufferViews"].as_array().unwrap().clone();
    views.push(json!({"buffer":0,"byteOffset":joints_offset,"byteLength":192,"target":34962}));
    views.push(json!({"buffer":0,"byteOffset":weights_offset,"byteLength":384,"target":34962}));
    source["bufferViews"] = Value::Array(views);
    let mut accessors = source["accessors"].as_array().unwrap().clone();
    let joints_accessor = accessors.len();
    accessors.push(json!({"bufferView":joints_view,"componentType":5123,"count":24,"type":"VEC4"}));
    let weights_accessor = accessors.len();
    accessors.push(json!({"bufferView":weights_view,"componentType":5126,"count":24,"type":"VEC4","min":[0,0,0,0],"max":[1,0,0,0]}));
    source["accessors"] = Value::Array(accessors);
    for primitive in source["meshes"][0]["primitives"].as_array_mut().unwrap() {
        primitive["attributes"]["JOINTS_0"] = json!(joints_accessor);
        primitive["attributes"]["WEIGHTS_0"] = json!(weights_accessor);
    }
    source["buffers"][0]["byteLength"] = json!(bin.len());
    encode_glb(&source, &bin)
}

fn import_fixture() -> (Value, Vec<u8>) {
    let bytes = include_bytes!("../fixtures/two-material-cube.glb");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut source: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let mut bin = bytes[28 + json_len..].to_vec();
    let offset = bin.len();
    for _ in 0..6 {
        for uv in [[0_f32, 0.], [1., 0.], [1., 1.], [0., 1.]] {
            for f in uv {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":offset,"byteLength":192,"target":34962}));
    source["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView":4,"componentType":5126,"count":24,"type":"VEC2"}));
    for primitive in source["meshes"][0]["primitives"].as_array_mut().unwrap() {
        primitive["attributes"]["TEXCOORD_0"] = json!(4);
    }
    source["textures"] = json!([{ "source": 0, "sampler": 0 }]);
    source["samplers"] =
        json!([{ "magFilter": 9728, "minFilter": 9728, "wrapS": 10497, "wrapT": 10497 }]);
    for material in source["materials"].as_array_mut().unwrap() {
        material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":0});
    }
    source["nodes"] = json!([
        {"name":"Named Assembly", "children":[1,2]},
        {"name":"Cube A", "mesh":0, "translation":[-1.2,0,0]},
        {"name":"Cube B", "mesh":0, "translation":[1.2,0,0]}
    ]);
    source["buffers"][0]["byteLength"] = json!(bin.len());
    (source, bin)
}

fn encode_glb(source: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(source).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let padded = (bin.len() + 3) & !3;
    let mut bytes = b"glTF".to_vec();
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&((28 + json.len() + padded) as u32).to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0x4e4f534a_u32.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&(padded as u32).to_le_bytes());
    bytes.extend_from_slice(&0x004e4942_u32.to_le_bytes());
    bytes.extend_from_slice(bin);
    bytes.resize(28 + json.len() + padded, 0);
    bytes
}
