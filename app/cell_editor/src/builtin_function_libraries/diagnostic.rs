//! The composition root approves only this audited finite implementation.
//! SDK metadata, a library name or an external execution grant cannot approve it.
use super::*;
use cell_blueprint_function::task::{BlueprintTask, OwnedTaskContext};
use sha2::{Digest, Sha256};

pub(crate) const RELEASE: &str = "cell-diagnostic-1";
pub(crate) const LOG_CAPABILITY: &str = "cell.diagnostic.log";
pub(crate) const PROGRESS_CAPABILITY: &str = "cell.diagnostic.progress";

#[blueprint_function(
    id = "sha256_chain",
    version = "1.0.0",
    name = "分片 SHA-256 迭代",
    category = "任务/计算",
    pure,
    call = "task",
    deterministic,
    observations = true,
    capabilities("cell.diagnostic.log", "cell.diagnostic.progress"),
    inputs(
        seed(id = "seed", default = "Cell", max_bytes = 4096),
        rounds(id = "rounds", default = 65536, min = 1, max = 1000000)
    ),
    outputs(digest(id = "digest", max_bytes = 64))
)]
fn sha256_chain(context: OwnedTaskContext, seed: String, rounds: i64) -> BlueprintTask<String> {
    // Initial input hashing is bounded setup. The displayed total counts only
    // the subsequent fixed 32-byte SHA iterations, never elapsed time.
    let digest: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
    let _ = context.log("开始 SHA-256 迭代任务");
    let reporter = context.clone();
    context
        .finite_fold(
            rounds as u64,
            digest,
            |_context, digest, _completed| {
                *digest = Sha256::digest(*digest).into();
                Ok(())
            },
            move |digest| {
                let _ = reporter.log("SHA-256 迭代计算已结束");
                let mut hex = String::with_capacity(64);
                use std::fmt::Write;
                for byte in digest {
                    write!(&mut hex, "{byte:02x}").expect("String formatting cannot fail");
                }
                hex
            },
        )
        .with_progress("SHA-256 迭代轮数")
}

blueprint_library! {
    id: "org.cell.diagnostic",
    namespace: "3525bf9c-3e9c-41b9-8d92-7aebacdf3200",
    version: "1.0.0",
    name: "Cell 有界计算任务",
    functions: [sha256_chain],
}

pub(crate) fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(RELEASE, vec![LibraryTarget::Native, LibraryTarget::Web])
            .expect("audited diagnostic Task contract must validate")
    })
}

pub(crate) fn authorize(
    frozen: &[blueprint_editor::LibraryCatalogEntry],
    binding: &CompiledLibraryCall,
) -> Result<(), LibraryCallError> {
    let library = registered();
    let expected = library.exact_ref("sha256_chain").map_err(sdk_error)?;
    if binding.reference() != &expected
        || binding.spec() != &library.spec().functions[0]
        || !binding.is_task()
        || binding.spec().effect != CallableEffect::Compute
        || binding.spec().capabilities.len() != 2
        || !binding
            .spec()
            .capabilities
            .iter()
            .all(|capability| matches!(capability.as_str(), LOG_CAPABILITY | PROGRESS_CAPABILITY))
        || !frozen.iter().any(|entry| {
            entry.package_source.is_none()
                && entry.reference == expected
                && entry.library.as_ref() == library.spec()
        })
    {
        return Err(LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.diagnostic_identity",
            "diagnostic capability requires the exact trusted frozen implementation",
        ));
    }
    Ok(())
}

pub(crate) fn capabilities() -> std::collections::BTreeSet<String> {
    [LOG_CAPABILITY.to_owned(), PROGRESS_CAPABILITY.to_owned()]
        .into_iter()
        .collect()
}

#[cfg(test)]
pub(crate) fn reference_digest(seed: &str, rounds: usize) -> String {
    let mut digest: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
    for _ in 0..rounds {
        digest = Sha256::digest(digest).into();
    }
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
