//! Effect codec adapter to the single bounded/duplicate-rejecting 3D JSON preflight.
use crate::{
    asset::{AssetResult, MAX_ANIMATION_DESCRIPTOR_BYTES},
    bounded_json::{self, JsonLimits},
};
pub fn validate_json(bytes: &[u8]) -> AssetResult<()> {
    bounded_json::validate(
        bytes,
        JsonLimits {
            max_bytes: MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
            max_depth: 32,
            max_values: usize::MAX,
            max_text_bytes: bytes.len(),
            max_string_bytes: bytes.len(),
            max_object_entries: usize::MAX,
            max_array_entries: usize::MAX,
            named_arrays: &[],
        },
    )
}
