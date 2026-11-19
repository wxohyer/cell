//! Signature indexes are derived from the same immutable Base/catalog lease.
//! Their private meter enforces only the cache subitem already reserved by the
//! original opening protocol; it does not grant credit or publish author state.
use super::*;
pub(super) fn build(
    base: Arc<Base>,
) -> Result<(Arc<signature_metrics::SignatureMetrics>, u64), ProjectCommandError> {
    build_from_source(base, None)
}
pub(super) fn build_from_source(
    base: Arc<Base>,
    projection: Option<Arc<BlueprintDefinition>>,
) -> Result<(Arc<signature_metrics::SignatureMetrics>, u64), ProjectCommandError> {
    let owner = match projection {
        Some(schema) => signature_metrics::SignatureSource::published(base.clone(), schema),
        None => signature_metrics::SignatureSource::baseline(base.clone()),
    };
    let environment = base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("signature source environment missing"))?;
    let counts = signature_cache_budget::DecodedSignatureCounts::from_decoded(owner.definition())?;
    let mut meter =
        signature_cache_budget::ConstructionMeter::new(counts, environment.signature_sources())?;
    // The exact conversion allocation/source validation is a separate opening
    // item. Its retained output is counted once below, never through Base.
    let signatures = crate::program_compiler::host_signatures_for_definition(
        owner.definition(),
        environment.catalog(),
    )
    .map_err(|error| invalid(error.to_string()))?;
    let hosts = signature_metrics::ResolvedHostSignatures::from_source(
        owner.clone(),
        environment.catalog_identity(),
        environment.catalog_lease(),
        signatures,
        &mut |charge| meter.reserve(charge),
    )?;
    let metrics =
        signature_metrics::SignatureMetrics::cold_from_source(owner, hosts, &mut |charge| {
            meter.reserve(charge)
        })?;
    let mut retained = metrics.retained_inline_native() as u64;
    let mut failure = None;
    metrics.visit_layouts(|len, entry| {
        if failure.is_some() {
            return;
        }
        let nodes = if len == 0 { 0 } else { 1 + (len - 1) / 5 } as u64;
        let node = (entry as u64)
            .checked_mul(11)
            .and_then(|n| n.checked_add((12 * std::mem::size_of::<usize>() + 256) as u64));
        match node
            .and_then(|n| n.checked_mul(nodes))
            .and_then(|n| retained.checked_add(n))
        {
            Some(total) => retained = total,
            None => failure = Some(invalid("retained signature index layout overflow")),
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    retained = node_budget::sum(&[
        retained,
        metrics.retained_owned_text_bytes() as u64,
        metrics.source_owner_native() as u64,
        environment.signature_retained_native()?,
    ])?;
    let retained_ceiling = node_budget::sum(&[
        meter.upper().resident_bytes,
        environment.signature_retained_native()?,
    ])?;
    if retained > retained_ceiling {
        return Err(invalid("retained signature cache exceeds reserved subitem"));
    }
    Ok((metrics, retained))
}
