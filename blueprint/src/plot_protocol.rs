//! Frozen v1 nominal Host ABI. The real SDK catalog must match this complete
//! source (including type digest/publication) before granting a typed closure.
use crate::{LibraryTypePublication, LibraryTypeSource, TypeKey, TypeSource, ValueType};
use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget, derive_type_id};
use std::sync::{Arc, OnceLock};
pub const LIBRARY_ID: &str = "org.cell.plot";
pub const TYPE_DIGEST: &str =
    "sha256:152d4b71347d10fa87e3ceffdee0fdf92e425cde87cea4683742e8065da6b7a4";
pub const NAMESPACE: &str = "ad346901-dc96-4ca8-9bc5-80ef0701f458";
pub fn source() -> Arc<LibraryTypeSource> {
    static SOURCE: OnceLock<Arc<LibraryTypeSource>> = OnceLock::new();
    SOURCE
        .get_or_init(|| {
            LibraryTypeSource::new(
                LibraryIdentity {
                    id: LIBRARY_ID.into(),
                    namespace: NAMESPACE.parse().expect("code-owned Plot namespace"),
                    version: "1.0.0".into(),
                },
                "1".into(),
                TYPE_DIGEST.into(),
                LibraryTypePublication::Builtin {
                    release: "cell-plot-1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                },
                None,
            )
            .expect("code-owned Plot type source")
        })
        .clone()
}
pub fn type_key(key: &str) -> Result<TypeKey, String> {
    if !matches!(key, "annotation_kind" | "annotation" | "annotations") {
        return Err("unknown Plot protocol type".into());
    }
    Ok(TypeKey {
        source: TypeSource::Library(source()),
        id: derive_type_id(source().identity().namespace, key).map_err(|e| e.to_string())?,
    })
}
pub fn annotation_snapshot_type() -> ValueType {
    ValueType::Typed(type_key("annotations").expect("code-owned annotation snapshot type"))
}
