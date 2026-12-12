//! Serve web/{worker,host-task}.js in cell-function-wasm/ beside the test page.
//! Stage the sealed examples/blueprint/object guests at rust.sealed.wasm and c.sealed.wasm.
#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]

use cell_blueprint_function::node_v2::{
    Capability, FrameLimits, FrameValue, NodeBusinessError, NodeCallOutcome, encode_response_frame,
};
use cell_blueprint_function_wasm::unified_v2::{
    ValidatedNodeV2Module, seal_node_v2_module, seal_object_module, web_executor::WebNodeTask,
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
use wasm_encoder::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
export async function loadObjectFixture(path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(response.statusText);
  return new Uint8Array(await response.arrayBuffer());
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = loadObjectFixture)]
    fn load_fixture(path: &str) -> js_sys::Promise;
}

async fn load(path: &str) -> ValidatedNodeV2Module {
    let bytes = JsFuture::from(load_fixture(path)).await.unwrap();
    let module =
        ValidatedNodeV2Module::validate(js_sys::Uint8Array::new(&bytes).to_vec().into()).unwrap();
    console_log!("{} {}", path, module.digest());
    module
}

fn state(angle: f64, cycles: i64) -> FrameValue {
    FrameValue::Struct(vec![
        ("angle".into(), FrameValue::Float(angle)),
        ("cycles".into(), FrameValue::Int(cycles)),
    ])
}

#[wasm_bindgen_test]
#[ignore = "requires the production Worker and sealed Rust/C object fixtures"]
async fn sealed_object_guests_preserve_snapshots_events_and_declared_errors() {
    use FrameValue::{Array, Float, Int};
    for path in ["rust.sealed.wasm", "c.sealed.wasm"] {
        let module = load(path).await;
        let cycles = (1i64 << 53) + 1;
        let start = |index, inputs: &[FrameValue]| WebNodeTask::start(&module, index, inputs);
        assert!(start(0, &[Float(720.0), Int(0)]).is_err());
        assert!(start(1, &[state(10.0, -1), Float(10.0)]).is_err());
        assert!(start(2, &[Float(10.0)]).is_err());
        assert!(start(3, &[]).is_err());
        let task = start(0, &[Float(710.0), Int(cycles)]).unwrap();
        assert_eq!(
            task.result().await.unwrap(),
            NodeCallOutcome::Ok(vec![state(710.0, cycles)])
        );
        assert!(task.result().await.is_err());
        let task = start(1, &[state(710.0, cycles), Float(25.0)]).unwrap();
        assert_eq!(
            task.result().await.unwrap(),
            NodeCallOutcome::Ok(vec![state(15.0, cycles + 1), Array(vec![Int(0)])])
        );
        let task = start(2, &[state(15.0, cycles + 1)]).unwrap();
        assert_eq!(
            task.result().await.unwrap(),
            NodeCallOutcome::Ok(vec![Float(15.0)])
        );
        let task = start(1, &[state(15.0, cycles), Float(-1.0)]).unwrap();
        assert_eq!(
            task.result().await.unwrap(),
            NodeCallOutcome::BusinessError(NodeBusinessError::new("invalid_step", "range"))
        );
    }
}

// A real Wasm instance can return an invalid but well-framed candidate or
// never return from the very first guest export.
fn guest(response: &[u8], spin: bool, import: bool) -> Vec<u8> {
    use Instruction::*;
    use ValType::I32;
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [I32]);
    types.ty().function([I32], [I32]);
    types.ty().function([I32; 4], [I32]);
    module.section(&types);
    if import {
        let mut imports = ImportSection::new();
        imports.import("cell.cap.bytes", "read", EntityType::Function(2));
        module.section(&imports);
    }
    let mut functions = FunctionSection::new();
    functions.function(0).function(1).function(2);
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(1),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    let base = u32::from(import);
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("cell_node_v2_abi_version", ExportKind::Func, base)
        .export("cell_node_v2_alloc", ExportKind::Func, base + 1)
        .export("cell_node_v2_invoke", ExportKind::Func, base + 2);
    let mut version = Function::new([]);
    if spin {
        version
            .instruction(&Loop(BlockType::Empty))
            .instruction(&Br(0))
            .instruction(&End);
    }
    version.instruction(&I32Const(2)).instruction(&End);
    let mut alloc = Function::new([]);
    alloc
        .instruction(&LocalGet(0))
        .instruction(&I32Const(64))
        .instruction(&I32Mul)
        .instruction(&End);
    let mut invoke = Function::new([]);
    for (offset, value) in [(0, 128), (4, response.len() as i32)] {
        invoke
            .instruction(&LocalGet(3))
            .instruction(&I32Const(value))
            .instruction(&I32Store(MemArg {
                offset,
                align: 2,
                memory_index: 0,
            }));
    }
    invoke.instruction(&I32Const(0)).instruction(&End);
    let mut code = CodeSection::new();
    code.function(&version).function(&alloc).function(&invoke);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(128), response.iter().copied());
    module
        .section(&functions)
        .section(&memory)
        .section(&exports)
        .section(&code)
        .section(&data);
    module.finish()
}

#[wasm_bindgen_test]
#[ignore = "requires the production Worker and sealed object fixture"]
async fn worker_rejects_imports_bad_outcomes_and_retires_spinning_guests() {
    use FrameValue::{Array, Float, Int};
    let module = load("c.sealed.wasm").await;
    let api = module.object_api().unwrap();
    let inputs = [state(0.0, 0), Float(25.0)];
    let start = |module: &ValidatedNodeV2Module| WebNodeTask::start(module, 1, &inputs);
    let mut manifest = module.manifest().clone();
    manifest.capabilities.push(Capability::Bytes);
    let imported = seal_node_v2_module(&guest(&[], false, true), &manifest).unwrap();
    assert!(start(&imported).err().unwrap().contains("imports"));
    for (outcome, reason) in [
        (
            NodeCallOutcome::Ok(vec![state(0.0, 1), Array(vec![Int(1)])]),
            "undeclared event",
        ),
        (NodeCallOutcome::Ok(vec![state(0.0, 1)]), "outputs differ"),
        (
            NodeCallOutcome::BusinessError(NodeBusinessError::new("unknown", "")),
            "undeclared business error",
        ),
    ] {
        let response = encode_response_frame(&outcome, FrameLimits::default()).unwrap();
        let invalid = seal_object_module(&guest(&response, false, false), api).unwrap();
        let error = start(&invalid).unwrap().result().await.unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let spin = seal_object_module(&guest(&[], true, false), api).unwrap();
    let first = start(&spin).unwrap();
    let second = start(&spin).unwrap();
    assert!(start(&spin).err().unwrap().contains("capacity"));
    first.cancel();
    assert!(first.result().await.unwrap_err().contains("cancelled"));
    drop(second);
    let timed = start(&spin).unwrap();
    let good = start(&module).unwrap();
    assert!(good.result().await.is_ok());
    assert!(timed.result().await.unwrap_err().contains("deadline"));
    assert!(start(&module).unwrap().result().await.is_ok());
}
