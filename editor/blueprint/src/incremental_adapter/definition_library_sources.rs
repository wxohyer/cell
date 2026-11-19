//! A changed library import invalidates the callable/type/host resolution
//! source. Rebuild that compiler input from immutable metadata only. No live
//! graph, node, slot, presentation or handler body is in this projection.
use super::*;
use definition_declarations::{DeclEdit, DeclKey as K, DeclValue as V};
use definition_headers::Row;
pub(super) type LibraryRows = ordered_members::OrderedMembers<LibraryImportId, Row<LibraryImport>>;

#[derive(Clone, Copy)]
pub(super) struct PublishedMetadataSize {
    pub(super) counts: signature_cache_budget::DecodedSignatureCounts,
    pub(super) shape: BlueprintDefinitionWitnessShape,
    pub(super) fields: usize,
    pub(super) literals: usize,
    pub(super) literal_bytes: usize,
}
impl PublishedMetadataSize {
    pub(super) fn read(d: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let (fields, literal_bytes, literals) = d
            .validated_library_inventory(Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        Ok(Self {
            fields,
            literals,
            literal_bytes,
            counts: signature_cache_budget::DecodedSignatureCounts::from_metadata(d)?,
            shape: BlueprintDefinitionWitnessShape::from_value(&(
                &d.types,
                &d.imports,
                &d.library_imports,
            ))?,
        })
    }
}
pub(super) struct LibraryEpoch {
    pub(super) source: Arc<BlueprintDefinition>,
    pub(super) size: PublishedMetadataSize,
    pub(super) baseline: Arc<signature_metrics::SignatureMetrics>,
    pub(super) baseline_native: u64,
}
impl Working {
    pub(super) fn schema_source(&self) -> &BlueprintDefinition {
        self.library_epoch
            .as_ref()
            .map_or_else(|| self.base.document.definition(), |e| e.source.as_ref())
    }
    pub(super) fn original_signature(&self) -> Option<&signature_metrics::SignatureMetrics> {
        self.library_epoch
            .as_ref()
            .map(|e| e.baseline.as_ref())
            .or(self.signature_metrics.as_deref())
    }
    fn rebuild_library_epoch(&mut self) -> Result<(), ProjectCommandError> {
        let base = self.base.document.definition();
        let h = self
            .headers
            .as_ref()
            .ok_or_else(|| invalid("current import source unavailable"))?;
        let original = self
            .library_epoch
            .as_ref()
            .map(|e| (e.baseline.clone(), e.baseline_native))
            .unwrap_or_else(|| {
                (
                    self.signature_metrics
                        .as_ref()
                        .expect("indexed signatures")
                        .clone(),
                    self.signature_native,
                )
            });
        if h.library_imports.len() == base.library_imports.len()
            && h.library_imports
                .iter()
                .zip(&base.library_imports)
                .all(|((_, r), v)| std::ptr::eq(r.read(&base.library_imports), v))
        {
            if let (Some(users), Some(current)) = (
                self.indexes().declaration_users.as_deref(),
                self.signature_metrics.as_deref(),
            ) {
                users.validate_host_epoch(current, &original.0)?;
            }
            self.signature_metrics = Some(original.0);
            self.signature_native = original.1;
            self.library_epoch = None;
            return Ok(());
        }
        let mut source = BlueprintDefinition::new(base.id);
        source.types = base.types.clone();
        source.imports = base.imports.clone();
        source.library_imports = h
            .library_imports
            .iter()
            .map(|(_, r)| r.read(&base.library_imports).clone())
            .collect();
        source
            .validate_all_type_references()
            .map_err(|e| invalid(e.to_string()))?;
        let source = Arc::new(source);
        let native = node_budget::sum(&[
            node_budget::native(source.as_ref(), true)?,
            node_budget::caller_arc_shallow::<LibraryEpoch>()?,
            node_budget::caller_arc_shallow::<BlueprintDefinition>()?,
        ])?;
        let (metrics, retained) =
            signature_construction::build_from_source(self.base.clone(), Some(source.clone()))?;
        if let (Some(users), Some(previous)) = (
            self.indexes().declaration_users.as_deref(),
            self.signature_metrics.as_deref(),
        ) {
            users.validate_host_epoch(previous, &metrics)?;
        }
        self.signature_metrics = Some(metrics);
        self.signature_native = node_budget::sum(&[original.1, native, retained])?;
        let size = PublishedMetadataSize::read(&source)?;
        self.library_epoch = Some(Arc::new(LibraryEpoch {
            source,
            size,
            baseline: original.0,
            baseline_native: original.1,
        }));
        Ok(())
    }
    pub(super) fn install_library_import(
        &mut self,
        id: LibraryImportId,
        e: &DeclEdit,
        a: Option<&V>,
        b: Option<&V>,
    ) -> Result<i128, ProjectCommandError> {
        let row = super::definition_declaration_store::selector(|v: &V| {
            if let V::LibraryImport(r) = v
                && r.id == id
            {
                Some(r)
            } else {
                None
            }
        });
        let (a, b) = (
            super::definition_declaration_store::requested(a, &row)?,
            super::definition_declaration_store::requested(b, row)?,
        );
        if a.into_iter()
            .chain(b)
            .any(|r| r.package_source.is_some() || r.reference_owner.is_some())
        {
            return Err(invalid(
                "external library source requires resource transaction",
            ));
        }
        let (left, right) = super::definition_declaration_store::anchors(e, |k| {
            if let K::LibraryImport(i) = k {
                Some(i)
            } else {
                None
            }
        })?;
        let h = self
            .headers
            .as_ref()
            .ok_or_else(|| invalid("current library source absent"))?;
        let count = h.library_imports.len();
        let mut bytes = super::definition_declaration_store::array_bytes(a, b, count, 10);
        // library_imports is absent when empty, at the Definition field indent.
        let field = (8 + 1 + 2 + 2 + 1 + "\"library_imports\"".len()) as i128;
        if a.is_none() && count == 0 {
            bytes += field;
        }
        if b.is_none() && count == 1 {
            bytes -= field;
        }
        let base = self.base.document.definition();
        let rows = super::definition_declaration_store::update_row(
            &h.library_imports,
            id,
            &base.library_imports,
            a,
            b,
            left,
            right,
        )?;
        let h = Arc::make_mut(self.headers.as_mut().expect("indexed headers"));
        let previous = h.canonical_calls.retained()?;
        h.canonical_calls.update(a, b)?;
        h.retained = h
            .retained
            .checked_sub(previous)
            .and_then(|n| n.checked_add(h.canonical_calls.retained().ok()?))
            .ok_or_else(|| invalid("canonical callable proof retained overflow"))?;
        h.library_imports = rows;
        self.rebuild_library_epoch()?;
        Ok(bytes)
    }
}
impl BlueprintWorkingDefinition {
    pub(super) fn current_library_import(&self, id: LibraryImportId) -> Option<&LibraryImport> {
        let source = &self.state.base.document.definition().library_imports;
        self.state
            .headers
            .as_ref()?
            .library_imports
            .get(&id)
            .map(|row| row.read(source))
    }
    pub fn current_library_imports(&self) -> impl Clone + ExactSizeIterator<Item = &LibraryImport> {
        let source = &self.state.base.document.definition().library_imports;
        match &self.state.headers {
            Some(h) => definition_headers::Rows::Current {
                rows: h.library_imports.iter(),
                source,
            },
            None => definition_headers::Rows::Baseline(source.iter()),
        }
    }
}
impl Working {
    pub(super) fn library_epoch_update_upper(
        &self,
        incoming: BlueprintDefinitionWitnessShape,
        functions: u64,
        callable_ports: u64,
        types: u64,
        fields: u64,
        variants: u64,
        exact_refs: u64,
        text: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        node_budget::library_source_epoch_upper(
            self,
            incoming,
            functions,
            callable_ports,
            types,
            fields,
            variants,
            exact_refs,
            text,
        )
    }
}
#[derive(Clone, Default)]
pub(super) struct CanonicalCalls {
    by_content: PersistentAuthorMap<(db::BlobId, usize, db::BlobId, usize), LibraryImportId>,
}
impl CanonicalCalls {
    pub(super) fn cold(d: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut c = Self::default();
        for r in &d.library_imports {
            c.update(None, Some(r))?;
        }
        Ok(c)
    }
    pub(super) fn update(
        &mut self,
        old: Option<&LibraryImport>,
        new: Option<&LibraryImport>,
    ) -> Result<(), ProjectCommandError> {
        for (r, add) in [(old, false), (new, true)] {
            let Some(r) = r.filter(|r| r.package_source.is_none() && r.reference_owner.is_none())
            else {
                continue;
            };
            let bytes = serde_json::to_vec(&r.library).map_err(|e| invalid(e.to_string()))?;
            let spec = (db::BlobId::for_bytes(&bytes), bytes.len());
            drop(bytes);
            for c in &r.callables {
                let b = serde_json::to_vec(c).map_err(|e| invalid(e.to_string()))?;
                let key = (spec.0, spec.1, db::BlobId::for_bytes(&b), b.len());
                if add {
                    if self.by_content.get(&key).is_some() {
                        return Err(invalid("repeated canonical callable source"));
                    }
                    self.by_content = self.by_content.inserted(key, r.id).0;
                } else {
                    if self.by_content.get(&key) != Some(&r.id) {
                        return Err(invalid("canonical callable source changed"));
                    }
                    self.by_content = self.by_content.removed(&key).0;
                }
            }
        }
        Ok(())
    }
    pub(super) fn retained(&self) -> Result<u64, ProjectCommandError> {
        node_budget::map::<(db::BlobId, usize, db::BlobId, usize), LibraryImportId>(
            self.by_content.len(),
        )
    }
    pub(super) fn opening(
        count: usize,
    ) -> Result<definition_headers::OpeningCost, ProjectCommandError> {
        type Table = PersistentAuthorMap<(db::BlobId, usize, db::BlobId, usize), LibraryImportId>;
        let stage = Table::default()
            .insert_values_upper(count)
            .map_err(|_| invalid("callable proof construction overflow"))?
            .staged_shallow_bytes;
        Ok(definition_headers::OpeningCost {
            stage,
            retained: node_budget::map::<(db::BlobId, usize, db::BlobId, usize), LibraryImportId>(
                count,
            )?,
        })
    }
}
impl BlueprintWorkingDefinition {
    /// Exact current content hint for a metadata-preserving portable call.
    /// Other spellings still go through the ordinary strict creation planner.
    pub fn has_canonical_retained_call(&self, spec_bytes: &[u8], ref_bytes: &[u8]) -> bool {
        self.state.headers.as_ref().is_some_and(|h| {
            h.canonical_calls
                .by_content
                .get(&(
                    db::BlobId::for_bytes(spec_bytes),
                    spec_bytes.len(),
                    db::BlobId::for_bytes(ref_bytes),
                    ref_bytes.len(),
                ))
                .is_some()
        })
    }
}

/// Local nominal dependency in an explicitly typed author value. Qualified
/// imports from other owners keep their own source identity.
pub(super) fn nominal(ty: PinType) -> Option<LibraryImportId> {
    if let PinType::LibraryType { import, .. } = ty {
        Some(import)
    } else {
        None
    }
}
pub(super) fn collect_value_imports(v: &AuthorValue, uses: &mut BTreeSet<LibraryImportId>) {
    match v {
        AuthorValue::Array { ty, items } => {
            uses.extend(nominal(*ty));
            for v in items {
                collect_value_imports(v, uses);
            }
        }
        AuthorValue::Struct { ty, fields } => {
            uses.extend(nominal(*ty));
            for v in fields.values() {
                collect_value_imports(v, uses);
            }
        }
        AuthorValue::Enum { ty, .. } => uses.extend(nominal(*ty)),
        _ => {}
    }
}
