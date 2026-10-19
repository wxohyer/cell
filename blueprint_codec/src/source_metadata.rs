//! Non-executable source anchors for type/interface-only Blueprint libraries.
use crate::{
    ProgramCodecLimits, SCHEMA_VERSION, convert::*, data::DefinitionSourceKeyData, preflight,
};
use blueprint::{DefinitionSourceKey, FrozenResourceRef, ResourceKind, ResourceVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub const SOURCE_SCHEMA_ID: &str = "cell.blueprint_runtime_source";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceEnvelope {
    schema_id: String,
    schema_version: u32,
    sources: Vec<DefinitionSourceKeyData>,
}
fn validate(sources: &[DefinitionSourceKey], expected: FrozenResourceRef) -> Result<(), String> {
    if sources.is_empty() || sources.len() > 4096 {
        return Err("release source anchor count exceeds budget".into());
    }
    if expected.kind != ResourceKind::BlueprintLibrary
        || !matches!(expected.version, ResourceVersion::Published { .. })
    {
        return Err("source anchors require a Published BlueprintLibrary resource".into());
    }
    let mut seen = BTreeSet::new();
    for source in sources {
        if source.resource != expected {
            return Err("release source anchor differs from manifest resource identity".into());
        }
        if !seen.insert(source.definition) {
            return Err("duplicate release definition source anchor".into());
        }
    }
    Ok(())
}
/// All definitions must belong to one exact saved BlueprintLibrary resource.
/// The marker carries no executable program, type declaration or author graph.
pub fn encode_source_metadata(
    sources: &[DefinitionSourceKey],
    limits: ProgramCodecLimits,
) -> Result<Vec<u8>, String> {
    let expected = sources
        .first()
        .ok_or("release source anchor list is empty")?
        .resource;
    validate(sources, expected)?;
    let mut context = crate::context(&[], limits);
    let data = SourceEnvelope {
        schema_id: SOURCE_SCHEMA_ID.into(),
        schema_version: SCHEMA_VERSION,
        sources: sources
            .iter()
            .map(|s| s.encode(&mut context))
            .collect::<Result<_, _>>()?,
    };
    let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    preflight::check(&bytes, limits)?;
    Ok(bytes)
}
/// `expected` comes from the already checked Manifest ResourceRecord. Callers
/// also verify every program type/signature source against the returned anchors.
pub fn decode_source_metadata(
    bytes: &[u8],
    expected: FrozenResourceRef,
    limits: ProgramCodecLimits,
) -> Result<Vec<DefinitionSourceKey>, String> {
    preflight::check(bytes, limits)?;
    let data: SourceEnvelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if data.schema_id != SOURCE_SCHEMA_ID || data.schema_version != SCHEMA_VERSION {
        return Err("unsupported Blueprint source metadata schema".into());
    }
    let mut context = crate::decode_context(limits);
    let sources = Vec::<DefinitionSourceKey>::decode(data.sources, &mut context)?;
    validate(&sources, expected)?;
    Ok(sources)
}
