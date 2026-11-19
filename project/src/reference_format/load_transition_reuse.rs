//! One resolver's successful delta validation and immutable successor.
//! No serialized marker, cross-state cache or inferred ImageId equivalence.
use super::*;
use crate::ProjectDomainWorkingState;
use std::any::Any;
use std::mem::size_of;

pub(super) struct TransitionScope(());

pub(super) struct VerifiedDeltaTransition {
    scope: Arc<TransitionScope>,
    adapter: Arc<dyn ProjectDomainAdapter>,
    source: Arc<dyn ProjectDomainWorkingState>,
    result: Arc<dyn ProjectDomainWorkingState>,
    owner: AssetId,
    base: ImageId,
    image: ImageId,
    revision: u64,
    codec: CodecIdentity,
    delta: ObjectRef,
    reverse: bool,
    cause_rules: Option<Arc<dyn Any + Send + Sync>>,
}

fn codec_width(codec: &CodecIdentity) -> Result<u64> {
    [&codec.domain, &codec.canonical_codec, &codec.working_schema]
        .into_iter()
        .try_fold(0u64, |total, text| {
            total
                .checked_add(text.len() as u64)
                .and_then(|n| n.checked_add(32))
                .ok_or_else(|| budget("transition proof codec metadata"))
        })
}

pub(super) fn sample_cause_rules(
    adapter: &dyn ProjectDomainAdapter,
    b: &mut Budget,
) -> Result<Option<Arc<dyn Any + Send + Sync>>> {
    b.work(size_of::<crate::ProjectDomainPersistenceDescriptor>() as u64)?;
    Ok(adapter.cold_ready_rules_epoch())
}

impl VerifiedDeltaTransition {
    /// Called only after the original decoder, prepaid reducer and complete
    /// successor/schema/reference checks have succeeded. No credit is minted by
    /// an untrusted delta, a matching digest alone or a previous resolver.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn capture(
        scope: &mut Option<Arc<TransitionScope>>,
        local: bool,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        image: &Image,
        source: &Arc<dyn ProjectDomainWorkingState>,
        result: &Arc<dyn ProjectDomainWorkingState>,
        payload: &serde_json::Value,
        cause_rules: Option<Arc<dyn Any + Send + Sync>>,
        b: &mut Budget,
    ) -> Result<Option<Arc<Self>>> {
        if !local
            || !adapter.supports_same_job_delta_transition_reuse()
            || !source.requires_transition_budget_for(payload)
            || !result.requires_transition_budget_for(payload)
        {
            return Ok(None);
        }
        let Representation::Delta {
            base,
            delta,
            reverse,
        } = &image.representation
        else {
            return Ok(None);
        };
        // The caller lends the exact payload just read, decoded and reduced.
        // Subsequent selectors borrow the canonical value authenticated by the
        // consuming Entry. The proof retains only immutable endpoint identity.
        let scope_bytes = if scope.is_none() {
            (size_of::<TransitionScope>() + 2 * size_of::<usize>()) as u64
        } else {
            0
        };
        let metadata =
            (size_of::<Self>() + 2 * size_of::<usize>() + size_of::<Option<Arc<Self>>>()) as u64;
        let metadata = metadata
            .checked_add(codec_width(&image.codec)?)
            .and_then(|n| n.checked_add(scope_bytes))
            .ok_or_else(|| budget("transition proof retained metadata"))?;
        // Arc clones share roots already retained by Images. Prepay the
        // proof shell, scope and codec metadata before constructing them.
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        let scope = scope.get_or_insert_with(|| Arc::new(TransitionScope(())));
        Ok(Some(Arc::new(Self {
            scope: scope.clone(),
            adapter: adapter.clone(),
            source: source.clone(),
            result: result.clone(),
            owner: image.owner,
            base: *base,
            image: image.id,
            revision: image.author_revision,
            codec: image.codec.clone(),
            delta: delta.clone(),
            reverse: *reverse,
            cause_rules,
        })))
    }

    /// Called only with the canonical payload already bound to this entire
    /// physical ObjectRef. Both selective roots must still qualify.
    pub(super) fn exact_selectors(&self, delta: &ObjectRef, payload: &serde_json::Value) -> bool {
        &self.delta == delta
            && self.adapter.supports_same_job_delta_transition_reuse()
            && self.source.requires_transition_budget_for(payload)
            && self.result.requires_transition_budget_for(payload)
    }

    /// Use only after matching the exact local or qualified frozen proof. The
    /// stored token was sampled before validation and the reducer ran.
    pub(super) fn require_cause_rules(&self, b: &mut Budget) -> Result<()> {
        let now = sample_cause_rules(self.adapter.as_ref(), b)?;
        require(
            self.cause_rules
                .as_ref()
                .zip(now.as_ref())
                .is_some_and(|(before, now)| Arc::ptr_eq(before, now)),
            "verified forward cause requires unchanged frozen domain rules",
        )
    }

    pub(super) fn supports_cause_for(
        &self,
        request: &cell_semantics::SemanticActionRequest,
        b: &mut Budget,
    ) -> Result<bool> {
        self.require_cause_rules(b)?;
        Ok(self.adapter.supports_verified_forward_cause_for_result(
            request,
            self.source.as_ref(),
            self.result.as_ref(),
        ))
    }
}

/// The borrowed payload came from a fresh read and canonical decoder of the
/// exact `delta` ObjectRef, including after it moves into the checked operation.
/// The original cause and paired diffs remain mandatory after this lookup.
#[allow(clippy::too_many_arguments)]
pub(super) fn exact_local_proof<'a>(
    scope: Option<&Arc<TransitionScope>>,
    local: bool,
    adapter: &Arc<dyn ProjectDomainAdapter>,
    source: &ResolvedImage,
    result: &'a ResolvedImage,
    owner: AssetId,
    before_revision: u64,
    after_revision: u64,
    codec: &CodecIdentity,
    delta: &ObjectRef,
    payload: &serde_json::Value,
    b: &mut Budget,
) -> Result<Option<&'a VerifiedDeltaTransition>> {
    if !local || !adapter.supports_same_job_delta_transition_reuse() {
        return Ok(None);
    }
    let (Some(scope), Some(proof)) = (scope, result.transition_proof.as_ref()) else {
        return Ok(None);
    };
    // Check resolver identity first: proofs can be carried in a cloned
    // ValidatedState, but a different Images instance can never consume them.
    if !Arc::ptr_eq(scope, &proof.scope) {
        return Ok(None);
    }
    Ok(matches_exact_proof(
        proof,
        adapter,
        source,
        result,
        owner,
        before_revision,
        after_revision,
        codec,
        delta,
        payload,
        b,
    )?
    .then_some(proof.as_ref()))
}

/// An independent resolver calls this only after binding its actual Save
/// proof source, checking the exact closed source/result Image references,
/// and freshly reading both material closures. The selected payload belongs
/// to this exact Delta reference, freshly decoded or borrowed from the closed
/// FrozenAbsent result with an obligatory raw authentication before reuse.
#[allow(clippy::too_many_arguments)]
pub(super) fn matches_exact_proof(
    proof: &VerifiedDeltaTransition,
    adapter: &Arc<dyn ProjectDomainAdapter>,
    source: &ResolvedImage,
    result: &ResolvedImage,
    owner: AssetId,
    before_revision: u64,
    after_revision: u64,
    codec: &CodecIdentity,
    delta: &ObjectRef,
    payload: &serde_json::Value,
    b: &mut Budget,
) -> Result<bool> {
    if !adapter.supports_same_job_delta_transition_reuse() || !Arc::ptr_eq(adapter, &proof.adapter)
    {
        return Ok(false);
    }
    let compare = (size_of::<VerifiedDeltaTransition>() + 2 * size_of::<Image>()) as u64;
    b.work(
        compare
            .checked_add(codec_width(codec)?)
            .ok_or_else(|| budget("transition proof comparison work"))?,
    )?;
    let Representation::Delta {
        base,
        delta: actual,
        reverse,
    } = &result.record.representation
    else {
        return Ok(false);
    };
    let (Some(source_root), Some(result_root)) =
        (source.body.working_state(), result.body.working_state())
    else {
        return Ok(false);
    };
    Ok(proof.owner == owner
        && source.record.owner == owner
        && result.record.owner == owner
        && proof.base == source.record.id
        && *base == source.record.id
        && proof.image == result.record.id
        && source.record.author_revision == before_revision
        && result.record.author_revision == after_revision
        && proof.revision == after_revision
        && after_revision.checked_sub(1) == Some(before_revision)
        && &proof.codec == codec
        && &source.record.codec == codec
        && &result.record.codec == codec
        && actual == delta
        && !proof.reverse
        && !*reverse
        && source_root.schema() == codec.working_schema
        && result_root.schema() == codec.working_schema
        && Arc::ptr_eq(source_root, &proof.source)
        && Arc::ptr_eq(result_root, &proof.result)
        && proof.exact_selectors(delta, payload))
}

#[cfg(test)]
#[path = "load_transition_reuse_tests.rs"]
mod tests;
