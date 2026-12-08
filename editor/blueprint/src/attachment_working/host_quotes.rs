//! 宿主检查预算报价、复合回放因果估算与新宿主记录遍历逻辑。

use super::*;

pub type HostUpper = cell_project::ProjectDomainTypedActionUpperBound;
#[derive(Default, Clone, Copy, Debug)]
pub struct HostCheckQuote {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
    /// The enclosing host must independently budget its validating callbacks
    /// on its actual widget/registry source (including an unbound event).
    pub local_checks: u64,
}
impl HostCheckQuote {
    pub fn checked_add(self, o: Self) -> Result<Self, ProjectCommandError> {
        let add = |a: u64, b: u64| {
            a.checked_add(b)
                .ok_or_else(|| budget("host validation quote overflow"))
        };
        Ok(Self {
            work_units: add(self.work_units, o.work_units)?,
            staged_bytes: add(self.staged_bytes, o.staged_bytes)?,
            resident_bytes: add(self.resident_bytes, o.resident_bytes)?,
            local_checks: add(self.local_checks, o.local_checks)?,
        })
    }
    pub fn upper(self, per_local_check: HostUpper) -> Result<HostUpper, ProjectCommandError> {
        let combine = |own: u64, each: u64| {
            each.checked_mul(self.local_checks)
                .and_then(|n| n.checked_add(own))
                .ok_or_else(|| budget("host callback quote overflow"))
        };
        Ok(HostUpper {
            work_units: combine(self.work_units, per_local_check.work_units)?,
            staged_bytes: combine(self.staged_bytes, per_local_check.staged_bytes)?,
            resident_bytes: combine(self.resident_bytes, per_local_check.resident_bytes)?,
        })
    }
    pub(crate) fn add(
        &mut self,
        work: u64,
        stage: u64,
        checks: u64,
    ) -> Result<(), ProjectCommandError> {
        *self = self.checked_add(Self {
            work_units: work,
            staged_bytes: stage,
            resident_bytes: stage,
            local_checks: checks,
        })?;
        Ok(())
    }
    // One fresh BTree set registration is allowed a full root node; keys in
    // the validator are Asset/Binding/Variable IDs or a (Graph,Node) pair.
    pub(crate) fn key(&mut self) -> Result<(), ProjectCommandError> {
        let bytes = (11 * size_of::<(crate::GraphId, crate::NodeId)>()
            + 12 * size_of::<usize>()
            + 256) as u64;
        self.add(bytes * 2, bytes, 0)
    }
}

pub(super) fn sum_upper(a: HostUpper, b: HostUpper) -> Result<HostUpper, ProjectCommandError> {
    Ok(HostUpper {
        work_units: add(a.work_units, b.work_units)?,
        staged_bytes: add(a.staged_bytes, b.staged_bytes)?,
        resident_bytes: add(a.resident_bytes, b.resident_bytes)?,
    })
}
pub(super) fn zero_upper() -> HostUpper {
    HostUpper {
        work_units: 0,
        staged_bytes: 0,
        resident_bytes: 0,
    }
}
impl<L: Serialize + Clone + PartialEq> AttachmentWorking<L> {
    /// Charge only the chosen widget's inverse Slot memberships and the
    /// actual Definition rows they reach. The callback prices `checks` visits
    /// to this widget's host validation on either source or candidate.
    /// The caller prepays its borrowed source scan work before invoking this
    /// visitor. No Vec/owned queue or candidate is constructed here.
    pub fn affected_widgets_quote(
        &self,
        keys: impl IntoIterator<Item = CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let mut upper = zero_upper();
        for k in keys {
            let Some(set) = self.by_target.get(&k) else {
                continue;
            };
            let d = self.working_definition().ok_or_else(|| {
                invalid("affected Shared target requires authorized external descriptor")
            })?;
            set.try_visit_borrowed(|b, _| {
                let q = d.host_quote_for_binding(*b)?;
                upper = sum_upper(upper, self.binding_initial_check(*b)?)?;
                upper = sum_upper(
                    upper,
                    sum_upper(q.upper(zero_upper())?, callback(k, q.local_checks)?)?,
                )?;
                Ok::<_, ProjectCommandError>(())
            })?;
        }
        Ok(upper)
    }
    /// Read both actual Slot directions for a reversal. A retired target does
    /// not exist in the current tree: its key comes from the verified effect
    /// shape, not from assuming that absence costs nothing. The host supplies
    /// fallback row pricing for IDs absent from the current document.
    pub fn slot_effect_host_quote(
        &self,
        raw: &serde_json::Value,
        key: impl Fn(&serde_json::Value) -> Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("Slot effect requires authorized Definition quote"))?;
        let rows = raw
            .get("records")
            .and_then(|v| v.as_array())
            .ok_or_else(|| invalid("Slot quote shape"))?;
        let mut bill = zero_upper();
        for row in rows {
            let field = row
                .get("field")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid("Slot quote field missing"))?;
            let id = row
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid("Slot quote ID missing"))?;
            if field == "initial" {
                let id = id
                    .parse::<VariableId>()
                    .map_err(|_| invalid("initial quote ID"))?;
                if let Some(v) = self.initial.get(&id) {
                    let n = v.cost.native;
                    bill = sum_upper(
                        bill,
                        HostUpper {
                            work_units: add(n, v.cost.wire)?,
                            staged_bytes: n,
                            resident_bytes: n,
                        },
                    )?;
                }
                continue;
            }
            let id = id
                .parse::<BindingId>()
                .map_err(|_| invalid("binding quote ID"))?;
            let q = d.host_quote_for_binding(id)?;
            bill = sum_upper(bill, self.binding_initial_check(id)?)?;
            bill = sum_upper(bill, q.upper(zero_upper())?)?;
            if field == "target" {
                for item in [row.get("before"), row.get("after")]
                    .into_iter()
                    .flatten()
                    .filter(|v| !v.is_null())
                {
                    let id =
                        key(item).ok_or_else(|| invalid("Slot wire local identity unavailable"))?;
                    bill = sum_upper(bill, callback(id, q.local_checks.max(1))?)?;
                }
            }
        }
        Ok(bill)
    }
    /// One original Slot producer with the host-consumer part supplied by the
    /// enclosing domain. Selection of a raw locator here is numeric only;
    /// full asset, slot, definition and argument semantics are verified later.
    pub fn slot_prepare_host_upper(
        &self,
        r: &cell_semantics::SemanticActionRequest,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Err(invalid("Shared slot requires registered library source"));
        };
        let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.target.identity else {
            return Err(invalid("slot locator required"));
        };
        if r.operation.as_str() != "behavior.local_bind" {
            return Ok(zero_upper());
        }
        let b = path
            .as_str()
            .rsplit('/')
            .next()
            .ok_or_else(dupe)?
            .parse::<BindingId>()
            .map_err(|_| invalid("binding fee locator"))?;
        let q = d.host_quote_for_binding(b)?;
        let mut bill = sum_upper(q.upper(zero_upper())?, self.binding_initial_check(b)?)?;
        if let Some(old) = self.target(b) {
            bill = sum_upper(bill, callback((self.key)(old), q.local_checks)?)?;
        }
        if let Some(k) = new_target {
            bill = sum_upper(bill, callback(k, q.local_checks.max(1))?)?;
        }
        Ok(bill)
    }
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    pub(super) fn initial_reverse_paths(
        &self,
        q: &mut SlotQuote,
        n: usize,
    ) -> Result<(), ProjectCommandError> {
        if n == 0 {
            return Ok(());
        }
        q.paths(
            &self.initial_by_binding,
            n.checked_mul(2)
                .ok_or_else(|| budget("initial reverse paths"))?,
        )?;
        let count = self
            .initial
            .len()
            .checked_add(n)
            .ok_or_else(|| budget("initial reverse members"))?;
        let h = 2 * (usize::BITS - count.max(1).leading_zeros()) as usize + 2;
        let d = Map::<VariableId, ()>::operations_at_upper(h, count, n, n, n)
            .map_err(|_| budget("initial reverse members path"))?;
        q.paths_staged = add(q.paths_staged, d.staged_shallow_bytes)?;
        q.paths_retained = add(q.paths_retained, d.retained_shallow_bytes)?;
        Ok(())
    }
    pub(super) fn binding_initial_check(&self, b: BindingId) -> Result<HostUpper, ProjectCommandError> {
        let mut n = 0;
        if let Some(set) = self.initial_by_binding.get(&b) {
            set.try_visit_borrowed(|id, _| {
                let row = self.initial.get(id).ok_or_else(dupe)?;
                n = add(n, add(row.cost.native, row.cost.wire)?)?;
                Ok::<_, ProjectCommandError>(())
            })?;
        }
        Ok(HostUpper {
            work_units: add(n, n)?,
            staged_bytes: n,
            resident_bytes: n,
        })
    }
    pub(super) fn target_edit_extra(
        &self,
        shape: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<SlotQuote, ProjectCommandError> {
        let mut q = SlotQuote {
            values: shape,
            values_native: size_of::<L>() as u64 + 64,
            ..Default::default()
        };
        q.paths(&self.targets, 1)?;
        q.paths(&self.by_target, 2)?;
        let n = self.targets.len() + 1;
        let h = 2 * (usize::BITS - n.leading_zeros()) as usize + 2;
        let c = Map::<BindingId, ()>::operations_at_upper(h, n, 1, 1, 1)
            .map_err(|_| budget("target reverse scope"))?;
        q.paths_staged = add(q.paths_staged, c.staged_shallow_bytes)?;
        q.paths_retained = add(q.paths_retained, c.retained_shallow_bytes)?;
        Ok(q)
    }
    /// One combined quote for one real high-level request. `new_target` is
    /// only a fee locator extracted without granting author authority. Domain
    /// validation will still reject incomplete or wrong-owner semantic refs.
    #[allow(clippy::too_many_arguments)]
    pub fn compound_prepare_quote(
        &self,
        r: &cell_semantics::SemanticActionRequest,
        input: u64,
        event: (u64, u64, u64),
        local_shape: crate::BlueprintDefinitionWitnessShape,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<Option<HostUpper>, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Ok(None);
        };
        let op = r.operation.as_str();
        if let Some(q) = self.slot_prepare_quote(r, local_shape)? {
            return Ok(Some(sum_upper(
                q.upper()?,
                self.slot_prepare_host_upper(r, new_target, callback)?,
            )?));
        }
        let (mut u, mut target_cost) = if let Some(q) = d.handler_prepare_upper(r, input, event)? {
            (q, new_target.is_some())
        } else if let Some(q) = d.node_host_prepare_upper(r, input)? {
            (
                q,
                new_target.is_some() && !r.arguments.contains_key("behavior.binding"),
            )
        } else if let Some(q) = d.declaration_mutation_upper(r, input)? {
            (q, false)
        } else if let Some(q) = d.declaration_prepare_upper(r, input)? {
            (q, false)
        } else {
            return Ok(None);
        };
        let bound =
            |b: BindingId,
             callback: &mut dyn FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>|
             -> Result<HostUpper, ProjectCommandError> {
                let h = d.host_quote_for_binding(b)?;
                let mut upper = sum_upper(h.upper(zero_upper())?, self.binding_initial_check(b)?)?;
                if let Some(local) = self.target(b) {
                    upper = sum_upper(upper, callback((self.key)(local), h.local_checks.max(1))?)?;
                }
                Ok(upper)
            };
        if matches!(op, "behavior.variable_set" | "behavior.variable_delete") {
            if let Some(id) = fee_locator::<VariableId>(&r.target)
                && let Some(row) = self.initial.get(&id)
            {
                // A type conversion may emit a new representation of the
                // original value even though the request contains only a type.
                let mut q = SlotQuote::default();
                q.source(row.cost)?;
                q.source(row.cost)?;
                q.paths(&self.initial, 1)?;
                self.initial_reverse_paths(&mut q, 1)?;
                u = sum_upper(u, q.upper()?)?;
            }
        }
        if op == "behavior.binding_remove"
            && let Some(b) = fee_locator::<BindingId>(&r.target)
        {
            if let Some(row) = self.resources.get(&b) {
                let mut q = SlotQuote::default();
                q.source(row.cost)?;
                q.paths(&self.resources, 1)?;
                u = sum_upper(u, q.upper()?)?;
            }
            if let Some(row) = self.targets.get(&b) {
                let mut q = self.target_edit_extra(local_shape)?;
                q.source(row.cost)?;
                u = sum_upper(u, q.upper()?)?;
            }
            u = sum_upper(u, bound(b, &mut callback)?)?;
        }
        if let Some(cell_semantics::SemanticValue::Reference(br)) =
            r.arguments.get("behavior.binding")
            && let Some(id) = fee_locator::<BindingId>(br)
        {
            u = sum_upper(u, bound(id, &mut callback)?)?;
        }
        if matches!(
            op,
            "behavior.event_handler_ensure"
                | "behavior.event_handler_bind"
                | "behavior.local_reference_create"
                | "behavior.host_node_create"
        ) {
            // For a newly bound local the host can perform concrete target
            // lookup, category, getter/event eligibility, then validation of
            // the composed candidate. No guessing the selected widget's cost.
            if let Some(k) = new_target {
                u = sum_upper(u, callback(k, 6)?)?;
            }
            if op == "behavior.local_reference_create" {
                target_cost = true;
            }
            if target_cost {
                u = sum_upper(u, self.target_edit_extra(local_shape)?.upper()?)?;
            }
        }
        Ok(Some(u))
    }
}
pub(super) fn fee_locator<I: cell_id::TypedCellId>(r: &cell_semantics::SemanticRef) -> Option<I> {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.identity else {
        return None;
    };
    path.as_str().rsplit('/').next()?.parse().ok()
}

impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    /// Additional cost once the outer source has authenticated and prepaid its
    /// raw Slot scan. Pure cardinalities: no empty/mock tree is built to quote
    /// an actual tree, and no imported Definition rows are counted here.
    pub fn slot_opening_upper(
        initial: u64,
        resources: u64,
        targets: u64,
        raw: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        if std::mem::needs_drop::<L>() {
            return Err(invalid("local target native allocation not supported"));
        }
        let n = add(add(initial, resources)?, targets)?;
        if n > blueprint_definition::DefinitionLimits::default().declarations as u64 {
            return Err(budget("Slot opening declarations exceed limit"));
        }
        fn paths<K, V>(n: u64) -> Result<u64, ProjectCommandError> {
            Map::<K, V>::operations_at_upper(
                0,
                0,
                usize::try_from(n).map_err(|_| budget("Slot count width"))?,
                0,
                0,
            )
            .map(|v| v.staged_shallow_bytes)
            .map_err(|_| budget("Slot opening map paths"))
        }
        let base_staged = add(
            add(
                paths::<VariableId, Row<AuthorValue>>(initial)?,
                paths::<BindingId, Row<Resource>>(resources)?,
            )?,
            add(
                paths::<BindingId, Row<L>>(targets)?,
                add(
                    paths::<CellId, Map<BindingId, ()>>(targets)?,
                    paths::<BindingId, ()>(targets)?,
                )?,
            )?,
        )?;
        let staged = add(
            base_staged,
            add(
                paths::<BindingId, Map<VariableId, ()>>(initial)?,
                paths::<VariableId, ()>(initial)?,
            )?,
        )?;
        // Cold DTO capacity / nested typed AuthorValue map/array/String shapes
        // (actual SDK field count, no per-string map inflation). Source rows
        // are moved; temporary validation/pretty+canonical passes visit them.
        let maps = mul_bound(
            add(raw.objects.min(raw.fields), raw.fields / 5)?,
            (11 * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                + 12 * size_of::<usize>()
                + 256) as u64,
        )?;
        let vecs = mul_bound(
            add(raw.items, raw.arrays)?,
            (4 * size_of::<AuthorValue>()) as u64,
        )?;
        let payload = add(
            add(maps, vecs)?,
            add(
                mul_bound(raw.compact_bytes, 2)?,
                mul_bound(raw.strings, 64)?,
            )?,
        )?;
        let native = add(add(staged, payload)?, size_of::<Self>() as u64 + 256)?;
        let work = add(
            mul_bound(native, 2)?,
            mul_bound(add(add(raw.compact_bytes, raw.items)?, raw.fields)?, 8)?,
        )?;
        Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
            work_units: work,
            staged_bytes: native,
            resident_bytes: native,
        })
    }
}

pub(super) fn initial_binding(v: &AuthorValue) -> Option<BindingId> {
    if let AuthorValue::Binding(id) = v {
        Some(*id)
    } else {
        None
    }
}

/// Delta may propose previously unseen node/handler rows. Price that new
/// semantic material without constructing owned rows to find their shape.
pub(super) fn visit_new_host_records(
    v: &serde_json::Value,
    depth: usize,
    found: &mut dyn FnMut(&serde_json::Value) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    if depth > 128 {
        return Err(budget("Definition quote nesting exceeds limit"));
    }
    match v {
        serde_json::Value::Object(m) => {
            // Exact author records: ignore larger objects that merely contain
            // incidental matching text. Shapes from rejected records remain
            // charged by the original strict decoder/validator.
            if m.contains_key("template") && m.contains_key("pins") && m.contains_key("property")
                || m.contains_key("host_event")
                    && m.contains_key("event")
                    && m.contains_key("entry")
                    && m.contains_key("graph")
            {
                found(v)?;
            }
            for value in m.values() {
                visit_new_host_records(value, depth + 1, found)?
            }
        }
        serde_json::Value::Array(a) => {
            for value in a {
                visit_new_host_records(value, depth + 1, found)?;
            }
        }
        _ => {}
    }
    Ok(())
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    pub(super) fn one_binding_upper(
        &self,
        b: BindingId,
        callback: &mut impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("missing indexed binding source"))?;
        let h = d.host_quote_for_binding(b)?;
        let mut u = sum_upper(h.upper(zero_upper())?, self.binding_initial_check(b)?)?;
        if let Some(local) = self.target(b) {
            u = sum_upper(u, callback((self.key)(local), h.local_checks)?)?;
        }
        Ok(u)
    }
    /// Separate bill above the typed component's transition quote: this is
    /// for the owner calling validate_affected_host on the composed candidate.
    /// The input visitor must already have its bounded work allowance.
    pub fn definition_effect_host_quote(
        &self,
        delta: &serde_json::Value,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        use crate::{BlueprintDefinitionRecordKey as K, GraphTarget, NodeProperty};
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("missing indexed host scope"))?;
        let mut bill = zero_upper();
        d.visit_changed_record_keys_for_quote(delta, |key| {
            let mut one = HostCheckQuote::default();
            one.key()?;
            match key {
                K::Variable(id) => {
                    if let Some(v) = self.initial.get(&id) {
                        one.add(add(v.cost.wire, v.cost.native)?, v.cost.native, 0)?;
                    }
                }
                K::Binding(b) => bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?,
                K::Event(id) => d.visit_event_handler_fee(id, |h| {
                    if let Some(b) = h.target {
                        bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                    } else {
                        one.add(1024, 1024, 1)?;
                    }
                    Ok(())
                })?,
                K::Handler(id) => {
                    if let Some(h) = d.handler_row(id) {
                        if let Some(b) = h.target {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        } else {
                            one.add(1024, 1024, 1)?;
                        }
                    }
                }
                K::Node(g, id) => {
                    if let Some(graph) = d.graph(GraphTarget::Definition {
                        definition: d.id(),
                        graph: g,
                    }) && let Some(node) = graph.node(id)
                    {
                        if let NodeProperty::Binding(Some(b)) = node.property {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                        if let NodeProperty::HostCall(ref call) = node.property
                            && call.operation.is_some()
                        {
                            let c = d.component_host_catalog_bound()?;
                            one.add(c.work_units, c.staged_bytes.max(c.resident_bytes), 0)?;
                            let mut success = Ok(());
                            d.visit_getter_bindings(g, id, |b| {
                                if success.is_ok() {
                                    success = self.one_binding_upper(b, &mut callback).and_then(
                                        |extra| {
                                            bill = sum_upper(bill, extra)?;
                                            Ok(())
                                        },
                                    );
                                }
                            })?;
                            success?;
                        }
                        if let NodeProperty::LibraryCall(call) = &node.property
                            && let Some(blueprint_definition::LibraryContextTarget::Binding {
                                binding,
                            }) = call.context_target
                        {
                            bill =
                                sum_upper(bill, self.one_binding_upper(binding, &mut callback)?)?;
                        }
                    }
                }
                K::Wire(g, from, _, to, _) => {
                    if let Some(graph) = d.graph(GraphTarget::Definition {
                        definition: d.id(),
                        graph: g,
                    }) {
                        for n in [from, to] {
                            if let Some(node) = graph.node(n)
                                && let NodeProperty::Binding(Some(b)) = node.property
                            {
                                bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                            }
                        }
                    }
                }
                _ => {}
            }
            bill = sum_upper(bill, one.upper(zero_upper())?)?;
            Ok(())
        })?;
        visit_new_host_records(delta, 0, &mut |v| {
            if let Some(b) = v
                .get("target")
                .and_then(|b| b.as_str())
                .and_then(|s| s.parse().ok())
            {
                bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
            }
            if let Some(p) = v.get("property") {
                match p.get("kind").and_then(|s| s.as_str()) {
                    Some("host_call")
                        if p.get("value")
                            .and_then(|p| p.get("operation"))
                            .is_some_and(|op| !op.is_null()) =>
                    {
                        let c = d.component_host_catalog_bound()?;
                        bill = sum_upper(
                            bill,
                            HostUpper {
                                work_units: c.work_units,
                                staged_bytes: c.staged_bytes,
                                resident_bytes: c.resident_bytes,
                            },
                        )?;
                    }
                    Some("binding") => {
                        if let Some(b) = p
                            .get("value")
                            .and_then(|p| p.as_str())
                            .and_then(|s| s.parse().ok())
                        {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                    }
                    Some("library_call") => {
                        if let Some(b) = p
                            .get("value")
                            .and_then(|v| v.get("context_target"))
                            .and_then(|v| v.get("binding"))
                            .and_then(|b| b.as_str())
                            .and_then(|s| s.parse().ok())
                        {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        Ok(bill)
    }
}

impl<L: Serialize + Clone + PartialEq> AttachmentWorking<L> {
    /// Additional price of regenerating and comparing the *original* cause.
    /// `raw_delta` is the normalized Definition effect; `raw_slot` may exist
    /// alone. The enclosing Project must reserve bounded request-decode and
    /// quote scratch before constructing `original`. A reverse caller pays
    /// its actual inverse reducer separately, then this original-cause phase.
    #[allow(clippy::too_many_arguments)]
    pub fn compound_replay_cause_upper(
        &self,
        raw_delta: Option<&serde_json::Value>,
        raw_slot: Option<&serde_json::Value>,
        original: &cell_semantics::SemanticActionRequest,
        reverse: bool,
        request_bytes: u64,
        event: (u64, u64, u64),
        local_shape: crate::BlueprintDefinitionWitnessShape,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<Option<HostUpper>, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Ok(None);
        };
        if raw_delta.is_none() && raw_slot.is_none() {
            return Ok(None);
        }
        let mut cost = zero_upper();
        let mut from_restored_graph = false;
        if let Some(delta) = raw_delta {
            if delta.get("definition_declarations").is_none() {
                return Ok(None);
            }
            if reverse && original.operation.as_str() == "behavior.graph_delete" {
                // The actual inverse can reintroduce exactly this previously
                // removed graph. Do not ask the after-root to price its rows.
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                    &original.target.identity
                else {
                    return Err(invalid("original graph target absent"));
                };
                let id = path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("original graph locator missing"))?;
                from_restored_graph = d
                    .graph(crate::GraphTarget::Definition {
                        definition: d.id(),
                        graph: id,
                    })
                    .is_none();
                if from_restored_graph
                    && !delta
                        .get("definition_declarations")
                        .and_then(|v| v.get("edits"))
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|edits| {
                            edits.iter().any(|e| {
                                e.get("key")
                                    .and_then(|k| k.get("graph"))
                                    .and_then(serde_json::Value::as_str)
                                    .and_then(|s| s.parse().ok())
                                    == Some(id)
                                    && e.get("before").is_some_and(|v| !v.is_null())
                            })
                        })
                {
                    return Err(invalid("original removed graph has no source records"));
                }
            }
            cost = sum_upper(
                cost,
                d.restored_declaration_cause_scope(delta, request_bytes, reverse)?,
            )?;
        }
        let producer = if original.operation.as_str() == "blueprint.library_call_create" {
            // This lane is specifically the persisted metadata-changing
            // install. In the post-effect root its callable is now retained.
            // A retained-only fast quote would omit the whole original SDK
            // parse/validation, first import, callable, node and epoch build.
            d.builtin_call_prepare_upper(original, request_bytes)?
        } else if from_restored_graph {
            // All rows the original deletion visits belong to that one
            // reintroduced graph and are bounded above. Still pay its input.
            Some(crate::BlueprintDefinitionWitnessShape::from_value(&original.arguments)?.upper()?)
        } else {
            self.compound_prepare_quote(
                original,
                request_bytes,
                event,
                local_shape,
                new_target,
                &mut callback,
            )?
        };
        let producer =
            producer.ok_or_else(|| invalid("no measured producer for original compound action"))?;
        cost = sum_upper(cost, producer)?;
        if let Some(slot) = raw_slot {
            // Pay exact expected Slot comparison; on inverse the original
            // values/targets can be present only in its supplied before rows.
            let raw = crate::BlueprintDefinitionWitnessShape::from_value(slot)?.upper()?;
            cost = sum_upper(cost, raw)?;
            if reverse {
                cost = sum_upper(cost, self.slot_transition_quote(slot)?.upper()?)?;
                // A generic target has no universal raw key representation.
                // Use the original request locator supplied by the host; its
                // full slot_effect_host_quote on both concrete endpoint IDs is
                // independently required on the real inverse application.
                if let Some(k) = new_target {
                    cost = sum_upper(cost, callback(k, 1)?)?;
                }
            }
        }
        Ok(Some(cost))
    }
}

impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub(crate) fn target_key_for_binding(&self, id: BindingId) -> Option<CellId> {
        self.target(id).map(self.key)
    }

    /// In a graph transaction Slot edits only append fresh local target rows.
    /// Every intermediate forward source, including one restored from Undo, has
    /// at most current_len + births bindings. Reverse groups cannot be larger
    /// than the complete live target table. Use the AVL population bound for
    /// all three paths because the restored source can have a different shape.
    pub(crate) fn sequence_target_births_upper(
        &self,
        count: usize,
        local: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<HostUpper, ProjectCommandError> {
        if count == 0 {
            return Ok(zero_upper());
        }
        if std::mem::needs_drop::<L>() {
            return Err(invalid(
                "sequence local target requires a fixed native shape",
            ));
        }
        let n = self
            .targets
            .len()
            .checked_add(count)
            .ok_or_else(|| budget("sequence Slot cardinality"))?;
        let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize + 2;
        fn paths<K, V>(h: usize, n: usize, count: usize) -> Result<u64, ProjectCommandError> {
            // Map::inserted may replace the outer group when another binding
            // already targets the same host. Pay for either outcome.
            Map::<K, V>::operations_at_upper(h, n, count, count, 0)
                .map(|p| p.staged_shallow_bytes.max(p.retained_shallow_bytes))
                .map_err(|_| budget("sequence Slot path cardinality"))
        }
        let paths = add(
            paths::<BindingId, Row<L>>(h, n, count)?,
            add(
                paths::<CellId, Map<BindingId, ()>>(h, n, count)?,
                paths::<BindingId, ()>(h, n, count)?,
            )?,
        )?;
        // Each produced row is also compared, applied through a one-member
        // duplicate guard, accumulated and witnessed in both directions.
        let row = crate::BlueprintDefinitionWitnessShape::from_value(&self.slot)?
            .checked_add(local)?
            .checked_add(crate::BlueprintDefinitionWitnessShape {
                records: 1,
                objects: 2,
                fields: 6,
                strings: 12,
                arrays: 1,
                items: 1,
                compact_bytes: 384,
            })?;
        // Each intermediate reducer builds one independent witness and its
        // own duplicate-ID set. Pay each fixed stage even when several births
        // share an outer map path. AVL path growth itself is paid only once in
        // the cumulative paths plan above.
        let single = SlotQuote {
            values: row,
            paths_staged: 0,
            paths_retained: 0,
            values_native: (11 * (size_of::<(usize, CellId)>() + size_of::<SlotEdit<L>>())
                + size_of::<L>()
                + 256) as u64,
        }
        .upper()?;
        Ok(HostUpper {
            work_units: add(paths, mul_bound(single.work_units, count as u64)?)?,
            staged_bytes: add(paths, mul_bound(single.staged_bytes, count as u64)?)?,
            resident_bytes: add(paths, mul_bound(single.resident_bytes, count as u64)?)?,
        })
    }
}
