//! Immutable function-package descriptor roots for the ordinary Project Full
//! representation. Opening validates descriptor semantics, never archive bytes.
use super::immutable;
use crate::function_package_document::*;
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectDomainDeltaResult,
    ProjectDomainPreparationBudget, ProjectDomainPreparationMetrics, ProjectDomainWorkingState,
    ProjectDomainWorkingStateOpenUpperBound, ProjectErrorCode,
};
use cell_semantics::SemanticActionRequest;
use db::AssetId;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{fmt, mem::size_of, sync::Arc};

pub(super) const SCHEMA: &str = "cell.blueprint.function-package-working.v1";

fn budget_error() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "function package opening bound overflow",
    )
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(budget_error)
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(budget_error)
}

struct FixedPackageOpeningRulesV1;
#[derive(Clone, Copy, PartialEq, Eq)]
struct OpeningRules {
    rule: std::any::TypeId,
    document: std::any::TypeId,
    decode: usize,
    encode: usize,
    validate: usize,
    body_limit: usize,
    codec: cell_project::ProjectDomainPersistenceDescriptor,
}
fn rules(codec: cell_project::ProjectDomainPersistenceDescriptor) -> OpeningRules {
    OpeningRules {
        rule: std::any::TypeId::of::<FixedPackageOpeningRulesV1>(),
        document: std::any::TypeId::of::<FunctionPackageDocument>(),
        decode: decode_function_package_document
            as fn(&[u8]) -> Result<FunctionPackageDocument, ProjectCommandError>
            as usize,
        encode: canonical_function_package_document
            as fn(&[u8]) -> Result<Vec<u8>, ProjectCommandError> as usize,
        validate: FunctionPackageDocument::validate
            as fn(&FunctionPackageDocument) -> Result<(), ProjectCommandError>
            as usize,
        body_limit: FUNCTION_PACKAGE_DOCUMENT_BYTES,
        codec,
    }
}
struct OpeningSuccess {
    owner: AssetId,
    canonical: std::sync::Weak<[u8]>,
    digest: db::BlobId,
    metrics: ProjectDomainPreparationMetrics,
    rules: OpeningRules,
}
/// The root keeps only canonical descriptor bytes. The decoding AST and its
/// library/module validation scratch die before the root reaches the Session.
struct Working {
    _asset: AssetId,
    canonical: Arc<[u8]>,
    metrics: ProjectDomainPreparationMetrics,
    success: Option<OpeningSuccess>,
}
impl Clone for Working {
    fn clone(&self) -> Self {
        Self {
            _asset: self._asset,
            canonical: self.canonical.clone(),
            metrics: self.metrics,
            success: None,
        }
    }
}
impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn preparation_metrics(&self) -> Option<ProjectDomainPreparationMetrics> {
        Some(self.metrics)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.canonical.len()
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(self.metrics.retained_bytes)
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Err(immutable())
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(immutable())
    }
    fn encode(&self) -> Vec<u8> {
        self.canonical.to_vec()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}

pub(super) fn open(
    asset: AssetId,
    bytes: &[u8],
    codec: cell_project::ProjectDomainPersistenceDescriptor,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    let canonical = canonical_function_package_document(bytes)?;
    // Project's canonical-image Vec contract also applies to this cached copy.
    let capacity_limit = FUNCTION_PACKAGE_DOCUMENT_BYTES
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(budget_error)?;
    if canonical.capacity() > capacity_limit {
        return Err(budget_error());
    }
    let canonical_bytes = canonical.len() as u64;
    // The fixed summary has one node and eleven properties. Every dynamic text
    // appears in this descriptor; reserve its JSON escaping plus the typed ID /
    // static property / affordance headers. This is a projection bound, not RSS.
    let snapshot_bytes = add(mul(canonical_bytes, 6)?, 32 * 1024)?;
    let retained_bytes = add(
        canonical_bytes,
        (size_of::<Working>() + 4 * size_of::<usize>()) as u64,
    )?;
    let metrics = ProjectDomainPreparationMetrics {
        canonical_bytes,
        snapshot_bytes,
        snapshot_rows: 1,
        retained_bytes,
        static_schema_bytes:
            br#"{"schema_version":1,"domain":"cell.blueprint_function_package","operations":[]}"#
                .len() as u64,
        style_projection_bytes: 0,
        style_work_units: 0,
        style_staged_bytes: 0,
    };
    let canonical: Arc<[u8]> = canonical.into();
    let success = OpeningSuccess {
        owner: asset,
        canonical: Arc::downgrade(&canonical),
        digest: db::BlobId::for_bytes(&canonical),
        metrics,
        rules: rules(codec),
    };
    Ok(Arc::new(Working {
        _asset: asset,
        canonical,
        metrics,
        success: Some(success),
    }))
}

pub(super) fn retained_open(
    asset: AssetId,
    bytes: &[u8],
    retained: &dyn ProjectDomainWorkingState,
    codec: cell_project::ProjectDomainPersistenceDescriptor,
) -> Result<Option<cell_project::ProjectDomainRetainedOpenReport>, ProjectCommandError> {
    let Some(root) = retained
        .as_any()
        .and_then(|value| value.downcast_ref::<Working>())
    else {
        return Ok(None);
    };
    let Some(success) = &root.success else {
        return Ok(None);
    };
    let Some(canonical) = success.canonical.upgrade() else {
        return Ok(None);
    };
    if root._asset != asset
        || success.owner != asset
        || success.rules != rules(codec)
        || success.metrics != root.metrics
        || !Arc::ptr_eq(&canonical, &root.canonical)
        || bytes.len() as u64 != root.metrics.canonical_bytes
        || bytes != root.canonical.as_ref()
        || root.schema() != codec.working_schema
    {
        return Ok(None);
    };
    let digest = db::BlobId::for_bytes(bytes);
    if digest != success.digest {
        return Ok(None);
    };
    let input = bytes.len() as u64;
    let work = add(
        add(
            add(mul(input, 8)?, mul(root.metrics.snapshot_bytes, 8)?)?,
            mul(root.metrics.static_schema_bytes, 4)?,
        )?,
        mul(input, 3)?,
    )?;
    let frame = (size_of::<OpeningRules>()
        + size_of::<cell_project::ProjectDomainRetainedOpenReport>()
        + 512) as u64;
    Ok(Some(cell_project::ProjectDomainRetainedOpenReport {
        canonical_digest: digest,
        canonical_bytes: input,
        usage: Some(cell_project::ProjectDomainRetainedOpenUsage {
            work_units: add(work, frame)?,
            staged_bytes: frame,
        }),
    }))
}

/// Borrowed JSON shape, collected before allocating any descriptor/library AST.
/// Escaped strings use only serde_json's one reusable scratch buffer.
#[derive(Default, Debug)]
struct Shape {
    values: u64,
    strings: u64,
    text: u64,
    escaped_text: u64,
    max_sort_text: u64,
    entries: u64,
    items: u64,
    modules: u64,
    function_entries: u64,
    types: u64,
    depth: u64,
}
impl Shape {
    fn inc(n: &mut u64, by: u64) -> Result<(), ProjectCommandError> {
        *n = add(*n, by)?;
        Ok(())
    }
    fn text(&mut self, value: &str) -> Result<(), ProjectCommandError> {
        Self::inc(&mut self.strings, 1)?;
        Self::inc(&mut self.text, value.len() as u64)?;
        // JCS emits UTF-8 directly except for control characters, quotes and backslashes.
        let escaped = value
            .bytes()
            .map(|byte| match byte {
                0..=31 => 6u64,
                b'"' | b'\\' => 2,
                _ => 1,
            })
            .sum::<u64>();
        Self::inc(&mut self.escaped_text, escaped)?;
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum ArrayKind {
    Other,
    Modules,
    Entries,
    Types,
    SortedStrings,
}
struct Seed<'a> {
    shape: &'a mut Shape,
    depth: u64,
    array: ArrayKind,
    sort_text: bool,
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        use serde::de::Error;
        Shape::inc(&mut self.shape.values, 1).map_err(D::Error::custom)?;
        self.shape.depth = self.shape.depth.max(self.depth);
        if self.depth > 128 {
            return Err(D::Error::custom("function package JSON depth"));
        }
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded descriptor JSON")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<(), E> {
        if self.sort_text {
            self.shape.max_sort_text = self.shape.max_sort_text.max(value.len() as u64);
        }
        self.shape.text(value).map_err(E::custom)
    }
    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<(), E> {
        self.visit_str(value)
    }
    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<(), E> {
        self.visit_str(&value)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        use serde::de::Error;
        while let Some(()) = seq.next_element_seed(Seed {
            shape: self.shape,
            depth: self.depth + 1,
            array: ArrayKind::Other,
            sort_text: matches!(self.array, ArrayKind::SortedStrings),
        })? {
            Shape::inc(&mut self.shape.items, 1).map_err(A::Error::custom)?;
            match self.array {
                ArrayKind::Modules => Shape::inc(&mut self.shape.modules, 1),
                ArrayKind::Entries => Shape::inc(&mut self.shape.function_entries, 1),
                ArrayKind::Types => Shape::inc(&mut self.shape.types, 1),
                ArrayKind::Other | ArrayKind::SortedStrings => Ok(()),
            }
            .map_err(A::Error::custom)?;
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        use serde::de::Error;
        while let Some((array, sort_text)) = map.next_key_seed(Key { shape: self.shape })? {
            Shape::inc(&mut self.shape.entries, 1).map_err(A::Error::custom)?;
            map.next_value_seed(Seed {
                shape: self.shape,
                depth: self.depth + 1,
                array,
                sort_text,
            })?;
        }
        Ok(())
    }
}
struct Key<'a> {
    shape: &'a mut Shape,
}
impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = (ArrayKind, bool);
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for Key<'_> {
    type Value = (ArrayKind, bool);
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("descriptor property")
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.shape.text(value).map_err(E::custom)?;
        self.shape.max_sort_text = self.shape.max_sort_text.max(value.len() as u64);
        let array = match value {
            "modules" => ArrayKind::Modules,
            "entries" => ArrayKind::Entries,
            "types" => ArrayKind::Types,
            "capabilities" => ArrayKind::SortedStrings,
            _ => ArrayKind::Other,
        };
        let sort_text = matches!(
            value,
            "id" | "key"
                | "name"
                | "code"
                | "version"
                | "function_id"
                | "contract_version"
                | "path"
                | "profile"
        );
        Ok((array, sort_text))
    }
    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        self.visit_str(value)
    }
    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
        self.visit_str(&value)
    }
}

fn shape(bytes: &[u8]) -> Result<Shape, ProjectCommandError> {
    let mut shape = Shape::default();
    let mut d = serde_json::Deserializer::from_slice(bytes);
    Seed {
        shape: &mut shape,
        depth: 0,
        array: ArrayKind::Other,
        sort_text: false,
    }
    .deserialize(&mut d)
    .map_err(|e| invalid(e.to_string()))?;
    d.end().map_err(|e| invalid(e.to_string()))?;
    Ok(shape)
}

/// Native typed elements and temporary serde_json Values share this upper slot
/// width. Every dynamic field is backed by an actual JSON item/object/property;
/// Vec growth, BTree nodes and clone/JCS intermediates are charged separately.
fn slot_bytes() -> u64 {
    use blueprint_definition::function_library::*;
    use blueprint_definition::{
        AuthorValue, EnumVariantDeclaration, StructFieldDeclaration, TypeDeclaration,
    };
    [
        size_of::<FunctionPackageDocument>(),
        size_of::<FunctionPackageModule>(),
        size_of::<FunctionPackageChunk>(),
        size_of::<LibrarySpec>(),
        size_of::<CallableSpec>(),
        size_of::<CallablePortSpec>(),
        size_of::<CallableParameterSpec>(),
        size_of::<CallableErrorSpec>(),
        size_of::<TypeDeclaration>(),
        size_of::<StructFieldDeclaration>(),
        size_of::<EnumVariantDeclaration>(),
        size_of::<AuthorValue>(),
        size_of::<cell_blueprint_function_wasm::ModuleEntry>(),
        size_of::<(String, serde_json::Value)>(),
    ]
    .into_iter()
    .max()
    .unwrap() as u64
}

fn prepaid_shape(
    bytes: &[u8],
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<Shape, ProjectCommandError> {
    if bytes.len() > FUNCTION_PACKAGE_DOCUMENT_BYTES {
        return Err(invalid("function package descriptor exceeds 2 MiB"));
    }
    let len = bytes.len() as u64;
    // Reserve BEFORE parsing even malformed JSON; no DTO/Value or source clone
    // has been created. serde_json's escape scratch grows geometrically <=2L.
    budget.reserve(mul(len, 4)?, add(mul(len, 2)?, 128)?, 0)?;
    shape(bytes)
}
fn pretty_upper(len: u64, s: &Shape) -> Result<u64, ProjectCommandError> {
    // The codec emits every present property name/number and decoded string
    // once; JSON string escaping expands by <=6. Each actual value/property can
    // add newline, comma, colon and two spaces per enclosing container. Omitted
    // defaults are skipped when empty; schema validation rejects unknown fields.
    let count = add(add(s.values, s.entries)?, 1)?;
    add(
        add(mul(len, 6)?, mul(count, add(mul(s.depth, 2)?, 4)?)?)?,
        128,
    )
}
pub(super) fn canonical_upper(
    source: &[u8],
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<usize, ProjectCommandError> {
    let shape = prepaid_shape(source, budget)?;
    let bound = pretty_upper(source.len() as u64, &shape)?;
    // Successful current codec output is independently limited to this size;
    // clipping an upper bound does not accept an oversized or invalid body.
    Ok(bound.min(FUNCTION_PACKAGE_DOCUMENT_BYTES as u64) as usize)
}
pub(super) fn opening_upper(
    bytes: &[u8],
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let s = prepaid_shape(bytes, budget)?;
    let len = bytes.len() as u64;
    let count = add(add(s.values, s.entries)?, 1)?;
    let slots = mul(count, slot_bytes())?;
    let tree = mul(
        s.entries,
        (32 * size_of::<usize>() + 12 * size_of::<serde_json::Value>()) as u64,
    )?;
    let ast = add(add(mul(slots, 2)?, tree)?, mul(s.text, 2)?)?;
    // Canonical pretty encoding can expand compact JSON by indentation at each
    // actual nesting level. Escaping decoded strings needs <=6 bytes/byte.
    let canonical = pretty_upper(len, &s)?;
    // The pinned JCS formatter retains per-object key/value byte buffers and
    // UTF-16 sort keys. Ancestor buffers can copy nested output at every level;
    // count their cumulative growth as well as the pretty codec's final Vec.
    // The contract function wrapper replaces library.functions[index], and the
    // separate type closure removes library's outer wrapper: neither increases
    // the input's nesting. +1 counts the root container, not extra padding.
    // The digest projection is compact, even when the source is pretty-printed.
    // Charge 32 bytes per token for a numeric literal or punctuation and quotes,
    // plus the fixed projection envelope, identity keys and type digest.
    let compact = add(add(s.escaped_text, mul(count, 32)?)?, 512)?;
    let jcs_buffers = add(mul(mul(compact, add(s.depth, 1)?)?, 2)?, mul(s.text, 4)?)?;
    // Core's open_canonical_root calls canonical_author_content, which validates
    // original AND canonical around canonical_image_bytes, then opens the root.
    // Each canonicalization uses the validated decode without a second
    // validation on encode. The two independent boundary checks remain.
    let decodes = 4;
    let validations = decodes;
    let library_checks = mul(validations, add(add(s.modules, s.function_entries)?, 1)?)?;
    let validation_scratch = mul(
        add(add(tree, mul(s.text, 2)?)?, mul(s.values, 32)?)?,
        add(s.types, 1)?,
    )?;
    let digest_scratch = add(mul(ast, 2)?, jcs_buffers)?;
    let digest_count = mul(validations, s.function_entries)?;
    let clones = mul(validations, s.modules)?;
    // Three pretty output Vecs/copies at the boundary (canonical, root cache,
    // explicit encode), plus RawBody and Arc ownership transfers. Geometric Vec
    // capacity and overlap are counted for each output separately.
    let buffers = mul(canonical, 8)?;
    let staged_bytes = add(
        add(
            add(
                add(mul(ast, decodes)?, mul(ast, clones)?)?,
                mul(validation_scratch, library_checks)?,
            )?,
            mul(digest_scratch, digest_count)?,
        )?,
        buffers,
    )?;
    let peak_scratch = add(add(mul(ast, 2)?, validation_scratch)?, digest_scratch)?;
    let resident_bytes = add(
        add(peak_scratch, buffers)?,
        (size_of::<Working>() + 4 * size_of::<usize>()) as u64,
    )?;
    // Descriptions and default string contents are scanned linearly. Only real
    // schema keys/identity/name/path fields can enter ordered sets or lookup
    // comparisons; their actual lengths bound the quadratic comparison closure.
    let compare = mul(mul(count, count)?, add(s.max_sort_text, 1)?)?;
    let validation_work = add(
        add(compare, mul(s.text, add(s.types, 1)?)?)?,
        validation_scratch,
    )?;
    let work_units = add(
        add(
            mul(validation_work, library_checks)?,
            mul(
                add(digest_scratch, mul(len, add(s.depth, 1)?)?)?,
                digest_count,
            )?,
        )?,
        add(mul(ast, add(decodes, clones)?)?, mul(canonical, 8)?)?,
    )?;
    Ok(ProjectDomainWorkingStateOpenUpperBound {
        work_units,
        staged_bytes,
        resident_bytes,
    })
}

#[cfg(test)]
#[path = "../../../blueprint_function_wasm/tests/common/mod.rs"]
mod wasm_fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FunctionPackageProjectAdapter;
    use cell_blueprint_function_wasm::{
        pack::pack_library,
        package::{PackageFile, write_zip},
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::ProjectDomainAdapter;

    fn fixture() -> (Vec<u8>, FunctionPackageDocument) {
        let archive = write_zip(
            &pack_library(
                vec![PackageFile::new(
                    "code/math.wasm",
                    wasm_fixture::module(Default::default()),
                )],
                PackageFile::new("license.txt", b"fixture\n".to_vec()),
                vec![],
            )
            .unwrap(),
        )
        .unwrap();
        let document = FunctionPackageDocument::from_archive(&archive).unwrap();
        (archive, document)
    }
    struct Sink {
        calls: usize,
        deny: bool,
    }
    impl ProjectDomainPreparationBudget for Sink {
        fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
            self.calls += 1;
            if self.deny {
                Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "fixture budget denied",
                ))
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn immutable_package_root_is_canonical_and_has_no_mutation_protocol() {
        let (_, doc) = fixture();
        let adapter = FunctionPackageProjectAdapter;
        let asset: AssetId = SystemIdGenerator.generate();
        let compact = serde_json::to_vec(&doc).unwrap();
        let canonical = adapter.canonical_image_bytes(asset, &compact).unwrap();
        assert_eq!(canonical, encode_function_package_document(&doc).unwrap());
        assert_eq!(
            adapter.canonical_image_bytes(asset, &canonical).unwrap(),
            canonical
        );
        let root = adapter
            .open_working_state(asset, &compact)
            .unwrap()
            .unwrap();
        let descriptor = adapter.persistence_descriptor().unwrap();
        assert!(descriptor.operations.is_empty());
        assert!(descriptor.max_delta_bytes > 0 && descriptor.max_paired_diff_bytes > 0);
        assert_eq!(descriptor.canonical_version, 1);
        assert_eq!(root.schema(), descriptor.working_schema);
        assert!(root.referenced_assets().is_empty());
        assert_eq!(root.encode(), canonical);
        let mut invalid = serde_json::to_value(&doc).unwrap();
        invalid["unknown_descriptor_field"] = serde_json::json!(true);
        let invalid = serde_json::to_vec(&invalid).unwrap();
        assert!(adapter.canonical_image_bytes(asset, &invalid).is_err());
        assert!(adapter.open_working_state(asset, &invalid).is_err());
        assert_eq!(root.encoded_size_upper_bound(), canonical.len());
        let metrics = root.preparation_metrics().unwrap();
        assert_eq!(metrics.canonical_bytes, canonical.len() as u64);
        assert_eq!(
            root.retained_root_upper_bound(),
            Some(metrics.retained_bytes)
        );
        let request = SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "project.asset".parse().unwrap(),
                asset.into_raw(),
            ),
            operation: "package.mutate".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert_eq!(
            root.prepare_action(asset, 0, &request).err().unwrap().code,
            ProjectErrorCode::Unsupported
        );
        for reverse in [false, true] {
            assert_eq!(
                root.transition(&serde_json::json!({}), reverse)
                    .err()
                    .unwrap()
                    .code,
                ProjectErrorCode::Unsupported
            );
        }
        assert_eq!(root.encode(), canonical);
    }
    #[test]
    fn package_opening_budget_precedes_parser_and_tracks_real_shape() {
        let mut denied = Sink {
            calls: 0,
            deny: true,
        };
        let error = opening_upper(b"not JSON", &mut denied).unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        assert_eq!(error.message, "fixture budget denied");
        assert_eq!(denied.calls, 1);
        let (_, doc) = fixture();
        let bytes = encode_function_package_document(&doc).unwrap();
        let mut sink = Sink {
            calls: 0,
            deny: false,
        };
        let small = opening_upper(&bytes, &mut sink).unwrap();
        println!(
            "FUNCTION_PACKAGE_OPEN_BOUND bytes={} work={} stage={} resident={}",
            bytes.len(),
            small.work_units,
            small.staged_bytes,
            small.resident_bytes
        );
        let mut larger = doc;
        larger
            .library
            .description
            .push_str(&"more metadata 字 ".repeat(64));
        let larger = encode_function_package_document(&larger).unwrap();
        let large = opening_upper(&larger, &mut sink).unwrap();
        assert!(large.work_units > small.work_units);
        assert!(large.staged_bytes > small.staged_bytes);
        assert!(large.resident_bytes > small.resident_bytes);
        let root = open(
            SystemIdGenerator.generate(),
            &bytes,
            FunctionPackageProjectAdapter
                .persistence_descriptor()
                .unwrap(),
        )
        .unwrap();
        assert!(small.resident_bytes >= root.retained_root_upper_bound().unwrap());
    }
    #[test]
    fn package_retained_open_success_binds_owner_bytes_rules_and_clone() {
        let (_, document) = fixture();
        let bytes = encode_function_package_document(&document).unwrap();
        let asset = SystemIdGenerator.generate();
        let adapter = FunctionPackageProjectAdapter;
        let codec = adapter.persistence_descriptor().unwrap();
        let root = open(asset, &bytes, codec).unwrap();
        let report = retained_open(asset, &bytes, root.as_ref(), codec)
            .unwrap()
            .unwrap();
        assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&bytes));
        assert!(report.usage.unwrap().staged_bytes > 0);
        let owning = root.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let cloned = owning.clone();
        assert!(
            retained_open(asset, &bytes, &cloned, codec)
                .unwrap()
                .is_none()
        );
        assert!(
            retained_open(SystemIdGenerator.generate(), &bytes, root.as_ref(), codec)
                .unwrap()
                .is_none()
        );
        let mut changed = bytes.clone();
        changed.push(b' ');
        assert!(
            retained_open(asset, &changed, root.as_ref(), codec)
                .unwrap()
                .is_none()
        );
        let mut other = codec;
        other.delta_version += 1;
        assert!(
            retained_open(asset, &bytes, root.as_ref(), other)
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn descriptor_root_does_not_claim_archive_blob_verification() {
        let (archive, mut doc) = fixture();
        doc.chunks[0].blob = db::BlobId::for_bytes(b"different archive bytes");
        let bytes = encode_function_package_document(&doc).unwrap();
        let adapter = FunctionPackageProjectAdapter;
        assert!(
            adapter
                .open_working_state(SystemIdGenerator.generate(), &bytes)
                .unwrap()
                .is_some()
        );
        assert!(
            adapter
                .validate_import_blob(
                    &function_package_kind(),
                    &bytes,
                    &doc.chunks[0].role,
                    &archive
                )
                .is_err()
        );
        assert!(doc.validate_archive(&archive).is_err());
        assert!(
            adapter
                .validate_content_only_commit(&function_package_kind(), &bytes)
                .is_err()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn measured_opening(bytes: &[u8], label: &str) {
        use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes;
        let adapter = FunctionPackageProjectAdapter;
        let asset: AssetId = SystemIdGenerator.generate();
        let mut sink = Sink {
            calls: 0,
            deny: false,
        };
        let upper = opening_upper(bytes, &mut sink).unwrap();
        let canonical_bound = canonical_upper(bytes, &mut sink).unwrap();
        // This is the full current Core codec/open boundary. All source buffers
        // precede measurement; only allocations created inside are freed inside.
        let (result, peak, allocated) = measured_peak_bytes(|| {
            adapter.validate_document(bytes)?;
            let canonical = adapter.canonical_image_bytes(asset, bytes)?;
            adapter.validate_document(&canonical)?;
            let root = adapter.open_working_state(asset, &canonical)?.unwrap();
            let encoded = root.encode();
            Ok::<_, ProjectCommandError>((root, canonical, encoded))
        });
        let (root, canonical, encoded) = result.unwrap();
        assert_eq!(encoded, canonical);
        assert!(canonical.len() <= canonical_bound);
        assert!(canonical.capacity() <= canonical_bound * 2 + 128);
        assert_eq!(root.encoded_size_upper_bound(), canonical.len());
        assert!(
            upper.staged_bytes >= allocated as u64,
            "{label}: allocated={allocated} upper={upper:?}"
        );
        assert!(
            upper.resident_bytes >= peak as u64,
            "{label}: peak={peak} upper={upper:?}"
        );
        println!(
            "FUNCTION_PACKAGE_MEASURE label={label} input={} canonical={} allocated={allocated} peak={peak} work_upper={} stage_upper={} resident_upper={}",
            bytes.len(),
            canonical.len(),
            upper.work_units,
            upper.staged_bytes,
            upper.resident_bytes
        );
    }

    fn typed_default_document(items: usize) -> FunctionPackageDocument {
        use blueprint_definition::function_library::ScalarType;
        use blueprint_definition::{AuthorValue, PinType, TypeDeclaration, TypeDeclarationKind};
        let (_, mut doc) = fixture();
        let ty = SystemIdGenerator.generate();
        doc.library.types.push(TypeDeclaration {
            id: ty,
            name: "Default numbers".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                element_numeric: None,
                max_items: 4096,
            },
        });
        doc.library.functions[0].inputs[0].value_type = ScalarType::Named(ty);
        doc.library.functions[0].inputs[0].default = Some(AuthorValue::Array {
            ty: PinType::NamedType(ty),
            items: vec![AuthorValue::Number(0.); items],
        });
        doc.modules[0].profile = "cell.typed.v1".into();
        doc.modules[0].entries[0].contract_digest =
            cell_blueprint_function::contract_digest(&doc.library, &doc.library.functions[0].id)
                .unwrap();
        doc.validate().unwrap();
        doc
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn package_opening_measured_allocations_cover_compact_and_default_thresholds() {
        let (_, doc) = fixture();
        measured_opening(&serde_json::to_vec(&doc).unwrap(), "scalar-compact");
        let mut probe = FunctionPackageDocument::from_archive(include_bytes!(
            "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
        ))
        .unwrap();
        measured_opening(
            &encode_function_package_document(&probe).unwrap(),
            "sdk-probe",
        );
        probe.library.description = "引号\"\\\n".repeat(32);
        measured_opening(&serde_json::to_vec(&probe).unwrap(), "escaped-probe");
        for items in [8, 128, 4096] {
            let doc = typed_default_document(items);
            let compact = serde_json::to_vec(&doc).unwrap();
            measured_opening(&compact, &format!("typed-array-{items}"));
        }
    }

    #[test]
    fn package_pretty_canonical_size_exceeds_two_times_compact_plus_fixed_shell() {
        let doc = typed_default_document(4096);
        let compact = serde_json::to_vec(&doc).unwrap();
        let canonical = encode_function_package_document(&doc).unwrap();
        let mut sink = Sink {
            calls: 0,
            deny: false,
        };
        assert!(canonical.len() <= canonical_upper(&compact, &mut sink).unwrap());
        assert!(
            canonical.len() > compact.len() * 2 + 4096,
            "counterexample must exercise accepted nominal defaults: input={} canonical={}",
            compact.len(),
            canonical.len()
        );
        println!(
            "FUNCTION_PACKAGE_CANONICAL_SIZE_COUNTEREXAMPLE input={} canonical={} proposed_upper={}",
            compact.len(),
            canonical.len(),
            compact.len() * 2 + 4096
        );
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "task-owned real external SDK artifact; explicitly provide CELL_GENERIC_SDK_ARCHIVE"]
    fn real_external_sdk_descriptor_opening_measured_allocations() {
        let path = std::env::var_os("CELL_GENERIC_SDK_ARCHIVE")
            .expect("set CELL_GENERIC_SDK_ARCHIVE to the real SDK .cellfn artifact");
        let archive = std::fs::read(path).unwrap();
        let doc = FunctionPackageDocument::from_archive(&archive).unwrap();
        let bytes = encode_function_package_document(&doc).unwrap();
        // from_archive above is independent and outside measurement: the root
        // owns only the descriptor; guest and archive verification stay separate.
        measured_opening(&bytes, "real-external-sdk");
    }
}
