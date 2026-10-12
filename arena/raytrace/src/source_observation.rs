//! Borrowed source observations. No clocks, allocations or retained source data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SourcePhase {
    Load,
    ModelPreparation,
    BoundedSourceRead,
    ToolHashAndProfile,
    CacheCheck,
    NodeChild,
    ConvertedRead,
    CachePublish,
    CanonicalImport,
    SourceMetadata,
    Projection,
    VerifiedPrimitiveDecode,
    VerifiedTextureDecode,
    TraceAdaptation,
    BuiltinScene,
    Composition,
    EnvironmentRead,
    EnvironmentDecode,
    RasterPreparation,
}
impl SourcePhase {
    pub const COUNT: usize = 19;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Load,
        Self::ModelPreparation,
        Self::BoundedSourceRead,
        Self::ToolHashAndProfile,
        Self::CacheCheck,
        Self::NodeChild,
        Self::ConvertedRead,
        Self::CachePublish,
        Self::CanonicalImport,
        Self::SourceMetadata,
        Self::Projection,
        Self::VerifiedPrimitiveDecode,
        Self::VerifiedTextureDecode,
        Self::TraceAdaptation,
        Self::BuiltinScene,
        Self::Composition,
        Self::EnvironmentRead,
        Self::EnvironmentDecode,
        Self::RasterPreparation,
    ];
    pub const fn index(self) -> usize {
        self as usize
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::ModelPreparation => "model_preparation",
            Self::BoundedSourceRead => "bounded_source_read",
            Self::ToolHashAndProfile => "tool_hash_and_profile",
            Self::CacheCheck => "cache_check",
            Self::NodeChild => "node_child",
            Self::ConvertedRead => "converted_read",
            Self::CachePublish => "cache_publish",
            Self::CanonicalImport => "canonical_import",
            Self::SourceMetadata => "source_metadata",
            Self::Projection => "projection",
            Self::VerifiedPrimitiveDecode => "verified_primitive_decode",
            Self::VerifiedTextureDecode => "verified_texture_decode",
            Self::TraceAdaptation => "trace_adaptation",
            Self::BuiltinScene => "builtin_scene",
            Self::Composition => "composition",
            Self::EnvironmentRead => "environment_read",
            Self::EnvironmentDecode => "environment_decode",
            Self::RasterPreparation => "raster_preparation",
        }
    }
}
/// HandledUnavailable closes only an independently unavailable raster preview;
/// it does not grant successful raster rendering or successful decoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceOutcome {
    Success,
    HandledUnavailable,
}
/// Successful scopes end explicitly. Unhandled errors/cancellation leave scopes
/// open; the Host must not describe them as completed preparation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceEvent {
    Begin(SourcePhase),
    End(SourcePhase, SourceOutcome),
}
#[inline]
pub fn emit(observer: Option<&dyn Fn(SourceEvent)>, event: SourceEvent) {
    if let Some(observer) = observer {
        observer(event);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phase_indices_and_names_are_fixed_and_complete() {
        for (index, phase) in SourcePhase::ALL.into_iter().enumerate() {
            assert_eq!(phase.index(), index);
            assert!(!phase.name().is_empty());
            assert!(
                SourcePhase::ALL[..index]
                    .iter()
                    .all(|other| other.name() != phase.name())
            );
        }
        assert!(!std::mem::needs_drop::<SourceEvent>());
        emit(None, SourceEvent::Begin(SourcePhase::Load));
    }
}
