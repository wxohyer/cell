//! A Save can replace a Delta with a Full under the same ImageId. The Full
//! proves the live projection, but cannot recreate identities retired by the
//! original reducer. Only use the final, validated applied history, never Redo
//! or a same-content image belonging to another revision.
use super::*;
use crate::ProjectDomainWorkingState;
use crate::domain_preparation::transition_budget::transition_with_budget_and_validation;
use crate::history::reference_resource_save::canonical_typed_body;

struct Endpoint {
    image: ImageId,
    revision: u64,
    root: Arc<dyn ProjectDomainWorkingState>,
}

// Ordinary WAL reuse may have verified an older endpoint in the Ready audit
// without inserting it again into the last frame's resolver.
fn image<'a>(
    current: &'a ValidatedState,
    audit: Option<&'a ready_audit::ReadyAudit>,
    id: ImageId,
    owner: AssetId,
    revision: u64,
    b: &mut Budget,
) -> Result<&'a ResolvedImage> {
    let levels = u64::from(usize::BITS - current.resolved_images.len().leading_zeros()) + 2;
    b.work(levels * std::mem::size_of::<(ImageId, ResolvedImage)>() as u64)?;
    let found = if let Some(found) = current.resolved_images.get(&id) {
        found
    } else {
        let audit = audit.ok_or_else(|| invalid("history identity resolver missing"))?;
        ready_audit::ready_image_key(id, b, |key, b| {
            let reference = current
                .images
                .get(key, b)?
                .ok_or_else(|| invalid("history identity image mapping missing"))?;
            audit.image(id, reference, b)
        })?
        .ok_or_else(|| invalid("history identity image missing"))?
    };
    require(
        found.record.id == id
            && found.record.owner == owner
            && found.record.author_revision == revision,
        "history identity endpoint mismatch",
    )?;
    Ok(found)
}

pub(super) fn restore(
    current: &mut ValidatedState,
    audit: Option<&ready_audit::ReadyAudit>,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<()> {
    let mut pending = BTreeMap::<AssetId, Endpoint>::new();
    for change in current.history.iter_undo() {
        let effect = &change
            .reference_entry()
            .ok_or_else(|| invalid("history identity evidence missing"))?
            .effect;
        let Effect::Domain {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            codec,
            delta,
            ..
        } = effect
        else {
            // An actual full-document replacement is a new typed baseline.
            if let Effect::DomainFull { owner, .. } = effect {
                pending.remove(owner);
            }
            continue;
        };
        let Some(copy) = current.state.working_copies.get(owner) else {
            continue;
        };
        if !copy
            .bytes
            .working_state()
            .is_some_and(|root| root.recover_reanchored_identities())
        {
            continue;
        }
        b.work((std::mem::size_of::<Effect>() + 2 * std::mem::size_of::<Endpoint>()) as u64)?;
        let source = match pending.get(owner) {
            Some(prior) if prior.image == *before && prior.revision == *before_revision => {
                &prior.root
            }
            _ => {
                // Until the first reanchor, the ordinary Delta resolver has
                // already retained every identity. Reuse its exact predecessor.
                let target = image(current, audit, *after, *owner, *after_revision, b)?;
                if !matches!(target.record.representation, Representation::Full { .. }) {
                    continue;
                }
                let old = image(current, audit, *before, *owner, *before_revision, b)?;
                descriptor_matches(&old.record.codec, codec)?;
                descriptor_matches(&target.record.codec, codec)?;
                old.body
                    .working_state()
                    .ok_or_else(|| invalid("history identity source missing"))?
            }
        };
        let [
            crate::ProjectResourceOperation::ApplyDomainDelta {
                asset,
                schema,
                delta: value,
                reversed: false,
                ..
            },
        ] = change.operations()
        else {
            return Err(invalid("history identity operation shape"));
        };
        require(
            asset == owner
                && schema == &codec.working_schema
                && source.schema() == schema
                && source.requires_transition_budget_for(value),
            "history identity transition binding",
        )?;
        let adapter = runtime::adapter(&current.state, *owner, domains)?;
        let root = transition_with_budget_and_validation(
            source.as_ref(),
            value,
            false,
            delta.length,
            b,
            || adapter.validate_persisted_delta(*owner, schema, value),
        )?;
        require(
            root.schema() == schema && root.referenced_assets() == source.referenced_assets(),
            "history identity transition topology",
        )?;
        if !pending.contains_key(owner) {
            reserve_reuse_tree_insert::<AssetId, Endpoint>(pending.len(), b)?;
        }
        pending.insert(
            *owner,
            Endpoint {
                image: *after,
                revision: *after_revision,
                root,
            },
        );
    }

    for (owner, endpoint) in pending {
        let slot = current
            .owners
            .get(&owner)
            .ok_or_else(|| invalid("history identity owner missing"))?;
        if slot.image != endpoint.image || slot.revision != endpoint.revision {
            // A topology operation can select another image for this owner.
            continue;
        }
        let adapter = runtime::adapter(&current.state, owner, domains)?;
        let copy = current
            .state
            .working_copies
            .get_mut(&owner)
            .ok_or_else(|| invalid("history identity working copy missing"))?;
        let opened = copy
            .bytes
            .working_state()
            .ok_or_else(|| invalid("history identity root missing"))?;
        require(
            copy.revision == slot.revision
                && opened.schema() == endpoint.root.schema()
                && opened.referenced_assets() == endpoint.root.referenced_assets(),
            "history identity author binding",
        )?;
        let shell = ProjectDocumentBytes::shared_baseline_allocation_upper();
        b.work(shell)?;
        b.stage(shell)?;
        b.resident(shell)?;
        let candidate = ProjectDocumentBytes::from_working_state(endpoint.root);
        let canonical = canonical_typed_body(adapter.as_ref(), owner, &candidate, b)?;
        if !copy.bytes.is_materialized() {
            // A WAL tail may still be a lazy Delta. Prepay its projection.
            canonical_typed_body(adapter.as_ref(), owner, &copy.bytes, b)?;
        }
        b.work(2 * canonical.len() as u64)?;
        require(
            canonical.as_slice() == copy.bytes.materialize(canonical.len())?,
            "history identity author projection mismatch",
        )?;
        copy.bytes = if candidate.materialize(candidate.size_upper_bound())? == canonical {
            candidate
        } else {
            b.work(shell)?;
            b.stage(shell)?;
            b.resident(shell)?;
            ProjectDocumentBytes::with_baseline(candidate.working_state().unwrap().clone(), canonical)
        };
    }
    Ok(())
}
