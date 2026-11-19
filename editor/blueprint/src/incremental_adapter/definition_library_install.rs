//! A builtin portable callable's exact metadata and its first node belong to
//! one owner transaction. Package-source descriptors are an independent
//! Project resource/authorization protocol and never use this pure producer.
use super::*;
use crate::function_library::{CreationPlan, creation_request};
use blueprint_definition::function_library::ImplementationRef;

impl BlueprintWorkingDefinition {
    pub fn prepare_builtin_call_install(
        &self,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<Option<(serde_json::Value, Self, NodeId)>, ProjectCommandError> {
        self.prepare_builtin_call_install_in(revision, r, ctx, None)
    }
    pub(super) fn prepare_builtin_call_install_in(
        &self,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
        original: Option<&[DeclEdit]>,
    ) -> Result<Option<(serde_json::Value, Self, NodeId)>, ProjectCommandError> {
        if r.operation.as_str() != "blueprint.library_call_create" {
            return Ok(None);
        }
        if !matches!(
            r.arguments.get("blueprint.package_source"),
            None | Some(SemanticValue::Null)
        ) {
            return Ok(None);
        }
        let Some((owner, GraphTarget::Definition { definition, graph })) =
            crate::parse_graph_target(&r.target)
        else {
            return Err(invalid("library creation needs complete graph"));
        };
        if r.dry_run
            || ctx.asset() != self.asset()
            || owner != self.asset().into_raw()
            || definition != self.id()
            || r.expected_revision != Some(revision)
            || crate::behavior::author_identity::current_context().as_ref() != Some(ctx)
        {
            return Err(invalid(
                "library source owner/Definition/original context differs",
            ));
        }
        cell_project::validate_domain_request(crate::behavior::behavior_operation_schema_ref(), r)?;
        if let (Some(SemanticValue::Text(spec)), Some(SemanticValue::Text(reference))) = (
            r.arguments.get("blueprint.library_spec"),
            r.arguments.get("blueprint.callable_ref"),
        ) && self.has_canonical_retained_call(spec.as_bytes(), reference.as_bytes())
        {
            return Ok(None); // exact metadata unchanged, ordinary node producer must still validate the actual request
        }
        let (entry, position) = creation_request(r)?;
        if entry.package_source.is_some()
            || !matches!(
                &entry.reference.implementation,
                ImplementationRef::Builtin { .. }
            )
        {
            return Ok(None);
        }
        let plan = CreationPlan::new_iter(self.current_library_imports(), &entry)?;
        if !plan.metadata_changes() {
            return Ok(None);
        }
        let birth = node_insert::NodeCreateBirth::from_context(ctx);
        let n = crate::project_adapter::confirmed_create_id(r, &birth)?;
        let fresh = cell_id::NamespacedIdGenerator::new(*n.as_raw()).derive("library-import");
        let (node, presentation) = plan.materialize(n, fresh, position)?;
        let (existing, row) = plan
            .metadata(fresh)
            .ok_or_else(|| invalid("library metadata missing"))?;
        let mut b = Builder {
            working: self.state.as_ref().clone(),
            original,
            edits: vec![],
        };
        if existing.is_some() {
            b.replace(
                DeclKey::LibraryImport(row.id),
                DeclValue::LibraryImport(row),
            )?;
        } else {
            b.append(
                DeclKey::LibraryImport(row.id),
                DeclValue::LibraryImport(row),
            )?;
        }
        b.append(
            DeclKey::Node(graph, n),
            DeclValue::Node {
                node,
                presentation: Some(presentation),
            },
        )?;
        b.working.finish_declaration_batch(&b.edits, false)?;
        let next = Self {
            state: Arc::new(b.working),
        };
        next.validate_changed_members(&b.edits, false)?;
        let p = Payload {
            owner: self.asset(),
            definition: self.id(),
            edits: b.edits,
        };
        p.shape(self.asset())?;
        let delta = serde_json::to_value(Envelope {
            definition_declarations: p,
        })
        .map_err(|e| invalid(e.to_string()))?;
        Ok(Some((delta, next, n)))
    }
}
