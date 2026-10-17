//! Static, independently specified smoke fixtures, not an algorithm throughput benchmark.
//! Does not compile or instantiate WASM. Uses the existing adversarial-vector assembler.
#[allow(dead_code)]
#[path = "../tests/support/buffer_faults.rs"]
mod buffer_faults;
#[allow(dead_code)]
#[path = "../tests/support/native_faults.rs"]
mod faults;
use cell_blueprint_function::{CallArguments, buffer, typed, wire};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection, ValidatedModule,
    pack::pack_library,
    package::{PackageFile, write_zip},
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: instance_baseline_fixtures NEW_DIRECTORY")?,
    );
    fs::create_dir(&root)?;
    let scalar = Arc::new(ValidatedModule::validate(
        faults::build(faults::Fault::FreshState).into(),
    )?);
    let mut section = scalar.section().clone();
    section.profile = "cell.typed.v1".into();
    let canonical = section.canonical_bytes()?;
    let mut rewritten = wasm_encoder::Module::new();
    for payload in wasmparser::Parser::new(0).parse_all(scalar.bytes().as_ref()) {
        let payload = payload?;
        if let Some((id, range)) = payload.as_section() {
            if let wasmparser::Payload::CustomSection(c) = &payload {
                if c.name() == "cell.blueprint.functions.v1" {
                    rewritten.section(&wasm_encoder::CustomSection {
                        name: c.name().into(),
                        data: canonical.clone().into(),
                    });
                    continue;
                }
            }
            let start = usize::try_from(range.start)?;
            let end = usize::try_from(range.end)?;
            let data = scalar
                .bytes()
                .get(start..end)
                .ok_or("section range is outside the original module")?;
            rewritten.section(&wasm_encoder::RawSection { id, data });
        }
    }
    let typed = Arc::new(ValidatedModule::validate(rewritten.finish().into())?);
    for (name, module) in [
        ("scalar", scalar),
        ("typed", typed),
        ("buffer", buffer_faults::module("bytes_ok")),
    ] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        let spec = &module.section().library.functions[0];
        let (request, inputs, outputs, expected) = match name {
            "scalar" => (
                wire::encode_request(spec, &CallArguments::default(), Default::default())?,
                vec![],
                vec![],
                br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":1}}}"#.to_vec(),
            ),
            "typed" => (
                typed::wire::encode_request(
                    &module.section().library,
                    spec,
                    Default::default(),
                    Default::default(),
                )?,
                vec![],
                vec![],
                br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":1}}}"#.to_vec(),
            ),
            _ => {
                let host = buffer::HostCall::prepare(
                    spec,
                    buffer::CallArguments {
                        inputs: BTreeMap::from([(
                            "input".into(),
                            buffer::InputValue::Bytes(vec![7; 3]),
                        )]),
                        parameters: Default::default(),
                    },
                    Default::default(),
                )?;
                fs::write(dir.join("input.bin"), [7u8; 3])?;
                fs::write(dir.join("expected.bin"), b"abc")?;
                (String::from_utf8(host.control().to_vec())?.replace("\"slot\":1","\"slot\":7").into_bytes(),vec![json!({"slot":7,"path":"input.bin"})],vec![json!({"slot":1,"path":"expected.bin"})],br#"{"wire_version":1,"outputs":{"result":{"kind":"bytes","slot":1,"length":3}}}"#.to_vec())
            }
        };
        let package = pack_library(
            vec![PackageFile::new("code/probe.wasm", module.bytes().clone())],
            PackageFile::new(
                "license.txt",
                b"Cell E1 smoke fixture, repository license applies.\n".to_vec(),
            ),
            vec![],
        )?;
        fs::write(dir.join("probe.cellfn"), write_zip(&package)?)?;
        fs::write(dir.join("probe.wasm"), module.bytes().as_ref())?;
        fs::write(dir.join("request.json"), request)?;
        fs::write(dir.join("expected.json"), expected)?;
        let plan = json!({"schema_version":1,"package":"probe.cellfn","package_digest":package.digest(),"module":"probe.wasm","module_digest":module.digest(),"function_id":spec.id,"request_wire":"request.json","expected_wire":"expected.json","inputs":inputs,"expected_outputs":outputs,"work_units":1,"work_unit":"state-reset or constant-output smoke invocation","warmup":1,"samples":5,"budget_ms":120000,"reference_provenance":"E1 independent first-call state value 1 / bytes abc; existing fixture assembler; not a production algorithm benchmark"});
        fs::write(dir.join("plan.json"), serde_json::to_vec_pretty(&plan)?)?;
    }
    Ok(())
}
