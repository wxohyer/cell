use super::*;
struct OwnedSource {
    rest: Source,
    models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    owner_override: Option<Arc<ModelAsset>>,
}
impl OwnedSource {
    fn new(mut source: Source) -> Self {
        Self {
            models: std::mem::take(&mut source.models)
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
            rest: source,
            owner_override: None,
        }
    }
}
impl SceneRenderSource for OwnedSource {
    fn model_owner(&self, v: ResourceVersion) -> Option<SourceModelOwner> {
        self.owner_override
            .as_ref()
            .or_else(|| self.models.get(&v))
            .cloned()
            .map(SourceModelOwner::Plain)
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        self.models.get(&v).map(Arc::as_ref)
    }
    fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.rest.decoded_primitive(k)
    }
    fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.rest.decoded_mips(v)
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        self.rest.material(v)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        self.rest.texture(v)
    }
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        self.rest.resolve(r)
    }
    fn block(&self, b: &DataBlock) -> Option<&[u8]> {
        self.rest.block(b)
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn immutable_models_reuse_prepare_but_changed_owners_revalidate() {
    let ctx = context().await;
    let (source, mut projection, _, _) = fixture(128);
    let mut source = OwnedSource::new(source);
    let version = projection.draws[0].geometry.model().unwrap().model;
    let weak = Arc::downgrade(&source.models[&version]);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let initial = renderer.preparation_stats();
    for n in 0..60 {
        projection.draws[0].world = world([1.; 3], [0., n as f64 * 0.001, 0.5]);
        renderer
            .update_streamed_projection(&projection, &source)
            .unwrap();
    }
    let warm = renderer.preparation_stats();
    assert_eq!(
        warm.model_metadata_validations,
        initial.model_metadata_validations
    );
    assert_eq!(warm.geometry_fingerprints, initial.geometry_fingerprints);
    assert_eq!(warm.decoded_source_queries, initial.decoded_source_queries);
    assert_eq!(
        warm.pending_decoded_reuses - initial.pending_decoded_reuses,
        60
    );
    source.models.remove(&version);
    assert!(
        renderer
            .update_streamed_projection(&projection, &source)
            .is_err(),
        "resident owner cannot replace authorized source presence"
    );
    source.models.insert(version, weak.upgrade().unwrap());
    let mut replacement = source.models[&version].as_ref().clone();
    replacement.nodes[0].name = "changed immutable metadata".into();
    source.models.insert(version, Arc::new(replacement));
    renderer
        .update_streamed_projection(&projection, &source)
        .unwrap();
    assert!(
        weak.upgrade().is_none(),
        "replaced owner must not remain in cache/pending data"
    );
    assert_eq!(
        renderer.preparation_stats().model_metadata_validations,
        warm.model_metadata_validations + 1
    );
    assert_eq!(
        renderer.preparation_stats().geometry_fingerprints,
        warm.geometry_fingerprints + 1
    );
    Arc::make_mut(source.models.get_mut(&version).unwrap()).meshes[0].primitives[0]
        .positions
        .count = 0;
    assert!(
        renderer
            .update_streamed_projection(&projection, &source)
            .is_err(),
        "same version with invalid replacement must fail"
    );
    renderer.cancel_streamed_update();
    renderer
        .update_streamed_projection(&SceneProjection::default(), &source)
        .unwrap();
    renderer
        .update_streamed_projection(&SceneProjection::default(), &source)
        .unwrap();
    let (borrowed, borrowed_projection, _, _) = fixture(1);
    let before_borrowed = renderer.preparation_stats();
    renderer
        .begin_streamed_update(&borrowed_projection, &borrowed)
        .unwrap();
    renderer
        .update_streamed_projection(&borrowed_projection, &borrowed)
        .unwrap();
    let after_borrowed = renderer.preparation_stats();
    assert_eq!(
        after_borrowed.model_metadata_validations - before_borrowed.model_metadata_validations,
        2
    );
    assert_eq!(
        after_borrowed.geometry_fingerprints - before_borrowed.geometry_fingerprints,
        2
    );
    let (raw, projection, _, _) = fixture(1);
    let mut mismatch = OwnedSource::new(raw);
    mismatch.owner_override = Some(Arc::new(triangle().0));
    assert!(
        renderer
            .begin_streamed_update(&projection, &mismatch)
            .is_err(),
        "owner must contain the exact borrowed model"
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn immutable_models_reuse_prepare_but_changed_owners_revalidate_native() {
    pollster::block_on(immutable_models_reuse_prepare_but_changed_owners_revalidate());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn changed_skeleton_context_cannot_reuse_verified_primitive() {
    let ctx = context().await;
    let (mut source, mut projection, _, _) = fixture(1);
    let (model, bytes, _) = skinned_triangle();
    let key = projection.draws[0]
        .geometry
        .model()
        .expect("skinned fixture uses an imported Model primitive")
        .clone();
    let decoded = Arc::new(
        model
            .decode_verified_primitive(&key.primitive, 1024 * 1024, |_| Some(bytes.as_slice()))
            .unwrap(),
    );
    source.models.insert(key.model, model);
    source.verified_primitives.insert(key.clone(), decoded);
    projection.draws[0].skin_palette = Some(vec![[[0.; 4]; 4]; 2]);
    let mut source = OwnedSource::new(source);
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer
        .begin_streamed_update(&projection, &source)
        .unwrap();
    let model = Arc::make_mut(source.models.get_mut(&key.model).unwrap());
    let skin = model.skinning.as_mut().unwrap();
    skin.skeleton.joints.truncate(1);
    skin.skeleton.parents.truncate(1);
    skin.skeleton.rest_pose.truncate(1);
    skin.bindings[0].joint_nodes.truncate(1);
    skin.bindings[0].inverse_bind.truncate(1);
    model.validate().unwrap();
    assert!(
        renderer
            .update_streamed_projection(&projection, &source)
            .is_err(),
        "identical primitive fingerprint is not proof of current skeleton joint range"
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn changed_skeleton_context_cannot_reuse_verified_primitive_native() {
    pollster::block_on(changed_skeleton_context_cannot_reuse_verified_primitive());
}
