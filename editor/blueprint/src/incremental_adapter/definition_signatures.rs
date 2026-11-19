//! Mutable declaration *sources* are immutable row leases. Replacing one
//! declaration replaces its own measured port slices and lookup paths.
use super::*;
use blueprint_definition::{
    EventId, SignatureLookup, SignatureSlice, SignatureSliceKey, SignatureSliceMeasure,
    SignatureSliceOwner,
};
use definition_declarations::{DeclKey as K, DeclValue as V};
#[derive(Clone)]
enum Lease {
    Event(Arc<EventDeclaration>),
    Interface(Arc<InterfaceDeclaration>),
}
#[derive(Clone)]
struct Ports {
    row: Lease,
    outputs: bool,
}
impl SignatureSliceOwner for Ports {
    fn source(&self) -> SignatureSlice<'_> {
        SignatureSlice::Ports(match &self.row {
            Lease::Event(e) => &e.parameters,
            Lease::Interface(i) => {
                if self.outputs {
                    &i.outputs
                } else {
                    &i.inputs
                }
            }
        })
    }
}
#[derive(Clone, Default)]
pub(super) struct SignatureRows {
    changed: PersistentAuthorMap<K, Lease>,
    proofs: PersistentAuthorMap<SignatureSliceKey, SignatureSliceMeasure>,
    ports: PersistentAuthorMap<PortId, (K, usize, bool)>,
}
impl SignatureRows {
    pub(super) fn cold(d: &BlueprintDefinition) -> Self {
        let mut s = Self::default();
        for row in &d.events {
            s.index(K::Event(row.id), &row.parameters, false, true);
        }
        for row in &d.interfaces {
            s.index(K::Interface(row.id), &row.inputs, false, true);
            s.index(K::Interface(row.id), &row.outputs, true, true);
        }
        s
    }
    fn index(&mut self, k: K, ports: &[PortDeclaration], out: bool, add: bool) {
        for (i, p) in ports.iter().enumerate() {
            self.ports = if add {
                self.ports.inserted(p.id, (k, i, out)).0
            } else {
                self.ports.removed(&p.id).0
            };
        }
    }
    pub(super) fn update(
        &mut self,
        k: K,
        before: Option<&V>,
        current: Option<&Arc<EventDeclaration>>,
        interface: Option<&Arc<InterfaceDeclaration>>,
    ) -> Result<(), ProjectCommandError> {
        if !matches!(k, K::Interface(_) | K::Event(_)) {
            return Ok(());
        }
        match before {
            Some(V::Event(e)) => self.index(k, &e.parameters, false, false),
            Some(V::Interface(i)) => {
                self.index(k, &i.inputs, false, false);
                self.index(k, &i.outputs, true, false);
            }
            _ => {}
        }
        if let Some(old) = self.changed.get(&k).cloned() {
            for out in [false, true] {
                if out && matches!(old, Lease::Event(_)) {
                    continue;
                }
                let p = Ports {
                    row: old.clone(),
                    outputs: out,
                };
                if !p.source().is_empty() {
                    self.proofs = self.proofs.removed(&p.source().key()).0;
                }
            }
            self.changed = self.changed.removed(&k).0;
        }
        let row = match (current, interface) {
            (Some(e), None) => {
                self.index(k, &e.parameters, false, true);
                Lease::Event(e.clone())
            }
            (None, Some(i)) => {
                self.index(k, &i.inputs, false, true);
                self.index(k, &i.outputs, true, true);
                Lease::Interface(i.clone())
            }
            _ => return Ok(()),
        };
        for out in [false, true] {
            if out && matches!(row, Lease::Event(_)) {
                continue;
            }
            let owner = Ports {
                row: row.clone(),
                outputs: out,
            };
            let slice = owner.source();
            if !slice.is_empty() {
                let key = slice.key();
                let proof = SignatureSliceMeasure::from_owner(Arc::new(owner))
                    .map_err(|e| invalid(e.to_string()))?;
                self.proofs = self.proofs.inserted(key, proof).0;
            }
        }
        self.changed = self.changed.inserted(k, row).0;
        Ok(())
    }
    pub(super) fn event<'a>(
        &'a self,
        working: &'a Working,
        id: EventId,
    ) -> Option<&'a EventDeclaration> {
        working.current_members.event(id)?;
        match self.changed.get(&K::Event(id)) {
            Some(Lease::Event(e)) => Some(e),
            _ => working.original_signature()?.event(id),
        }
    }
    pub(super) fn interface<'a>(
        &'a self,
        working: &'a Working,
        id: ExportId,
    ) -> Option<&'a InterfaceDeclaration> {
        working.interfaces.get(&id)?;
        match self.changed.get(&K::Interface(id)) {
            Some(Lease::Interface(row)) => Some(row),
            _ => working.original_signature()?.interface(id),
        }
    }
    pub(super) fn parameter<'a>(
        &'a self,
        w: &'a Working,
        graph: GraphId,
        id: PortId,
    ) -> Option<&'a PortDeclaration> {
        let (k, index, out) = *self.ports.get(&id)?;
        match k {
            K::Event(e) if w.current_members.graph_event_source_count(graph, e) > 0 => {
                self.event(w, e)?.parameters.get(index)
            }
            K::Interface(i) if !out => {
                let row = self.interface(w, i)?;
                if row.graph == Some(graph) {
                    row.inputs.get(index)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    pub(super) fn proof(&self, s: SignatureSlice<'_>) -> Option<SignatureSliceMeasure> {
        self.proofs.get(&s.key()).cloned()
    }
    pub(super) fn retained(&self) -> Result<u64, ProjectCommandError> {
        node_budget::sum(&[
            node_budget::map::<K, Lease>(self.changed.len())?,
            node_budget::map::<PortId, (K, usize, bool)>(self.ports.len())?,
            node_budget::map::<SignatureSliceKey, SignatureSliceMeasure>(self.proofs.len())?,
            node_budget::caller_arc_shallow::<Ports>()?
                .checked_mul(self.proofs.len() as u64)
                .ok_or_else(|| invalid("signature lease overflow"))?,
        ])
    }
    pub(super) fn cold_cost(
        ports: u64,
    ) -> Result<definition_headers::OpeningCost, ProjectCommandError> {
        let n = usize::try_from(ports).map_err(|_| invalid("signature port width"))?;
        Ok(definition_headers::OpeningCost {
            stage: PersistentAuthorMap::<PortId, (K, usize, bool)>::default()
                .insert_values_upper(n)
                .map_err(|_| invalid("signature port paths overflow"))?
                .staged_shallow_bytes,
            retained: node_budget::map::<PortId, (K, usize, bool)>(n)?,
        })
    }
}
impl Working {
    pub(super) fn shape_for(
        &self,
        g: GraphId,
        view: blueprint_definition::SignatureNodeView<'_>,
    ) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
        if self.headers.is_some() {
            super::signature_metrics::CurrentEntryLookup::from_inline(
                self,
                g,
                view.id,
                view.template,
            )?
            .shape(g, view)
        } else {
            self.signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("signature sources missing"))?
                .shape(g, view)
        }
        .map_err(|e| invalid(e.to_string()))
    }
    pub(super) fn emit_signature_for(
        &self,
        g: GraphId,
        view: blueprint_definition::SignatureNodeView<'_>,
    ) -> Result<Vec<PinDefinition>, ProjectCommandError> {
        if self.headers.is_some() {
            let current = super::signature_metrics::CurrentEntryLookup::from_inline(
                self,
                g,
                view.id,
                view.template,
            )?;
            current.recipe(g, view).and_then(|v| v.emit())
        } else {
            self.signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("signature sources absent"))?
                .recipe(g, view)
                .and_then(|r| r.emit())
        }
        .map_err(|e| invalid(e.to_string()))
    }
}
