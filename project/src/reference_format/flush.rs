use super::{Budget, ObjectBatch, ObjectRef, Result, Role, codec, require};
use db::BlobId;
use cell_storage::AsyncStorage;

pub(crate) async fn read_mixed<
    S: AsyncStorage,
    T: serde::de::DeserializeOwned + serde::Serialize,
>(
    storage: &S,
    objects: &ObjectBatch,
    r: &ObjectRef,
    project: db::ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    r.check(project, role)?;
    if let Some(bytes) = objects.objects.get(&r.digest) {
        b.visit()?;
        b.work(bytes.len() as u64)?;
        require(
            bytes.len() as u64 == r.length && BlobId::for_bytes(bytes) == r.digest,
            "frozen object original bytes",
        )?;
        codec::decode_envelope(bytes, project, role, b)
    } else {
        codec::read(storage, r, project, role, b).await
    }
}
