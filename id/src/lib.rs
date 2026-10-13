mod cell_id;
mod error;
mod generator;
mod typed;

pub use cell_id::CellId;
pub use error::IdError;
#[cfg(feature = "system-generator")]
pub use generator::SystemIdGenerator;
pub use generator::{IdGenerator, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
pub use typed::{
    TypedCellId, deserialize_typed_id, display_typed_id, parse_typed_id, serialize_typed_id,
};

#[doc(hidden)]
pub mod __private {
    pub use serde;
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "system-generator")]
    use std::collections::HashSet;

    use super::*;
    use uuid::{Uuid, Version};

    define_id!(pub struct AssetId("asset"));
    define_id!(pub struct NodeId("bpnode"));

    #[cfg(feature = "system-generator")]
    #[test]
    fn system_generator_produces_ordered_v7_ids() {
        let mut generator = SystemIdGenerator;
        let first = generator.next_raw();
        let second = generator.next_raw();

        assert_eq!(first.as_uuid().get_version(), Some(Version::SortRand));
        assert!(first < second);
    }

    #[test]
    fn sequence_generator_is_non_nil_and_repeatable() {
        let mut left = SequenceIdGenerator::new(7);
        let mut right = SequenceIdGenerator::new(7);

        assert_eq!(left.next_raw(), right.next_raw());
        assert_eq!(left.next_raw(), right.next_raw());
        assert!(!left.next_raw().as_uuid().is_nil());
    }

    #[test]
    fn typed_ids_include_and_validate_prefixes() {
        let mut generator = SequenceIdGenerator::default();
        let asset = generator.generate::<AssetId>();
        let node = generator.generate::<NodeId>();
        let text = asset.to_string();

        assert_eq!(AssetId::PREFIX, "asset");
        assert_eq!(NodeId::PREFIX, "bpnode");
        assert!(text.starts_with("asset:"));
        assert_eq!(text.parse::<AssetId>().unwrap(), asset);
        assert_eq!(AssetId::from_raw(asset.into_raw()), asset);
        assert_eq!(AssetId::from_bytes(asset.to_bytes()).unwrap(), asset);
        assert_eq!(NodeId::from_raw(node.into_raw()), node);
        assert_eq!(NodeId::from_bytes(node.to_bytes()).unwrap(), node);
        assert_eq!(node.as_raw(), TypedCellId::as_raw(&node));
        assert!(matches!(
            text.parse::<NodeId>(),
            Err(IdError::UnexpectedPrefix { .. })
        ));
        assert!(matches!(
            asset.as_raw().to_string().parse::<AssetId>(),
            Err(IdError::MissingPrefix { .. })
        ));
    }

    #[test]
    fn human_readable_serde_preserves_type_prefix() {
        let mut generator = SequenceIdGenerator::default();
        let id = generator.generate::<AssetId>();
        let json = serde_json::to_string(&id).unwrap();

        assert!(json.contains("asset:"));
        assert_eq!(serde_json::from_str::<AssetId>(&json).unwrap(), id);
    }

    #[test]
    fn raw_bytes_roundtrip_and_nil_is_rejected() {
        let mut generator = SequenceIdGenerator::default();
        let id = generator.next_raw();

        assert_eq!(CellId::from_bytes(id.to_bytes()).unwrap(), id);
        assert_eq!(CellId::from_bytes([0; 16]), Err(IdError::Nil));
        assert_eq!(CellId::try_from_uuid(Uuid::nil()), Err(IdError::Nil));
    }

    #[test]
    fn namespaced_derivation_is_stable_and_typed() {
        let namespace = SequenceIdGenerator::default().next_raw();
        let generator = NamespacedIdGenerator::new(namespace);

        let first = generator.derive::<AssetId>("legacy:42");
        let second = generator.derive::<AssetId>("legacy:42");
        let other = generator.derive::<AssetId>("legacy:43");

        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(first.as_raw().as_uuid().get_version(), Some(Version::Sha1));
    }

    #[cfg(feature = "system-generator")]
    #[test]
    fn generated_batch_contains_no_duplicates() {
        let mut generator = SystemIdGenerator;
        let mut values = HashSet::new();

        for _ in 0..10_000 {
            assert!(values.insert(generator.next_raw()));
        }
    }
}
