//! Scoped metadata validation. Immutable borrows prevent stale proofs after author data changes.

use super::*;

/// An immutable document whose complete envelope and metadata have passed validation.
/// This is not a proof about any blob: every supplied blob still requires its length, digest and
/// all typed uses to be checked. It owns no author data and cannot outlive the borrowed document.
pub struct ValidatedAssetDocument<'a> {
    document: &'a AssetDocument,
    model_uses: Option<super::model::ModelBlobUses<'a>>,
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
