use cell_id::{
    IdError, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator, TypedCellId, define_id,
};

define_id!(pub struct ProjectId("project"));
define_id!(pub struct AssetId("asset"));

#[test]
fn downstream_crate_can_declare_and_generate_typed_ids() {
    let mut generator = SequenceIdGenerator::new(42);
    let project = generator.generate::<ProjectId>();
    let asset = generator.generate::<AssetId>();

    assert_eq!(ProjectId::PREFIX, <ProjectId as TypedCellId>::PREFIX);
    assert!(project.to_string().starts_with("project:"));
    assert!(asset.to_string().starts_with("asset:"));
    assert!(matches!(
        project.to_string().parse::<AssetId>(),
        Err(IdError::UnexpectedPrefix { .. })
    ));
}

#[test]
fn downstream_serde_and_namespaced_derivation_roundtrip() {
    let namespace = SequenceIdGenerator::default().generate::<ProjectId>();
    let generator = NamespacedIdGenerator::new(namespace.into_raw());
    let asset = generator.derive::<AssetId>("legacy-asset-7");
    let json = serde_json::to_string(&asset).unwrap();

    assert_eq!(serde_json::from_str::<AssetId>(&json).unwrap(), asset);
    assert_eq!(generator.derive::<AssetId>("legacy-asset-7"), asset);
}
