//! Export the exact tested static-rejection bytes for Native and Web probes.
//! All cases must fail the shared Rust validator before guest instantiation.
#[path = "../tests/common/mod.rs"]
mod common;
use cell_blueprint_function::{CallArguments, wire};
use sha2::{Digest, Sha256};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args()
        .nth(1)
        .ok_or("usage: static_fault_vectors output-directory")?;
    let root = std::path::Path::new(&output);
    let vectors: Vec<_> = common::profile_rejection_vectors()
        .into_iter()
        .chain(common::section_rejection_vectors())
        .chain(common::attacker_count_rejection_vectors())
        .collect();
    // Check every vector before writing any output. A newly accepted fixture
    // aborts generation; expectations never come from a guessed engine outcome.
    let rejected: Vec<_> = vectors
        .iter()
        .map(common::assert_static_rejection)
        .collect();
    let reference = common::section();
    let request = wire::encode_request(
        &reference.library.functions[0],
        &CallArguments::default(),
        Default::default(),
    )?;
    let request: serde_json::Value = serde_json::from_slice(&request)?;
    std::fs::create_dir_all(root)?;
    let mut cases = Vec::new();
    for (vector, rejection) in vectors.iter().zip(rejected) {
        let path = format!("{}.wasm", vector.name);
        let digest = format!("sha256:{:x}", Sha256::digest(&vector.bytes));
        std::fs::write(root.join(&path), &vector.bytes)?;
        println!(
            "{}: {:?}: {}",
            vector.name, rejection.kind, rejection.message
        );
        cases.push(serde_json::json!({
            "name": vector.name, "module": path, "module_digest": digest,
            "function_id": "lerp", "request": request,
            "expect_host_kind": "validation"
        }));
    }
    let index = serde_json::json!({
        "schema_version": 1,
        "source": {"generator": "static_fault_vectors", "expected_values": "shared-rust-static-validator-rejection"},
        "cases": cases, "fault_cases": []
    });
    let path = root.join("probe-vectors.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&index)?)?;
    println!(
        "{} static rejection vectors: {}",
        vectors.len(),
        path.display()
    );
    Ok(())
}
