//! Formal adapter preparation owns one immutable derived environment. The Core
//! supplies the existing preparation budget; no token/session/quota is created.
use super::*;
#[cfg(test)]
use blueprint::HostCatalogView;
use blueprint::{HostCatalogIdentity, HostCatalogSource, HostCatalogVisitor, HostOperationSpec};
use cell_project::{ProjectDomainPreparationBudget, ProjectDomainSchema};
use std::sync::OnceLock;

/// Configuration is immutable for an adapter's complete lifetime. Reconfigure
/// by replacing the adapter/root at the owning idle boundary, never in-place.
pub(crate) enum ImmutableCatalogSource {
    Builtin,
    #[cfg(test)]
    Frozen {
        namespace: String,
        generation: u64,
        schema: u32,
        rules: u32,
        specs: Arc<[HostOperationSpec]>,
    },
}
impl Default for ImmutableCatalogSource {
    fn default() -> Self {
        Self::Builtin
    }
}
impl HostCatalogSource for ImmutableCatalogSource {
    fn identity(&self) -> HostCatalogIdentity<'_> {
        match self {
            Self::Builtin => blueprint::BuiltinHostCatalog.identity(),
            #[cfg(test)]
            Self::Frozen {
                namespace,
                generation,
                schema,
                rules,
                ..
            } => HostCatalogIdentity {
                namespace,
                generation: *generation,
                schema: *schema,
                rules: *rules,
            },
        }
    }
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String> {
        match self {
            Self::Builtin => blueprint::BuiltinHostCatalog.visit(sink),
            #[cfg(test)]
            Self::Frozen { specs, .. } => HostCatalogView {
                identity: self.identity(),
                specs,
            }
            .visit(sink),
        }
    }
}
pub(crate) struct PreparedEnvironment {
    query: OnceLock<Box<definition_query_cost::QueryActions>>,
    namespace: String,
    generation: u64,
    schema: u32,
    rules: u32,
    catalog: Arc<[HostOperationSpec]>,
    pub(super) catalog_cost: catalog_cost::CatalogCost,
    operation_schema: &'static ProjectDomainSchema,
    registry: Arc<BlueprintNodeRegistry>,
    pub(crate) registry_metrics: crate::node_definition_source::NodeRegistryMetrics,
    signature_sources: super::super::signature_cache_budget::StaticHostSourceCounts,
    row_schema: crate::node_row_source::PreparedRowSchema<'static>,
    pin_schema: crate::pin_row_source::PinRowSchema<'static>,
    pin_definition_schema: crate::pin_row_source::PinDefinitionSchema,
    creation_profiles: Arc<std::collections::BTreeMap<String, super::CreateProfile>>,
    creation_profiles_native: u64,
    record_schemas: crate::node_row_schema_plan::RecordRowSchemas,
    record_schemas_native: u64,
}
impl PreparedEnvironment {
    /// 仅供不拥有Project发布权的显式纯候选wrapper。正式Adapter不能调用；
    /// 必须通过EnvironmentSlot::prepare消费原Core预算。
    #[cfg(test)]
    pub(crate) fn utility_only() -> Result<Arc<Self>, ProjectCommandError> {
        let source = ImmutableCatalogSource::Builtin;
        let cost = catalog_cost::build(&source, &mut |_| Ok(()))?;
        let identity = source.identity();
        let catalog =
            blueprint::try_materialize_host_catalog(&source, |_| Ok::<_, ProjectCommandError>(()))
                .map_err(|e| match e {
                    blueprint::CatalogBuildError::Reservation(error) => error,
                    blueprint::CatalogBuildError::Source(message) => invalid(message),
                })?;
        let schema = crate::schema_environment::schema(
            crate::action_schema_source::ActionSchemaFlavor::CurrentProject,
        );
        let registry = Arc::new(BlueprintNodeRegistry::new());
        let registry_metrics = crate::node_definition_source::NodeRegistryMetrics {
            definitions: registry.definitions().len() as u64,
            native_bytes: super::registry_native(&registry)?,
            ..Default::default()
        };
        let signature_sources =
            super::super::signature_cache_budget::StaticHostSourceCounts::from_prepared_sources(
                registry.definitions(),
                &cost.actual,
            )?;
        let row_schema = crate::node_row_source::prepare_row_schema(
            crate::action_schema_source::current_source(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            ),
            &crate::schema_environment::layout,
            |_| Ok::<_, ProjectCommandError>(()),
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let pin_schema = crate::pin_row_source::prepare_pin_row_schema(
            &crate::action_schema_source::current_source(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            ),
            &crate::schema_environment::layout,
            |_| Ok::<_, ProjectCommandError>(()),
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let pin_definition_schema =
            crate::pin_row_source::prepare_all_pin_definition_schema(|_| {
                Ok::<_, ProjectCommandError>(())
            })
            .map_err(super::super::node_projection_metrics::row_error)?;
        let creation_profiles =
            super::creation_profiles::prepare(&registry, &row_schema, &pin_schema, |_| Ok(()))?;
        let creation_profiles_native = super::creation_profiles::retained(&creation_profiles)?;
        let record_schemas = crate::node_row_schema_plan::prepare_record_schemas(
            &crate::node_row_source::RegistryRowSchemaSource {
                registry: &registry,
                schema: &row_schema,
                layout: &crate::schema_environment::layout,
                schema_id_seed: NodeId::from_raw(
                    cell_id::CellId::from_bytes([1; 16]).expect("non-nil schema identity"),
                ),
            },
            |_| Ok::<_, ProjectCommandError>(()),
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let record_schemas_native = record_schema_native(registry.definitions().len())?;
        Ok(Arc::new(Self {
            query: Default::default(),
            namespace: identity.namespace.to_owned(),
            generation: identity.generation,
            schema: identity.schema,
            rules: identity.rules,
            catalog: Arc::from(catalog),
            catalog_cost: cost,
            operation_schema: schema,
            registry,
            registry_metrics,
            signature_sources,
            row_schema,
            pin_schema,
            pin_definition_schema,
            creation_profiles,
            creation_profiles_native,
            record_schemas,
            record_schemas_native,
        }))
    }
    pub(crate) fn require_record_construction_plan(&self) -> Result<(), ProjectCommandError> {
        if self.record_schemas.matches(
            crate::action_schema_source::current_source(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            )
            .identity,
        ) {
            Ok(())
        } else {
            Err(invalid(
                "record schema source differs from prepared environment",
            ))
        }
    }
    pub(in crate::program_adapter::incremental) fn record_schemas(
        &self,
    ) -> &crate::node_row_schema_plan::RecordRowSchemas {
        &self.record_schemas
    }
    pub(in crate::program_adapter::incremental) fn creation_profiles(
        &self,
    ) -> Arc<std::collections::BTreeMap<String, super::CreateProfile>> {
        self.creation_profiles.clone()
    }
    pub(in crate::program_adapter::incremental) fn pin_definition_schema(
        &self,
    ) -> &crate::pin_row_source::PinDefinitionSchema {
        &self.pin_definition_schema
    }
    /// Reserve the unconnected rows of a resolved signature. Labels can fall
    /// back to IDs. Existing outgoing relations are charged by their owner.
    pub(in crate::program_adapter::incremental) fn signature_rows(
        &self,
        state: &Working,
        shape: blueprint_definition::SignatureShape,
        sum_bytes: impl FnOnce(&[u64]) -> Result<u64, ProjectCommandError>,
    ) -> Result<crate::pin_row_source::PinRowMetrics, ProjectCommandError> {
        let (node, pin, doc) = property_growth::context(state)?;
        self.pin_schema
            .signature_connections_upper(
                shape.pins,
                shape.inputs,
                shape.outputs,
                shape.id_bytes,
                sum_bytes(&[shape.label_bytes, shape.id_bytes])?,
                node,
                pin,
                doc,
                0,
            )
            .map_err(invalid)
    }
    pub(in crate::program_adapter::incremental) fn signature_retained_native(
        &self,
    ) -> Result<u64, ProjectCommandError> {
        self.catalog_cost.signatures_native()
    }
    pub(in crate::program_adapter::incremental) fn row_schema(
        &self,
    ) -> &crate::node_row_source::PreparedRowSchema<'static> {
        &self.row_schema
    }
    pub(in crate::program_adapter::incremental) fn signature_sources(
        &self,
    ) -> super::super::signature_cache_budget::StaticHostSourceCounts {
        self.signature_sources
    }
    pub(crate) fn catalog_identity(&self) -> HostCatalogIdentity<'_> {
        HostCatalogIdentity {
            namespace: &self.namespace,
            generation: self.generation,
            schema: self.schema,
            rules: self.rules,
        }
    }
    pub(in crate::program_adapter::incremental) fn prepare_query_actions(
        &self,
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        if self.query.get().is_none() {
            let costs = Box::new(definition_query_cost::QueryActions::prepare(budget)?);
            let _ = self.query.set(costs);
        }
        Ok(())
    }
    pub(in crate::program_adapter::incremental) fn query_actions(
        &self,
    ) -> Result<&definition_query_cost::QueryActions, ProjectCommandError> {
        self.query
            .get()
            .map(Box::as_ref)
            .ok_or_else(|| invalid("Definition query source has not been prepared"))
    }
    pub(crate) fn host_inventory_metrics(
        &self,
    ) -> Result<
        (
            cell_project::ProjectDomainTypedActionUpperBound,
            BlueprintDefinitionWitnessShape,
        ),
        ProjectCommandError,
    > {
        self.catalog_cost.query_inventory_metrics()
    }
    pub(crate) fn catalog_constructor_upper(
        &self,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        self.catalog_cost.constructor_upper()
    }
    pub(crate) fn catalog(&self) -> &[HostOperationSpec] {
        &self.catalog
    }
    pub(crate) fn catalog_lease(&self) -> Arc<[HostOperationSpec]> {
        self.catalog.clone()
    }
    pub(crate) fn operation_schema(&self) -> &ProjectDomainSchema {
        self.operation_schema
    }
    pub(crate) fn registry(&self) -> &BlueprintNodeRegistry {
        &self.registry
    }
    pub(crate) fn registry_lease(&self) -> Arc<BlueprintNodeRegistry> {
        self.registry.clone()
    }
    pub(crate) fn retained_upper(&self) -> Result<u64, ProjectCommandError> {
        sum(&[
            self.query.get().map_or(0, |_| {
                std::mem::size_of::<definition_query_cost::QueryActions>() as u64 + 128
            }),
            self.catalog_cost.retained()?,
            crate::schema_environment::retained(),
            self.registry_metrics.native_bytes,
            self.creation_profiles_native,
            self.record_schemas_native,
            std::mem::size_of::<Self>() as u64 + 2 * std::mem::size_of::<usize>() as u64 + 64,
            (self.namespace.len() as u64)
                .checked_mul(2)
                .and_then(|n| n.checked_add(32))
                .ok_or_else(|| invalid("environment namespace bound overflow"))?,
        ])
    }
}
#[derive(Default)]
pub(crate) struct EnvironmentSlot {
    source: ImmutableCatalogSource,
    environment: OnceLock<Arc<PreparedEnvironment>>,
}
impl EnvironmentSlot {
    #[cfg(test)]
    pub(crate) fn with_source(source: ImmutableCatalogSource) -> Self {
        Self {
            source,
            environment: OnceLock::new(),
        }
    }
    pub(crate) fn borrowed(&self) -> Result<&PreparedEnvironment, ProjectCommandError> {
        self.environment.get().map(Arc::as_ref).ok_or_else(|| {
            invalid("Blueprint environment must be prepared by the owning Project budget")
        })
    }
    pub(crate) fn require(&self) -> Result<Arc<PreparedEnvironment>, ProjectCommandError> {
        self.environment.get().cloned().ok_or_else(|| {
            invalid("Blueprint environment must be prepared by the owning Project budget")
        })
    }
    /// Schema factory must use its same borrowed definitions to reserve before
    /// every owning descriptor/index append. Nothing is published on failure.
    pub(crate) fn prepare(
        &self,
        budget: &mut dyn ProjectDomainPreparationBudget,
        schema: impl FnOnce(
            &mut dyn ProjectDomainPreparationBudget,
        ) -> Result<&'static ProjectDomainSchema, ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        if self.environment.get().is_some() {
            // This only borrows the initialized OnceLock. It creates neither
            // a value nor a new retained lease. Actual owning-root construction
            // still includes the environment in its original opening bound.
            return Ok(());
        }
        let cost = catalog_cost::build(
            &self.source,
            &mut |charge: blueprint::CatalogPreparationCost| {
                budget.reserve(charge.work_units, charge.staged_bytes, 0)
            },
        )?;
        let identity = self.source.identity();
        let namespace_bytes = identity.namespace.len() as u64;
        let holder = std::mem::size_of::<PreparedEnvironment>() as u64
            + 2 * std::mem::size_of::<usize>() as u64
            + 64;
        let namespace_native = namespace_bytes
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("catalog namespace allocation overflow"))?;
        budget.reserve(
            namespace_bytes,
            sum(&[holder, namespace_native])?,
            sum(&[holder, namespace_native, cost.retained()?])?,
        )?;
        let catalog = blueprint::try_materialize_host_catalog(&self.source, |charge| {
            budget.reserve(charge.work_units, charge.staged_bytes, 0)
        })
        .map_err(|error| match error {
            blueprint::CatalogBuildError::Reservation(error) => error,
            blueprint::CatalogBuildError::Source(message) => invalid(message),
        })?;
        // Moving the prepared Vec into an Arc allocates one new contiguous
        // header/element block while the Vec backing is still live.
        let arc_slice = (catalog.len() as u64)
            .checked_mul(std::mem::size_of::<HostOperationSpec>() as u64)
            .and_then(|n| n.checked_add(2 * std::mem::size_of::<usize>() as u64 + 64))
            .ok_or_else(|| invalid("catalog Arc layout overflow"))?;
        budget.reserve(arc_slice, arc_slice, 0)?;
        let catalog: Arc<[HostOperationSpec]> = Arc::from(catalog);
        let operation_schema = schema(budget)?;
        let (registry, registry_metrics) = BlueprintNodeRegistry::prepare_environment(budget)?;
        let source_metadata = (registry.definitions().len() as u64)
            .checked_mul(std::mem::size_of::<crate::semantics::BlueprintNodeDefinition>() as u64)
            .ok_or_else(|| invalid("signature source metadata overflow"))?;
        budget.reserve(source_metadata, 0, 0)?;
        let signature_sources =
            super::super::signature_cache_budget::StaticHostSourceCounts::from_prepared_sources(
                registry.definitions(),
                &cost.actual,
            )?;
        let row_schema = crate::node_row_source::prepare_row_schema(
            crate::action_schema_source::current_source(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            ),
            &crate::schema_environment::layout,
            |charge| {
                budget.reserve(
                    charge.work_units,
                    charge.staged_bytes,
                    charge.resident_bytes,
                )
            },
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let pin_schema = crate::pin_row_source::prepare_pin_row_schema(
            &crate::action_schema_source::current_source(
                crate::action_schema_source::ActionSchemaFlavor::Behavior,
            ),
            &crate::schema_environment::layout,
            |charge| {
                budget.reserve(
                    charge.work_units,
                    charge.staged_bytes,
                    charge.resident_bytes,
                )
            },
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let pin_definition_schema = crate::pin_row_source::prepare_all_pin_definition_schema(|c| {
            budget.reserve(c.work_units, c.staged_bytes, c.resident_bytes)
        })
        .map_err(super::super::node_projection_metrics::row_error)?;
        let creation_profiles =
            super::creation_profiles::prepare(&registry, &row_schema, &pin_schema, |charge| {
                budget.reserve(
                    charge.work_units,
                    charge.staged_bytes,
                    charge.resident_bytes,
                )
            })?;
        let creation_profiles_native = super::creation_profiles::retained(&creation_profiles)?;
        let record_schemas = crate::node_row_schema_plan::prepare_record_schemas(
            &crate::node_row_source::RegistryRowSchemaSource {
                registry: &registry,
                schema: &row_schema,
                layout: &crate::schema_environment::layout,
                schema_id_seed: NodeId::from_raw(
                    cell_id::CellId::from_bytes([1; 16]).expect("non-nil schema identity"),
                ),
            },
            |c| budget.reserve(c.work_units, c.staged_bytes, c.resident_bytes),
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
        let record_schemas_native = record_schema_native(registry.definitions().len())?;
        let environment = Arc::new(PreparedEnvironment {
            query: Default::default(),
            namespace: identity.namespace.to_owned(),
            generation: identity.generation,
            schema: identity.schema,
            rules: identity.rules,
            catalog,
            catalog_cost: cost,
            operation_schema,
            registry,
            registry_metrics,
            signature_sources,
            row_schema,
            pin_schema,
            pin_definition_schema,
            creation_profiles,
            creation_profiles_native,
            record_schemas,
            record_schemas_native,
        });
        // Concurrent preparation can win only for this exact immutable source.
        // A losing derived value is dropped; it never installs author state.
        let _ = self.environment.set(environment);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::ProjectDomainAdapter;
    struct Meter {
        calls: usize,
        work: u64,
        stage: u64,
        resident: u64,
    }
    impl ProjectDomainPreparationBudget for Meter {
        fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
            self.calls += 1;
            self.work += w;
            self.stage += s;
            self.resident += r;
            if self.work > 256 << 20 || self.stage > 64 << 20 || self.resident > 64 << 20 {
                return Err(invalid("test original environment cap"));
            }
            Ok(())
        }
    }
    #[test]
    fn formal_adapter_requires_and_then_borrows_its_prepared_environment() {
        let adapter = crate::BlueprintProjectAdapter::new();
        let asset =
            AssetId::from_raw(cell_id::CellId::from_bytes(935_000_000u128.to_be_bytes()).unwrap());
        assert!(
            adapter
                .create_document(asset)
                .unwrap_err()
                .message
                .contains("must be prepared")
        );
        let mut budget = Meter {
            calls: 0,
            work: 0,
            stage: 0,
            resident: 0,
        };
        adapter.prepare_environment(&mut budget).unwrap();
        assert!(budget.calls > 0);
        let bytes = adapter.create_document(asset).unwrap();
        adapter.validate_document(&bytes).unwrap();
        assert_eq!(adapter.canonical_image_bytes(asset, &bytes).unwrap(), bytes);
        let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let working = state.as_any().unwrap().downcast_ref::<Working>().unwrap();
        assert!(working.base.environment.is_some());
        println!(
            "ACTUAL_ENVIRONMENT work={} reserved_stage={} resident={} calls={}",
            budget.work, budget.stage, budget.resident, budget.calls
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn repeated_prepared_environment_has_no_factory_allocation_or_new_retention() {
        let slot = EnvironmentSlot::default();
        let mut first = Meter {
            calls: 0,
            work: 0,
            stage: 0,
            resident: 0,
        };
        slot.prepare(&mut first, |budget| {
            crate::schema_environment::prepare(budget)?;
            crate::schema_environment::require(
                crate::action_schema_source::ActionSchemaFlavor::CurrentProject,
            )
        })
        .unwrap();
        assert!(first.calls > 0 && first.resident > 0);
        let environment = slot.require().unwrap();
        let owners = Arc::strong_count(&environment);
        let mut repeat = Meter {
            calls: 0,
            work: 0,
            stage: 0,
            resident: 0,
        };
        let (result, allocations) =
            crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured(
                || {
                    slot.prepare(&mut repeat, |_| {
                        panic!("initialized environment must not call schema factory")
                    })
                },
            );
        result.unwrap();
        assert_eq!(allocations, 0);
        assert_eq!(Arc::strong_count(&environment), owners);
        assert_eq!(
            (repeat.calls, repeat.work, repeat.stage, repeat.resident),
            (0, 0, 0, 0)
        );
        struct Deny;
        impl ProjectDomainPreparationBudget for Deny {
            fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
                Err(invalid("fresh source must pay"))
            }
        }
        let other = EnvironmentSlot::with_source(ImmutableCatalogSource::Frozen {
            namespace: "qa.environment.other".into(),
            generation: 9,
            schema: 1,
            rules: 1,
            specs: Arc::from([]),
        });
        assert!(
            other
                .prepare(&mut Deny, |_| panic!("denied before factory"))
                .is_err()
        );
        assert!(other.require().is_err());
        let adapter = crate::BlueprintProjectAdapter::new();
        let mut prep = Meter {
            calls: 0,
            work: 0,
            stage: 0,
            resident: 0,
        };
        adapter.prepare_environment(&mut prep).unwrap();
        let asset =
            AssetId::from_raw(cell_id::CellId::from_bytes(935_000_005u128.to_be_bytes()).unwrap());
        let bytes = adapter.create_document(asset).unwrap();
        let mut opening = Meter {
            calls: 0,
            work: 0,
            stage: 0,
            resident: 0,
        };
        let bound = adapter
            .working_state_open_upper_bound(asset, &bytes, &mut opening)
            .unwrap()
            .unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let working = root.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let shared = working
            .base
            .environment
            .as_ref()
            .unwrap()
            .retained_upper()
            .unwrap();
        assert!(bound.resident_bytes >= shared);
        assert!(working.retained_native >= shared);
        println!(
            "ENVIRONMENT_REPEAT allocations={allocations} calls={} work={} stage={} resident={} strong_owners={} opening_resident={} actual_environment_bound={shared}",
            repeat.calls, repeat.work, repeat.stage, repeat.resident, owners, bound.resident_bytes
        );
    }
    #[test]
    fn reservation_failure_cannot_publish_a_formal_environment() {
        struct Deny;
        impl ProjectDomainPreparationBudget for Deny {
            fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
                Err(ProjectCommandError::new(
                    cell_project::ProjectErrorCode::OperationFailed,
                    "original reservation denied",
                ))
            }
        }
        let slot = EnvironmentSlot::default();
        let error = slot
            .prepare(&mut Deny, |_| {
                unreachable!("must fail before schema allocation")
            })
            .unwrap_err();
        assert_eq!(error.code, cell_project::ProjectErrorCode::OperationFailed);
        assert_eq!(error.message, "original reservation denied");
        assert!(slot.require().is_err());
    }
}

fn record_schema_native(count: usize) -> Result<u64, ProjectCommandError> {
    let name = crate::action_schema_source::current_source(
        crate::action_schema_source::ActionSchemaFlavor::Behavior,
    )
    .identity
    .namespace;
    sum(&[
        super::map::<usize, crate::node_row_schema_plan::RecordRowSchemaPlan>(count)?,
        (name.len() as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("schema identity native overflow"))?,
    ])
}
