use super::*;
struct OwnedSource {
    rest: Source,
    models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    owner_override: Option<Arc<ModelAsset>>,
    materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
    textures: BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    material_override: Option<Arc<MaterialAsset>>,
    texture_override: Option<Arc<TextureAsset>>,
}
impl OwnedSource {
    fn new(mut source: Source) -> Self {
        Self {
            models: std::mem::take(&mut source.models)
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
            materials: std::mem::take(&mut source.materials)
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
            textures: std::mem::take(&mut source.textures)
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
            rest: source,
            owner_override: None,
            material_override: None,
            texture_override: None,
        }
    }
}
impl SceneRenderSource for OwnedSource {
    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.rest.resource_demand()
    }
    fn material_owner(&self, v: ResourceVersion) -> Option<SourceMaterialOwner> {
        self.material_override
            .as_ref()
            .or_else(|| self.materials.get(&v))
            .cloned()
            .map(SourceMaterialOwner::Plain)
    }
    fn texture_owner(&self, v: ResourceVersion) -> Option<SourceTextureOwner> {
        self.texture_override
            .as_ref()
            .or_else(|| self.textures.get(&v))
            .cloned()
            .map(SourceTextureOwner::Plain)
    }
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
        self.materials.get(&v).map(Arc::as_ref)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        self.textures.get(&v).map(Arc::as_ref)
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

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn immutable_material_texture_owners_reuse_and_requalify_actual_pixels() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (raw, projection, _, _) = fixture(1);
    let mut source = OwnedSource::new(raw);
    let mat = *source.materials.keys().next().unwrap();
    let tex = *source.textures.keys().next().unwrap();
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    renderer.update(&projection, &source).unwrap();
    complete(&ctx).await;
    let output = target(&ctx);
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let original = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    let initial = renderer.preparation_stats();
    for _ in 0..12 {
        renderer.update(&projection, &source).unwrap();
    }
    let warm = renderer.preparation_stats();
    assert_eq!(
        warm.material_metadata_validations,
        initial.material_metadata_validations
    );
    assert_eq!(
        warm.texture_descriptors_validated,
        initial.texture_descriptors_validated
    );
    assert_eq!(warm.texture_fingerprints, initial.texture_fingerprints);
    assert_eq!(
        warm.material_signature_bytes,
        initial.material_signature_bytes
    );
    assert_eq!(warm.material_owner_hits - initial.material_owner_hits, 12);
    assert_eq!(warm.texture_owner_hits - initial.texture_owner_hits, 12);
    assert_eq!(
        warm.material_signature_hits - initial.material_signature_hits,
        12
    );
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        original
    );
    let material = source.materials.remove(&mat).unwrap();
    assert!(
        renderer.update(&projection, &source).is_err(),
        "cache does not replace current material presence"
    );
    source.materials.insert(mat, material);
    let texture = source.textures.remove(&tex).unwrap();
    assert!(
        renderer.update(&projection, &source).is_err(),
        "cache does not replace current texture presence"
    );
    source.textures.insert(tex, texture);
    // A replacement allocation under the same exact version must revalidate and change pixels.
    let weak_material = Arc::downgrade(&source.materials[&mat]);
    let MaterialModel::Unlit { color } =
        &mut Arc::make_mut(source.materials.get_mut(&mat).unwrap()).model
    else {
        panic!()
    };
    color[0] = 0.25;
    renderer.update(&projection, &source).unwrap();
    let tinted = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_ne!(tinted, original);
    assert!(
        weak_material.upgrade().is_none(),
        "replaced proof owner must retire"
    );
    assert_eq!(
        renderer.preparation_stats().material_metadata_validations,
        warm.material_metadata_validations + 1
    );
    let accepted = source.materials[&mat].clone();
    let MaterialModel::Unlit { color } =
        &mut Arc::make_mut(source.materials.get_mut(&mat).unwrap()).model
    else {
        panic!()
    };
    color[0] = f64::NAN;
    let unchanged = renderer.stats();
    assert!(renderer.update(&projection, &source).is_err());
    assert_eq!(renderer.stats(), unchanged);
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        tinted
    );
    source.materials.insert(mat, accepted);
    // Fixed material revision, floating texture head: change both exact version and owner.
    let mut ids = SequenceIdGenerator::new(9_900_000);
    let next = ResourceVersion {
        asset: tex.asset,
        revision: ids.generate(),
    };
    let mut texture = source.textures[&tex].as_ref().clone();
    let green = [10u8, 220, 20, 255].repeat(64 * 64);
    texture.blocks[0].blob = BlobId::for_bytes(&green);
    let prepared = Arc::new(
        texture
            .decode_verified_mips(1024 * 1024, |_| Some(green.as_slice()))
            .unwrap(),
    );
    source.textures.insert(next, Arc::new(texture));
    source.rest.verified_mips.insert(next, prepared);
    source.rest.heads.insert(tex.asset, next);
    let before_float = renderer.preparation_stats();
    renderer.update(&projection, &source).unwrap();
    let green_pixels = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_ne!(green_pixels, tinted);
    assert!(
        renderer.preparation_stats().material_signature_bytes
            > before_float.material_signature_bytes
    );
    // Same texture version with different bytes also invalidates the physical material key.
    let weak_texture = Arc::downgrade(&source.textures[&next]);
    let blue = [10u8, 20, 220, 255].repeat(64 * 64);
    let texture = Arc::make_mut(source.textures.get_mut(&next).unwrap());
    texture.blocks[0].blob = BlobId::for_bytes(&blue);
    let prepared = Arc::new(
        texture
            .decode_verified_mips(1024 * 1024, |_| Some(blue.as_slice()))
            .unwrap(),
    );
    source.rest.verified_mips.insert(next, prepared);
    let before_replace = renderer.preparation_stats();
    renderer.update(&projection, &source).unwrap();
    let blue_pixels = pixels(&ctx, &renderer, &mut view, &output, camera()).await;
    assert_ne!(green_pixels, blue_pixels);
    assert!(weak_texture.upgrade().is_none());
    let after_replace = renderer.preparation_stats();
    assert_eq!(
        after_replace.texture_descriptors_validated,
        before_replace.texture_descriptors_validated + 1
    );
    assert_eq!(
        after_replace.texture_fingerprints,
        before_replace.texture_fingerprints + 1
    );
    assert!(after_replace.material_signature_bytes > before_replace.material_signature_bytes);
    // A fresh invalid texture owner cannot be accepted from a previously resident GPU entry.
    let accepted = source.textures[&next].clone();
    Arc::make_mut(source.textures.get_mut(&next).unwrap()).mips[0].width = 0;
    let unchanged = renderer.stats();
    assert!(renderer.update(&projection, &source).is_err());
    assert_eq!(renderer.stats(), unchanged);
    source.textures.insert(next, accepted);
    // The immutable owner alone cannot reuse a CPU material prepared for another demand.
    source.rest.demand = cell_3d::display::ResourceDemand::FLAT;
    let before_demand = renderer.preparation_stats();
    renderer.update(&projection, &source).unwrap();
    assert_eq!(renderer.stats().textures, 0);
    assert_eq!(
        renderer.preparation_stats().material_metadata_validations,
        before_demand.material_metadata_validations + 1
    );
    source.rest.demand = cell_3d::display::ResourceDemand::FULL;
    renderer.update(&projection, &source).unwrap();
    assert_eq!(
        pixels(&ctx, &renderer, &mut view, &output, camera()).await,
        blue_pixels
    );
    // A hot material proof cannot suppress current primitive UV qualification.
    let model = source.models.values_mut().next().unwrap();
    Arc::make_mut(model).meshes[0].primitives[0]
        .texcoords
        .clear();
    assert!(renderer.update(&projection, &source).is_err());
    let weak_material = Arc::downgrade(&source.materials[&mat]);
    let weak_texture = Arc::downgrade(&source.textures[&next]);
    source.materials.clear();
    source.textures.clear();
    renderer.cancel_streamed_update();
    renderer
        .update(&SceneProjection::default(), &source)
        .unwrap();
    renderer
        .update(&SceneProjection::default(), &source)
        .unwrap();
    assert!(
        weak_material.upgrade().is_none(),
        "unused material proof must retire"
    );
    assert!(
        weak_texture.upgrade().is_none(),
        "unused texture proof must retire"
    );
    eprintln!(
        "MATERIAL_TEXTURE_PREPARATION initial={initial:?} warm={warm:?} after_replace={after_replace:?}"
    );
    assert!(scope.pop().await.is_none(), "GPU validation error");
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn immutable_material_texture_owners_reuse_and_requalify_actual_pixels_native() {
    pollster::block_on(immutable_material_texture_owners_reuse_and_requalify_actual_pixels());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn material_texture_owner_mismatch_and_borrowed_fallback_remain_checked() {
    let ctx = context().await;
    let (raw, projection, _, _) = fixture(1);
    let mut source = OwnedSource::new(raw);
    let mat = *source.materials.keys().next().unwrap();
    let tex = *source.textures.keys().next().unwrap();
    let mut wrong = source.materials[&mat].as_ref().clone();
    wrong.double_sided = !wrong.double_sided;
    source.material_override = Some(Arc::new(wrong));
    let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
    assert!(
        renderer.update(&projection, &source).is_err(),
        "foreign owner cannot seal the actual material borrow"
    );
    source.material_override = None;
    let mut wrong = source.textures[&tex].as_ref().clone();
    wrong.mips[0].width = 32;
    wrong.mips[0].height = 128;
    source.texture_override = Some(Arc::new(wrong));
    assert!(
        renderer.update(&projection, &source).is_err(),
        "foreign owner cannot seal the actual texture borrow"
    );
    source.texture_override = None;
    let (borrowed, projection, _, _) = fixture(1);
    let mut borrowed_renderer = StaticSceneRenderer::new(&ctx, Default::default());
    let before = borrowed_renderer.preparation_stats();
    borrowed_renderer
        .begin_streamed_update(&projection, &borrowed)
        .unwrap();
    borrowed_renderer
        .update_streamed_projection(&projection, &borrowed)
        .unwrap();
    let after = borrowed_renderer.preparation_stats();
    assert_eq!(
        after.material_metadata_validations - before.material_metadata_validations,
        2
    );
    assert_eq!(
        after.texture_descriptors_validated - before.texture_descriptors_validated,
        2
    );
    assert_eq!(after.texture_fingerprints - before.texture_fingerprints, 2);
    assert_eq!(after.material_owner_hits - before.material_owner_hits, 0);
    assert_eq!(after.texture_owner_hits - before.texture_owner_hits, 0);
    assert_eq!(
        after.material_signature_hits - before.material_signature_hits,
        0
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn material_texture_owner_mismatch_and_borrowed_fallback_remain_checked_native() {
    pollster::block_on(material_texture_owner_mismatch_and_borrowed_fallback_remain_checked());
}
