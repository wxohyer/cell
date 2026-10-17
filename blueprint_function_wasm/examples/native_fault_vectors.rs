//! Export the exact Native fault vectors for the browser worker probe.
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection};
#[path = "../tests/support/native_faults.rs"]
mod faults;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use cell_blueprint_function::{CallArguments, wire};
    use cell_blueprint_function_wasm::ValidatedModule;
    use faults::Fault::*;
    let root = std::env::args()
        .nth(1)
        .ok_or("usage: native_fault_vectors output-directory")?;
    let root = std::path::Path::new(&root);
    std::fs::create_dir_all(root)?;
    let mut vectors = Vec::new();
    for fault in [
        None,
        BadVersion,
        VersionLoop,
        AllocationLoop,
        InvokeLoop,
        BulkLoop,
        ZeroAllocation,
        Overlap,
        Overflow,
        OutOfBounds,
        ResponseOverlap,
        MetadataAlias,
        ResponseOverflow,
        ResponseOutOfBounds,
        Business,
        UndeclaredError,
        StatusMismatch,
        ResponseTooLarge,
        InvalidUtf8,
        DuplicateKey,
        ExtraOutput,
        PartialTuple,
        WrongStatus,
        Grow,
        ExhaustMemory,
        DeepRecursion,
        FreshState,
    ] {
        let bytes = faults::build(fault);
        let module = ValidatedModule::validate(bytes.clone().into())?;
        let name = format!("{:?}", fault).to_ascii_lowercase();
        std::fs::write(root.join(format!("{name}.wasm")), bytes)?;
        let request = wire::encode_request(
            &module.section().library.functions[0],
            &CallArguments::default(),
            Default::default(),
        )?;
        std::fs::write(root.join(format!("{name}.request.json")), request)?;
        vectors.push(serde_json::json!({"name":name,"module_digest":module.digest(),"entry_key":0,"expected_success":matches!(fault,None|Grow|FreshState)}));
    }
    std::fs::write(
        root.join("native-fault-vectors.json"),
        serde_json::to_vec_pretty(&vectors)?,
    )?;
    Ok(())
}
