//! Scoped metadata validation. Immutable borrows prevent stale proofs after author data changes.

use super::*;

/// An immutable document whose complete envelope and metadata have passed validation.
/// This is not a proof about any blob: every supplied blob still requires its length, digest and
/// all typed uses to be checked. It owns no author data and cannot outlive the borrowed document.
pub struct ValidatedAssetDocument<'a> {
    document: &'a AssetDocument,
    model_uses: Option<super::model::ModelBlobUses<'a>>,
}

/// Complete metadata proof retained with its exact immutable allocation across loader batches.
/// It proves neither payload bytes nor Project permission. Replacing/mutating another Arc does
/// not change this owner; every role still receives typed validation through a scoped borrow.
pub struct OwnedValidatedAssetDocument {
    document: std::sync::Arc<AssetDocument>,
    model_uses: Option<super::model::ModelBlobUseIndex>,
}
impl OwnedValidatedAssetDocument {
    pub fn new(document: std::sync::Arc<AssetDocument>) -> AssetResult<Self> {
        document.validate()?;
        let model_uses = match &document.data {
            AssetData::Model(model) => Some(super::model::ModelBlobUseIndex::new(model)),
            _ => None,
        };
        Ok(Self {
            document,
            model_uses,
        })
    }
    pub fn scoped(&self) -> ValidatedAssetDocument<'_> {
        ValidatedAssetDocument {
            document: &self.document,
            model_uses: match (&self.document.data, &self.model_uses) {
                (AssetData::Model(model), Some(index)) => {
                    Some(super::model::ModelBlobUses::with_index(model, index))
                }
                _ => None,
            },
        }
    }
}

impl AssetDocument {
    pub fn validated(&self) -> AssetResult<ValidatedAssetDocument<'_>> {
        self.validate()?;
        Ok(ValidatedAssetDocument {
            document: self,
            model_uses: match &self.data {
                AssetData::Model(model) => Some(super::model::ModelBlobUses::new(model)),
                _ => None,
            },
        })
    }
}

impl ValidatedAssetDocument<'_> {
    /// Check the exact role/length/digest manifest against the validated descriptor.
    pub fn validate_blob_manifest(&self, blobs: &[BlobReference]) -> AssetResult<()> {
        self.document.validate_blob_manifest_contents(blobs)
    }

    /// Check this blob's identity and every typed use, without rechecking the unchanged metadata.
    pub fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        self.document.validate_blob_identity(role, bytes)?;
        if let Some(uses) = &self.model_uses {
            uses.validate_blob(role, bytes)?;
        }
        if let AssetData::Texture(texture) = &self.document.data {
            texture.validate_blob_contents(role, bytes)?;
        }
        Ok(())
    }
}

/// A model whose complete metadata has passed validation for a batch of primitive decodes.
/// Blob contents and output budgets are still checked by each decode. The exclusive prohibition
/// on mutation comes from the lifetime of the immutable model borrow, not a persisted cache flag.
pub struct ValidatedModelAsset<'a> {
    model: &'a ModelAsset,
    uses: super::model::ModelBlobUses<'a>,
}

impl ModelAsset {
    pub fn validated(&self) -> AssetResult<ValidatedModelAsset<'_>> {
        self.validate()?;
        Ok(ValidatedModelAsset {
            model: self,
            uses: super::model::ModelBlobUses::new(self),
        })
    }
}

impl ValidatedModelAsset<'_> {
    pub fn decode_verified_primitive<'a>(
        &self,
        primitive: &LocalId,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<VerifiedPrimitive> {
        Ok(VerifiedPrimitive::from_checked(
            self.model.primitive_fingerprint(primitive)?,
            self.decode_primitive(primitive, max_output_bytes, block)?,
        ))
    }
    pub fn decode_primitive<'a>(
        &self,
        primitive: &LocalId,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<DecodedPrimitive> {
        self.model
            .decode_primitive_validated(primitive, max_output_bytes, block, |role, bytes| {
                self.uses.validate_blob(role, bytes)
            })
    }
}

/// Content identity proved by hashing one retained immutable Arc allocation. Retaining the
/// original prevents address reuse; Arc::make_mut creates a different allocation instead.
#[derive(Clone, Debug)]
pub struct VerifiedBlob {
    bytes: std::sync::Arc<[u8]>,
    digest: db::BlobId,
    len: u64,
}
impl VerifiedBlob {
    pub fn verify(bytes: &std::sync::Arc<[u8]>, expected: db::BlobId) -> AssetResult<Self> {
        if db::BlobId::for_bytes(bytes) != expected {
            return Err(AssetError::Invalid("blob content digest"));
        }
        Ok(Self {
            bytes: bytes.clone(),
            digest: expected,
            len: bytes.len() as u64,
        })
    }
    pub fn digest(&self) -> db::BlobId {
        self.digest
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn matches(&self, bytes: &std::sync::Arc<[u8]>) -> bool {
        self.len == bytes.len() as u64 && std::sync::Arc::ptr_eq(&self.bytes, bytes)
    }
}
impl ValidatedAssetDocument<'_> {
    /// Identity has already been hashed for this exact retained allocation. Descriptor role,
    /// length, digest and all typed uses remain checked; proofs never authorize project IO.
    pub fn validate_proven_blob(&self, role: &str, proof: &VerifiedBlob) -> AssetResult<()> {
        let block = self
            .document
            .blobs()
            .iter()
            .find(|b| b.role == role)
            .ok_or(AssetError::Invalid("unknown blob role"))?;
        if block.blob != proof.digest || block.len != proof.len {
            return Err(AssetError::Invalid("blob length or digest"));
        }
        if let Some(uses) = &self.model_uses {
            uses.validate_blob(role, &proof.bytes)?;
        }
        if let AssetData::Texture(texture) = &self.document.data {
            texture.validate_blob_contents(role, &proof.bytes)?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod blob_proof_tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn proof_retains_original_allocation_and_cannot_follow_make_mut() {
        let mut bytes: Arc<[u8]> = Arc::from([1, 2, 3, 4]);
        let proof = VerifiedBlob::verify(&bytes, db::BlobId::for_bytes(&bytes)).unwrap();
        assert_eq!(Arc::strong_count(&bytes), 2);
        assert!(proof.matches(&bytes));
        Arc::make_mut(&mut bytes)[0] = 9;
        assert!(!proof.matches(&bytes));
        assert_eq!(proof.bytes.as_ref(), &[1, 2, 3, 4]);
    }
    #[test]
    fn proof_rejects_wrong_digest_and_cannot_match_a_replacement_allocation() {
        let bytes: Arc<[u8]> = Arc::from([1, 2, 3, 4]);
        assert!(VerifiedBlob::verify(&bytes, db::BlobId::for_bytes(&[0])).is_err());
        let proof = VerifiedBlob::verify(&bytes, db::BlobId::for_bytes(&bytes)).unwrap();
        drop(bytes);
        let replacement: Arc<[u8]> = Arc::from([1, 2, 3, 4]);
        assert!(!proof.matches(&replacement));
        assert_eq!(proof.bytes.as_ref(), replacement.as_ref());
    }
    #[test]
    fn same_content_proof_does_not_skip_new_descriptor_typed_bounds() {
        let bytes: Arc<[u8]> = Arc::from([0u8; 24]);
        let digest = db::BlobId::for_bytes(&bytes);
        let id = |s: &str| LocalId::new(s).unwrap();
        let stream = |format, count, stride, offset, len| TypedStream {
            format,
            count,
            stride,
            chunks: vec![BlobSpan {
                role: "geometry".into(),
                offset,
                len,
            }],
        };
        let primitive = MeshPrimitive {
            id: id("p"),
            positions: stream(ElementFormat::F32x3, 1, 12, 0, 12),
            normals: None,
            tangents: None,
            texcoords: vec![],
            colors: None,
            indices: stream(ElementFormat::U32, 3, 4, 12, 12),
            material_slot: None,
            joints: None,
            weights: None,
            bounds: Bounds {
                min: [-1.; 3],
                max: [1.; 3],
            },
        };
        let document = AssetDocument::new(AssetData::Model(ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            nodes: vec![ModelNode {
                id: id("n"),
                name: "proof".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(id("m")),
            }],
            meshes: vec![ModelMesh {
                id: id("m"),
                primitives: vec![primitive],
            }],
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: digest,
                len: 24,
            }],
            material_slots: vec![],
            lighting: None,
            skinning: None,
            thumbnail_view: Default::default(),
        }));
        let proof = VerifiedBlob::verify(&bytes, digest).unwrap();
        document
            .validated()
            .unwrap()
            .validate_proven_blob("geometry", &proof)
            .unwrap();
        let mut allocation = Arc::new(document.clone());
        let original = Arc::downgrade(&allocation);
        let retained = OwnedValidatedAssetDocument::new(allocation.clone()).unwrap();
        let AssetData::Model(replacement) = &mut Arc::make_mut(&mut allocation).data else {
            unreachable!()
        };
        replacement.meshes[0].primitives[0].bounds = Bounds {
            min: [1.; 3],
            max: [2.; 3],
        };
        retained
            .scoped()
            .validate_proven_blob("geometry", &proof)
            .unwrap();
        assert!(
            OwnedValidatedAssetDocument::new(allocation.clone())
                .unwrap()
                .scoped()
                .validate_proven_blob("geometry", &proof)
                .is_err(),
            "a new allocation cannot inherit an old owner's typed bounds proof"
        );
        assert!(original.upgrade().is_some());
        drop(retained);
        assert!(
            original.upgrade().is_none(),
            "the proof owns only its exact document allocation"
        );
        let mut other = document.clone();
        let AssetData::Model(model) = &mut other.data else {
            unreachable!()
        };
        model.meshes[0].primitives[0].bounds = Bounds {
            min: [1.; 3],
            max: [2.; 3],
        };
        let validated = other.validated().unwrap();
        assert!(validated.validate_proven_blob("geometry", &proof).is_err());
        assert!(
            document
                .validated()
                .unwrap()
                .validate_proven_blob("wrong-role", &proof)
                .is_err()
        );
    }
}
