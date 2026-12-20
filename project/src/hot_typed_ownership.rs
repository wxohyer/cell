//! Core ownership following a successful native typed A. No domain tags,
//! revision/authority decisions or credit from another preparation scope.
use super::*;
#[cfg(test)]
use super::result_allocation;
#[cfg(test)]
use crate::domain_preparation::{charge, checked_mul as mul, checked_sum as sum};
use crate::reference_format::native_allocation::Native;
#[cfg(test)]
use std::mem::size_of;

fn overflow() -> ProjectCommandError {
    refs::budget("hot typed ownership overflow")
}

// Only fresh asset-scoped domain.edit/asset.view requirements are built here.
// charge the initial scope plus intermediate child construction, final vec
// growth, the sort/dedup and subsequent Entry/review requirement copies.
pub(super) fn requirements(count: usize) -> Result<u64, ProjectCommandError> {
    let measure = || {
        let mut row = Native(0);
        row.vector::<String>(8)?;
        row.text("project.domain.edit")?;
        row.text("project")?;
        row.text("asset")?;
        row.add(
            2 * (db::ProjectId::PREFIX.len() + db::AssetId::PREFIX.len() + 2 * 37) as u64 + 2 * 64,
        )?;
        let mut total = Native(0);
        total.vector::<crate::AuthorizationRequirement>(count.checked_mul(2)?.checked_add(4)?)?;
        total.tree::<crate::AuthorizationRequirement, ()>(count)?;
        total.add(row.0.checked_mul(count as u64)?.checked_mul(4)?)?;
        Some(total.0)
    };
    measure().ok_or_else(overflow)
}

/// Measured raw Delta/Diffs were charged in A. This bill is for *other*
/// ownership: actual command label/domain, references, producer, immutable
/// change shell, history wrapper, preview/result/receipt and their native clones.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn reserve(
    applied: &crate::ProjectDomainDeltaResult,
    request: &ProjectSessionEditRequest,
    body: &dyn crate::ProjectDomainWorkingState,
    domain: &str,
    profile: crate::ProjectDomainPersistenceDescriptor,
    request_bytes: u64,
    sparse: Option<&refs::FrozenResourceSource>,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    // The actual delta and Diffs were walked inside the original A. Prepay
    // independent borrowed sizing here before considering any Core allocation.
    b.work(request_bytes)?;
    let ProjectCommand::ApplySemanticAction {
        request: action, ..
    } = &request.command.command
    else {
        return Err(refs::invalid("hot typed original action absent"));
    };
    let forward = result_allocation::semantic_diff(&applied.diff)?;
    let req = result_allocation::action_request(action)?;
    let shell = crate::project_domain_delta_shell_upper_bound(
        domain,
        profile.working_schema,
        request.command.label.len(),
    )?;
    let auth = requirements(
        body.referenced_assets()
            .len()
            .checked_add(2)
            .ok_or_else(overflow)?,
    )?;
    let mut holders = Native(0);
    holders.vector::<ProjectChange>(2).ok_or_else(overflow)?;
    // Actual paths: stage.change -> changes -> result; wrap_reference_review
    // makes another preview; remember_edit_receipt clones the result. Each
    // clones only the selected forward Diff. The reverse stays in history.
    let results = mul(sum(&[forward.bytes, holders.0])?, 4)?;
    let mut stored =
        Native(size_of::<refs::StoredEntry>() as u64 + 2 * size_of::<usize>() as u64 + 64);
    for text in [domain, profile.working_schema, profile.canonical_codec] {
        stored.text(text).ok_or_else(overflow)?;
    }
    if let Some(proof) = sparse {
        // StateRoot/IndexRoot/ObjectRef carry fixed inline fields. A clone of
        // the validator's exact frozen source owns these three membership lists.
        for entries in [&proof.author, &proof.saved, &proof.related_images] {
            stored
                .vector::<refs::IndexMembership>(entries.len())
                .ok_or_else(overflow)?;
            for entry in entries {
                stored.text(&entry.key).ok_or_else(overflow)?;
                stored
                    .vector::<refs::ObjectRef>(entry.path.len())
                    .ok_or_else(overflow)?;
            }
        }
    }
    // Principal claims may contain arbitrarily long text. Count the actual map
    // keys in the bounded borrowed serializer instead of mistaking long text
    // for a large number of BTree nodes. Include the envelope keys as slack.
    let mut count = Count {
        bytes: 0,
        cap: request_bytes,
    };
    let mut keys = 0usize;
    let principal_ctx = &request.command.principal;
    serde::Serialize::serialize(
        principal_ctx,
        &mut serde_json::Serializer::with_formatter(&mut count, Keys(&mut keys)),
    )
    .map_err(|_| refs::budget("hot typed principal exceeds request"))?;
    let mut principal = Native(count.bytes);
    principal
        .tree::<String, String>(keys)
        .ok_or_else(overflow)?;
    principal
        .tree::<cell_permission::RoleId, ()>(principal_ctx.roles().count())
        .ok_or_else(overflow)?;
    principal
        .tree::<cell_permission::GroupId, ()>(principal_ctx.groups().count())
        .ok_or_else(overflow)?;
    principal.add(mul(keys as u64, 64)?).ok_or_else(overflow)?;
    let request_clone = sum(&[
        size_of::<ProjectSessionEditRequest>() as u64,
        req.bytes,
        principal.0,
        request.command.label.len() as u64,
        64,
    ])?;
    // Candidate and accepted receipt each clone the request. Owned task capture
    // was independently admitted before prepare, and conveys no credit here.
    let fixed = sum(&[
        size_of::<crate::ProjectSessionEditResult>() as u64,
        size_of::<crate::ProjectCommandPreview>() as u64,
        crate::entry_origin::EntryOrigin::charge() as u64,
        size_of::<refs::Entry>() as u64,
        request.command.label.len() as u64 + 64, // encoded history Entry also clones its label
        3 * 64,
    ])?;
    let owned = sum(&[
        shell,
        results,
        mul(auth, 4)?,
        stored.0,
        mul(request_clone, 2)?,
        fixed,
    ])?;
    charge(b, sum(&[owned, forward.work, req.work])?, owned, owned)
}

#[cfg(test)]
struct Keys<'a>(&'a mut usize);
#[cfg(test)]
impl serde_json::ser::Formatter for Keys<'_> {
    fn begin_object_key<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        *self.0 = self
            .0
            .checked_add(1)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        serde_json::ser::CompactFormatter.begin_object_key(writer, first)
    }
}

#[cfg(test)]
struct Count {
    bytes: u64,
    cap: u64,
}
#[cfg(test)]
impl std::io::Write for Count {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes = self
            .bytes
            .checked_add(buf.len() as u64)
            .filter(|v| *v <= self.cap)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The retained delivery serializes exactly one result and root identity
/// (UUIDs, revisions, cursor, scalar history, no author body/diagnostics).
/// Use the just encoded actual forward changes, allowing Vec geometric growth
/// and fixed metadata, before any delivery clone/encode or author acceptance.
#[cfg(test)]
pub(crate) fn reserve_delivery(
    forward_wire: u64,
    domain: &str,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let mut root = Native(0);
    root.tree::<db::AssetId, crate::ProjectWorkingCopy>(1)
        .ok_or_else(overflow)?;
    root.vector::<crate::ProjectAcceptedAuthorRoot>(1)
        .ok_or_else(overflow)?;
    root.text(domain).ok_or_else(overflow)?;
    // Result envelope, root metadata and hash inputs: ID text/keys, scalar
    // numbers (<=20 bytes each), and the zero diagnostics list fit in 2 KiB.
    let wire = sum(&[forward_wire, 2048])?;
    let peak = sum(&[mul(wire, 4)?, root.0])?;
    charge(b, mul(peak, 2)?, peak, peak)
}
