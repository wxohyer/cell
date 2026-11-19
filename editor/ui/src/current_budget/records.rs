//! One owner for the UI wrapper around the domain's changed records. Separate
//! buffers returned to Project from scratch used to build and validate them.
use super::*;

pub(super) fn quote(
    cost: Local,
    prepare: bool,
    mut images: Shape,
    validation_peak: u64,
) -> Result<Transition, ProjectCommandError> {
    let Local {
        records,
        input,
        payload,
        paths,
        validation,
        lookup,
    } = cost;
    // Envelope {schema,version,asset,revision,request,request_bytes,birth,plan}; each
    // local step adds its closed discriminant, ID and two nullable images.
    images = images.checked_add(Shape {
        records: 0,
        compact_bytes: add(792, mul(records, 160)?)?,
        objects: 3 + records,
        fields: 17 + 4 * records,
        arrays: 1,
        items: records,
        strings: 25 + 6 * records,
    })?;
    let raw = dom(images)?;
    // Internal Property/Tree/Curve edit DTO: tag, stable identity, both
    // typed before/after variants and the corresponding sparse-node shells.
    let rows = mul(
        records,
        (2 * size_of::<UiLayoutNode>()
            + 2 * size_of::<cell_ui::ChildLink>()
            + 8 * size_of::<UiNodeId>()
            + 256) as u64,
    )?;
    let typed = add(rows, add(payload, input)?)?;
    let returned = if prepare {
        // record_diff serializes both sides of the record at its stable
        // path (<=5 segments, each with kind+value). Reverse has the same
        // two source strings. Ref/enum Vec and owned hash path per change.
        let path = 5 * (96 + 4 * size_of::<usize>()) as u64;
        let change = (size_of::<cell_semantics::SemanticChange>()
            + size_of::<cell_semantics::SemanticRef>()
            + 192) as u64;
        let witnesses = mul(
            2,
            add(images.compact_bytes, mul(records, 2 * (path + change))?)?,
        )?;
        add(raw, witnesses)?
    } else {
        0
    };
    let retained = add(
        paths.retained_shallow_bytes,
        add(payload, size_of::<UiOwningWorking>() as u64 + 256)?,
    )?;
    // During exact-cause replay a disposable planner can coexist with the
    // installed reverse result. Overwritten path intermediates never enter
    // retained_resident_bytes. Preparing returns no candidate root.
    let paths_stage = mul(paths.staged_shallow_bytes, 2)?;
    let decode = add(mul(raw, 2)?, mul(typed, 3)?)?;
    let codec = add(
        mul(add(input, images.compact_bytes)?, 4)?,
        mul(returned, 2)?,
    )?;
    let stage = add(
        add(decode, codec)?,
        add(paths_stage, add(validation.staged_bytes, 4096)?)?,
    )?;
    let candidate = add(typed, add(retained, validation_peak)?)?;
    let verification = add(
        add(
            if prepare {
                returned
            } else {
                paths.staged_shallow_bytes
            },
            retained,
        )?,
        add(raw, typed)?,
    )?;
    let peak = candidate.max(verification).max(returned).max(retained);
    Ok(Transition {
        peak: Peak {
            work_units: add(add(mul(stage, 2)?, lookup)?, validation.work_units)?,
            staged_bytes: stage,
            resident_bytes: peak,
        },
        retained_resident_bytes: Some(retained),
    })
}

pub(super) fn extra(peak: Peak, retained: u64) -> Transition {
    Transition {
        peak,
        retained_resident_bytes: Some(retained),
    }
}
pub(super) fn zero() -> Transition {
    extra(
        Peak {
            work_units: 0,
            staged_bytes: 0,
            resident_bytes: 0,
        },
        0,
    )
}

/// Native JSON Value allocations for the *selected* input topology. Every map
/// has its own root and at most one additional B-tree node per five fields;
/// Vec/string capacity and cumulative copy terms are counted separately.
/// Does not interpret byte length as a number of containers.
pub(super) fn dom(shape: Shape) -> Result<u64, ProjectCommandError> {
    let map_nodes = add(shape.objects.min(shape.fields), shape.fields / 5)?;
    let maps = mul(
        map_nodes,
        (11 * (size_of::<String>() + size_of::<Value>()) + 12 * size_of::<usize>() + 256) as u64,
    )?;
    let vectors = mul(
        add(shape.items, shape.arrays.min(shape.items))?,
        4 * size_of::<Value>() as u64,
    )?;
    let text = add(shape.compact_bytes, mul(shape.strings, 64)?)?;
    add(add(maps, vectors)?, add(text, 512)?)
}
pub(super) fn wire_envelope(
    shape: Shape,
    records: u64,
    prepare: bool,
) -> Result<Peak, ProjectCommandError> {
    // The child producer owns its own Delta and complete Diff. This is only
    // the UI shell: birth scope/request, tagged record wrappers and decoder
    // comparison scratch. Host verification cannot reuse the old cursor.
    let shape = shape.checked_add(Shape {
        records: 1,
        compact_bytes: 1048,
        objects: 5,
        fields: 30,
        arrays: 1,
        items: records,
        strings: 54,
    })?;
    let raw = dom(shape)?;
    let headers = mul(
        records,
        (size_of::<Segment>() + 2 * size_of::<Record>() + 256) as u64,
    )?;
    let retained = add(raw, headers)?;
    let stage = add(
        mul(retained, if prepare { 4 } else { 3 })?,
        mul(shape.compact_bytes, 6)?,
    )?;
    let peak = add(mul(retained, 3)?, mul(shape.compact_bytes, 2)?)?;
    Ok(Peak {
        work_units: mul(stage, 2)?,
        staged_bytes: stage,
        resident_bytes: peak,
    })
}
