//! Same-forecast publication metadata. A small numeric state follows the actual
//! order of imports and callable appends. No author value, source/proof token,
//! working root or cross-job credit is handed to the real producer.
use super::super::super::definition_library_sources::PublishedMetadataSize;
use super::*;
use std::collections::{BTreeMap, BTreeSet};
type Hash = db::BlobId;
type Source = (Hash, Hash); // exact input spec and implementation-publication JSON
#[derive(Clone, Copy, Default)]
struct Numbers {
    shape: Shape,
    functions: u64,
    ports: u64,
    types: u64,
    fields: u64,
    variants: u64,
    references: u64,
    text: u64,
}
impl Numbers {
    fn cost(
        self,
        d: &BlueprintWorkingDefinition,
        current: PublishedMetadataSize,
    ) -> Result<Upper, ProjectCommandError> {
        d.state.library_epoch_update_upper_from(
            current,
            self.shape,
            self.functions,
            self.ports,
            self.types,
            self.fields,
            self.variants,
            self.references,
            self.text,
        )
    }
    fn add_to(
        self,
        mut cur: PublishedMetadataSize,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        cur.counts = cur.counts.with_incoming_library(
            self.functions,
            self.ports,
            self.types,
            self.fields,
            self.variants,
            self.references,
            self.text,
        )?;
        let mut s = self.shape;
        s.records = 0;
        s.items = sum(&[s.items, 1])?;
        s.compact_bytes = sum(&[s.compact_bytes, 1])?;
        cur.shape = cur.shape.checked_add(s)?;
        Ok(cur)
    }
    fn remove_min(
        self,
        mut cur: PublishedMetadataSize,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        cur.counts = cur.counts.without_library_min(
            self.functions,
            self.ports,
            self.types,
            self.fields,
            self.variants,
            self.references,
            self.text,
        )?;
        Self::remove_shape_min(cur, self.shape)
    }
    fn remove_shape_min(
        mut cur: PublishedMetadataSize,
        shape: Shape,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        // The metadata stream is a tuple containing its library array. Each
        // complete validated source row contributes its own exact JSON shape
        // and one array slot. A comma is *not* subtracted; the singleton/root
        // case cannot accidentally grant credit for a nonexistent separator.
        let sub = |left: u64, right: u64| {
            left.checked_sub(right)
                .ok_or_else(|| invalid("inconsistent library sequence source counts"))
        };
        cur.shape = Shape {
            records: cur.shape.records,
            objects: sub(cur.shape.objects, shape.objects)?,
            fields: sub(cur.shape.fields, shape.fields)?,
            arrays: sub(cur.shape.arrays, shape.arrays)?,
            items: sub(cur.shape.items, sum(&[1, shape.items])?)?,
            strings: sub(cur.shape.strings, shape.strings)?,
            compact_bytes: sub(cur.shape.compact_bytes, shape.compact_bytes)?,
        };
        Ok(cur)
    }
}
fn contribution(raw: &Value) -> Result<Numbers, ProjectCommandError> {
    let shape = Shape::from_value(raw)?;
    let spec = raw
        .get("library")
        .ok_or_else(|| invalid("library sequence row body absent"))?;
    let functions = spec
        .get("functions")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("library sequence functions absent"))?;
    let mut n = Numbers {
        functions: functions.len() as u64,
        shape,
        ..Default::default()
    };
    let list = |v: Option<&Value>| v.and_then(Value::as_array).map_or(0, Vec::len) as u64;
    let length = |v: Option<&Value>| v.and_then(Value::as_str).map_or(0, str::len) as u64;
    for f in functions {
        n.text = sum(&[n.text, length(f.get("id")), length(f.get("name"))])?;
        for group in ["inputs", "outputs"] {
            if let Some(ports) = f.get(group).and_then(Value::as_array) {
                n.ports = sum(&[n.ports, ports.len() as u64])?;
                for p in ports {
                    n.text = sum(&[n.text, length(p.get("key")), length(p.get("name"))])?;
                }
            }
        }
    }
    if let Some(types) = spec.get("types").and_then(Value::as_array) {
        n.types = types.len() as u64;
        for t in types {
            if let Some(b) = t.get("body") {
                n.fields = sum(&[n.fields, list(b.get("fields"))])?;
                n.variants = sum(&[n.variants, list(b.get("variants"))])?;
            }
        }
    }
    if let Some(refs) = raw.get("callables").and_then(Value::as_array) {
        n.references = refs.len() as u64;
        for r in refs {
            n.text = sum(&[
                n.text,
                length(r.get("identity").and_then(|i| i.get("function_id"))),
            ])?;
        }
    }
    Ok(n)
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum Pass {
    Request,
    Forward,
    Reverse,
}
#[derive(Default)]
pub struct SequenceLibraryGrowth {
    bound: Option<(usize, Pass)>,
    current: Option<PublishedMetadataSize>,
    touched: bool,
    active_libraries: Option<usize>,
    // Identical raw strings imply identical valid SDK values. Different
    // spellings need not share a hint; ordinary validation still decides.
    virtual_rows: BTreeMap<Source, Numbers>,
    virtual_refs: BTreeSet<(Source, Hash)>,
}
impl SequenceLibraryGrowth {
    fn current(
        &mut self,
        d: &BlueprintWorkingDefinition,
        pass: Pass,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        let id = Arc::as_ptr(&d.state) as usize;
        if self.bound.is_some_and(|b| b != (id, pass)) {
            return Err(invalid(
                "library growth belongs to another sequence/direction",
            ));
        }
        self.bound = Some((id, pass));
        self.active_libraries
            .get_or_insert_with(|| d.current_library_imports().len());
        Ok(match self.current {
            Some(cur) => cur,
            None => d.state.current_published_metadata_size()?,
        })
    }
}
fn difference(a: Upper, b: Upper) -> Upper {
    Upper {
        work_units: a.work_units.saturating_sub(b.work_units),
        staged_bytes: a.staged_bytes.saturating_sub(b.staged_bytes),
        resident_bytes: a.resident_bytes.saturating_sub(b.resident_bytes),
    }
}
impl BlueprintWorkingDefinition {
    pub(super) fn publication_without_library(
        &self,
        mut current: PublishedMetadataSize,
        row: &LibraryImport,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        let shape = self
            .record_shape(&WKey::LibraryImport(row.id))
            .ok_or_else(|| invalid("current library cache shape missing"))?;
        current.counts = current.counts.without_retained_library(row)?;
        Numbers::remove_shape_min(current, shape)
    }

    /// The complete per-step library A (instead of independently repeating
    /// builtin_or_insert_prepare_upper on the initial root).
    pub fn sequence_library_advance_request_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
        growth: &mut SequenceLibraryGrowth,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        if r.operation.as_str() != "blueprint.library_call_create"
            || !matches!(
                r.arguments.get("blueprint.package_source"),
                None | Some(SemanticValue::Null)
            )
        {
            return Ok(None);
        }
        let text = |k: &str| match r.arguments.get(k) {
            Some(SemanticValue::Text(v)) => Ok(v.as_bytes()),
            _ => Err(invalid("library sequence needs actual spec/ref text")),
        };
        let spec = text("blueprint.library_spec")?;
        let reference = text("blueprint.callable_ref")?;
        let cur = growth.current(self, Pass::Request)?;
        if self.has_canonical_retained_call(spec, reference) {
            // Only a published source's exact hashed spec/ref hits here.
            // Previously forecast rows never gain an uncharged scan; any
            // changed node/type-source profile is priced by the caller.
            return self.builtin_or_insert_prepare_upper(r, input);
        }
        let implementation = raw_library::Raw::new(reference)
            .field("implementation")?
            .ok_or_else(|| invalid("library publication missing"))?;
        if !implementation
            .field("kind")?
            .is_some_and(|kind| kind.may_be("builtin"))
        {
            return Ok(None);
        }
        let key = (
            Hash::for_bytes(spec),
            Hash::for_bytes(implementation.bytes()),
        );
        let refid = Hash::for_bytes(reference);
        let (inv, incoming, old, refs, _) = self.library_install_inputs(r)?;
        let root = self.state.current_published_metadata_size()?;
        let base = self
            .builtin_or_insert_prepare_upper_in(r, input, false)?
            .ok_or_else(|| invalid("missing portable constructor upper"))?;
        let repeated = growth.virtual_refs.contains(&(key, refid));
        // Existing and newly retained callables can both affect the current
        // signature cache. Keep the source growth intrinsic to this operation;
        // never use a previous phase's resident payment as a new allocation.
        let before = Numbers {
            shape: incoming,
            functions: inv.functions,
            ports: inv.ports,
            types: inv.types,
            fields: inv.fields,
            variants: inv.variants,
            references: refs,
            text: incoming.compact_bytes,
        };
        let known = growth.virtual_rows.get(&key).copied();
        let reference_shape = lexical_shape(reference)?;
        let added = if repeated {
            Shape::default()
        } else {
            reference_shape
        };
        let mut row = before;
        if let Some(prior) = known {
            row.shape = dimension_max(row.shape, prior.shape.checked_add(added)?);
            row.references = row.references.max(prior.references + u64::from(!repeated));
            row.text = row.shape.compact_bytes;
        }
        let actual = row.cost(self, cur)?;
        let old_epoch = before.cost(self, root)?;
        let mut bill = aggregate(base, difference(actual, old_epoch))?;
        if let Some(prior) = known {
            // When the request creates a second callable on a library that
            // was itself installed earlier in this sequence, its predecessor
            // is absent from the original source's witness cache.
            let prior_row = prior.shape.checked_add(row.shape)?;
            let base_rows = old.checked_add(incoming)?;
            bill = aggregate(
                bill,
                difference(
                    self.witness_and_refresh_upper(prior_row)?,
                    self.witness_and_refresh_upper(base_rows)?,
                ),
            )?;
        }
        if !repeated {
            let updated = if known.is_some() {
                let mut upper = cur;
                // Only the new exact callable (not its whole unchanged SDK)
                // is extra source material for later steps.
                upper.counts = upper
                    .counts
                    .with_incoming_library(0, 0, 0, 0, 0, 1, reference_shape.compact_bytes)?
                    .without_library_min(0, 0, 0, 0, 0, 0, 0)?;
                let mut add = reference_shape;
                add.records = 0;
                add.items = sum(&[add.items, 1])?;
                add.compact_bytes = sum(&[add.compact_bytes, 1])?;
                upper.shape = upper.shape.checked_add(add)?;
                upper
            } else {
                // First observation may share a preexisting before-row by
                // semantic equality after decoding. Keeping the full incoming
                // footprint is a safe upper until that identity is proven.
                row.add_to(cur)?
            };
            if known.is_none() {
                growth.active_libraries = Some(
                    growth
                        .active_libraries
                        .ok_or_else(fail)?
                        .checked_add(1)
                        .ok_or_else(fail)?,
                );
            }
            growth.current = Some(updated);
            growth.touched = true;
            growth.virtual_rows.insert(key, row);
            growth.virtual_refs.insert((key, refid));
        }
        Ok(Some(bill))
    }
    /// Complete per-step publication cost on the exact successful path of the
    /// stored sequence, including both directions. A corrupt before-row must
    /// fail its actual reducer before any following numeric prediction is used.
    pub fn sequence_library_advance_upper(
        &self,
        record: &Value,
        reverse: bool,
        wire: u64,
        growth: &mut SequenceLibraryGrowth,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        let Some(edits) = record
            .get("definition_declarations")
            .and_then(|p| p.get("edits"))
            .and_then(Value::as_array)
        else {
            return Ok(None);
        };
        let mut selected = None;
        for edit in edits {
            if edit
                .get("key")
                .and_then(|k| k.get("library_import"))
                .is_some()
            {
                if selected.replace(edit).is_some() {
                    return Err(invalid("multiple library epochs in a step"));
                }
            }
        }
        let Some(edit) = selected else {
            return Ok(None);
        };
        let side = |k| {
            edit.get(k)
                .filter(|v: &&Value| !v.is_null())
                .and_then(|v| v.get("library_import"))
        };
        let (source, dest) = if reverse {
            (side("after"), side("before"))
        } else {
            (side("before"), side("after"))
        };
        let charged = dest
            .or(source)
            .ok_or_else(|| invalid("empty library update"))?;
        let mut raw = contribution(charged)?;
        // Match the ordinary preflight: it conservatively includes params and
        // error records in its callable-port upper and all source text.
        if let Some(fs) = charged
            .get("library")
            .and_then(|s| s.get("functions"))
            .and_then(Value::as_array)
        {
            for f in fs {
                for k in ["parameters", "errors"] {
                    raw.ports += f.get(k).and_then(Value::as_array).map_or(0, Vec::len) as u64;
                }
            }
        }
        raw.text = raw.shape.compact_bytes;
        let cur = growth.current(
            self,
            if reverse {
                Pass::Reverse
            } else {
                Pass::Forward
            },
        )?;
        let base = self
            .declaration_transition_upper_in(record, reverse, wire, false)?
            .ok_or_else(|| invalid("missing library step transition"))?
            .peak;
        let original = raw.cost(self, self.state.current_published_metadata_size()?)?;
        let projected = raw.cost(self, cur)?;
        // Replace only this exact epoch component of its initial-source bill,
        // preserving every other COW, codec, witness and Host reservation.
        let replace = |a: u64, old: u64, new: u64| {
            a.checked_sub(old)
                .and_then(|n| n.checked_add(new))
                .ok_or_else(|| invalid("sequence library phase accounting overflow"))
        };
        let mut bill = Upper {
            work_units: replace(base.work_units, original.work_units, projected.work_units)?,
            staged_bytes: replace(
                base.staged_bytes,
                original.staged_bytes,
                projected.staged_bytes,
            )?,
            resident_bytes: replace(
                base.resident_bytes,
                original.resident_bytes,
                projected.resident_bytes,
            )?,
        };
        if let Some(src) = source {
            let k = json_key(edit.get("key").ok_or_else(fail)?)?;
            // A preceding insert can make a real source row resident which the
            // initial root cannot price. Include its complete witness native
            // size above that initial cached selection, on this step only.
            let actual = Shape::from_value(src)?;
            let init = self.record_shape(&WKey::from(k)).unwrap_or_default();
            bill = aggregate(
                bill,
                difference(
                    self.witness_and_refresh_upper(actual.scaled(2)?)?,
                    self.witness_and_refresh_upper(init.scaled(2)?)?,
                ),
            )?;
        }
        let mut next = cur;
        if let Some(src) = source {
            next = contribution(src)?.remove_min(next)?;
        }
        if let Some(dst) = dest {
            let mut ctr = contribution(dst)?;
            // A destination upper includes all source text, including type
            // names not deducted by the lower-bound subtraction.
            ctr.text = ctr.shape.compact_bytes;
            next = ctr.add_to(next)?;
        }
        growth.active_libraries = Some(
            growth
                .active_libraries
                .ok_or_else(fail)?
                .checked_sub(usize::from(source.is_some()))
                .and_then(|n| n.checked_add(usize::from(dest.is_some())))
                .ok_or_else(|| invalid("library sequence member count differs"))?,
        );
        growth.current = Some(next);
        growth.touched = true;
        Ok(Some(bill))
    }
}

impl SequenceLibraryGrowth {
    /// Native peak for two symbolic SHA-keyed maps of numbers; no raw spec,
    /// node, author DTO or strong root reference is retained. The request
    /// owner must reserve scratch *before* the first symbolic insertion.
    pub fn scratch_upper(steps: usize) -> Result<u64, ProjectCommandError> {
        if steps > crate::behavior::graph_actions::MAX_ACTIONS {
            return Err(invalid("library forecast step limit"));
        }
        let nodes = if steps == 0 {
            0
        } else {
            1 + (steps as u64 - 1) / 5
        };
        let unit = |width: usize| -> Result<u64, ProjectCommandError> {
            sum(&[mul(11, width as u64)?, 12 * size_of::<usize>() as u64, 256])
        };
        sum(&[
            size_of::<Self>() as u64,
            128,
            mul(nodes, unit(size_of::<Source>() + size_of::<Numbers>())?)?,
            mul(nodes, unit(size_of::<(Source, Hash)>())?)?,
        ])
    }
}

/// The earlier source of this one already-borrowed sequence, conditional on
/// each inverse succeeding. The window cannot be carried to another root or
/// fed an equal-looking step from another sequence. All counts remain private.
pub struct RestoredLibraryForward<'a> {
    owner: &'a BlueprintWorkingDefinition,
    steps: &'a [Value],
    next: usize,
    growth: SequenceLibraryGrowth,
}
fn persisted_library_step(v: &Value) -> Result<Option<&Value>, ProjectCommandError> {
    let Some(rows) = v
        .get("definition_declarations")
        .and_then(|p| p.get("edits"))
        .and_then(Value::as_array)
    else {
        return Ok(None);
    };
    let mut selected = None;
    for e in rows {
        if e.get("key").and_then(|k| k.get("library_import")).is_some()
            && selected.replace(e).is_some()
        {
            return Err(invalid(
                "multiple library installations in one sequence step",
            ));
        }
    }
    Ok(selected)
}
impl BlueprintWorkingDefinition {
    /// Prepay the full raw input visitor before this pass. Only numeric library
    /// metadata is unwound; actual source validation, inverse and original
    /// cause re-execution remain separate funded operations.
    pub fn sequence_library_restore_forward<'a>(
        &'a self,
        steps: &'a [Value],
    ) -> Result<RestoredLibraryForward<'a>, ProjectCommandError> {
        if steps.len() > crate::behavior::graph_actions::MAX_ACTIONS {
            return Err(invalid("library verification window length"));
        }
        let mut active_libraries = self.current_library_imports().len();
        let mut touched = false;
        let mut cur = self.state.current_published_metadata_size()?;
        for step in steps.iter().rev() {
            let Some(e) = persisted_library_step(step)? else {
                continue;
            };
            touched = true;
            let p = step
                .get("definition_declarations")
                .expect("selected library envelope");
            if p.get("owner")
                .and_then(Value::as_str)
                .and_then(|id| id.parse().ok())
                != Some(self.asset())
                || p.get("definition")
                    .and_then(Value::as_str)
                    .and_then(|id| id.parse().ok())
                    != Some(self.id())
            {
                return Err(invalid("library verification window owner differs"));
            }
            let src = e
                .get("after")
                .and_then(|v| v.get("library_import"))
                .ok_or_else(|| invalid("missing installed library in verification source"))?;
            active_libraries = active_libraries
                .checked_sub(1)
                .ok_or_else(|| invalid("library-before source count differs"))?;
            cur = contribution(src)?.remove_min(cur)?;
            if let Some(dest) = e.get("before").and_then(|v| v.get("library_import")) {
                active_libraries = active_libraries.checked_add(1).ok_or_else(fail)?;
                let mut q = contribution(dest)?;
                q.text = q.shape.compact_bytes;
                cur = q.add_to(cur)?;
            }
        }
        let growth = SequenceLibraryGrowth {
            bound: Some((Arc::as_ptr(&self.state) as usize, Pass::Forward)),
            current: Some(cur),
            active_libraries: Some(active_libraries),
            touched,
            ..Default::default()
        };
        Ok(RestoredLibraryForward {
            owner: self,
            steps,
            next: 0,
            growth,
        })
    }
}
impl RestoredLibraryForward<'_> {
    /// Call in original order with the borrowed step from the same sequence.
    /// It is also valid to pass only the library steps; other steps are skipped
    /// without touching a row or changing the projected publication metadata.
    pub fn advance_upper(
        &mut self,
        step: &Value,
        wire: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        while let Some(expected) = self.steps.get(self.next) {
            if std::ptr::eq(expected, step) {
                self.next += 1;
                return self.owner.sequence_library_advance_upper(
                    step,
                    false,
                    wire,
                    &mut self.growth,
                );
            }
            if persisted_library_step(expected)?.is_some() {
                return Err(invalid("library verification skipped an original install"));
            }
            self.next += 1;
        }
        Err(invalid(
            "library verification step comes from a different sequence",
        ))
    }
}

impl SequenceLibraryGrowth {
    pub(in crate::program_adapter::incremental) fn source_size(
        &self,
        d: &BlueprintWorkingDefinition,
    ) -> Result<PublishedMetadataSize, ProjectCommandError> {
        if self
            .bound
            .is_some_and(|(source, _)| source != Arc::as_ptr(&d.state) as usize)
        {
            return Err(invalid(
                "symbolic source metadata belongs to another sequence root",
            ));
        }
        match self.current {
            Some(current) => Ok(current),
            None => d.state.current_published_metadata_size(),
        }
    }
}
impl RestoredLibraryForward<'_> {
    pub(crate) fn growth(&self) -> &SequenceLibraryGrowth {
        &self.growth
    }
}
impl SequenceLibraryGrowth {
    pub(crate) fn has_source_edits(&self) -> bool {
        self.touched
    }
}
impl SequenceLibraryGrowth {
    pub(crate) fn quote_source_work_upper(
        &self,
        d: &BlueprintWorkingDefinition,
    ) -> Result<u64, ProjectCommandError> {
        let cur = self.source_size(d)?;
        let count = self
            .active_libraries
            .unwrap_or_else(|| d.current_library_imports().len());
        library_selector_work(0, cur.shape, count)
    }
}
